//! 拾取：在快照里找射线最近的可见表面（委托世界空间索引）。

use std::sync::Arc;

use anyhow::Result;
use glam::Vec3;

use crate::{
    asset::AssetData,
    camera::Camera,
    scene::{AssetId, InstanceId, SceneSnapshot},
};

use super::{index::SpatialIndex, ray::Ray};

/// 一次命中的结果：命中的实例、沿射线的距离与世界坐标交点。
#[derive(Debug, Clone, PartialEq)]
pub struct PickHit {
    pub instance: InstanceId,
    pub distance: f32,
    pub point: Vec3,
}

/// 视口像素坐标（原点左上，+Y 向下）转成射线。
///
/// 坐标以视口自身的像素尺寸为准；面板偏移与 DPI 换算由宿主在调用前完成。
pub fn viewport_ray(camera: &Camera, x: f32, y: f32, width: f32, height: f32) -> Result<Ray> {
    anyhow::ensure!(
        width > 0.0 && height > 0.0,
        "视口尺寸必须大于 0，收到 {width}x{height}"
    );
    let ndc_x = (x / width) * 2.0 - 1.0;
    let ndc_y = 1.0 - (y / height) * 2.0;
    Ray::from_camera(camera, ndc_x, ndc_y)
}

/// 在快照中找射线最近的可见表面。
///
/// - 隐藏实例（含隐藏祖先的子树）不参与拾取；
/// - 分组节点没有几何，不参与拾取；
/// - 先用世界包围盒粗筛，再按世界坐标三角形求最近交点，保证遮挡关系正确；
/// - `geometry` 按资产 ID 提供已解码数据，缺资产时该实例被跳过。
pub fn pick_nearest(
    snapshot: &SceneSnapshot,
    geometry: &dyn Fn(&AssetId) -> Option<Arc<AssetData>>,
    ray: &Ray,
) -> Option<PickHit> {
    SpatialIndex::build(snapshot, 0, geometry).pick(ray)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        asset::{MeshData, NodeData, PrimitiveData},
        camera::frame_bounds,
        scene::{Aabb, Instance, Scene, Transform, instance},
    };
    use glam::Mat4;

    /// 一个由两个三角形组成的单位盒侧面资产，节点世界矩阵为单位。
    fn quad_asset() -> Arc<AssetData> {
        let primitive = PrimitiveData {
            material: None,
            positions: vec![
                [-0.5, -0.5, 0.0],
                [0.5, -0.5, 0.0],
                [0.5, 0.5, 0.0],
                [-0.5, 0.5, 0.0],
            ],
            normals: None,
            tangents: None,
            uvs: None,
            indices: Some(vec![0, 1, 2, 0, 2, 3]),
        };
        Arc::new(AssetData {
            source: std::path::PathBuf::from("quad.glb"),
            scene_index: 0,
            used_default_scene: true,
            roots: vec![0],
            nodes: vec![NodeData {
                name: Some("quad".into()),
                parent: None,
                transform: Transform::IDENTITY,
                mesh: Some(0),
                world: Mat4::IDENTITY,
            }],
            meshes: vec![MeshData {
                name: None,
                primitives: vec![primitive],
            }],
            materials: Vec::new(),
            images: Vec::new(),
            bounds: Aabb {
                min: Vec3::new(-0.5, -0.5, 0.0),
                max: Vec3::new(0.5, 0.5, 0.0),
            },
            external_inputs: Vec::new(),
            unsupported: Vec::new(),
            skipped: Vec::new(),
            stats: Default::default(),
        })
    }

    fn scene_with(instances: Vec<Instance>) -> Scene {
        let mut scene = Scene::new();
        scene
            .register_asset(AssetId::new("quad").unwrap(), quad_asset().bounds)
            .unwrap();
        for entry in instances {
            scene.add_instance(entry).unwrap();
        }
        scene
    }

    fn geometry(asset: &AssetId) -> Option<Arc<AssetData>> {
        (asset.as_str() == "quad").then(quad_asset)
    }

    #[test]
    fn nearest_visible_surface_wins_over_the_one_behind() {
        let front = instance(
            "front",
            "quad",
            Transform::from_translation(Vec3::new(0.0, 0.0, -1.0)),
            None,
        )
        .unwrap();
        let back = instance(
            "back",
            "quad",
            Transform::from_translation(Vec3::new(0.0, 0.0, 1.0)),
            None,
        )
        .unwrap();
        let snapshot = scene_with(vec![front, back]).snapshot().unwrap();
        let ray = Ray::new(Vec3::new(0.0, 0.0, -5.0), Vec3::Z).unwrap();
        let hit = pick_nearest(&snapshot, &geometry, &ray).expect("应命中最近的表面");
        assert_eq!(hit.instance.as_str(), "front");
        assert!((hit.distance - 4.0).abs() < 1e-4);
    }

    #[test]
    fn hidden_instance_is_not_pickable_and_blank_ray_returns_none() {
        let mut hidden = instance("hidden", "quad", Transform::IDENTITY, None).unwrap();
        hidden.visible = false;
        let snapshot = scene_with(vec![hidden]).snapshot().unwrap();
        let ray = Ray::new(Vec3::new(0.0, 0.0, -5.0), Vec3::Z).unwrap();
        assert!(pick_nearest(&snapshot, &geometry, &ray).is_none());

        let visible = instance("visible", "quad", Transform::IDENTITY, None).unwrap();
        let snapshot = scene_with(vec![visible]).snapshot().unwrap();
        let blank = Ray::new(Vec3::new(5.0, 5.0, -5.0), Vec3::Z).unwrap();
        assert!(pick_nearest(&snapshot, &geometry, &blank).is_none());
    }

    #[test]
    fn hidden_parent_hides_the_child_from_picking() {
        let mut parent = instance("parent", "quad", Transform::IDENTITY, None).unwrap();
        parent.visible = false;
        let child = instance("child", "quad", Transform::IDENTITY, Some("parent")).unwrap();
        let snapshot = scene_with(vec![parent, child]).snapshot().unwrap();
        let ray = Ray::new(Vec3::new(0.0, 0.0, -5.0), Vec3::Z).unwrap();
        assert!(
            pick_nearest(&snapshot, &geometry, &ray).is_none(),
            "隐藏父级下的子树不可拾取"
        );
    }

    #[test]
    fn viewport_ray_maps_pixel_coordinates_to_ndc() {
        let camera = frame_bounds(
            &Aabb {
                min: Vec3::splat(-0.5),
                max: Vec3::splat(0.5),
            },
            1.0,
            60.0,
            Vec3::new(0.0, 0.0, -1.0),
        );
        let center = viewport_ray(&camera, 50.0, 50.0, 100.0, 100.0).unwrap();
        let to_target = camera.target - center.origin;
        assert!((to_target - center.direction * to_target.dot(center.direction)).length() < 1e-4);
        // 左上角与右下角的射线方向不同，说明像素到 NDC 的映射没有取反。
        let top_left = viewport_ray(&camera, 0.0, 0.0, 100.0, 100.0).unwrap();
        let bottom_right = viewport_ray(&camera, 100.0, 100.0, 100.0, 100.0).unwrap();
        assert!(top_left.direction.y > center.direction.y);
        assert!(bottom_right.direction.y < center.direction.y);
        assert!(viewport_ray(&camera, 0.0, 0.0, 0.0, 100.0).is_err());
    }
}
