//! 带骨骼数字人资产与动作状态机的集成测试。

use glam::Vec3;
use stage::character::{
    Activity, CharacterAsset, LoadOptions, Performance, PerformanceCommand, PerformanceFrame,
};

const DT: f32 = 1.0 / 60.0;

fn load_default() -> CharacterAsset {
    CharacterAsset::load(CharacterAsset::default_path()).expect("默认测试数字人应能加载")
}

fn run_frames(
    asset: &CharacterAsset,
    performance: &mut Performance,
    seconds: f32,
    mut each: impl FnMut(&PerformanceFrame),
) -> PerformanceFrame {
    let frames = (seconds / DT).round() as usize;
    let mut last = performance.update(asset, 0.0);
    for _ in 0..frames {
        last = performance.update(asset, DT);
        each(&last);
    }
    last
}

fn finite_frame(frame: &PerformanceFrame) -> bool {
    frame
        .palette
        .iter()
        .all(|m| m.to_cols_array().iter().all(|v| v.is_finite()))
        && frame.anchors.head_top.is_finite()
        && frame.anchors.face_center.is_finite()
        && frame.anchors.root.is_finite()
}

#[test]
fn mannequin_asset_loads_and_identifies_rig() {
    let asset = load_default();
    let summary = asset.summary();
    println!(
        "{}",
        serde_json::to_string_pretty(&summary.to_json()).unwrap()
    );
    assert_eq!(summary.name, "AnimationLibrary");
    assert!(summary.joints >= 40 && summary.joints <= 128);
    assert!(summary.vertices >= 8000);
    assert!(summary.triangles >= 10000);
    assert!(summary.materials >= 2);
    assert!(summary.clips >= 10);
    assert_eq!(summary.idle_clip.as_deref(), Some("Idle_Loop"));
    assert_eq!(summary.walk_clip, "Walk_Loop");
    assert!((summary.height_world - 1.75).abs() < 1e-3);
    assert_eq!(summary.head_anchor_source, "mesh_weights");
    assert!((0.15..=0.35).contains(&(asset.head_height_native * asset.model_scale)));
    // 核心人形角色全部识别。
    for role in [
        stage::character::HumanoidRole::Hips,
        stage::character::HumanoidRole::Head,
        stage::character::HumanoidRole::LeftUpperArm,
        stage::character::HumanoidRole::RightUpperArm,
        stage::character::HumanoidRole::LeftThigh,
        stage::character::HumanoidRole::RightThigh,
        stage::character::HumanoidRole::LeftShin,
        stage::character::HumanoidRole::RightShin,
        stage::character::HumanoidRole::LeftFoot,
        stage::character::HumanoidRole::RightFoot,
    ] {
        assert!(asset.rig.has(role), "缺少角色 {}", role.name());
    }
    // 步速从支撑脚后移速度估计：正常步行约 0.6~1.5 m/s。
    assert!(
        summary.walk_speed_estimated,
        "步速应来自支撑相估计：{summary:?}"
    );
    assert!(
        (0.5..=1.5).contains(&summary.walk_speed_world),
        "估计步速异常：{}",
        summary.walk_speed_world
    );
    println!(
        "walk_speed_world={:.3} support_fraction={:.3} head_height_world={:.3}",
        summary.walk_speed_world,
        summary.walk_support_fraction,
        asset.head_height_native * asset.model_scale
    );
    let _ = summary.images_in_file;
}

