//! P2 R2 退回整改回归：分组原子性、资产表与场景一致、复制的锁定保护。
//!
//! 每条测试对应总控 R1 退回项 P2-R1-01 / P2-R1-02 / P2-R1-03。

#[path = "p2_common/mod.rs"]
mod common;

use std::path::PathBuf;

use glam::Vec3;
use stage::{
    editor::{Command, EditorSession, Mode},
    scene::Transform,
};

use common::{asset_id, chair_asset, instance_id, session_with_assets, table_asset};

/// 父级非均匀缩放 + 子级旋转：子级世界矩阵含剪切，无法还原成 TRS。
fn sheared_session() -> EditorSession {
    let mut session = session_with_assets(Mode::Edit);
    session
        .apply(Command::CreateInstance {
            id: instance_id("outer"),
            name: "外层".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::IDENTITY.with_scale(Vec3::new(2.0, 1.0, 1.0)),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("good"),
            name: "可分组".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_translation(Vec3::new(1.0, 0.0, 0.0)),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("bad"),
            name: "含剪切".into(),
            asset: asset_id("chair"),
            parent: Some(instance_id("outer")),
            transform: Transform::from_rotation_y(45.0),
        })
        .unwrap();
    session
}

#[test]
fn a_failing_group_leaves_matrix_hierarchy_selection_and_history_untouched() {
    let mut session = sheared_session();
    session
        .apply(Command::Select {
            ids: vec![instance_id("good")],
        })
        .unwrap();
    let snapshot_before = session.snapshot().unwrap();
    let selection_before = session.selection().to_vec();
    let undo_before = session.history().undo_len();
    let redo_before = session.history().redo_len();

    // 第二个成员换算失败：第一个成员已经被改过父节点，分组节点也已经插入。
    let error = session
        .apply(Command::Group {
            id: instance_id("grp"),
            name: "分组".into(),
            members: vec![instance_id("good"), instance_id("bad")],
        })
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("无法表示为平移、旋转与缩放"),
        "失败原因应是剪切无法还原：{error:#}"
    );

    assert_eq!(
        session.snapshot().unwrap(),
        snapshot_before,
        "分组失败后矩阵与层级必须完全不变"
    );
    assert!(
        session.scene().instance(&instance_id("grp")).is_none(),
        "失败的分組不得留下分组节点"
    );
    assert_eq!(
        session
            .scene()
            .instance(&instance_id("good"))
            .unwrap()
            .parent,
        None,
        "失败前已处理的成员必须回到原父节点"
    );
    assert_eq!(session.selection(), selection_before.as_slice(), "选择不变");
    assert_eq!(session.history().undo_len(), undo_before, "不得压入历史");
    assert_eq!(session.history().redo_len(), redo_before, "重做栈不变");
}

#[test]
fn a_single_sheared_member_also_fails_without_touching_the_scene() {
    let mut session = sheared_session();
    let snapshot_before = session.snapshot().unwrap();
    let undo_before = session.history().undo_len();

    let error = session
        .apply(Command::Group {
            id: instance_id("grp"),
            name: "分组".into(),
            members: vec![instance_id("bad")],
        })
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("无法表示为平移、旋转与缩放"),
        "{error:#}"
    );
    assert_eq!(session.snapshot().unwrap(), snapshot_before, "场景不变");
    assert_eq!(session.history().undo_len(), undo_before, "不得压入历史");
}

#[test]
fn a_successful_group_still_keeps_member_world_matrices() {
    let mut session = session_with_assets(Mode::Edit);
    session
        .apply(Command::CreateInstance {
            id: instance_id("a"),
            name: "甲".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_translation(Vec3::new(-1.5, 0.0, 0.0)),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("b"),
            name: "乙".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_rotation_y(30.0).with_translation(Vec3::new(1.5, 0.0, 0.0)),
        })
        .unwrap();
    let before = session.snapshot().unwrap();

    session
        .apply(Command::Group {
            id: instance_id("grp"),
            name: "分组".into(),
            members: vec![instance_id("a"), instance_id("b")],
        })
        .unwrap();

    let after = session.snapshot().unwrap();
    for id in ["a", "b"] {
        let old = before
            .instances
            .iter()
            .find(|entry| entry.id.as_str() == id)
            .unwrap();
        let new = after
            .instances
            .iter()
            .find(|entry| entry.id.as_str() == id)
            .unwrap();
        common::assert_matrix_close(new.world, old.world, "分组后成员世界矩阵不变");
    }
}

#[test]
fn undoing_an_import_clears_the_asset_table_so_the_same_id_can_be_imported_again() {
    let mut session = EditorSession::new(Mode::Edit);
    let chair = asset_id("chair");
    session
        .apply(Command::ImportAsset {
            id: chair.clone(),
            path: Some(PathBuf::from("first.glb")),
            data: chair_asset(),
        })
        .unwrap();
    assert!(session.asset(&chair).is_some(), "导入后资产表有记录");

    session.apply(Command::Undo).unwrap();
    assert!(
        session.asset(&chair).is_none(),
        "撤销导入后资产表必须同步清空"
    );
    assert!(
        session.scene().asset_ids().is_empty(),
        "撤销导入后场景资产登记必须同步清空"
    );

    // 换源重导入：同一 ID 必须可以再次登记，且来源路径换成新的。
    session
        .apply(Command::ImportAsset {
            id: chair.clone(),
            path: Some(PathBuf::from("second.glb")),
            data: table_asset(),
        })
        .expect("撤销后同 ID 必须可以重新导入");
    assert_eq!(
        session.asset(&chair).unwrap().path.as_deref(),
        Some(PathBuf::from("second.glb").as_path()),
        "重新导入后来源路径必须是新的"
    );
    assert_eq!(
        session.scene().asset_ids(),
        vec![chair.clone()],
        "场景资产登记与资产表一致"
    );
}

