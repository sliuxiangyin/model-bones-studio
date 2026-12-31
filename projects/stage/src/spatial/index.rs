//! 空间索引：可见实例的世界三角形表，世界 AABB 粗筛后精确求交。
//!
//! 索引带单调版本号；会话每次成功改动模型或载入场景都会递增版本，
//! 旧索引用 `is_current` / 会话侧校验判定失效，避免移动后继续用旧结果。

use std::{collections::BTreeSet, ops::Range, sync::Arc};

use glam::{Mat4, Vec3};

use crate::{
    asset::{AssetData, PrimitiveData},
    scene::{Aabb, AssetId, InstanceId, SceneSnapshot},
};

use super::ray::Ray;

/// 一次表面命中的来源与几何信息。
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceHit {
    pub instance: InstanceId,
    pub node: String,
    pub mesh: String,
    pub primitive: usize,
    pub distance: f32,
    pub point: Vec3,
}

impl SurfaceHit {
    pub fn source_label(&self) -> String {
        format!(
            "{}/{}/{}#{}",
            self.instance.as_str(),
            self.node,
            self.mesh,
            self.primitive
        )
    }
}

/// 命中来源的资产内部名称。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TriangleSource {
    pub node: String,
    pub mesh: String,
    pub primitive: usize,
}

/// 一个可见实例的索引条目：世界 AABB 与三角形区间。
#[derive(Debug, Clone)]
pub(crate) struct SpatialEntry {
    pub instance: InstanceId,
    pub bounds: Aabb,
    pub triangles: Range<usize>,
    pub sources: Vec<TriangleSource>,
}

/// 世界空间三角形及其粗筛 AABB。
#[derive(Debug, Clone, Copy)]
pub(crate) struct IndexedTriangle {
    pub entry: usize,
    pub source: usize,
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    pub bounds: Aabb,
}

/// 世界空间索引。
#[derive(Debug, Clone)]
pub struct SpatialIndex {
    revision: u64,
    pub(crate) entries: Vec<SpatialEntry>,
    pub(crate) triangles: Vec<IndexedTriangle>,
}

