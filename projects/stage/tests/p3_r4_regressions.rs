//! P3 R4 回归：保存成功/失败分支的输入保护与正常另存、重复保存保留。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path, process::Command};

use glam::Vec3;
use p3_common::{
    Project, TestDir, assert_snapshots_match, create_project, open_project, open_with_cache,
    write_triangle_glb,
};
use serde_json::Value;
use stage::editor::{Command as EditCommand, EditorSession, Mode};
use stage::scene::{AssetId, Transform};

fn stage_exe() -> &'static str {
    env!("CARGO_BIN_EXE_stage")
}

fn run_session(script: &Path, report: &Path) -> std::process::Output {
    Command::new(stage_exe())
        .args([
            "--headless",
            "--session",
            script.to_str().unwrap(),
            "--report",
            report.to_str().unwrap(),
            "--size",
            "1280x720",
            "--mode",
            "edit",
        ])
        .output()
        .expect("运行 stage 无头入口")
}

fn temp_files(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("读目录")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.') && name.ends_with(".tmp"))
        .collect()
}

fn prepare_case(dir: &Path) -> (Project, std::path::PathBuf) {
    let project = create_project(&dir.join("project"));
    let other = dir.join("other");
    fs::create_dir(&other).expect("创建同级 other 目录");
    (project, other)
}

fn assert_rejected(
    script: &Path,
    report: &Path,
    scene: &Path,
    before: &[u8],
    other: &Path,
    label: &str,
) {
    let output = run_session(script, report);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{label}：{stdout}\n{stderr}");
    assert!(stderr.contains("路径冲突"), "{label}：stderr={stderr}");
    assert_eq!(
        fs::read(scene).unwrap(),
        before,
        "{label}：原场景 A 必须逐字节不变"
    );
    assert!(
        !other.join("a.json").exists(),
        "{label}：预检拒绝不得创建 other/a.json"
    );
    assert!(!report.exists(), "{label}：预检拒绝时不应写出报告");
    assert!(
        temp_files(scene.parent().unwrap()).is_empty(),
        "{label}：不得遗留临时文件"
    );
    assert!(
        temp_files(other).is_empty(),
        "{label}：other 不得遗留临时文件"
    );
}

#[test]
fn core_save_as_then_save_and_reopen_is_rejected_before_write() {
    let dir = TestDir::acquire("r4-core-save-as");
    let (project, other) = prepare_case(dir.path());
    let a = project.scene.clone();
    let before = fs::read(&a).unwrap();
    let target = other.join("a.json");
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}\nset chair-a=-1.2,0,0,0,1,1,1\nsave {}\nsave\nopen {}\n",
            a.display(),
            target.display(),
            a.display()
        ),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    assert_rejected(&script, &report, &a, &before, &other, "核心另存反例");
}

#[test]
fn save_as_failure_with_imported_asset_still_protects_original_document() {
    let dir = TestDir::acquire("r4-import-save-as");
    let (project, other) = prepare_case(dir.path());
    let extra = project.root.join("assets/extra.glb");
    write_triangle_glb(&extra, 1.5).unwrap();
    let a = project.scene.clone();
    let before = fs::read(&a).unwrap();
    let target = other.join("a.json");
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}\nasset extra={}\nset chair-a=-1.2,0,0,0,1,1,1\nsave {}\nsave\nopen {}\n",
            a.display(),
            extra.display(),
            target.display(),
            a.display()
        ),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    assert_rejected(&script, &report, &a, &before, &other, "导入资产另存失败");
}

#[test]
fn expected_failed_save_then_save_and_reopen_is_rejected() {
    for with_extra in [false, true] {
        let label = if with_extra { "imported" } else { "plain" };
        let dir = TestDir::acquire(&format!("r4-expected-save-{label}"));
        let (project, other) = prepare_case(dir.path());
        let extra_line = if with_extra {
            let extra = project.root.join("assets/extra.glb");
            write_triangle_glb(&extra, 1.5).unwrap();
            format!("asset extra={}\n", extra.display())
        } else {
            String::new()
        };
        let a = project.scene.clone();
        let before = fs::read(&a).unwrap();
        let target = other.join("a.json");
        let script = dir.path().join("script.txt");
        fs::write(
            &script,
            format!(
                "open {}\n{}set chair-a=-1.2,0,0,0,1,1,1\n!save {}\nsave\nopen {}\n",
                a.display(),
                extra_line,
                target.display(),
                a.display()
            ),
        )
        .unwrap();
        let report = dir.path().join("report.json");
        assert_rejected(
            &script,
            &report,
            &a,
            &before,
            &other,
            &format!("预期失败保存（{label}）"),
        );
    }
}

