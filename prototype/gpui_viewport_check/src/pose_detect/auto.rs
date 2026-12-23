//! 自动识别：一次跑完「取景 → 检测 → 回投影 → 写回标注」。
//!
//! 与命令行的 `--detect-pose` 共用同一套底层实现，视口与命令行不会给出
//! 两套不同的结论。

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::loader;

use super::pipeline::{checked_candidates, detect_pose};
use super::sanity::{self, Verdict};
use super::shot::BodyShotOptions;

/// 识别阶段名（进度显示用）。
pub const STAGES: [&str; 5] = [
    "全身取景",
    "人体检测",
    "关节回投影",
    "合理性校验",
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
}

pub(crate) fn preview(
    model_path: &Path,
    mut progress: impl FnMut(&str),
) -> Result<(
    usize,
    Vec<loader::DetectedBodyPoint>,
    Vec<String>,
    crate::hand::bake::Placements,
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
    ))
}

/// Startup writes directly instead of going through the interactive draft.
fn center_detected(loaded: &loader::LoadedCharacter, detected: &mut [loader::DetectedBodyPoint]) {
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
    let (landmarks, mut detected, weak, anchors) = preview(model_path, &mut progress)?;
    progress(STAGES[4]);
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
        },
        anchors,
    ))
}
