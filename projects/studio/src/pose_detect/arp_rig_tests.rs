//! 阶段 1.7 应用检测接线测试：设置默认值、回投影适配、错误映射、全链路合成对照与 CLI 解析。

use std::path::PathBuf;

use glam::{Mat4, Vec3};
use model_core::arp::auto_detect::AutoDetectError;
use model_core::arp::match_ref::{MatchRefError, Side};
use model_core::arp::pipeline::PipelineError;
use model_core::arp::pose_markers::{pose, PoseInput, NECK_SHOULDER_TO_HEAD};
use model_core::arp::smart_skeleton::{ShouldersAlign, SkeletonError, SpineShape};
use serde_json::Value;

use super::arp_rig::{auto_detect_hint, build_from_input, pipeline_hint, ArpRigSettings};
use super::arp_rig_cli::parse_args;
use super::arp_rig_media::input_from_detection;
use super::detect::{LandmarkPoint, PoseDetection};
use crate::face_shot::FaceFrame;

const AUTO_FIXTURE: &[u8] = include_bytes!("../../../../assets/arp/auto_detect_fixture.json");
const FRAME_SIZE: u32 = 512;
const FRAME_SCALE: f32 = 2.0;

#[test]
fn settings_default_matches_arp_smart_defaults() {
    let settings = ArpRigSettings::default();
    assert!(!settings.smart_depth);
    assert!(settings.fingers_enable);
    assert_eq!(settings.fingers_to_detect, 5);
    assert_eq!(settings.spine_count, 4);
    assert_eq!(settings.spine_shape, SpineShape::Straight);
    assert!(settings.root_vertical);
    assert_eq!(settings.neck_count, 1);
    assert_eq!(settings.twist_count, 1);
    assert_eq!(settings.shoulders_align, ShouldersAlign::Straight);
    assert!(!settings.breast);
}

fn landmark_for(target: Vec3) -> (LandmarkPoint, usize, usize, f32) {
    let ndc_x = target.x / FRAME_SCALE;
    let ndc_y = target.z / FRAME_SCALE;
    let depth = -target.y / FRAME_SCALE;
    let column = ((ndc_x + 1.0) * 0.5 * FRAME_SIZE as f32).floor() as usize;
    let row = ((1.0 - ndc_y) * 0.5 * FRAME_SIZE as f32).floor() as usize;
    let point = LandmarkPoint {
        x: (column as f32 + 0.5) / FRAME_SIZE as f32,
        y: (row as f32 + 0.5) / FRAME_SIZE as f32,
        z: 0.0,
        visibility: Some(0.9),
        presence: Some(0.9),
    };
    (point, column, row, depth)
}

fn synthetic_frame(samples: &[(usize, usize, f32)]) -> FaceFrame {
    let mut depth = vec![1.0_f32; (FRAME_SIZE * FRAME_SIZE) as usize];
    for &(column, row, value) in samples {
        depth[row * FRAME_SIZE as usize + column] = value;
    }
    let projection = Mat4::from_scale(Vec3::splat(1.0 / FRAME_SCALE));
    FaceFrame {
        color: vec![0; (FRAME_SIZE * FRAME_SIZE * 4) as usize],
        depth,
        view_projection: projection,
        view_projection_inverse: projection.inverse(),
        width: FRAME_SIZE,
        height: FRAME_SIZE,
        center: Vec3::ZERO,
        radius: 1.0,
        distance: 1.0,
        part_bounds: Vec::new(),
    }
}

#[test]
fn input_from_detection_backprojects_pose_points_and_hands() {
    let left = Vec3::new(0.24, -0.10, 1.50);
    let right = Vec3::new(-0.30, 0.04, 0.80);
    let background = Vec3::new(0.0, 0.0, 0.5);
    let mut landmarks = vec![
        LandmarkPoint { x: 0.0, y: 0.0, z: 0.0, visibility: None, presence: None };
        pose::COUNT
    ];
    let (mut lm_left, u0, v0, d0) = landmark_for(left);
    let (mut lm_right, u1, v1, d1) = landmark_for(right);
    let (lm_background, u2, v2, _d2) = landmark_for(background);
    lm_left.visibility = Some(0.9);
    lm_right.visibility = Some(0.2);
    landmarks[pose::SHOULDER_L] = lm_left;
    landmarks[pose::SHOULDER_R] = lm_right;
    landmarks[pose::NOSE] = lm_background;
    let frame = synthetic_frame(&[(u0, v0, d0), (u1, v1, d1)]);
    let _ = (u2, v2);
    let detection = PoseDetection { landmarks, world_landmarks: Vec::new() };
    let hand = [Vec3::new(0.1, 0.0, 0.2); 21];
    let chin = Vec3::new(0.0, -0.11, 1.55);
    let (input, weak) =
        input_from_detection(&frame, &detection, [Some(hand), None], Some(chin));
    let got_left = input.pose_point(pose::SHOULDER_L).expect("左肩");
    assert!((got_left - left).abs().max_element() <= 0.01, "got {got_left}, want {left}");
    let got_right = input.pose_point(pose::SHOULDER_R).expect("右肩");
    assert!((got_right - right).abs().max_element() <= 0.01, "got {got_right}, want {right}");
    assert!(input.pose_point(pose::NOSE).is_none(), "背景像素应省略");
    assert_eq!(weak, vec!["shoulder_r".to_string()]);
    assert_eq!(input.hands[Side::Left.index()], Some(hand));
    assert_eq!(input.hands[Side::Right.index()], None);
    assert_eq!(input.chin, Some(chin));
}