fn assert_report_ok(report_path: &Path, steps: usize) {
    let report: Value = serde_json::from_str(&fs::read_to_string(report_path).unwrap()).unwrap();
    let actual = report["steps"].as_array().unwrap();
    assert_eq!(actual.len(), steps, "{report}");
    assert!(
        actual.iter().all(|step| step["ok"].as_bool().unwrap()),
        "{report}"
    );
}

fn expected_snapshot(scene: &Path) -> stage::scene::SceneSnapshot {
    let mut session = open_project(scene);
    session
        .apply(EditCommand::SetTransform {
            id: p3_common::instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(-1.2, 0.0, 0.0)),
        })
        .unwrap();
    session.snapshot().unwrap()
}

fn asset_path(document: &Value, id: &str) -> String {
    document["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|asset| asset["id"].as_str() == Some(id))
        .and_then(|asset| asset["path"].as_str())
        .unwrap_or_else(|| panic!("缺少资产 {id}"))
        .to_string()
}

fn assert_reopened_asset(session: &EditorSession, id: &str, file: &Path, relative: &str) {
    let asset_id = AssetId::new(id).unwrap();
    let entry = session.asset(&asset_id).expect("资产条目");
    assert!(entry.missing.is_none(), "资产 {id} 应为已加载而非缺失占位");
    assert_eq!(
        entry.relative_path.as_deref(),
        Some(Path::new(relative)),
        "资产 {id} 相对路径"
    );
    assert_eq!(
        entry.path.as_deref(),
        Some(stage::storage::resolve_path(file).unwrap().as_path()),
        "资产 {id} 应指向原资产"
    );
}

#[test]
fn normal_save_as_still_succeeds() {
    let dir = TestDir::acquire("r4-normal-save-as");
    let project = create_project(&dir.path().join("project"));
    let a = project.scene.clone();
    let before = fs::read(&a).unwrap();
    let target = project.root.join("copy.json");
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}\nset chair-a=-1.2,0,0,0,1,1,1\nsave {}\n",
            a.display(),
            target.display()
        ),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    let output = run_session(&script, &report);
    assert!(
        output.status.success(),
        "同目录正常另存应通过：stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_report_ok(&report, 3);
    assert_eq!(fs::read(&a).unwrap(), before, "另存不应改写原场景 A");
    let saved: Value = serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(
        saved["objects"][2]["translation"],
        serde_json::json!([-1.2, 0.0, 0.0])
    );
    assert_eq!(asset_path(&saved, "chair"), "assets/chair.glb");
    assert_eq!(asset_path(&saved, "table"), "assets/table.glb");
    let mut reopened = EditorSession::new(Mode::Edit);
    let summary = open_with_cache(&mut reopened, &target).expect("重开同目录另存文件");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    assert_reopened_asset(&reopened, "chair", &project.chair, "assets/chair.glb");
    assert_reopened_asset(&reopened, "table", &project.table, "assets/table.glb");
    assert_snapshots_match(
        &reopened.snapshot().unwrap(),
        &expected_snapshot(&a),
        "同目录另存重开",
    );
    assert!(temp_files(&project.root).is_empty());
}

#[test]
fn save_as_then_bare_save_without_reopen_still_succeeds() {
    let dir = TestDir::acquire("r4-save-as-then-save");
    let project = create_project(&dir.path().join("project"));
    let a = project.scene.clone();
    let before = fs::read(&a).unwrap();
    let target = dir.path().join("saved.json");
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
    let report = dir.path().join("report.json");
    let output = run_session(&script, &report);
    assert!(
        output.status.success(),
        "祖先根另存后无参保存应通过：stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_report_ok(&report, 4);
    assert_eq!(
        fs::read(&a).unwrap(),
        before,
        "另存成功后无参保存写向新根副本"
    );
    assert!(target.exists());
    let saved: Value = serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(asset_path(&saved, "chair"), "project/assets/chair.glb");
    assert_eq!(asset_path(&saved, "table"), "project/assets/table.glb");
    let mut reopened = EditorSession::new(Mode::Edit);
    let summary = open_with_cache(&mut reopened, &target).expect("重开祖先根另存文件");
    assert!(summary.contains("缺失占位 0"), "{summary}");
    assert_reopened_asset(
        &reopened,
        "chair",
        &project.chair,
        "project/assets/chair.glb",
    );
    assert_reopened_asset(
        &reopened,
        "table",
        &project.table,
        "project/assets/table.glb",
    );
    assert_snapshots_match(
        &reopened.snapshot().unwrap(),
        &expected_snapshot(&a),
        "祖先根另存后无参保存重开",
    );
    assert!(temp_files(dir.path()).is_empty());
    assert!(temp_files(&project.root).is_empty());
    assert!(temp_files(&project.root.join("assets")).is_empty());
}
