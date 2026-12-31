//! 导播：景别构图、连续过渡、跟随步态滤波、环绕中心跟随的集成测试。

use glam::{Vec2, Vec3};
use stage::{
    character::{Activity, CharacterAsset, Performance, PerformanceCommand, PerformanceFrame},
    show::{DirectedCamera, Director, FramingMetrics, ShotSize, TrackingMode, wrap_deg},
};

const DT: f32 = 1.0 / 60.0;

struct Rig {
    asset: CharacterAsset,
    performance: Performance,
    director: Director,
}

impl Rig {
    fn new() -> Self {
        let asset = CharacterAsset::load(CharacterAsset::default_path()).unwrap();
        let performance = Performance::new(&asset).unwrap();
        let mut director = Director::new();
        director.set_aspect(16.0 / 9.0);
        Self {
            asset,
            performance,
            director,
        }
    }

    fn step(&mut self, dt: f32) -> (DirectedCamera, PerformanceFrame) {
        let frame = self.performance.update(&self.asset, dt);
        let camera = self.director.update(dt, &frame.anchors, &frame.state);
        (camera, frame)
    }

    fn run(&mut self, seconds: f32, mut each: impl FnMut(&DirectedCamera, &PerformanceFrame)) {
        let frames = (seconds / DT).round().max(1.0) as usize;
        for _ in 0..frames {
            let (camera, frame) = self.step(DT);
            each(&camera, &frame);
        }
    }
}

fn in_frame(uv: Option<Vec2>) -> bool {
    uv.is_some_and(|uv| (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y))
}

fn print_metrics(label: &str, camera: &DirectedCamera, metrics: &FramingMetrics) {
    println!(
        "{label}: face={:?} head_top={:?} hips={:?} root={:?} head_fill={:?} body_fill={:?} torso_fill={:?} all_in_frame={} dist={:.3} pitch={:.1}",
        metrics.face_uv.map(|v| (v.x, v.y)),
        metrics.head_top_uv.map(|v| (v.x, v.y)),
        metrics.hips_uv.map(|v| (v.x, v.y)),
        metrics.root_uv.map(|v| (v.x, v.y)),
        metrics.head_fill,
        metrics.body_fill,
        metrics.torso_fill,
        metrics.all_in_frame,
        camera.distance,
        camera.pitch_deg
    );
}

#[test]
fn shots_compose_subject_as_expected() {
    let mut rig = Rig::new();
    rig.run(0.5, |_, _| {});
    for shot in ShotSize::ALL {
        rig.director.set_shot(shot);
        let mut last = None;
        rig.run(2.6, |camera, frame| {
            last = Some((*camera, frame.anchors));
        });
        let (camera, anchors) = last.unwrap();
        let metrics = camera.framing_metrics(&anchors);
        print_metrics(shot.code(), &camera, &metrics);
        assert!(
            camera.to_stage_camera().validate().is_ok(),
            "相机无效：{camera:?}"
        );
        match shot {
            ShotSize::CloseUp => {
                let face = metrics.face_uv.expect("特写脸部应可投影");
                assert!((face.x - 0.5).abs() < 0.06, "特写脸部应水平居中：{face:?}");
                assert!((face.y - 0.5).abs() < 0.06, "特写脸部应垂直居中：{face:?}");
                let head_fill = metrics.head_fill.expect("头高可测");
                assert!(
                    (0.47..=0.63).contains(&head_fill),
                    "特写头高占比应在 55% 左右：{head_fill}"
                );
                let head_top = metrics.head_top_uv.unwrap();
                assert!(
                    head_top.y > 0.08 && head_top.y < 0.5,
                    "头顶应留在画面内：{head_top:?}"
                );
                assert!(in_frame(metrics.head_top_uv) && in_frame(metrics.face_uv));
            }
            ShotSize::Medium => {
                let torso_fill = metrics.torso_fill.expect("躯干跨度可测");
                assert!(
                    (0.64..=0.84).contains(&torso_fill),
                    "近景头到髋占比应约 74%：{torso_fill}"
                );
                let head_top = metrics.head_top_uv.unwrap();
                assert!(
                    head_top.y > 0.03 && head_top.y < 0.24,
                    "近景头顶留边：{head_top:?}"
                );
                let hips = metrics.hips_uv.unwrap();
                assert!(
                    hips.y > 0.74 && hips.y < 0.985,
                    "近景髋部应留在画面内：{hips:?}"
                );
                assert!(in_frame(metrics.face_uv) && in_frame(metrics.hips_uv));
                // 近景不应把脚收入画面（否则就成全身了）。
                let root_y = metrics.root_uv.unwrap().y;
                assert!(root_y > 1.0, "近景脚底应在画面外：{root_y}");
            }
            ShotSize::Full => {
                assert!(metrics.all_in_frame, "全身所有锚点应在画面内：{metrics:?}");
                let body_fill = metrics.body_fill.unwrap();
                assert!(
                    (0.72..=0.88).contains(&body_fill),
                    "全身身高占比应约 80%：{body_fill}"
                );
                let head_top = metrics.head_top_uv.unwrap();
                let root = metrics.root_uv.unwrap();
                assert!(
                    (0.03..=0.22).contains(&head_top.y),
                    "全身头顶留边：{head_top:?}"
                );
                assert!((0.78..=0.97).contains(&root.y), "全身脚底留边：{root:?}");
                assert!((root.x - 0.5).abs() < 0.06, "全身应水平居中：{root:?}");
            }
            ShotSize::Wide => {
                assert!(metrics.all_in_frame, "远景所有锚点应在画面内：{metrics:?}");
                let body_fill = metrics.body_fill.unwrap();
                assert!(
                    (0.28..=0.44).contains(&body_fill),
                    "远景人物占比应约 36%：{body_fill}"
                );
                let root = metrics.root_uv.unwrap();
                assert!(root.y > 0.5 && root.y < 0.85, "远景地面位置：{root:?}");
                assert!((root.x - 0.5).abs() < 0.06);
            }
        }
    }
}

