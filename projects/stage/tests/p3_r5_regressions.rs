//! P3 R5 回归：另存到新根时按已加载资产身份重算相对路径，
//! 无法表达时写入前拒绝且不切换当前文档；保留缺失占位与整工程移动。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path, process::Command};

use glam::Vec3;
use p3_common::{
    TestDir, apply_chair_transform, assert_asset_identity, assert_save_as_rejected,
    assert_saved_paths, assert_snapshots_match, create_project, expected_chair_snapshot,
    open_project, open_with_cache, temp_files, write_triangle_glb,
};
use serde_json::Value;
use stage::editor::{EditorSession, Mode};
use stage::scene::AssetId;

fn stage_exe() -> &'static str {
    env!("CARGO_BIN_EXE_stage")
}

fn chair_id() -> AssetId {
    AssetId::new("chair").unwrap()
}

fn table_id() -> AssetId {
    AssetId::new("table").unwrap()
}

fn reopen(path: &Path, label: &str) -> (EditorSession, String) {
    let mut session = EditorSession::new(Mode::Edit);
    let summary = open_with_cache(&mut session, path).unwrap_or_else(|e| panic!("{label}：{e:#}"));
    (session, summary)
}

#[test]
fn save_as_to_sibling_empty_root_is_rejected_without_switching_document() {
    let dir = TestDir::acquire("r5-sibling-empty");
    let project = create_project(&dir.path().join("project"));
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    let mut session = open_project(&project.scene);
    apply_chair_transform(&mut session);
    let snapshot = session.snapshot().unwrap();
    let target = other.join("a.json");
    assert_save_as_rejected(
        &mut session,
        &target,
        &project.scene,
        &snapshot,
        "同级空目录",
    );
    let report =
        stage::persist::save_scene_file(&mut session, None, None).expect("失败另存后原地保存");
    assert_eq!(
        report.document_path,
        stage::storage::resolve_path(&project.scene).unwrap()
    );
    let (reopened, summary) = reopen(&project.scene, "重开原文档");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    assert_snapshots_match(
        &reopened.snapshot().unwrap(),
        &snapshot,
        "拒绝另存后原地保存",
    );
    assert!(temp_files(&project.root).is_empty());
    assert!(temp_files(&other).is_empty());
}

#[test]
fn save_as_to_sibling_same_named_assets_is_rejected_and_assets_untouched() {
    let dir = TestDir::acquire("r5-sibling-same-name");
    let project = create_project(&dir.path().join("project"));
    let other = dir.path().join("other");
    fs::create_dir_all(other.join("assets")).unwrap();
    let wrong_chair = other.join("assets/chair.glb");
    let wrong_table = other.join("assets/table.glb");
    write_triangle_glb(&wrong_chair, 3.0).unwrap();
    write_triangle_glb(&wrong_table, 4.0).unwrap();
    let wrong_chair_bytes = fs::read(&wrong_chair).unwrap();
    let wrong_table_bytes = fs::read(&wrong_table).unwrap();
    let mut session = open_project(&project.scene);
    apply_chair_transform(&mut session);
    let snapshot = session.snapshot().unwrap();
    let target = other.join("a.json");
    assert_save_as_rejected(
        &mut session,
        &target,
        &project.scene,
        &snapshot,
        "同名不同资产",
    );
    assert_eq!(fs::read(&wrong_chair).unwrap(), wrong_chair_bytes);
    assert_eq!(fs::read(&wrong_table).unwrap(), wrong_table_bytes);
    stage::persist::save_scene_file(&mut session, None, None).expect("失败另存后原地保存");
    let (reopened, summary) = reopen(&project.scene, "重开原文档");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    assert_asset_identity(&reopened, &chair_id(), &project.chair, "assets/chair.glb");
    assert_asset_identity(&reopened, &table_id(), &project.table, "assets/table.glb");
    assert_eq!(
        reopened.asset(&chair_id()).unwrap().data.bounds.max,
        Vec3::new(1.0, 1.0, 0.0)
    );
    assert_eq!(
        reopened.asset(&table_id()).unwrap().data.bounds.max,
        Vec3::new(2.0, 2.0, 0.0)
    );
    assert_snapshots_match(&reopened.snapshot().unwrap(), &snapshot, "同名反例原文档");
}

