//! 生产 ARP 身体路径与界面预览共用：由已加载角色数据推导 ARP 变形骨架并绑定蒙皮。
//!
//! 不依赖 Blender / Python / MediaPipe 运行时：身体标记取 `LoadedCharacter::landmarks`，
//! 下巴取 FaceIt 侧车 `chin_center`（缺省 `chin_bottom`，再缺回退 SHA `jaw` 地标），
//! 手指标记存在时启用五指，否则关闭手指（避免拿估算坐标冒充实测关节）。
//! 3.6 起界面/标注与导出共用标记 → `auto_detect` → `build_rig` 链路：无法自动标记
//! 或生成骨架时明确报错，不回退旧自研流程。

use super::arm_align::ArmAlignOptions;
use super::auto_detect::{AutoDetectInput, BodyMesh, auto_detect};
use super::body_export::{BodyExport, missing_required};
use super::body_markers::BodyMarkers;
use super::deform_rig::DeformRig;
use super::edit_rig::EditRig;
use super::leg_align::LegAlignOptions;
use super::match_ref::{Side, initial_scale};
use super::pipeline::{RigOptions, build_rig};
use super::pose_markers::{PoseInput, pose, pose_to_markers};
use super::smart_skeleton::{ShouldersAlign, SmartSkeletonSettings, SpineShape};
use crate::annotation::FINGER_CHAINS;
use crate::hand_bones::HandJointSet;
use crate::landmarks::LandmarkCandidate;
use crate::loader::LoadedCharacter;
use anyhow::{Context, Result, anyhow};
use glam::Vec3;
use std::collections::HashMap;
use std::path::Path;

/// ARP 身体准备摘要（界面卡片、重算校验与导出共用）。
#[derive(Clone, Debug)]
pub struct BodyPreparation {
    pub manual_markers: usize,
    pub auto_markers: usize,
    pub deform_bones: usize,
    /// 变形骨名（按 `DeformRig::from_edit` 顺序）。
    pub bones: Vec<String>,
    /// 缺失的导出必需核心骨（空表示齐全）。
    pub missing: Vec<String>,
}

impl BodyPreparation {
    pub fn passed(&self) -> bool {
        self.missing.is_empty()
    }

    /// 检查器「骨架 · ARP」卡片摘要行。
    pub fn summary_lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!("ARP Skeleton · 变形骨 {} 根", self.deform_bones),
            format!(
                "标记 手动 {} · 自动 {}",
                self.manual_markers, self.auto_markers
            ),
        ];
        if self.missing.is_empty() {
            lines.push("导出必需骨齐全".into());
        } else {
            lines.push(format!("缺少必需骨：{}", self.missing.join("、")));
        }
        lines
    }

    /// 落盘诊断报告全文。
    pub fn report(&self) -> String {
        let mut out = String::new();
        out.push_str("=== ARP 身体骨架 · MediaPipe 标记 → 自动检测 → 变形骨 ===\n");
        out.push_str(&format!(
            "手动标记 {} 个 · 自动标记 {} 个 · 变形骨 {} 根\n",
            self.manual_markers, self.auto_markers, self.deform_bones
        ));
        if self.missing.is_empty() {
            out.push_str("导出必需骨：齐全\n");
        } else {
            out.push_str(&format!("导出必需骨缺失：{}\n", self.missing.join("、")));
        }
        for name in &self.bones {
            out.push_str(&format!("  {name}\n"));
        }
        out
    }
}

/// 生产导出使用的 ARP Smart 参数（与 `ArpRigSettings::default` 一致）。
pub(crate) fn default_options(fingers: bool, rig_scale: f32) -> RigOptions {
    let twist_count = 1;
    RigOptions {
        rig_scale,
        fingers_enable: fingers,
        fingers_to_detect: if fingers { 5 } else { 0 },
        smart_depth: false,
        skeleton: SmartSkeletonSettings {
            spine_count: 4,
            spine_shape: SpineShape::Straight,
            root_vertical: true,
            neck_count: 1,
            twist_count,
            shoulders_align: ShouldersAlign::Straight,
        },
        arm: ArmAlignOptions {
            twist_count,
            retro_axes: false,
            auto_ik_roll: true,
        },
        leg: LegAlignOptions {
            twist_count,
            auto_ik_roll: true,
        },
        breast: false,
    }
}

