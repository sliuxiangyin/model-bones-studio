//! A32：缺失占位与重新关联、绝对/父目录/链接越界诊断、损坏输入诊断。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path};

use glam::Vec3;
use p3_common::{
    TestDir, assert_matrix_close, assert_snapshots_match, create_dir_link, create_project,
    find_instance, open_project, open_with_cache, relink_with_cache, write_external_gltf,
};
use serde_json::{Value, json};
use stage::{
    editor::{Command, EditorSession, Mode},
    scene::{Aabb, AssetId},
};

fn chair_id() -> AssetId {
    AssetId::new("chair").unwrap()
}

fn read_scene_value(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).expect("读场景")).expect("场景 JSON")
}

fn write_scene_value(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_string_pretty(value).unwrap()).expect("写场景 JSON");
}

fn assert_session_unchanged(
    session: &EditorSession,
    snapshot: &stage::scene::SceneSnapshot,
    document_path: Option<&Path>,
    history: (usize, usize),
) {
    assert_eq!(session.snapshot().unwrap(), *snapshot);
    assert_eq!(session.document_path(), document_path);
    assert_eq!(
        (session.history().undo_len(), session.history().redo_len()),
        history
    );
}

#[test]
fn missing_asset_uses_placeholder_and_relink_preserves_position_id_and_history() {
    let dir = TestDir::acquire("a32-missing-relink");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    session
        .apply(Command::Select {
            ids: vec![p3_common::instance_id("chair-a")],
        })
        .unwrap();
    let before = session.snapshot().unwrap();
    let chair_world_before = (
        find_instance(&before, "chair-a").world,
        find_instance(&before, "chair-b").world,
    );

    // 移走主资产文件，模拟工程复制后缺件。
    let backup_dir = dir.path().join("backup");
    fs::create_dir_all(&backup_dir).unwrap();
    let backup = backup_dir.join("chair.glb");
    fs::rename(&project.chair, &backup).expect("移走 chair.glb");
    let mut missing_session = EditorSession::new(Mode::Edit);
    let summary =
        open_with_cache(&mut missing_session, &project.scene).expect("缺失资产应打开占位");
    assert!(summary.contains("缺失占位 1"), "摘要：{summary}");
    assert!(summary.contains("4 个对象"), "摘要：{summary}");
    let snapshot = missing_session.snapshot().unwrap();
    assert_eq!(snapshot.instances.len(), 4);
    let order: Vec<&str> = missing_session
        .scene()
        .instance_order()
        .iter()
        .map(|id| id.as_str())
        .collect();
    assert_eq!(order, vec!["chair-b", "layout", "chair-a", "table-top"]);
    let chair_a = find_instance(&snapshot, "chair-a");
    let chair_b = find_instance(&snapshot, "chair-b");
    assert_eq!(chair_a.id.as_str(), "chair-a");
    assert_eq!(chair_a.parent.as_ref().unwrap().as_str(), "layout");
    assert_eq!(chair_b.parent.as_ref().unwrap().as_str(), "layout");
    assert!(chair_b.visible && chair_b.locked);
    assert_matrix_close(
        chair_a.world,
        chair_world_before.0,
        "chair-a 占位世界矩阵",
        1e-5,
    );
    assert_matrix_close(
        chair_b.world,
        chair_world_before.1,
        "chair-b 占位世界矩阵",
        1e-5,
    );
    let entry = missing_session.asset(&chair_id()).expect("chair 条目");
    let reason = entry.missing.as_deref().expect("应记录缺失原因");
    assert!(reason.contains("资产文件缺失"), "{reason}");
    assert!(reason.contains("chair.glb"), "{reason}");
    assert!(reason.contains("占位"), "{reason}");
    assert!(entry.path.as_deref().is_some_and(
        |path| path.ends_with("assets/chair.glb") || path.ends_with("assets\\chair.glb")
    ));
    assert_eq!(
        entry.relative_path.as_deref(),
        Some(Path::new("assets/chair.glb"))
    );
    // 占位盒是可见的 12 三角形立方体，包围盒 y 从 0 到 1。
    assert_eq!(entry.data.stats.triangles, 12);
    assert_eq!(
        entry.data.bounds,
        Aabb {
            min: Vec3::new(-0.5, 0.0, -0.5),
            max: Vec3::new(0.5, 1.0, 0.5),
        }
    );
    let table = missing_session
        .asset(&AssetId::new("table").unwrap())
        .expect("table 条目");
    assert!(table.missing.is_none());
    assert!(!snapshot.bounds.is_empty());
    assert!(missing_session.selection().is_empty());

    // 修复资产到新相对路径后重新关联：实例 ID/位置/父级保留，记一条历史可撤销。
    let repaired = project.root.join("assets").join("chair-repaired.glb");
    fs::copy(&backup, &repaired).expect("复原资产到新路径");
    missing_session
        .apply(Command::Select {
            ids: vec![p3_common::instance_id("chair-a")],
        })
        .unwrap();
    let relink_summary = relink_with_cache(
        &mut missing_session,
        "chair",
        Path::new("assets/chair-repaired.glb"),
    )
    .expect("重新关联应成功");
    assert!(
        relink_summary.contains("chair-repaired.glb"),
        "{relink_summary}"
    );
    assert!(relink_summary.contains("2 个引用实例"), "{relink_summary}");
    let entry = missing_session.asset(&chair_id()).unwrap();
    assert!(entry.missing.is_none(), "重新关联后缺失状态应清除");
    assert_eq!(
        entry.relative_path.as_deref(),
        Some(Path::new("assets/chair-repaired.glb"))
    );
    assert_eq!(entry.data.stats.triangles, 1, "应使用真实资产数据");
    assert_eq!(entry.data.bounds.min, Vec3::ZERO);
    assert_eq!(entry.data.bounds.max, Vec3::new(1.0, 1.0, 0.0));
    let after_relink = missing_session.snapshot().unwrap();
    assert_eq!(after_relink.instances.len(), 4);
    assert_matrix_close(
        find_instance(&after_relink, "chair-a").world,
        chair_a.world,
        "chair-a 重连后",
        1e-5,
    );
    assert_matrix_close(
        find_instance(&after_relink, "chair-b").world,
        chair_b.world,
        "chair-b 重连后",
        1e-5,
    );
    assert_eq!(
        find_instance(&after_relink, "chair-a")
            .parent
            .as_ref()
            .unwrap()
            .as_str(),
        "layout"
    );
    assert_eq!(find_instance(&after_relink, "chair-b").locked, true);
    assert_eq!(missing_session.selection().len(), 1, "选择保留");
    assert_eq!(missing_session.selection()[0].as_str(), "chair-a");
    assert_eq!(
        (
            missing_session.history().undo_len(),
            missing_session.history().redo_len()
        ),
        (1, 0)
    );
    assert_eq!(missing_session.history().labels(), vec!["重新关联资产"]);

    // 撤销恢复占位与旧相对路径，重做再恢复真实资产。
    missing_session.apply(Command::Undo).expect("撤销重新关联");
    let undone = missing_session.asset(&chair_id()).unwrap();
    assert!(undone.missing.is_some());
    assert_eq!(
        undone.relative_path.as_deref(),
        Some(Path::new("assets/chair.glb"))
    );
    assert_eq!(
        undone.data.bounds,
        Aabb {
            min: Vec3::new(-0.5, 0.0, -0.5),
            max: Vec3::new(0.5, 1.0, 0.5),
        }
    );
    assert_snapshots_match(&missing_session.snapshot().unwrap(), &snapshot, "撤销重连");
    missing_session.apply(Command::Redo).expect("重做重新关联");
    assert!(
        missing_session
            .asset(&chair_id())
            .unwrap()
            .missing
            .is_none()
    );
    assert_eq!(
        missing_session
            .asset(&chair_id())
            .unwrap()
            .relative_path
            .as_deref(),
        Some(Path::new("assets/chair-repaired.glb"))
    );

    // 重连失败：不存在文件、越界路径、未知资产都保留当前状态。
    let state_snapshot = missing_session.snapshot().unwrap();
    let state_doc = missing_session.document_path().map(Path::to_path_buf);
    let state_history = (
        missing_session.history().undo_len(),
        missing_session.history().redo_len(),
    );
    let missing_error =
        relink_with_cache(&mut missing_session, "chair", Path::new("assets/nope.glb")).unwrap_err();
    assert!(
        format!("{missing_error:#}").contains("不存在"),
        "{missing_error:#}"
    );
    let escape_error =
        relink_with_cache(&mut missing_session, "chair", Path::new("../outside.glb")).unwrap_err();
    assert!(
        format!("{escape_error:#}").contains("授权根"),
        "{escape_error:#}"
    );
    let unknown_error = relink_with_cache(&mut missing_session, "ghost", &repaired).unwrap_err();
    assert!(
        format!("{unknown_error:#}").contains("不存在"),
        "{unknown_error:#}"
    );
    assert_session_unchanged(
        &missing_session,
        &state_snapshot,
        state_doc.as_deref(),
        state_history,
    );
}

