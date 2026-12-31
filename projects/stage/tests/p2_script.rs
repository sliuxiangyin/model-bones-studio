//! 编辑脚本解析与执行的回归：无头验收命令与界面步进共用同一套语法。

#[path = "p2_common/mod.rs"]
mod common;

use stage::{
    editor::{Command, Mode, ScriptStep, StepOutcome, parse_script, run_script},
    scene::Transform,
};

use common::{asset_id, instance_id, session_with_assets, world_origin};

/// 不加载外部资产的执行器回调。
fn loader(_path: &std::path::Path) -> anyhow::Result<std::sync::Arc<stage::asset::AssetData>> {
    anyhow::bail!("测试不加载外部资产")
}

fn run(text: &str) -> Vec<StepOutcome> {
    let mut session = session_with_assets(Mode::Edit);
    let lines = parse_script(text).expect("脚本应可解析");
    run_script(&mut session, &lines, &mut loader, (400, 300))
}

#[test]
fn parses_commands_assertions_and_expect_reject_markers() {
    let script = concat!(
        "# 注释
",
        "instance chair-a=chair
",
        "! set chair-a=1,0,0,90,1,1,1
",
        "assert-history 3 0
",
        "assert-count 1
",
        "assert-translation chair-a 1,0,0
",
        "mode run
",
        "pick 10,20
",
        "note 你好
",
    );
    let lines = parse_script(script).unwrap();
    assert_eq!(lines.len(), 8);
    assert!(matches!(
        lines[0].step,
        ScriptStep::Command(Command::CreateInstance { .. })
    ));
    assert!(matches!(lines[1].step, ScriptStep::ExpectReject(_)));
    assert!(matches!(
        lines[2].step,
        ScriptStep::AssertHistory { undo: 3, redo: 0 }
    ));
    assert_eq!(lines[2].line, 4, "行号按原文计，注释占第 1 行");
    assert!(matches!(lines[5].step, ScriptStep::SetMode(Mode::Run)));
    assert!(matches!(lines[6].step, ScriptStep::Pick { .. }));
}

#[test]
fn rejects_unknown_instructions_with_line_numbers() {
    let error = parse_script(
        "instance a=chair
nonsense
",
    )
    .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("第 2 行"), "{text}");
    assert!(text.contains("未知指令"), "{text}");
    assert!(
        parse_script("set chair-a=1,2,3").is_err(),
        "数值个数必须校验"
    );
}

#[test]
fn executes_a_drag_transaction_with_assertions() {
    // 导入两次资产记两条历史，创建实例第三条，提交拖动第四条。
    let script = concat!(
        "instance chair-a=chair
",
        "begin chair-a translate world
",
        "preview translate 0,2,0
",
        "commit
",
        "assert-history 4 0
",
        "assert-translation chair-a 0,2,0
",
    );
    let outcomes = run(script);
    assert!(outcomes.iter().all(|outcome| outcome.ok), "{outcomes:?}");
}

#[test]
fn expect_reject_marks_a_successful_command_as_failure() {
    let outcomes = run("instance chair-a=chair
! set chair-a=1,0,0,0,1,1,1
");
    assert!(outcomes[0].ok);
    assert!(
        !outcomes[1].ok,
        "编辑模式下这条命令会成功，标记为必须拒绝时应判失败：{outcomes:?}"
    );

    let mut session = session_with_assets(Mode::Edit);
    session
        .apply(Command::CreateInstance {
            id: instance_id("chair-a"),
            name: "椅子甲".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::IDENTITY,
        })
        .unwrap();
    session.set_mode(Mode::Run);
    let lines = parse_script(
        "! set chair-a=1,0,0,0,1,1,1
assert-count 1
",
    )
    .unwrap();
    let outcomes = run_script(&mut session, &lines, &mut loader, (400, 300));
    assert!(outcomes[0].ok, "运行模式应拒绝：{outcomes:?}");
    assert!(outcomes[1].ok);
}

#[test]
fn failed_assertions_are_reported_without_stopping_the_script() {
    let outcomes = run("assert-count 99
assert-history 2 0
");
    assert_eq!(outcomes.len(), 2);
    assert!(!outcomes[0].ok, "实例数断言应失败：{outcomes:?}");
    assert!(outcomes[1].ok, "后续断言仍应执行：{outcomes:?}");
}

#[test]
fn script_runs_against_the_session_state() {
    let mut session = session_with_assets(Mode::Edit);
    session
        .apply(Command::CreateInstance {
            id: instance_id("chair-a"),
            name: "椅子甲".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_translation(glam::Vec3::new(-1.5, 0.0, 0.0)),
        })
        .unwrap();
    let script = concat!(
        "begin chair-a translate world
",
        "preview translate 0,2,0
",
        "commit
",
        "assert-history 4 0
",
        "assert-translation chair-a -1.5,2,0
",
        "undo
",
        "assert-translation chair-a -1.5,0,0
",
        "assert-history 3 1
",
    );
    let lines = parse_script(script).unwrap();
    let outcomes = run_script(&mut session, &lines, &mut loader, (400, 300));
    assert!(outcomes.iter().all(|outcome| outcome.ok), "{outcomes:?}");
    assert_eq!(
        world_origin(&session, "chair-a"),
        glam::Vec3::new(-1.5, 0.0, 0.0)
    );
}
