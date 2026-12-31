//! 摆放贴合（A62）：排除移动对象及其子树，沿世界落下方向找最近支撑面。
//!
//! 支撑查询使用真实三角形表面（`SpatialIndex`），不是虚构实体盒；先按变换后
//! 的底部顶点确定采样带，再从每个底部采样点竖直向下求最近命中。取最小落距
//! 作为整体世界位移（只会向下，不会抬起），再按父节点世界矩阵的线性部分换算
//! 回局部平移增量；不改变父子关系，也不自动绑定桌子。

use std::{collections::BTreeSet, sync::Arc};

use anyhow::Result;
use glam::{Mat4, Vec3};

use crate::{
    asset::{AssetData, PrimitiveData},
    scene::{AssetId, InstanceId, SceneSnapshot, try_inverse},
};

use super::{
    Ray,
    index::{SpatialIndex, for_each_world_triangle},
};

/// 最近有效支撑面的来源。
#[derive(Debug, Clone, PartialEq)]
pub struct SupportSurface {
    pub instance: InstanceId,
    pub node: String,
    pub mesh: String,
    pub primitive: usize,
    pub point: Vec3,
}

impl SupportSurface {
    pub fn label(&self) -> String {
        format!(
            "{}/{}/{}#{}",
            self.instance.as_str(),
            self.node,
            self.mesh,
            self.primitive
        )
    }
}

/// 一次贴合计算的结果；`supported=false` 时位移为零。
#[derive(Debug, Clone, PartialEq)]
pub struct SupportPlan {
    pub supported: bool,
    pub reason: Option<String>,
    pub bottom_sample_count: usize,
    pub supported_sample_count: usize,
    pub unsupported_sample_count: usize,
    pub support: Option<SupportSurface>,
    pub bottom_min_y_before: Option<f32>,
    pub bottom_min_y_after: Option<f32>,
    pub support_y: Option<f32>,
    /// 有符号距离：`底部采样点世界 y - 其正下方支撑面 y` 的最小值（正=悬空，0=接触）。
    pub signed_distance_before: Option<f32>,
    pub signed_distance_after: Option<f32>,
    pub world_delta: Vec3,
    pub local_delta: Vec3,
}

