//! P7 A72：自动昼夜曲线、合成光不覆盖手动灯、关闭自动后与时间无关、脚本动词与断言。

use serde_json::json;
use stage::{
    cli::{Command as CliCommand, parse_args},
    editor::{EditorSession, Mode, parse_script, run_script, state_summary},
    environment::{DaylightEval, LocalTimeSample, resolve_lighting, resolve_lighting_at},
    scene::{DaylightDesc, DaylightPreset, EnvironmentDesc, interpret},
};

#[path = "p5_common/mod.rs"]
mod common;

fn sample(text: &str) -> LocalTimeSample {
    LocalTimeSample::parse(text).expect("时间规格应有效")
}

fn eval(text: &str) -> DaylightEval {
    DaylightEval::evaluate(DaylightPreset::DemoCycle, &sample(text))
}

fn dummy_loader(
    _path: &std::path::Path,
) -> anyhow::Result<std::sync::Arc<stage::asset::AssetData>> {
    anyhow::bail!("本测试脚本不加载资产")
}

fn run_lines(session: &mut EditorSession, lines: &[stage::editor::ScriptLine]) -> Vec<String> {
    let mut loader = dummy_loader;
    let outcomes = run_script(session, lines, &mut loader, (1280, 720));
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
        "时间/昼夜脚本存在失败步骤：\n{}",
        failures.join("\n")
    );
    outcomes
        .into_iter()
        .map(|outcome| format!("{} => {}", outcome.source, outcome.detail))
        .collect()
}

#[test]
fn daylight_only_appends_synthetic_light_when_enabled_and_time_is_available() {
    let manual = json!([
        {
            "id": "lamp",
            "kind": "point",
            "color": [1.0, 0.8, 0.6],
            "intensity": 12.0,
            "position": [1.0, 2.0, 3.0],
            "cast_shadow": true
        },
        {
            "id": "sun",
            "kind": "directional",
            "color": [1.0, 1.0, 1.0],
            "intensity": 2.0,
            "direction": [0.0, -1.0, 0.0]
        }
    ]);
    let legacy = interpret(&manual, &json!({}));
    let manual_frame = resolve_lighting(&legacy, None);
    assert_eq!(manual_frame.lights.len(), 2);

    // 缺省旧环境：即使给出时间样本，也没有合成光、求值结果不变。
    let legacy_at_time = resolve_lighting_at(&legacy, None, Some(&sample("12:00")));
    assert_eq!(legacy_at_time, manual_frame);
    assert!(legacy_at_time.daylight.is_none());

    // 显式关闭自动：时间变化不改变手动灯。
    let disabled = interpret(
        &manual,
        &json!({"daylight": {"enabled": false, "preset": "demo_cycle"}}),
    );
    assert!(disabled.is_lit(), "手动灯仍应走光照路径");
    let disabled_base = resolve_lighting(&disabled, None);
    for text in ["06:30", "12:00", "18:30", "23:00"] {
        let frame = resolve_lighting_at(&disabled, None, Some(&sample(text)));
        assert_eq!(frame, disabled_base, "自动关闭时 {text} 不应改变帧参数");
        assert!(frame.daylight.is_none());
        assert_eq!(frame.lights.len(), 2);
    }

    // 开启自动但尚无时间样本：不追加合成光，旧调用路径也不读时间。
    let enabled = interpret(
        &manual,
        &json!({"daylight": {"enabled": true, "preset": "demo_cycle"}}),
    );
    let enabled_no_sample = resolve_lighting(&enabled, None);
    assert_eq!(enabled_no_sample.lights.len(), 2);
    assert!(enabled_no_sample.daylight.is_none());

    let times = ["06:30", "12:00", "18:30", "23:00"];
    let evals: Vec<DaylightEval> = times.iter().map(|text| eval(text)).collect();
    let mut intensities = Vec::new();
    let mut kelvins = Vec::new();
    for (text, expected) in times.iter().zip(&evals) {
        let frame = resolve_lighting_at(&enabled, None, Some(&sample(text)));
        assert_eq!(frame.lights.len(), 3, "{text} 应在手动灯后追加合成光");
        for (actual, base) in frame.lights[..2].iter().zip(&manual_frame.lights) {
            assert_eq!(actual, base, "{text} 不得改写手动灯");
        }
        let synthetic = &frame.lights[2];
        assert_eq!(synthetic.id, "daylight");
        assert_eq!(synthetic.kind, stage::scene::LightKind::Directional);
        assert!(synthetic.enabled);
        assert!(!synthetic.cast_shadow, "合成光不投实时阴影");
        assert_eq!(synthetic.color, expected.color);
        assert!((synthetic.intensity - expected.intensity).abs() < 1e-6);
        assert_eq!(synthetic.direction, expected.direction);
        assert_eq!(frame.daylight.as_ref(), Some(expected));
        assert!(synthetic.direction.iter().all(|value| value.is_finite()));
        assert!(synthetic.direction[1] < 0.0, "方向始终向下");
        let length = synthetic
            .direction
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        assert!((length - 1.0).abs() < 1e-5, "{text} 方向应归一化：{length}");
        assert!(
            synthetic
                .color
                .iter()
                .all(|channel| channel.is_finite() && (0.0..=1.0).contains(channel)),
            "{text} 颜色通道应有限且在 0..1"
        );
        intensities.push(expected.intensity);
        kelvins.push(expected.kelvin);
    }
    let (dawn, noon, dusk, night) = (&evals[0], &evals[1], &evals[2], &evals[3]);
    assert!(noon.intensity > dawn.intensity);
    assert!(dawn.intensity > dusk.intensity);
    assert!(dusk.intensity > night.intensity);
    assert!(night.intensity >= 0.18 && night.intensity < 0.19);
    assert!((noon.intensity - 3.5).abs() < 1e-4);
    assert!(dawn.kelvin < dusk.kelvin && dusk.kelvin < noon.kelvin && noon.kelvin < night.kelvin);
    assert!(dawn.direction[0] < -0.5 && dusk.direction[0] > 0.5);
    assert!(noon.direction[1] < -0.9);
    assert!(dawn.elevation_deg > 0.0 && dusk.elevation_deg < 0.0);
    assert!((noon.elevation_deg - 70.0).abs() < 1e-3);
    // 四个时刻的强度与色温值应互不相同，便于肉眼与像素区分。
    for window in intensities.windows(2) {
        assert!((window[0] - window[1]).abs() > 0.1);
    }
    assert!(
        kelvins
            .iter()
            .all(|value| value.is_finite() && *value > 2000.0)
    );
}

