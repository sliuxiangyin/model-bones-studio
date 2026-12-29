//! 阶段 1.7：二进制 crate 的 ARP 检测管线接线。
//!
//! 全链路：全身离屏取景 → MediaPipe Pose 33 点与手部 21 点回投影到 SHA 空间 →
//! `PoseInput` → `pose_to_markers` → `auto_detect`（身体网格自动标记）→
//! `build_rig`（`_match_ref` → `set_fingers` → `_set_skeleton` → 各 `_align_*` →
//! 可选 Breast）→ `DeformRig`（阶段 2.10 输出契约，ARP 骨名 + 解剖链父级）。
//!
//! 只读运行：不改模型、标注、绑定或角色姿势；模型保持 A/T 姿势直接拟合
//! （MediaPipe 的 A/T 倾向只作读数，不驱动摆姿）。`smart_depth` 等参数见
//! `ArpRigSettings`；`AutoDetectError` 经 `auto_detect_hint` 转成可读中文提示。

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use glam::Vec3;

use model_core::arp::arm_align::ArmAlignOptions;
use model_core::arp::auto_detect::{auto_detect, AutoDetectError, AutoDetectInput, BodyMesh};
use model_core::arp::body_markers::BodyMarkers;
use model_core::arp::deform_rig::DeformRig;
use model_core::arp::leg_align::LegAlignOptions;
use model_core::arp::match_ref::{initial_scale, MatchRefError};
use model_core::arp::pipeline::{build_rig, PipelineError, RigOptions};
use model_core::arp::pose_markers::{pose_to_markers, PoseInput};
use model_core::arp::smart_skeleton::{
    ShouldersAlign, SkeletonError, SmartSkeletonSettings, SpineShape,
};

use super::arp_rig_media;
use super::shot::BodyShotOptions;

/// ARP Smart 身体参数（对应原版 Scene 属性：`arp_smart_depth` 等）。
#[derive(Clone, Debug)]
pub struct ArpRigSettings {
    /// `scn.arp_smart_depth`：深度取标记自身（true）还是网格前后表面中心（false）。
    pub smart_depth: bool,
    pub fingers_enable: bool,
    pub fingers_to_detect: u8,
    pub spine_count: usize,
    pub spine_shape: SpineShape,
    pub root_vertical: bool,
    pub neck_count: usize,
    pub twist_count: usize,
    pub shoulders_align: ShouldersAlign,
    /// 是否额外生成 Breast 变形骨（原版由手动添加 breast limb 启用）。
    pub breast: bool,
}

impl Default for ArpRigSettings {
    fn default() -> Self {
        // auto_rig_smart.py 5748-5753 默认值；手指按模板默认开启并检测五指
        // （与 pipeline_fixture 的 pipe_default 一致）。
        Self {
            smart_depth: false,
            fingers_enable: true,
            fingers_to_detect: 5,
            spine_count: 4,
            spine_shape: SpineShape::Straight,
            root_vertical: true,
            neck_count: 1,
            twist_count: 1,
            shoulders_align: ShouldersAlign::Straight,
            breast: false,
        }
    }
}

/// 应用检测管线选项：取景 + ARP 参数 + 缺失手部时是否自动跑手部特写检测。
#[derive(Clone, Debug)]
pub struct ArpRigOptions {
    pub shot: BodyShotOptions,
    pub settings: ArpRigSettings,
    pub detect_hands: bool,
}

impl Default for ArpRigOptions {
    fn default() -> Self {
        Self {
            shot: BodyShotOptions::default(),
            settings: ArpRigSettings::default(),
            detect_hands: true,
        }
    }
}

/// 一次全链路的产物（只读，不改模型/标注/角色姿势）。
#[derive(Debug)]
pub struct ArpRigOutcome {
    /// `pose_to_markers` 的手动标记（`*_loc[_sym]` 与手指 `*_auto`）。
    pub manual_markers: BodyMarkers,
    /// `auto_detect` 的身体网格自动标记（`*_auto`）。
    pub auto_markers: BodyMarkers,
    /// `scn.arp_foot_dir_l/r`。
    pub foot_dir: [Vec3; 2],
    /// 阶段 2.10 变形骨输出契约（ARP 骨名 + 解剖链父级）。
    pub rig: DeformRig,
    /// 可见度低于阈值的 Pose 点名字（提示用）。
    pub weak: Vec<String>,
    /// 手部来源/缺失说明。
    pub hand_notes: Vec<String>,
}

