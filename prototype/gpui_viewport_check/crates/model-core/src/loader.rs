//! GLB asset loading: parses the document, decodes base-color textures and
//! extracts the body mesh, landmark candidates, draft skeleton and weights.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use crate::config::BoneName;
use crate::face::{PartClassification, PartGeometry, PartKind};
#[allow(unused_imports)]
use crate::face_bones::{FacialBoneSpec, LidBand, ShaBounds, ShellMesh, derive_facial_bones, glb_bounds_to_sha, glb_point_to_sha};
#[allow(unused_imports)]
use crate::face_shell::{LipWindow, MouthSheet, WeldedShell, smoothstep, weld};
use crate::landmarks::{LandmarkCandidate, propose_t_pose_landmarks};
use crate::pose::RigBind;
use crate::skeleton::{DraftSkeleton, generate_draft_skeleton};
use crate::skinning::{BodyMesh, JawRegion, NearestSegmentSolver, SkinWeights, WeightSolver};

/// Side length every decoded base-color texture is resized to before being
/// stacked into the `texture_2d_array`. 2048 with Triangle is the quality/speed
/// compromise: 8192² sources downscaled 4x keep fabric/hair detail for the
/// 1280² viewport, while avoiding the 20 s cold start of Lanczos3→2048.
/// GPU-side mipmaps (generated in the backend) keep minification clean.
pub const TEXTURE_SIZE: u32 = 2048;
/// Sentinel layer for primitives without a base-color texture; the shader
/// falls back to the per-vertex color (baseColorFactor / COLOR_0) for these.
pub const NO_TEXTURE_LAYER: u32 = u32::MAX;

/// 面部规则权重交还给通用求解器的过渡带宽度（沿 y，靠近下颌角）。
const FRONT_FADE: f32 = 0.06;
/// 睫毛上睫/下睫在睑缘（median_z）附近的软过渡半宽（SHA 单位）。
///
/// 睫毛不能按 `z >= lid_z` 一刀切：睑缘恰好切在睫毛中间时，一根睫毛会一半
/// 跟睑骨、一半留 head，眨眼时从中间断开。在这个半宽内做 lid↔head 渐变。
const LASH_BLEND: f32 = 0.008;


#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4],
    /// glTF TEXCOORD_0; only meaningful when `tex_layer` is not the sentinel.
    pub uv: [f32; 2],
    /// Index into the base-color texture array, or `NO_TEXTURE_LAYER`.
    pub tex_layer: u32,
    /// Whole-skeleton joint indices (0..25); non-skinned meshes point every
    /// slot at the root joint.
    pub joints: [u32; 4],
    /// LBS weights matching `joints`, summing to 1.
    pub weights: [f32; 4],
    /// Stable component id (derived from the GLB node name). 0 is reserved for
    /// background; the renderer writes this to the part-id attachment so a
    /// screen click can identify which component was hit.
    pub part_id: u32,
}

impl Vertex {
    /// Placeholder for meshes that are not skinned in this prototype
    /// (clothes, hair, facial parts): rigidly bound to the root joint, which
    /// stays identity for P1 local-rotation posing.
    fn bound_to_root(root_index: u32) -> Vertex {
        Vertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            color: [1.0; 4],
            uv: [0.0, 0.0],
            tex_layer: NO_TEXTURE_LAYER,
            joints: [root_index; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
            part_id: 0,
        }
    }
}


/// 下牙部件的几何（口裂定标靠它）。

mod weights;
mod hand_fit;
mod hand_markers;
#[cfg(test)]
mod hand_tests;
#[cfg(test)]
mod jaw_tests;

use weights::{apply_brow_weight_rules, apply_face_weight_rules, apply_hand_weight_rules, apply_jaw_region_gate, derive_face_bones, face_front_limit, head_shell, head_shell_part, lower_teeth_geometry};

pub const BODY_NODE_NAME: &str = "3d人物头部模型";

/// One GLB primitive together with the node it came from.
///
/// The renderer needs this to show or hide whole parts (head shell, facial
/// parts, hair, clothes) without re-parsing the file, and the face snapshot
/// uses the bounds to frame the head.
#[derive(Clone, Debug)]
pub struct MeshPart {
    pub source_node: usize,
    pub is_body: bool,
    pub node: String,
    /// Primitive index inside the node's mesh.
    pub primitive: usize,
    /// Range inside the shared index buffer.
    pub index_start: usize,
    pub index_count: usize,
    /// Range inside the shared vertex buffer, so a binding can be written
    /// back for this primitive alone.
    pub vertex_start: usize,
    pub vertex_count: usize,
    /// Scene-space bounds (GLB frame: X right, Y up, Z forward).
    pub min: Vec3,
    pub max: Vec3,
}

/// One named component (a GLB node and all its primitives). Built during load
/// so picking can map an id straight to a display name. The component's id is
/// its index in the inventory vector.
#[derive(Clone, Debug)]
pub struct Component {
    /// Node name from the GLB, used verbatim as the floating label.
    pub name: String,
}

/// Registry that assigns a stable 1-based component id per node name.
#[derive(Default)]
struct ComponentRegistry {
    ids: std::collections::HashMap<String, u32>,
    names: Vec<String>,
}

impl ComponentRegistry {
    /// Look up or create the id for `name`. Index 0 stays reserved for
    /// background so 0 can mean "no component" everywhere.
    fn id_for(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.names.len() as u32 + 1;
        self.names.push(name.to_string());
        self.ids.insert(name.to_string(), id);
        id
    }
}

/// 头壳顶点在 GPU 顶点数组里的区间。
///
/// `body_base` 是头壳第一个顶点在 `body_mesh.positions` 里的下标，`gpu_base` 是
/// 同一顶点在 `LoadedCharacter::vertices` 里的下标——两份数据的顺序一致，
/// 序号只差一个固定偏移。睑皮和唇缝过渡带都在这段区间里。
#[derive(Clone, Copy, Debug)]
pub struct ShellRange {
    pub gpu_base: usize,
    pub count: usize,
    pub body_base: usize,
}

