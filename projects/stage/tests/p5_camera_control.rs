//! P5.1 / P5.3 逻辑：机位增删改默认、校验、观察模式、目标丢失、运行模式权限与画幅拾取。

#[path = "p5_common/mod.rs"]
mod common;

use glam::{Quat, Vec3};
use stage::{
    camera::{CameraMode, OutputAspect, PixelRect},
    editor::{Command, Mode},
    scene::{InstanceId, Transform},
};

use common::{add_box, preset, session_with_box};

fn instance(id: &str) -> InstanceId {
    InstanceId::new(id).unwrap()
}

fn camera_json(session: &stage::editor::EditorSession) -> String {
    serde_json::to_string(&session.author().cameras).unwrap()
}

#[test]
fn camera_crud_default_history_and_author_json() {
    let mut session = session_with_box(Mode::Edit);
    add_box(&mut session, "orb", Vec3::new(0.5, 0.25, -1.0));
    session.set_viewport(1280, 720).unwrap();
    let undo_before = session.history().undo_len();

    let mut fixed = preset("cam-fixed", [0.0, 1.8, 5.0], [0.0, 0.5, 0.0], 45.0);
    fixed.rotation = Some(Quat::from_rotation_y(10.0_f32.to_radians()).to_array());
    fixed.near = Some(0.1);
    fixed.far = Some(80.0);
    fixed.aspect = Some(OutputAspect::Landscape16x9);
    fixed.mode = CameraMode::Fixed;
    fixed.transition_secs = Some(0.25);
    session
        .apply(Command::AddCamera {
            preset: fixed.clone(),
        })
        .unwrap();
    assert_eq!(session.history().undo_len(), undo_before + 1);
    assert_eq!(session.camera_presets().len(), 1);
    assert_eq!(session.active_camera(), Some("cam-fixed"));
    assert_eq!(session.observe_mode(), CameraMode::Fixed);

    let mut target = preset("cam-target", [2.5, 1.2, 3.0], [0.0, 0.5, -1.0], 55.0);
    target.near = Some(0.05);
    target.far = Some(60.0);
    target.aspect = Some(OutputAspect::Portrait9x16);
    target.mode = CameraMode::Target;
    target.target_object = Some("orb".into());
    target.transition_secs = Some(0.75);
    session
        .apply(Command::AddCamera {
            preset: target.clone(),
        })
        .unwrap();
    assert_eq!(session.camera_presets().len(), 2);
    assert_eq!(session.camera_presets()[1].mode, CameraMode::Target);
    assert_eq!(
        session.camera_presets()[1].target_object.as_deref(),
        Some("orb")
    );

    let mut free = preset("cam-free", [0.0, 1.5, 4.0], [0.0, 0.0, 0.0], 60.0);
    free.aspect = Some(OutputAspect::Portrait9x16);
    free.mode = CameraMode::Free;
    session.apply(Command::AddCamera { preset: free }).unwrap();
    assert_eq!(session.camera_presets().len(), 3);

    session
        .apply(Command::SetDefaultCamera {
            id: Some("cam-fixed".into()),
        })
        .unwrap();
    assert_eq!(session.default_camera_id().as_deref(), Some("cam-fixed"));
    let config = session.camera_config().unwrap();
    let saved = config.get("cam-fixed").unwrap();
    assert_eq!(saved.near, Some(0.1));
    assert_eq!(saved.far, Some(80.0));
    assert_eq!(saved.aspect, Some(OutputAspect::Landscape16x9));
    assert_eq!(saved.mode, CameraMode::Fixed);
    assert_eq!(saved.transition_secs, Some(0.25));
    assert!(saved.rotation.is_some());

    // 删除默认机位引用：默认引用同时清空，历史增加一条。
    let undo_remove = session.history().undo_len();
    session
        .apply(Command::RemoveCamera {
            id: "cam-fixed".into(),
        })
        .unwrap();
    assert_eq!(session.camera_presets().len(), 2);
    assert_eq!(session.default_camera_id(), None);
    assert_eq!(session.history().undo_len(), undo_remove + 1);

    // 重复 ID 被拒绝，作者配置与历史不变。
    let before = camera_json(&session);
    let undo_before_dup = session.history().undo_len();
    let duplicate = session
        .apply(Command::AddCamera {
            preset: preset("cam-free", [1.0, 1.0, 1.0], [0.0, 0.0, 0.0], 45.0),
        })
        .unwrap_err();
    assert!(format!("{duplicate:#}").contains("重复"));
    assert_eq!(camera_json(&session), before);
    assert_eq!(session.history().undo_len(), undo_before_dup);

    // 更新保留全部字段并记历史。
    let mut updated = session
        .camera_config()
        .unwrap()
        .get("cam-free")
        .unwrap()
        .clone();
    updated.fov_y = 70.0;
    updated.near = Some(0.2);
    updated.far = Some(50.0);
    updated.mode = CameraMode::Orbit;
    session
        .apply(Command::SetCamera { preset: updated })
        .unwrap();
    assert_eq!(
        session
            .camera_config()
            .unwrap()
            .get("cam-free")
            .unwrap()
            .fov_y,
        70.0
    );
    assert_eq!(session.observe_mode(), CameraMode::Orbit);

    // 默认引用必须闭合；清除默认机位可用 None。
    let bad_default = session
        .apply(Command::SetDefaultCamera {
            id: Some("ghost".into()),
        })
        .unwrap_err();
    assert!(format!("{bad_default:#}").contains("不存在"));
    session
        .apply(Command::SetDefaultCamera {
            id: Some("cam-target".into()),
        })
        .unwrap();
    assert_eq!(session.default_camera_id().as_deref(), Some("cam-target"));
    session
        .apply(Command::SetDefaultCamera { id: None })
        .unwrap();
    assert_eq!(session.default_camera_id(), None);

    // 删除活动机位：活动引用清空。
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-target".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    assert_eq!(session.active_camera(), Some("cam-target"));
    session
        .apply(Command::RemoveCamera {
            id: "cam-target".into(),
        })
        .unwrap();
    assert_eq!(session.active_camera(), None);
    assert_eq!(session.camera_presets().len(), 1);

    let cameras = session.author().cameras.as_array().unwrap();
    assert_eq!(cameras[0]["id"], "cam-free");
    assert_eq!(cameras[0]["fov_y"], 70.0);
    assert!((cameras[0]["near"].as_f64().unwrap() - 0.2).abs() < 1e-6);
    assert!((cameras[0]["far"].as_f64().unwrap() - 50.0).abs() < 1e-6);
    assert_eq!(cameras[0]["mode"], "orbit");
}

