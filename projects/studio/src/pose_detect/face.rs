//! 面部自动识别仅写入地标与身体候选点。

use std::path::Path;

use anyhow::{Context, Result};

use crate::face_annotate;
use crate::faceit_landmarks;
use crate::render::backend::GpuRenderer;


/// 面部识别阶段名（进度显示用）。
pub const STAGES: [&str; 3] = [
    "头部取景与面部检测",
    "写入 72 地标",
    "回填下颌与眼球",
];

pub(crate) fn preview(
    model_path: &Path,
) -> Result<(
    faceit_landmarks::FaceItLandmarks,
    Vec<crate::loader::DetectedBodyPoint>,
)> {
    let landmark_model = crate::runtime::resource("runtime/models/face_landmarker.task")?;
    let anchors = face_annotate::annotate_face_with_hair(model_path, &landmark_model, false)
        .context("面部检测失败")?;
    let set = faceit_landmarks::map(&anchors.all);
    Ok((set, face_points(&anchors)))
}

pub fn run_face_detection(
    model_path: &Path,
    mut progress: impl FnMut(&str),
) -> Result<String> {
    progress(STAGES[0]);
    let (set, points) = preview(model_path)?;
    finish_face_detection(model_path, set, points, &mut progress)
}

/// 与 `run_face_detection` 同一条链路，但复用调用方已有的离屏渲染器。
pub(crate) fn run_face_detection_with_renderer(
    model_path: &Path,
    renderer: &mut GpuRenderer,
    mut progress: impl FnMut(&str),
) -> Result<String> {
    progress(STAGES[0]);
    let (set, points) = preview_with_renderer(model_path, renderer)?;
    finish_face_detection(model_path, set, points, &mut progress)
}

fn preview_with_renderer(
    model_path: &Path,
    renderer: &mut GpuRenderer,
) -> Result<(
    faceit_landmarks::FaceItLandmarks,
    Vec<crate::loader::DetectedBodyPoint>,
)> {
    let landmark_model = crate::runtime::resource("runtime/models/face_landmarker.task")?;
    // 取景用磁盘上最新的身体标注（刚写回 MediaPipe 点），与独立命令行一致。
    let loaded = crate::loader::load_glb(model_path)?;
    let anchors = face_annotate::annotate_face_with_renderer(
        model_path,
        &landmark_model,
        false,
        renderer,
        &loaded,
    )
    .context("面部检测失败")?;
    let set = faceit_landmarks::map(&anchors.all);
    Ok((set, face_points(&anchors)))
}

fn finish_face_detection(
    model_path: &Path,
    mut set: faceit_landmarks::FaceItLandmarks,
    points: Vec<crate::loader::DetectedBodyPoint>,
    progress: &mut impl FnMut(&str),
) -> Result<String> {
    let loaded = crate::loader::load_glb(model_path)?;
    snap_detected(&loaded, &mut set);
    if let Some(previous) = faceit_landmarks::load_document(model_path)? {
        set.preserve_adjustments(&previous);
    }
    progress(STAGES[1]);
    faceit_landmarks::save(model_path, &set)?;

    progress(STAGES[2]);
    let backfilled = backfill_face_points(model_path, &loaded, &points)?;
    drop(loaded);

    let chain = String::from("面部标注已保存，请在形态键页选择表情集并生成");
    Ok(if backfilled > 0 {
        format!("{chain} · 回填 {backfilled} 个身体候选点")
    } else {
        chain
    })
}

/// 把面部检测得到的下颌与眼球枢轴写回身体标注。
///
/// 返回回填了几个点。检不到眼球部件时只有下颌可用。
fn face_points(anchors: &face_annotate::FaceAnchors) -> Vec<crate::loader::DetectedBodyPoint> {
    let mut points: Vec<crate::loader::DetectedBodyPoint> = Vec::new();
    if let Some(pivot) = anchors.left.eye_pivot {
        points.push(crate::loader::DetectedBodyPoint {
            id: "eye_l".into(),
            position: pivot,
            confidence: 0.9,
            source: "mediapipe_face".into(),
        });
    }
    if let Some(pivot) = anchors.right.eye_pivot {
        points.push(crate::loader::DetectedBodyPoint {
            id: "eye_r".into(),
            position: pivot,
            confidence: 0.9,
            source: "mediapipe_face".into(),
        });
    }
    // 下颌骨的尾就是下颌尖端：面部检测给的是下巴底部的几何点。
    if let Some(chin) = anchors.chin {
        points.push(crate::loader::DetectedBodyPoint {
            id: "jaw".into(),
            position: chin,
            confidence: 0.85,
            source: "mediapipe_face".into(),
        });
    }
    points
}

fn snap_detected(
    loaded: &crate::loader::LoadedCharacter,
    set: &mut faceit_landmarks::FaceItLandmarks,
) {
    use model_core::correction::{Fit, Geometry};
    let shell = crate::loader::welded_head_shell(loaded);
    let body = &loaded.body_mesh;
    let skin = shell
        .as_ref()
        .map(|s| (&s.mesh.positions[..], s.mesh.triangles.as_flattened()))
        .unwrap_or((&body.positions[..], body.triangles.as_flattened()));
    let geo = Geometry::character((&body.positions[..], body.triangles.as_flattened()), skin);
    let points = crate::annotation::face_annotation_points(set);
    for (lm, p) in set.landmarks.iter_mut().zip(&points) {
        if !p.edited
            && let Fit::Candidate(q) = geo.fit(p, &points)
            && q.is_finite()
            && q.distance(p.position) > geo.tolerance(p)
        {
            lm.position = Some(q);
            lm.auto_position = Some(q);
        }
    }
}

fn backfill_face_points(
    model_path: &Path,
    loaded: &crate::loader::LoadedCharacter,
    points: &[crate::loader::DetectedBodyPoint],
) -> Result<usize> {
    if points.is_empty() {
        return Ok(0);
    }
    let signature = crate::loader::body_annotation_signature(&loaded.body_mesh.positions);
    let merge =
        crate::loader::merge_body_detection(model_path, &signature, &loaded.landmarks, points)?;
    Ok(merge.updated)
}
