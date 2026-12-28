use super::*;

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct BodyAnnotation {
    pub(super) version: u32,
    pub(super) vertex_signature: String,
    pub(super) points: Vec<BodyPoint>,
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct BodyPoint {
    pub(super) id: String,
    pub(super) sha_position: [f32; 3],
    pub(super) confidence: f32,
    pub(super) confirmed: bool,
    pub(super) source: String,
    /// Untouched auto-annotation baseline; absent in older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) auto_position: Option<[f32; 3]>,
    /// True once the user dragged this marker and saved it back.
    #[serde(default)]
    pub(super) edited: bool,
}

/// Vertex signature used by `<stem>.body-landmarks.json` to reject stale files.
pub fn body_annotation_signature(body_points: &[Vec3]) -> String {
    format!("{:016x}", crate::hand_bones::vertex_signature(body_points))
}

fn body_annotation_file(landmarks: &[LandmarkCandidate]) -> BodyAnnotation {
    BodyAnnotation {
        version: 1,
        vertex_signature: String::new(),
        points: landmarks
            .iter()
            .map(|p| BodyPoint {
                id: p.id.into(),
                sha_position: p.position.to_array(),
                confidence: p.confidence,
                confirmed: p.confirmed,
                source: if p.edited {
                    "manual".into()
                } else {
                    "geometry_t_pose".into()
                },
                auto_position: Some(p.auto_position.to_array()),
                edited: p.edited,
            })
            .collect(),
    }
}

fn body_annotation_file_from_points(
    points: &[crate::annotation::AnnotationPoint],
) -> BodyAnnotation {
    BodyAnnotation {
        version: 1,
        vertex_signature: String::new(),
        points: points
            .iter()
            .filter(|p| p.set == crate::annotation::AnnotationSet::Body)
            .map(|p| BodyPoint {
                id: p.name.clone(),
                sha_position: p.position.to_array(),
                confidence: p.confidence,
                confirmed: p.confirmed,
                source: if p.edited {
                    "manual".into()
                } else {
                    "geometry_t_pose".into()
                },
                auto_position: Some(p.auto_position.to_array()),
                edited: p.edited,
            })
            .collect(),
    }
}

pub fn save_body_landmarks(path: &Path, loaded: &LoadedCharacter) -> Result<()> {
    let target = crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::BODY_LANDMARKS,
    )?;
    if target.try_exists()? {
        return Ok(());
    } // load_glb validated the existing annotations.
    let mut data = body_annotation_file(&loaded.landmarks);
    data.vertex_signature = body_annotation_signature(&loaded.body_mesh.positions);
    let bytes = serde_json::to_vec_pretty(&data)?;
    let temp = target.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, bytes)?;
    let result = std::fs::hard_link(&temp, &target);
    std::fs::remove_file(&temp)?;
    result.with_context(|| format!("保存 {} 失败", target.display()))
}

/// Overwrite `<stem>.body-landmarks.json` after an in-Studio marker adjustment.
///
/// Keeps a `.bak` copy of the previous sidecar and swaps the new file in
/// atomically; the existing version/vertex-signature checks still guard reloads.
pub fn write_body_annotations(
    path: &Path,
    signature: &str,
    points: &[crate::annotation::AnnotationPoint],
) -> Result<()> {
    write_body_annotations_with_sources(path, signature, points, &[])
}

/// Preserve detection provenance when only an unrelated marker was edited.
pub fn write_body_annotations_with_sources(
    path: &Path,
    signature: &str,
    points: &[crate::annotation::AnnotationPoint],
    refreshed: &[&str],
) -> Result<()> {
    let target = crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::BODY_LANDMARKS,
    )?;
    let mut data = body_annotation_file_from_points(points);
    let previous = body_landmark_sources(path);
    for point in data.points.iter_mut().filter(|p| !p.edited) {
        if refreshed.contains(&point.id.as_str()) {
            point.source = "mediapipe_pose".into();
        } else if let Some(source) = previous
            .get(&point.id)
            .filter(|s| s.starts_with("mediapipe_"))
        {
            point.source.clone_from(source);
        }
    }
    data.vertex_signature = signature.to_string();
    // A hand cache can be missing or stale. Preserve previously edited joints
    // for that side, without inventing coordinates for the current skeleton.
    hand_markers::preserve_missing(&target, &mut data)?;
    let bytes = serde_json::to_vec_pretty(&data)?;
    if target.try_exists()? {
        let backup = target.with_extension("json.bak");
        std::fs::copy(&target, &backup)
            .with_context(|| format!("备份 {} 失败", target.display()))?;
    }
    let temp = target.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, &target).with_context(|| format!("写入 {} 失败", target.display()))?;
    Ok(())
}

/// One detected body point, ready to be merged into the sidecar.
#[derive(Clone, Debug)]
pub struct DetectedBodyPoint {
    pub id: String,
    /// SHA space position.
    pub position: Vec3,
    /// 0..1 confidence.
    pub confidence: f32,
    /// Where the point came from: `mediapipe_pose` for the body detector,
    /// `mediapipe_face` for the jaw and eyes the face detector provides.
    pub source: String,
}

/// What one detection merge changed.
#[derive(Clone, Debug, Default)]
pub struct DetectionMerge {
    /// Points refreshed from the detection.
    pub updated: usize,
    /// Points the user had dragged; kept exactly as they were.
    pub kept_manual: usize,
    /// Detected ids that are not part of the body's landmark set.
    pub unknown: Vec<String>,
}