/// Everything extracted from the GLB in one deterministic load pass.
pub struct LoadedCharacter {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Display inventory indexed by component id (index 0 is the empty
    /// background slot). Consumed by picking and the floating label.
    pub components: Vec<Component>,
    pub landmarks: Vec<LandmarkCandidate>,
    pub skeleton: Arc<DraftSkeleton>,
    pub body_mesh: Arc<BodyMesh>,
    pub weights: Arc<SkinWeights>,
    pub center: Vec3,
    pub radius: f32,
    /// Every primitive of the file, in load order.
    pub parts: Vec<MeshPart>,
    /// P2-0 part classification and rigid-binding decisions.
    pub classifications: Vec<PartClassification>,
    /// P2-2 face bones derived from the mesh, with the derivation note.
    pub facial_bones: Vec<crate::face_bones::FacialBoneSpec>,
    /// C3 眼球骨枢轴校正记录（`eye_l/r` 骨头落点与校正幅度）。
    pub eye_pivots: Vec<crate::face_bones::EyePivot>,
    /// 上睑 / 下睑权重带的几何（睑缘弧、眼球球心、内外眦）。语义验收要靠它
    /// 判断"眼裂是否真的闭合"，而不是只看"顶点动没动"。
    pub lid_bands: Vec<LidBand>,
    /// 头壳在 GPU 顶点数组里的落点：睑皮、唇缘过渡带这些**没有独立部件**的
    /// 皮肤都在头壳里，只能从这里按权重取。
    pub head_shell: Option<ShellRange>,
    /// P2-1 口裂分区（唇缝检测结果 + 诊断），`--lip-gap` 用它出报告。
    pub mouth_sheet: Option<MouthSheet>,
    /// P2-7 手部 21 点（SHA 空间）与来源说明；`None` 表示这次没有指骨。
    pub hands: Option<crate::hand_bones::HandJointSet>,
    pub hand_note: String,
    /// P2-7 指管分区重建了多少个顶点（左, 右）。为 0 说明规则没生效。
    pub hand_rebuilt: (usize, usize),
}

/// `load_glb`'s caller so the file is read once.
pub fn load_textures(document: &gltf::Document, blob: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut layers = Vec::new();
    for image in document.images() {
        let (bytes, mime_type) = match image.source() {
            gltf::image::Source::View { view, mime_type } => {
                let start = view.offset();
                let end = start + view.length();
                anyhow::ensure!(end <= blob.len(), "image buffer view is out of bounds");
                (&blob[start..end], mime_type)
            }
            gltf::image::Source::Uri { uri, .. } => {
                return Err(anyhow!("embedded GLB image uses unsupported external URI {uri}"));
            }
        };
        let format = match mime_type {
            "image/png" => image::ImageFormat::Png,
            "image/jpeg" => image::ImageFormat::Jpeg,
            other => return Err(anyhow!("unsupported image MIME type {other}")),
        };
        let decoded = image::load_from_memory_with_format(bytes, format)
            .with_context(|| format!("failed to decode base-color image {}", image.index()))?;
        let resized = decoded.resize_exact(TEXTURE_SIZE, TEXTURE_SIZE, image::imageops::FilterType::Triangle);
        layers.push(resized.into_rgba8().into_raw());
    }
    Ok(layers)
}

#[derive(serde::Deserialize, serde::Serialize)]
struct BodyAnnotation {
    version: u32,
    vertex_signature: String,
    points: Vec<BodyPoint>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct BodyPoint {
    id: String,
    sha_position: [f32; 3],
    confidence: f32,
    confirmed: bool,
    source: String,
    /// Untouched auto-annotation baseline; absent in older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_position: Option<[f32; 3]>,
    /// True once the user dragged this marker and saved it back.
    #[serde(default)]
    edited: bool,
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
                source: if p.edited { "manual".into() } else { "geometry_t_pose".into() },
                auto_position: Some(p.auto_position.to_array()),
                edited: p.edited,
            })
            .collect(),
    }
}

fn body_annotation_file_from_points(points: &[crate::annotation::AnnotationPoint]) -> BodyAnnotation {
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
                source: if p.edited { "manual".into() } else { "geometry_t_pose".into() },
                auto_position: Some(p.auto_position.to_array()),
                edited: p.edited,
            })
            .collect(),
    }
}

pub fn save_body_landmarks(path: &Path, loaded: &LoadedCharacter) -> Result<()> {
    let target = path.with_extension("body-landmarks.json");
    if target.try_exists()? { return Ok(()); } // load_glb validated the existing annotations.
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
pub fn write_body_annotations(path: &Path, signature: &str, points: &[crate::annotation::AnnotationPoint]) -> Result<()> {
    let target = path.with_extension("body-landmarks.json");
    let mut data = body_annotation_file_from_points(points);
    data.vertex_signature = signature.to_string();
    // A hand cache can be missing or stale. Preserve previously edited joints
    // for that side, without inventing coordinates for the current skeleton.
    hand_markers::preserve_missing(&target, &mut data)?;
    let bytes = serde_json::to_vec_pretty(&data)?;
    if target.try_exists()? {
        let backup = target.with_extension("json.bak");
        std::fs::copy(&target, &backup).with_context(|| format!("备份 {} 失败", target.display()))?;
    }
    let temp = target.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, &target).with_context(|| format!("写入 {} 失败", target.display()))?;
    Ok(())
}

