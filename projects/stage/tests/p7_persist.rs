//! P7 A73：保存后更换测试时钟并在独立进程重开，保留作者昼夜设置、手动灯与默认机位；
//! 运行模式始终取当前宿主时间，旧开发固定时刻不恢复，文件字节在打开前后不变。

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command as ProcessCommand,
};

use serde_json::{Value, json};
use stage::{
    asset::AssetCache,
    editor::{Command, EditorSession, Mode, parse_script, run_script_with_host},
    environment::{DaylightEval, LocalTimeSample},
    persist::FileHost,
    scene::DaylightPreset,
    storage::sha256_hex,
};

#[path = "p5_common/mod.rs"]
mod common;

const CHILD_ENV: &str = "STAGE_P7_PERSIST_CHILD";
const DIR_ENV: &str = "STAGE_P7_PERSIST_DIR";
const TEST_NAME: &str =
    "saved_daylight_settings_survive_clock_change_and_reopen_without_old_fixed_time";

fn sample(text: &str) -> LocalTimeSample {
    LocalTimeSample::parse(text).expect("时间规格应有效")
}

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn acquire(label: &str) -> Self {
        let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        root.pop();
        root.pop();
        let path = root
            .join("workspace/tests/stage/P7/unit")
            .join(format!("{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("创建 P7 单测目录");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn seed_project(dir: &Path) -> PathBuf {
    let assets = dir.join("assets");
    fs::create_dir_all(&assets).expect("创建资产目录");
    common::write_triangle_glb(&assets.join("tri.glb"), 0.5).expect("写三角面 GLB");
    let document = json!({
        "version": 1,
        "assets": [{"id": "tri", "path": "assets/tri.glb"}],
        "objects": [{
            "id": "orb",
            "name": "目标",
            "asset": "tri",
            "parent": null,
            "translation": [0.0, 0.5, -1.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0],
            "visible": true,
            "locked": false
        }],
        "lights": [{
            "id": "lamp",
            "kind": "point",
            "color": [1.0, 0.8, 0.6],
            "intensity": 12.0,
            "enabled": true,
            "cast_shadow": true,
            "position": [1.0, 2.0, 3.0],
            "direction": [0.0, -1.0, 0.0],
            "range": 10.0,
            "inner_angle_deg": 20.0,
            "outer_angle_deg": 35.0,
            "shadow_bias": 0.0001,
            "shadow_normal_bias": 0.001,
            "shadow_bias_mode": "linear"
        }],
        "environment": {
            "exposure": 1.2,
            "daylight": {"enabled": true, "preset": "demo_cycle"}
        },
        "cameras": [{
            "id": "cam-main",
            "position": [0.0, 1.5, 4.0],
            "target": [0.0, 0.5, 0.0],
            "fov_y": 45.0
        }],
        "default_camera": "cam-main"
    });
    let scene = dir.join("scene.json");
    fs::write(&scene, serde_json::to_string_pretty(&document).unwrap()).expect("写种子场景");
    scene
}

fn run_script_expect_ok(session: &mut EditorSession, script: &str) -> Vec<(String, String)> {
    let lines = parse_script(script).expect("脚本应可解析");
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    let mut host = FileHost;
    let outcomes = run_script_with_host(session, &lines, &mut loader, (1280, 720), &mut host);
    let failures: Vec<String> = outcomes
        .iter()
        .filter(|outcome| !outcome.ok)
        .map(|outcome| {
            format!(
                "第 {} 行 {}：{}",
                outcome.line, outcome.source, outcome.detail
            )
        })
        .collect();
    assert!(
        failures.is_empty(),
        "脚本存在失败步骤：\n{}",
        failures.join("\n")
    );
    outcomes
        .into_iter()
        .map(|outcome| (outcome.source, outcome.detail))
        .collect()
}

fn child_round() {
    let dir = PathBuf::from(env::var(DIR_ENV).expect("子进程需要工程目录"));
    let scene = dir.join("scene.json");
    let host_b = sample("2026-12-31T23:00:00.000-05:00");
    let old_fixed = sample("2026-01-01T06:30:00.000Z");
    let expected_b = DaylightEval::evaluate(DaylightPreset::DemoCycle, &host_b);
    let expected_old = DaylightEval::evaluate(DaylightPreset::DemoCycle, &old_fixed);

    let mut session = EditorSession::new(Mode::Edit);
    session.set_host_time_sample(host_b).unwrap();
    // 模拟旧进程遗留的固定时刻；打开场景必须清除它。
    session
        .apply(Command::ViewSetFixedTime {
            time: Some(old_fixed),
        })
        .unwrap();
    assert_eq!(session.fixed_time_sample(), Some(old_fixed));

    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    stage::persist::open_scene_file(&mut session, &scene, &mut loader).expect("子进程打开场景");
    assert!(
        session.fixed_time_sample().is_none(),
        "打开场景应清除旧固定时刻"
    );
    assert_eq!(
        session.host_time_sample(),
        Some(host_b),
        "打开场景保留宿主采样"
    );
    assert_eq!(session.effective_time_source().label(), "实时");
    assert_eq!(session.effective_time_sample(), Some(host_b));
    assert_eq!(
        (session.history().undo_len(), session.history().redo_len()),
        (0, 0)
    );
    let config = session.lighting_config();
    assert!(config.daylight_enabled(), "作者自动昼夜设置应保留");
    assert_eq!(config.lights.len(), 2, "作者手动灯应保留两盏");
    assert_eq!(config.lights[0].id, "lamp");
    assert_eq!(config.lights[0].intensity, 12.0);
    assert_eq!(config.lights[1].id, "fill");
    assert_eq!(config.lights[1].intensity, 4.0);
    assert_eq!(
        config
            .environment
            .as_ref()
            .unwrap()
            .daylight
            .unwrap()
            .preset,
        DaylightPreset::DemoCycle
    );
    assert!(
        config.lights.iter().all(|light| light.id != "daylight"),
        "合成光不得写回作者灯光表"
    );

    let outputs = run_script_expect_ok(
        &mut session,
        r#"
assert-fixed-time none
assert-host-time 2026-12-31T23:00:00.000-05:00
assert-effective-time 2026-12-31T23:00:00.000-05:00
assert-daylight-enabled true
daylight-report
fixed-time 06:30
assert-effective-time 2026-01-01T06:30:00.000Z
mode run
assert-fixed-time none
assert-effective-time 2026-12-31T23:00:00.000-05:00
!fixed-time 06:30
snapshot
"#,
    );
    let daylight_report = outputs
        .iter()
        .find(|(source, _)| source == "daylight-report")
        .map(|(_, detail)| detail.clone())
        .expect("应有 daylight-report 输出");
    let snapshot = outputs
        .iter()
        .find(|(source, _)| source == "snapshot")
        .map(|(_, detail)| detail.clone())
        .expect("应有 snapshot 输出");
    assert_eq!(session.effective_time_sample(), Some(host_b));
    assert_eq!(session.effective_time_source().label(), "实时");
    assert!(session.fixed_time_sample().is_none());
    assert_eq!(session.mode(), Mode::Run);
    assert!(daylight_report.contains("自动=开 预设=demo_cycle"));
    assert!(daylight_report.contains("2026-12-31T23:00:00.000-05:00"));
    assert!(!daylight_report.contains("06:30"));
    assert!(snapshot.contains("计时=实时 时间=2026-12-31T23:00:00.000-05:00 自动=开(demo_cycle)"));
    assert!(!snapshot.contains("2026-01-01T06:30"));

    let bytes = fs::read(&scene).expect("读场景文件");
    let document_sha256 = sha256_hex(&bytes);
    let document: Value = serde_json::from_slice(&bytes).expect("场景 JSON");
    assert_eq!(
        document["environment"]["daylight"],
        json!({"enabled": true, "preset": "demo_cycle"}),
        "保存后的 daylight 只含开关与预设"
    );
    let environment = document["environment"].as_object().expect("环境对象");
    assert!(
        environment.get("fixed_time").is_none()
            && environment.get("time").is_none()
            && environment.get("host_time").is_none(),
        "环境不得写入任何时间样本：{environment:?}"
    );
    let light_ids: Vec<String> = document["lights"]
        .as_array()
        .expect("灯光数组")
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(light_ids, vec!["lamp", "fill"]);

    let report = json!({
        "host_time": session.host_time_sample().map(|time| time.format()),
        "fixed_time": session.fixed_time_sample().map(|time| time.format()),
        "effective_source": session.effective_time_source().label(),
        "effective_time": session.effective_time_sample().map(|time| time.format()),
        "mode": session.mode().label(),
        "daylight_enabled": config.daylight_enabled(),
        "environment_daylight": document["environment"]["daylight"],
        "light_ids": light_ids,
        "lighting_ignored": config.ignored.iter().map(|entry| entry.reason.clone()).collect::<Vec<_>>(),
        "history": [session.history().undo_len(), session.history().redo_len()],
        "document_sha256": document_sha256,
        "daylight_report": daylight_report,
        "snapshot": snapshot,
        "expected_b": {
            "time": host_b.format(),
            "intensity": expected_b.intensity,
            "kelvin": expected_b.kelvin,
            "direction": expected_b.direction,
        },
        "expected_old": {
            "time": old_fixed.format(),
            "intensity": expected_old.intensity,
            "kelvin": expected_old.kelvin,
            "direction": expected_old.direction,
        },
    });
    fs::write(
        dir.join("child.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .expect("写子进程报告");
}

#[test]
fn saved_daylight_settings_survive_clock_change_and_reopen_without_old_fixed_time() {
    if env::var(CHILD_ENV).is_ok() {
        child_round();
        return;
    }
    let dir = ScratchDir::acquire("a73-persist");
    let scene = seed_project(dir.path());

    let mut session = EditorSession::new(Mode::Edit);
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    stage::persist::open_scene_file(&mut session, &scene, &mut loader).expect("父进程打开种子");
    assert!(session.lighting_config().daylight_enabled());
    assert_eq!(session.lighting_config().lights.len(), 1);

    let parent_script = r#"
fixed-time 06:30
host-time 2026-06-01T10:00:00.000+08:00
assert-daylight-enabled true
assert-effective-time 2026-01-01T06:30:00.000Z
assert-fixed-time 06:30
light-add id=fill kind=point color=0.4,0.6,1.0 intensity=4.0 position=-1.0,2.0,0.0 cast_shadow=true
assert-daylight-enabled true
assert-fixed-time 06:30
daylight-report
"#;
    let outputs = run_script_expect_ok(&mut session, parent_script);
    let report_line = outputs
        .iter()
        .find(|(source, _)| source == "daylight-report")
        .map(|(_, detail)| detail.clone())
        .expect("父进程应有 daylight-report");
    assert!(report_line.contains("2026-01-01T06:30:00.000Z"));
    assert_eq!(session.history().undo_len(), 1, "仅 light-add 记一条历史");
    let config = session.lighting_config();
    assert_eq!(config.lights.len(), 2);
    assert_eq!(config.lights[0].id, "lamp");
    assert_eq!(config.lights[1].id, "fill");

    let saved = stage::persist::save_scene_file(&mut session, None, None).expect("保存场景");
    let parent_sha = saved.outcome.sha256_after.clone();
    let first_save = fs::read(&scene).expect("读保存后场景");
    let again = stage::persist::save_scene_file(&mut session, None, None).expect("再次保存");
    assert_eq!(
        again.outcome.sha256_after, parent_sha,
        "再次保存应字节级稳定"
    );
    assert_eq!(fs::read(&scene).expect("读二次保存"), first_save);
    let document: Value = serde_json::from_slice(&first_save).expect("保存后 JSON");
    assert_eq!(
        document["environment"]["daylight"],
        json!({"enabled": true, "preset": "demo_cycle"})
    );
    assert_eq!(
        document["environment"]["daylight"]
            .as_object()
            .unwrap()
            .len(),
        2,
        "daylight 对象只能有 enabled 与 preset"
    );
    assert_eq!(document["default_camera"], json!("cam-main"));
    let text = String::from_utf8(first_save.clone()).unwrap();
    assert!(!text.contains("06:30"), "保存文件不得包含开发固定时刻");
    assert!(!text.contains("host_time"), "保存文件不得包含宿主时间字段");
    assert!(!text.contains("fixed_time"), "保存文件不得包含固定时刻字段");

    let exe = env::current_exe().expect("取测试二进制路径");
    let output = ProcessCommand::new(&exe)
        .args(["--exact", TEST_NAME, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        .env(DIR_ENV, dir.path())
        .output()
        .expect("启动重开子进程");
    assert!(
        output.status.success(),
        "重开子进程失败：\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let child_text = fs::read_to_string(dir.path().join("child.json")).expect("读子进程报告");
    let child: Value = serde_json::from_str(&child_text).expect("子进程报告 JSON");

    assert_eq!(
        child["host_time"],
        json!("2026-12-31T23:00:00.000-05:00"),
        "新进程宿主时间应为更换后的测试时钟"
    );
    assert_eq!(child["fixed_time"], Value::Null, "旧固定时刻不得恢复");
    assert_eq!(child["effective_source"], json!("实时"));
    assert_eq!(
        child["effective_time"],
        json!("2026-12-31T23:00:00.000-05:00"),
        "有效时间应为新宿主时间而非旧固定时刻"
    );
    assert_eq!(child["mode"], json!("运行模式"));
    assert_eq!(child["daylight_enabled"], json!(true));
    assert_eq!(
        child["environment_daylight"],
        json!({"enabled": true, "preset": "demo_cycle"}),
        "保存的作者昼夜设置必须保留"
    );
    assert_eq!(child["light_ids"], json!(["lamp", "fill"]));
    assert_eq!(child["lighting_ignored"], json!([]));
    assert_eq!(child["history"], json!([0, 0]));
    assert_eq!(
        child["document_sha256"],
        json!(parent_sha),
        "打开与运行模式切换不得改写文件字节"
    );
    assert_eq!(child["document_sha256"], json!(sha256_hex(&first_save)));
    let snapshot = child["snapshot"].as_str().unwrap();
    assert!(
        snapshot.contains("计时=实时 时间=2026-12-31T23:00:00.000-05:00 自动=开(demo_cycle)"),
        "{snapshot}"
    );
    let daylight_report = child["daylight_report"].as_str().unwrap();
    assert!(daylight_report.contains("自动=开 预设=demo_cycle"));
    assert!(daylight_report.contains("2026-12-31T23:00:00.000-05:00"));
    assert!(!daylight_report.contains("06:30"));
    let intensity_b = child["expected_b"]["intensity"].as_f64().unwrap();
    let intensity_old = child["expected_old"]["intensity"].as_f64().unwrap();
    assert!(
        (intensity_b - intensity_old).abs() > 0.5,
        "新宿主时刻与旧固定时刻的求值应有显著差异：{intensity_b} vs {intensity_old}"
    );
    assert!(
        daylight_report.contains(&format!("强度={:.6}", intensity_b as f32)),
        "报告应使用新宿主时刻求值：{daylight_report}"
    );
    println!(
        "A73 重开：文档 {} 未变；旧固定 {} 不再生效；新宿主 {} 求值 强度={:.3} 色温={:.1}",
        parent_sha,
        child["expected_old"]["time"],
        child["effective_time"],
        intensity_b,
        child["expected_b"]["kelvin"].as_f64().unwrap()
    );
}