/// Merge detection results into `<stem>.body-landmarks.json`.

/// Points the user dragged (`edited`) are left alone: re-running the
/// detection must not throw manual work away. Everything else is refreshed
/// from the detection, marked unconfirmed and sourced from the detector.
pub fn merge_body_detection(
    path: &Path,
    signature: &str,
    base: &[LandmarkCandidate],
    detected: &[DetectedBodyPoint],
) -> Result<DetectionMerge> {
    let target = crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::BODY_LANDMARKS,
    )?;
    // Start from the existing sidecar when it belongs to this model, otherwise
    // from the geometric candidates.
    let existing = std::fs::read(&target)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<BodyAnnotation>(&bytes).ok())
        .filter(|saved| saved.version == 1 && saved.vertex_signature == signature);
    let mut points: Vec<BodyPoint> = match existing {
        Some(saved) => saved.points,
        None => base
            .iter()
            .map(|landmark| BodyPoint {
                id: landmark.id.into(),
                sha_position: landmark.position.to_array(),
                confidence: landmark.confidence,
                confirmed: landmark.confirmed,
                source: "geometry_t_pose".into(),
                auto_position: Some(landmark.auto_position.to_array()),
                edited: landmark.edited,
            })
            .collect(),
    };

    let mut merge = DetectionMerge::default();
    for point in detected {
        let Some(index) = points.iter().position(|saved| saved.id == point.id) else {
            merge.unknown.push(point.id.clone());
            continue;
        };
        if points[index].edited || points[index].confirmed {
            merge.kept_manual += 1;
            continue;
        }
        let saved = &mut points[index];
        saved.sha_position = point.position.to_array();
        saved.confidence = point.confidence.clamp(0.0, 1.0);
        // A detected point is a candidate again: the user has to confirm it.
        saved.confirmed = false;
        saved.source = point.source.clone();
        saved.auto_position = Some(point.position.to_array());
        saved.edited = false;
        merge.updated += 1;
    }

    let file = BodyAnnotation {
        version: 1,
        vertex_signature: signature.to_string(),
        points,
    };
    let bytes = serde_json::to_vec_pretty(&file)?;
    if target.try_exists()? {
        let backup = target.with_extension("json.bak");
        std::fs::copy(&target, &backup)
            .with_context(|| format!("备份 {} 失败", target.display()))?;
    }
    let temp = target.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, &target).with_context(|| format!("写入 {} 失败", target.display()))?;
    Ok(merge)
}
/// 读身体标注 sidecar 里每个点的来源标记（id → source）。
///
/// sidecar 不存在或解析不了时返回空表。调用方据此分清哪些点是检测得到的、
/// 哪些只是几何比例估出来的——后者正是这套流程要替换掉的东西，不能拿来
/// 当测量结果用。
pub fn body_landmark_sources(path: &Path) -> HashMap<String, String> {
    let Ok(target) = crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::BODY_LANDMARKS,
    ) else {
        return HashMap::new();
    };
    let Ok(bytes) = std::fs::read(&target) else {
        return HashMap::new();
    };
    let Ok(saved) = serde_json::from_slice::<BodyAnnotation>(&bytes) else {
        return HashMap::new();
    };
    saved
        .points
        .into_iter()
        .map(|point| (point.id, point.source))
        .collect()
}

pub(super) fn restore_body_landmarks(
    path: &Path,
    signature: u64,
    landmarks: &mut [LandmarkCandidate],
) -> Result<()> {
    let target = crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::BODY_LANDMARKS,
    )?;
    if !target.try_exists()? {
        return Ok(());
    }
    let saved: BodyAnnotation = serde_json::from_slice(&std::fs::read(&target)?)
        .with_context(|| format!("无法解析 {}", target.display()))?;
    anyhow::ensure!(
        saved.version == 1 && saved.vertex_signature == format!("{signature:016x}"),
        "身体标注版本或模型签名不符: {}",
        target.display()
    );
    // Legacy files contain only the original body points. Never replace a
    // fresh hand fit with unedited coordinates from an older detection.
    let mut ids = std::collections::HashSet::new();
    for point in &saved.points {
        anyhow::ensure!(
            ids.insert(&point.id)
                && (crate::annotation::is_finger_marker(&point.id)
                    || landmarks.iter().any(|lm| lm.id == point.id)),
            "重复或无法匹配的身体标注: {}",
            point.id
        );
    }
    for current in landmarks {
        let finger = crate::annotation::is_finger_marker(current.id);
        if finger
            && !saved
                .points
                .iter()
                .any(|p| p.id == current.id && (p.edited || p.confirmed))
        {
            continue;
        }
        let p = saved
            .points
            .iter()
            .find(|p| p.id == current.id)
            .with_context(|| format!("缺少身体标注 {}", current.id))?;
        let position = Vec3::from_array(p.sha_position);
        anyhow::ensure!(
            position.is_finite() && (0.0..=1.0).contains(&p.confidence),
            "无效坐标或置信度: {}",
            p.id
        );
        current.position = position;
        current.auto_position = if finger {
            current.auto_position
        } else {
            p.auto_position
                .map(Vec3::from_array)
                .filter(|value| value.is_finite())
                .unwrap_or(position)
        };
        current.edited = p.edited;
        current.confidence = p.confidence;
        current.confirmed = p.confirmed;
    }
    Ok(())
}
