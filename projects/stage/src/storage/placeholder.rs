//! 缺失资产的可视占位盒：单位底面 1m 立方体，带法线与索引，可直接渲染。

use std::{path::Path, sync::Arc};

use glam::Mat4;

use crate::{
    asset::{AssetData, AssetStats, MeshData, NodeData, PrimitiveData},
    scene::{Aabb, Transform},
};

const FACE_CORNERS: [[[[f32; 3]; 4]; 2]; 6] = [
    // +Z
    [
        [
            [-0.5, 0.0, 0.5],
            [0.5, 0.0, 0.5],
            [0.5, 1.0, 0.5],
            [-0.5, 1.0, 0.5],
        ],
        [[0.0, 0.0, 1.0]; 4],
    ],
    // -Z
    [
        [
            [0.5, 0.0, -0.5],
            [-0.5, 0.0, -0.5],
            [-0.5, 1.0, -0.5],
            [0.5, 1.0, -0.5],
        ],
        [[0.0, 0.0, -1.0]; 4],
    ],
    // +X
    [
        [
            [0.5, 0.0, 0.5],
            [0.5, 0.0, -0.5],
            [0.5, 1.0, -0.5],
            [0.5, 1.0, 0.5],
        ],
        [[1.0, 0.0, 0.0]; 4],
    ],
    // -X
    [
        [
            [-0.5, 0.0, -0.5],
            [-0.5, 0.0, 0.5],
            [-0.5, 1.0, 0.5],
            [-0.5, 1.0, -0.5],
        ],
        [[-1.0, 0.0, 0.0]; 4],
    ],
    // +Y
    [
        [
            [-0.5, 1.0, 0.5],
            [0.5, 1.0, 0.5],
            [0.5, 1.0, -0.5],
            [-0.5, 1.0, -0.5],
        ],
        [[0.0, 1.0, 0.0]; 4],
    ],
    // -Y
    [
        [
            [-0.5, 0.0, -0.5],
            [0.5, 0.0, -0.5],
            [0.5, 0.0, 0.5],
            [-0.5, 0.0, 0.5],
        ],
        [[0.0, -1.0, 0.0]; 4],
    ],
];

/// 构造缺失资产占位盒：底面 y=0，包围盒 (-0.5,0,-0.5)..(0.5,1,0.5)。
pub fn placeholder_asset(source: &Path) -> Arc<AssetData> {
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (face_index, [corners, face_normals]) in FACE_CORNERS.iter().enumerate() {
        let base = (face_index * 4) as u32;
        positions.extend_from_slice(corners);
        normals.extend_from_slice(face_normals);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let bounds = Aabb {
        min: glam::Vec3::new(-0.5, 0.0, -0.5),
        max: glam::Vec3::new(0.5, 1.0, 0.5),
    };
    Arc::new(AssetData {
        source: source.to_path_buf(),
        scene_index: 0,
        used_default_scene: true,
        roots: vec![0],
        nodes: vec![NodeData {
            name: Some("missing-placeholder".into()),
            parent: None,
            transform: Transform::IDENTITY,
            mesh: Some(0),
            world: Mat4::IDENTITY,
        }],
        meshes: vec![MeshData {
            name: Some("missing-placeholder".into()),
            primitives: vec![PrimitiveData {
                material: None,
                positions,
                normals: Some(normals),
                tangents: None,
                uvs: None,
                indices: Some(indices),
            }],
        }],
        materials: Vec::new(),
        images: Vec::new(),
        bounds,
        external_inputs: Vec::new(),
        unsupported: Vec::new(),
        skipped: Vec::new(),
        stats: AssetStats {
            nodes: 1,
            meshes: 1,
            primitives: 1,
            materials: 0,
            images: 0,
            vertices: 24,
            indices: 36,
            triangles: 12,
            texture_bytes: 0,
        },
    })
}