#[test]
fn switching_shots_mid_transition_is_continuous_and_keeps_action() {
    let mut rig = Rig::new();
    rig.run(0.4, |_, _| {});
    rig.performance.command(PerformanceCommand::Walk);
    rig.run(0.8, |_, frame| {
        assert_eq!(frame.state.activity, Activity::Walking);
    });
    let mut deltas: Vec<f32> = Vec::new();
    let mut target_deltas: Vec<f32> = Vec::new();
    let mut previous: Option<Vec3> = None;
    let mut previous_target: Option<Vec3> = None;
    let mut second_switch_distance = 0.0f32;
    let mut final_frame = None;
    let mut last_z = 0.0f32;
    let mut monotonic = true;
    let total_frames = (3.2 / DT).round() as usize;
    for index in 0..total_frames {
        if index == 48 {
            rig.director.set_shot(ShotSize::CloseUp);
        }
        if index == 62 {
            second_switch_distance = rig.director.camera().distance;
            rig.director.set_shot(ShotSize::Wide);
        }
        let (camera, frame) = rig.step(DT);
        assert_eq!(
            frame.state.activity,
            Activity::Walking,
            "相机切换不应中断人物动作"
        );
        if frame.state.position.z + 1e-4 < last_z {
            monotonic = false;
        }
        last_z = frame.state.position.z;
        if let Some(previous) = previous {
            deltas.push((camera.position - previous).length());
        }
        if let Some(previous) = previous_target {
            target_deltas.push((camera.target - previous).length());
        }
        previous = Some(camera.position);
        previous_target = Some(camera.target);
        assert!(camera.to_stage_camera().validate().is_ok());
        final_frame = Some((camera, frame));
    }
    let (final_camera, final_perf) = final_frame.unwrap();
    let metrics = final_camera.framing_metrics(&final_perf.anchors);
    print_metrics("final wide", &final_camera, &metrics);
    let max_delta = deltas.iter().copied().fold(0.0f32, f32::max);
    let max_target_delta = target_deltas.iter().copied().fold(0.0f32, f32::max);
    println!(
        "deltas: first_switch(frame48)={:.3} second_switch_dist={:.3} second_switch(frame62)={:.3} max_pos_delta={:.3} max_target_delta={:.3}",
        deltas[47], second_switch_distance, deltas[61], max_delta, max_target_delta
    );
    assert!(monotonic, "行走位移应持续推进（相机切换不打断动作）");
    assert!(max_delta < 0.75, "最大单帧相机位移过大：{max_delta}");
    assert!(
        deltas[47] < 0.45,
        "Full→CloseUp 切换首帧位移过大：{}",
        deltas[47]
    );
    assert!(
        second_switch_distance < 2.3 && second_switch_distance > 1.0,
        "第二次改选应发生在特写过渡途中，当时距离 {second_switch_distance}"
    );
    let second_gap = (final_camera.distance - second_switch_distance).abs();
    let second_ratio = deltas[61] / second_gap.max(1e-3);
    assert!(
        deltas[61] < 0.65 && second_ratio < 0.2,
        "过渡中改选首帧位移应按指数平滑收敛（gap={second_gap:.3}，step={:.3}，ratio={second_ratio:.3}）",
        deltas[61]
    );
    assert!(
        max_target_delta < 0.08,
        "目标点单帧变化过大：{max_target_delta}"
    );
    assert!(
        metrics.all_in_frame && (0.28..=0.44).contains(&metrics.body_fill.unwrap()),
        "过渡中改选后应稳定到远景构图：{metrics:?}"
    );
    assert!(
        deltas.iter().skip(62).take(6).all(|delta| *delta > 0.0),
        "改选后应继续平滑移动"
    );
}