#[test]
fn save_as_to_ancestor_root_recomputes_relative_paths_and_reopens() {
    let dir = TestDir::acquire("r5-ancestor-root");
    let project = create_project(&dir.path().join("project"));
    let mut session = open_project(&project.scene);
    apply_chair_transform(&mut session);
    let snapshot = session.snapshot().unwrap();
    let before = fs::read(&project.scene).unwrap();
    let target = dir.path().join("saved.json");
    let report = stage::persist::save_scene_file(&mut session, Some(&target), None)
        .expect("能覆盖源资产的祖先授权根应允许另存");
    assert_eq!(
        report.document_path,
        stage::storage::resolve_path(&target).unwrap()
    );
    assert_eq!(
        fs::read(&project.scene).unwrap(),
        before,
        "另存不得改写原文档"
    );
    let saved: Value = serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_saved_paths(
        &saved,
        "project/assets/chair.glb",
        "project/assets/table.glb",
    );
    assert_eq!(
        saved["objects"][2]["translation"],
        serde_json::json!([-1.2, 0.0, 0.0])
    );
    assert!(!dir.path().join("assets").exists(), "不得自动复制资产");
    let (reopened, summary) = reopen(&target, "重开祖先根另存文件");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    assert_asset_identity(
        &reopened,
        &chair_id(),
        &project.chair,
        "project/assets/chair.glb",
    );
    assert_asset_identity(
        &reopened,
        &table_id(),
        &project.table,
        "project/assets/table.glb",
    );
    assert_snapshots_match(&reopened.snapshot().unwrap(), &snapshot, "祖先根另存重开");
    let second = stage::persist::save_scene_file(&mut session, None, None).expect("另存后无参保存");
    assert_eq!(
        second.document_path,
        stage::storage::resolve_path(&target).unwrap()
    );
    let (reopened_again, _) = reopen(&target, "再次重开祖先根文件");
    assert_snapshots_match(
        &reopened_again.snapshot().unwrap(),
        &snapshot,
        "祖先根再次重开",
    );
}

#[test]
fn save_as_to_same_directory_new_file_keeps_relative_paths_and_reopens() {
    let dir = TestDir::acquire("r5-same-dir");
    let project = create_project(&dir.path().join("project"));
    let mut session = open_project(&project.scene);
    apply_chair_transform(&mut session);
    let snapshot = session.snapshot().unwrap();
    let before = fs::read(&project.scene).unwrap();
    let target = project.root.join("copy.json");
    stage::persist::save_scene_file(&mut session, Some(&target), None)
        .expect("同目录新文件另存应成功");
    assert_eq!(fs::read(&project.scene).unwrap(), before);
    let saved: Value = serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_saved_paths(&saved, "assets/chair.glb", "assets/table.glb");
    let (reopened, summary) = reopen(&target, "重开同目录另存文件");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    assert_asset_identity(&reopened, &chair_id(), &project.chair, "assets/chair.glb");
    assert_asset_identity(&reopened, &table_id(), &project.table, "assets/table.glb");
    assert_snapshots_match(&reopened.snapshot().unwrap(), &snapshot, "同目录另存重开");
}

#[test]
fn missing_placeholder_survives_in_place_and_legal_root_save_as() {
    let dir = TestDir::acquire("r5-missing-placeholder");
    let project = create_project(&dir.path().join("project"));
    let backup_dir = dir.path().join("backup");
    fs::create_dir(&backup_dir).unwrap();
    fs::rename(&project.chair, backup_dir.join("chair.glb")).unwrap();
    let mut session = EditorSession::new(Mode::Edit);
    let summary = open_with_cache(&mut session, &project.scene).expect("缺失资产应打开占位");
    assert!(summary.contains("缺失占位 1"), "{summary}");
    let snapshot = session.snapshot().unwrap();
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    let sibling = other.join("saved.json");
    assert_save_as_rejected(
        &mut session,
        &sibling,
        &project.scene,
        &snapshot,
        "缺失占位同级根",
    );
    stage::persist::save_scene_file(&mut session, None, None).expect("缺失占位原地保存");
    let saved: Value = serde_json::from_str(&fs::read_to_string(&project.scene).unwrap()).unwrap();
    assert_saved_paths(&saved, "assets/chair.glb", "assets/table.glb");
    let (reopened, reopened_summary) = reopen(&project.scene, "重开缺件场景");
    assert!(
        reopened_summary.contains("缺失占位 1"),
        "{reopened_summary}"
    );
    let chair = reopened.asset(&chair_id()).unwrap();
    assert!(chair.missing.is_some());
    assert_eq!(
        chair.relative_path.as_deref(),
        Some(Path::new("assets/chair.glb"))
    );
    assert_eq!(
        chair.path.as_deref(),
        Some(
            stage::storage::resolve_path(&project.chair)
                .unwrap()
                .as_path()
        )
    );
    assert_asset_identity(&reopened, &table_id(), &project.table, "assets/table.glb");
    assert_snapshots_match(&reopened.snapshot().unwrap(), &snapshot, "缺失占位原地保存");
    let target = dir.path().join("saved.json");
    stage::persist::save_scene_file(&mut session, Some(&target), None)
        .expect("缺失占位在祖先授权根下可表达，应允许另存");
    let saved: Value = serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_saved_paths(
        &saved,
        "project/assets/chair.glb",
        "project/assets/table.glb",
    );
    let (reopened_saved, saved_summary) = reopen(&target, "重开祖先根缺件场景");
    assert!(saved_summary.contains("缺失占位 1"), "{saved_summary}");
    let chair = reopened_saved.asset(&chair_id()).unwrap();
    assert!(chair.missing.is_some());
    assert_eq!(
        chair.relative_path.as_deref(),
        Some(Path::new("project/assets/chair.glb"))
    );
    assert_eq!(
        chair.path.as_deref(),
        Some(
            stage::storage::resolve_path(&project.chair)
                .unwrap()
                .as_path()
        )
    );
    assert_asset_identity(
        &reopened_saved,
        &table_id(),
        &project.table,
        "project/assets/table.glb",
    );
    assert_snapshots_match(
        &reopened_saved.snapshot().unwrap(),
        &snapshot,
        "缺失占位祖先根另存",
    );
    assert!(!dir.path().join("assets").exists(), "不得自动复制资产");
}

