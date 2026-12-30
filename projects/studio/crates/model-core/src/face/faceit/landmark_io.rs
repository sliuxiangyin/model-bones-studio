use super::*;

#[derive(Serialize, Deserialize)]
pub(super) struct SidecarFile {
    version: u32,
    source_glb: String,
    /// `"mediapipe-face-landmarker"`。
    source: String,
    sides_flipped: bool,
    center_x: f32,
    iris_left: Option<[f32; 3]>,
    iris_right: Option<[f32; 3]>,
    // New files already store the final surface projection, not the pre-convergence blend.
    #[serde(default)]
    final_positions: bool,
    landmarks: Vec<SidecarLandmark>,
}

#[derive(Serialize, Deserialize)]
struct SidecarLandmark {
    index: u8,
    name: String,
    side: String,
    tier: String,
    source: String,
    /// `None` 表示 MediaPipe 该点没有可用深度，需要人工补。
    position: Option<[f32; 3]>,
    /// 自动标注原值；旧 sidecar 没有该字段时以加载时的 position 为基线。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_position: Option<[f32; 3]>,
    /// 是否被手动微调并保存过。
    #[serde(default)]
    edited: bool,
    #[serde(default)]
    confirmed: bool,
}

impl FaceItLandmarks {
    /// Re-detection refreshes the automatic candidate independently of the user's final point.
    pub fn preserve_adjustments(&mut self, previous: &Self) {
        for old in previous
            .landmarks
            .iter()
            .filter(|p| p.edited || p.confirmed)
        {
            let Some(position) = old.position.filter(|p| p.is_finite()) else {
                continue;
            };
            let Some(new) = self.landmarks.iter_mut().find(|p| p.index == old.index) else {
                continue;
            };
            new.auto_position = new
                .auto_position
                .or(new.position)
                .filter(|p| p.is_finite())
                .or(old.auto_position);
            new.position = Some(position);
            new.edited = old.edited;
            new.confirmed = old.confirmed;
        }
    }
}

/// 工作目录里的面部特征点数据文件。
pub fn sidecar_path(glb: &Path) -> Result<PathBuf> {
    crate::project::data_path(
        glb,
        crate::project::Group::Annotations,
        crate::project::files::FACEIT_LANDMARKS,
    )
}

pub fn save(glb: &Path, set: &FaceItLandmarks) -> Result<PathBuf> {
    let file = SidecarFile {
        version: SIDECAR_VERSION,
        final_positions: true,
        source_glb: glb
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        source: "mediapipe-face-landmarker".to_string(),
        sides_flipped: set.sides_flipped,
        center_x: set.center_x,
        iris_left: set.iris_left.map(|p| p.to_array()),
        iris_right: set.iris_right.map(|p| p.to_array()),
        landmarks: set
            .landmarks
            .iter()
            .map(|lm| SidecarLandmark {
                index: lm.index,
                name: lm.name.to_string(),
                side: side_label(lm.side).to_string(),
                tier: lm.tier.label().to_string(),
                source: lm.source.clone(),
                position: lm.position.map(|p| p.to_array()),
                auto_position: lm
                    .auto_position
                    .or(lm.position)
                    .filter(|p| p.is_finite())
                    .map(|p| p.to_array()),
                edited: lm.edited,
                confirmed: lm.confirmed,
            })
            .collect(),
    };
    let path = sidecar_path(glb)?;
    if path.try_exists()? {
        let backup = path.with_extension("json.bak");
        std::fs::copy(&path, &backup)
            .with_context(|| format!("failed to back up {}", path.display()))?;
    }
    let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temp, serde_json::to_string_pretty(&file)?)
        .with_context(|| format!("failed to write {}", temp.display()))?;
    std::fs::rename(&temp, &path)
        .with_context(|| format!("failed to replace {}", path.display()))?;
    Ok(path)
}

fn read_sidecar(glb: &Path) -> Result<Option<SidecarFile>> {
    let path = sidecar_path(glb)?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("读取面部标注 {}", path.display())),
    };
    let file: SidecarFile =
        serde_json::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
    if file.version != SIDECAR_VERSION {
        anyhow::bail!(
            "faceit landmark sidecar version {} != {SIDECAR_VERSION} (re-run --faceit-landmarks)",
            file.version
        );
    }
    Ok(Some(file))
}

/// 读完整 sidecar（含名称/档位/自动值/是否手动改过），供 Studio 标注显示与微调用。
/// 旧 sidecar 没有 `auto_position`/`edited` 字段时：自动值取当前位置，未编辑。
pub fn load_document(glb: &Path) -> Result<Option<FaceItLandmarks>> {
    Ok(read_sidecar(glb)?.map(document_points))
}

#[cfg(test)]
pub(crate) fn snapshot_document(bytes: &[u8]) -> Result<FaceItLandmarks> {
    let file: SidecarFile = serde_json::from_slice(bytes)?;
    anyhow::ensure!(file.version == SIDECAR_VERSION);
    Ok(document_points(file))
}

pub(super) fn document_points(file: SidecarFile) -> FaceItLandmarks {
    let mut landmarks: Vec<MappedLandmark> = TABLE
        .iter()
        .map(|spec| {
            let saved = file.landmarks.iter().find(|lm| lm.index == spec.index);
            let position = saved
                .and_then(|lm| lm.position)
                .map(Vec3::from_array)
                .filter(|p| p.is_finite());
            let auto_position = saved
                .and_then(|lm| lm.auto_position)
                .map(Vec3::from_array)
                .filter(|p| p.is_finite())
                .or(position);
            MappedLandmark {
                index: spec.index,
                name: spec.name,
                side: spec.side,
                tier: spec.tier,
                source: saved.map(|lm| lm.source.clone()).unwrap_or_default(),
                position,
                auto_position,
                edited: saved.is_some_and(|lm| lm.edited),
                confirmed: saved.is_some_and(|lm| lm.confirmed),
                note: None,
            }
        })
        .collect();
    // 只迁移旧文件。校正后的口角已投影回皮肤，不能在重开时用收口公式覆盖。
    if !file.final_positions {
        apply_lip_corner_convergence_to_landmarks(&mut landmarks, file.center_x);
    }
    let finite = |value: Option<[f32; 3]>| value.map(Vec3::from_array).filter(|p| p.is_finite());
    FaceItLandmarks {
        landmarks,
        sides_flipped: file.sides_flipped,
        iris_left: finite(file.iris_left),
        iris_right: finite(file.iris_right),
        center_x: file.center_x,
        mp_points: Vec::new(),
    }
}

/// 读 sidecar（给后续 S3 骨网放置用）。版本不符返回 `None`。
pub fn load(glb: &Path) -> Result<Option<Vec<Option<Vec3>>>> {
    Ok(load_document(glb)?.map(|set| {
        let mut points = vec![None; LANDMARK_COUNT];
        for lm in set.landmarks {
            if (lm.index as usize) < LANDMARK_COUNT {
                points[lm.index as usize] = lm.position;
            }
        }
        points
    }))
}
