//! P3 R2 回归：预检只豁免当前打开文档、目标磁盘版本保护、默认机位引用与打开视角。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path, process::Command};

use p3_common::{TestDir, create_project, open_project, project_scene_json};
use serde_json::{Value, json};
use stage::{
    camera::{default_view_direction, frame_bounds},
    editor::EditorSession,
    storage,
};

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

fn temp_files(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("读目录")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.') && name.ends_with(".tmp"))
        .collect()
}

fn version_two_json() -> String {
    let mut value: Value = serde_json::from_str(&project_scene_json()).unwrap();
    value["version"] = json!(2);
    serde_json::to_string_pretty(&value).unwrap()
}

fn with_cameras(cameras: Value, default_camera: Value) -> String {
    let mut value: Value = serde_json::from_str(&project_scene_json()).unwrap();
    value["cameras"] = cameras;
    value["default_camera"] = default_camera;
    serde_json::to_string_pretty(&value).unwrap()
}

#[test]
fn failed_open_target_is_not_overwritten_by_save() {
    let dir = TestDir::acquire("r2-failed-open-save");
    let project = create_project(dir.path());
    let a = project.scene.clone();
    let b = project.root.join("newer.json");
    fs::write(&b, version_two_json()).unwrap();
    let b_bytes = fs::read(&b).unwrap();
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}
open {}
save {}
",
            a.display(),
            b.display(),
            b.display()
        ),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    let output = run_session(&script, &report, "edit");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "失败的打开之后不得以 A 覆盖 B：stdout={stdout}\nstderr={stderr}"
    );
    assert_eq!(
        fs::read(&b).unwrap(),
        b_bytes,
        "不支持版本的 B 必须逐字节不变"
    );
    assert!(!report.exists(), "预检拒绝时不应写出报告");
    assert!(temp_files(&project.root).is_empty());
}

#[test]
fn save_to_a_later_input_target_is_rejected() {
    let dir = TestDir::acquire("r2-save-before-open");
    let project = create_project(dir.path());
    let a = project.scene.clone();
    let b = project.root.join("later-input.json");
    fs::write(&b, version_two_json()).unwrap();
    let b_bytes = fs::read(&b).unwrap();
    let script = dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}
save {}
open {}
",
            a.display(),
            b.display(),
            b.display()
        ),
    )
    .unwrap();
    let report = dir.path().join("report.json");
    let output = run_session(&script, &report, "edit");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "保存目标同时是后续输入时必须拒绝：stdout={stdout}\nstderr={stderr}"
    );
    assert_eq!(fs::read(&b).unwrap(), b_bytes, "后续输入 B 必须逐字节不变");
    assert!(!report.exists());

    // 尚不存在的后续输入同样不能被提前写出来。
    let fresh_dir = TestDir::acquire("r2-save-before-open-new");
    let fresh_project = create_project(fresh_dir.path());
    let fresh_b = fresh_project.root.join("future.json");
    let script = fresh_dir.path().join("script.txt");
    fs::write(
        &script,
        format!(
            "open {}
save {}
open {}
",
            fresh_project.scene.display(),
            fresh_b.display(),
            fresh_b.display()
        ),
    )
    .unwrap();
    let report = fresh_dir.path().join("report.json");
    let output = run_session(&script, &report, "edit");
    assert!(!output.status.success(), "尚不存在的后续输入也不得被覆盖");
    assert!(!fresh_b.exists(), "预检拒绝前不得创建保存目标");
}

#[test]
fn repeated_in_place_save_is_accepted() {
    let dir = TestDir::acquire("r2-repeated-save");
    let project = create_project(dir.path());
    let scene = project.scene.display().to_string();
    let script = dir.path().join("script.txt");
    fs::write(&script, format!("open {scene}\nsave\nsave\nsave {scene}\n")).unwrap();
    let report_path = dir.path().join("report.json");
    let output = run_session(&script, &report_path, "edit");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "重复原地保存不应因两个输出同名被拒：stdout={stdout}\nstderr={stderr}"
    );
    let report: Value = serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4, "{report}");
    assert!(
        steps.iter().all(|step| step["ok"].as_bool().unwrap()),
        "{report}"
    );
    assert!(temp_files(&project.root).is_empty());
}

#[test]
fn external_version_two_target_is_not_overwritten_on_save() {
    let dir = TestDir::acquire("r2-disk-version-guard");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    let snapshot = session.snapshot().unwrap();
    let document_path = session.document_path().map(Path::to_path_buf);
    let replacement = version_two_json();
    fs::write(&project.scene, &replacement).unwrap();
    let before = fs::read(&project.scene).unwrap();
    let error = stage::persist::save_scene_file(&mut session, None, None)
        .expect_err("目标磁盘已被换成版本 2，保存必须拒绝覆盖");
    let message = format!("{error:#}");
    assert!(
        message.contains("不支持的场景版本") || message.contains("拒绝覆盖"),
        "{message}"
    );
    assert_eq!(
        fs::read(&project.scene).unwrap(),
        before,
        "版本 2 文件必须保持不变"
    );
    assert_eq!(session.snapshot().unwrap(), snapshot);
    assert_eq!(
        session.document_path().map(Path::to_path_buf),
        document_path
    );
    assert!(temp_files(&project.root).is_empty());

    // 损坏 JSON 同样不能被覆盖。
    fs::write(&project.scene, b"{ not json").unwrap();
    let before = fs::read(&project.scene).unwrap();
    let error = stage::persist::save_scene_file(&mut session, None, None)
        .expect_err("目标磁盘损坏时保存必须拒绝覆盖");
    let message = format!("{error:#}");
    assert!(
        message.contains("解析失败") || message.contains("拒绝覆盖"),
        "{message}"
    );
    assert_eq!(fs::read(&project.scene).unwrap(), before);
    assert!(temp_files(&project.root).is_empty());
}

