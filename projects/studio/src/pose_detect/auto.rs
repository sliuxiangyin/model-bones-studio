//! 自动识别：一次跑完「取景 → 检测 → 回投影 → 写回标注」。
//!
//! 与命令行的 `--detect-pose` 共用同一套底层实现，视口与命令行不会给出
//! 两套不同的结论。

use std::path::Path;

use anyhow::{Context, Result, bail};
use glam::Vec3;

use model_core::arp::body_source::{BodyPreparation, prepare_from_pose};
use model_core::arp::match_ref::Side;
use model_core::arp::pose_markers::{PoseInput, pose};

use crate::loader;

use super::pipeline::{checked_candidates, detect_pose};
use super::sanity::{self, Verdict};
use super::shot::BodyShotOptions;

/// 识别阶段名（进度显示用）。
pub const STAGES: [&str; 6] = [
    "全身取景",
    "人体检测",
    "关节回投影",
    "合理性校验",
    "ARP 标记与骨架校验",
    "写回标注",
];

/// 一次识别的结果摘要。
#[derive(Clone, Debug, Default)]
pub struct DetectOutcome {
    /// 检测到的人体 landmark 数。
    pub landmarks: usize,
    /// 写回并刷新的候选点数。
    pub updated: usize,
    /// 保留的人工点数量。
    pub kept_manual: usize,
    /// 需要人工确认的低置信度点。
    pub weak: Vec<String>,
    /// ARP 校验得到的变形骨数量。
    pub arp_bones: usize,
}

/// 取 FaceIt 下巴锚点（`chin_center` 优先、`chin_bottom` 次之），再回退标注里的 `jaw`，与导出同口径。
pub(super) fn arp_chin(model: &Path, loaded: &loader::LoadedCharacter) -> Option<Vec3> {
    if let Some(chin) = crate::faceit_landmarks::load_document(model)
        .ok()
        .flatten()
        .and_then(|doc| {
            let find = |name: &str| {
                doc.landmarks
                    .iter()
                    .find(|landmark| landmark.name == name)
                    .and_then(|landmark| landmark.position.or(landmark.auto_position))
            };
            find("chin_center").or_else(|| find("chin_bottom"))
        })
    {
        return Some(chin);
    }
    loaded
        .landmarks
        .iter()
        .find(|landmark| landmark.id == "jaw")
        .map(|landmark| landmark.position)
}

/// 最终候选地标 + 手部侧车 + 下巴 → ARP `PoseInput`（与保存后导出使用同一组点）。
pub(super) fn arp_input(
    candidates: &[super::candidates::ShaCandidate],
    hands: [Option<[Vec3; 21]>; 2],
    chin: Option<Vec3>,
) -> PoseInput {
    let mut input = PoseInput::new();
    for candidate in candidates {
        let index = match candidate.id {
            "shoulder_l" => pose::SHOULDER_L,
            "shoulder_r" => pose::SHOULDER_R,
            "elbow_l" => pose::ELBOW_L,
            "elbow_r" => pose::ELBOW_R,
            "wrist_l" => pose::WRIST_L,
            "wrist_r" => pose::WRIST_R,
            "hip_l" => pose::HIP_L,
            "hip_r" => pose::HIP_R,
            "knee_l" => pose::KNEE_L,
            "knee_r" => pose::KNEE_R,
            "ankle_l" => pose::ANKLE_L,
            "ankle_r" => pose::ANKLE_R,
            _ => continue,
        };
        input.set_pose(index, candidate.position);
    }
    // pose_to_markers 取食指/小指中点作为 hand_tip；候选只有一个中点，双槽同点保留原值。
    for (id, index, pinky) in [
        ("hand_tip_l", pose::INDEX_L, pose::PINKY_L),
        ("hand_tip_r", pose::INDEX_R, pose::PINKY_R),
    ] {
        if let Some(candidate) = candidates.iter().find(|candidate| candidate.id == id) {
            input.set_pose(index, candidate.position);
            input.set_pose(pinky, candidate.position);
        }
    }
    for (side, points) in [(Side::Left, hands[0]), (Side::Right, hands[1])] {
        if let Some(points) = points {
            input.set_hand(side, points);
        }
    }
    input.chin = chin;
    input
}

