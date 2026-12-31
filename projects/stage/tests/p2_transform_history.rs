//! P2.3 / A23：三轴拖动、数值输入、取消、撤销、重做与父变换的矩阵和历史条数。

#[path = "p2_common/mod.rs"]
mod common;

use glam::{Mat4, Quat, Vec3};
use stage::{
    editor::{Command, Mode, TransformDelta, TransformKind, TransformSpace},
    scene::Transform,
};

use common::{
    assert_matrix_close, assert_vec_close, asset_id, instance_id, session_with_assets, two_chairs,
    world_matrix, world_origin,
};

#[test]
fn drag_preview_is_based_on_the_initial_value_and_commit_adds_one_history_entry() {
    let mut session = two_chairs();
    let history_before = session.history().undo_len();
    let initial = world_matrix(&session, "chair-a");

    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-a"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        })
        .unwrap();
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Translate(Vec3::new(0.0, 1.0, 0.0)),
        })
        .unwrap();
    assert_vec_close(
        world_origin(&session, "chair-a"),
        Vec3::new(-1.5, 1.0, 0.0),
        "第一次预览",
    );
    assert_eq!(
        session.history().undo_len(),
        history_before,
        "预览不产生历史"
    );

    // 第二次预览仍基于初值，而不是在上一次预览上累加。
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Translate(Vec3::new(0.0, 2.0, 0.0)),
        })
        .unwrap();
    assert_vec_close(
        world_origin(&session, "chair-a"),
        Vec3::new(-1.5, 2.0, 0.0),
        "第二次预览基于初值",
    );

    session.apply(Command::CommitTransform).unwrap();
    assert_eq!(
        session.history().undo_len(),
        history_before + 1,
        "整次拖动只产生一条历史"
    );
    assert!(session.drag().is_none());

    // 拖动结果与等价数值输入的矩阵一致。
    let mut numeric = two_chairs();
    numeric
        .apply(Command::SetTransform {
            id: instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(-1.5, 2.0, 0.0)),
        })
        .unwrap();
    assert_matrix_close(
        world_matrix(&session, "chair-a"),
        world_matrix(&numeric, "chair-a"),
        "拖动与数值输入的世界矩阵",
    );
    assert_ne!(world_matrix(&session, "chair-a"), initial);
}

#[test]
fn cancel_restores_the_initial_matrix_and_adds_no_history() {
    let mut session = two_chairs();
    let history_before = session.history().undo_len();
    let initial = world_matrix(&session, "chair-a");

    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-a"),
            kind: TransformKind::Rotate,
            space: TransformSpace::World,
        })
        .unwrap();
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Rotate {
                axis: Vec3::Y,
                degrees: 45.0,
            },
        })
        .unwrap();
    assert_ne!(world_matrix(&session, "chair-a"), initial);

    session.apply(Command::CancelTransform).unwrap();
    assert_matrix_close(world_matrix(&session, "chair-a"), initial, "取消后恢复初值");
    assert_eq!(
        session.history().undo_len(),
        history_before,
        "取消不产生历史"
    );
    assert!(session.drag().is_none());
}

#[test]
fn commit_without_movement_adds_no_history() {
    let mut session = two_chairs();
    let history_before = session.history().undo_len();
    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-a"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        })
        .unwrap();
    session.apply(Command::CommitTransform).unwrap();
    assert_eq!(session.history().undo_len(), history_before);
}

#[test]
fn undo_and_redo_restore_matrices_and_history_counts() {
    let mut session = two_chairs();
    let before = world_matrix(&session, "chair-b");
    let history_before = session.history().undo_len();

    session
        .apply(Command::SetTransform {
            id: instance_id("chair-b"),
            transform: Transform::from_rotation_y(90.0).with_translation(Vec3::new(0.0, 0.0, 2.0)),
        })
        .unwrap();
    let after = world_matrix(&session, "chair-b");
    assert_ne!(before, after);
    assert_eq!(session.history().undo_len(), history_before + 1);
    assert_eq!(session.history().redo_len(), 0);

    session.apply(Command::Undo).unwrap();
    assert_matrix_close(world_matrix(&session, "chair-b"), before, "撤销后");
    assert_eq!(session.history().undo_len(), history_before);
    assert_eq!(session.history().redo_len(), 1);

    session.apply(Command::Redo).unwrap();
    assert_matrix_close(world_matrix(&session, "chair-b"), after, "重做后");
    assert_eq!(session.history().undo_len(), history_before + 1);
    assert_eq!(session.history().redo_len(), 0);

    assert!(session.apply(Command::Redo).is_err(), "没有可重做的记录");
}

