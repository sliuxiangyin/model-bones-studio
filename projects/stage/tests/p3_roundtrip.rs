//! A31：双椅 v1 场景往返、顺序与作者配置保真、校验成功才替换会话。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{collections::BTreeSet, fs, path::Path};

use glam::{Mat4, Quat, Vec3};
use p3_common::{
    TestDir, assert_matrix_close, assert_snapshots_match, create_project, find_instance,
    matrix_delta, open_project, open_with_cache,
};
use serde_json::{Value, json};
use stage::{
    editor::{Command, EditorSession, Mode},
    scene::Transform,
};

fn expected_world_matrices() -> Vec<(&'static str, Mat4)> {
    let rotation = Quat::from_xyzw(0.0, 0.3826834, 0.0, 0.9238795).normalize();
    let layout = Transform {
        translation: Vec3::new(0.0, 0.5, 0.0),
        rotation,
        scale: Vec3::ONE,
    }
    .matrix();
    let chair_b = layout * Transform::from_translation(Vec3::new(1.5, 0.0, 0.0)).matrix();
    let chair_a = layout * Transform::from_translation(Vec3::new(-1.5, 0.0, 0.0)).matrix();
    let table = Mat4::IDENTITY;
    vec![
        ("chair-b", chair_b),
        ("layout", layout),
        ("chair-a", chair_a),
        ("table-top", table),
    ]
}

fn assert_opened_project(session: &EditorSession, scene_path: &Path) {
    assert_eq!(session.mode(), Mode::Edit);
    assert!(session.selection().is_empty(), "打开后选择必须为空");
    assert_eq!(
        (session.history().undo_len(), session.history().redo_len()),
        (0, 0),
        "打开后历史必须为空"
    );
    assert_eq!(
        session.document_path().map(Path::to_path_buf),
        Some(stage::storage::resolve_path(scene_path).unwrap())
    );
    let order: Vec<&str> = session
        .scene()
        .instance_order()
        .iter()
        .map(|id| id.as_str())
        .collect();
    assert_eq!(order, vec!["chair-b", "layout", "chair-a", "table-top"]);
    let assets: Vec<&str> = session
        .scene()
        .asset_order()
        .iter()
        .map(|id| id.as_str())
        .collect();
    assert_eq!(assets, vec!["chair", "table"]);
    let snapshot = session.snapshot().expect("快照");
    assert_eq!(snapshot.instances.len(), 4);
    for (id, expected) in expected_world_matrices() {
        let entry = find_instance(&snapshot, id);
        assert_matrix_close(entry.world, expected, &format!("{id} 世界矩阵"), 1e-5);
        assert!(matrix_delta(entry.world, expected) <= 1e-5);
    }
    let chair_b = find_instance(&snapshot, "chair-b");
    assert_eq!(chair_b.parent.as_ref().unwrap().as_str(), "layout");
    assert_eq!(chair_b.asset.as_ref().unwrap().as_str(), "chair");
    assert_eq!(chair_b.name, "椅子乙");
    assert!(chair_b.visible && chair_b.locked);
    let chair_a = find_instance(&snapshot, "chair-a");
    assert!(!chair_a.locked);
    assert_eq!(chair_a.parent.as_ref().unwrap().as_str(), "layout");
    let layout = find_instance(&snapshot, "layout");
    assert!(layout.asset.is_none(), "分组不应引用资产");
    assert_eq!(
        snapshot
            .asset_refcounts
            .get(&stage::scene::AssetId::new("chair").unwrap()),
        Some(&2)
    );
    assert_eq!(
        snapshot
            .asset_refcounts
            .get(&stage::scene::AssetId::new("table").unwrap()),
        Some(&1)
    );
    let chair = session
        .asset(&stage::scene::AssetId::new("chair").unwrap())
        .expect("chair 资产");
    assert!(chair.missing.is_none());
    assert_eq!(
        chair.relative_path.as_deref(),
        Some(Path::new("assets/chair.glb"))
    );
    let author = session.author();
    assert_eq!(
        author.lights,
        json!([{"id": "key", "type": "directional", "intensity": 1.5}])
    );
    assert_eq!(author.environment, json!({"ambient": 0.25, "sky": "dusk"}));
    assert_eq!(
        author.cameras,
        json!([{"id": "cam-1", "position": [0.0, 1.8, 5.0], "target": [0.0, 0.5, 0.0], "fov_y": 45.0}])
    );
    assert_eq!(author.default_camera, json!("cam-1"));
    // 文档指定了有效默认机位 cam-1：打开时恢复初始视角与 FOV，不走包围盒取景。
    let camera = session.camera();
    assert!(
        camera.position.distance(Vec3::new(0.0, 1.8, 5.0)) <= 1e-5,
        "默认机位位置未恢复：{camera:?}"
    );
    assert!(
        camera.target.distance(Vec3::new(0.0, 0.5, 0.0)) <= 1e-5,
        "默认机位目标未恢复：{camera:?}"
    );
    assert!(
        (camera.fov_y_degrees - 45.0).abs() <= 1e-5,
        "默认机位 FOV 未恢复：{camera:?}"
    );
    camera.validate().expect("默认机位相机有效");
}

