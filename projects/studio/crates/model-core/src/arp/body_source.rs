//! 生产 ARP 身体路径与界面预览共用：由已加载角色数据推导 ARP 变形骨架并绑定蒙皮。
//!
//! 不依赖 Blender / Python / MediaPipe 运行时：身体标记取 `LoadedCharacter::landmarks`，
//! 下巴取 FaceIt 侧车 `chin_center`（缺省 `chin_bottom`，再缺回退 SHA `jaw` 地标），
//! 手指标记存在时启用五指，否则关闭手指（避免拿估算坐标冒充实测关节）。
//! 3.6 起界面/标注与导出共用标记 → `auto_detect` → `build_rig` 链路：无法自动标记
//! 或生成骨架时明确报错，不回退旧自研流程。

use super::arm_align::ArmAlignOptions;
use super::auto_detect::{AutoDetectInput, BodyMesh, auto_detect};
use super::body_export::{BodyExport, BodyExportOptions, bind_body_export, missing_required};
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
            format!("标记 手动 {} · 自动 {}", self.manual_markers, self.auto_markers),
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
fn default_options(fingers: bool, rig_scale: f32) -> RigOptions {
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
    let bones: Vec<String> = deform.bones().iter().map(|bone| bone.name.clone()).collect();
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
    pub export: BodyExport,
    pub preparation: BodyPreparation,
}

/// 由已加载角色推导 ARP 变形骨架并完成 HEAT_MAP 蒙皮绑定。
pub fn bind_body(input: &Path, character: &LoadedCharacter) -> Result<BoundBody> {
    let pose_input = pose_input_for(input, &character.landmarks, character.hands.as_ref());
    let markers = manual_markers(&pose_input, &character.landmarks);
    let fingers = two_hands(&pose_input);
    let points = character.body_mesh.positions.as_slice();
    let triangles = character.body_mesh.triangles.as_slice();
    let mut prepared = run_pipeline(&markers, points, triangles, fingers)?;
    let export = bind_body_export(
        &mut prepared.rig,
        prepared.options.rig_scale,
        points,
        triangles,
        BodyExportOptions::default(),
    )
    .context("ARP 身体蒙皮失败")?;
    Ok(BoundBody {
        export,
        preparation: prepared.preparation,
    })
}

/// 挂件只复用由主体求得的骨架，不以挂件轮廓重新定位骨骼。
pub(super) fn attachment_rig(input: &Path, c: &LoadedCharacter) -> Result<(EditRig, f32)> {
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
fn hand_from_landmarks<'a>(
    side: Side,
    get: &impl Fn(&str) -> Option<Vec3>,
) -> Option<[Vec3; 21]> {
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
fn manual_markers(
    pose: &PoseInput,
    landmarks: &[LandmarkCandidate],
) -> BodyMarkers {
    let mut markers = pose_to_markers(pose);
    let lm = landmark_map(landmarks);
    for (side, name) in [
        (Side::Left, "hand_tip_l"),
        (Side::Right, "hand_tip_r"),
    ] {
        let Some(&point) = lm.get(name) else { continue };
        let key = format!("hand_tip_loc{}", side.marker_suffix());
        if markers.get(&key).is_none() {
            markers.insert(key, point);
        }
    }
    markers
}