struct Prepared {
    rig: EditRig,
    options: RigOptions,
    preparation: BodyPreparation,
}

fn run_pipeline(
    manual: &BodyMarkers,
    points: &[Vec3],
    triangles: &[[u32; 3]],
    fingers: bool,
) -> Result<Prepared> {
    let flat: Vec<u32> = triangles.iter().flatten().copied().collect();
    let detected = auto_detect(
        manual,
        &BodyMesh {
            vertices: points,
            triangles: &flat,
        },
        &AutoDetectInput { smart_depth: false },
    )
    .map_err(|error| anyhow!("ARP 自动标记失败：{error}"))?;
    let height = height_of(points)?;
    let options = default_options(fingers, initial_scale(height));
    let rig = build_rig(&detected.markers, detected.foot_dir, &options)
        .map_err(|error| anyhow!("ARP 骨架生成失败：{error}"))?;
    let deform = DeformRig::from_edit(&rig);
    let bones: Vec<String> = deform
        .bones()
        .iter()
        .map(|bone| bone.name.clone())
        .collect();
    let missing = missing_required(bones.iter().map(String::as_str));
    let preparation = BodyPreparation {
        manual_markers: manual.len(),
        auto_markers: detected.markers.len(),
        deform_bones: bones.len(),
        bones,
        missing,
    };
    Ok(Prepared {
        rig,
        options,
        preparation,
    })
}

/// 导出/预览共用的 `PoseInput`（身体地标 + 双手侧车 + FaceIt 下巴/回退 jaw）。
pub fn export_pose_input(input: &Path, character: &LoadedCharacter) -> PoseInput {
    pose_input_for(input, &character.landmarks, character.hands.as_ref())
}

/// 导出/预览共用的手动 ARP 标记（`pose_to_markers` + `hand_tip_loc` 回填）。
pub fn export_manual_markers(input: &Path, character: &LoadedCharacter) -> BodyMarkers {
    let pose = export_pose_input(input, character);
    manual_markers(&pose, &character.landmarks)
}

/// 由已加载角色（或渲染器缓存的地标/手部/主体网格）推导 ARP 骨架，不执行蒙皮。
pub fn prepare_body_parts(
    input: &Path,
    landmarks: &[LandmarkCandidate],
    hands: Option<&HandJointSet>,
    points: &[Vec3],
    triangles: &[[u32; 3]],
) -> Result<BodyPreparation> {
    let pose_input = pose_input_for(input, landmarks, hands);
    let markers = manual_markers(&pose_input, landmarks);
    let fingers = two_hands(&pose_input);
    Ok(run_pipeline(&markers, points, triangles, fingers)?.preparation)
}

/// 由已加载角色推导 ARP 骨架摘要。
pub fn prepare_body(input: &Path, character: &LoadedCharacter) -> Result<BodyPreparation> {
    prepare_body_parts(
        input,
        &character.landmarks,
        character.hands.as_ref(),
        &character.body_mesh.positions,
        &character.body_mesh.triangles,
    )
}

/// 由已构造的 `PoseInput`（标注自动识别的最终候选点）推导 ARP 骨架；只读无落盘。
pub fn prepare_from_pose(
    input: &PoseInput,
    points: &[Vec3],
    triangles: &[[u32; 3]],
) -> Result<BodyPreparation> {
    let markers = pose_to_markers(input);
    let fingers = two_hands(input);
    Ok(run_pipeline(&markers, points, triangles, fingers)?.preparation)
}

/// ARP 身体骨架与蒙皮绑定结果（导出、运行时视口与检查器共用）。
pub struct BoundBody {
    pub(super) foot_rolls: [Option<crate::pose::ArpFootRoll>; 2],
    pub(super) rest_axes: Vec<glam::Mat3>,
    pub(super) accessories: Vec<super::attachments::Staged>,
    pub(super) applied_plan: Option<super::attachments::Plan>,
    pub(super) attachment_error: Option<String>,
    pub(crate) full_skin: crate::loader::FullSkin,
    pub export: BodyExport,
    pub preparation: BodyPreparation,
}