#[test]
fn two_chairs_v1_roundtrip_preserves_ids_hierarchy_order_refs_flags_and_matrices() {
    let dir = TestDir::acquire("a31-roundtrip");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    assert_opened_project(&session, &project.scene);
    let first_snapshot = session.snapshot().unwrap();
    let original_value: Value =
        serde_json::from_str(&p3_common::project_scene_json()).expect("原始 JSON");

    let report = stage::persist::save_scene_file(&mut session, None, None).expect("原地保存");
    assert!(report.outcome.temp_checked);
    assert!(report.outcome.sha256_before.is_some());
    assert_eq!(report.outcome.sha256_after.len(), 64);
    assert_ne!(
        report.outcome.sha256_before.as_deref(),
        Some(report.outcome.sha256_after.as_str()),
        "首次保存应把输入规范化并改变摘要"
    );
    let saved_text = fs::read_to_string(&project.scene).expect("读取保存结果");
    let saved: Value = serde_json::from_str(&saved_text).expect("保存结果 JSON");
    let keys: BTreeSet<&str> = saved
        .as_object()
        .expect("顶层对象")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "version",
            "assets",
            "objects",
            "lights",
            "environment",
            "cameras",
            "default_camera"
        ]),
        "只写出 v1 已知顶层字段，不写选择、历史、缓存或临时镜头"
    );
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["lights"], original_value["lights"]);
    assert_eq!(saved["environment"], original_value["environment"]);
    assert_eq!(saved["cameras"], original_value["cameras"]);
    assert_eq!(saved["default_camera"], original_value["default_camera"]);
    let saved_assets = saved["assets"].as_array().expect("assets 数组");
    assert_eq!(saved_assets.len(), 2);
    assert_eq!(
        saved_assets[0],
        json!({"id": "chair", "path": "assets/chair.glb"})
    );
    assert_eq!(
        saved_assets[1],
        json!({"id": "table", "path": "assets/table.glb"})
    );
    let saved_objects = saved["objects"].as_array().expect("objects 数组");
    let saved_ids: Vec<&str> = saved_objects
        .iter()
        .map(|object| object["id"].as_str().unwrap())
        .collect();
    assert_eq!(saved_ids, vec!["chair-b", "layout", "chair-a", "table-top"]);
    for (saved_object, original_object) in saved_objects
        .iter()
        .zip(original_value["objects"].as_array().unwrap())
    {
        for field in [
            "id",
            "name",
            "asset",
            "parent",
            "translation",
            "scale",
            "visible",
            "locked",
        ] {
            assert_eq!(
                saved_object[field], original_object[field],
                "字段 {field} 不一致"
            );
        }
        let saved_rotation = saved_object["rotation"].as_array().unwrap();
        let original_rotation = original_object["rotation"].as_array().unwrap();
        for (left, right) in saved_rotation.iter().zip(original_rotation.iter()) {
            let delta = (left.as_f64().unwrap() - right.as_f64().unwrap()).abs();
            assert!(delta <= 1e-5, "旋转分量差 {delta} 超过容差");
        }
    }
    assert_eq!(
        session.snapshot().unwrap().instances.len(),
        first_snapshot.instances.len()
    );

    // 新进程等价：全新会话重新打开磁盘文件，按容差与首次快照一致。
    let mut reopened = EditorSession::new(Mode::Edit);
    open_with_cache(&mut reopened, &project.scene).expect("重新打开保存结果");
    let second_snapshot = reopened.snapshot().unwrap();
    assert_snapshots_match(&first_snapshot, &second_snapshot, "保存后重开");
    assert_eq!(
        reopened.scene().instance_order(),
        session.scene().instance_order()
    );
    assert_eq!(
        reopened.scene().asset_order(),
        session.scene().asset_order()
    );
    assert_eq!(reopened.author(), session.author());
    assert!(reopened.selection().is_empty());
    assert_eq!(reopened.history().undo_len(), 0);
    let _ = assert_opened_project(&reopened, &project.scene);

    // 二次保存应字节级稳定（摘要前后相同）。
    let before = fs::read(&project.scene).unwrap();
    let second_save = stage::persist::save_scene_file(&mut reopened, None, None).expect("二次保存");
    assert_eq!(
        second_save.outcome.sha256_before.as_deref(),
        Some(second_save.outcome.sha256_after.as_str())
    );
    assert_eq!(fs::read(&project.scene).unwrap(), before);
}