#[test]
fn world_drag_under_a_transformed_parent_converts_back_to_local() {
    let mut session = session_with_assets(Mode::Edit);
    // 父节点：绕 +Y 转 90°、平移 (1,0,0)、缩放 (2,1,1)。
    session
        .apply(Command::CreateInstance {
            id: instance_id("parent"),
            name: "父".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_rotation_y(90.0)
                .with_translation(Vec3::new(1.0, 0.0, 0.0))
                .with_scale(Vec3::new(2.0, 1.0, 1.0)),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("child"),
            name: "子".into(),
            asset: asset_id("chair"),
            parent: Some(instance_id("parent")),
            transform: Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
        })
        .unwrap();
    let origin_before = world_origin(&session, "child");
    // 手算：父 world(p) = (2·pz + 1, py, -2·px)，子局部平移 (0,1,0) → 世界 (1, 1, 0)。
    assert_vec_close(
        origin_before,
        Vec3::new(1.0, 1.0, 0.0),
        "子节点初始世界原点",
    );

    session
        .apply(Command::BeginTransform {
            id: instance_id("child"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        })
        .unwrap();
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Translate(Vec3::new(0.0, 0.0, 3.0)),
        })
        .unwrap();
    session.apply(Command::CommitTransform).unwrap();

    // 世界结果：整体沿 +Z 移动 3 米。
    assert_vec_close(
        world_origin(&session, "child"),
        Vec3::new(1.0, 1.0, 3.0),
        "世界空间拖动后的世界原点",
    );
    // 局部结果：父把局部 +X 映到世界 -Z 的两倍，所以世界 +Z 位移 3 米对应局部 x = -1.5。
    let local = session
        .scene()
        .instance(&instance_id("child"))
        .unwrap()
        .transform;
    assert_vec_close(
        local.translation,
        Vec3::new(-1.5, 1.0, 0.0),
        "换回局部后的平移",
    );
    assert!((local.scale - Vec3::new(1.0, 1.0, 1.0)).abs().max_element() < 1e-5);
}

#[test]
fn world_rotation_under_a_non_uniform_parent_is_rejected_instead_of_shearing() {
    let mut session = session_with_assets(Mode::Edit);
    session
        .apply(Command::CreateInstance {
            id: instance_id("parent"),
            name: "父".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::IDENTITY.with_scale(Vec3::new(2.0, 1.0, 0.5)),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("child"),
            name: "子".into(),
            asset: asset_id("chair"),
            parent: Some(instance_id("parent")),
            transform: Transform::IDENTITY,
        })
        .unwrap();
    let before = world_matrix(&session, "child");
    let history_before = session.history().undo_len();

    session
        .apply(Command::BeginTransform {
            id: instance_id("child"),
            kind: TransformKind::Rotate,
            space: TransformSpace::World,
        })
        .unwrap();
    let error = session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Rotate {
                axis: Vec3::Y,
                degrees: 30.0,
            },
        })
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("无法表示为平移、旋转与缩放"),
        "含剪切的矩阵必须拒绝：{error:#}"
    );
    assert_matrix_close(world_matrix(&session, "child"), before, "拒绝后矩阵不变");
    session.apply(Command::CancelTransform).unwrap();
    assert_eq!(session.history().undo_len(), history_before);
}

