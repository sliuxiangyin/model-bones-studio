//! Auto-Rig Pro 3.78.46 身体移植（仅人体、剔除头部/面部；首期变形骨+蒙皮+导出）。
//!
//! 阶段 0-1：原版身体数据表快照、human.blend 模板快照，以及 `_match_ref` BODY 分支的
//! 参考骨拟合（逐行对照后台 Blender 原版夹具）。

pub mod arm_align;
pub mod auto_detect;
pub mod bbone_spline;
pub mod bind_actions;
pub mod bind_cleanup;
pub mod bind_flow;
pub mod bind_heat;
pub mod bind_voxels;
pub mod bind_objects;
pub mod attachments;
pub mod body_export;
pub mod body_markers;
pub mod body_source;
pub mod binding_store;
pub mod breast;
pub mod curve;
pub mod datas;
pub mod deform_rig;
pub mod edit_rig;
pub mod fingers;
pub mod foot_roll;
pub mod head_align;
pub mod leg_align;
pub mod toes;
pub mod math;
pub mod mesh_ops;
pub mod match_ref;
mod match_ref_hand;
pub mod neck;
pub mod pipeline;
pub mod poly_interp;
pub mod poly_mesh;
pub mod pose_markers;
pub mod remesh;
pub mod ref_rig;
pub mod runtime;
pub mod smart_skeleton;
pub mod spine_align;
pub mod split_order;
pub mod template;
pub mod tri_nearest;
pub mod twist;
pub mod twist_weights;
pub mod group_update;
mod decimate;
pub mod weight_improve;
pub mod weight_mesh;
pub mod weight_transfer;

#[cfg(test)]
mod arm_align_fixture;
#[cfg(test)]
mod auto_detect_fixture;
#[cfg(test)]
mod bind_flow_fixture;
#[cfg(test)]
mod bind_heat_fixture;
#[cfg(test)]
mod bind_objects_fixture;
#[cfg(test)]
mod bind_voxels_fixture;
#[cfg(test)]
mod breast_fixture;
#[cfg(test)]
mod curve_fixture;
#[cfg(test)]
mod deform_rig_fixture;
#[cfg(test)]
mod export_fixture;
#[cfg(test)]
mod export_glb_fixture;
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
mod pipeline_fixture;
#[cfg(test)]
mod smart_skeleton_fixture;
#[cfg(test)]
mod spine_align_fixture;
#[cfg(test)]
mod twist_fixture;
#[cfg(test)]
mod twist_weights_fixture;
