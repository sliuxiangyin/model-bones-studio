//! 镜头净空与连续路径（A63）：检查进入近裁锥体的可见几何。
//!
//! 端点检测用真实近裁锥体（眼点到近裁面之间的截头锥体）裁剪三角形，并返回位于
//! 裁剪交集内的真实相交点。路径检测对姿态插值区间做保守覆盖：区间包围体由端点
//! 位置、朝向角速度与 near/FOV 的连续变化推导上界，覆盖区间内全部近裁锥体；只有
//! 包围体排除全部几何才判净空，未命中真实姿态但无法排除时以保守判定安全切镜。

use glam::Vec3;

use crate::camera::{CameraPose, interpolate_pose};

use super::{
    clip::{Plane, intersection_point, triangle_intersects_aabb},
    index::SpatialIndex,
};
use crate::scene::{Aabb, InstanceId};

/// 净空判定的可信度：真实几何相交，或保守覆盖无法确认净空。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearanceKind {
    Intersection,
    Conservative,
}

impl ClearanceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Intersection => "intersection",
            Self::Conservative => "conservative",
        }
    }

    pub fn parse_str(value: &str) -> Option<Self> {
        match value {
            "intersection" | "real" => Some(Self::Intersection),
            "conservative" | "uncertain" => Some(Self::Conservative),
            _ => None,
        }
    }
}

/// 镜头净空被占用时的见证：哪个资产节点/网格、路径进度 t、判定类型与真实交点。
#[derive(Debug, Clone, PartialEq)]
pub struct ClearanceWitness {
    pub instance: InstanceId,
    pub node: String,
    pub mesh: String,
    pub primitive: usize,
    /// 真实相交点：仅在 `kind == Intersection` 时给出，位于三角形与近裁锥体的
    /// 裁剪交集内；保守判定没有可证实的交点，为 `None`。
    pub point: Option<Vec3>,
    pub time: f32,
    pub kind: ClearanceKind,
}

impl ClearanceWitness {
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

/// 路径检测结果。
#[derive(Debug, Clone, PartialEq)]
pub enum PathVerdict {
    Clear {
        intervals: usize,
    },
    Blocked {
        witness: ClearanceWitness,
        intervals: usize,
    },
}

impl PathVerdict {
    pub fn is_clear(&self) -> bool {
        matches!(self, Self::Clear { .. })
    }

    pub fn witness(&self) -> Option<&ClearanceWitness> {
        match self {
            Self::Clear { .. } => None,
            Self::Blocked { witness, .. } => Some(witness),
        }
    }

    pub fn intervals(&self) -> usize {
        match self {
            Self::Clear { intervals } | Self::Blocked { intervals, .. } => *intervals,
        }
    }

    pub fn kind(&self) -> Option<ClearanceKind> {
        self.witness().map(|witness| witness.kind)
    }
}

/// 端点净空：当前姿态的近裁锥体是否与任一可见三角形相交。
pub fn pose_hits(index: &SpatialIndex, pose: &CameraPose, aspect: f32) -> Option<ClearanceWitness> {
    pose_hits_at(index, pose, aspect, 0.0)
}

fn pose_hits_at(
    index: &SpatialIndex,
    pose: &CameraPose,
    aspect: f32,
    time: f32,
) -> Option<ClearanceWitness> {
    let (planes, bounds) = near_frustum(pose, aspect);
    for entry in &index.entries {
        if !aabb_overlap(&entry.bounds, &bounds) {
            continue;
        }
        for triangle_index in entry.triangles.clone() {
            let triangle = &index.triangles[triangle_index];
            if !aabb_overlap(&triangle.bounds, &bounds) {
                continue;
            }
            if let Some(point) = intersection_point(triangle.a, triangle.b, triangle.c, &planes) {
                return Some(witness_from_triangle(
                    index,
                    triangle,
                    time,
                    Some(point),
                    ClearanceKind::Intersection,
                ));
            }
        }
    }
    None
}

/// 连续路径检测：从 `from` 到 `to` 按 P5 过渡相同的插值采样。
pub fn check_path(
    index: &SpatialIndex,
    from: &CameraPose,
    to: &CameraPose,
    aspect: f32,
) -> PathVerdict {
    let mut checker = PathChecker {
        index,
        from,
        to,
        aspect,
        intervals: 0,
        exhausted: false,
    };
    if let Some(witness) = checker.check_interval(0.0, 1.0, 0) {
        return PathVerdict::Blocked {
            witness,
            intervals: checker.intervals,
        };
    }
    PathVerdict::Clear {
        intervals: checker.intervals,
    }
}

struct PathChecker<'a> {
    index: &'a SpatialIndex,
    from: &'a CameraPose,
    to: &'a CameraPose,
    aspect: f32,
    intervals: usize,
    exhausted: bool,
}