#[test]
fn absolute_and_parent_escape_paths_are_rejected_with_diagnostics() {
    let dir = TestDir::acquire("a32-escape");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    let baseline = session.snapshot().unwrap();
    let outside = dir.path().join("outside.glb");
    p3_common::write_triangle_glb(&outside, 3.0).unwrap();

    let mut cases: Vec<(String, &str)> = Vec::new();
    let mut absolute = read_scene_value(&project.scene);
    absolute["assets"][0]["path"] = json!(outside.display().to_string());
    let absolute_path = dir.path().join("scene-absolute.json");
    write_scene_value(&absolute_path, &absolute);
    cases.push((absolute_path.display().to_string(), "绝对路径"));
    for (name, relative) in [
        ("scene-parent.json", "../outside.glb"),
        ("scene-nested-parent.json", "assets/../../outside.glb"),
    ] {
        let mut document = read_scene_value(&project.scene);
        document["assets"][0]["path"] = json!(relative);
        let path = dir.path().join(name);
        write_scene_value(&path, &document);
        cases.push((path.display().to_string(), "授权根"));
    }
    let doc_before = session.document_path().map(Path::to_path_buf);
    for (path, expected) in cases {
        let error = open_with_cache(&mut session, Path::new(&path)).expect_err("越界路径应被拒绝");
        let message = format!("{error:#}");
        assert!(
            message.contains(expected),
            "诊断应含「{expected}」：{message}"
        );
        assert_session_unchanged(&session, &baseline, doc_before.as_deref(), (0, 0));
    }
}

