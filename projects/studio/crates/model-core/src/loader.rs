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
use crate::face_bones::{
    FacialBoneSpec, LidBand, ShaBounds, ShellMesh, derive_facial_bones, glb_bounds_to_sha,
    glb_point_to_sha,
};
#[allow(unused_imports)]
use crate::face_shell::{LipWindow, MouthSheet, WeldedShell, smoothstep, weld};
use crate::landmarks::{LandmarkCandidate, propose_t_pose_landmarks};
use crate::pose::RigBind;
use crate::skeleton::{DraftSkeleton, generate_draft_skeleton};
use crate::skinning::{BodyMesh, JawRegion, NearestSegmentSolver, SkinWeights, WeightSolver};

/// Preferred side length every decoded base-color texture is resized to
/// before being stacked into the `texture_2d_array`. 4096 with Triangle keeps
/// the face and skin detail of 4K sources that 2048 blurred away, at 4x the
/// GPU memory and a longer cold start.
///
/// This is the *preferred* size; the size actually used is
/// `runtime::texture_size()`, which the renderer fits to the device's
/// `max_texture_dimension_2d`.
/// GPU-side mipmaps (generated in the backend) keep minification clean.
pub const TEXTURE_SIZE: u32 = 4096;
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
    /// Stable component id (derived from the GLB node index). 0 is reserved for
    /// background; the renderer writes this to the part-id attachment so a
    /// screen click can identify which component was hit.
    pub part_id: u32,
    /// OPAQUE = -2, BLEND = -1, MASK = nonnegative glTF threshold.
    pub alpha_cutoff: f32,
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
            alpha_cutoff: -2.0,
        }
    }
}

mod binding;
mod binding_cache;
pub mod expression_preview;
pub mod face_regions;
mod dental;
/// 口腔部件（上下牙、舌头）的几何提取。
pub mod mouth;
mod original;
pub(crate) use original::rigid_head_sources;
pub mod painted;
mod regions;
mod smplx;
/// 下牙部件的几何（口裂定标靠它）。
mod weights;
pub use binding::{BindingMode, configure_binding, load_glb_with_binding};
use binding_cache::{BindingInputs, Strategy};
pub use mouth::{MouthKind, MouthPart, mouth_parts};
pub use regions::{BodyRegion, BodyRegionMap, CoarseRegions, HandRegion};
mod hand_fit;
mod hand_markers;
#[cfg(test)]
mod hand_tests;
#[cfg(test)]
mod jaw_tests;
#[cfg(test)]
mod part_rules_tests;
#[cfg(test)]
mod part_sidecar_tests;

use weights::{
    apply_brow_weight_rules, apply_face_weight_rules, apply_hand_weight_rules,
    apply_jaw_region_gate, derive_face_bones, face_front_limit, head_region_floor, head_shell,
    head_shell_part, lower_teeth_geometry,
};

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
    /// Node label; duplicate names include the GLB node index.
    pub name: String,
}

/// Keep the existing name/primitive sidecar keys for unambiguous names. For
/// collisions, reserve every original label before assigning node-qualified keys.
#[derive(Default)]
struct ComponentRegistry {
    ids: HashMap<usize, u32>,
    names: Vec<String>,
    reserved: HashMap<String, usize>,
}

impl ComponentRegistry {
    fn reserve(&mut self, name: &str) {
        *self.reserved.entry(name.to_owned()).or_default() += 1;
    }