const MAX_DEPTH: u32 = 16;
const MIN_INTERVAL: f32 = 1.0e-5;
const MAX_INTERVALS: usize = 500_000;

impl PathChecker<'_> {
    fn check_interval(&mut self, t0: f32, t1: f32, depth: u32) -> Option<ClearanceWitness> {
        self.intervals += 1;
        if self.intervals > MAX_INTERVALS {
            self.exhausted = true;
            return self.conservative_fallback();
        }
        let bounds = interval_bounds(self.from, self.to, self.aspect, t0, t1);
        let Some(triangle_index) = self.first_triangle_in(&bounds) else {
            return None;
        };
        let mid = (t0 + t1) * 0.5;
        if depth > 0 {
            let pose_mid = interpolate_pose(self.from, self.to, mid);
            if let Some(witness) = pose_hits_at(self.index, &pose_mid, self.aspect, mid) {
                return Some(witness);
            }
        }
        let leaf = depth >= MAX_DEPTH || (t1 - t0) <= MIN_INTERVAL;
        if leaf {
            // 叶区间直接检查真实近裁锥体：沿区间取 5 个时刻；仍未命中时不能证明
            // 净空，只能给出保守判定，避免把采样间隙误判为直通。
            for sample in 0..=4 {
                let t = t0 + (t1 - t0) * (sample as f32 / 4.0);
                let pose = interpolate_pose(self.from, self.to, t);
                if let Some(witness) = pose_hits_at(self.index, &pose, self.aspect, t) {
                    return Some(witness);
                }
            }
            let triangle = &self.index.triangles[triangle_index];
            return Some(witness_from_triangle(
                self.index,
                triangle,
                mid,
                None,
                ClearanceKind::Conservative,
            ));
        }
        if let Some(witness) = self.check_interval(t0, mid, depth + 1) {
            return Some(witness);
        }
        self.check_interval(mid, t1, depth + 1)
    }

    /// 预算耗尽时不能当作净空：只要全路径包围盒内仍有候选三角形，就给保守判定。
    fn conservative_fallback(&self) -> Option<ClearanceWitness> {
        let bounds = interval_bounds(self.from, self.to, self.aspect, 0.0, 1.0);
        let triangle_index = self.first_triangle_in(&bounds)?;
        let triangle = &self.index.triangles[triangle_index];
        Some(witness_from_triangle(
            self.index,
            triangle,
            0.5,
            None,
            ClearanceKind::Conservative,
        ))
    }

    fn first_triangle_in(&self, bounds: &Aabb) -> Option<usize> {
        for entry in &self.index.entries {
            if !aabb_overlap(&entry.bounds, bounds) {
                continue;
            }
            for triangle_index in entry.triangles.clone() {
                let triangle = &self.index.triangles[triangle_index];
                if aabb_overlap(&triangle.bounds, bounds)
                    && triangle_intersects_aabb(
                        triangle.a, triangle.b, triangle.c, bounds.min, bounds.max,
                    )
                {
                    return Some(triangle_index);
                }
            }
        }
        None
    }
}

