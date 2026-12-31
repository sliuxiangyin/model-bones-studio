//! ARP Smart 身体生成链路编排：`_auto_detect` → `_match_ref` → `set_fingers` →
//! `_set_skeleton` → `_align_arm_limbs` → `_align_leg_limbs` → `_align_spine_limbs` →
//! `_align_head_limbs` → 可选 `set_breast`（阶段 2.10 变形骨输出契约的前置链路）。
//!
//! 顺序对照 auto_rig_smart.py 414-423（Smart Go：检测 → 拟合 → `_set_skeleton`）与
//! auto_rig.py 4726-4742（Rig Done BODY 段：初始化 → `get_multi_limbs` → 各 `_align_*`）。
//! `_initialize_armature`/`_finalize_armature` 已核对不改变形骨（见 2.1），不调用；
//! 控制器/约束/权重更新组与自定义形状不在首期。

use super::arm_align::{align_arm_limbs, ArmAlignOptions};
use super::auto_detect::{auto_detect, AutoDetectError, AutoDetectInput, BodyMesh};
use super::body_markers::BodyMarkers;
use super::breast::set_breast;
use super::edit_rig::EditRig;
use super::fingers::{set_fingers, FingersEnable};
use super::head_align::align_head_limbs;
use super::leg_align::{align_leg_limbs, LegAlignOptions};
use super::match_ref::{match_ref, MatchRefError, MatchRefInput};
use super::ref_rig::RefRig;
use super::smart_skeleton::{apply_set_skeleton, SkeletonError, SmartSkeletonSettings};
use super::spine_align::{align_spine_limbs, SpineAlignOptions};
use glam::Vec3;

/// 全链路选项（默认 Smart 参数：`arp_secondary_type=NONE`）。
#[derive(Clone, Debug)]
pub struct RigOptions {
    /// `rig.dimensions[2] = body.dimensions[2] * fac` 的缩放（见 `match_ref::initial_scale`）。
    pub rig_scale: f32,
    pub fingers_enable: bool,
    pub fingers_to_detect: u8,
    pub smart_depth: bool,
    pub skeleton: SmartSkeletonSettings,
    pub arm: ArmAlignOptions,
    pub leg: LegAlignOptions,
    pub breast: bool,
}