fn restore_body_landmarks(path: &Path, signature: u64, landmarks: &mut [LandmarkCandidate]) -> Result<()> {
    let target = path.with_extension("body-landmarks.json");
    if !target.try_exists()? { return Ok(()); }
    let saved: BodyAnnotation = serde_json::from_slice(&std::fs::read(&target)?)
        .with_context(|| format!("无法解析 {}", target.display()))?;
    anyhow::ensure!(saved.version == 1 && saved.vertex_signature == format!("{signature:016x}"), "身体标注版本或模型签名不符: {}", target.display());
    // Legacy files contain only the original body points. Never replace a
    // fresh hand fit with unedited coordinates from an older detection.
    let mut ids = std::collections::HashSet::new();
    for point in &saved.points {
        anyhow::ensure!(ids.insert(&point.id) && (crate::annotation::is_finger_marker(&point.id) || landmarks.iter().any(|lm| lm.id == point.id)),
            "重复或无法匹配的身体标注: {}", point.id);
    }
    for current in landmarks {
        let finger = crate::annotation::is_finger_marker(current.id);
        if finger && !saved.points.iter().any(|p| p.id == current.id && p.edited) {
            continue;
        }
        let p = saved.points.iter().find(|p| p.id == current.id).with_context(|| format!("缺少身体标注 {}", current.id))?;
        let position = Vec3::from_array(p.sha_position);
        anyhow::ensure!(position.is_finite() && (0.0..=1.0).contains(&p.confidence), "无效坐标或置信度: {}", p.id);
        current.position = position;
        current.auto_position = if finger { current.auto_position } else { p
            .auto_position
            .map(Vec3::from_array)
            .filter(|value| value.is_finite())
            .unwrap_or(position) };
        current.edited = p.edited;
        current.confidence = p.confidence;
        current.confirmed = p.confirmed;
    }
    Ok(())
}