#[test]
fn follow_keeps_face_framed_through_turn() {
    let mut rig = Rig::new();
    rig.director.set_shot(ShotSize::CloseUp);
    rig.run(2.0, |_, _| {});
    let (before, frame_before) = rig.step(0.0);
    let metrics_before = before.framing_metrics(&frame_before.anchors);
    assert!(in_frame(metrics_before.face_uv));
    assert!((before.relative_azimuth_deg - 22.0).abs() < 2.0);

    rig.performance.command(PerformanceCommand::Turn);
    let mut max_delta = 0.0f32;
    let mut previous: Option<Vec3> = Some(before.position);
    rig.run(3.2, |camera, _| {
        if let Some(previous) = previous {
            max_delta = max_delta.max((camera.position - previous).length());
        }
        previous = Some(camera.position);
    });
    let (after, frame_after) = rig.step(0.0);
    let metrics_after = after.framing_metrics(&frame_after.anchors);
    print_metrics("close-up before turn", &before, &metrics_before);
    print_metrics("close-up after turn", &after, &metrics_after);
    println!(
        "turn camera: az {:.1} -> {:.1} rel {:.1} max_delta {:.3}",
        before.azimuth_deg, after.azimuth_deg, after.relative_azimuth_deg, max_delta
    );
    assert!(
        (wrap_deg(after.azimuth_deg - before.azimuth_deg).abs() - 180.0).abs() < 8.0,
        "跟随相机应绕到角色新的正面：{} -> {}",
        before.azimuth_deg,
        after.azimuth_deg
    );
    assert!(
        (after.relative_azimuth_deg - 22.0).abs() < 2.0,
        "转身后跟随相对方位应回到 3/4 正面：{}",
        after.relative_azimuth_deg
    );
    assert!(
        in_frame(metrics_after.face_uv) && (metrics_after.face_uv.unwrap().x - 0.5).abs() < 0.08,
        "转身后特写仍应按脸部居中：{:?}",
        metrics_after.face_uv
    );
    assert!(max_delta < 0.35, "转身时相机单帧位移过大：{max_delta}");
    assert!((after.distance - before.distance).abs() < 0.03);
}

#[test]
fn follow_filters_gait_bob_and_tracks_horizontally() {
    let mut rig = Rig::new();
    rig.run(0.4, |_, _| {});
    rig.performance.command(PerformanceCommand::Walk);
    let mut raw_ys = Vec::new();
    let mut smooth_ys = Vec::new();
    let mut horizontal_errors_early = Vec::new();
    let mut horizontal_errors_late = Vec::new();
    let mut time = 0.0f32;
    rig.run(5.0, |camera, frame| {
        time += DT;
        if time >= 1.0 {
            raw_ys.push(camera.target_y_raw);
            smooth_ys.push(camera.target.y);
            let error = ((camera.target.x - frame.state.position.x).powi(2)
                + (camera.target.z - frame.state.position.z).powi(2))
            .sqrt();
            if time >= 1.8 {
                horizontal_errors_late.push(error);
            } else {
                horizontal_errors_early.push(error);
            }
        }
    });
    let p2p = |values: &[f32]| {
        let min = values.iter().copied().fold(f32::INFINITY, f32::min);
        let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        max - min
    };
    let raw_p2p = p2p(&raw_ys);
    let smooth_p2p = p2p(&smooth_ys);
    let max_early = horizontal_errors_early
        .iter()
        .copied()
        .fold(0.0f32, f32::max);
    let max_late = horizontal_errors_late
        .iter()
        .copied()
        .fold(0.0f32, f32::max);
    println!(
        "bob filter: raw_p2p={raw_p2p:.4} smooth_p2p={smooth_p2p:.4} ratio={:.3} horizontal lag early={max_early:.3} late={max_late:.3}",
        smooth_p2p / raw_p2p.max(1e-6)
    );
    assert!(raw_p2p > 0.01, "行走时头部应有可见起伏：{raw_p2p}");
    assert!(
        smooth_p2p < raw_p2p * 0.45,
        "跟随相机垂直目标应明显滤除步态颠簸：raw={raw_p2p} smooth={smooth_p2p}"
    );
    assert!(
        max_late < 0.05,
        "匀速行走时相机水平中心应锁定角色（速度前馈）：{max_late}"
    );
    assert!(max_early < 0.25, "起步阶段水平跟踪误差过大：{max_early}");
}

