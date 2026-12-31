//! P6 A61：空间查询（世界 AABB 粗筛 + 精确三角形）、桌面/桌腿/空桌下与版本失效。
//!
//! 使用 P1 的 dining_table 真实网格（只读），不构造虚构实体盒。

use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use glam::Vec3;
use stage::{
    asset::{AssetCache, AssetData},
    editor::{Command, EditorSession, Mode},
    scene::{AssetId, InstanceId, Transform},
    spatial::Ray,
};

fn repo_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root
}

fn table_asset() -> (PathBuf, Arc<AssetData>) {
    let path = repo_root()
        .join("workspace/tests/stage/P1/assets/polyhaven/dining_table/dining_table.gltf");
    let mut cache = AssetCache::new();
    let data = cache
        .load(&path)
        .unwrap_or_else(|error| panic!("加载餐桌失败：{error:#}"));
    (path, data)
}

fn session_with_table() -> EditorSession {
    let (path, data) = table_asset();
    let mut session = EditorSession::new(Mode::Edit);
    session
        .apply(Command::ImportAsset {
            id: AssetId::new("table").unwrap(),
            path: Some(path),
            data,
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: InstanceId::new("table").unwrap(),
            name: "table".into(),
            asset: AssetId::new("table").unwrap(),
            parent: None,
            transform: Transform::IDENTITY,
        })
        .unwrap();
    session
}

fn ray(origin: [f32; 3], direction: [f32; 3]) -> Ray {
    Ray::new(Vec3::from_array(origin), Vec3::from_array(direction)).unwrap()
}

#[test]
fn a61_table_top_leg_and_empty_under_table_use_precise_mesh_geometry() {
    let session = session_with_table();
    let index = session.spatial_index().unwrap();
    assert_eq!(index.revision(), session.spatial_revision());
    assert!(index.is_current(session.spatial_revision()));
    assert_eq!(index.instance_count(), 1);
    assert_eq!(index.triangle_count(), 1048, "真实餐桌网格三角形数应保持");
    let empty = BTreeSet::new();

    // 桌面：从上方沿 -Y 命中桌布节点。
    let top_ray = ray([0.0, 2.0, 0.0], [0.0, -1.0, 0.0]);
    let top = index.first_hit(&top_ray, &empty).expect("桌面应命中");
    assert_eq!(top.instance.as_str(), "table");
    assert_eq!(top.node, "dining_table_cloth");
    assert!(
        (top.point.y - 0.81).abs() < 0.01,
        "桌面命中高度 {}",
        top.point.y
    );
    let pick = index.pick(&top_ray).expect("拾取应命中桌面");
    assert_eq!(pick.instance.as_str(), "table");

    // 桌腿：沿 +X 穿过桌腿所在高度与 z=0.41，先命中左侧桌腿（节点 dining_table）。
    let leg_ray = ray([-2.0, 0.3, 0.41], [1.0, 0.0, 0.0]);
    let leg = index.first_hit(&leg_ray, &empty).expect("桌腿应命中");
    assert_eq!(leg.node, "dining_table");
    assert!(
        leg.point.x < -0.8 && leg.point.x > -0.95,
        "桌腿命中点 {:?}",
        leg.point
    );
    assert!((leg.point.z - 0.41).abs() < 1e-4);

    // 空桌下：同一高度沿 z=0 穿过桌下空档；射线穿过世界 AABB，但真实网格无命中。
    let snapshot = session.snapshot().unwrap();
    let table_bounds = snapshot.instances[0].world_bounds;
    let under_ray = ray([-2.0, 0.3, 0.0], [1.0, 0.0, 0.0]);
    assert!(
        under_ray.intersect_aabb(&table_bounds).is_some(),
        "空桌下射线应穿过整张桌子的世界 AABB 粗筛盒"
    );
    assert!(
        index.first_hit(&under_ray, &empty).is_none(),
        "空桌下不应命中虚构的实体盒"
    );
    assert!(index.pick(&under_ray).is_none());

    // 隐藏整桌后索引不包含它，射线无命中。
    let mut hidden = session_with_table();
    hidden
        .apply(Command::SetVisible {
            id: InstanceId::new("table").unwrap(),
            visible: false,
        })
        .unwrap();
    let hidden_index = hidden.spatial_index().unwrap();
    assert_eq!(hidden_index.instance_count(), 0);
    assert!(hidden_index.first_hit(&top_ray, &empty).is_none());
}

#[test]
fn a61_transform_edit_invalidates_old_query_and_new_index_sees_new_position() {
    let mut session = session_with_table();
    let baseline_revision = session.spatial_revision();
    let old_index = session.spatial_index().unwrap();
    assert_eq!(old_index.revision(), baseline_revision);
    let old_down = ray([0.0, 2.0, 0.0], [0.0, -1.0, 0.0]);
    assert!(old_index.first_hit(&old_down, &BTreeSet::new()).is_some());

    session
        .apply(Command::SetTransform {
            id: InstanceId::new("table").unwrap(),
            transform: Transform::from_translation(Vec3::new(3.0, 0.0, 0.0)),
        })
        .expect("移动餐桌应成功");
    assert_eq!(
        session.spatial_revision(),
        baseline_revision + 1,
        "成功的模型编辑应递增空间版本"
    );
    assert!(!old_index.is_current(session.spatial_revision()));
    let error = session
        .pick_with_index(&old_index, &old_down)
        .expect_err("旧索引在移动后必须失效");
    let text = format!("{error:#}");
    assert!(text.contains("空间索引已失效"), "{text}");

    let new_index = session.spatial_index().unwrap();
    assert_eq!(new_index.revision(), baseline_revision + 1);
    assert!(
        new_index.first_hit(&old_down, &BTreeSet::new()).is_none(),
        "原位置不应再命中移动后的桌子"
    );
    let moved_down = ray([3.0, 2.0, 0.0], [0.0, -1.0, 0.0]);
    let moved = new_index
        .first_hit(&moved_down, &BTreeSet::new())
        .expect("新位置应命中");
    assert!((moved.point.x - 3.0).abs() < 0.01 || moved.node == "dining_table_cloth");
    let pick = new_index.pick(&moved_down).expect("新索引拾取新位置");
    assert_eq!(pick.instance.as_str(), "table");

    // 撤销后旧索引仍然失效，版本单调递增不回退。
    session.apply(Command::Undo).unwrap();
    assert_eq!(session.spatial_revision(), baseline_revision + 2);
    assert!(!old_index.is_current(session.spatial_revision()));
    assert!(!new_index.is_current(session.spatial_revision()));
    let undone_index = session.spatial_index().unwrap();
    assert!(
        undone_index
            .first_hit(&old_down, &BTreeSet::new())
            .is_some()
    );
}