/// 带原始输入与身体网格的一次全链路产物（`--dump` 供后台原版 ARP 对照）。
#[derive(Debug)]
pub struct ArpRigDetailed {
    pub outcome: ArpRigOutcome,
    pub input: PoseInput,
    pub vertices: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

/// 阶段名（进度显示用）。
pub const STAGES: [&str; 4] = [
    "全身取景与人体检测",
    "手部 21 点",
    "关节回投影与 ARP 标记",
    "网格自动检测与骨架生成",
];

/// MediaPipe 输入（SHA 空间）→ 手动标记 → 网格自动检测 → 参考骨拟合 → 变形骨。
///
/// 纯计算：不改模型数据、不摆角色姿势（A/T 姿势直接拟合）。
pub fn build_from_input(
    input: &PoseInput,
    vertices: &[Vec3],
    triangles: &[u32],
    settings: &ArpRigSettings,
) -> Result<ArpRigOutcome> {
    let manual_markers = pose_to_markers(input);
    build_from_manual_markers(&manual_markers, vertices, triangles, settings)
}

/// 直接以 ARP 手动标记（`*_loc` 与手指 `*_auto`）跑自动检测到变形骨的全链路；
/// 供夹具对照（标记来自原版夹具）复用同一实现。
pub fn build_from_manual_markers(
    manual_markers: &BodyMarkers,
    vertices: &[Vec3],
    triangles: &[u32],
    settings: &ArpRigSettings,
) -> Result<ArpRigOutcome> {
    let body = BodyMesh { vertices, triangles };
    let detected = auto_detect(
        manual_markers,
        &body,
        &AutoDetectInput { smart_depth: settings.smart_depth },
    )
    .map_err(|error| anyhow!("{}", auto_detect_hint(&error)))?;
    let height = mesh_height(vertices)?;
    let options = rig_options(settings, height);
    let rig = build_rig(&detected.markers, detected.foot_dir, &options)
        .map_err(|error| anyhow!("{}", pipeline_hint(&error)))?;
    Ok(ArpRigOutcome {
        manual_markers: manual_markers.clone(),
        auto_markers: detected.markers,
        foot_dir: detected.foot_dir,
        rig: DeformRig::from_edit(&rig),
        weak: Vec::new(),
        hand_notes: Vec::new(),
    })
}

/// 真实模型全链路：全身取景 → MediaPipe Pose → 手部 21 点 → 回投影 → ARP 标记
/// → 网格自动检测 → 参考骨/变形骨。只读，不改模型与姿势。
pub fn detect_rig(
    model_path: &Path,
    options: &ArpRigOptions,
    progress: impl FnMut(&str),
) -> Result<ArpRigOutcome> {
    Ok(detect_rig_detailed(model_path, options, progress)?.outcome)
}

/// 与 `detect_rig` 同一链路，额外保留输入与网格（供 `--dump` 与原版对照）。
pub fn detect_rig_detailed(
    model_path: &Path,
    options: &ArpRigOptions,
    mut progress: impl FnMut(&str),
) -> Result<ArpRigDetailed> {
    progress(STAGES[0]);
    let (frame, detections, loaded) = super::pipeline::detect_pose(model_path, &options.shot)?;
    let detection = detections
        .first()
        .context("没有检测到人体：确认模型是人体、朝向相机，且取景包含全身")?;
    progress(STAGES[1]);
    let (hands, hand_notes) = arp_rig_media::load_hands(
        model_path,
        &loaded,
        &frame,
        detection,
        options.detect_hands,
        &mut progress,
    );
    progress(STAGES[2]);
    let chin = arp_rig_media::load_chin(model_path);
    let (input, weak) = arp_rig_media::input_from_detection(&frame, detection, hands, chin);
    progress(STAGES[3]);
    let triangles: Vec<u32> = loaded
        .body_mesh
        .triangles
        .iter()
        .flat_map(|triangle| triangle.iter().copied())
        .collect();
    let mut outcome = build_from_input(
        &input,
        &loaded.body_mesh.positions,
        &triangles,
        &options.settings,
    )?;
    outcome.weak = weak;
    outcome.hand_notes = hand_notes;
    Ok(ArpRigDetailed {
        outcome,
        input,
        vertices: loaded.body_mesh.positions.clone(),
        triangles: loaded.body_mesh.triangles.clone(),
    })
}

fn mesh_height(vertices: &[Vec3]) -> Result<f32> {
    let Some(first) = vertices.first() else {
        bail!("身体网格没有顶点，无法生成 ARP 骨架");
    };
    let (mut min, mut max) = (*first, *first);
    for &vertex in vertices {
        min = min.min(vertex);
        max = max.max(vertex);
    }
    let height = max.z - min.z;
    if !height.is_finite() || height <= 1e-6 {
        bail!("身体网格高度无效（{height}），无法确定 ARP 初始缩放");
    }
    Ok(height)
}

fn rig_options(settings: &ArpRigSettings, height: f32) -> RigOptions {
    RigOptions {
        rig_scale: initial_scale(height),
        fingers_enable: settings.fingers_enable,
        fingers_to_detect: settings.fingers_to_detect,
        smart_depth: settings.smart_depth,
        skeleton: SmartSkeletonSettings {
            spine_count: settings.spine_count,
            spine_shape: settings.spine_shape,
            root_vertical: settings.root_vertical,
            neck_count: settings.neck_count,
            twist_count: settings.twist_count,
            shoulders_align: settings.shoulders_align,
        },
        arm: ArmAlignOptions {
            twist_count: settings.twist_count,
            retro_axes: false,
            auto_ik_roll: true,
        },
        leg: LegAlignOptions { twist_count: settings.twist_count, auto_ik_roll: true },
        breast: settings.breast,
    }
}

/// `AutoDetectError` → 面向用户的可读提示（指出缺哪个标记、下一步做什么）。
pub fn auto_detect_hint(error: &AutoDetectError) -> String {
    match error {
        AutoDetectError::MissingMarker(name) => missing_marker_hint(name),
        AutoDetectError::Aborted(reason) => format!(
            "网格自动检测中断：{reason}。请确认模型只含身体网格、取景完整且处于 A/T 姿势（检测不会改动角色姿势）"
        ),
    }
}

fn missing_marker_hint(name: &str) -> String {
    let base = match marker_label(name) {
        Some(label) => format!("缺少{label}标记（{name}）"),
        None => format!("缺少标记（{name}）"),
    };
    let hint = match name {
        "chin_loc" => {
            "MediaPipe Pose 没有下巴点：请先完成面部识别生成 FaceIt 下巴锚点（模型旁 *_faceit_landmarks.json）"
        }
        "head_tip_loc" => {
            "MediaPipe Pose 没有头顶高度点：可手工补点，或让网格自动检测按包围盒回退"
        }
        "root_loc" => "左右髋点未同时检出，确认取景包含髋部",
        _ if name.ends_with("_auto") => {
            "该网格自动检测产物缺失，确认对应肢体完整入镜且未被遮挡"
        }
        _ => "MediaPipe Pose 未检出该点或回投影落在背景上，请检查取景、朝向与遮挡",
    };
    format!("{base}：{hint}")
}

fn marker_label(name: &str) -> Option<&'static str> {
    Some(match name {
        "root_loc" => "髋部中点",
        "neck_loc" => "颈部",
        "chin_loc" => "下巴",
        "head_tip_loc" => "头顶",
        "shoulder_loc" => "左肩",
        "shoulder_loc_sym" => "右肩",
        "elbow_loc" => "左肘",
        "elbow_loc_sym" => "右肘",
        "hand_loc" => "左腕",
        "hand_loc_sym" => "右腕",
        "foot_loc" => "左脚",
        "foot_loc_sym" => "右脚",
        "thigh_loc" => "左髋",
        "thigh_loc_sym" => "右髋",
        "knee_loc" => "左膝",
        "knee_loc_sym" => "右膝",
        _ => return None,
    })
}