/// 计算从当前摆放落到最近支撑面的位移。
///
/// - `subtree` 必须包含根及全部后代，作为支撑候选排除集合；
/// - 隐藏实例（含隐藏祖先）不参与底部采样，也不提供支撑；
/// - 底部采样带取世界最低点上方 `height*2%`，夹在 0.1mm 与 2mm 之间；
/// - 无命中、无可见几何都返回 `supported=false` 且位移为零。
pub fn plan_support(
    snapshot: &SceneSnapshot,
    index: &SpatialIndex,
    subtree: &BTreeSet<InstanceId>,
    parent_world: Mat4,
    geometry: &dyn Fn(&AssetId) -> Option<Arc<AssetData>>,
) -> Result<SupportPlan> {
    let mut world_points: Vec<Vec3> = Vec::new();
    let mut world_triangles: Vec<[Vec3; 3]> = Vec::new();
    for instance in &snapshot.instances {
        if !subtree.contains(&instance.id) || !instance.visible {
            continue;
        }
        let Some(asset) = &instance.asset else {
            continue;
        };
        let Some(data) = geometry(asset) else {
            continue;
        };
        for item in data.draw_items() {
            let Some(primitive) = data
                .meshes
                .get(item.mesh)
                .and_then(|mesh| mesh.primitives.get(item.primitive))
            else {
                continue;
            };
            let matrix = instance.world * item.world;
            for_each_world_vertex(&matrix, primitive, |point| {
                if point.is_finite() {
                    world_points.push(point);
                }
            });
            for_each_world_triangle(&matrix, primitive, |a, b, c| {
                if a.is_finite() && b.is_finite() && c.is_finite() {
                    world_triangles.push([a, b, c]);
                }
            });
        }
    }
    if world_points.is_empty() {
        return Ok(empty_plan(
            "对象及其子树没有可用于贴合的可见几何".to_string(),
        ));
    }
    let min_y = world_points
        .iter()
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min);
    let max_y = world_points
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let height = (max_y - min_y).max(0.0);
    let tolerance = (height * 0.02).clamp(1e-4, 0.002);

    // 底部采样带内的全部顶点，顺序按资产与实例稳定，保证重复贴合得到同一结果。
    let bottom_points: Vec<Vec3> = world_points
        .into_iter()
        .filter(|point| point.y <= min_y + tolerance)
        .collect();
    let bottom_triangles: Vec<[Vec3; 3]> = world_triangles
        .into_iter()
        .filter(|triangle| triangle.iter().all(|point| point.y <= min_y + tolerance))
        .collect();
    let mut samples = bottom_points;
    let mut seen: BTreeSet<(i64, i64, i64)> = samples
        .iter()
        .map(|point| quantized_point(*point))
        .collect();
    let mut extra_samples: Vec<Vec3> = Vec::new();
    let mut push_sample = |point: Vec3| {
        if point.is_finite() && seen.insert(quantized_point(point)) {
            extra_samples.push(point);
        }
    };

    // 底面三角形内部采样：平底面即使全部顶点在窄台外，内部点也能命中台面。
    for triangle in &bottom_triangles {
        let centroid = (triangle[0] + triangle[1] + triangle[2]) / 3.0;
        push_sample(centroid);
    }

    // 对平底面再做支撑三角形投影交叠采样：任意窄小的支撑面只要与底面投影
    // 有交叠，就取交叠区中心竖直向下投射，避免内部固定采样点漏掉偏离中心的窄台。
    let flat_epsilon = 1.0e-4_f32;
    for triangle in &bottom_triangles {
        let y_min = triangle[0].y.min(triangle[1].y).min(triangle[2].y);
        let y_max = triangle[0].y.max(triangle[1].y).max(triangle[2].y);
        if y_max - y_min > flat_epsilon {
            continue;
        }
        let bottom_y = (triangle[0].y + triangle[1].y + triangle[2].y) / 3.0;
        let subject = [
            (triangle[0].x, triangle[0].z),
            (triangle[1].x, triangle[1].z),
            (triangle[2].x, triangle[2].z),
        ];
        if signed_area_2d(&subject).abs() <= 1.0e-12 {
            continue;
        }
        let subject_min = subject
            .iter()
            .fold((f32::INFINITY, f32::INFINITY), |mins, point| {
                (mins.0.min(point.0), mins.1.min(point.1))
            });
        let subject_max = subject
            .iter()
            .fold((f32::NEG_INFINITY, f32::NEG_INFINITY), |maxs, point| {
                (maxs.0.max(point.0), maxs.1.max(point.1))
            });
        for entry in &index.entries {
            if subtree.contains(&entry.instance) {
                continue;
            }
            if entry.bounds.min.y > bottom_y + flat_epsilon
                || entry.bounds.max.x < subject_min.0
                || entry.bounds.min.x > subject_max.0
                || entry.bounds.max.z < subject_min.1
                || entry.bounds.min.z > subject_max.1
            {
                continue;
            }
            for triangle_index in entry.triangles.clone() {
                let support = &index.triangles[triangle_index];
                if support.bounds.min.y > bottom_y + flat_epsilon
                    || support.bounds.max.x < subject_min.0
                    || support.bounds.min.x > subject_max.0
                    || support.bounds.max.z < subject_min.1
                    || support.bounds.min.z > subject_max.1
                {
                    continue;
                }
                let clip = [
                    (support.a.x, support.a.z),
                    (support.b.x, support.b.z),
                    (support.c.x, support.c.z),
                ];
                if signed_area_2d(&clip).abs() <= 1.0e-12 {
                    continue;
                }
                let overlap = clip_polygon_2d(&subject, &clip);
                if overlap.is_empty() {
                    continue;
                }
                let mean = overlap.iter().fold((0.0f32, 0.0f32), |sum, point| {
                    (sum.0 + point.0, sum.1 + point.1)
                });
                let count = overlap.len() as f32;
                push_sample(Vec3::new(mean.0 / count, bottom_y, mean.1 / count));
            }
        }
    }
    samples.extend(extra_samples);
    let bottom_count = samples.len();

    let mut supported_points = 0usize;
    let mut unsupported_points = 0usize;
    let mut min_gap = f32::INFINITY;
    let mut contact_surface: Option<SupportSurface> = None;
    let mut contact_point: Option<Vec3> = None;

    for point in &samples {
        let Ok(ray) = Ray::new(*point, Vec3::NEG_Y) else {
            unsupported_points += 1;
            continue;
        };
        let Some(hit) = index.first_hit(&ray, subtree) else {
            unsupported_points += 1;
            continue;
        };
        supported_points += 1;
        if hit.distance < min_gap {
            min_gap = hit.distance;
            contact_surface = Some(SupportSurface {
                instance: hit.instance,
                node: hit.node,
                mesh: hit.mesh,
                primitive: hit.primitive,
                point: hit.point,
            });
            contact_point = Some(hit.point);
        }
    }

    if supported_points == 0 {
        let mut plan = empty_plan("沿落下方向未命中任何支撑面".to_string());
        plan.bottom_sample_count = bottom_count;
        plan.unsupported_sample_count = unsupported_points;
        plan.bottom_min_y_before = Some(min_y);
        plan.bottom_min_y_after = Some(min_y);
        return Ok(plan);
    }

    let world_delta = Vec3::new(0.0, -min_gap.max(0.0), 0.0);
    let inverse_parent = try_inverse(parent_world)?;
    let local_delta = inverse_parent.transform_vector3(world_delta);
    Ok(SupportPlan {
        supported: true,
        reason: None,
        bottom_sample_count: bottom_count,
        supported_sample_count: supported_points,
        unsupported_sample_count: unsupported_points,
        support: contact_surface,
        bottom_min_y_before: Some(min_y),
        bottom_min_y_after: Some(min_y + world_delta.y),
        support_y: contact_point.map(|point| point.y),
        signed_distance_before: Some(min_gap.max(0.0)),
        signed_distance_after: Some(0.0),
        world_delta,
        local_delta,
    })
}