#[test]
fn fov_and_clip_validation_rejects_bad_presets_without_side_effects() {
    let mut session = session_with_box(Mode::Edit);
    session.set_viewport(1280, 720).unwrap();
    session
        .apply(Command::AddCamera {
            preset: preset("keep", [0.0, 1.0, 4.0], [0.0, 0.0, 0.0], 50.0),
        })
        .unwrap();
    let before = camera_json(&session);
    let undo = session.history().undo_len();
    let cases: Vec<(Box<dyn Fn(&mut stage::camera::CameraPreset)>, &str)> = vec![
        (Box::new(|p| p.fov_y = 0.0), "FOV"),
        (Box::new(|p| p.fov_y = 180.0), "FOV"),
        (Box::new(|p| p.fov_y = -10.0), "FOV"),
        (Box::new(|p| p.fov_y = f32::NAN), "FOV"),
        (
            Box::new(|p| {
                p.near = Some(0.0);
                p.far = Some(10.0);
            }),
            "近裁面",
        ),
        (
            Box::new(|p| {
                p.near = Some(-1.0);
                p.far = Some(10.0);
            }),
            "近裁面",
        ),
        (
            Box::new(|p| {
                p.near = Some(10.0);
                p.far = Some(10.0);
            }),
            "远裁面",
        ),
        (
            Box::new(|p| {
                p.near = Some(10.0);
                p.far = Some(5.0);
            }),
            "远裁面",
        ),
        (Box::new(|p| p.near = Some(1.0)), "同时提供"),
        (Box::new(|p| p.far = Some(10.0)), "同时提供"),
        (
            Box::new(|p| p.rotation = Some([0.0, 0.0, 0.0, 0.0])),
            "rotation",
        ),
        (
            Box::new(|p| {
                p.mode = CameraMode::Target;
                p.target_object = None;
            }),
            "target_object",
        ),
        (
            Box::new(|p| p.transition_secs = Some(-0.5)),
            "transition_secs",
        ),
        (Box::new(|p| p.id = "  ".into()), "ID"),
        (
            Box::new(|p| {
                p.position = [0.0, 0.0, 0.0];
                p.target = [0.0, 0.0, 0.0];
            }),
            "重合",
        ),
    ];
    for (mutate, expected) in cases {
        let mut bad = preset("bad", [0.0, 1.0, 4.0], [0.0, 0.0, 0.0], 45.0);
        mutate(&mut bad);
        let error = session
            .apply(Command::AddCamera {
                preset: bad.clone(),
            })
            .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains(expected), "缺少 {expected}: {message}");
        let error = session
            .apply(Command::SetCamera { preset: bad })
            .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains(expected), "更新缺少 {expected}: {message}");
    }
    assert_eq!(session.camera_presets().len(), 1);
    assert_eq!(camera_json(&session), before);
    assert_eq!(session.history().undo_len(), undo);

    let mut valid = preset("clip-ok", [0.0, 1.0, 4.0], [0.0, 0.0, 0.0], 45.0);
    valid.near = Some(0.1);
    valid.far = Some(90.0);
    session.apply(Command::AddCamera { preset: valid }).unwrap();
    assert_eq!(session.camera_presets().len(), 2);
}