/// 区间内全部近裁锥体的保守 AABB。
///
/// 近裁锥体是眼点与近裁面四角的凸包。对每个角点给出轨迹偏差上界：
/// - 眼点线性移动，端点 AABB 精确覆盖；
/// - near 线性变化、FOV 线性变化，用区间端点与中点差给出 `|w(t)-w(mid)|` 上界；
/// - 朝向按最短弧球面插值，区间内相对中点的转角不超过总转角的一半区间比例；
/// - 角点位移 = 眼点位移 + near 变化项 + 朝向/截面变化项，三项都取绝对值上界。
/// 结果不依赖离散采样点，也不使用仅加 0.1% 余量的近似。
fn interval_bounds(from: &CameraPose, to: &CameraPose, aspect: f32, t0: f32, t1: f32) -> Aabb {
    let aspect = aspect.max(1e-3);
    let mid = (t0 + t1) * 0.5;
    let half = (t1 - t0) * 0.5;
    let pose0 = interpolate_pose(from, to, t0);
    let pose1 = interpolate_pose(from, to, t1);
    let pose_mid = interpolate_pose(from, to, mid);
    let eye0 = pose0.position;
    let eye1 = pose1.position;
    let mut bounds = Aabb::from_points([eye0, eye1]);

    let tan_y = |degrees: f32| (degrees * 0.5).to_radians().tan();
    let tan_lo = tan_y(pose0.fov_y_degrees.min(pose1.fov_y_degrees));
    let tan_hi = tan_y(pose0.fov_y_degrees.max(pose1.fov_y_degrees));
    let tan_mid = tan_y(pose_mid.fov_y_degrees);
    let max_tan_diff = (tan_hi - tan_mid).abs().max((tan_lo - tan_mid).abs());
    let c = 1.0 + aspect * aspect;
    let w_max = (1.0 + c * tan_hi * tan_hi).sqrt();
    let w_mid = (1.0 + c * tan_mid * tan_mid).sqrt();
    let near_max = pose0.near.max(pose1.near).max(pose_mid.near);
    let near_rate = (to.near - from.near).abs();
    let rotation_from = from.rotation.normalize();
    let rotation_to = to.rotation.normalize();
    let dot = rotation_from.dot(rotation_to).abs().clamp(0.0, 1.0);
    let theta_total = 2.0 * dot.acos();
    let theta_part = theta_total * half * 1.001 + 1.0e-7;
    let deviation = near_rate * half * w_max
        + near_max * (c.sqrt() * max_tan_diff + w_mid * theta_part)
        + 1.0e-5;
    for sx in [-1.0f32, 1.0] {
        for sy in [-1.0f32, 1.0] {
            let local = Vec3::new(sx * aspect * tan_mid, sy * tan_mid, -1.0);
            let q_mid = pose_mid.rotation.normalize() * local * pose_mid.near;
            let proxy_a = eye0 + q_mid;
            let proxy_b = eye1 + q_mid;
            let corners = Aabb {
                min: proxy_a.min(proxy_b) - Vec3::splat(deviation),
                max: proxy_a.max(proxy_b) + Vec3::splat(deviation),
            };
            bounds = bounds.union(&corners);
        }
    }
    bounds
}

/// 近裁锥体的 5 个平面与 AABB：眼点到近裁面之间的棱锥台。
fn near_frustum(pose: &CameraPose, aspect: f32) -> (Vec<Plane>, Aabb) {
    let rotation = pose.rotation.normalize();
    let forward = rotation * Vec3::NEG_Z;
    let right = rotation * Vec3::X;
    let up = rotation * Vec3::Y;
    let eye = pose.position;
    let half_y = (pose.fov_y_degrees * 0.5).to_radians();
    let tan_y = half_y.tan();
    let tan_x = tan_y * aspect.max(1e-3);
    let near = pose.near;
    let planes = vec![
        Plane::new(right + forward * tan_x, eye),
        Plane::new(-right + forward * tan_x, eye),
        Plane::new(up + forward * tan_y, eye),
        Plane::new(-up + forward * tan_y, eye),
        Plane {
            normal: -forward,
            offset: near + forward.dot(eye),
        },
    ];
    let corner = |sx: f32, sy: f32| {
        eye + forward * near + right * (near * tan_x * sx) + up * (near * tan_y * sy)
    };
    let bounds = Aabb::from_points([
        eye,
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ]);
    (planes, bounds)
}

fn witness_from_triangle(
    index: &SpatialIndex,
    triangle: &super::index::IndexedTriangle,
    time: f32,
    point: Option<Vec3>,
    kind: ClearanceKind,
) -> ClearanceWitness {
    let (source, instance) = index.source_of(triangle);
    ClearanceWitness {
        instance: instance.clone(),
        node: source.node.clone(),
        mesh: source.mesh.clone(),
        primitive: source.primitive,
        point,
        time,
        kind,
    }
}