#[test]
fn redoing_an_import_restores_the_asset_table_and_the_scene_together() {
    let mut session = EditorSession::new(Mode::Edit);
    let chair = asset_id("chair");
    session
        .apply(Command::ImportAsset {
            id: chair.clone(),
            path: None,
            data: chair_asset(),
        })
        .unwrap();
    session.apply(Command::Undo).unwrap();
    assert!(session.asset(&chair).is_none());

    session.apply(Command::Redo).unwrap();
    assert!(session.asset(&chair).is_some(), "重做导入后资产表必须恢复");
    assert_eq!(
        session.scene().asset_ids(),
        vec![chair.clone()],
        "重做导入后场景资产登记必须恢复"
    );
}

#[test]
fn a_new_command_after_undo_discards_the_redo_branch_including_assets() {
    let mut session = EditorSession::new(Mode::Edit);
    session
        .apply(Command::ImportAsset {
            id: asset_id("chair"),
            path: None,
            data: chair_asset(),
        })
        .unwrap();
    session.apply(Command::Undo).unwrap();

    session
        .apply(Command::ImportAsset {
            id: asset_id("table"),
            path: None,
            data: table_asset(),
        })
        .unwrap();

    assert!(
        session.apply(Command::Redo).is_err(),
        "新命令之后重做分支必须已废弃"
    );
    assert_eq!(
        session.asset_ids(),
        vec![asset_id("table")],
        "资产表只能有分支废弃后留下的那条"
    );
    assert_eq!(
        session.scene().asset_ids(),
        vec![asset_id("table")],
        "场景资产登记与资产表一致"
    );
}

#[test]
fn undoing_an_instance_then_the_import_keeps_both_tables_in_step() {
    let mut session = EditorSession::new(Mode::Edit);
    let chair = asset_id("chair");
    session
        .apply(Command::ImportAsset {
            id: chair.clone(),
            path: None,
            data: chair_asset(),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("chair-a"),
            name: "椅子甲".into(),
            asset: chair.clone(),
            parent: None,
            transform: Transform::IDENTITY,
        })
        .unwrap();

    session.apply(Command::Undo).unwrap();
    assert!(
        session.asset(&chair).is_some(),
        "只撤销创建实例时资产必须还在"
    );
    assert_eq!(session.scene().instance_count(), 0, "实例已撤销");

    session.apply(Command::Undo).unwrap();
    assert!(session.asset(&chair).is_none(), "撤销导入后资产表清空");
    assert!(
        session.scene().asset_ids().is_empty(),
        "撤销导入后场景资产登记清空"
    );
}

#[test]
fn duplicating_under_a_locked_parent_is_rejected_and_adds_nothing() {
    let mut session = session_with_assets(Mode::Edit);
    session
        .apply(Command::CreateInstance {
            id: instance_id("parent"),
            name: "父".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::IDENTITY,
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
    session
        .apply(Command::SetLocked {
            id: instance_id("parent"),
            locked: true,
        })
        .unwrap();
    let count_before = session.scene().instance_count();
    let undo_before = session.history().undo_len();

    let error = session
        .apply(Command::Duplicate {
            source: instance_id("child"),
            id: instance_id("child-copy"),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("锁定"), "{error:#}");
    assert_eq!(
        session.scene().instance_count(),
        count_before,
        "锁定父级下的复制不得新增成员"
    );
    assert_eq!(session.history().undo_len(), undo_before, "不得压入历史");

    // 解锁后同一命令恢复可用。
    session
        .apply(Command::SetLocked {
            id: instance_id("parent"),
            locked: false,
        })
        .unwrap();
    session
        .apply(Command::Duplicate {
            source: instance_id("child"),
            id: instance_id("child-copy"),
        })
        .expect("解锁后复制恢复可用");
    assert_eq!(session.scene().instance_count(), count_before + 1);
}

#[test]
fn duplicating_a_locked_instance_is_rejected_and_adds_nothing() {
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
        .apply(Command::SetLocked {
            id: instance_id("chair-a"),
            locked: true,
        })
        .unwrap();
    let count_before = session.scene().instance_count();
    let undo_before = session.history().undo_len();

    let error = session
        .apply(Command::Duplicate {
            source: instance_id("chair-a"),
            id: instance_id("chair-a-copy"),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("锁定"), "{error:#}");
    assert_eq!(
        session.scene().instance_count(),
        count_before,
        "不得新增成员"
    );
    assert_eq!(session.history().undo_len(), undo_before, "不得压入历史");
}