pub fn load_glb(path: &Path) -> Result<LoadedCharacter> {
    let gltf = gltf::Gltf::open(path).with_context(|| format!("failed to load GLB {}", path.display()))?;
    let blob = gltf.blob.as_deref().ok_or_else(|| {
        anyhow!(
            "{} 是 glTF JSON（.gltf）而不是二进制 .glb：Blender 导出时请把格式选成「glTF Binary (.glb)」，并确保导出的是带三角面的网格对象",
            path.display()
        )
    })?;
    let scene = gltf.document.default_scene().or_else(|| gltf.document.scenes().next()).ok_or_else(|| anyhow!("GLB has no scene"))?;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut body_points = Vec::new();
    let mut body_triangles = Vec::new();
    // (gpu vertex base, vertex count, body-points base) per body primitive,
    // used to backfill skin attributes after the weights are solved.
    let mut body_ranges: Vec<(u32, usize, usize)> = Vec::new();
    let mut parts: Vec<MeshPart> = Vec::new();
    let mut registry = ComponentRegistry::default();
    let body = select_body(&scene)?;
    for node in scene.nodes() {
        append_node(node, body, Mat4::IDENTITY, blob, &mut vertices, &mut indices, &mut body_points, &mut body_triangles, &mut body_ranges, &mut parts, &mut registry)?;
    }
    if vertices.is_empty() || indices.is_empty() { return Err(anyhow!("GLB contains no triangle geometry")); }
    // Build the component inventory from the registry. Index 0 is background.
    let mut components = vec![Component { name: String::new() }];
    for name in &registry.names {
        components.push(Component { name: name.clone() });
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for vertex in &vertices {
        let p = Vec3::from_array(vertex.position);
        min = min.min(p);
        max = max.max(p);
    }
    let center = (min + max) * 0.5;
    let radius = (max - min).length() * 0.5;
    // Body height in the SHA Z-up frame, computed exactly like the landmark
    // generator so draft bones and candidates share one scale reference.
    let mut body_min = Vec3::splat(f32::INFINITY);
    let mut body_max = Vec3::splat(f32::NEG_INFINITY);
    for point in &body_points {
        body_min = body_min.min(*point);
        body_max = body_max.max(*point);
    }
    let height = (body_max.z - body_min.z).max(1e-5);
    anyhow::ensure!(height.is_finite() && height > 1e-5 && !body_triangles.is_empty(), "主体高度无效或缺少三角面");
    let mut landmarks = propose_t_pose_landmarks(&body_points);
    let signature = crate::hand_bones::vertex_signature(&body_points);
    // P2-7：手部 21 点来自 GLB 旁的 sidecar（`--bake-hands` 烘焙）。缺失/过期
    // 就不加指骨——宁可少 30 根骨，也不拿估算坐标冒充实测关节。
    let (mut hands, hand_note) = crate::hand_bones::load_sidecar(path, signature);
    if let Some(set) = &mut hands {
        for hand in [&mut set.left, &mut set.right].into_iter().flatten() {
            hand_fit::center_joints(hand, &body_points, &body_triangles);
        }
    }
    hand_markers::restore(path, signature, &mut landmarks, &mut hands)?;
    let skeleton = Arc::new(
        generate_draft_skeleton(&landmarks, height, hands.as_ref())
            .map_err(anyhow::Error::msg)?,
    );
    // P1-2: simplified auto weights for the body mesh only. The solver is
    // behind `WeightSolver` so a diffusion solver can replace it later
    // without touching this call site.
    let body_mesh = Arc::new(BodyMesh { positions: body_points, triangles: body_triangles });
    // P2-0/P2-1: 部件分类要在解权重之前完成——面部权重规则要用牙齿几何来
    // 划分上下唇，绑定表也要用同一份分类结果。
    let part_geometry: Vec<PartGeometry> = parts
        .iter()
        .map(|part| {
            PartGeometry::from_scene_bounds(
                part.node.clone(),
                part.primitive,
                part.index_count / 3,
                part.min,
                part.max,
            )
        })
        .collect();
    let body_part = parts.iter().find(|part| part.is_body).context("主体缺少三角面")?;
    let classifications = crate::face::parts::classify_body(&part_geometry, &body_part.node);
    // 头壳（焊接后）：面部骨与口裂曲线都在它上面推导，只算一次。
    let shell = head_shell(&parts, &vertices, &indices);
    // P2-1: 口裂分区靠实测的两条唇缘曲线；拿不到就退回下牙顶面的高度阈值。
    let mouth_sheet = lower_teeth_geometry(&part_geometry, &classifications).and_then(|lower| {
        let shell = shell.as_ref()?;
        let window = LipWindow::from_lower_teeth(lower.min, lower.max);
        // 下牙包围盒中心 = 下颌侧参考点：唇缘定向靠它保证负侧恒为下颌侧。
        let jaw_reference = (lower.min + lower.max) * 0.5;
        let front_limit = face_front_limit(lower.min.y, lower.max.y);
        MouthSheet::build(
            &shell.mesh,
            &window,
            lower.min.x,
            lower.max.x,
            jaw_reference,
            front_limit,
        )
    });
    // P2-6: 眉骨要进权重调色板，所以面部骨必须在通用求解器之前补进骨架；
    // 否则 `brow_l/r` 不在 palette 里，眉周权重带无从写起。
    let mut skeleton = skeleton.as_ref().clone();
    let brow_meshes = brow_meshes(&parts, &vertices, &classifications);
    let (facial_specs, lid_bands) =
        derive_face_bones(shell.as_ref().map(|shell| &shell.mesh), &part_geometry, &classifications, &brow_meshes);
    let facial_bones = facial_specs.clone();
    crate::skeleton::append_facial_bones(&mut skeleton, &facial_specs);
    // C3: 眼球骨原先落在 landmark 估的点（`center_x ± width*0.036`），绕它转
    // 等于让眼珠在眼窝里打滑。这里把它挪到眼球部件包围盒中心——和上睑骨用的
    // 是同一个球心，眨眼与转眼才绕同一根轴。
    let eye_pivots = relocate_eye_pivots(&mut skeleton, &part_geometry, &classifications);
    let skeleton = Arc::new(skeleton);
    let solver = NearestSegmentSolver::default();
    let mut solved_weights = solver
        .solve(&body_mesh, &skeleton)
        .map_err(anyhow::Error::msg)?;
    // P1-2 修正：通用求解器把下颌当成一条穿过颅骨的线段——后脑勺、耳后、颈后、
    // 上胸口都被它抢走（实测头壳 59% 的顶点被下颌主导）。闸门先把下颌的势力
    // 范围收回到下颌骨自己的地盘，再让面部规则接管口裂分区。
    apply_jaw_region_gate(&mut solved_weights, &body_mesh, &skeleton, mouth_sheet.as_ref());
    // P2-1: 面部权重规则要在通用求解器之后覆盖——求解器不知道上唇该锁 head。
    apply_face_weight_rules(
        &mut solved_weights,
        &body_mesh,
        &part_geometry,
        &classifications,
        &body_ranges,
        mouth_sheet.as_ref(),
        shell.as_ref().map(|shell| shell.raw_to_welded.as_slice()),
    );
    // P2-6: 眉骨现在是 deform 骨，通用求解器会把权重撒到整张脸；先清掉，
    // 再只在眉线附近的头壳上按规则回填衰减带。
    apply_brow_weight_rules(&mut solved_weights, &body_mesh, &facial_specs, &body_ranges);
    // P2-7：指管分区必须在求解器之后——平滑会把邻指权重抹过来。
    let hand_rebuilt = apply_hand_weight_rules(&mut solved_weights, &body_mesh, &skeleton);
    let weights = Arc::new(solved_weights);
    // P1-3: backfill skin attributes on the body vertices. Non-body meshes
    // keep their root binding so un-bound parts stay at their bind pose.
    anyhow::ensure!(
        skeleton
            .bones
            .first()
            .is_some_and(|bone| bone.name == BoneName::Root.as_str()),
        "skeleton does not start with the root bone"
    );
    let rig_bind = RigBind::build(&skeleton);
    let palette_to_bone = crate::pose::palette_to_bone_indices(&rig_bind, &weights);
    // P2-0: classify the non-body parts and bind the confirmed ones rigidly.
    // A part whose classification is not confirmed keeps the previous root
    // binding: the baseline requires the user to confirm a category whose
    // confidence is insufficient, so guessing here would be wrong.
    // P2-2: derive the four SHA 1.1 face bones from the mesh itself, then
    // append them to the draft rig so the brow / lash parts can be bound to
    // them. The derivation runs before bone assignment because it needs the
    // part geometry, and bone assignment needs the finished skeleton.
    let mut classifications = classifications;
    crate::face::assign_bones(&mut classifications, &part_geometry, &skeleton);
    let bone_index_by_name: HashMap<&str, usize> = skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.as_str(), index))
        .collect();
    // 睫毛不能整块挂一根骨：同一片睫毛网格里既有上睫也有下睫，上睫要跟
    // 上睑骨走、下睫要留在头上。所以睫毛按**顶点**分配：高于睑缘的顶点
    // 归睑骨，其余归 head。
    let mut lash_splits: Vec<(String, usize, f32, f32)> = Vec::new();
    for (index, entry) in classifications.iter().enumerate() {
        if !entry.confirmed {
            continue;
        }
        let Some(bone_name) = entry.bone.as_deref() else { continue };
        let Some(&bone_index) = bone_index_by_name.get(bone_name) else { continue };
        let Some(part) = parts
            .iter()
            .find(|part| part.node == entry.node && part.primitive == entry.primitive)
        else {
            continue;
        };
        if entry.kind == PartKind::Lash {
            // 睑缘高度取**孔环自身 z 的中位数**：上睑弧与下睑弧的分界。
            // 不能用上睑骨的高度——铰链轴过眼球球心，比孔缘中心高。
            let lid_name = if part_geometry[index].center().x > 0.0 {
                BoneName::LidUpperL.as_str()
            } else {
                BoneName::LidUpperR.as_str()
            };
            let lid_z = lid_bands
                .iter()
                .find(|band| band.bone.as_str() == lid_name)
                .map(|band| band.median_z)
                .or_else(|| skeleton.bone(lid_name).map(|bone| bone.head.z));
            let Some(lid_z) = lid_z else { continue };
            lash_splits.push((
                entry.node.clone(),
                part.primitive,
                lid_z,
                part_geometry[index].center().x,
            ));
            continue;
        }
        if entry.kind == PartKind::Tongue {
            // A3：舌头软权重带。舌根 100% 随 jaw，向舌尖衰减到 60% jaw + 40%
            // head，让舌头在张嘴时根部跟随下颌、尖部略滞后，而不是整块刚性翻转。
            if let Some(&head_index) = bone_index_by_name.get(BoneName::Head.as_str()) {
                let span_z = (part.max.z - part.min.z).max(1e-6);
                for offset in 0..part.vertex_count {
                    let vertex = &mut vertices[part.vertex_start + offset];
                    // GLB 是 Y-up：+Z 朝前。舌根在口腔后方（z 小），舌尖朝前（z 大）。
                    let t = ((vertex.position[2] - part.min.z) / span_z).clamp(0.0, 1.0);
                    let jaw_w = 1.0 - 0.4 * t;
                    vertex.joints = [bone_index as u32, head_index as u32, 0, 0];
                    vertex.weights = [jaw_w, 1.0 - jaw_w, 0.0, 0.0];
                }
            }
            continue;
        }
        for offset in 0..part.vertex_count {
            let vertex = &mut vertices[part.vertex_start + offset];
            vertex.joints = [bone_index as u32; 4];
            vertex.weights = [1.0, 0.0, 0.0, 0.0];
        }
    }
    // 睫毛逐顶点绑定：上睫跟睑骨，下睫跟头。
    for (node, primitive, lid_z, center_x) in &lash_splits {
        let Some(part) = parts
            .iter()
            .find(|part| &part.node == node && part.primitive == *primitive)
        else {
            continue;
        };
        let lid_name = if *center_x > 0.0 {
            BoneName::LidUpperL.as_str()
        } else {
            BoneName::LidUpperR.as_str()
        };
        let Some(&lid_index) = bone_index_by_name.get(lid_name) else { continue };
        let Some(&head_index) = bone_index_by_name.get(BoneName::Head.as_str()) else { continue };
        for offset in 0..part.vertex_count {
            let vertex = &mut vertices[part.vertex_start + offset];
            let sha = glb_point_to_sha(Vec3::from_array(vertex.position));
            // B3：睑缘附近做 lid↔head 渐变，不再按 median_z 一刀切。
            let lid_w = smoothstep(*lid_z - LASH_BLEND, *lid_z + LASH_BLEND, sha.z);
            if lid_w <= 1e-4 {
                vertex.joints = [head_index as u32; 4];
                vertex.weights = [1.0, 0.0, 0.0, 0.0];
            } else if lid_w >= 1.0 - 1e-4 {
                vertex.joints = [lid_index as u32; 4];
                vertex.weights = [1.0, 0.0, 0.0, 0.0];
            } else {
                vertex.joints = [lid_index as u32, head_index as u32, 0, 0];
                vertex.weights = [lid_w, 1.0 - lid_w, 0.0, 0.0];
            }
        }
    }
    for (base, count, body_base) in &body_ranges {
        for offset in 0..*count {
            let influences = &weights.per_vertex[body_base + offset];
            let vertex = &mut vertices[*base as usize + offset];
            for (slot, influence) in influences.iter().enumerate() {
                vertex.joints[slot] = palette_to_bone[influence.bone as usize] as u32;
                vertex.weights[slot] = influence.weight;
            }
        }
    }
    // P2-2 修正：上睑权重带。睑皮不是独立网格，它就在头壳里——眨眼靠的是
    // 头壳顶点的权重带上睑骨，而不是靠刚性挂接的睫毛。
    if let Some((base, count, body_base)) = body_ranges.first().copied() {
        for band in &lid_bands {
            let Some(&lid_index) = bone_index_by_name.get(band.bone.as_str()) else { continue };
            for offset in 0..count {
                let Some(point) = body_mesh.positions.get(body_base + offset).copied() else { break };
                let weight = band.weight(point);
                if weight <= 1e-4 {
                    continue;
                }
                let vertex = &mut vertices[base as usize + offset];
                let mut merged: Vec<(u32, f32)> = Vec::with_capacity(5);
                for slot in 0..4 {
                    if vertex.weights[slot] > 0.0 {
                        merged.push((vertex.joints[slot], vertex.weights[slot] * (1.0 - weight)));
                    }
                }
                merged.push((lid_index as u32, weight));
                merged.sort_by(|a, b| b.1.total_cmp(&a.1));
                merged.truncate(4);
                let sum: f32 = merged.iter().map(|entry| entry.1).sum();
                if sum <= 0.0 {
                    continue;
                }
                for slot in 0..4 {
                    match merged.get(slot) {
                        Some((bone, value)) => {
                            vertex.joints[slot] = *bone;
                            vertex.weights[slot] = *value / sum;
                        }
                        None => {
                            vertex.joints[slot] = 0;
                            vertex.weights[slot] = 0.0;
                        }
                    }
                }
            }
        }
    }
    // B2：下睑带。下睑皮肤给上睑骨（铰链骨）**正**权重——眼睑开合绕同一根
    // 过眼球球心的横轴，下睑在轴下方，跟着铰链骨转就自然上抬（反向运动是
    // 旋转自带的，不是负权重给的）。峰值在下睑缘，向下衰减，内外眦 taper 到 0。
    if let Some((base, count, body_base)) = body_ranges.first().copied() {
        for band in &lid_bands {
            let Some(&lid_index) = bone_index_by_name.get(band.bone.as_str()) else { continue };
            for offset in 0..count {
                let Some(point) = body_mesh.positions.get(body_base + offset).copied() else { break };
                let weight = band.lower_weight(point);
                if weight <= 1e-4 {
                    continue;
                }
                let vertex = &mut vertices[base as usize + offset];
                let mut merged: Vec<(u32, f32)> = Vec::with_capacity(5);
                for slot in 0..4 {
                    if vertex.weights[slot] > 0.0 {
                        merged.push((vertex.joints[slot], vertex.weights[slot] * (1.0 - weight)));
                    }
                }
                merged.push((lid_index as u32, weight));
                merged.sort_by(|a, b| b.1.total_cmp(&a.1));
                merged.truncate(4);
                let sum: f32 = merged.iter().map(|entry| entry.1).sum();
                if sum <= 0.0 {
                    continue;
                }
                for slot in 0..4 {
                    match merged.get(slot) {
                        Some((bone, value)) => {
                            vertex.joints[slot] = *bone;
                            vertex.weights[slot] = *value / sum;
                        }
                        None => {
                            vertex.joints[slot] = 0;
                            vertex.weights[slot] = 0.0;
                        }
                    }
                }
            }
        }
    }
    let head_shell = body_ranges
        .first()
        .copied()
        .map(|(gpu_base, count, body_base)| ShellRange {
            gpu_base: gpu_base as usize,
            count,
            body_base,
        });
    Ok(LoadedCharacter {
        vertices, indices, components, landmarks, skeleton, body_mesh, weights, center,
        radius: radius.max(0.01), parts, classifications, facial_bones, eye_pivots, lid_bands,
        head_shell, mouth_sheet,
        hands, hand_note, hand_rebuilt,
    })
}

