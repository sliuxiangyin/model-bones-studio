//! Auto-Rig Pro 3.78.46 身体移植（仅人体、剔除头部/面部；首期变形骨+蒙皮+导出）。
//!
//! 阶段 0-1：原版身体数据表快照、human.blend 模板快照，以及 `_match_ref` BODY 分支的
//! 参考骨拟合（逐行对照后台 Blender 原版夹具）。

pub mod arm_align;
pub mod auto_detect;
pub mod body_markers;
pub mod breast;
pub mod curve;
pub mod datas;
pub mod edit_rig;
pub mod fingers;
pub mod head_align;
pub mod leg_align;
pub mod math;
pub mod match_ref;
mod match_ref_hand;
pub mod neck;
pub mod pose_markers;
pub mod ref_rig;
pub mod smart_skeleton;
pub mod spine_align;
pub mod template;
pub mod twist;

#[cfg(test)]
mod arm_align_fixture;
#[cfg(test)]
mod auto_detect_fixture;
#[cfg(test)]
mod breast_fixture;
#[cfg(test)]
mod curve_fixture;
#[cfg(test)]
mod fingers_fixture;
#[cfg(test)]
mod head_align_fixture;
#[cfg(test)]
mod leg_align_fixture;
#[cfg(test)]
mod match_ref_fixture;
#[cfg(test)]
mod neck_fixture;
#[cfg(test)]
mod smart_skeleton_fixture;
#[cfg(test)]
mod spine_align_fixture;
#[cfg(test)]
mod twist_fixture;