    fn id_for(&mut self, node: usize, name: &str) -> u32 {
        if let Some(&id) = self.ids.get(&node) {
            return id;
        }
        let mut label = name.to_string();
        if self.reserved.get(name).is_some_and(|n| *n > 1) {
            label = format!("{name} [#{node}]");
            while self.reserved.contains_key(&label) {
                label.push('′');
            }
            self.reserved.insert(label.clone(), 1);
        }
        let id = self.names.len() as u32 + 1;
        self.names.push(label);
        self.ids.insert(node, id);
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

/// Complete normalized rows for extra influences or DQ-sensitive membership order.
/// Body keys are concatenated body indices. Auto attachments use body vertex count
/// plus GPU vertex index. Joint IDs follow the runtime skeleton.
pub type FullSkin = std::collections::BTreeMap<usize, Vec<(usize, f32)>>;

/// Everything extracted from the GLB in one deterministic load pass.
#[derive(Clone)]
pub struct LoadedCharacter {
    pub full_skin: FullSkin,
    pub face_options: FaceOptions,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Display inventory indexed by component id (index 0 is the empty
    /// background slot). Consumed by picking and the floating label.
    pub components: Vec<Component>,
    pub landmarks: Vec<LandmarkCandidate>,
    pub skeleton: Arc<DraftSkeleton>,
    pub body_mesh: Arc<BodyMesh>,
    pub weights: Arc<SkinWeights>,
    /// Imported skin stays untouched and has no inferred ownership map.
    pub regions: Option<Arc<BodyRegionMap>>,
    /// Display-only labels are also available for unmodified imported skins.
    pub display_regions: Arc<BodyRegionMap>,
    pub coarse_regions: Arc<CoarseRegions>,
    pub center: Vec3,
    pub radius: f32,
    /// Every primitive of the file, in load order.
    pub parts: Vec<MeshPart>,
    /// P2-0 part classification and rigid-binding decisions.
    pub classifications: Vec<PartClassification>,
    /// 部件几何签名：写/读 `<stem>.part-classification.json` 时要带上它，
    /// 部件增删或尺寸变了，旧的人工确认就整份作废。
    pub part_signature: String,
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

mod textures;
pub use textures::{base_color_layers, base_color_layers_until, cached_layers, load_textures};

mod annotations_io;
pub use annotations_io::*;

/// How many skins (armatures) the GLB carries.
///
/// The Studio binds a character itself, so a model that already has a rig is
/// reported rather than silently re-bound.
pub fn glb_skin_count(path: &Path) -> Result<usize> {
    let gltf =
        gltf::Gltf::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    Ok(gltf.document.skins().len())
}

mod classification;
pub use classification::*;

pub fn load_glb(path: &Path) -> Result<LoadedCharacter> {
    load_glb_with_binding(path, binding::startup())
}

/// Experimental solvers share the local rules and vertex assembly, but never
/// read or publish the default solver's persistent cache.
pub fn load_glb_with_solver(path: &Path, solver: &dyn WeightSolver) -> Result<LoadedCharacter> {
    read_character(path, Strategy::Custom(solver)).map(|(loaded, _)| loaded)
}

/// Keep the original binary chunk alive for rendering; CPU-only callers drop it immediately.
pub fn load_glb_with_images(path: &Path) -> Result<(LoadedCharacter, gltf::Gltf, Vec<u32>)> {
    let (mut loaded, file) = read_character(path, Strategy::Selected(binding::startup()))?;
    let images = textures::compact(&mut loaded.vertices);
    Ok((loaded, file, images))
}

/// Explicit body reload keeps the selected solver and refreshes adaptive weights.
pub fn rebuild_body_binding(path: &Path) -> Result<LoadedCharacter> {
    let (mut loaded, _) = read_character(path, Strategy::Rebuild(binding::startup()))?;
    textures::compact(&mut loaded.vertices);
    Ok(loaded)
}

/// Wall time inside the real loader, excluding file I/O and skeleton construction.
#[derive(Default)]
pub struct WeightTiming {
    pub solve: std::time::Duration,
    pub local_rules: std::time::Duration,
}

pub fn load_glb_profiled(path: &Path) -> Result<(LoadedCharacter, WeightTiming)> {
    let mut timing = WeightTiming::default();
    let (character, _) = read_character(path, Strategy::Profile(&mut timing))?;
    Ok((character, timing))
}

pub mod partition;

struct SceneInput {
    gltf: gltf::Gltf,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    parts: Vec<MeshPart>,
    components: Vec<Component>,
    body_points: Vec<Vec3>,
    body_triangles: Vec<[u32; 3]>,
    body_ranges: Vec<(u32, usize, usize)>,
}

fn read_scene(path: &Path, automatic: bool) -> Result<SceneInput> {
    // 先选定工程：后续侧车与缓存都按工作目录解析，不再从 GLB 旁边派生。
    let _project = crate::project::check_model(path)?;
    let gltf =
        gltf::Gltf::open(path).with_context(|| format!("failed to load GLB {}", path.display()))?;
    let blob = gltf.blob.as_deref().ok_or_else(|| {
        anyhow!(
            "{} 是 glTF JSON（.gltf）而不是二进制 .glb：Blender 导出时请把格式选成「glTF Binary (.glb)」，并确保导出的是带三角面的网格对象",
            path.display()
        )
    })?;
    let scene = gltf
        .document
        .default_scene()
        .or_else(|| gltf.document.scenes().next())
        .ok_or_else(|| anyhow!("GLB has no scene"))?;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut body_points = Vec::new();
    let mut body_triangles = Vec::new();
    // (gpu vertex base, vertex count, body-points base) per body primitive,
    // used to backfill skin attributes after the weights are solved.
    let mut body_ranges: Vec<(u32, usize, usize)> = Vec::new();
    let mut parts: Vec<MeshPart> = Vec::new();
    let mut registry = ComponentRegistry::default();
    for node in gltf.document.nodes().filter(|n| n.mesh().is_some()) {
        registry.reserve(node.name().unwrap_or(&format!("node_{}", node.index())));
    }
    let body = if automatic {
        select_body(&scene).context(partition::NeedsPartition)?
    } else {
        Vec::new()
    };
    for node in scene.nodes() {
        append_node(
            node,
            &body,
            Mat4::IDENTITY,
            blob,
            &mut vertices,
            &mut indices,
            &mut body_points,
            &mut body_triangles,
            &mut body_ranges,
            &mut parts,
            &mut registry,
        )?;
    }
    if vertices.is_empty() || indices.is_empty() {
        return Err(anyhow!("GLB contains no triangle geometry"));
    }
    // Build the component inventory from the registry. Index 0 is background.
    let mut components = vec![Component {
        name: String::new(),
    }];
    for name in &registry.names {
        components.push(Component { name: name.clone() });
    }
    Ok(SceneInput {
        gltf,
        vertices,
        indices,
        parts,
        components,
        body_points,
        body_triangles,
        body_ranges,
    })
}

fn read_character(path: &Path, strategy: Strategy<'_>) -> Result<(LoadedCharacter, gltf::Gltf)> {
    read_with_partition(path, strategy, partition::confirmed(path)?)
}

/// Build a candidate without touching the last confirmed segmentation.
pub fn load_partition_candidate(
    path: &Path,
    record: partition::Record,
) -> Result<(LoadedCharacter, gltf::Gltf, Vec<u32>)> {
    let (mut loaded, file) =
        read_with_partition(path, Strategy::Selected(binding::startup()), Some(record))?;
    let images = textures::compact(&mut loaded.vertices);
    Ok((loaded, file, images))
}

mod assembly;
use assembly::read_with_partition;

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
    landmarks: &[LandmarkCandidate],
) -> Vec<crate::face_bones::EyePivot> {
    let mut out = Vec::new();
    for (part, class) in parts.iter().zip(classifications.iter()) {
        if !class.kind.is_eye() {
            continue;
        }
        // 未确认的眼球部件不校正枢轴：骨头留在 landmark 估算点。眼球骨本来就在
        // 骨架里，删骨比不校正更糟，所以这里只退回"不校正"。
        if !class.confirmed {
            continue;
        }
        let center = part.center();
        let selected = class.kind.eye_side();
        // 导出模型常把两只眼装进同一个部件（"HG_Eyes"）：包围盒横跨双眼，
        // 中心落在中轴上，分不出左右。身体标注里的 eye_l / eye_r 能分侧。
        let carries_both = part.shared_eyes()
            && landmarks.iter().any(|item| item.id == "eye_l")
            && landmarks.iter().any(|item| item.id == "eye_r");
        if carries_both {
            for (bone, id) in [(BoneName::EyeL, "eye_l"), (BoneName::EyeR, "eye_r")] {
                if selected.is_some_and(|left| left != (id == "eye_l")) {
                    continue;
                }
                let Some(point) = landmarks.iter().find(|item| item.id == id) else {
                    continue;
                };
                push_eye_pivot(skeleton, bone, point.position, &mut out);
            }
            continue;
        }
        if part.shared_eyes() {
            continue;
        }
        let name = if selected.unwrap_or(center.x > 0.0) {
            BoneName::EyeL
        } else {
            BoneName::EyeR
        };
        push_eye_pivot(skeleton, name, center, &mut out);
    }
    out.sort_by(|a, b| a.bone.as_str().cmp(b.bone.as_str()));
    out
}

/// 把一根眼球骨挪到给定的球心，记录矫正前后的位置。
fn push_eye_pivot(
    skeleton: &mut DraftSkeleton,
    name: BoneName,
    center: Vec3,
    out: &mut Vec<crate::face_bones::EyePivot>,
) {
    let Some(before) = skeleton
        .bones
        .iter()
        .find(|bone| bone.name == name.as_str())
        .map(|bone| bone.head)
    else {
        return;
    };
    let Some(offset) = crate::skeleton::relocate_bone_head(skeleton, name, center) else {
        return;
    };
    out.push(crate::face_bones::EyePivot {
        bone: name,
        before,
        center,
        offset,
    });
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
        // 与 `derive_face_bones` 同一个门槛：未确认的部件既不推导眉骨，也不给
        // 眉弓拟合供顶点，两边顺序保持一致。
        if entry.kind != PartKind::Brow || !entry.confirmed {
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

mod scene_nodes;
use scene_nodes::{append_node, select_body};

#[cfg(test)]
mod annotation_sidecar_tests;