#[test]
fn scale_and_local_rotation_follow_the_declared_space() {
    let mut session = two_chairs();
    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-b"),
            kind: TransformKind::Scale,
            space: TransformSpace::Local,
        })
        .unwrap();
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Scale(Vec3::new(2.0, 1.0, 0.5)),
        })
        .unwrap();
    session.apply(Command::CommitTransform).unwrap();
    let local = session
        .scene()
        .instance(&instance_id("chair-b"))
        .unwrap()
        .transform;
    assert_vec_close(local.scale, Vec3::new(2.0, 1.0, 0.5), "局部缩放");

    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-b"),
            kind: TransformKind::Scale,
            space: TransformSpace::World,
        })
        .unwrap();
    let error = session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Scale(Vec3::splat(2.0)),
        })
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("缩放只能在局部空间"),
        "{error:#}"
    );
    session.apply(Command::CancelTransform).unwrap();

    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-b"),
            kind: TransformKind::Rotate,
            space: TransformSpace::Local,
        })
        .unwrap();
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Rotate {
                axis: Vec3::Y,
                degrees: 90.0,
            },
        })
        .unwrap();
    session.apply(Command::CommitTransform).unwrap();
    let rotated = session
        .scene()
        .instance(&instance_id("chair-b"))
        .unwrap()
        .transform;
    let expected = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    assert!(
        rotated.rotation.dot(expected).abs() > 1.0 - 1e-5,
        "局部旋转应等于绕 +Y 90°：{:?}",
        rotated.rotation
    );
}

#[test]
fn numeric_input_with_quaternion_matches_the_same_matrix() {
    let mut session = two_chairs();
    session
        .apply(Command::SetTransform {
            id: instance_id("chair-a"),
            transform: Transform::from_arrays(
                [0.5, 1.0, -2.0],
                [0.0, 0.7071068, 0.0, 0.7071068],
                [1.0, 2.0, 1.0],
            )
            .unwrap(),
        })
        .unwrap();
    let expected = Mat4::from_scale_rotation_translation(
        Vec3::new(1.0, 2.0, 1.0),
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        Vec3::new(0.5, 1.0, -2.0),
    );
    assert_matrix_close(
        world_matrix(&session, "chair-a"),
        expected,
        "四元数数值输入",
    );
}

#[test]
fn locked_object_rejects_transform_but_stays_selectable() {
    let mut session = two_chairs();
    session
        .apply(Command::SetLocked {
            id: instance_id("chair-a"),
            locked: true,
        })
        .unwrap();
    session
        .apply(Command::Select {
            ids: vec![instance_id("chair-a")],
        })
        .expect("锁定对象允许查看与选中");
    let before = world_matrix(&session, "chair-a");
    let history_before = session.history().undo_len();

    let error = session
        .apply(Command::SetTransform {
            id: instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(9.0, 0.0, 0.0)),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("已锁定"), "{error:#}");
    let error = session
        .apply(Command::BeginTransform {
            id: instance_id("chair-a"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("已锁定"), "{error:#}");
    assert_matrix_close(
        world_matrix(&session, "chair-a"),
        before,
        "锁定对象矩阵不变",
    );
    assert_eq!(session.history().undo_len(), history_before);
    assert_eq!(session.selection().len(), 1, "选择保持不变");
}

#[test]
fn dragging_blocks_other_edit_commands_until_commit_or_cancel() {
    let mut session = two_chairs();
    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-a"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        })
        .unwrap();
    let error = session
        .apply(Command::Delete {
            id: instance_id("chair-b"),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("拖动进行中"), "{error:#}");
    session.apply(Command::CancelTransform).unwrap();
    session
        .apply(Command::Delete {
            id: instance_id("chair-b"),
        })
        .unwrap();
    assert_eq!(session.scene().instance_count(), 1);
}

#[test]
fn switching_to_run_mode_cancels_an_active_drag() {
    let mut session = two_chairs();
    let before = world_matrix(&session, "chair-a");
    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-a"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        })
        .unwrap();
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Translate(Vec3::new(0.0, 5.0, 0.0)),
        })
        .unwrap();
    session.set_mode(Mode::Run);
    assert!(session.drag().is_none());
    assert_matrix_close(
        world_matrix(&session, "chair-a"),
        before,
        "切换模式后恢复初值",
    );
}
