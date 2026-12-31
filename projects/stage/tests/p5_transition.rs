//! P5.2 / A52：机位过渡 0/25/50/75/100% 帧、端点、跨 ±180° 最短弧、中断继承与不同帧率等时刻。

#[path = "p5_common/mod.rs"]
mod common;

use glam::{Quat, Vec3};
use stage::{
    camera::{
        Camera, CameraMode, CameraPose, CameraPreset, OutputAspect, camera_from_preset,
        interpolate_pose, slerp_shortest,
    },
    editor::{Command, EditorSession, Mode},
};

use common::{add_box, session_with_box};

const ASPECT: OutputAspect = OutputAspect::Landscape16x9;

fn camera_preset(
    id: &str,
    position: [f32; 3],
    yaw_degrees: f32,
    distance: f32,
    fov_y: f32,
    near: f32,
    far: f32,
) -> CameraPreset {
    let rotation = Quat::from_rotation_y(yaw_degrees.to_radians());
    let origin = Vec3::from_array(position);
    let target = origin + rotation * Vec3::NEG_Z * distance;
    CameraPreset {
        id: id.to_string(),
        position,
        target: target.to_array(),
        rotation: Some(rotation.to_array()),
        fov_y,
        near: Some(near),
        far: Some(far),
        aspect: Some(ASPECT),
        mode: CameraMode::Free,
        target_object: None,
        transition_secs: Some(1.0),
    }
}

fn session_with_cameras(presets: Vec<CameraPreset>) -> EditorSession {
    let mut session = session_with_box(Mode::Edit);
    add_box(&mut session, "orb", Vec3::new(0.0, 0.5, 0.0));
    session.set_viewport(1280, 720).unwrap();
    for preset in presets {
        session.apply(Command::AddCamera { preset }).unwrap();
    }
    session
}

fn target_camera(preset: &CameraPreset) -> Camera {
    let aspect = preset.aspect.unwrap().ratio();
    camera_from_preset(preset, aspect).unwrap()
}

fn assert_camera_close(actual: &Camera, expected: &Camera, label: &str, tol: f32) {
    let position_delta = (actual.position - expected.position).abs().max_element();
    let target_delta = (actual.target - expected.target).abs().max_element();
    let fov_delta = (actual.fov_y_degrees - expected.fov_y_degrees).abs();
    let near_delta = (actual.near - expected.near).abs();
    let far_delta = (actual.far - expected.far).abs();
    let angle = actual
        .orientation()
        .angle_between(expected.orientation())
        .to_degrees()
        .abs();
    assert!(
        position_delta <= tol
            && target_delta <= tol
            && fov_delta <= tol
            && near_delta <= tol
            && far_delta <= tol
            && angle <= 0.02
            && (actual.aspect - expected.aspect).abs() <= 1e-5,
        "{label}：实际 {actual:?}，期望 {expected:?}（位置差 {position_delta}、目标差 {target_delta}、FOV 差 {fov_delta}、近裁面差 {near_delta}、远裁面差 {far_delta}、朝向差 {angle}°、aspect 差 {}）",
        (actual.aspect - expected.aspect).abs()
    );
}

fn sequence_session() -> EditorSession {
    let cam_a = camera_preset("cam-a", [0.0, 1.0, 5.0], 0.0, 5.0, 40.0, 0.1, 80.0);
    let cam_b = camera_preset("cam-b", [2.0, 2.0, 4.0], 100.0, 4.5, 80.0, 0.5, 160.0);
    let cam_c = camera_preset("cam-c", [-1.0, 1.5, 4.5], -35.0, 4.0, 60.0, 0.2, 120.0);
    session_with_cameras(vec![cam_a, cam_b, cam_c])
}

#[test]
fn transition_samples_quarter_frames_endpoints_and_linear_fov() {
    let mut session = sequence_session();
    let cam_b = session
        .camera_config()
        .unwrap()
        .get("cam-b")
        .unwrap()
        .clone();
    let expected_end = target_camera(&cam_b);
    let undo = session.history().undo_len();

    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    let start_camera = *session.camera();
    assert_eq!(session.active_camera(), Some("cam-a"));
    assert!(!session.has_transition());

    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-b".into(),
            transition_secs: Some(1.0),
        })
        .unwrap();
    assert_eq!(session.transition_target(), Some("cam-b"));
    assert_eq!(session.transition_progress(), Some(0.0));
    assert_eq!(session.camera(), &start_camera, "0% 帧应保持当前实际姿态");

    let start_pose = CameraPose::from_camera(&start_camera);
    let end_pose = CameraPose::from_camera(&expected_end);
    let aspect = ASPECT.ratio();

    for (label, progress) in [("25%", 0.25_f32), ("50%", 0.5), ("75%", 0.75)] {
        session
            .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
            .unwrap();
        let expected = interpolate_pose(&start_pose, &end_pose, progress).to_camera(aspect);
        assert!(
            (session.transition_progress().unwrap() - progress).abs() < 1e-5,
            "{label} 进度应为 {progress}，实际 {:?}",
            session.transition_progress()
        );
        assert_camera_close(session.camera(), &expected, label, 1e-4);
        let camera = session.camera();
        assert!((camera.fov_y_degrees - (40.0 + 40.0 * progress)).abs() < 1e-4);
        assert!((camera.near - (0.1 + 0.4 * progress)).abs() < 1e-4);
        assert!((camera.far - (80.0 + 80.0 * progress)).abs() < 1e-4);
        assert!(session.has_transition());
    }

    // 最后 25% 到达 100%：精确落到目标相机并结束过渡。
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    assert!(!session.has_transition());
    assert_eq!(session.transition_progress(), None);
    assert_eq!(session.active_camera(), Some("cam-b"));
    assert_eq!(session.camera(), &expected_end, "100% 帧必须等于目标相机");
    assert_eq!(session.history().undo_len(), undo, "观察过渡不记历史");
}