#[test]
fn moved_project_keeps_missing_free_relative_paths_after_save() {
    let dir = TestDir::acquire("r5-moved-project");
    let project = create_project(&dir.path().join("project"));
    let expected = expected_chair_snapshot(&project.scene);
    let moved = dir.path().join("moved");
    fs::rename(dir.path().join("project"), &moved).unwrap();
    let moved_scene = moved.join("scene.json");
    let moved_chair = moved.join("assets/chair.glb");
    let (mut session, summary) = reopen(&moved_scene, "移动工程应可打开");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    apply_chair_transform(&mut session);
    stage::persist::save_scene_file(&mut session, None, None).expect("移动工程原地保存");
    let saved: Value = serde_json::from_str(&fs::read_to_string(&moved_scene).unwrap()).unwrap();
    assert_saved_paths(&saved, "assets/chair.glb", "assets/table.glb");
    let (reopened, reopened_summary) = reopen(&moved_scene, "重开移动工程");
    assert!(
        reopened_summary.contains("缺失占位 0"),
        "{reopened_summary}"
    );
    assert_asset_identity(&reopened, &chair_id(), &moved_chair, "assets/chair.glb");
    assert_snapshots_match(&reopened.snapshot().unwrap(), &expected, "移动工程保存重开");
}

#[test]
fn cross_root_save_as_failure_keeps_document_for_later_bare_save() {
    let dir = TestDir::acquire("r5-headless-failed-save-as");
    let project = create_project(&dir.path().join("project"));
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    let a = project.scene.clone();
    let before = fs::read(&a).unwrap();
    let expected = expected_chair_snapshot(&a);
    let target = other.join("a.json");
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}\nset chair-a=-1.2,0,0,0,1,1,1\nsave {}\nsave\n",
            a.display(),
            target.display()
        ),
    )
    .unwrap();
    let report_path = dir.path().join("report.json");
    let output = Command::new(stage_exe())
        .args([
            "--headless",
            "--session",
            script.to_str().unwrap(),
            "--report",
            report_path.to_str().unwrap(),
            "--size",
            "1280x720",
            "--mode",
            "edit",
        ])
        .output()
        .expect("运行 stage");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!output.status.success(), "跨根另存应有一行未通过：{stdout}");
    assert!(
        stdout.contains("授权根") || stdout.contains("无法写入"),
        "{stdout}"
    );
    assert!(!target.exists(), "拒绝另存不得创建目标");
    assert_ne!(
        fs::read(&a).unwrap(),
        before,
        "后续无参保存应写入当前文档 A"
    );
    let report: Value = serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);
    assert!(steps[0]["ok"].as_bool().unwrap());
    assert!(steps[1]["ok"].as_bool().unwrap());
    assert!(
        !steps[2]["ok"].as_bool().unwrap(),
        "另存行应失败：{}",
        steps[2]
    );
    assert!(
        steps[3]["ok"].as_bool().unwrap(),
        "后续无参保存应通过：{}",
        steps[3]
    );
    let detail = steps[2]["detail"].as_str().unwrap();
    assert!(
        detail.contains("授权根") || detail.contains("无法写入"),
        "{detail}"
    );
    let (reopened, summary) = reopen(&a, "重开原文档");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    assert_snapshots_match(
        &reopened.snapshot().unwrap(),
        &expected,
        "跨根拒绝后原地保存重开",
    );
    assert!(temp_files(&project.root).is_empty());
    assert!(temp_files(&other).is_empty());
}