/// 重新取出**焊接后**的头壳（S3 FaceIt 权重要在焊接网格上求解）。
///
/// 原始头壳按 UV/法线拆成 426 个碎片，邻接关系是断的；焊接后才是真正的拓扑。
/// 同一份 `head_shell` 在 `load_glb` 里已经算过一次，这里只是把它再暴露出来，
/// 不重新实现焊接规则。
pub fn welded_head_shell(loaded: &LoadedCharacter) -> Option<WeldedShell> {
    head_shell(&loaded.parts, &loaded.vertices, &loaded.indices)
}

/// 头壳在 GPU 顶点缓冲里的落点，以及 原始顶点 → 焊接顶点 的映射。
///
/// S5 形态键要把「焊接索引 delta」展开成「GPU 索引 delta」，需要同时拿到这两
/// 项。头壳 primitive 的挑选规则只有 `head_shell` 一处实现，这里直接复用它，
/// 不在渲染器里另写一份「哪个 primitive 是头壳」。
pub fn head_shell_morph_map(loaded: &LoadedCharacter) -> Option<(usize, Vec<u32>)> {
    let part = head_shell_part(&loaded.parts)?;
    let shell = head_shell(&loaded.parts, &loaded.vertices, &loaded.indices)?;
    Some((part.vertex_start, shell.raw_to_welded))
}