#[test]
fn script_time_verbs_run_and_report_state_without_touching_history() {
    let mut session = EditorSession::new(Mode::Edit);
    let before = eval("2026-12-31T23:59:59.000Z");
    let after = eval("2027-01-01T00:00:00.000Z");
    let dawn = eval("06:30");
    let script = format!(
        r#"
env-set daylight=true
assert-daylight-enabled true
light-add id=lamp kind=point color=1.0,0.8,0.6 intensity=12.0 position=1.0,2.0,3.0 cast_shadow=true
host-time 2026-12-31T23:59:59.000Z
assert-host-time 2026-12-31T23:59:59.000Z
assert-effective-time 2026-12-31T23:59:59.000Z
daylight-report
assert-daylight-intensity {:.6} 0.001
assert-daylight-kelvin {:.6} 0.05
assert-daylight-direction {:.6},{:.6},{:.6} 0.0005
host-time 2027-01-01T00:00:00.000Z
assert-effective-time 2027-01-01T00:00:00.000Z
assert-daylight-intensity {:.6} 0.001
assert-daylight-direction {:.6},{:.6},{:.6} 0.0005
fixed-time 06:30
assert-fixed-time 06:30
assert-effective-time 2026-01-01T06:30:00.000Z
assert-daylight-intensity {:.6} 0.001
assert-daylight-kelvin {:.6} 0.05
fixed-time live
assert-fixed-time none
assert-effective-time 2027-01-01T00:00:00.000Z
mode run
!fixed-time 06:30
assert-fixed-time none
assert-effective-time 2027-01-01T00:00:00.000Z
snapshot
"#,
        before.intensity,
        before.kelvin,
        before.direction[0],
        before.direction[1],
        before.direction[2],
        after.intensity,
        after.direction[0],
        after.direction[1],
        after.direction[2],
        dawn.intensity,
        dawn.kelvin,
    );
    let lines = parse_script(&script).expect("时间与昼夜脚本应可解析");
    let outputs = run_lines(&mut session, &lines);
    assert!(
        outputs.iter().any(|line| line.starts_with(
            "daylight-report => 自动=开 预设=demo_cycle 时间=2026-12-31T23:59:59.000Z"
        )),
        "daylight-report 应包含当前时间与参数：{outputs:?}"
    );
    let snapshot = outputs
        .iter()
        .find(|line| line.starts_with("snapshot =>"))
        .expect("snapshot 应输出状态摘要");
    assert!(snapshot.contains("计时=实时"), "{snapshot}");
    assert!(
        snapshot.contains("时间=2027-01-01T00:00:00.000Z"),
        "{snapshot}"
    );
    assert!(snapshot.contains("自动=开(demo_cycle)"), "{snapshot}");
    assert!(session.host_time_sample() == Some(sample("2027-01-01T00:00:00.000Z")));
    assert!(session.fixed_time_sample().is_none());
    assert_eq!(session.mode(), Mode::Run);
    assert_eq!(
        session.history().undo_len(),
        2,
        "light-add 与 env-set 记两条历史；host-time/fixed-time/mode 不记历史"
    );
    let summary = state_summary(&session);
    for expected in ["计时=", "时间=", "自动="] {
        assert!(summary.contains(expected), "{summary}");
    }
}