#[test]
fn default_camera_reference_closure_is_validated() {
    storage::parse_document_text(&project_scene_json()).expect("基准文档有效");

    let cam = json!({
        "id": "cam-1",
        "position": [0.0, 1.8, 5.0],
        "target": [0.0, 0.5, 0.0],
        "fov_y": 45.0
    });

    let missing = with_cameras(json!([cam.clone()]), json!("cam-missing"));
    let error = storage::parse_document_text(&missing).expect_err("缺失默认机位引用必须拒绝");
    let message = format!("{error:#}");
    assert!(
        message.contains("默认机位") || message.contains("不存在") || message.contains("引用"),
        "{message}"
    );

    let duplicate = with_cameras(json!([cam.clone(), cam.clone()]), json!("cam-1"));
    let error = storage::parse_document_text(&duplicate).expect_err("重复机位 ID 必须拒绝");
    assert!(format!("{error:#}").contains("重复"), "{error:#}");

    let none_with_default = with_cameras(json!([]), json!("cam-1"));
    let error =
        storage::parse_document_text(&none_with_default).expect_err("空机位表不能引用默认机位");
    assert!(
        format!("{error:#}").contains("默认机位") || format!("{error:#}").contains("不存在"),
        "{error:#}"
    );

    let bad_fov = with_cameras(
        json!([{"id": "cam-1", "position": [0.0, 1.8, 5.0], "target": [0.0, 0.5, 0.0], "fov_y": 0.0}]),
        json!("cam-1"),
    );
    let error = storage::parse_document_text(&bad_fov).expect_err("FOV 0 必须拒绝");
    let message = format!("{error:#}");
    assert!(
        message.contains("FOV") || message.contains("fov_y"),
        "{message}"
    );

    let no_default = with_cameras(json!([cam]), Value::Null);
    storage::parse_document_text(&no_default).expect("default_camera 为 null 有效");
}

#[test]
fn opening_bad_default_camera_reference_keeps_existing_session() {
    let dir = TestDir::acquire("r2-bad-camera-open");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    let snapshot = session.snapshot().unwrap();
    let document_path = session.document_path().map(Path::to_path_buf);
    let camera = *session.camera();
    let bad = project.root.join("bad-camera.json");
    fs::write(
        &bad,
        with_cameras(
            json!([{"id": "cam-1", "position": [0.0, 1.8, 5.0], "target": [0.0, 0.5, 0.0], "fov_y": 45.0}]),
            json!("missing-cam"),
        ),
    )
    .unwrap();
    let mut cache = stage::asset::AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    let error = stage::persist::open_scene_file(&mut session, &bad, &mut loader)
        .expect_err("默认机位引用缺失时打开必须失败");
    let message = format!("{error:#}");
    assert!(
        message.contains("默认机位") || message.contains("不存在") || message.contains("引用"),
        "{message}"
    );
    assert_eq!(session.snapshot().unwrap(), snapshot);
    assert_eq!(
        session.document_path().map(Path::to_path_buf),
        document_path
    );
    assert_eq!(*session.camera(), camera);
}

#[test]
fn opening_scene_applies_default_camera_view_and_fov() {
    let dir = TestDir::acquire("r2-default-camera-view");
    let project = create_project(dir.path());
    let custom = with_cameras(
        json!([{
            "id": "cam-1",
            "position": [1.5, 2.5, 3.5],
            "target": [0.0, 0.25, 0.0],
            "fov_y": 60.0
        }]),
        json!("cam-1"),
    );
    fs::write(&project.scene, custom).unwrap();
    let session = open_project(&project.scene);
    let camera = session.camera();
    let position_error = camera.position.distance(glam::Vec3::new(1.5, 2.5, 3.5));
    let target_error = camera.target.distance(glam::Vec3::new(0.0, 0.25, 0.0));
    assert!(position_error <= 1e-5, "默认机位位置未恢复：{camera:?}");
    assert!(target_error <= 1e-5, "默认机位目标未恢复：{camera:?}");
    assert!(
        (camera.fov_y_degrees - 60.0).abs() <= 1e-5,
        "默认机位 FOV 未恢复：{camera:?}"
    );
    camera.validate().unwrap();

    // 无默认机位时才按包围盒取景。
    let no_default = with_cameras(Value::Array(Vec::new()), Value::Null);
    fs::write(&project.scene, no_default).unwrap();
    let mut session = EditorSession::new(stage::editor::Mode::Edit);
    let mut cache = stage::asset::AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    stage::persist::open_scene_file(&mut session, &project.scene, &mut loader).unwrap();
    let bounds = session.scene().bounds();
    let expected = frame_bounds(&bounds, 16.0 / 9.0, 45.0, default_view_direction());
    let position_error = session.camera().position.distance(expected.position);
    let target_error = session.camera().target.distance(expected.target);
    assert!(
        position_error <= 1e-4,
        "无默认机位应取景包围盒：{:?}",
        session.camera()
    );
    assert!(target_error <= 1e-4, "无默认机位目标应在包围盒中心");
    assert!((session.camera().fov_y_degrees - 45.0).abs() <= 1e-5);
}