#[cfg(test)]
mod seams;

#[cfg(test)]
#[test]
#[ignore = "isolated Blender ARP comparison"]
fn dump_bind_input() -> Result<()> {
    let input = crate::runtime::test_model_path()?;
    let c = crate::loader::load_glb(&input)?;
    if std::env::var_os("ARP_VOXEL_DUMP").is_some() || std::env::var_os("ARP_BIND_PROFILE").is_some() {
        bind_body(&input, &c)?;
    }
    let (rig, scale) = attachment_rig(&input, &c)?;
    let bones: Vec<_> = rig
        .bones()
        .iter()
        .map(|b| {
            serde_json::json!([
                b.name,
                b.head.to_array(),
                b.tail.to_array(),
                b.roll,
                b.deform,
                b.bbone_segments
            ])
        })
        .collect();
    let points: Vec<_> = c.body_mesh.positions.iter().map(|p| p.to_array()).collect();
    let mut clothes = Vec::new();
    if let Some(plan) = super::attachments::Plan::read(&input, false)? {
        for (p, class) in c.parts.iter().zip(&c.classifications) {
            if !matches!(
                plan.selected.get(&super::attachments::key(class)),
                Some(super::attachments::Mode::Auto)
            ) {
                continue;
            }
            let verts: Vec<_> = c.vertices[p.vertex_start..p.vertex_start + p.vertex_count]
                .iter()
                .map(|v| crate::face_bones::glb_point_to_sha(v.position.into()).to_array())
                .collect();
            let faces: Vec<Vec<_>> = c.indices[p.index_start..p.index_start + p.index_count]
                .chunks_exact(3)
                .map(|t| t.iter().map(|&i| i as usize - p.vertex_start).collect())
                .collect();
            clothes.push(serde_json::json!([p.node, verts, faces]));
        }
    }
    let data = serde_json::json!({"scale":scale,"bones":bones,"points":points,"faces":c.body_mesh.triangles,"clothes":clothes});
    std::fs::write(std::env::var("ARP_INPUT_DUMP")?, serde_json::to_vec(&data)?)?;
    Ok(())
}

#[cfg(test)]
pub(super) fn unconfigured_depth(input: &Path, character: &LoadedCharacter) -> i32 {
    let pose = pose_input_for(input, &character.landmarks, character.hands.as_ref());
    binding_depth(two_hands(&pose), None)
}

// Keep small finger segments represented on the SHARP proxy before bone heat.
// A saved attachment plan always owns its depth, including an explicit 7.
fn binding_depth(fingers: bool, configured: Option<i32>) -> i32 {
    match configured {
        Some(depth) => depth,
        None if fingers => 8,
        None => super::attachments::default_resolution(),
    }
}

#[test]
fn finger_depth_respects_saved_plans() {
    assert_eq!(binding_depth(false, None), 7);
    assert_eq!(binding_depth(true, None), 8);
    for depth in 6..=8 {
        assert_eq!(binding_depth(true, Some(depth)), depth);
        assert_eq!(binding_depth(false, Some(depth)), depth);
    }
}

/// 视口和导出共用 ARP PSEUDO_VOXELS（Sharp）。
pub fn bind_body(input: &Path, character: &LoadedCharacter) -> Result<BoundBody> {
    super::attachments::resolve(input, character, false)
}