#[test]
fn performance_idle_walk_swing_and_stop() {
    let asset = load_default();
    let mut performance = Performance::new(&asset).unwrap();
    let idle = run_frames(&asset, &mut performance, 0.5, |frame| {
        assert!(finite_frame(frame));
        assert_eq!(frame.state.activity, Activity::Idle);
    });
    assert!(idle.state.speed_mps.abs() < 1e-6);
    assert!(idle.anchors.head_top.y > 1.55);
    assert!(idle.anchors.feet_y.abs() < 0.15);

    performance.command(PerformanceCommand::Walk);
    let mut min_foot_delta = f32::INFINITY;
    let mut max_foot_delta = f32::NEG_INFINITY;
    let mut max_head_bob = f32::NEG_INFINITY;
    let mut min_head_bob = f32::INFINITY;
    let walked = run_frames(&asset, &mut performance, 2.0, |frame| {
        assert!(finite_frame(frame));
        assert_eq!(frame.state.activity, Activity::Walking);
        let delta = frame.anchors.left_foot.z - frame.anchors.right_foot.z;
        min_foot_delta = min_foot_delta.min(delta);
        max_foot_delta = max_foot_delta.max(delta);
        max_head_bob = max_head_bob.max(frame.anchors.head_top.y);
        min_head_bob = min_head_bob.min(frame.anchors.head_top.y);
    });
    let speed = asset.walk_speed_world;
    assert!(walked.state.speed_mps > speed * 0.98);
    assert!(walked.state.walk_weight > 0.95);
    // 2 秒内扣掉加速时间后的位移应约为 速度 × (2 - 加速/2)。
    let expected = speed * (2.0 - 0.28 * 0.5);
    assert!(
        (walked.state.position.z - expected).abs() < 0.12,
        "位移 {:.3} 与期望 {:.3} 不符",
        walked.state.position.z,
        expected
    );
    assert!(walked.state.position.x.abs() < 1e-3);
    // 两脚前后差在步态周期中明显变化，说明腿在摆动。
    let range = max_foot_delta - min_foot_delta;
    assert!(range > 0.35, "两脚前后差变化只有 {range:.3} 米");
    // 行走中头部有轻微起伏（步态颠簸），供导播滤波。
    assert!(max_head_bob - min_head_bob > 0.01);

    performance.command(PerformanceCommand::Stop);
    let stopped = run_frames(&asset, &mut performance, 0.8, |frame| {
        assert!(finite_frame(frame));
    });
    assert_eq!(stopped.state.activity, Activity::Idle);
    assert!(stopped.state.speed_mps < 0.01);
    assert!(stopped.state.walk_weight < 0.02);
    let position_at_stop = stopped.state.position;
    let settled = run_frames(&asset, &mut performance, 0.4, |_| {});
    assert!((settled.state.position - position_at_stop).length() < 1e-3);
    println!(
        "walked={:.3}m foot_range={:.3}m head_bob={:.3}m speed={:.3}m/s",
        walked.state.position.z,
        range,
        max_head_bob - min_head_bob,
        speed
    );
}

#[test]
fn performance_turn_in_place_and_resume_walking() {
    let asset = load_default();
    let mut performance = Performance::new(&asset).unwrap();
    run_frames(&asset, &mut performance, 0.2, |_| {});
    let start = performance.position();
    performance.command(PerformanceCommand::Turn);
    let mut saw_turning = false;
    let mut max_progress = 0.0f32;
    let finished = run_frames(&asset, &mut performance, 1.4, |frame| {
        assert!(finite_frame(frame));
        if frame.state.activity == Activity::Turning {
            saw_turning = true;
        }
        max_progress = max_progress.max(frame.state.turn_progress);
    });
    assert!(saw_turning);
    assert!(max_progress > 0.5);
    assert_eq!(finished.state.activity, Activity::Idle);
    assert!((finished.state.heading_yaw.abs() - std::f32::consts::PI).abs() < 0.02);
    assert!(
        (finished.state.position - start).length() < 0.02,
        "原地转身不应产生明显位移"
    );

    // 行走中转身：转身结束后继续朝新方向行走。
    let mut runner = Performance::new(&asset).unwrap();
    runner.command(PerformanceCommand::Walk);
    run_frames(&asset, &mut runner, 0.8, |_| {});
    let turn_start = runner.position();
    runner.command(PerformanceCommand::Turn);
    let after = run_frames(&asset, &mut runner, 2.6, |_| {});
    assert_eq!(after.state.activity, Activity::Walking);
    assert!((after.state.heading_yaw.abs() - std::f32::consts::PI).abs() < 0.03);
    assert!(
        after.state.position.z < turn_start.z - 0.5,
        "转身后应朝 -Z 继续行走：{:?} -> {:?}",
        turn_start,
        after.state.position
    );
    assert!(after.state.position.x.abs() < 0.05);
}

#[test]
fn performance_wave_raises_right_hand_and_returns() {
    let asset = load_default();
    let mut performance = Performance::new(&asset).unwrap();
    run_frames(&asset, &mut performance, 0.3, |_| {});
    let rest = performance.update(&asset, 0.0);
    let rest_gap = rest.anchors.right_hand.y - rest.anchors.right_shoulder.y;
    performance.command(PerformanceCommand::Wave);
    let mut max_raise = 0.0f32;
    let mut max_hand_y = f32::NEG_INFINITY;
    let mut max_gap = f32::NEG_INFINITY;
    let mut saw_waving = false;
    let done = run_frames(&asset, &mut performance, 3.2, |frame| {
        assert!(finite_frame(frame));
        max_raise = max_raise.max(frame.state.wave_amount);
        max_hand_y = max_hand_y.max(frame.anchors.right_hand.y);
        max_gap = max_gap.max(frame.anchors.right_hand.y - frame.anchors.right_shoulder.y);
        if frame.state.activity == Activity::Waving {
            saw_waving = true;
        }
    });
    assert!(saw_waving);
    assert!(max_raise > 0.95);
    assert!(
        max_gap > rest_gap + 0.25,
        "挥手时右手应明显高于肩：rest_gap={rest_gap:.3} max_gap={max_gap:.3}"
    );
    assert!(max_hand_y > rest.anchors.head_center.y * 0.85);
    assert_eq!(done.state.activity, Activity::Idle);
    assert!(done.state.wave_amount <= 0.01);
    let rest_again = done.anchors.right_hand.y - done.anchors.right_shoulder.y;
    assert!(
        (rest_again - rest_gap).abs() < 0.06,
        "挥手结束后手臂应回到待机：{rest_gap:.3} vs {rest_again:.3}"
    );

    // 行走中按挥手：先停下再挥完，最终回到静止。
    let mut mover = Performance::new(&asset).unwrap();
    mover.command(PerformanceCommand::Walk);
    run_frames(&asset, &mut mover, 1.0, |_| {});
    mover.command(PerformanceCommand::Wave);
    let stopped = run_frames(&asset, &mut mover, 3.4, |_| {});
    assert_eq!(stopped.state.activity, Activity::Idle);
    assert!(stopped.state.speed_mps < 0.01);
    println!(
        "wave rest_gap={rest_gap:.3} max_gap={max_gap:.3} max_hand_y={max_hand_y:.3} head_y={:.3}",
        rest.anchors.head_center.y
    );
}