#[test]
fn orbit_rotates_and_center_follows_moving_actor() {
    let mut rig = Rig::new();
    rig.run(0.3, |_, _| {});
    let follow_before = rig.step(0.0).0;
    rig.director.set_tracking(TrackingMode::Orbit);
    let (first_orbit, _) = rig.step(DT);
    let switch_delta = (first_orbit.position - follow_before.position).length();
    assert!(switch_delta < 0.05, "跟随→环绕不应跳变：{switch_delta}");

    rig.performance.command(PerformanceCommand::Walk);
    let mut previous_azimuth = first_orbit.azimuth_deg;
    let mut unwrapped = 0.0f32;
    let mut center_errors = Vec::new();
    let mut raw_ys = Vec::new();
    let mut smooth_ys = Vec::new();
    let mut max_target_drift = 0.0f32;
    let mut distance_spread = (f32::INFINITY, 0.0f32);
    let mut time = 0.0f32;
    rig.run(5.0, |camera, frame| {
        time += DT;
        unwrapped += wrap_deg(camera.azimuth_deg - previous_azimuth);
        previous_azimuth = camera.azimuth_deg;
        if time >= 1.0 {
            let error = ((camera.target.x - frame.state.position.x).powi(2)
                + (camera.target.z - frame.state.position.z).powi(2))
            .sqrt();
            center_errors.push(error);
            max_target_drift = max_target_drift.max(error);
            raw_ys.push(camera.target_y_raw);
            smooth_ys.push(camera.target.y);
            distance_spread.0 = distance_spread.0.min(camera.distance);
            distance_spread.1 = distance_spread.1.max(camera.distance);
        }
    });
    let p2p = |values: &[f32]| {
        let min = values.iter().copied().fold(f32::INFINITY, f32::min);
        let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        max - min
    };
    let raw_p2p = p2p(&raw_ys);
    let smooth_p2p = p2p(&smooth_ys);
    let (_, last_frame) = rig.step(0.0);
    let walked = last_frame.state.position.z;
    println!(
        "orbit: swept={unwrapped:.1}deg center_err_max={max_target_drift:.4} body_walked={walked:.2} raw_y_p2p={raw_p2p:.4} smooth_y_p2p={smooth_p2p:.4} dist={:.3}..{:.3}",
        distance_spread.0, distance_spread.1
    );
    assert!(
        (62.0..=98.0).contains(&unwrapped),
        "环绕 5 秒应转约 80 度：{unwrapped}"
    );
    assert!(
        max_target_drift < 0.12,
        "环绕中心应随人物移动（水平误差过大）：{max_target_drift}"
    );
    assert!(walked > 3.5, "人物应持续行走被环绕：{walked}");
    assert!(
        smooth_p2p < raw_p2p * 0.5,
        "环绕目标高度也应平滑：raw={raw_p2p} smooth={smooth_p2p}"
    );
    assert!(
        (distance_spread.0 - distance_spread.1).abs() < 0.25,
        "环绕时景别距离应保持：{:?}",
        distance_spread
    );
    assert!(center_errors.len() > 100);

    // 环绕中切回跟随：不跳变并收敛回正面 3/4。
    let before_follow = rig.step(0.0).0;
    rig.director.set_tracking(TrackingMode::Follow);
    let (after_switch, _) = rig.step(DT);
    let back_delta = (after_switch.position - before_follow.position).length();
    assert!(back_delta < 0.3, "环绕→跟随不应跳变：{back_delta}");
    rig.run(2.5, |_, _| {});
    let (settled, frame) = rig.step(0.0);
    let relative = settled.relative_azimuth_deg;
    assert!(
        (relative - 22.0).abs() < 3.0,
        "切回跟随后相对方位应收敛到 22 度：{relative}"
    );
    let metrics = settled.framing_metrics(&frame.anchors);
    assert!(metrics.all_in_frame, "切回跟随后构图应恢复：{metrics:?}");
    assert!((metrics.root_uv.unwrap().x - 0.5).abs() < 0.06);
}

#[test]
fn director_handles_zero_dt_and_aspect_changes() {
    let mut rig = Rig::new();
    rig.run(0.3, |_, _| {});
    let (camera, _) = rig.step(0.0);
    assert!(camera.position.is_finite() && camera.target.is_finite());
    rig.director.set_aspect(4.0 / 3.0);
    rig.director.set_aspect(9.0 / 16.0);
    let (portrait, frame) = rig.step(DT);
    assert!((portrait.aspect - 9.0 / 16.0).abs() < 1e-6);
    let metrics = portrait.framing_metrics(&frame.anchors);
    assert!(metrics.body_fill.is_some());
    rig.director.set_aspect(16.0 / 9.0);
    rig.director.set_aspect(f32::NAN);
    let (still, _) = rig.step(DT);
    assert!((still.aspect - 16.0 / 9.0).abs() < 1e-6);
}