#[test]
fn rotation_crosses_pm180_on_the_shortest_arc() {
    let cam_a = camera_preset("cam-a", [0.0, 1.0, 5.0], 170.0, 5.0, 50.0, 0.1, 100.0);
    let cam_b = camera_preset("cam-b", [0.0, 1.0, 5.0], -170.0, 5.0, 50.0, 0.1, 100.0);
    let mut session = session_with_cameras(vec![cam_a, cam_b]);
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    let start_rotation = session.camera().orientation();
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-b".into(),
            transition_secs: Some(1.0),
        })
        .unwrap();
    let end_rotation =
        target_camera(session.camera_config().unwrap().get("cam-b").unwrap()).orientation();
    assert!(
        (start_rotation.angle_between(end_rotation).to_degrees() - 20.0).abs() < 1e-3,
        "±170° 之间的最短弧应为 20°"
    );

    let expected_angles = [175.0_f32, 180.0, 185.0];
    let mut previous = start_rotation;
    for (step, expected_angle) in expected_angles.iter().enumerate() {
        session
            .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
            .unwrap();
        let actual = session.camera().orientation();
        // 185° 与 -175° 等价；用四元数夹角比较。
        let expected = Quat::from_rotation_y(expected_angle.to_radians());
        let error = actual.angle_between(expected).to_degrees();
        assert!(
            error < 0.01,
            "第 {} 帧应为 {expected_angle}°，实际偏差 {error}°",
            step + 1
        );
        let step_angle = previous.angle_between(actual).to_degrees();
        assert!(
            (step_angle - 5.0).abs() < 0.01,
            "每 25% 只应走 5°，实际 {step_angle}°"
        );
        previous = actual;
    }
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    let end = target_camera(session.camera_config().unwrap().get("cam-b").unwrap());
    assert_eq!(session.camera(), &end);
    assert!(
        start_rotation
            .angle_between(session.camera().orientation())
            .to_degrees()
            < 20.001
    );
}

#[test]
fn zero_duration_and_interrupted_switch_continue_from_current_pose() {
    let cam_a = camera_preset("cam-a", [0.0, 1.0, 5.0], 0.0, 5.0, 40.0, 0.1, 80.0);
    let cam_b = camera_preset("cam-b", [2.0, 2.0, 4.0], 100.0, 4.5, 80.0, 0.5, 160.0);
    let cam_c = camera_preset("cam-c", [-1.0, 1.5, 4.5], -35.0, 4.0, 60.0, 0.2, 120.0);
    let mut session = session_with_cameras(vec![cam_a.clone(), cam_b.clone(), cam_c.clone()]);

    // 零时长直接切换。
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    assert_eq!(session.camera(), &target_camera(&cam_a));
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-c".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    assert_eq!(session.camera(), &target_camera(&cam_c));
    assert!(!session.has_transition());
    assert_eq!(session.active_camera(), Some("cam-c"));

    // 中途再次切机位：以当前插值出来的实际姿态为起点。
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-b".into(),
            transition_secs: Some(1.0),
        })
        .unwrap();
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.4 })
        .unwrap();
    let mid_camera = *session.camera();
    let mid_pose = CameraPose::from_camera(&mid_camera);
    assert!(session.has_transition());
    assert!((session.transition_progress().unwrap() - 0.4).abs() < 1e-5);

    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-c".into(),
            transition_secs: Some(1.0),
        })
        .unwrap();
    assert_eq!(session.transition_target(), Some("cam-c"));
    assert_eq!(session.transition_progress(), Some(0.0));
    assert_eq!(session.camera(), &mid_camera, "中断切镜应保留当前插值姿态");

    let end_c = CameraPose::from_camera(&target_camera(&cam_c));
    let expected_mid = interpolate_pose(&mid_pose, &end_c, 0.5).to_camera(ASPECT.ratio());
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.5 })
        .unwrap();
    assert!(
        (session.transition_progress().unwrap() - 0.5).abs() < 1e-5,
        "中断后的新过渡从 0 开始计时"
    );
    assert_camera_close(session.camera(), &expected_mid, "中断后 50%", 1e-4);

    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.5 })
        .unwrap();
    assert!(!session.has_transition());
    assert_eq!(session.camera(), &target_camera(&cam_c));
    assert_eq!(session.active_camera(), Some("cam-c"));
}