pub(super) fn bind_selected(
    input: &Path,
    character: &LoadedCharacter,
    plan: Option<&super::attachments::Plan>,
    force: bool,
) -> Result<BoundBody> {
    let pose_input = pose_input_for(input, &character.landmarks, character.hands.as_ref());
    let markers = manual_markers(&pose_input, &character.landmarks);
    let fingers = two_hands(&pose_input);
    let points = character.body_mesh.positions.as_slice();
    let triangles = character.body_mesh.triangles.as_slice();
    super::binding_store::report(input, "正在生成 ARP 身体骨架");
    let mut prepared = run_pipeline(&markers, points, triangles, fingers)?;
    let mut vertices = points.to_vec();
    let mut faces = triangles.to_vec();
    let mut ranges = Vec::new();
    let mut blocks: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
    let mut object_offsets = Vec::new();
    let mut active = None;
    let mut active_start = 0;
    if let Some(plan) = plan {
        plan.validate(&character.part_signature, &character.classifications)?;
        anyhow::ensure!(
            character.parts.len() == character.classifications.len(),
            "对象与分类数量不一致"
        );
        for (p, class) in character.parts.iter().zip(&character.classifications) {
            if !matches!(
                plan.selected.get(&super::attachments::key(class)),
                Some(super::attachments::Mode::Auto)
            ) {
                continue;
            }
            let range = p.vertex_start..p.vertex_start + p.vertex_count;
            let indices = character
                .indices
                .get(p.index_start..p.index_start + p.index_count)
                .context("挂件索引越界")?;
            anyhow::ensure!(
                !p.is_body
                    && !indices.is_empty()
                    && indices.len() % 3 == 0
                    && range.end <= character.vertices.len()
                    && indices.iter().all(|&i| range.contains(&(i as usize))),
                "无效挂件 {}",
                p.node
            );
            if active != Some(p.source_node) {
                active = Some(p.source_node);
                active_start = faces.len();
                object_offsets.push(vertices.len());
            }
            let positions = character.vertices[range]
                .iter()
                .map(|v| crate::face_bones::glb_point_to_sha(v.position.into()));
            let block = blocks
                .iter()
                .find(|(node, span)| {
                    *node == p.source_node
                        && span.len() == p.vertex_count
                        && vertices[span.clone()].iter().copied().eq(positions.clone())
                })
                .map(|(_, r)| r.clone())
                .unwrap_or_else(|| {
                    let start = vertices.len();
                    vertices.extend(positions);
                    let span = start..vertices.len();
                    blocks.push((p.source_node, span.clone()));
                    span
                });
            faces.extend(indices.chunks_exact(3).map(|t| {
                std::array::from_fn(|i| (block.start + (t[i] as usize - p.vertex_start)) as u32)
            }));
            ranges.push((p.vertex_start, block));
        }
    }
    // Blender joins the active (last selected) object's faces first. Keep output vertex order.
    faces.rotate_left(active_start);
    object_offsets.push(vertices.len());
    let foot_rolls = ["l", "r"].map(|side| {
        super::foot_roll::from_rig(&prepared.rig, prepared.options.rig_scale, side)
    });
    // Preserve armature-space directions before binding adds helper bones.
    // Subtracting scaled endpoints loses precision on short phalanges.
    let rest_axes = prepared.rig.bones().iter().enumerate()
        .filter(|(_, bone)| bone.deform)
        .map(|(i, _)| glam::Mat3::from_cols_array_2d(&prepared.rig.matrix(i)))
        .collect();
    let (mut export, mut full_skin) = super::binding_store::solve(
        input,
        &character.display_regions.labels,
        &mut prepared.rig,
        prepared.options.rig_scale,
        &vertices,
        &faces,
        &object_offsets,
        binding_depth(fingers, plan.map(|p| p.voxel_resolution)),
        force,
    )
    .context("ARP 联合体素蒙皮失败")?;
    let extra = full_skin.split_off(&points.len());
    let mut accessories = Vec::new();
    for (start, range) in ranges {
        for (&i, row) in extra.range(range.clone()) {
            full_skin.insert(points.len() + start + (i - range.start), row.clone());
        }
        accessories.push((
            start,
            export.joints[range.clone()].to_vec(),
            export.weights[range].to_vec(),
        ));
    }
    export.joints.truncate(points.len());
    export.weights.truncate(points.len());
    if let Some(plan) = plan {
        super::attachments::stage(plan, character, &export, &mut accessories)?;
    }
    Ok(BoundBody {
        foot_rolls,
        rest_axes,
        accessories,
        applied_plan: plan.cloned(),
        attachment_error: None,
        full_skin,
        export,
        preparation: prepared.preparation,
    })
}