#[derive(Debug)]
pub enum PipelineError {
    AutoDetect(AutoDetectError),
    MatchRef(MatchRefError),
    Skeleton(SkeletonError),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PipelineError::AutoDetect(e) => write!(f, "自动检测失败: {e}"),
            PipelineError::MatchRef(e) => write!(f, "参考骨拟合失败: {e}"),
            PipelineError::Skeleton(e) => write!(f, "骨架生成失败: {e}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<AutoDetectError> for PipelineError {
    fn from(e: AutoDetectError) -> Self {
        PipelineError::AutoDetect(e)
    }
}

impl From<MatchRefError> for PipelineError {
    fn from(e: MatchRefError) -> Self {
        PipelineError::MatchRef(e)
    }
}

impl From<SkeletonError> for PipelineError {
    fn from(e: SkeletonError) -> Self {
        PipelineError::Skeleton(e)
    }
}

pub struct PipelineOutput {
    /// `_auto_detect` 的 `*_auto` 标记（含透传的手指标记）。
    pub markers: BodyMarkers,
    /// `scn.arp_foot_dir_l/r`。
    pub foot_dir: [Vec3; 2],
    pub rig: EditRig,
}

/// 完整 Smart 流程：手动标记 + 身体网格 → 最终变形骨架。
pub fn run_pipeline(
    manual: &BodyMarkers,
    body: &BodyMesh<'_>,
    opts: &RigOptions,
) -> Result<PipelineOutput, PipelineError> {
    let auto = auto_detect(manual, body, &AutoDetectInput { smart_depth: opts.smart_depth })?;
    let rig = build_rig(&auto.markers, auto.foot_dir, opts)?;
    Ok(PipelineOutput { markers: auto.markers, foot_dir: auto.foot_dir, rig })
}

/// 由 `_auto_detect` 的 `*_auto` 标记与 `foot_dir` 生成最终变形骨架。
pub fn build_rig(
    auto_markers: &BodyMarkers,
    foot_dir: [Vec3; 2],
    opts: &RigOptions,
) -> Result<EditRig, PipelineError> {
    build_rig_with_toes(auto_markers, foot_dir, opts, [[false; 5]; 2])
}

/// Explicit left and right FK toe flags. Smart default keeps the template foot intact.
pub fn build_rig_with_toes(
    auto_markers: &BodyMarkers,
    foot_dir: [Vec3; 2],
    opts: &RigOptions,
    toes: [[bool; 5]; 2],
) -> Result<EditRig, PipelineError> {
    let mut ref_rig = RefRig::from_template();
    let match_input = MatchRefInput {
        rig_scale: opts.rig_scale,
        foot_dir,
        fingers_enable: opts.fingers_enable,
        fingers_to_detect: opts.fingers_to_detect,
        smart_depth: opts.smart_depth,
    };
    match_ref(&mut ref_rig, auto_markers, &match_input)?;
    let mut rig = EditRig::from_ref(&ref_rig);
    apply_fingers(&mut rig, opts)?;
    apply_set_skeleton(&mut rig, &opts.skeleton)?;
    align_arm_limbs(&mut rig, &opts.arm)?;
    // auto_rig.py 15115, 15217: parent_retarget on the shoulder reference.
    for side in [".l", ".r"] {
        retarget_spine(&mut rig, &format!("shoulder_ref{side}"), &format!("c_shoulder{side}"));
        retarget_spine(&mut rig, &format!("shoulder_ref{side}"), &format!("c_arm_fk{side}"));
    }
    rig.rebuild_edit_order();
    for (side, flags) in [".l", ".r"].into_iter().zip(toes) {
        if flags.contains(&true) {
            super::toes::set_toes(&mut rig, side, flags)?;
        }
    }
    align_leg_limbs(&mut rig, &opts.leg)?;
    align_spine_limbs(
        &mut rig,
        &SpineAlignOptions { spine_count: opts.skeleton.spine_count },
    )?;
    align_head_limbs(&mut rig)?;
    if opts.breast {
        set_breast(&mut rig, true, opts.skeleton.spine_count)?;
    }
    // auto_rig.py 19380–19389. Multi-segment neck uses the first subneck.
    let neck = if opts.skeleton.neck_count == 1 { "c_neck.x" } else { "c_subneck_1.x" };
    retarget_spine(&mut rig, "neck_ref.x", neck);
    rig.rebuild_edit_order();
    Ok(rig)
}

fn retarget_spine(rig: &mut EditRig, reference: &str, control: &str) {
    let Some(parent) = rig.index_of(reference).and_then(|i| rig.bone(i).parent) else { return };
    let name = &rig.bone(parent).name;
    if name.starts_with("spine_") && name.ends_with("_ref.x") {
        let target = name.replace("_ref.x", ".x");
        if let (Some(child), Some(p)) = (rig.index_of(control), rig.index_of(&target)) {
            rig.set_parent(child, Some(p));
        }
    }
}

/// `_match_ref` 内按 `arp_fingers_enable`/`arp_fingers_to_detect` 调用 `set_fingers`（2723-2736）。
/// `fingers_enable=False` 时原版全关；`to_detect=0` 时不调用，保留模板五指。
fn apply_fingers(rig: &mut EditRig, opts: &RigOptions) -> Result<(), SkeletonError> {
    let enable = if !opts.fingers_enable {
        FingersEnable::NONE
    } else {
        match FingersEnable::from_to_detect(opts.fingers_to_detect) {
            Some(enable) => enable,
            None => return Ok(()),
        }
    };
    for side in [".l", ".r"] {
        set_fingers(rig, side, enable)?;
    }
    Ok(())
}