/// `PipelineError` → 面向用户的可读提示。
pub fn pipeline_hint(error: &PipelineError) -> String {
    match error {
        PipelineError::AutoDetect(error) => auto_detect_hint(error),
        PipelineError::MatchRef(MatchRefError::MissingMarker(name)) => {
            format!("参考骨拟合缺少标记（{name}）：自动检测没有产出该点，请检查对应关节是否被遮挡")
        }
        PipelineError::MatchRef(MatchRefError::MissingBone(name)) => {
            format!("参考骨拟合缺少模板骨骼 {name}：内置 human 模板不完整")
        }
        PipelineError::Skeleton(SkeletonError::MissingBone(name)) => {
            format!("骨架生成缺少骨骼 {name}：参考骨拟合结果不完整，请检查标记位置")
        }
        PipelineError::Skeleton(SkeletonError::Unsupported(what)) => {
            format!("当前骨架参数组合尚未支持（{what}）：请调整段数/形状后重试")
        }
    }
}

/// 命令行与调试报告。
pub fn format_report(outcome: &ArpRigOutcome) -> String {
    let mut out = String::new();
    out.push_str("=== ARP 身体骨架 · MediaPipe → 标记 → 变形骨 ===\n");
    out.push_str(&format!(
        "手动标记 {} 个 · 自动标记 {} 个\n",
        outcome.manual_markers.len(),
        outcome.auto_markers.len()
    ));
    let foot = outcome.foot_dir;
    out.push_str(&format!(
        "foot_dir_l=({:+.4},{:+.4},{:+.4}) foot_dir_r=({:+.4},{:+.4},{:+.4})\n",
        foot[0].x, foot[0].y, foot[0].z, foot[1].x, foot[1].y, foot[1].z
    ));
    if !outcome.weak.is_empty() {
        out.push_str(&format!("低可见度 Pose 点：{}\n", outcome.weak.join("、")));
    }
    if !outcome.hand_notes.is_empty() {
        out.push_str(&format!("手部：{}\n", outcome.hand_notes.join("；")));
    }
    out.push_str(&format!(
        "变形骨 {} 根（ARP 骨名 + 解剖链父级）：\n",
        outcome.rig.len()
    ));
    let bones = outcome.rig.bones();
    for bone in bones {
        let parent = bone.parent.map(|index| bones[index].name.as_str()).unwrap_or("-");
        out.push_str(&format!("  {:<24} ← {}\n", bone.name, parent));
    }
    out
}