#[test]
fn junction_link_and_gltf_external_resource_escapes_are_rejected() {
    let dir = TestDir::acquire("a32-links");
    // 授权根是场景所在目录，工程放在 dir/project，越界目标放在 dir/outside。
    let project = create_project(&dir.path().join("project"));
    let mut session = open_project(&project.scene);
    let baseline = session.snapshot().unwrap();
    let outside_dir = dir.path().join("outside");
    fs::create_dir_all(&outside_dir).unwrap();
    let outside_glb = outside_dir.join("outside.glb");
    p3_common::write_triangle_glb(&outside_glb, 4.0).unwrap();
    fs::write(outside_dir.join("outside.bin"), b"outside-bin").unwrap();
    let link = project.root.join("assets").join("linked");
    create_dir_link(&link, &outside_dir).expect("创建目录链接/联接");
    let doc_before = session.document_path().map(Path::to_path_buf);

    let mut linked_document = read_scene_value(&project.scene);
    linked_document["assets"][0]["path"] = json!("assets/linked/outside.glb");
    let linked_scene = project.root.join("scene-linked.json");
    write_scene_value(&linked_scene, &linked_document);
    let error = open_with_cache(&mut session, &linked_scene).expect_err("链接越界应被拒绝");
    let message = format!("{error:#}");
    assert!(message.contains("授权根"), "{message}");
    assert!(message.contains("链接跳转"), "{message}");
    assert_session_unchanged(&session, &baseline, doc_before.as_deref(), (0, 0));

    // glTF 外部资源：经链接解析到根外。
    let gltf_link = project.root.join("assets").join("linked.gltf");
    write_external_gltf(&gltf_link, "linked/outside.bin").expect("写 linked.gltf");
    let mut link_gltf_doc = read_scene_value(&project.scene);
    link_gltf_doc["assets"][0]["path"] = json!("assets/linked.gltf");
    let link_gltf_scene = project.root.join("scene-gltf-link.json");
    write_scene_value(&link_gltf_scene, &link_gltf_doc);
    let error =
        open_with_cache(&mut session, &link_gltf_scene).expect_err("外部资源链接越界应被拒绝");
    let message = format!("{error:#}");
    assert!(message.contains("外部资源"), "{message}");
    assert!(message.contains("授权根"), "{message}");

    // glTF 外部资源：相对 URI 的 .. 直接越出授权根。
    fs::write(dir.path().join("outside.bin"), b"outside-bin").unwrap();
    let gltf_parent = project.root.join("assets").join("escape.gltf");
    write_external_gltf(&gltf_parent, "../../outside.bin").expect("写 escape.gltf");
    let mut parent_gltf_doc = read_scene_value(&project.scene);
    parent_gltf_doc["assets"][0]["path"] = json!("assets/escape.gltf");
    let parent_gltf_scene = project.root.join("scene-gltf-parent.json");
    write_scene_value(&parent_gltf_scene, &parent_gltf_doc);
    let error =
        open_with_cache(&mut session, &parent_gltf_scene).expect_err("外部资源越界应被拒绝");
    let message = format!("{error:#}");
    assert!(message.contains("外部资源"), "{message}");
    assert!(message.contains("授权根"), "{message}");
    assert_session_unchanged(&session, &baseline, doc_before.as_deref(), (0, 0));

    let _ = fs::remove_dir(&link);
}

