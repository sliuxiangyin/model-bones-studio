//! P2.4 / A24：双椅独立编辑、复制、子树恢复、替换失败保护与重做分支。

#[path = "p2_common/mod.rs"]
mod common;

use glam::Vec3;
use stage::{
    editor::{Command, Mode, TransformDelta, TransformKind, TransformSpace},
    scene::Transform,
};

use common::{
    assert_matrix_close, assert_vec_close, asset_id, instance_id, session_with_assets, two_chairs,
    world_matrix, world_origin,
};

#[test]
fn editing_one_chair_leaves_the_other_untouched() {
    let mut session = two_chairs();
    let chair_a_before = world_matrix(&session, "chair-a");
    let chair_b_before = world_matrix(&session, "chair-b");

    session
        .apply(Command::BeginTransform {
            id: instance_id("chair-b"),
            kind: TransformKind::Translate,
            space: TransformSpace::World,
        })
        .unwrap();
    session
        .apply(Command::PreviewTransform {
            delta: TransformDelta::Translate(Vec3::new(0.0, 0.0, -2.0)),
        })
        .unwrap();
    session.apply(Command::CommitTransform).unwrap();

    assert_matrix_close(
        world_matrix(&session, "chair-a"),
        chair_a_before,
        "另一把椅子不变",
    );
    assert_ne!(world_matrix(&session, "chair-b"), chair_b_before);
    assert_vec_close(
        world_origin(&session, "chair-b"),
        Vec3::new(1.5, 0.0, -2.0),
        "被移动的椅子",
    );

    session
        .apply(Command::SetName {
            id: instance_id("chair-b"),
            name: "椅子乙改".into(),
        })
        .unwrap();
    assert_eq!(
        session
            .scene()
            .instance(&instance_id("chair-a"))
            .unwrap()
            .name,
        "椅子甲"
    );
}

