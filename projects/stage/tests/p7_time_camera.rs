//! P7 A71：宿主本地时间与镜头单调时钟分离。
//!
//! 注入午夜、时区变化、系统时间回拨与休眠恢复样本，核对镜头静态姿态、
//! 过渡进度与矩阵只随显式 delta 推进，不随墙钟跳变、回退或产生非有限值。

use glam::{Quat, Vec3};
use stage::{
    camera::{Camera, CameraMode, CameraPreset, OutputAspect},
    editor::{Command, EditorSession, Mode},
    environment::LocalTimeSample,
    scene::{DaylightDesc, DaylightPreset, EnvironmentDesc},
};

#[path = "p5_common/mod.rs"]
mod common;

fn sample(text: &str) -> LocalTimeSample {
    LocalTimeSample::parse(text).expect("时间规格应有效")
}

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
        aspect: Some(OutputAspect::Landscape16x9),
        mode: CameraMode::Free,
        target_object: None,
        transition_secs: Some(1.0),
    }
}

fn session_with_cameras() -> EditorSession {
    let mut session = common::session_with_box(Mode::Edit);
    common::add_box(&mut session, "orb", Vec3::new(0.0, 0.5, 0.0));
    session.set_viewport(1280, 720).unwrap();
    let environment = EnvironmentDesc {
        daylight: Some(DaylightDesc {
            enabled: true,
            preset: DaylightPreset::DemoCycle,
        }),
        ..EnvironmentDesc::default()
    };
    session
        .apply(Command::SetEnvironment { environment })
        .unwrap();
    let cam_a = camera_preset("cam-a", [0.0, 1.0, 5.0], 0.0, 5.0, 40.0, 0.1, 80.0);
    let cam_b = camera_preset("cam-b", [2.0, 2.0, 4.0], 100.0, 4.5, 80.0, 0.5, 160.0);
    session.apply(Command::AddCamera { preset: cam_a }).unwrap();
    session.apply(Command::AddCamera { preset: cam_b }).unwrap();
    session
}

fn assert_matrices_valid(camera: &Camera, label: &str) {
    assert!(camera.validate().is_ok(), "{label}：相机字段无效");
    let view = camera.view();
    let projection = camera.projection();
    let view_projection = camera.view_projection();
    for (name, matrix) in [
        ("view", view),
        ("projection", projection),
        ("view_projection", view_projection),
    ] {
        for (index, value) in matrix.to_cols_array().iter().enumerate() {
            assert!(
                value.is_finite(),
                "{label}：{name}[{index}] 不是有限值：{value}"
            );
        }
    }
    let determinant = view.determinant();
    assert!(
        (determinant.abs() - 1.0).abs() < 1e-3,
        "{label}：视图矩阵行列式应接近 ±1，实际 {determinant}"
    );
    assert!(
        projection.w_axis.is_finite()
            && projection.z_axis.w.is_finite()
            && projection.w_axis.w.is_finite(),
        "{label}：投影矩阵含非有限值"
    );
    assert!(
        projection.z_axis.w.abs() > 1e-6,
        "{label}：投影矩阵深度列 w 分量不应为零"
    );
    assert!(
        camera.position.is_finite()
            && camera.target.is_finite()
            && (camera.target - camera.position).length() > 1e-5,
        "{label}：相机位置/目标退化"
    );
}

fn assert_camera_close(actual: &Camera, expected: &Camera, label: &str) {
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
        position_delta <= 1e-5
            && target_delta <= 1e-5
            && fov_delta <= 1e-4
            && near_delta <= 1e-5
            && far_delta <= 1e-4
            && angle <= 0.02,
        "{label}：实际 {actual:?}，期望 {expected:?}（位置差 {position_delta}、目标差 {target_delta}、FOV 差 {fov_delta}、近裁面差 {near_delta}、远裁面差 {far_delta}、朝向差 {angle}°）"
    );
}

const DISTURBANCES: [(&str, &str); 5] = [
    ("午夜前", "2026-12-31T23:59:59.000+08:00"),
    ("午夜后跨日", "2027-01-01T00:00:00.000+08:00"),
    ("时区变化", "2026-06-01T00:00:00.000-05:00"),
    ("系统时间回拨", "2026-06-01T11:58:00.000Z"),
    ("休眠恢复前跳", "2026-06-01T20:30:00.000Z"),
];

#[test]
fn host_clock_changes_never_move_static_camera_or_break_matrices() {
    let mut session = session_with_cameras();
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    let static_camera = *session.camera();
    let expected_source = "实时";
    let undo_before = session.history().undo_len();

    for (label, text) in DISTURBANCES {
        let time = sample(text);
        let changed = session.set_host_time_sample(time).unwrap();
        assert!(changed);
        assert_eq!(
            *session.camera(),
            static_camera,
            "{label}：注入宿主时间不得移动镜头"
        );
        assert_matrices_valid(session.camera(), label);
        assert_eq!(session.effective_time_sample(), Some(time));
        assert_eq!(session.effective_time_source().label(), expected_source);
        assert_eq!(session.history().undo_len(), undo_before);
    }

    // 重复样本不触发变化，镜头仍不动。
    let last = sample(DISTURBANCES.last().unwrap().1);
    assert!(!session.set_host_time_sample(last).unwrap());
    assert_eq!(*session.camera(), static_camera);

    // 编辑模式设置/清除开发固定时刻也不改变镜头与历史。
    session
        .apply(Command::ViewSetFixedTime {
            time: Some(sample("06:30")),
        })
        .unwrap();
    assert_eq!(*session.camera(), static_camera);
    assert_eq!(session.effective_time_source().label(), "固定");
    session
        .apply(Command::ViewSetFixedTime { time: None })
        .unwrap();
    assert_eq!(*session.camera(), static_camera);
    assert_eq!(session.history().undo_len(), undo_before);
}