#[test]
fn observe_modes_free_orbit_fixed_and_target_with_loss_recovery() {
    let mut session = session_with_box(Mode::Edit);
    add_box(&mut session, "orb", Vec3::new(1.5, 0.75, -2.0));
    session.set_viewport(1280, 720).unwrap();

    let mut fixed = preset("cam-fixed", [0.0, 1.8, 5.0], [0.0, 0.5, 0.0], 45.0);
    fixed.near = Some(0.1);
    fixed.far = Some(80.0);
    fixed.aspect = Some(OutputAspect::Landscape16x9);
    fixed.mode = CameraMode::Fixed;
    session.apply(Command::AddCamera { preset: fixed }).unwrap();
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-fixed".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    assert_eq!(session.observe_mode(), CameraMode::Fixed);
    let fixed_camera = *session.camera();
    let author_before = camera_json(&session);
    let undo_before = session.history().undo_len();

    for (label, command) in [
        (
            "飞",
            Command::ViewFly {
                forward: 1.0,
                right: 0.0,
                up: 0.0,
            },
        ),
        (
            "转",
            Command::ViewLook {
                yaw_degrees: 10.0,
                pitch_degrees: 0.0,
            },
        ),
        (
            "环绕",
            Command::ViewOrbit {
                yaw_degrees: 15.0,
                pitch_degrees: 0.0,
            },
        ),
        (
            "设镜头",
            Command::ViewSetCamera {
                position: Vec3::new(0.0, 1.0, 4.0),
                target: Vec3::ZERO,
            },
        ),
        ("取景", Command::ViewFrame),
    ] {
        let error = session.apply(command).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("固定机位"),
            "{label} 在固定模式下应被拒绝：{message}"
        );
    }
    assert_eq!(session.camera(), &fixed_camera);
    assert_eq!(session.history().undo_len(), undo_before);

    // 切到自由观察后允许飞行与转向。
    session
        .apply(Command::ViewSetObserveMode {
            mode: CameraMode::Free,
            target_object: None,
        })
        .unwrap();
    let before_fly = *session.camera();
    let (forward, right, up) = before_fly.basis();
    session
        .apply(Command::ViewFly {
            forward: 1.0,
            right: 0.5,
            up: 0.25,
        })
        .unwrap();
    let expected_shift = forward + right * 0.5 + up * 0.25;
    assert!((session.camera().position - (before_fly.position + expected_shift)).length() < 1e-4);
    assert!((session.camera().target - (before_fly.target + expected_shift)).length() < 1e-4);
    let before_look = *session.camera();
    session
        .apply(Command::ViewLook {
            yaw_degrees: 30.0,
            pitch_degrees: 10.0,
        })
        .unwrap();
    let before_distance = (before_look.target - before_look.position).length();
    let after_distance = (session.camera().target - session.camera().position).length();
    assert!((before_distance - after_distance).abs() < 1e-4);
    assert!(
        session
            .camera()
            .orientation()
            .angle_between(before_look.orientation())
            .abs()
            > 0.05
    );

    // 轨道：绕目标转动，保持距离与目标。
    session
        .apply(Command::ViewSetCamera {
            position: Vec3::new(0.0, 1.0, 4.0),
            target: Vec3::new(0.0, 0.0, 0.0),
        })
        .unwrap();
    session
        .apply(Command::ViewSetObserveMode {
            mode: CameraMode::Orbit,
            target_object: None,
        })
        .unwrap();
    session
        .apply(Command::ViewOrbit {
            yaw_degrees: 90.0,
            pitch_degrees: 0.0,
        })
        .unwrap();
    let orbit_camera = session.camera();
    assert!((orbit_camera.position - Vec3::new(4.0, 1.0, 0.0)).length() < 1e-4);
    assert_eq!(orbit_camera.target, Vec3::ZERO);

    // 目标观察：看向世界原点；移动目标后跟随；隐藏/删除保留最后有效姿态并提示。
    session
        .apply(Command::ViewSetObserveMode {
            mode: CameraMode::Target,
            target_object: Some("orb".into()),
        })
        .unwrap();
    assert_eq!(session.target_object(), Some("orb"));
    assert_eq!(session.camera_warning(), None);
    assert!((session.camera().target - Vec3::new(1.5, 0.75, -2.0)).length() < 1e-5);
    assert!(!session.camera().position.is_nan());

    session
        .apply(Command::SetTransform {
            id: instance("orb"),
            transform: Transform::from_translation(Vec3::new(2.0, 1.0, -1.0)),
        })
        .unwrap();
    assert!((session.camera().target - Vec3::new(2.0, 1.0, -1.0)).length() < 1e-5);
    assert_eq!(session.camera_warning(), None);

    let saved_pose = *session.camera();
    session
        .apply(Command::SetVisible {
            id: instance("orb"),
            visible: false,
        })
        .unwrap();
    assert_eq!(session.camera(), &saved_pose);
    let warning = session.camera_warning().expect("隐藏目标应有提示");
    assert!(warning.contains("丢失或不可见"), "{warning}");
    assert_eq!(session.target_object(), Some("orb"));

    session
        .apply(Command::SetVisible {
            id: instance("orb"),
            visible: true,
        })
        .unwrap();
    assert_eq!(session.camera_warning(), None);
    assert!((session.camera().target - Vec3::new(2.0, 1.0, -1.0)).length() < 1e-5);

    let saved_pose = *session.camera();
    session
        .apply(Command::Delete {
            id: instance("orb"),
        })
        .unwrap();
    assert_eq!(session.camera(), &saved_pose);
    assert!(session.camera_warning().unwrap().contains("丢失或不可见"));
    session.apply(Command::Undo).unwrap();
    assert_eq!(session.camera_warning(), None);
    assert!((session.camera().target - Vec3::new(2.0, 1.0, -1.0)).length() < 1e-5);

    let error = session
        .apply(Command::ViewSetObserveMode {
            mode: CameraMode::Target,
            target_object: Some("ghost".into()),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("不存在"));
    assert_eq!(session.observe_mode(), CameraMode::Target);
    assert_eq!(session.target_object(), Some("orb"));
    assert_eq!(
        camera_json(&session),
        author_before,
        "运行时观察不得写作者配置"
    );
}