/// 复用工程绑定输入生成 Blender 对照数据，避免再次识别改变标注。
#[cfg(test)]
#[test]
#[ignore = "requires a saved body and hand annotation set and ARP_POSE_DUMP"]
fn dump_saved_pose_input() -> Result<()> {
    let input = crate::runtime::test_model_path()?;
    let c = crate::loader::load_glb(&input)?;
    let pose = pose_input_for(&input, &c.landmarks, c.hands.as_ref());
    let fingers = two_hands(&pose);
    anyhow::ensure!(fingers || std::env::var_os("ARP_ATTACHMENT_MOTION").is_some(),
        "both hands required for finger replay");
    let manual = manual_markers(&pose, &c.landmarks);
    let mesh = &c.body_mesh;
    let flat: Vec<_> = mesh.triangles.iter().flatten().copied().collect();
    let opts = default_options(fingers, initial_scale(height_of(&mesh.positions)?));
    let detected = auto_detect(&manual, &BodyMesh { vertices: &mesh.positions, triangles: &flat },
        &AutoDetectInput { smart_depth: opts.smart_depth }).map_err(|e| anyhow!("{e}"))?;
    if let Some(path) = std::env::var_os("ARP_REOPEN_RIG") {
        let rig = build_rig(&detected.markers, detected.foot_dir, &opts)
            .map_err(|e| anyhow!("{e}"))?;
        reopen::verify(&input, &rig, opts.rig_scale, Path::new(&path))?;
    }
    let markers = |map: &BodyMarkers| map.names().into_iter().map(|k| (k.to_string(), map.get(k).unwrap().to_array()))
        .collect::<std::collections::BTreeMap<_,_>>();
    let data = serde_json::json!({
        "model": input, "rig_scale": opts.rig_scale, "mesh_height": height_of(&mesh.positions)?,
        "mesh": {"vertices": mesh.positions.iter().map(|p| p.to_array()).collect::<Vec<_>>(), "triangles": mesh.triangles},
        "manual_markers": markers(&manual), "auto_markers": markers(&detected.markers),
        "foot_dir": {"left": detected.foot_dir[0].to_array(), "right": detected.foot_dir[1].to_array()},
        "settings": {"smart_depth": opts.smart_depth, "fingers_enable": opts.fingers_enable,
            "fingers_to_detect": opts.fingers_to_detect, "spine_count": opts.skeleton.spine_count,
            "spine_shape": "STRAIGHT", "root_vertical": opts.skeleton.root_vertical,
            "neck_count": opts.skeleton.neck_count, "twist_count": opts.skeleton.twist_count,
            "shoulders_align": "STRAIGHT", "breast": opts.breast, "detect_hands": fingers}
    });
    let file = std::fs::File::create_new(std::env::var("ARP_POSE_DUMP")?)?;
    serde_json::to_writer(std::io::BufWriter::new(file), &data)?;
    Ok(())
}

#[cfg(test)]
mod reopen;

/// 挂件只复用由主体求得的骨架，不以挂件轮廓重新定位骨骼。
#[cfg(test)]
fn attachment_rig(input: &Path, c: &LoadedCharacter) -> Result<(EditRig, f32)> {
    let pose = pose_input_for(input, &c.landmarks, c.hands.as_ref());
    let prepared = run_pipeline(
        &manual_markers(&pose, &c.landmarks),
        &c.body_mesh.positions,
        &c.body_mesh.triangles,
        two_hands(&pose),
    )?;
    Ok((prepared.rig, prepared.options.rig_scale))
}

/// 由已加载角色与输入模型路径生成 GLB 身体导出契约。
pub fn export_body(input: &Path, character: &LoadedCharacter) -> Result<BodyExport> {
    Ok(bind_body(input, character)?.export)
}

fn two_hands(input: &PoseInput) -> bool {
    input.hands.iter().all(Option::is_some)
}

fn height_of(points: &[Vec3]) -> Result<f32> {
    let first = points
        .first()
        .context("身体网格没有顶点，无法确定 ARP 初始缩放")?;
    let (mut min, mut max) = (*first, *first);
    for &point in points {
        min = min.min(point);
        max = max.max(point);
    }
    let height = max.z - min.z;
    anyhow::ensure!(
        height.is_finite() && height > 1e-6,
        "身体网格高度无效（{height}），无法确定 ARP 初始缩放"
    );
    Ok(height)
}