fn empty_plan(reason: String) -> SupportPlan {
    SupportPlan {
        supported: false,
        reason: Some(reason),
        bottom_sample_count: 0,
        supported_sample_count: 0,
        unsupported_sample_count: 0,
        support: None,
        bottom_min_y_before: None,
        bottom_min_y_after: None,
        support_y: None,
        signed_distance_before: None,
        signed_distance_after: None,
        world_delta: Vec3::ZERO,
        local_delta: Vec3::ZERO,
    }
}

fn quantized_point(point: Vec3) -> (i64, i64, i64) {
    const SCALE: f32 = 1_000_000.0;
    (
        (point.x * SCALE).round() as i64,
        (point.y * SCALE).round() as i64,
        (point.z * SCALE).round() as i64,
    )
}

fn signed_area_2d(points: &[(f32, f32)]) -> f32 {
    let mut sum = 0.0f32;
    for index in 0..points.len() {
        let current = points[index];
        let next = points[(index + 1) % points.len()];
        sum += current.0 * next.1 - next.0 * current.1;
    }
    sum * 0.5
}

fn line_intersection_2d(
    p: (f32, f32),
    q: (f32, f32),
    a: (f32, f32),
    b: (f32, f32),
) -> Option<(f32, f32)> {
    let r = (q.0 - p.0, q.1 - p.1);
    let s = (b.0 - a.0, b.1 - a.1);
    let denominator = r.0 * s.1 - r.1 * s.0;
    if denominator.abs() < 1.0e-12 {
        return None;
    }
    let t = ((a.0 - p.0) * s.1 - (a.1 - p.1) * s.0) / denominator;
    Some((p.0 + r.0 * t, p.1 + r.1 * t))
}

