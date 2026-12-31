//! P2.1 / A21：编辑与运行权限按命令验证。
//!
//! 运行模式对全部写操作返回拒绝，场景快照、选择与历史长度保持不变，镜头仍然可用。

#[path = "p2_common/mod.rs"]
mod common;

use glam::Vec3;
use stage::{
    editor::{Command, Mode, TransformDelta, TransformKind, TransformSpace},
    scene::Transform,
};

use common::{asset_id, chair_asset, instance_id, session_with_assets, two_chairs, world_origin};

/// 覆盖全部编辑命令的样本；每条在运行模式下都必须被拒绝。
fn edit_commands() -> Vec<Command> {
    vec![
        Command::ImportAsset {
            id: asset_id("extra"),
            path: None,
            data: chair_asset(),
        },
        Command::CreateInstance {
            id: instance_id("new-chair"),
            name: "新椅子".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::IDENTITY,
        },
        Command::CreateGroup {
            id: instance_id("new-group"),
            name: "新分组".into(),
            parent: None,
            transform: Transform::IDENTITY,
        },
        Command::SetTransform {
            id: instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(3.0, 0.0, 0.0)),
        },
        Command::SetParent {
            id: instance_id("chair-a"),
            parent: Some(instance_id("chair-b")),
        },
        Command::Group {
            id: instance_id("group"),
            name: "分组".into(),
            members: vec![instance_id("chair-a"), instance_id("chair-b")],
        },
        Command::Duplicate {
            source: instance_id("chair-a"),
            id: instance_id("chair-a-copy"),
        },
        Command::SetVisible {
            id: instance_id("chair-a"),
            visible: false,
        },
        Command::SetLocked {
            id: instance_id("chair-a"),
            locked: true,
        },
        Command::SetName {
            id: instance_id("chair-a"),
            name: "改名".into(),
        },
        Command::ReplaceAsset {
            id: instance_id("chair-a"),
            asset: asset_id("table"),
        },
        Command::Delete {
            id: instance_id("chair-a"),
        },
        Command::Undo,
        Command::Redo,
        Command::BeginTransform {
            id: instance_id("chair-a"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        },
        Command::PreviewTransform {
            delta: TransformDelta::Translate(Vec3::new(0.0, 1.0, 0.0)),
        },
        Command::CommitTransform,
        Command::CancelTransform,
    ]
}

#[test]
fn run_mode_rejects_every_edit_command_without_touching_snapshot_or_history() {
    let mut session = two_chairs();
    session
        .apply(Command::Select {
            ids: vec![instance_id("chair-a")],
        })
        .unwrap();
    session.set_mode(Mode::Run);

    let snapshot_before = session.snapshot().unwrap();
    let undo_before = session.history().undo_len();
    let redo_before = session.history().redo_len();
    let selection_before = session.selection().to_vec();
    let camera_before = *session.camera();

    for command in edit_commands() {
        let name = command.name();
        let error = session
            .apply(command)
            .err()
            .unwrap_or_else(|| panic!("运行模式必须拒绝「{name}」"));
        let text = format!("{error:#}");
        assert!(
            text.contains("运行模式拒绝执行编辑命令"),
            "「{name}」的拒绝原因应说明权限：{text}"
        );
    }

    assert_eq!(session.snapshot().unwrap(), snapshot_before, "快照不得改变");
    assert_eq!(session.history().undo_len(), undo_before, "撤销栈长度不变");
    assert_eq!(session.history().redo_len(), redo_before, "重做栈长度不变");
    assert_eq!(session.selection(), selection_before.as_slice(), "选择不变");
    assert_eq!(*session.camera(), camera_before, "镜头参数不变");
    assert!(session.drag().is_none(), "运行模式不得留下进行中的拖动");
}

#[test]
fn run_mode_keeps_camera_and_selection_usable() {
    let mut session = two_chairs();
    session.set_mode(Mode::Run);
    let origin_before = world_origin(&session, "chair-a");

    session
        .apply(Command::ViewSetCamera {
            position: Vec3::new(0.0, 2.0, 6.0),
            target: Vec3::new(0.0, 0.0, 0.0),
        })
        .unwrap();
    assert_eq!(session.camera().position, Vec3::new(0.0, 2.0, 6.0));

    session
        .apply(Command::ViewOrbit {
            yaw_degrees: 30.0,
            pitch_degrees: 0.0,
        })
        .unwrap();
    let camera = session.camera();
    let radius = (camera.position - camera.target).length();
    assert!((radius - (Vec3::new(0.0, 2.0, 6.0) - Vec3::ZERO).length()).abs() < 1e-4);
    assert!(camera.position.x > 0.0, "偏航后相机应转到 +X 一侧");

    session.apply(Command::ViewFrame).unwrap();
    session
        .apply(Command::Select {
            ids: vec![instance_id("chair-b")],
        })
        .unwrap();
    assert_eq!(session.selection().len(), 1);
    session.apply(Command::ClearSelection).unwrap();
    assert!(session.selection().is_empty());

    assert_eq!(
        world_origin(&session, "chair-a"),
        origin_before,
        "观察命令不得改动布局"
    );
    assert_eq!(session.history().undo_len(), 4, "观察命令不产生历史");
}

#[test]
fn edit_mode_accepts_the_same_commands() {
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
    session
        .apply(Command::SetTransform {
            id: instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(1.0, 0.0, 0.0)),
        })
        .unwrap();
    assert_eq!(
        session.history().undo_len(),
        4,
        "导入两次、创建、变换各一条"
    );
    assert_eq!(world_origin(&session, "chair-a"), Vec3::new(1.0, 0.0, 0.0));
}

#[test]
fn permission_check_runs_before_command_validation() {
    let mut session = two_chairs();
    session.set_mode(Mode::Run);
    // 实例不存在：命令本身也不合法，但必须先报权限拒绝。
    let error = session
        .apply(Command::SetTransform {
            id: instance_id("ghost"),
            transform: Transform::IDENTITY,
        })
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("运行模式拒绝执行编辑命令"),
        "应先做权限检查：{error:#}"
    );
}