#[test]
fn run_mode_rejects_camera_edits_and_view_never_writes_author() {
    let mut session = session_with_box(Mode::Edit);
    add_box(&mut session, "orb", Vec3::new(0.0, 0.5, 0.0));
    session.set_viewport(1280, 720).unwrap();
    session
        .apply(Command::AddCamera {
            preset: preset("cam-a", [0.0, 1.5, 4.0], [0.0, 0.0, 0.0], 45.0),
        })
        .unwrap();
    session
        .apply(Command::SetDefaultCamera {
            id: Some("cam-a".into()),
        })
        .unwrap();
    let author_before = camera_json(&session);
    let default_before = session.author().default_camera.clone();
    let undo = session.history().undo_len();
    session.set_mode(Mode::Run);

    let mut extra = preset("cam-b", [1.0, 1.0, 3.0], [0.0, 0.0, 0.0], 50.0);
    extra.mode = CameraMode::Fixed;
    for command in [
        Command::AddCamera {
            preset: extra.clone(),
        },
        Command::SetCamera { preset: extra },
        Command::RemoveCamera { id: "cam-a".into() },
        Command::SetDefaultCamera {
            id: Some("cam-b".into()),
        },
        Command::SetDefaultCamera { id: None },
    ] {
        let error = session.apply(command).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("运行模式拒绝执行编辑命令"),
            "运行模式应拒绝写机位：{message}"
        );
    }
    assert_eq!(camera_json(&session), author_before);
    assert_eq!(session.author().default_camera, default_before);
    assert_eq!(session.history().undo_len(), undo);
    assert_eq!(session.camera_presets().len(), 1);

    // 运行模式下观察命令允许且不写作者配置、不记历史。
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    session
        .apply(Command::ViewSetObserveMode {
            mode: CameraMode::Free,
            target_object: None,
        })
        .unwrap();
    session
        .apply(Command::ViewSetOutputAspect {
            aspect: Some(OutputAspect::Portrait9x16),
        })
        .unwrap();
    session
        .apply(Command::ViewFly {
            forward: 0.2,
            right: 0.0,
            up: 0.0,
        })
        .unwrap();
    session
        .apply(Command::ViewLook {
            yaw_degrees: 15.0,
            pitch_degrees: -5.0,
        })
        .unwrap();
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.1 })
        .unwrap();
    assert_eq!(camera_json(&session), author_before);
    assert_eq!(session.author().default_camera, default_before);
    assert_eq!(session.history().undo_len(), undo);
    assert_eq!(session.default_camera_id().as_deref(), Some("cam-a"));
}