/// 两个凸多边形的二维裁剪（Sutherland–Hodgman），返回交叠多边形顶点。
fn clip_polygon_2d(subject: &[(f32, f32)], clip: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if subject.is_empty() || clip.len() < 3 {
        return Vec::new();
    }
    let mut clip_points = clip.to_vec();
    if signed_area_2d(&clip_points) < 0.0 {
        clip_points.reverse();
    }
    let mut output = subject.to_vec();
    for index in 0..clip_points.len() {
        if output.is_empty() {
            break;
        }
        let a = clip_points[index];
        let b = clip_points[(index + 1) % clip_points.len()];
        let edge = (b.0 - a.0, b.1 - a.1);
        let length = (edge.0 * edge.0 + edge.1 * edge.1).sqrt().max(1.0);
        let epsilon = 1.0e-8 * length;
        let cross = |point: (f32, f32)| edge.0 * (point.1 - a.1) - edge.1 * (point.0 - a.0);
        let input = std::mem::take(&mut output);
        for current_index in 0..input.len() {
            let current = input[current_index];
            let previous = input[(current_index + input.len() - 1) % input.len()];
            let dc = cross(current);
            let dp = cross(previous);
            let current_inside = dc >= -epsilon;
            let previous_inside = dp >= -epsilon;
            if current_inside {
                if !previous_inside
                    && let Some(point) = line_intersection_2d(previous, current, a, b)
                {
                    output.push(point);
                }
                output.push(current);
            } else if previous_inside
                && let Some(point) = line_intersection_2d(previous, current, a, b)
            {
                output.push(point);
            }
        }
    }
    output
}

/// 遍历图元实际引用的顶点，变换到世界坐标。
fn for_each_world_vertex(matrix: &Mat4, primitive: &PrimitiveData, mut callback: impl FnMut(Vec3)) {
    let to_world = |value: [f32; 3]| (matrix * Vec3::from_array(value).extend(1.0)).truncate();
    match &primitive.indices {
        Some(indices) => {
            let mut seen: BTreeSet<u32> = BTreeSet::new();
            for &index in indices {
                if seen.insert(index)
                    && let Some(value) = primitive.positions.get(index as usize)
                {
                    callback(to_world(*value));
                }
            }
        }
        None => {
            for value in &primitive.positions {
                callback(to_world(*value));
            }
        }
    }
}

/// 一次贴合操作的完整报告，供会话、脚本、界面与证据记录。
#[derive(Debug, Clone, PartialEq)]
pub struct SnapReport {
    pub instance: InstanceId,
    pub supported: bool,
    pub reason: Option<String>,
    pub bottom_sample_count: usize,
    pub supported_sample_count: usize,
    pub unsupported_sample_count: usize,
    pub support: Option<SupportSurface>,
    pub bottom_min_y_before: Option<f32>,
    pub bottom_min_y_after: Option<f32>,
    pub support_y: Option<f32>,
    /// 有符号距离：底部 - 支撑面；正=悬空，0=接触。
    pub signed_distance_before: Option<f32>,
    pub signed_distance_after: Option<f32>,
    pub local_translation_before: Vec3,
    pub local_translation_after: Vec3,
    pub world_origin_before: Vec3,
    pub world_origin_after: Vec3,
    pub local_delta: Vec3,
    pub world_delta: Vec3,
}