#[test]
fn invalid_scene_is_rejected_without_replacing_existing_session() {
    let dir = TestDir::acquire("a31-reject");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    session
        .apply(Command::Select {
            ids: vec![p3_common::instance_id("chair-a")],
        })
        .unwrap();
    session
        .apply(Command::SetTransform {
            id: p3_common::instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(-2.5, 0.25, 0.0)),
        })
        .unwrap();
    let snapshot_before = session.snapshot().unwrap();
    let selection_before = session.selection().to_vec();
    let history_before = (session.history().undo_len(), session.history().redo_len());
    let document_before = session.document_path().map(Path::to_path_buf);
    let assets_before = session.asset_ids();
    let author_before = session.author().clone();

    let base: Value = serde_json::from_str(&p3_common::project_scene_json()).unwrap();
    let mut cases: Vec<(Value, &str)> = Vec::new();
    let mut version = base.clone();
    version["version"] = json!(2);
    cases.push((version, "不支持的场景版本"));
    let mut unknown_asset = base.clone();
    unknown_asset["objects"][2]["asset"] = json!("missing-asset");
    cases.push((unknown_asset, "未知资产 ID"));
    let mut duplicate_id = base.clone();
    duplicate_id["objects"][3]["id"] = json!("chair-a");
    cases.push((duplicate_id, "实例 ID 重复"));
    let mut cycle = base.clone();
    cycle["objects"][1]["parent"] = json!("chair-a");
    cases.push((cycle, "存在环"));
    let mut missing_parent = base.clone();
    missing_parent["objects"][0]["parent"] = json!("no-such-parent");
    cases.push((missing_parent, "父节点"));
    let mut bad_transform = base.clone();
    bad_transform["objects"][2]["rotation"] = json!([0.0, 0.0, 0.0, 0.0]);
    cases.push((bad_transform, "变换无效"));
    let mut selection_field = base.clone();
    selection_field["selection"] = json!(["chair-a"]);
    cases.push((selection_field, "字段无效"));
    let mut absolute_path = base.clone();
    absolute_path["assets"][0]["path"] = json!("C:/outside/chair.glb");
    cases.push((absolute_path, "绝对路径"));

    for (index, (document, expected)) in cases.iter().enumerate() {
        let path = dir.path().join(format!("invalid-{index}.json"));
        fs::write(&path, serde_json::to_string_pretty(document).unwrap()).unwrap();
        let error =
            open_with_cache(&mut session, &path).expect_err(&format!("非法文档 {index} 应被拒绝"));
        let message = format!("{error:#}");
        assert!(
            message.contains(expected),
            "非法文档 {index} 诊断缺少「{expected}」：{message}"
        );
        assert_eq!(
            session.snapshot().unwrap(),
            snapshot_before,
            "失败后快照不得改变"
        );
        assert_eq!(session.selection(), selection_before.as_slice());
        assert_eq!(
            (session.history().undo_len(), session.history().redo_len()),
            history_before
        );
        assert_eq!(
            session.document_path().map(Path::to_path_buf),
            document_before
        );
        assert_eq!(session.asset_ids(), assets_before);
        assert_eq!(session.author(), &author_before);
    }
    // 原场景文件未被任何失败尝试改写。
    let disk: Value = serde_json::from_str(&fs::read_to_string(&project.scene).unwrap()).unwrap();
    assert_eq!(disk["objects"][2]["translation"], json!([-1.5, 0.0, 0.0]));
}