fn landmark_map(landmarks: &[LandmarkCandidate]) -> HashMap<&str, Vec3> {
    landmarks
        .iter()
        .map(|landmark| (landmark.id, landmark.position))
        .collect()
}

/// SHA 身体/手部标记 → ARP `PoseInput`（MediaPipe 33 点 + 双手 21 点 + 下巴）。
fn pose_input_for(
    input: &Path,
    landmarks: &[LandmarkCandidate],
    hands: Option<&HandJointSet>,
) -> PoseInput {
    let lm = landmark_map(landmarks);
    let get = |name: &str| lm.get(name).copied();
    let mut pose = PoseInput::new();
    let slots = [
        (pose::SHOULDER_L, "shoulder_l"),
        (pose::SHOULDER_R, "shoulder_r"),
        (pose::ELBOW_L, "elbow_l"),
        (pose::ELBOW_R, "elbow_r"),
        (pose::WRIST_L, "wrist_l"),
        (pose::WRIST_R, "wrist_r"),
        (pose::HIP_L, "hip_l"),
        (pose::HIP_R, "hip_r"),
        (pose::KNEE_L, "knee_l"),
        (pose::KNEE_R, "knee_r"),
        (pose::ANKLE_L, "ankle_l"),
        (pose::ANKLE_R, "ankle_r"),
        (pose::INDEX_L, "index_4_l"),
        (pose::INDEX_R, "index_4_r"),
        (pose::PINKY_L, "pinky_4_l"),
        (pose::PINKY_R, "pinky_4_r"),
    ];
    for (index, name) in slots {
        if let Some(point) = get(name) {
            pose.set_pose(index, point);
        }
    }
    if let Some(set) = hands {
        for (side, hand) in [(Side::Left, &set.left), (Side::Right, &set.right)] {
            if let Some(hand) = hand {
                pose.set_hand(side, hand.points);
            }
        }
    }
    if pose.hands.iter().any(Option::is_none) {
        for side in [Side::Left, Side::Right] {
            if pose.hands[side.index()].is_none() {
                if let Some(points) = hand_from_landmarks(side, &get) {
                    pose.set_hand(side, points);
                }
            }
        }
    }
    pose.chin = chin(input).or_else(|| get("jaw"));
    pose
}

/// 由 `FINGER_CHAINS` 地标名组装 21 点（缺任一点返回 None）。
fn hand_from_landmarks<'a>(side: Side, get: &impl Fn(&str) -> Option<Vec3>) -> Option<[Vec3; 21]> {
    let chain = |i: usize| FINGER_CHAINS[side.index() * 5 + i];
    let wrist = chain(0)[0];
    let mut points = [Vec3::ZERO; 21];
    points[0] = get(wrist)?;
    let mut slot = 1;
    for i in 0..5 {
        for name in &chain(i)[1..] {
            points[slot] = get(name)?;
            slot += 1;
        }
    }
    Some(points)
}

/// FaceIt 侧车下巴锚点：`chin_center` 优先，缺省 `chin_bottom`。
fn chin(input: &Path) -> Option<Vec3> {
    let doc = crate::face::faceit::load_document(input).ok().flatten()?;
    let find = |name: &str| {
        doc.landmarks
            .iter()
            .find(|landmark| landmark.name == name)
            .and_then(|landmark| landmark.position.or(landmark.auto_position))
    };
    find("chin_center").or_else(|| find("chin_bottom"))
}

/// `pose_to_markers` + 缺失 `hand_tip_loc` 时用 SHA `hand_tip_*` 地标补齐。
fn manual_markers(pose: &PoseInput, landmarks: &[LandmarkCandidate]) -> BodyMarkers {
    let mut markers = pose_to_markers(pose);
    let lm = landmark_map(landmarks);
    for (side, name) in [(Side::Left, "hand_tip_l"), (Side::Right, "hand_tip_r")] {
        let Some(&point) = lm.get(name) else { continue };
        let key = format!("hand_tip_loc{}", side.marker_suffix());
        if markers.get(&key).is_none() {
            markers.insert(key, point);
        }
    }
    markers
}
