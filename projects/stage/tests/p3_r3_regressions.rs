//! P3 R3 回归：脚本 I/O 预检的时序豁免、已有文档保存与父目录缺失判定。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path, process::Command};

use p3_common::{TestDir, create_project, project_scene_json};
use serde_json::Value;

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

#[test]
fn late_open_after_in_place_save_is_rejected_even_with_second_save() {
    let dir = TestDir::acquire("r3-late-open-second-save");
    let project = create_project(dir.path());
    let a = project.scene.clone();
    let before = fs::read(&a).unwrap();
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}\nset chair-a=-1.2,0,0,0,1,1,1\nsave\nopen {}\nsave\n",
            a.display(),
            a.display()
        ),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    let output = run_session(&script, &report);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "第二次保存不得追溯豁免后续同名输入：stdout={stdout}\nstderr={stderr}"
    );
    assert!(stderr.contains("路径冲突"), "stderr={stderr}");
    assert_eq!(fs::read(&a).unwrap(), before, "后续输入 A 必须逐字节不变");
    assert!(!report.exists(), "预检拒绝时不应写出报告");
    assert!(temp_files(&project.root).is_empty());
}

#[test]
fn repeated_in_place_save_still_succeeds() {
    let dir = TestDir::acquire("r3-repeated-save-ok");
    let project = create_project(dir.path());
    let a = project.scene.display().to_string();
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!("open {a}\nset chair-a=-1.2,0,0,0,1,1,1\nsave\nsave\nsave {a}\n"),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    let output = run_session(&script, &report);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "正常原地重复保存应成功：stdout={stdout}\nstderr={stderr}"
    );
    let saved: Value = serde_json::from_str(&fs::read_to_string(&report).unwrap()).unwrap();
    let steps = saved["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 5, "{saved}");
    assert!(
        steps.iter().all(|step| step["ok"].as_bool().unwrap()),
        "{saved}"
    );
    assert_ne!(
        fs::read_to_string(&project.scene).unwrap(),
        project_scene_json()
    );
    assert!(temp_files(&project.root).is_empty());
}

#[test]
fn missing_parent_save_failure_does_not_mark_current_document() {
    let dir = TestDir::acquire("r3-missing-parent");
    let project = create_project(dir.path());
    let a = project.scene.clone();
    let before = fs::read(&a).unwrap();
    let missing_parent = project.root.join("missing-dir");
    let missing_target = missing_parent.join("a.json");
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}\nset chair-a=-1.2,0,0,0,1,1,1\nsave {}\nsave\nopen {}\n",
            a.display(),
            missing_target.display(),
            a.display()
        ),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    let output = run_session(&script, &report);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "父目录缺失的保存失败不得把目标记为当前文档：stdout={stdout}\nstderr={stderr}"
    );
    assert!(stderr.contains("路径冲突"), "stderr={stderr}");
    assert_eq!(fs::read(&a).unwrap(), before, "原场景 A 必须逐字节不变");
    assert!(!report.exists(), "预检拒绝时不应写出报告");
    assert!(!missing_parent.exists(), "预检拒绝不得创建缺失目录");
    assert!(temp_files(&project.root).is_empty());
}