#[test]
fn equal_time_matches_across_frame_rates() {
    fn run_frames(fps: u32, total_seconds: f32) -> EditorSession {
        let mut session = sequence_session();
        session
            .apply(Command::ViewSwitchCamera {
                id: "cam-a".into(),
                transition_secs: Some(0.0),
            })
            .unwrap();
        session
            .apply(Command::ViewSwitchCamera {
                id: "cam-b".into(),
                transition_secs: Some(1.0),
            })
            .unwrap();
        let frame_dt = 1.0 / fps as f32;
        let frames = (total_seconds * fps as f32).round() as u32;
        for _ in 0..frames {
            session
                .apply(Command::ViewAdvanceTransition {
                    delta_secs: frame_dt,
                })
                .unwrap();
        }
        session
    }

    let at_30 = run_frames(30, 0.5);
    let at_120 = run_frames(120, 0.5);
    let at_144 = run_frames(144, 0.5);
    let at_24 = run_frames(24, 0.5);
    assert_camera_close(at_30.camera(), at_120.camera(), "30fps vs 120fps", 1e-4);
    assert_camera_close(at_30.camera(), at_144.camera(), "30fps vs 144fps", 1e-4);
    assert_camera_close(at_30.camera(), at_24.camera(), "30fps vs 24fps", 1e-4);
    let p30 = at_30.transition_progress().unwrap();
    let p120 = at_120.transition_progress().unwrap();
    assert!((p30 - 0.5).abs() < 1e-4 && (p120 - 0.5).abs() < 1e-4);
    assert!((p30 - p120).abs() < 1e-5);

    // 非网格时刻 0.3 秒：30fps 9 帧 vs 120fps 36 帧。
    let quarter_30 = run_frames(30, 0.3);
    let quarter_120 = run_frames(120, 0.3);
    assert_camera_close(
        quarter_30.camera(),
        quarter_120.camera(),
        "0.3s 30fps vs 120fps",
        1e-4,
    );

    // 继续推进后都精确到达同一终点。
    let mut finish_a = at_30;
    let mut finish_b = at_120;
    for session in [&mut finish_a, &mut finish_b] {
        session
            .apply(Command::ViewAdvanceTransition { delta_secs: 0.6 })
            .unwrap();
        assert!(!session.has_transition());
    }
    let end = target_camera(finish_a.camera_config().unwrap().get("cam-b").unwrap());
    assert_eq!(finish_a.camera(), &end);
    assert_eq!(finish_b.camera(), &end);
}

#[test]
fn transition_inputs_are_validated_and_noop_without_transition() {
    let mut session = sequence_session();
    assert!(!session.has_transition());
    let before = *session.camera();
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.5 })
        .unwrap();
    assert_eq!(session.camera(), &before);

    for command in [
        Command::ViewAdvanceTransition { delta_secs: -0.1 },
        Command::ViewAdvanceTransition {
            delta_secs: f32::NAN,
        },
        Command::ViewSwitchCamera {
            id: "missing".into(),
            transition_secs: Some(1.0),
        },
        Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(-1.0),
        },
        Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(f32::NAN),
        },
    ] {
        let error = session.apply(command).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("过渡") || message.contains("不存在"),
            "错误类别不符：{message}"
        );
    }
    assert_eq!(session.camera(), &before);
    assert!(!session.has_transition());
}

#[test]
fn slerp_shortest_handles_opposite_and_near_identical_rotations() {
    let a = Quat::from_rotation_y(170.0_f32.to_radians());
    let b = Quat::from_rotation_y(-170.0_f32.to_radians());
    for (t, expected_deg) in [
        (0.0_f32, 170.0_f32),
        (0.25, 175.0),
        (0.5, 180.0),
        (0.75, 185.0),
        (1.0, 190.0),
    ] {
        let q = slerp_shortest(a, b, t);
        let expected = Quat::from_rotation_y(expected_deg.to_radians());
        let error = q.angle_between(expected).to_degrees();
        assert!(error < 0.01, "t={t} 偏差 {error}°");
    }
    let c = Quat::from_rotation_x(30.0_f32.to_radians());
    let same = slerp_shortest(c, c, 0.5);
    assert!(same.angle_between(c).to_degrees() < 0.01);
}