pub(crate) fn preview(
    model_path: &Path,
    mut progress: impl FnMut(&str),
) -> Result<(
    usize,
    Vec<loader::DetectedBodyPoint>,
    Vec<String>,
    crate::hand::bake::Placements,
    BodyPreparation,
)> {
    progress(STAGES[0]);
    let options = BodyShotOptions::default();
    let (frame, detections, loaded) = detect_pose(model_path, &options)?;
    let detection = detections
        .first()
        .context("没有检测到人体：确认模型是人体、朝向相机，或改用标注抽屉手动放置")?;

    progress(STAGES[1]);
    let mut candidates = checked_candidates(&frame, detection, &loaded.coarse_regions);
    for i in 0..candidates.len() {
        let point = &candidates[i];
        if point.confidence >= super::candidates::MIN_VISIBILITY
            || loaded
                .landmarks
                .iter()
                .any(|p| p.id == point.id && p.edited)
        {
            continue;
        }
        let original = point.position;
        if let Some(hint) =
            loaded
                .coarse_regions
                .joint_hint(&loaded.body_mesh.positions, point.id, original)
        {
            candidates[i].position = hint;
            if !matches!(sanity::check(&candidates), Verdict::Ok) {
                candidates[i].position = original;
            }
        }
    }

    progress(STAGES[2]);
    match sanity::check(&candidates) {
        Verdict::Ok => {}
        Verdict::Rejected(problems) => bail!("检测结果不可信：{}", problems.join("；")),
    }

    progress(STAGES[3]);
    let weak = sanity::weak_points(&candidates);

    // 界面与标注切到 ARP：用最终候选点跑标记 → auto_detect → build_rig 校验；
    // 失败直接报错（不写回、不回退旧自研候选点流程）。
    progress(STAGES[4]);
    let (hands, _) = super::arp_rig_media::load_hands(
        model_path,
        &loaded,
        &frame,
        detection,
        false,
        &mut |_| {},
    );
    let chin = arp_chin(model_path, &loaded);
    let input = arp_input(&candidates, hands, chin);
    let preparation = prepare_from_pose(
        &input,
        &loaded.body_mesh.positions,
        &loaded.body_mesh.triangles,
    )?;
    if !preparation.missing.is_empty() {
        bail!(
            "ARP 骨架缺少导出必需骨：{}",
            preparation.missing.join("、")
        );
    }

    let detected: Vec<loader::DetectedBodyPoint> = candidates
        .iter()
        .map(|candidate| loader::DetectedBodyPoint {
            id: candidate.id.to_string(),
            position: candidate.position,
            confidence: candidate.confidence,
            source: "mediapipe_pose".into(),
        })
        .collect();
    Ok((
        detection.landmarks.len(),
        detected,
        weak.iter().map(|id| (*id).to_string()).collect(),
        crate::hand::bake::placements(&frame, detection),
        preparation,
    ))
}

/// Startup writes directly instead of going through the interactive draft.
pub(super) fn center_detected(loaded: &loader::LoadedCharacter, detected: &mut [loader::DetectedBodyPoint]) {
    use model_core::correction::{Fit, Geometry};
    let body = &loaded.body_mesh;
    let skin = (&body.positions[..], body.triangles.as_flattened());
    let geo = Geometry::character(skin, skin);
    let mut points = crate::annotation::body_annotation_points(&loaded.landmarks);
    for p in points.iter_mut().filter(|p| !p.edited) {
        if let Some(d) = detected.iter().find(|d| d.id == p.name) {
            p.position = d.position;
        }
    }
    for d in detected {
        if let Some(p) = points.iter().find(|p| p.name == d.id && !p.edited)
            && let Fit::Candidate(q) = geo.fit(p, &points)
            && q.is_finite()
            && q.distance(p.position) > geo.tolerance(p)
        {
            d.position = q;
        }
    }
}

/// 跑一次身体识别，并把候选点写回 body sidecar。
pub fn run_body_detection(
    model_path: &Path,
    mut progress: impl FnMut(&str),
) -> Result<DetectOutcome> {
    run_with_hands(model_path, &mut progress).map(|(outcome, _)| outcome)
}

pub(crate) fn run_with_hands(
    model_path: &Path,
    mut progress: impl FnMut(&str),
) -> Result<(DetectOutcome, crate::hand::bake::Placements)> {
    let (landmarks, mut detected, weak, anchors, preparation) =
        preview(model_path, &mut progress)?;
    progress(STAGES[5]);
    let loaded = loader::load_glb(model_path)?;
    let signature = loader::body_annotation_signature(&loaded.body_mesh.positions);
    center_detected(&loaded, &mut detected);
    let merge = loader::merge_body_detection(model_path, &signature, &loaded.landmarks, &detected)?;

    Ok((
        DetectOutcome {
            landmarks,
            updated: merge.updated,
            kept_manual: merge.kept_manual,
            weak,
            arp_bones: preparation.deform_bones,
        },
        anchors,
    ))
}