#[test]
fn duplicate_assigns_new_ids_and_keeps_the_asset_reference() {
    let mut session = two_chairs();
    session
        .apply(Command::CreateInstance {
            id: instance_id("cup"),
            name: "杯子".into(),
            asset: asset_id("table"),
            parent: Some(instance_id("chair-a")),
            transform: Transform::from_translation(Vec3::new(0.0, 0.5, 0.0)),
        })
        .unwrap();
    let history_before = session.history().undo_len();

    session
        .apply(Command::Duplicate {
            source: instance_id("chair-a"),
            id: instance_id("chair-a-copy"),
        })
        .unwrap();

    assert_eq!(session.scene().instance_count(), 5, "子树两个节点一起复制");
    assert_eq!(
        session.history().undo_len(),
        history_before + 1,
        "复制只记一条历史"
    );
    let copy = session
        .scene()
        .instance(&instance_id("chair-a-copy"))
        .unwrap();
    let source = session.scene().instance(&instance_id("chair-a")).unwrap();
    assert_eq!(copy.asset, source.asset, "复制保留资产引用");
    assert_eq!(copy.transform, source.transform);
    assert_eq!(copy.parent, source.parent);
    // 子树一起复制，新 ID 按子树顺序派生。
    let child = session
        .scene()
        .instance(&instance_id("chair-a-copy~1"))
        .unwrap();
    assert_eq!(
        child.parent.as_ref().map(|id| id.as_str()),
        Some("chair-a-copy")
    );
    assert_eq!(child.asset.as_ref().map(|id| id.as_str()), Some("table"));
    // 源对象与另一把椅子都不受影响。
    assert_eq!(source.name, "椅子甲");
    assert_eq!(
        session
            .scene()
            .instance(&instance_id("chair-b"))
            .unwrap()
            .name,
        "椅子乙"
    );

    // 复制出的对象与源对象世界矩阵相同但 ID 不同，可独立编辑。
    session
        .apply(Command::SetTransform {
            id: instance_id("chair-a-copy"),
            transform: Transform::from_translation(Vec3::new(0.0, 0.0, 4.0)),
        })
        .unwrap();
    assert_ne!(
        world_origin(&session, "chair-a-copy"),
        world_origin(&session, "chair-a")
    );

    // 新 ID 冲突必须拒绝，且不改动场景。
    let error = session
        .apply(Command::Duplicate {
            source: instance_id("chair-b"),
            id: instance_id("chair-a"),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("已被占用"), "{error:#}");
    assert_eq!(session.scene().instance_count(), 5, "冲突的复制不改动场景");
}

#[test]
fn deleting_a_subtree_can_be_undone_with_original_ids_and_order() {
    let mut session = two_chairs();
    session
        .apply(Command::CreateInstance {
            id: instance_id("cup"),
            name: "杯子".into(),
            asset: asset_id("table"),
            parent: Some(instance_id("chair-a")),
            transform: Transform::from_translation(Vec3::new(0.0, 0.5, 0.0)),
        })
        .unwrap();
    let before = session.snapshot().unwrap();
    let order_before: Vec<String> = before
        .instances
        .iter()
        .map(|entry| entry.id.as_str().to_string())
        .collect();

    session
        .apply(Command::Delete {
            id: instance_id("chair-a"),
        })
        .unwrap();
    assert_eq!(session.scene().instance_count(), 1, "子树整体删除");
    assert!(session.scene().instance(&instance_id("cup")).is_none());

    session.apply(Command::Undo).unwrap();
    let after = session.snapshot().unwrap();
    let order_after: Vec<String> = after
        .instances
        .iter()
        .map(|entry| entry.id.as_str().to_string())
        .collect();
    assert_eq!(order_after, order_before, "撤销后 ID 与顺序逐项恢复");
    assert_eq!(after, before, "撤销后快照逐项相等");
}

#[test]
fn failed_replace_keeps_the_object_and_the_selection() {
    let mut session = two_chairs();
    session
        .apply(Command::Select {
            ids: vec![instance_id("chair-a")],
        })
        .unwrap();
    let before = session.snapshot().unwrap();
    let history_before = session.history().undo_len();

    let error = session
        .apply(Command::ReplaceAsset {
            id: instance_id("chair-a"),
            asset: asset_id("missing-asset"),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("未登记"), "{error:#}");
    assert_eq!(session.snapshot().unwrap(), before, "对象保持不变");
    assert_eq!(session.selection().len(), 1, "选择保持不变");
    assert_eq!(
        session.history().undo_len(),
        history_before,
        "失败不产生历史"
    );

    // 登记过的资产可以替换。
    session
        .apply(Command::ReplaceAsset {
            id: instance_id("chair-a"),
            asset: asset_id("table"),
        })
        .unwrap();
    assert_eq!(
        session
            .scene()
            .instance(&instance_id("chair-a"))
            .unwrap()
            .asset
            .as_ref()
            .map(|id| id.as_str()),
        Some("table")
    );
    assert_eq!(session.history().undo_len(), history_before + 1);
}

#[test]
fn a_new_command_after_undo_discards_the_old_redo_branch() {
    let mut session = two_chairs();
    session
        .apply(Command::SetTransform {
            id: instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(0.0, 0.0, 1.0)),
        })
        .unwrap();
    session
        .apply(Command::SetTransform {
            id: instance_id("chair-b"),
            transform: Transform::from_translation(Vec3::new(0.0, 0.0, 2.0)),
        })
        .unwrap();
    session.apply(Command::Undo).unwrap();
    assert_eq!(session.history().redo_len(), 1, "撤销后有一条可重做记录");

    session
        .apply(Command::SetVisible {
            id: instance_id("chair-a"),
            visible: false,
        })
        .unwrap();
    assert_eq!(session.history().redo_len(), 0, "新命令废弃旧重做分支");
    assert!(session.apply(Command::Redo).is_err(), "旧分支不可再重做");
    assert_eq!(session.history().undo_len(), 6, "两条变换加一条新命令");
    assert_eq!(session.history().redo_len(), 0);
}

#[test]
fn grouping_preserves_member_world_transforms() {
    let mut session = two_chairs();
    let chair_a_before = world_matrix(&session, "chair-a");
    let chair_b_before = world_matrix(&session, "chair-b");

    session
        .apply(Command::Group {
            id: instance_id("set"),
            name: "桌椅组".into(),
            members: vec![instance_id("chair-a"), instance_id("chair-b")],
        })
        .unwrap();

    assert_matrix_close(
        world_matrix(&session, "chair-a"),
        chair_a_before,
        "成员 A 世界矩阵",
    );
    assert_matrix_close(
        world_matrix(&session, "chair-b"),
        chair_b_before,
        "成员 B 世界矩阵",
    );
    let group = session.scene().instance(&instance_id("set")).unwrap();
    assert!(group.asset.is_none(), "分组不引用资产");
    assert_eq!(
        session
            .scene()
            .instance(&instance_id("chair-a"))
            .unwrap()
            .parent
            .as_ref()
            .map(|id| id.as_str()),
        Some("set")
    );

    // 分组可以整体移动，成员跟着走。
    session
        .apply(Command::SetTransform {
            id: instance_id("set"),
            transform: Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
        })
        .unwrap();
    assert_vec_close(
        world_origin(&session, "chair-a"),
        Vec3::new(-1.5, 1.0, 0.0),
        "分组移动后成员 A",
    );
}

#[test]
fn hidden_parent_hides_the_whole_subtree() {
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
        .apply(Command::SetVisible {
            id: instance_id("parent"),
            visible: false,
        })
        .unwrap();
    let snapshot = session.snapshot().unwrap();
    let child = snapshot
        .instances
        .iter()
        .find(|entry| entry.id.as_str() == "child")
        .unwrap();
    assert!(!child.visible, "隐藏父级使子树不可见");
    assert!(
        !session.scene().effective_visible(&instance_id("child")),
        "编辑层同样判定不可见"
    );

    session
        .apply(Command::SetVisible {
            id: instance_id("parent"),
            visible: true,
        })
        .unwrap();
    assert!(
        session.scene().effective_visible(&instance_id("child")),
        "恢复可见后子树重新可见"
    );
}

#[test]
fn locked_parent_blocks_child_edits_until_unlocked() {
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

    for command in [
        Command::SetTransform {
            id: instance_id("child"),
            transform: Transform::from_translation(Vec3::new(1.0, 0.0, 0.0)),
        },
        Command::Delete {
            id: instance_id("child"),
        },
        Command::ReplaceAsset {
            id: instance_id("child"),
            asset: asset_id("table"),
        },
        Command::SetVisible {
            id: instance_id("child"),
            visible: false,
        },
    ] {
        let name = command.name();
        let error = session
            .apply(command)
            .err()
            .unwrap_or_else(|| panic!("锁定父级下必须拒绝「{name}」"));
        assert!(format!("{error:#}").contains("锁定"), "{name}：{error:#}");
    }

    // 子节点自身仍可查看与选中；解锁父节点后恢复可编辑。
    session
        .apply(Command::Select {
            ids: vec![instance_id("child")],
        })
        .unwrap();
    session
        .apply(Command::SetLocked {
            id: instance_id("parent"),
            locked: false,
        })
        .unwrap();
    session
        .apply(Command::SetTransform {
            id: instance_id("child"),
            transform: Transform::from_translation(Vec3::new(1.0, 0.0, 0.0)),
        })
        .unwrap();
    // 父节点是单位变换，子节点局部平移 (1,0,0) 即世界原点 (1,0,0)。
    assert_vec_close(
        world_origin(&session, "child"),
        Vec3::new(1.0, 0.0, 0.0),
        "解锁后子节点可编辑",
    );
}

#[test]
fn reparenting_keeps_the_world_transform() {
    let mut session = two_chairs();
    let before = world_matrix(&session, "chair-b");
    session
        .apply(Command::SetParent {
            id: instance_id("chair-b"),
            parent: Some(instance_id("chair-a")),
        })
        .unwrap();
    assert_matrix_close(
        world_matrix(&session, "chair-b"),
        before,
        "改父节点后世界矩阵不变",
    );
    assert_eq!(
        session
            .scene()
            .instance(&instance_id("chair-b"))
            .unwrap()
            .parent
            .as_ref()
            .map(|id| id.as_str()),
        Some("chair-a")
    );

    // 成环必须拒绝且不改动结构。
    let error = session
        .apply(Command::SetParent {
            id: instance_id("chair-a"),
            parent: Some(instance_id("chair-b")),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("环"), "{error:#}");
}

#[test]
fn hierarchy_rows_expose_depth_visibility_and_lock_state() {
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
            transform: Transform::IDENTITY,
        })
        .unwrap();
    session
        .apply(Command::Select {
            ids: vec![instance_id("child")],
        })
        .unwrap();
    session
        .apply(Command::SetLocked {
            id: instance_id("parent"),
            locked: true,
        })
        .unwrap();

    let rows = session.hierarchy();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id.as_str(), "parent");
    assert_eq!(rows[0].depth, 0);
    assert_eq!(rows[1].id.as_str(), "child");
    assert_eq!(rows[1].depth, 1);
    assert!(rows[1].selected);
    assert!(!rows[1].own_locked);
    assert!(rows[1].locked, "父级锁定使子行显示为锁定");
}
