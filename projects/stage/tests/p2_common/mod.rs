//! P2 集成测试共用：合成盒体资产与双椅会话。
//!
//! 夹具在进程内生成，不联网、不写盘；P2 的编辑器逻辑全部在内存里验证。

#![allow(dead_code)]

use std::{path::PathBuf, sync::Arc};

use glam::{Mat4, Vec3};
use stage::{
    asset::{AssetData, MeshData, NodeData, PrimitiveData},
    editor::{Command, EditorSession, Mode},
    scene::{Aabb, AssetId, InstanceId, Transform},
};

/// 轴对齐盒体资产：8 顶点 12 三角形，节点世界矩阵为单位。
pub fn box_asset(source: &str, half: Vec3) -> Arc<AssetData> {
    let (x, y, z) = (half.x, half.y, half.z);
    let positions = vec![
        [-x, -y, -z],
        [x, -y, -z],
        [x, y, -z],
        [-x, y, -z],
        [-x, -y, z],
        [x, -y, z],
        [x, y, z],
        [-x, y, z],
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, //
        4, 5, 6, 4, 6, 7, //
        0, 1, 5, 0, 5, 4, //
        3, 6, 2, 3, 7, 6, //
        0, 4, 7, 0, 7, 3, //
        1, 2, 6, 1, 6, 5, //
    ];
    Arc::new(AssetData {
        source: PathBuf::from(source),
        scene_index: 0,
        used_default_scene: true,
        roots: vec![0],
        nodes: vec![NodeData {
            name: Some(source.to_string()),
            parent: None,
            transform: Transform::IDENTITY,
            mesh: Some(0),
            world: Mat4::IDENTITY,
        }],
        meshes: vec![MeshData {
            name: None,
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

pub fn chair_asset() -> Arc<AssetData> {
    box_asset("chair.glb", Vec3::splat(0.5))
}

pub fn table_asset() -> Arc<AssetData> {
    box_asset("table.glb", Vec3::new(1.0, 0.05, 0.5))
}

pub fn asset_id(id: &str) -> AssetId {
    AssetId::new(id).unwrap()
}

pub fn instance_id(id: &str) -> InstanceId {
    InstanceId::new(id).unwrap()
}

/// 已导入 chair 与 table 两个资产的空会话。
pub fn session_with_assets(mode: Mode) -> EditorSession {
    let mut session = EditorSession::new(mode);
    session
        .apply(Command::ImportAsset {
            id: asset_id("chair"),
            path: None,
            data: chair_asset(),
        })
        .unwrap();
    session
        .apply(Command::ImportAsset {
            id: asset_id("table"),
            path: None,
            data: table_asset(),
        })
        .unwrap();
    session
}

/// 双椅样本：chair-a 在 (-1.5, 0, 0)，chair-b 在 (1.5, 0, 0)，与 P1 的 A13 现场一致。
pub fn two_chairs() -> EditorSession {
    let mut session = session_with_assets(Mode::Edit);
    session
        .apply(Command::CreateInstance {
            id: instance_id("chair-a"),
            name: "椅子甲".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_translation(Vec3::new(-1.5, 0.0, 0.0)),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("chair-b"),
            name: "椅子乙".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_translation(Vec3::new(1.5, 0.0, 0.0)),
        })
        .unwrap();
    session
}

/// 实例世界原点。
pub fn world_origin(session: &EditorSession, id: &str) -> Vec3 {
    session
        .snapshot()
        .unwrap()
        .instances
        .iter()
        .find(|entry| entry.id.as_str() == id)
        .unwrap_or_else(|| panic!("快照里没有实例 {id}"))
        .world
        .w_axis
        .truncate()
}

/// 实例的世界矩阵。
pub fn world_matrix(session: &EditorSession, id: &str) -> Mat4 {
    session
        .snapshot()
        .unwrap()
        .instances
        .iter()
        .find(|entry| entry.id.as_str() == id)
        .unwrap_or_else(|| panic!("快照里没有实例 {id}"))
        .world
}

/// 断言两个向量逐分量差不超过 1e-5。
pub fn assert_vec_close(actual: Vec3, expected: Vec3, label: &str) {
    let delta = (actual - expected).abs().max_element();
    assert!(
        delta <= 1e-5,
        "{label}：实测 {actual:?}，期望 {expected:?}，最大分量差 {delta}"
    );
}

/// 断言两个矩阵逐元素差不超过 1e-5。
pub fn assert_matrix_close(actual: Mat4, expected: Mat4, label: &str) {
    let delta = actual
        .to_cols_array()
        .iter()
        .zip(expected.to_cols_array().iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(
        delta <= 1e-5,
        "{label}：最大元素差 {delta}\n实测 {actual:?}\n期望 {expected:?}"
    );
}