impl SpatialIndex {
    /// 从快照与已解码资产构建索引；隐藏实例与缺资产实例不参与。
    pub fn build(
        snapshot: &SceneSnapshot,
        revision: u64,
        geometry: &dyn Fn(&AssetId) -> Option<Arc<AssetData>>,
    ) -> Self {
        let mut entries = Vec::new();
        let mut triangles = Vec::new();
        for instance in &snapshot.instances {
            if !instance.visible {
                continue;
            }
            let Some(asset) = &instance.asset else {
                continue;
            };
            let Some(data) = geometry(asset) else {
                continue;
            };
            let entry_index = entries.len();
            let start = triangles.len();
            let mut sources = Vec::new();
            for item in data.draw_items() {
                let Some(primitive) = data
                    .meshes
                    .get(item.mesh)
                    .and_then(|mesh| mesh.primitives.get(item.primitive))
                else {
                    continue;
                };
                let node_name = data
                    .nodes
                    .get(item.node)
                    .and_then(|node| node.name.clone())
                    .unwrap_or_else(|| format!("node{}", item.node));
                let mesh_name = data
                    .meshes
                    .get(item.mesh)
                    .and_then(|mesh| mesh.name.clone())
                    .unwrap_or_else(|| format!("mesh{}", item.mesh));
                let source_index = sources.len();
                sources.push(TriangleSource {
                    node: node_name,
                    mesh: mesh_name,
                    primitive: item.primitive,
                });
                let matrix = instance.world * item.world;
                for_each_world_triangle(&matrix, primitive, |a, b, c| {
                    triangles.push(IndexedTriangle {
                        entry: entry_index,
                        source: source_index,
                        a,
                        b,
                        c,
                        bounds: Aabb::from_points([a, b, c]),
                    });
                });
            }
            entries.push(SpatialEntry {
                instance: instance.id.clone(),
                bounds: instance.world_bounds,
                triangles: start..triangles.len(),
                sources,
            });
        }
        Self {
            revision,
            entries,
            triangles,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_current(&self, revision: u64) -> bool {
        self.revision == revision
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    pub fn instance_count(&self) -> usize {
        self.entries.len()
    }

    /// 射线拾取最近可见表面；先用实例世界 AABB 粗筛，再逐三角形求交。
    pub fn pick(&self, ray: &Ray) -> Option<super::PickHit> {
        let mut best: Option<(f32, usize)> = None;
        for (entry_index, entry) in self.entries.iter().enumerate() {
            let Some(entry_distance) = ray.intersect_aabb(&entry.bounds) else {
                continue;
            };
            if best.is_some_and(|(distance, _)| entry_distance > distance) {
                continue;
            }
            for triangle_index in entry.triangles.clone() {
                let triangle = &self.triangles[triangle_index];
                if ray.intersect_aabb(&triangle.bounds).is_none() {
                    continue;
                }
                if let Some(distance) = ray.intersect_triangle(triangle.a, triangle.b, triangle.c)
                    && best.is_none_or(|(current, _)| distance < current)
                {
                    best = Some((distance, entry_index));
                }
            }
        }
        best.map(|(distance, entry_index)| super::PickHit {
            instance: self.entries[entry_index].instance.clone(),
            distance,
            point: ray.point_at(distance),
        })
    }

    /// 找沿射线最近的表面命中；可排除指定实例集合（例如正在移动的子树）。
    pub fn first_hit(&self, ray: &Ray, exclude: &BTreeSet<InstanceId>) -> Option<SurfaceHit> {
        let mut best: Option<(f32, usize, usize)> = None;
        for (entry_index, entry) in self.entries.iter().enumerate() {
            if exclude.contains(&entry.instance) {
                continue;
            }
            let Some(entry_distance) = ray.intersect_aabb(&entry.bounds) else {
                continue;
            };
            if best.is_some_and(|(distance, _, _)| entry_distance > distance) {
                continue;
            }
            for triangle_index in entry.triangles.clone() {
                let triangle = &self.triangles[triangle_index];
                if ray.intersect_aabb(&triangle.bounds).is_none() {
                    continue;
                }
                if let Some(distance) = ray.intersect_triangle(triangle.a, triangle.b, triangle.c)
                    && best.is_none_or(|(current, _, _)| distance < current)
                {
                    best = Some((distance, entry_index, triangle_index));
                }
            }
        }
        let (distance, entry_index, triangle_index) = best?;
        let triangle = &self.triangles[triangle_index];
        let entry = &self.entries[entry_index];
        let source = &entry.sources[triangle.source];
        Some(SurfaceHit {
            instance: entry.instance.clone(),
            node: source.node.clone(),
            mesh: source.mesh.clone(),
            primitive: source.primitive,
            distance,
            point: ray.point_at(distance),
        })
    }

    /// 命中来源标签（节点/网格名），用于路径报告。
    pub(crate) fn source_of(&self, triangle: &IndexedTriangle) -> (&TriangleSource, &InstanceId) {
        let entry = &self.entries[triangle.entry];
        (&entry.sources[triangle.source], &entry.instance)
    }
}

/// 按索引或顶点顺序把图元展开成世界坐标三角形。
pub(crate) fn for_each_world_triangle(
    matrix: &Mat4,
    primitive: &PrimitiveData,
    mut callback: impl FnMut(Vec3, Vec3, Vec3),
) {
    let to_world = |value: [f32; 3]| (matrix * Vec3::from_array(value).extend(1.0)).truncate();
    let position = |index: usize| primitive.positions.get(index).copied();
    match &primitive.indices {
        Some(indices) => {
            for chunk in indices.chunks_exact(3) {
                let (Some(a), Some(b), Some(c)) = (
                    position(chunk[0] as usize),
                    position(chunk[1] as usize),
                    position(chunk[2] as usize),
                ) else {
                    continue;
                };
                callback(to_world(a), to_world(b), to_world(c));
            }
        }
        None => {
            for chunk in primitive.positions.chunks_exact(3) {
                callback(to_world(chunk[0]), to_world(chunk[1]), to_world(chunk[2]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        asset::{MeshData, NodeData},
        scene::{Instance, Scene, Transform, instance},
    };

    fn asset_with_quad() -> Arc<AssetData> {
        Arc::new(AssetData {
            source: std::path::PathBuf::from("quad.glb"),
            scene_index: 0,
            used_default_scene: true,
            roots: vec![0],
            nodes: vec![NodeData {
                name: Some("leaf".into()),
                parent: None,
                transform: Transform::IDENTITY,
                mesh: Some(0),
                world: Mat4::IDENTITY,
            }],
            meshes: vec![MeshData {
                name: Some("quadmesh".into()),
                primitives: vec![PrimitiveData {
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
                }],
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

    fn snapshot_for(instances: Vec<Instance>) -> SceneSnapshot {
        let mut scene = Scene::new();
        scene
            .register_asset(AssetId::new("quad").unwrap(), asset_with_quad().bounds)
            .unwrap();
        for entry in instances {
            scene.add_instance(entry).unwrap();
        }
        scene.snapshot().unwrap()
    }

    #[test]
    fn index_pick_and_hit_keep_world_aabb_then_exact_triangle_semantics() {
        let snapshot = snapshot_for(vec![
            instance(
                "front",
                "quad",
                Transform::from_translation(Vec3::new(0.0, 0.0, -1.0)),
                None,
            )
            .unwrap(),
            instance(
                "back",
                "quad",
                Transform::from_translation(Vec3::new(0.0, 0.0, 1.0)),
                None,
            )
            .unwrap(),
        ]);
        let geometry = |asset: &AssetId| (asset.as_str() == "quad").then(asset_with_quad);
        let index = SpatialIndex::build(&snapshot, 3, &geometry);
        assert_eq!(index.revision(), 3);
        assert!(index.is_current(3));
        assert!(!index.is_current(4));
        assert_eq!(index.instance_count(), 2);
        assert_eq!(index.triangle_count(), 4);
        let ray = Ray::new(Vec3::new(0.0, 0.0, -5.0), Vec3::Z).unwrap();
        let pick = index.pick(&ray).expect("应命中");
        assert_eq!(pick.instance.as_str(), "front");
        let hit = index
            .first_hit(&ray, &BTreeSet::new())
            .expect("应命中最近表面");
        assert_eq!(hit.instance.as_str(), "front");
        assert_eq!(hit.node, "leaf");
        assert_eq!(hit.mesh, "quadmesh");
        let mut excluded = BTreeSet::new();
        excluded.insert(InstanceId::new("front").unwrap());
        let behind = index
            .first_hit(&ray, &excluded)
            .expect("排除前片后命中后片");
        assert_eq!(behind.instance.as_str(), "back");
    }
}
