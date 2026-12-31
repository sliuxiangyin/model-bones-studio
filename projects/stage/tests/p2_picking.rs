//! P2.2 / A22 的逻辑部分：遮挡、父级状态、空白取消与视口坐标换算。
//!
//! 像素级截图由 stage-editor 实机窗口提供，这里验证可复现的拾取判定。

#[path = "p2_common/mod.rs"]
mod common;

use glam::Vec3;
use stage::{
    editor::{Command, Mode},
    scene::Transform,
    spatial::ViewportLayout,
};

use common::{asset_id, instance_id, session_with_assets, two_chairs};

/// 相机正对 -Z 方向、距离 6 米，视口 400x300。
fn front_session() -> stage::editor::EditorSession {
    let mut session = session_with_assets(Mode::Edit);
    session.set_viewport(400, 300).unwrap();
    session
        .apply(Command::ViewSetCamera {
            position: Vec3::new(0.0, 0.0, 6.0),
            target: Vec3::new(0.0, 0.0, 0.0),
        })
        .unwrap();
    session
}

#[test]
fn picking_returns_the_nearest_visible_surface() {
    let mut session = front_session();
    // 两个盒子沿视线前后重叠：front 在 z=1，back 在 z=-1。
    session
        .apply(Command::CreateInstance {
            id: instance_id("front"),
            name: "前".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_translation(Vec3::new(0.0, 0.0, 1.0)),
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: instance_id("back"),
            name: "后".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::from_translation(Vec3::new(0.0, 0.0, -1.0)),
        })
        .unwrap();

    let hit = session
        .pick(200.0, 150.0, 400.0, 300.0)
        .unwrap()
        .expect("屏幕中心应命中");
    assert_eq!(
        hit.instance.as_str(),
        "front",
        "遮挡关系：应选中最前面的表面"
    );

    // 移走前面的盒子后，同一像素应命中后面的盒子。
    session
        .apply(Command::SetTransform {
            id: instance_id("front"),
            transform: Transform::from_translation(Vec3::new(0.0, 0.0, 8.0)),
        })
        .unwrap();
    let hit = session.pick(200.0, 150.0, 400.0, 300.0).unwrap().unwrap();
    assert_eq!(hit.instance.as_str(), "back");
}

#[test]
fn blank_click_returns_no_hit_and_clears_the_selection() {
    let mut session = front_session();
    session
        .apply(Command::CreateInstance {
            id: instance_id("box"),
            name: "盒".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::IDENTITY,
        })
        .unwrap();
    session
        .apply(Command::Select {
            ids: vec![instance_id("box")],
        })
        .unwrap();
    assert!(
        session.pick(5.0, 5.0, 400.0, 300.0).unwrap().is_none(),
        "空白处不应命中"
    );
    session.apply(Command::ClearSelection).unwrap();
    assert!(session.selection().is_empty());
}

#[test]
fn hidden_parent_makes_the_subtree_unpickable() {
    let mut session = front_session();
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
    assert!(session.pick(200.0, 150.0, 400.0, 300.0).unwrap().is_some());

    session
        .apply(Command::SetVisible {
            id: instance_id("parent"),
            visible: false,
        })
        .unwrap();
    assert!(
        session.pick(200.0, 150.0, 400.0, 300.0).unwrap().is_none(),
        "隐藏父级下的子树不可拾取"
    );
}

#[test]
fn locked_parent_still_allows_viewing_and_picking() {
    let mut session = front_session();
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
        .apply(Command::SetLocked {
            id: instance_id("parent"),
            locked: true,
        })
        .unwrap();

    let hit = session
        .pick(200.0, 150.0, 400.0, 300.0)
        .unwrap()
        .expect("锁定对象允许查看与选中");
    session
        .apply(Command::Select {
            ids: vec![hit.instance.clone()],
        })
        .unwrap();
    assert_eq!(session.selection().len(), 1);
    assert!(
        session
            .apply(Command::SetTransform {
                id: hit.instance.clone(),
                transform: Transform::from_translation(Vec3::new(3.0, 0.0, 0.0)),
            })
            .is_err(),
        "锁定对象禁止修改"
    );
}

#[test]
fn group_nodes_are_not_pickable() {
    let mut session = front_session();
    session
        .apply(Command::CreateGroup {
            id: instance_id("empty-group"),
            name: "空分组".into(),
            parent: None,
            transform: Transform::IDENTITY,
        })
        .unwrap();
    assert!(session.pick(200.0, 150.0, 400.0, 300.0).unwrap().is_none());
}

#[test]
fn window_coordinates_map_to_viewport_pixels_across_dpi_and_panel_offsets() {
    let mut session = front_session();
    session
        .apply(Command::CreateInstance {
            id: instance_id("box"),
            name: "盒".into(),
            asset: asset_id("chair"),
            parent: None,
            transform: Transform::IDENTITY,
        })
        .unwrap();

    // 视口在窗口里的位置：左侧 240 逻辑像素的层级树、上方 40 逻辑像素的工具条。
    let layout = ViewportLayout::new(240.0, 40.0, 400.0, 300.0);
    // 缩放 1.0：窗口 (440, 190) → 视口 (200, 150)，命中盒子中心。
    let (x, y) = layout.to_viewport(440.0, 190.0, 1.0).unwrap();
    assert!(session.pick(x, y, 400.0, 300.0).unwrap().is_some());

    // 缩放 1.25：同一个窗口坐标落在视口 (250, 187.5)，视口像素尺寸变成 500x375。
    let (x, y) = layout.to_viewport(440.0, 190.0, 1.25).unwrap();
    let (width, height) = layout.pixel_size(1.25);
    assert!((width - 500.0).abs() < 1e-4 && (height - 375.0).abs() < 1e-4);
    assert!(
        session.pick(x, y, width, height).unwrap().is_some(),
        "DPI 换算后仍应命中同一对象"
    );

    // 点在层级树上：换算失败，不应触发拾取。
    assert!(layout.to_viewport(100.0, 190.0, 1.25).is_none());
}

#[test]
fn picking_respects_the_current_camera_after_orbit() {
    let mut session = two_chairs();
    session.set_viewport(400, 300).unwrap();
    session
        .apply(Command::ViewSetCamera {
            position: Vec3::new(0.0, 0.0, 6.0),
            target: Vec3::new(0.0, 0.0, 0.0),
        })
        .unwrap();
    let left = session.pick(120.0, 150.0, 400.0, 300.0).unwrap();
    assert_eq!(
        left.map(|hit| hit.instance.as_str().to_string()),
        Some("chair-a".to_string()),
        "正对时左侧应命中椅子甲"
    );
    assert!(
        session.pick(200.0, 150.0, 400.0, 300.0).unwrap().is_none(),
        "两把椅子之间是空白"
    );

    session
        .apply(Command::ViewOrbit {
            yaw_degrees: 90.0,
            pitch_degrees: 0.0,
        })
        .unwrap();
    // 绕 +Y 转 90° 后相机在 +X 一侧，两把椅子沿视线前后排列，屏幕中心命中更近的椅子乙。
    let after = session.pick(200.0, 150.0, 400.0, 300.0).unwrap();
    assert_eq!(
        after.map(|hit| hit.instance.as_str().to_string()),
        Some("chair-b".to_string()),
        "环绕后同一像素应换成另一把椅子"
    );
}