fn aabb_overlap(a: &Aabb, b: &Aabb) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && a.min.x <= b.max.x
        && a.max.x >= b.min.x
        && a.min.y <= b.max.y
        && a.max.y >= b.min.y
        && a.min.z <= b.max.z
        && a.max.z >= b.min.z
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        asset::{AssetData, MeshData, NodeData, PrimitiveData},
        camera::Camera,
        scene::{Aabb as BoxBounds, AssetId, Scene, Transform, instance},
    };
    use glam::Mat4;
    use std::sync::Arc;

    fn wall_between(thickness: f32) -> Arc<AssetData> {
        // 一堵沿 z 方向伸展、位于 x=0 附近的薄墙（法线朝 x），带两三角面
        let x0 = -thickness * 0.5;
        let x1 = thickness * 0.5;
        let positions = vec![
            [x0, -2.0, -3.0],
            [x0, 2.0, -3.0],
            [x0, 2.0, 3.0],
            [x0, -2.0, 3.0],
            [x1, -2.0, -3.0],
            [x1, 2.0, -3.0],
            [x1, 2.0, 3.0],
            [x1, -2.0, 3.0],
        ];
        let indices = vec![0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6];
        Arc::new(AssetData {
            source: std::path::PathBuf::from("wall.glb"),
            scene_index: 0,
            used_default_scene: true,
            roots: vec![0],
            nodes: vec![NodeData {
                name: Some("wall".into()),
                parent: None,
                transform: Transform::IDENTITY,
                mesh: Some(0),
                world: Mat4::IDENTITY,
            }],
            meshes: vec![MeshData {
                name: Some("wallmesh".into()),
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
            bounds: BoxBounds {
                min: Vec3::new(x0, -2.0, -3.0),
                max: Vec3::new(x1, 2.0, 3.0),
            },
            external_inputs: Vec::new(),
            unsupported: Vec::new(),
            skipped: Vec::new(),
            stats: Default::default(),
        })
    }

    fn pose_at(position: Vec3, look: Vec3) -> CameraPose {
        let camera = Camera {
            position,
            target: look,
            up: Vec3::Y,
            fov_y_degrees: 60.0,
            aspect: 16.0 / 9.0,
            near: 0.1,
            far: 20.0,
        };
        CameraPose::from_camera(&camera)
    }

    fn index_with_wall(thickness: f32) -> SpatialIndex {
        let data = wall_between(thickness);
        let mut scene = Scene::new();
        let id = AssetId::new("wall").unwrap();
        scene.register_asset(id.clone(), data.bounds).unwrap();
        scene
            .add_instance(instance("wall", "wall", Transform::IDENTITY, None).unwrap())
            .unwrap();
        let snapshot = scene.snapshot().unwrap();
        let geometry = move |asset: &AssetId| (asset.as_str() == "wall").then(|| Arc::clone(&data));
        SpatialIndex::build(&snapshot, 0, &geometry)
    }

    #[test]
    fn endpoint_near_frustum_detects_wall_and_empty_space_is_clear() {
        let index = index_with_wall(0.2);
        let clear = pose_at(Vec3::new(-3.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0));
        assert!(pose_hits(&index, &clear, 16.0 / 9.0).is_none());
        let inside = pose_at(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        let hit = pose_hits(&index, &inside, 16.0 / 9.0).expect("相机在墙内应检测占用");
        assert_eq!(hit.instance.as_str(), "wall");
    }

    #[test]
    fn path_detects_thin_wall_even_when_endpoints_are_clear() {
        let index = index_with_wall(0.01);
        let from = pose_at(Vec3::new(-3.0, 0.0, 0.0), Vec3::new(-2.0, 0.0, 0.0));
        let to = pose_at(Vec3::new(3.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0));
        assert!(pose_hits(&index, &from, 16.0 / 9.0).is_none());
        assert!(pose_hits(&index, &to, 16.0 / 9.0).is_none());
        let verdict = check_path(&index, &from, &to, 16.0 / 9.0);
        let witness = verdict.witness().expect("薄墙路径应判受阻");
        assert_eq!(witness.instance.as_str(), "wall");
        assert!(witness.time > 0.4 && witness.time < 0.6, "{witness:?}");
    }

    #[test]
    fn path_clear_when_geometry_is_far_away() {
        let index = index_with_wall(0.01);
        let from = pose_at(Vec3::new(-3.0, 0.0, 0.0), Vec3::new(-2.0, 0.0, 0.0));
        let to = pose_at(Vec3::new(-3.0, 2.0, 0.0), Vec3::new(-2.0, 3.0, 0.0));
        let verdict = check_path(&index, &from, &to, 16.0 / 9.0);
        assert!(verdict.is_clear(), "{verdict:?}");
    }

    fn box_asset(name: &str, min: Vec3, max: Vec3) -> Arc<AssetData> {
        let positions = vec![
            [min.x, min.y, min.z],
            [max.x, min.y, min.z],
            [max.x, max.y, min.z],
            [min.x, max.y, min.z],
            [min.x, min.y, max.z],
            [max.x, min.y, max.z],
            [max.x, max.y, max.z],
            [min.x, max.y, max.z],
        ];
        let indices = vec![
            0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 2, 6, 7, 2, 7, 3, 0, 3, 7, 0, 7,
            4, 1, 5, 6, 1, 6, 2,
        ];
        Arc::new(AssetData {
            source: std::path::PathBuf::from(format!("{name}.glb")),
            scene_index: 0,
            used_default_scene: true,
            roots: vec![0],
            nodes: vec![NodeData {
                name: Some(name.into()),
                parent: None,
                transform: Transform::IDENTITY,
                mesh: Some(0),
                world: Mat4::IDENTITY,
            }],
            meshes: vec![MeshData {
                name: Some(format!("{name}-mesh")),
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
            bounds: BoxBounds { min, max },
            external_inputs: Vec::new(),
            unsupported: Vec::new(),
            skipped: Vec::new(),
            stats: Default::default(),
        })
    }

    fn index_from(items: Vec<(&str, Arc<AssetData>, Transform)>) -> SpatialIndex {
        let mut scene = Scene::new();
        let mut map: std::collections::BTreeMap<String, Arc<AssetData>> =
            std::collections::BTreeMap::new();
        for (id, data, transform) in items {
            let asset_id = AssetId::new(id).unwrap();
            scene.register_asset(asset_id, data.bounds).unwrap();
            scene
                .add_instance(instance(id, id, transform, None).unwrap())
                .unwrap();
            map.insert(id.to_string(), data);
        }
        let snapshot = scene.snapshot().unwrap();
        SpatialIndex::build(&snapshot, 0, &|asset: &AssetId| {
            map.get(asset.as_str()).cloned()
        })
    }

    fn custom_pose(
        position: Vec3,
        rotation: glam::Quat,
        fov_y_degrees: f32,
        near: f32,
    ) -> CameraPose {
        CameraPose {
            position,
            rotation,
            fov_y_degrees,
            near,
            far: 20.0,
            target_distance: 1.0,
        }
    }

    #[test]
    fn witness_point_is_clipped_intersection_not_triangle_centroid() {
        let index = index_with_wall(0.2);
        let inside = pose_at(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        let witness = pose_hits(&index, &inside, 16.0 / 9.0).expect("相机在墙内应检测占用");
        assert_eq!(witness.kind, ClearanceKind::Intersection);
        let point = witness.point.expect("真实相交必须给出实际交点");
        let (planes, _) = near_frustum(&inside, 16.0 / 9.0);
        for plane in &planes {
            assert!(
                plane.distance(point) >= -1.0e-4,
                "交点应在近裁锥体内：{point:?} 平面距离 {}",
                plane.distance(point)
            );
        }
        // 近裁面在 x=0.1；裁剪多边形顶点平均不保证是几何中心，但必须仍在近裁
        // 锥体内（上面已逐平面验证）且 x 落在近裁面上。
        assert!(
            (point.x - 0.1).abs() < 1.0e-3,
            "交点应位于近裁面 x=0.1 上：{point:?}"
        );
        let half_y = 0.1 * (60.0_f32 * 0.5).to_radians().tan();
        let half_z = half_y * (16.0 / 9.0);
        assert!(
            point.y.abs() <= half_y + 1.0e-4 && point.z.abs() <= half_z + 1.0e-4,
            "交点应落在近裁面矩形内：{point:?}"
        );
        // 墙面大三角形的重心在 y≈0.67,z≈-1，不应被当作交点。
        assert!(
            point.distance(Vec3::new(0.1, 2.0 / 3.0, -1.0)) > 0.5,
            "交点不应是原始三角形重心：{point:?}"
        );
    }

    #[test]
    fn thin_wall_between_old_samples_is_caught_as_real_intersection() {
        let wall = box_asset(
            "wall",
            Vec3::new(-0.001, -2.0, -3.0),
            Vec3::new(0.001, 2.0, 3.0),
        );
        let index = index_from(vec![(
            "wall",
            wall,
            Transform::from_translation(Vec3::new(0.52, 0.0, 0.0)),
        )]);
        let from = pose_at(Vec3::new(-2.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0));
        let to = pose_at(Vec3::new(2.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0));
        for sample in 0..=4 {
            let t = sample as f32 / 4.0;
            let pose = interpolate_pose(&from, &to, t);
            assert!(
                pose_hits_at(&index, &pose, 16.0 / 9.0, t).is_none(),
                "t={t} 的旧离散采样应位于薄墙之外"
            );
        }
        let verdict = check_path(&index, &from, &to, 16.0 / 9.0);
        let witness = verdict.witness().expect("采样间薄墙应被拦截");
        assert_eq!(witness.kind, ClearanceKind::Intersection, "{witness:?}");
        assert!(witness.time > 0.5 && witness.time < 0.75, "{witness:?}");
        let point = witness.point.expect("真实相交应有交点");
        assert!(
            (point.x - 0.52).abs() < 0.02,
            "交点应位于薄墙附近：{point:?}"
        );
    }

    #[test]
    fn conservative_block_when_only_bounding_volume_overlaps() {
        let obstacle = box_asset(
            "obstacle",
            Vec3::new(0.049, -0.002, 0.079),
            Vec3::new(0.051, 0.002, 0.081),
        );
        let index = index_from(vec![("obstacle", obstacle, Transform::IDENTITY)]);
        let pose = custom_pose(
            Vec3::ZERO,
            glam::Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2),
            60.0,
            0.1,
        );
        assert!(
            pose_hits(&index, &pose, 16.0 / 9.0).is_none(),
            "障碍在近裁锥体侧面之外，实际并不相交"
        );
        let verdict = check_path(&index, &pose, &pose, 16.0 / 9.0);
        let witness = verdict.witness().expect("包围体交叠且无法排除时应保守判阻");
        assert_eq!(witness.kind, ClearanceKind::Conservative, "{witness:?}");
        assert!(witness.point.is_none(), "保守判定不能伪造交点：{witness:?}");
    }

    #[test]
    fn simultaneous_near_and_fov_interior_peak_blocks_between_samples() {
        let obstacle = box_asset(
            "obstacle",
            Vec3::new(0.15, -0.005, 0.165),
            Vec3::new(0.155, 0.005, 0.17),
        );
        let index = index_from(vec![("obstacle", obstacle, Transform::IDENTITY)]);
        let rotation = glam::Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2);
        let from = custom_pose(Vec3::ZERO, rotation, 120.0, 0.02);
        let to = custom_pose(Vec3::ZERO, rotation, 40.0, 0.26);
        for sample in 0..=4 {
            let t = sample as f32 / 4.0;
            let pose = interpolate_pose(&from, &to, t);
            assert!(
                pose_hits_at(&index, &pose, 16.0 / 9.0, t).is_none(),
                "旧 5 帧采样 t={t} 不应命中"
            );
        }
        let verdict = check_path(&index, &from, &to, 16.0 / 9.0);
        let witness = verdict
            .witness()
            .expect("near/FOV 中间极值应被保守覆盖捕获");
        assert_eq!(witness.kind, ClearanceKind::Intersection, "{witness:?}");
        assert!(witness.time > 0.5 && witness.time < 0.75, "{witness:?}");
        assert!(witness.point.is_some());
    }

    #[test]
    fn rotation_sweep_hits_obstacle_between_sample_angles() {
        let angle = 11.25_f32.to_radians();
        let direction = Vec3::new(angle.sin(), 0.0, -angle.cos());
        let center = direction * 0.05;
        let half = Vec3::splat(0.0005);
        let obstacle = box_asset("obstacle", center - half, center + half);
        let index = index_from(vec![("obstacle", obstacle, Transform::IDENTITY)]);
        let from = custom_pose(Vec3::ZERO, glam::Quat::IDENTITY, 20.0, 0.1);
        let to = custom_pose(
            Vec3::ZERO,
            glam::Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2),
            20.0,
            0.1,
        );
        for sample in 0..=4 {
            let t = sample as f32 / 4.0;
            let pose = interpolate_pose(&from, &to, t);
            assert!(
                pose_hits_at(&index, &pose, 1.0, t).is_none(),
                "旧 5 帧旋转采样 t={t} 不应命中"
            );
        }
        let verdict = check_path(&index, &from, &to, 1.0);
        let witness = verdict.witness().expect("旋转扫过的中间角度应被覆盖");
        assert_eq!(witness.kind, ClearanceKind::Intersection, "{witness:?}");
        assert!(witness.time < 0.25, "{witness:?}");
        assert!(witness.point.is_some());
    }
}