#[test]
fn corrupt_json_gltf_and_missing_scene_report_diagnostics_without_replacing_session() {
    let dir = TestDir::acquire("a32-corrupt");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    let baseline = session.snapshot().unwrap();
    let doc_before = session.document_path().map(Path::to_path_buf);

    let bad_json = dir.path().join("broken.json");
    fs::write(&bad_json, "{ \"version\": 1, \"assets\": [").unwrap();
    let error = open_with_cache(&mut session, &bad_json).expect_err("损坏 JSON 应被拒绝");
    let message = format!("{error:#}");
    assert!(message.contains("场景 JSON 解析失败"), "{message}");
    assert_session_unchanged(&session, &baseline, doc_before.as_deref(), (0, 0));

    let broken_glb = project.root.join("assets").join("broken.glb");
    p3_common::support::write_short_buffer_glb(&broken_glb).expect("写损坏 GLB");
    let mut broken_doc = read_scene_value(&project.scene);
    broken_doc["assets"][0]["path"] = json!("assets/broken.glb");
    let broken_scene = dir.path().join("scene-broken-glb.json");
    write_scene_value(&broken_scene, &broken_doc);
    let error = open_with_cache(&mut session, &broken_scene).expect_err("损坏 GLB 应被拒绝");
    let message = format!("{error:#}");
    assert!(message.contains("加载失败"), "{message}");
    assert!(message.contains("broken.glb"), "{message}");
    assert_session_unchanged(&session, &baseline, doc_before.as_deref(), (0, 0));

    let mut directory_asset = read_scene_value(&project.scene);
    directory_asset["assets"][0]["path"] = json!("assets");
    let directory_scene = dir.path().join("scene-directory-asset.json");
    write_scene_value(&directory_scene, &directory_asset);
    let error = open_with_cache(&mut session, &directory_scene).expect_err("目录路径应被拒绝");
    assert!(
        format!("{error:#}").contains("不是可加载的资产文件"),
        "{error:#}"
    );
    assert_session_unchanged(&session, &baseline, doc_before.as_deref(), (0, 0));

    let missing_scene = dir.path().join("no-such-scene.json");
    let error = open_with_cache(&mut session, &missing_scene).expect_err("缺失场景文件应被拒绝");
    assert!(format!("{error:#}").contains("读取场景文件"), "{error:#}");
    assert_session_unchanged(&session, &baseline, doc_before.as_deref(), (0, 0));

    // 原工程磁盘文件未被改写。
    let disk = read_scene_value(&project.scene);
    assert_eq!(disk["assets"][0]["path"], json!("assets/chair.glb"));
}