fn fixture_vec3(value: &Value) -> Vec3 {
    let array = value.as_array().expect("坐标为数组");
    Vec3::new(
        array[0].as_f64().unwrap() as f32,
        array[1].as_f64().unwrap() as f32,
        array[2].as_f64().unwrap() as f32,
    )
}

fn pose_input_from_fixture(root: &Value) -> PoseInput {
    let marker = |name: &str| fixture_vec3(&root["manual_markers"][name]);
    let mut input = PoseInput::new();
    let shoulder_l = marker("shoulder_loc");
    let shoulder_r = marker("shoulder_loc_sym");
    let shoulder_mid = (shoulder_l + shoulder_r) * 0.5;
    let ear = shoulder_mid + (marker("neck_loc") - shoulder_mid) / NECK_SHOULDER_TO_HEAD;
    input.set_pose(pose::SHOULDER_L, shoulder_l);
    input.set_pose(pose::SHOULDER_R, shoulder_r);
    input.set_pose(pose::ELBOW_L, marker("elbow_loc"));
    input.set_pose(pose::ELBOW_R, marker("elbow_loc_sym"));
    input.set_pose(pose::WRIST_L, marker("hand_loc"));
    input.set_pose(pose::WRIST_R, marker("hand_loc_sym"));
    input.set_pose(pose::ANKLE_L, marker("foot_loc"));
    input.set_pose(pose::ANKLE_R, marker("foot_loc_sym"));
    input.set_pose(pose::HIP_L, marker("thigh_loc"));
    input.set_pose(pose::HIP_R, marker("thigh_loc_sym"));
    input.set_pose(pose::KNEE_L, marker("knee_loc"));
    input.set_pose(pose::KNEE_R, marker("knee_loc_sym"));
    input.set_pose(pose::EAR_L, ear);
    input.set_pose(pose::EAR_R, ear);
    input.chin = Some(marker("chin_loc"));
    input.head_tip = Some(marker("head_tip_loc"));
    input
}

fn chain_settings() -> ArpRigSettings {
    ArpRigSettings {
        smart_depth: true,
        fingers_enable: false,
        fingers_to_detect: 0,
        spine_count: 3,
        spine_shape: SpineShape::Straight,
        root_vertical: true,
        neck_count: 1,
        twist_count: 1,
        shoulders_align: ShouldersAlign::Straight,
        breast: false,
    }
}

#[test]
fn pose_to_rig_chain_matches_auto_detect_fixture() {
    let root: Value = serde_json::from_slice(AUTO_FIXTURE).expect("夹具 JSON");
    let vertices: Vec<Vec3> = root["vertices"].as_array().expect("vertices").iter().map(fixture_vec3).collect();
    let triangles: Vec<u32> = root["triangles"]
        .as_array()
        .expect("triangles")
        .iter()
        .flat_map(|tri| tri.as_array().expect("三角形").iter().map(|id| id.as_u64().unwrap() as u32))
        .collect();
    let input = pose_input_from_fixture(&root);
    let mut settings = chain_settings();
    let outcome = build_from_input(&input, &vertices, &triangles, &settings).expect("全链路应成功");
    let expected = root["auto_markers"].as_object().expect("auto_markers");
    assert_eq!(outcome.auto_markers.len(), expected.len(), "自动标记数量");
    for (name, value) in expected {
        let want = fixture_vec3(value);
        let got = outcome.auto_markers.get(name).unwrap_or_else(|| panic!("缺少 {name}"));
        let diff = (got - want).abs().max_element();
        assert!(diff <= 5e-4, "{name}: got {got}, want {want}, diff {diff}");
    }
    assert_eq!(outcome.rig.len(), 29, "fingers_enable=false 应为 29 根变形骨");
    assert!(outcome.rig.index_of("root.x").is_some());
    assert!(outcome.rig.index_of("spine_02.x").is_some());
    assert_eq!(outcome.rig.parent_name("head.x"), Some("neck.x"));
    // 缺少下巴锚点时给出可读提示，而不是裸错误。
    let mut no_chin = input.clone();
    no_chin.chin = None;
    let error = build_from_input(&no_chin, &vertices, &triangles, &settings).unwrap_err();
    assert!(error.to_string().contains("chin_loc"), "{error}");
    assert!(error.to_string().contains("面部识别"), "{error}");
    // 换 smart_depth=false 仍可跑通（深度取网格表面），骨架仍为 29 根。
    settings.smart_depth = false;
    let other = build_from_input(&input, &vertices, &triangles, &settings).expect("depth=false");
    assert_eq!(other.rig.len(), 29);
}