#[test]
fn disabled_daylight_keeps_manual_lights_and_reports_manual_state() {
    let mut session = EditorSession::new(Mode::Edit);
    let script = r#"
light-add id=lamp kind=point color=1.0,0.8,0.6 intensity=12.0 position=1.0,2.0,3.0 cast_shadow=true
env-set daylight=false
assert-daylight-enabled false
host-time 2026-06-01T12:00:00.000Z
daylight-report
snapshot
host-time 2026-06-01T23:00:00.000Z
assert-effective-time 2026-06-01T23:00:00.000Z
daylight-report
"#;
    let lines = parse_script(script).expect("脚本应可解析");
    let outputs = run_lines(&mut session, &lines);
    let reports: Vec<&String> = outputs
        .iter()
        .filter(|line| line.starts_with("daylight-report =>"))
        .collect();
    assert_eq!(reports.len(), 2);
    for report in &reports {
        assert!(report.contains("自动=关"), "{report}");
        assert!(report.contains("（手动光照）"), "{report}");
    }
    assert!(reports[0].contains("2026-06-01T12:00:00.000Z"));
    assert!(reports[1].contains("2026-06-01T23:00:00.000Z"));
    let snapshot = outputs
        .iter()
        .find(|line| line.starts_with("snapshot =>"))
        .expect("snapshot");
    assert!(snapshot.contains("自动=关(demo_cycle)"), "{snapshot}");
    // 作者灯光与历史不因时间变化而改写。
    let config = session.lighting_config();
    assert_eq!(config.lights.len(), 1);
    assert_eq!(config.lights[0].id, "lamp");
    assert_eq!(config.lights[0].intensity, 12.0);
    assert_eq!(session.history().undo_len(), 2);
    let frame_before =
        resolve_lighting_at(&config, None, Some(&sample("2026-06-01T12:00:00.000Z")));
    let frame_after = resolve_lighting_at(&config, None, Some(&sample("2026-06-01T23:00:00.000Z")));
    assert_eq!(frame_before, frame_after);
    assert!(frame_before.daylight.is_none());
    assert_eq!(frame_before.lights.len(), 1);
}

#[test]
fn malformed_time_scripts_fail_with_line_numbers() {
    let bad_lines = [
        "host-time",
        "host-time noon",
        "host-time 2026-02-30T12:00:00Z",
        "fixed-time",
        "fixed-time 25:00",
        "assert-fixed-time",
        "assert-host-time noon",
        "assert-effective-time someday",
        "assert-daylight-enabled maybe",
        "assert-daylight-intensity 1",
        "assert-daylight-intensity 1 -0.1",
        "assert-daylight-kelvin abc 1",
        "assert-daylight-direction 1,2 0.1",
        "assert-daylight-direction 1,2,3",
        "assert-daylight-direction 1,2,3 -1",
        "daylight-report extra",
    ];
    for line in bad_lines {
        let error = parse_script(line).expect_err("非法时间脚本行应解析失败");
        let message = format!("{error:#}");
        assert!(
            message.contains("第 1 行"),
            "{line} 的错误应带行号：{message}"
        );
    }
}

#[test]
fn cli_scene_time_override_parses_and_env_documents_daylight() {
    let parsed = parse_args([
        "--headless",
        "--size",
        "320x240",
        "--output",
        "out.png",
        "--env",
        r#"{"daylight":{"enabled":true,"preset":"demo_cycle"}}"#,
        "--time",
        "06:30",
    ])
    .expect("场景参数应接受 --time");
    let CliCommand::Scene(scene) = parsed else {
        panic!("应解析为场景模式");
    };
    assert_eq!(scene.time, Some(sample("06:30")));
    let invalid = parse_args([
        "--headless",
        "--size",
        "320x240",
        "--output",
        "out.png",
        "--time",
        "99:00",
    ])
    .expect_err("非法时间应被拒绝");
    assert!(format!("{invalid}").contains("--time"));

    let environment = EnvironmentDesc {
        daylight: Some(DaylightDesc {
            enabled: true,
            preset: DaylightPreset::DemoCycle,
        }),
        ..EnvironmentDesc::default()
    };
    let document = json!({"environment": environment.to_json()});
    assert_eq!(
        document["environment"]["daylight"],
        json!({"enabled": true, "preset": "demo_cycle"})
    );
    assert_eq!(document["environment"]["exposure"], json!(1.0));
}