/// 面部前方阈值（y）：面部规则只作用在 `y < front_limit` 的区域。
///
/// 由下牙部件的进深范围定标；模型没有下牙时返回 `None`（规则整体跳过）。
pub fn face_front_limit_y(loaded: &LoadedCharacter) -> Option<f32> {
    let part_geometry: Vec<PartGeometry> = loaded
        .parts
        .iter()
        .map(|part| {
            PartGeometry::from_scene_bounds(
                part.node.clone(),
                part.primitive,
                part.index_count / 3,
                part.min,
                part.max,
            )
        })
        .collect();
    lower_teeth_geometry(&part_geometry, &loaded.classifications)
        .map(|lower| face_front_limit(lower.min.y, lower.max.y))
}

/// 把 `eye_l/r` 的骨头从 landmark 估算点挪到眼球部件包围盒中心（C3）。
///
/// 眼球骨是控制骨、不进权重调色板，所以改骨头位置不会影响通用求解器给头壳
/// 撒出来的权重；它只决定"绕哪儿转"。两眼各自校正，报告按骨名稳定排序。
fn relocate_eye_pivots(
    skeleton: &mut DraftSkeleton,
    parts: &[PartGeometry],
    classifications: &[PartClassification],
) -> Vec<crate::face_bones::EyePivot> {
    let mut out = Vec::new();
    for (part, class) in parts.iter().zip(classifications.iter()) {
        if class.kind != PartKind::Eyeball {
            continue;
        }
        let center = part.center();
        let name = if center.x > 0.0 { BoneName::EyeL } else { BoneName::EyeR };
        let Some(before) = skeleton
            .bones
            .iter()
            .find(|bone| bone.name == name.as_str())
            .map(|bone| bone.head)
        else {
            continue;
        };
        let Some(offset) = crate::skeleton::relocate_bone_head(skeleton, name, center) else {
            continue;
        };
        out.push(crate::face_bones::EyePivot { bone: name, before, center, offset });
    }
    out.sort_by(|a, b| a.bone.as_str().cmp(b.bone.as_str()));
    out
}

/// 提取每个眉部件的 SHA 空间顶点，供眉骨拟合眉弓弧线。
///
/// 顺序与 `derive_face_bones` 收集的 brow bounds 一致（都按分类遍历）。
fn brow_meshes(
    parts: &[MeshPart],
    vertices: &[Vertex],
    classifications: &[PartClassification],
) -> Vec<Vec<Vec3>> {
    let mut out = Vec::new();
    for entry in classifications {
        if entry.kind != PartKind::Brow {
            continue;
        }
        let points = parts
            .iter()
            .find(|part| part.node == entry.node && part.primitive == entry.primitive)
            .map(|part| {
                (0..part.vertex_count)
                    .filter_map(|offset| vertices.get(part.vertex_start + offset))
                    .map(|vertex| glb_point_to_sha(Vec3::from_array(vertex.position)))
                    .collect::<Vec<Vec3>>()
            })
            .unwrap_or_default();
        out.push(points);
    }
    out
}