#[test]
fn output_aspect_fits_exact_rect_and_pick_respects_letterbox() {
    let mut session = session_with_box(Mode::Edit);
    add_box(&mut session, "ball", Vec3::ZERO);
    session.set_viewport(1000, 1000).unwrap();
    session
        .apply(Command::ViewSetCamera {
            position: Vec3::new(0.0, 0.0, 6.0),
            target: Vec3::ZERO,
        })
        .unwrap();
    let undo = session.history().undo_len();
    let author = camera_json(&session);

    assert!(
        session
            .pick(500.0, 500.0, 1000.0, 1000.0)
            .unwrap()
            .is_some()
    );
    session
        .apply(Command::ViewSetOutputAspect {
            aspect: Some(OutputAspect::Landscape16x9),
        })
        .unwrap();
    let rect = session.render_rect();
    assert_eq!(
        rect,
        PixelRect::fit_aspect(1000, 1000, OutputAspect::Landscape16x9)
    );
    assert_eq!((rect.width, rect.height), (992, 558));
    assert_eq!((rect.x, rect.y), (4, 221));
    assert_eq!(rect.width % 16, 0);
    assert_eq!(rect.height % 9, 0);
    assert!((session.camera().aspect - 16.0 / 9.0).abs() < 1e-6);
    assert!(
        session
            .pick(500.0, 500.0, 1000.0, 1000.0)
            .unwrap()
            .is_some()
    );
    assert!(
        session.pick(500.0, 10.0, 1000.0, 1000.0).unwrap().is_none(),
        "顶部黑边不应拾取"
    );
    assert!(
        session.pick(1.0, 500.0, 1000.0, 1000.0).unwrap().is_none(),
        "左侧黑边不应拾取"
    );

    // 改变窗口比例：固定画幅不变形，只改内框大小与居中位置。
    session.set_viewport(800, 600).unwrap();
    let rect = session.render_rect();
    assert_eq!((rect.width, rect.height), (800, 450));
    assert_eq!((rect.x, rect.y), (0, 75));
    assert!((session.camera().aspect - 16.0 / 9.0).abs() < 1e-6);
    assert!(session.pick(400.0, 300.0, 800.0, 600.0).unwrap().is_some());
    assert!(session.pick(400.0, 10.0, 800.0, 600.0).unwrap().is_none());

    session
        .apply(Command::ViewSetOutputAspect {
            aspect: Some(OutputAspect::Portrait9x16),
        })
        .unwrap();
    let rect = session.render_rect();
    assert_eq!((rect.width, rect.height), (333, 592));
    assert_eq!(rect.width % 9, 0);
    assert_eq!(rect.height % 16, 0);
    assert!((session.camera().aspect - 9.0 / 16.0).abs() < 1e-6);
    assert!(session.pick(400.0, 300.0, 800.0, 600.0).unwrap().is_some());
    assert!(session.pick(10.0, 300.0, 800.0, 600.0).unwrap().is_none());

    // 回到跟随窗口：铺满视口并使用窗口宽高比。
    session
        .apply(Command::ViewSetOutputAspect { aspect: None })
        .unwrap();
    assert_eq!(session.render_rect(), PixelRect::full(800, 600));
    assert!((session.camera().aspect - 4.0 / 3.0).abs() < 1e-6);
    assert!(session.pick(400.0, 300.0, 800.0, 600.0).unwrap().is_some());

    // 固定画幅时视口继续变化，画幅比例保持不变。
    session
        .apply(Command::ViewSetOutputAspect {
            aspect: Some(OutputAspect::Landscape16x9),
        })
        .unwrap();
    session.set_viewport(600, 1000).unwrap();
    assert!((session.camera().aspect - 16.0 / 9.0).abs() < 1e-6);
    let rect = session.render_rect();
    assert_eq!(rect.width % 16, 0);
    assert_eq!(rect.height % 9, 0);
    assert_eq!(session.history().undo_len(), undo);
    assert_eq!(camera_json(&session), author);
}