#[test]
fn errors_map_to_readable_chinese_hints() {
    let chin = auto_detect_hint(&AutoDetectError::MissingMarker("chin_loc".into()));
    assert!(chin.contains("chin_loc") && chin.contains("下巴") && chin.contains("面部识别"), "{chin}");
    let hand = auto_detect_hint(&AutoDetectError::MissingMarker("hand_loc".into()));
    assert!(hand.contains("左腕") && hand.contains("hand_loc"), "{hand}");
    let aborted = auto_detect_hint(&AutoDetectError::Aborted("找不到肩部，标记外面网格?"));
    assert!(aborted.contains("中断") && aborted.contains("A/T 姿势"), "{aborted}");
    let unsupported = pipeline_hint(&PipelineError::Skeleton(SkeletonError::Unsupported("脊柱段数")));
    assert!(unsupported.contains("尚未支持") && unsupported.contains("脊柱段数"), "{unsupported}");
    let missing_bone =
        pipeline_hint(&PipelineError::MatchRef(MatchRefError::MissingBone("root_ref.x".into())));
    assert!(missing_bone.contains("root_ref.x"), "{missing_bone}");
    let empty = build_from_input(&PoseInput::new(), &[Vec3::ZERO], &[], &ArpRigSettings::default())
        .unwrap_err();
    assert!(empty.to_string().contains("hand_loc") && empty.to_string().contains("左腕"), "{empty}");
}

#[test]
fn cli_flags_configure_settings_and_reject_invalid() {
    let args: Vec<String> = [
        "--arp-rig", "--smart-depth", "on", "--spine-count", "6", "--spine-shape", "ARCHED",
        "--shoulders-align", "tilted", "--neck-count", "3", "--twist-count", "2", "--breast",
        "--fingers", "off", "--hands", "off",
    ]
    .iter()
    .map(|text| text.to_string())
    .collect();
    let (options, model, dump) = parse_args(&args).expect("解析");
    assert!(model.is_none());
    assert!(dump.is_none());
    assert!(options.settings.smart_depth);
    assert_eq!(options.settings.spine_count, 6);
    assert_eq!(options.settings.spine_shape, SpineShape::Arched);
    assert_eq!(options.settings.shoulders_align, ShouldersAlign::Tilted);
    assert_eq!(options.settings.neck_count, 3);
    assert_eq!(options.settings.twist_count, 2);
    assert!(options.settings.breast);
    assert!(!options.settings.fingers_enable);
    assert!(!options.detect_hands);
    let defaults = parse_args(&["--arp-rig".to_string()]).expect("默认").0;
    assert_eq!(defaults.settings.spine_count, 4);
    assert!(defaults.detect_hands);
    let bad: Vec<String> = ["--arp-rig", "--spine-count", "9"].iter().map(|s| s.to_string()).collect();
    assert!(parse_args(&bad).is_err());
    let bad_fingers: Vec<String> =
        ["--arp-rig", "--fingers-to-detect", "2"].iter().map(|s| s.to_string()).collect();
    assert!(parse_args(&bad_fingers).is_err());
    let unknown: Vec<String> = ["--arp-rig", "--nope"].iter().map(|s| s.to_string()).collect();
    assert!(parse_args(&unknown).is_err());
    let dumped: Vec<String> = ["--arp-rig", "--dump", "out.json"].iter().map(|s| s.to_string()).collect();
    assert_eq!(parse_args(&dumped).expect("dump 路径").2, Some(PathBuf::from("out.json")));
}
