//! P3 无头入口脚本：open/save/relink 宿主接线与运行模式保存拒绝。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path, process::Command};

use p3_common::{TestDir, create_project};
use serde_json::{Value, json};

fn stage_exe() -> &'static str {
    env!("CARGO_BIN_EXE_stage")
}

fn run_session(script: &Path, report: &Path, mode: &str) -> std::process::Output {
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
            mode,
        ])
        .output()
        .expect("运行 stage 无头入口")
}

#[test]
fn run_mode_script_open_and_rejected_save_keeps_files_untouched() {
    let dir = TestDir::acquire("a33-cli-run");
    let project = create_project(dir.path());
    let old_bytes = fs::read(&project.scene).unwrap();
    let script = dir.path().join("run-mode.txt");
    fs::write(
        &script,
        format!("open {}\n!save\nassert-count 4\n", project.scene.display()),
    )
    .unwrap();
    let report_path = dir.path().join("report.json");
    let output = run_session(&script, &report_path, "run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "运行模式脚本应通过（含预期拒绝）：status={:?}\nstdout:\n{stdout}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("已按预期拒绝"), "{stdout}");
    assert!(
        stdout.contains("运行模式拒绝执行编辑命令「保存场景」"),
        "{stdout}"
    );
    let report: Value = serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert!(steps[0]["ok"].as_bool().unwrap());
    assert!(steps[1]["ok"].as_bool().unwrap());
    assert!(
        steps[1]["detail"]
            .as_str()
            .unwrap()
            .contains("运行模式拒绝执行编辑命令「保存场景」")
    );
    assert_eq!(
        fs::read(&project.scene).unwrap(),
        old_bytes,
        "运行模式拒绝保存后磁盘文件不变"
    );
    assert!(
        !fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with(".scene.json.") && name.ends_with(".tmp")
            }),
        "不得遗留临时文件"
    );
}

#[test]
fn edit_mode_script_opens_edits_saves_and_reports_state() {
    let dir = TestDir::acquire("a33-cli-edit");
    let project = create_project(dir.path());
    let script = dir.path().join("edit-mode.txt");
    fs::write(
        &script,
        format!(
            "open {}\nselect chair-a\nset chair-a=-2.5,0.25,0,0,1,1,1\nsave\nassert-order chair-b layout chair-a table-top\nassert-asset-path chair=assets/chair.glb\nassert-asset-missing chair false\nsnapshot\n",
            project.scene.display()
        ),
    )
    .unwrap();
    let report_path = dir.path().join("report.json");
    let output = run_session(&script, &report_path, "edit");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "编辑模式脚本应通过：status={:?}\nstdout:\n{stdout}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("已保存场景"), "{stdout}");
    assert!(stdout.contains("SHA-256 前="), "{stdout}");
    let report: Value = serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    let steps = report["steps"].as_array().unwrap();
    assert!(
        steps.iter().all(|step| step["ok"].as_bool().unwrap()),
        "{report}"
    );
    let saved: Value = serde_json::from_str(&fs::read_to_string(&project.scene).unwrap()).unwrap();
    assert_eq!(saved["objects"][2]["translation"], json!([-2.5, 0.25, 0.0]));
    let final_state = report["final"].as_str().unwrap();
    assert!(final_state.contains("选择=[\"chair-a\"]"), "{final_state}");
    assert!(
        final_state.contains("资产=[chair=assets/chair.glb；table=assets/table.glb]"),
        "{final_state}"
    );
    assert!(
        final_state.contains("对象顺序=[chair-b,layout,chair-a,table-top]"),
        "{final_state}"
    );
    // 选择只在运行时摘要里，不进入磁盘文档。
    assert!(saved.get("selection").is_none());
    assert!(saved.get("history").is_none());
}
