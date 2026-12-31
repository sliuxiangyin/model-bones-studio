//! P5 无头脚本：新增机位指令解析、执行、断言与预期拒绝路径。

#[path = "p5_common/mod.rs"]
mod common;

use glam::Vec3;
use stage::editor::{EditorSession, Mode, parse_script, run_script, state_summary};

use common::{add_box, session_with_box};

fn dummy_loader(
    _path: &std::path::Path,
) -> anyhow::Result<std::sync::Arc<stage::asset::AssetData>> {
    anyhow::bail!("本测试脚本不加载资产")
}

#[test]
fn camera_script_runs_crud_switch_tick_and_assertions() {
    let mut session = session_with_box(Mode::Edit);
    add_box(&mut session, "orb", Vec3::new(0.0, 0.5, 0.0));
    let history_before = session.history().undo_len();
    session.set_viewport(1280, 720).unwrap();
    let text = r#"
camera 0,1,5 0,0,0
camera-save cam-a fov=40 near=0.1 far=80 transition=0.25
assert-camera-count 1
assert-active-camera cam-a
camera-switch cam-a 0
assert-camera 0,1,5 0,0,0 40
camera-aspect 9:16
camera 2,2,4 0,0.5,0
camera-mode target orb
camera-save cam-b fov=70 near=0.2 far=120 target=orb
assert-camera-count 2
assert-active-camera cam-b
assert-observe-mode target
assert-camera-target orb
assert-output-aspect 9:16
camera-matrix
camera-default cam-a
assert-default-camera cam-a
camera-mode fixed
camera-save cam-c fov=55 near=0.05 far=60 transition=0
assert-camera-count 3
assert-active-camera cam-c
!camera-fly 1,0,0
camera-mode free
camera-aspect 16:9
camera-switch cam-a 0
assert-active-camera cam-a
assert-observe-mode free
assert-output-aspect 16:9
camera-switch cam-b 1
camera-tick 0.25
assert-camera-warning false
!camera-mode target ghost
camera-mode free
camera-remove cam-c
assert-camera-count 2
camera-default none
assert-default-camera none
!camera-save cam-a
mode run
!camera-save cam-r
!camera-update cam-a
camera-switch cam-a 0
assert-active-camera cam-a
assert-camera-count 2
mode edit
snapshot
"#;
    let lines = parse_script(text).expect("机位脚本应能解析");
    let outcomes = run_script(&mut session, &lines, &mut dummy_loader, (1280, 720));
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
        "机位脚本存在失败步骤：\n{}",
        failures.join("\n")
    );
    assert_eq!(session.camera_presets().len(), 2);
    assert_eq!(session.default_camera_id(), None);
    assert_eq!(session.active_camera(), Some("cam-a"));
    assert_eq!(session.observe_mode(), stage::camera::CameraMode::Free);
    assert_eq!(
        session.output_aspect(),
        Some(stage::camera::OutputAspect::Landscape16x9)
    );
    assert_eq!(
        session.history().undo_len(),
        history_before + 6,
        "新增 3 个机位、设置/清除默认机位、删除 cam-c 共 6 条编辑历史"
    );
    let matrix = outcomes
        .iter()
        .find(|outcome| outcome.detail.contains("view=["))
        .expect("camera-matrix 应输出矩阵");
    assert!(matrix.detail.contains("projection=["), "{}", matrix.detail);
    assert!(matrix.detail.contains("朝向=("), "{}", matrix.detail);
    let summary = state_summary(&session);
    for expected in [
        "近裁面=",
        "远裁面=",
        "朝向=",
        "观察=",
        "活动机位=",
        "默认机位=",
        "输出画幅=",
        "过渡=",
        "目标引用=",
        "机位提示=",
    ] {
        assert!(
            summary.contains(expected),
            "状态摘要缺少 {expected}：{summary}"
        );
    }
    // 被预期拒绝的步骤结果文本应明确标记。
    let rejected = outcomes
        .iter()
        .filter(|outcome| outcome.detail.contains("已按预期拒绝"))
        .count();
    assert!(rejected >= 5, "应有 5 处预期拒绝，实际 {rejected}");
}

#[test]
fn camera_script_rejects_malformed_lines_with_line_numbers() {
    let bad_lines = [
        "camera-aspect 4:3",
        "camera-mode pan",
        "camera-fly 1,2",
        "camera-fly 1,2,3,4",
        "camera-look 10",
        "camera-save cam-x near=1",
        "camera-save cam-x far=10",
        "camera-switch",
        "camera-tick",
        "camera-default",
        "camera-remove",
        "camera-matrix extra",
        "assert-camera-count abc",
        "assert-camera 0,0,0 0,0,0",
        "assert-camera 0,0,0 0,0,0 45 bad",
        "camera-save cam-x mystery=1",
        "!assert-camera-count 1",
    ];
    for line in bad_lines {
        let error = parse_script(line).expect_err("非法机位脚本行应解析失败");
        let message = format!("{error:#}");
        assert!(
            message.contains("第 1 行"),
            "解析错误应带行号：{line} → {message}"
        );
    }
    // 合法的旧/新混合脚本首行行号按注释与空行计算。
    let text = "\n# 注释\ncamera-tick 0.5\n";
    let lines = parse_script(text).expect("带注释脚本应解析");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].line, 3);
    assert!(matches!(
        lines[0].step,
        stage::editor::ScriptStep::Command(stage::editor::Command::ViewAdvanceTransition { .. })
    ));
    let _ = EditorSession::new(Mode::Edit);
}