impl SnapReport {
    pub fn summary(&self) -> String {
        let surface = self
            .support
            .as_ref()
            .map(SupportSurface::label)
            .unwrap_or_else(|| "无".to_string());
        if self.supported {
            format!(
                "{} 支撑={} 采样={} 命中={} 无支撑={} 局部位移=({:.4},{:.4},{:.4}) 世界位移=({:.4},{:.4},{:.4}) 有符号距离={:.6}->{:.6} 接触y={:.6}",
                self.instance.as_str(),
                surface,
                self.bottom_sample_count,
                self.supported_sample_count,
                self.unsupported_sample_count,
                self.local_delta.x,
                self.local_delta.y,
                self.local_delta.z,
                self.world_delta.x,
                self.world_delta.y,
                self.world_delta.z,
                self.signed_distance_before.unwrap_or(f32::NAN),
                self.signed_distance_after.unwrap_or(f32::NAN),
                self.support_y.unwrap_or(f32::NAN),
            )
        } else {
            format!(
                "{} 无支撑={} 采样={} 世界位移=(0.0000,0.0000,0.0000)",
                self.instance.as_str(),
                self.reason.as_deref().unwrap_or("未知原因"),
                self.bottom_sample_count,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        asset::{MeshData, NodeData},
        scene::{Aabb, Scene, Transform, group, instance},
        spatial::SpatialIndex,
    };

    fn box_asset(half: Vec3) -> Arc<AssetData> {
        let positions = vec![
            [-half.x, -half.y, -half.z],
            [half.x, -half.y, -half.z],
            [half.x, half.y, -half.z],
            [-half.x, half.y, -half.z],
            [-half.x, -half.y, half.z],
            [half.x, -half.y, half.z],
            [half.x, half.y, half.z],
            [-half.x, half.y, half.z],
        ];
        let indices = vec![
            0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 2, 6, 7, 2, 7, 3, 0, 3, 7, 0, 7,
            4, 1, 5, 6, 1, 6, 2,
        ];
        Arc::new(AssetData {
            source: std::path::PathBuf::from("box.glb"),
            scene_index: 0,
            used_default_scene: true,
            roots: vec![0],
            nodes: vec![NodeData {
                name: Some("box".into()),
                parent: None,
                transform: Transform::IDENTITY,
                mesh: Some(0),
                world: Mat4::IDENTITY,
            }],
            meshes: vec![MeshData {
                name: Some("boxmesh".into()),
                primitives: vec![PrimitiveData {
                    material: None,
                    positions,
                    normals: None,
                    tangents: None,
                    uvs: None,
                    indices: Some(indices),
                }],
            }],
            materials: Vec::new(),
            images: Vec::new(),
            bounds: Aabb {
                min: -half,
                max: half,
            },
            external_inputs: Vec::new(),
            unsupported: Vec::new(),
            skipped: Vec::new(),
            stats: Default::default(),
        })
    }

    fn setup() -> (Scene, Arc<AssetData>) {
        let data = box_asset(Vec3::splat(1.0));
        let mut scene = Scene::new();
        scene
            .register_asset(AssetId::new("box").unwrap(), data.bounds)
            .unwrap();
        (scene, data)
    }

    fn plan(scene: &Scene, data: &Arc<AssetData>, root: &str, parent: Mat4) -> SupportPlan {
        let snapshot = scene.snapshot().unwrap();
        let geometry = |asset: &AssetId| (asset.as_str() == "box").then(|| Arc::clone(data));
        let index = SpatialIndex::build(&snapshot, 0, &geometry);
        let root_id = InstanceId::new(root).unwrap();
        let subtree: BTreeSet<InstanceId> = scene.subtree(&root_id).into_iter().collect();
        plan_support(&snapshot, &index, &subtree, parent, &geometry).unwrap()
    }

    fn scaled_box(
        id: &str,
        translation: Vec3,
        scale: Vec3,
        parent: Option<&str>,
    ) -> crate::scene::Instance {
        let mut entry = instance(
            id,
            "box",
            Transform::from_translation(translation).with_scale(scale),
            parent,
        )
        .unwrap();
        entry.name = id.to_string();
        entry
    }

    #[test]
    fn drops_onto_table_and_excludes_self_geometry() {
        let (mut scene, data) = setup();
        scene
            .add_instance(scaled_box(
                "table",
                Vec3::ZERO,
                Vec3::new(1.0, 0.1, 1.0),
                None,
            ))
            .unwrap();
        scene
            .add_instance(scaled_box(
                "cup",
                Vec3::new(0.0, 0.5, 0.0),
                Vec3::splat(0.05),
                None,
            ))
            .unwrap();
        let result = plan(&scene, &data, "cup", Mat4::IDENTITY);
        assert!(result.supported, "{result:?}");
        let world_bottom_before = 0.5 - 0.05;
        let table_top = 0.1;
        assert!(
            (result.signed_distance_before.unwrap() - (world_bottom_before - table_top)).abs()
                < 1e-5
        );
        assert!((result.world_delta.y - (table_top - world_bottom_before)).abs() < 1e-5);
        assert!(result.world_delta.x.abs() < 1e-6 && result.world_delta.z.abs() < 1e-6);
        assert_eq!(result.support.as_ref().unwrap().instance.as_str(), "table");
        assert_eq!(result.supported_sample_count, result.bottom_sample_count);
        assert_eq!(result.unsupported_sample_count, 0);
        assert_eq!(result.signed_distance_after, Some(0.0));
        // 已经贴合后再算应无位移且仍报告有支撑。
        let mut snapped = scene.clone();
        snapped
            .set_transform(
                &InstanceId::new("cup").unwrap(),
                Transform::from_translation(Vec3::new(0.0, 0.5 + result.world_delta.y, 0.0))
                    .with_scale(Vec3::splat(0.05)),
            )
            .unwrap();
        let second = plan(&snapped, &data, "cup", Mat4::IDENTITY);
        assert!(second.supported);
        assert!(second.world_delta.length() < 1e-5, "{second:?}");
    }

    #[test]
    fn no_support_returns_zero_delta_without_changing_anything() {
        let (mut scene, data) = setup();
        scene
            .add_instance(scaled_box(
                "floating",
                Vec3::new(0.0, 5.0, 0.0),
                Vec3::ONE,
                None,
            ))
            .unwrap();
        let result = plan(&scene, &data, "floating", Mat4::IDENTITY);
        assert!(!result.supported);
        assert_eq!(result.world_delta, Vec3::ZERO);
        assert_eq!(result.local_delta, Vec3::ZERO);
        assert!(result.support.is_none());
        assert!(result.signed_distance_after.is_none());
    }

    #[test]
    fn hidden_support_is_ignored_but_far_floor_can_still_support() {
        let (mut scene, data) = setup();
        scene
            .add_instance(scaled_box(
                "hidden_floor",
                Vec3::new(0.0, 0.5, 0.0),
                Vec3::new(2.0, 0.05, 2.0),
                None,
            ))
            .unwrap();
        scene
            .set_visible(&InstanceId::new("hidden_floor").unwrap(), false)
            .unwrap();
        scene
            .add_instance(scaled_box(
                "cup",
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::splat(0.05),
                None,
            ))
            .unwrap();
        let result = plan(&scene, &data, "cup", Mat4::IDENTITY);
        assert!(!result.supported, "隐藏支撑面不应被命中：{result:?}");
        scene
            .add_instance(scaled_box(
                "floor",
                Vec3::new(0.0, 0.2, 0.0),
                Vec3::new(2.0, 0.05, 2.0),
                None,
            ))
            .unwrap();
        let result = plan(&scene, &data, "cup", Mat4::IDENTITY);
        assert!(result.supported, "{result:?}");
        assert_eq!(result.support.as_ref().unwrap().instance.as_str(), "floor");
    }

    #[test]
    fn parent_rotation_and_scale_convert_world_drop_to_local_translation() {
        let (mut scene, data) = setup();
        scene
            .add_instance(scaled_box(
                "support",
                Vec3::new(0.0, 0.3, 0.0),
                Vec3::new(0.5, 0.1, 0.5),
                None,
            ))
            .unwrap();
        let parent_transform = Transform::from_translation(Vec3::ZERO)
            .with_rotation(glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2))
            .with_scale(Vec3::splat(2.0));
        scene
            .add_instance(group("parent", "parent", parent_transform, None).unwrap())
            .unwrap();
        // 父旋转 Z 90° 把局部 +X 转到世界 +Y；子局部 x=0.5、父缩放 2 => 世界 y=1.0，
        // 子半高 0.1*2=0.2 => 底部 y=0.8；支撑顶面 y=0.4，世界需下落 0.4；
        // 逆变换后局部增量为 (-0.2, 0, 0)。
        scene
            .add_instance(scaled_box(
                "child",
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::splat(0.1),
                Some("parent"),
            ))
            .unwrap();
        let parent_world = scene
            .world_matrix(&InstanceId::new("parent").unwrap())
            .unwrap();
        let result = plan(&scene, &data, "child", parent_world);
        assert!(result.supported, "{result:?}");
        assert!((result.world_delta.y + 0.4).abs() < 1e-5, "{result:?}");
        assert!((result.local_delta.x + 0.2).abs() < 1e-5, "{result:?}");
        assert!(result.local_delta.y.abs() < 1e-5, "{result:?}");
    }
}