fn select_body(scene: &gltf::Scene<'_>) -> Result<usize> {
    let mut stack: Vec<_> = scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    let mut candidates = Vec::new();
    while let Some((node, parent)) = stack.pop() {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|child| (child, world)));
        let Some(mesh) = node.mesh() else { continue };
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for primitive in mesh.primitives().filter(|p| p.mode() == gltf::mesh::Mode::Triangles) {
            let bounds = primitive.bounding_box();
            for x in [bounds.min[0], bounds.max[0]] { for y in [bounds.min[1], bounds.max[1]] { for z in [bounds.min[2], bounds.max[2]] {
                let height = world.transform_point3(Vec3::new(x, y, z)).y;
                low = low.min(height);
                high = high.max(height);
            }}}
        }
        if high > low { candidates.push((node.index(), node.name().unwrap_or_default(), high - low)); }
    }
    if let Some(index) = crate::runtime::BODY_NODE_INDEX.get() {
        anyhow::ensure!(candidates.iter().any(|c| c.0 == *index), "指定节点 {index} 不含有效主体网格。候选: {:?}", candidates);
        return Ok(*index);
    }
    candidates.sort_by(|a,b| b.2.total_cmp(&a.2));
    let max = candidates.first().ok_or_else(|| anyhow!("场景缺少有高度的三角网格"))?.2;
    let named: Vec<_> = candidates.iter().filter(|(_,name,height)| *height >= 0.7 * max && (*name == BODY_NODE_NAME || ["body", "bodymesh", "human", "身体"].iter().any(|key| name.eq_ignore_ascii_case(key)))).collect();
    if named.len() == 1 { return Ok(named[0].0); }
    anyhow::ensure!(candidates.get(1).is_none_or(|next| next.2 < 0.85 * max), "主体候选高度接近，请用 --body-node 指定节点编号（当前仅命令行支持）。候选: {:?}", candidates);
    Ok(candidates[0].0)
}

fn append_node(node: gltf::Node<'_>, body: usize, parent: Mat4, blob: &[u8], vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, body_points: &mut Vec<Vec3>, body_triangles: &mut Vec<[u32; 3]>, body_ranges: &mut Vec<(u32, usize, usize)>, parts: &mut Vec<MeshPart>, registry: &mut ComponentRegistry) -> Result<()> {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let transform = parent * local;
    let fallback = format!("node_{}", node.index());
    let node_name = node.name().unwrap_or(&fallback);
    let is_body_mesh = node.index() == body;
    if let Some(mesh) = node.mesh() {
        // Components are node-level: every primitive of this node shares one id.
        let component_id = registry.id_for(node_name);
        for (primitive_index, primitive) in mesh.primitives().enumerate() {
            if primitive.mode() != gltf::mesh::Mode::Triangles { continue; }
            let reader = primitive.reader(|buffer| if buffer.index() == 0 { Some(blob) } else { None });
            let positions = reader.read_positions().ok_or_else(|| anyhow!("primitive is missing vertex positions"))?.collect::<Vec<_>>();
            let normals = reader.read_normals().map(|items| items.collect::<Vec<_>>());
            let colors = reader.read_colors(0).map(|items| items.into_rgba_f32().collect::<Vec<_>>());
            let uvs = reader.read_tex_coords(0).map(|items| items.into_f32().collect::<Vec<_>>());
            let pbr = primitive.material().pbr_metallic_roughness();
            let factor = pbr.base_color_factor();
            // glTF 的基色是 `baseColorFactor × COLOR_0`。带贴图的图元用
            // `baseColorFactor` 当 tint（本资产的 COLOR_0 是导出器写的非外观
            // 数据）；不带贴图的图元必须**乘**上 COLOR_0，而不是拿它顶替
            // 基色——睫毛材质的颜色全在 factor 里（深棕 0.22/0.13/0.12），
            // COLOR_0 却是全白占位，直接用就会渲染成白色睫毛。
            let (tex_layer, material) = match pbr.base_color_texture() {
                Some(info) => (info.texture().source().index() as u32, factor),
                None => (NO_TEXTURE_LAYER, factor),
            };
            let base = vertices.len() as u32;
            let body_base = body_points.len();
            let index_start = indices.len();
            let mut part_min = Vec3::splat(f32::INFINITY);
            let mut part_max = Vec3::splat(f32::NEG_INFINITY);
            let normal_matrix = transform.inverse().transpose();
            for (i, position) in positions.iter().enumerate() {
                let p = transform.transform_point3(Vec3::from_array(*position));
                part_min = part_min.min(p);
                part_max = part_max.max(p);
                if is_body_mesh {
                    // GLB is Y-up; convert the selected body mesh back to SHA's Z-up frame.
                    body_points.push(Vec3::new(p.x, -p.z, p.y));
                }
                let n = normals.as_ref().and_then(|values| values.get(i)).copied().map(Vec3::from_array).unwrap_or(Vec3::Y);
                let n = normal_matrix.transform_vector3(n).normalize_or_zero();
                // Root-bound placeholder; body vertices are backfilled with
                // real weights after the solver runs.
                let mut vertex = Vertex::bound_to_root(0);
                vertex.position = p.to_array();
                vertex.normal = n.to_array();
                // Textured primitives tint via baseColorFactor and ignore COLOR_0
                // (this GLB's COLOR_0 is non-appearance data). Untextured ones
                // follow glTF: baseColorFactor × COLOR_0 — the lashes are defined
                // entirely by the factor, their COLOR_0 is plain white.
                vertex.color = if tex_layer == NO_TEXTURE_LAYER {
                    let vertex_color = colors
                        .as_ref()
                        .and_then(|values| values.get(i))
                        .copied()
                        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                    [
                        material[0] * vertex_color[0],
                        material[1] * vertex_color[1],
                        material[2] * vertex_color[2],
                        material[3] * vertex_color[3],
                    ]
                } else {
                    material
                };
                vertex.uv = uvs.as_ref().and_then(|values| values.get(i)).copied().unwrap_or([0.0, 0.0]);
                vertex.tex_layer = tex_layer;
                vertex.part_id = component_id;
                vertices.push(vertex);
            }
            if is_body_mesh {
                body_ranges.push((base, positions.len(), body_base));
            }
            if let Some(source_indices) = reader.read_indices() {
                let source: Vec<u32> = source_indices.into_u32().collect();
                indices.extend(source.iter().map(|&i| base + i));
                if is_body_mesh {
                    for triangle in source.chunks_exact(3) {
                        body_triangles.push([body_base as u32 + triangle[0], body_base as u32 + triangle[1], body_base as u32 + triangle[2]]);
                    }
                }
            } else {
                let count = positions.len() as u32;
                indices.extend((0..count).map(|i| base + i));
                if is_body_mesh {
                    for start in (0..count).step_by(3) {
                        if start + 2 < count {
                            body_triangles.push([body_base as u32 + start, body_base as u32 + start + 1, body_base as u32 + start + 2]);
                        }
                    }
                }
            }
            parts.push(MeshPart {
                source_node: node.index(),
                is_body: is_body_mesh,
                node: node_name.to_string(),
                primitive: primitive_index,
                index_start,
                index_count: indices.len() - index_start,
                vertex_start: base as usize,
                vertex_count: positions.len(),
                min: part_min,
                max: part_max,
            });
        }
    }
    for child in node.children() { append_node(child, body, transform, blob, vertices, indices, body_points, body_triangles, body_ranges, parts, registry)?; }
    Ok(())
}