#[test]
fn performance_state_is_frame_rate_consistent() {
    let asset = load_default();
    let mut fast = Performance::new(&asset).unwrap();
    let mut slow = Performance::new(&asset).unwrap();
    fast.command(PerformanceCommand::Walk);
    slow.command(PerformanceCommand::Walk);
    for _ in 0..(1.2 / DT).round() as usize {
        fast.update(&asset, DT);
    }
    for _ in 0..(1.2 / (DT * 0.5)).round() as usize {
        slow.update(&asset, DT * 0.5);
    }
    fast.command(PerformanceCommand::Turn);
    slow.command(PerformanceCommand::Turn);
    for _ in 0..(2.2 / DT).round() as usize {
        fast.update(&asset, DT);
    }
    for _ in 0..(2.2 / (DT * 0.5)).round() as usize {
        slow.update(&asset, DT * 0.5);
    }
    assert_eq!(fast.activity(), slow.activity());
    assert!(
        (fast.position() - slow.position()).length() < 0.04,
        "不同步长位置差异过大：{:?} vs {:?}",
        fast.position(),
        slow.position()
    );
    assert!((fast.heading_yaw() - slow.heading_yaw()).abs() < 0.02);
}

#[test]
fn load_options_scale_clips_speed_and_errors() {
    let options = LoadOptions {
        target_height_m: Some(1.6),
        walk_speed_override_mps: Some(1.2),
        ..LoadOptions::default()
    };
    let scaled =
        CharacterAsset::load_with_options(&CharacterAsset::default_path(), &options).unwrap();
    let summary = scaled.summary();
    assert!((summary.height_world - 1.6).abs() < 1e-3);
    assert!(summary.walk_speed_overridden);
    assert!((summary.walk_speed_world - 1.2).abs() < 1e-4);

    let auto = load_default();
    let rescaled = CharacterAsset::load_with_options(
        &CharacterAsset::default_path(),
        &LoadOptions {
            target_height_m: Some(1.6),
            ..LoadOptions::default()
        },
    )
    .unwrap();
    let rescaled_summary = rescaled.summary();
    assert!((rescaled_summary.height_world - 1.6).abs() < 1e-3);
    assert!(!rescaled_summary.walk_speed_overridden);
    let expected = auto.walk_speed_world * 1.6 / 1.75;
    assert!(
        (rescaled_summary.walk_speed_world - expected).abs() < 0.01,
        "缩放后步速应随身高变化：{} vs {}",
        rescaled_summary.walk_speed_world,
        expected
    );

    let bad_clip = LoadOptions {
        walk_clip: Some("不存在的片段".into()),
        ..LoadOptions::default()
    };
    let error = CharacterAsset::load_with_options(&CharacterAsset::default_path(), &bad_clip)
        .err()
        .expect("错误片段名应失败");
    let text = format!("{error:#}");
    assert!(text.contains("找不到指定的行走片段"), "{text}");
    assert!(text.contains("Walk_Loop"), "{text}");

    let bad_override = LoadOptions {
        rig_overrides: [("head".to_string(), "不存在骨骼".to_string())]
            .into_iter()
            .collect(),
        ..LoadOptions::default()
    };
    let error = CharacterAsset::load_with_options(&CharacterAsset::default_path(), &bad_override)
        .err()
        .expect("错误角色表应失败");
    assert!(format!("{error:#}").contains("不存在骨骼"));

    let idle_none = LoadOptions {
        idle_clip: None,
        walk_clip: Some("Walk_Loop".into()),
        ..LoadOptions::default()
    };
    let asset =
        CharacterAsset::load_with_options(&CharacterAsset::default_path(), &idle_none).unwrap();
    assert_eq!(
        asset.idle().map(|clip| clip.name.as_str()),
        Some("Idle_Loop")
    );
    let _ = Vec3::ZERO;
}