#[test]
fn transition_progress_advances_only_with_monotonic_delta_despite_clock_storms() {
    let mut session = session_with_cameras();
    session
        .set_host_time_sample(sample("2026-12-31T23:59:59.000+08:00"))
        .unwrap();
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    let start_camera = *session.camera();

    // 对照组：同配置同 delta，但宿主时间固定不变。
    let mut control = session_with_cameras();
    control
        .set_host_time_sample(sample("2026-06-01T12:00:00.000Z"))
        .unwrap();
    control
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    assert_eq!(*control.camera(), start_camera);

    for target in [&mut session, &mut control] {
        target
            .apply(Command::ViewSwitchCamera {
                id: "cam-b".into(),
                transition_secs: Some(1.0),
            })
            .unwrap();
        assert!(target.has_transition());
        assert_eq!(target.transition_progress(), Some(0.0));
        assert_eq!(*target.camera(), start_camera, "0% 帧保持起始姿态");
    }
    // cam-b 的目标点；用于确认过渡过程中距离目标持续缩短。
    let expected_end = Vec3::from_array([2.0, 2.0, 4.0]);

    let mut previous_progress = 0.0f32;
    let mut previous_distance = 0.0f32;
    let start_position = start_camera.position;
    for (index, (label, text)) in [
        ("午夜跨日", "2027-01-01T00:00:00.000+08:00"),
        ("时区变化", "2026-06-01T00:00:00.000-05:00"),
        ("系统时间回拨", "2026-06-01T11:58:00.000Z"),
        ("休眠恢复前跳", "2026-06-01T20:30:00.000Z"),
    ]
    .iter()
    .enumerate()
    {
        let time = sample(text);
        let camera_before = *session.camera();
        let progress_before = session.transition_progress().unwrap();
        let changed = session.set_host_time_sample(time).unwrap();
        assert!(changed);
        assert_eq!(
            *session.camera(),
            camera_before,
            "{label}：墙钟变化不得改变过渡中的相机"
        );
        assert_eq!(
            session.transition_progress(),
            Some(progress_before),
            "{label}：墙钟变化不得改变过渡进度"
        );
        assert_eq!(session.effective_time_sample(), Some(time));
        assert_matrices_valid(session.camera(), &format!("{label} 注入后"));

        // 显式单调 delta 推进；宿主时间不参与这一步。
        for target in [&mut session, &mut control] {
            target
                .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
                .unwrap();
        }
        let expected_progress = (index as f32 + 1.0) * 0.25;
        let progress = session.transition_progress();
        assert!(
            progress.is_none() && index == 3
                || progress.is_some_and(|p| (p - expected_progress).abs() < 1e-5),
            "第 {} 步进度应为 {expected_progress}（最后一 tick 结束过渡），实际 {progress:?}",
            index + 1
        );
        if index == 3 {
            assert!(!session.has_transition());
            assert_eq!(session.active_camera(), Some("cam-b"));
        } else {
            assert!(
                progress.unwrap() > previous_progress,
                "过渡进度必须单调向前"
            );
        }
        assert_camera_close(
            session.camera(),
            control.camera(),
            &format!("{label} 推进后"),
        );
        assert_matrices_valid(session.camera(), &format!("{label} 推进后"));
        let camera = session.camera();
        let distance_from_start = (camera.position - start_position).length();
        assert!(
            distance_from_start >= previous_distance - 1e-5,
            "镜头不得沿路径倒退：{distance_from_start} < {previous_distance}"
        );
        let target_delta = (camera.target - expected_end).length();
        if index < 3 {
            assert!(target_delta > 0.0);
        }
        previous_progress = progress.unwrap_or(1.0);
        previous_distance = distance_from_start;
    }

    // 过渡结束后再注入墙钟跳变，镜头与矩阵仍稳定。
    let finished = *session.camera();
    for (label, text) in DISTURBANCES {
        session.set_host_time_sample(sample(text)).unwrap();
        assert_eq!(*session.camera(), finished, "{label}：结束后不得移动镜头");
        assert_matrices_valid(session.camera(), label);
    }

    // 运行模式清除固定时刻、沿用宿主样本，镜头保持不变且拒绝设置固定时刻。
    session
        .apply(Command::ViewSetFixedTime {
            time: Some(sample("06:30")),
        })
        .unwrap();
    assert_eq!(session.effective_time_source().label(), "固定");
    session.set_mode(Mode::Run);
    assert!(session.fixed_time_sample().is_none());
    assert_eq!(session.effective_time_source().label(), "实时");
    assert_eq!(
        session.effective_time_sample(),
        Some(sample(DISTURBANCES.last().unwrap().1))
    );
    assert_eq!(*session.camera(), finished);
    let error = session
        .apply(Command::ViewSetFixedTime {
            time: Some(sample("06:30")),
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("运行模式不允许设置固定时刻"));
    assert_eq!(*session.camera(), finished);
    assert_matrices_valid(session.camera(), "运行模式");
}