#[cfg(test)]
mod annotation_sidecar_tests {
    use super::*;
    use crate::annotation::{AnnotationPoint, AnnotationSet, AnnotationSide};

    fn body_point(name: &str, position: Vec3, auto: Vec3, edited: bool) -> AnnotationPoint {
        AnnotationPoint {
            set: AnnotationSet::Body,
            key: crate::annotation::body_key(name),
            index: 0,
            name: name.to_string(),
            side: AnnotationSide::Mid,
            derived: false,
            region: None,
            position,
            auto_position: auto,
            edited,
            confidence: 0.45,
            confirmed: edited,
            valid: true,
        }
    }

    fn candidate(id: &'static str) -> LandmarkCandidate {
        LandmarkCandidate {
            id,
            position: Vec3::ZERO,
            auto_position: Vec3::ZERO,
            edited: false,
            confidence: 0.45,
            confirmed: false,
        }
    }

    #[test]
    fn body_sidecar_roundtrip_keeps_auto_and_edited() {
        let dir = std::env::temp_dir().join(format!("model-core-body-annot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let glb = dir.join("sample.glb");
        let points = vec![
            body_point("root", Vec3::new(0.1, 0.2, 0.3), Vec3::new(0.0, 0.2, 0.3), true),
            body_point("pelvis", Vec3::new(0.0, 0.1, 0.5), Vec3::new(0.0, 0.1, 0.5), false),
        ];
        let signature = "0123456789abcdef";
        write_body_annotations(&glb, signature, &points).unwrap();
        let path = glb.with_extension("body-landmarks.json");
        let saved: BodyAnnotation = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved.vertex_signature, signature);
        assert_eq!(saved.points.len(), 2);
        assert!(saved.points[0].edited);
        assert_eq!(saved.points[0].source, "manual");
        assert_eq!(saved.points[0].auto_position, Some([0.0, 0.2, 0.3]));
        assert!(!saved.points[1].edited);
        assert_eq!(saved.points[1].source, "geometry_t_pose");
        // Second write keeps a .bak of the previous sidecar.
        let backup = path.with_extension("json.bak");
        assert!(!backup.try_exists().unwrap());
        write_body_annotations(&glb, signature, &points).unwrap();
        assert!(backup.try_exists().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_body_sidecar_uses_position_as_auto_and_restores_edits() {
        let dir = std::env::temp_dir().join(format!("model-core-body-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let glb = dir.join("legacy.glb");
        let signature = 0x1234_u64;
        let legacy = format!(
            r#"{{"version":1,"vertex_signature":"{:016x}","points":[{{"id":"root","sha_position":[0.25,0.5,0.75],"confidence":0.45,"confirmed":false,"source":"geometry_t_pose"}}]}}"#,
            signature
        );
        std::fs::write(glb.with_extension("body-landmarks.json"), legacy).unwrap();
        let mut landmarks = vec![candidate("root"), candidate("index_2_r")];
        restore_body_landmarks(&glb, signature, &mut landmarks).unwrap();
        assert_eq!(landmarks[0].position, Vec3::new(0.25, 0.5, 0.75));
        assert_eq!(landmarks[0].auto_position, landmarks[0].position);
        assert!(!landmarks[0].edited);
        // Saved manual edit restores both the edited position and the auto base.
        let edited = vec![body_point(
            "root",
            Vec3::new(0.3, 0.5, 0.75),
            Vec3::new(0.25, 0.5, 0.75),
            true,
        )];
        write_body_annotations(&glb, &format!("{signature:016x}"), &edited).unwrap();
        let mut restored = vec![candidate("root")];
        restore_body_landmarks(&glb, signature, &mut restored).unwrap();
        assert_eq!(restored[0].position, Vec3::new(0.3, 0.5, 0.75));
        assert_eq!(restored[0].auto_position, Vec3::new(0.25, 0.5, 0.75));
        assert!(restored[0].edited);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
