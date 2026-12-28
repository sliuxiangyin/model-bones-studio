use super::*;

#[derive(serde::Deserialize, serde::Serialize)]
struct PartClassificationFile {
    #[serde(default)]
    options: FaceOptions,
    version: u32,
    geometry_signature: String,
    parts: Vec<PartClassificationEntry>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct PartClassificationEntry {
    node: String,
    primitive: usize,
    kind: String,
}

/// 部件几何签名：部件增删或尺寸变化都会让旧的人工确认失效。
pub fn part_classification_signature(parts: &[PartGeometry]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for part in parts {
        part.node.hash(&mut hasher);
        part.primitive.hash(&mut hasher);
        part.triangles.hash(&mut hasher);
        for value in [
            part.min.x, part.min.y, part.min.z, part.max.x, part.max.y, part.max.z,
        ] {
            value.to_bits().hash(&mut hasher);
        }
    }
    format!("{:016x}", hasher.finish())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MeshLayout {
    #[default]
    Auto,
    Combined,
    Separate,
}
impl Default for FaceOptions {
    fn default() -> Self {
        Self {
            jaw_enhanced: false,
            neck_anchor: None,
            jaw_pivot: None,
            upper_locator: None,
            lower_locator: None,
            manual_eyes: None,
            // FaceIt smart_bind.weight_secondary_method defaults to AUTO.
            auto_weights: true,
            eyes: MeshLayout::default(),
            teeth: MeshLayout::default(),
            regions: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FaceOptions {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub jaw_enhanced: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub neck_anchor: Option<[f32; 3]>,
    /// FaceIt manual locators in model space, independent of the 72 landmarks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jaw_pivot: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upper_locator: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lower_locator: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual_eyes: Option<[[f32; 3]; 2]>,
    pub auto_weights: bool,
    pub eyes: MeshLayout,
    pub teeth: MeshLayout,
    pub regions: Vec<FaceRegion>,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FaceRegion {
    pub node: usize,
    pub primitive: usize,
    pub kind: String,
    pub vertices: Vec<u32>,
}
pub(super) fn face_options(path: &Path, signature: &str) -> FaceOptions {
    crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::PART_CLASSIFICATION,
    )
    .ok()
    .and_then(|p| std::fs::read(p).ok())
    .and_then(|b| serde_json::from_slice::<PartClassificationFile>(&b).ok())
    .filter(|f| f.version == 1 && f.geometry_signature == signature)
    .map(|f| f.options)
    .unwrap_or_default()
}
/// 读 `<stem>.part-classification.json`，把人工确认的类别盖到自动分类上。
///
/// 只认人工确认过的部件；sidecar 里没有的部件保持自动分类结果。部件几何签名
/// 不符（部件增删或尺寸变了）时整份 sidecar 作废、回到自动分类——宁可重新
/// 确认，也不用过期的人工结论。读不到或解析失败同样静默回退：分类 sidecar
/// 不该让模型加载失败。
pub fn restore_part_classifications(
    path: &Path,
    signature: &str,
    classifications: &mut [PartClassification],
) {
    let Ok(target) = crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::PART_CLASSIFICATION,
    ) else {
        return;
    };
    let Ok(bytes) = std::fs::read(&target) else {
        return;
    };
    let Ok(file) = serde_json::from_slice::<PartClassificationFile>(&bytes) else {
        return;
    };
    if file.version != 1 || file.geometry_signature != signature {
        for entry in classifications.iter_mut() {
            entry.note = format!("{}（部件几何已变化，旧的人工确认作废）", entry.note);
        }
        return;
    }
    for saved in &file.parts {
        let Some(kind) = PartKind::from_label(&saved.kind) else {
            continue;
        };
        let Some(entry) = classifications
            .iter_mut()
            .find(|entry| entry.node == saved.node && entry.primitive == saved.primitive)
        else {
            continue;
        };
        entry.kind = kind;
        entry.confirmed = true;
        entry.manual = true;
        entry.confidence = 1.0;
        entry.note = format!("人工确认为 {}", kind.label());
    }
}

/// 写人工确认的部件类别到 `<stem>.part-classification.json`（覆盖式）。
///
/// `manual` 是完整的人工确认列表；空列表会删掉 sidecar，免得留一份空表。
pub fn write_part_classifications(
    path: &Path,
    signature: &str,
    manual: &[(String, usize, PartKind)],
) -> Result<()> {
    write_face_parts(path, signature, manual, &face_options(path, signature))
}
pub fn write_face_parts(
    path: &Path,
    signature: &str,
    manual: &[(String, usize, PartKind)],
    options: &FaceOptions,
) -> Result<()> {
    let target = crate::project::data_path(
        path,
        crate::project::Group::Annotations,
        crate::project::files::PART_CLASSIFICATION,
    )?;
    if manual.is_empty() && options == &FaceOptions::default() {
        if target.try_exists()? {
            std::fs::remove_file(&target)?;
        }
        return Ok(());
    }
    let file = PartClassificationFile {
        options: options.clone(),
        version: 1,
        geometry_signature: signature.to_string(),
        parts: manual
            .iter()
            .map(|(node, primitive, kind)| PartClassificationEntry {
                node: node.clone(),
                primitive: *primitive,
                kind: kind.label().to_string(),
            })
            .collect(),
    };
    std::fs::write(&target, serde_json::to_vec_pretty(&file)?)?;
    Ok(())
}
