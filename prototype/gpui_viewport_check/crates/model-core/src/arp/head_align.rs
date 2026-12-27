//! ARP _align_head_limbs（auto_rig.py 19316-20024）的身体变形骨段 1:1 移植（阶段 2.4 收尾）。
//!
//! 只保留 `head.x`、`neck.x`、`subneck_twist_i.x` 与 `neck_twist.x` 的变换同步，
//! 以及模板已存在的控制骨（`c_neck.x`、`c_head.x`、`head_scale_fix.x`）变换拷贝；
//! 面部块、控制器父子重定向、自定义形状与层设置不移植。侧别固定 `.x`（身体单头）。

use super::edit_rig::EditRig;
use super::smart_skeleton::SkeletonError;

fn require(rig: &EditRig, name: &str) -> Result<usize, SkeletonError> {
    rig.index_of(name)
        .ok_or_else(|| SkeletonError::MissingBone(name.to_string()))
}

fn copy_if_exists(rig: &mut EditRig, from: usize, name: &str) {
    if let Some(to) = rig.index_of(name) {
        rig.copy_transforms(from, to);
    }
}

/// `_align_head_limbs()` 的身体段（侧别 `.x`）。
pub fn align_head_limbs(rig: &mut EditRig) -> Result<(), SkeletonError> {
    let neck_ref = require(rig, "neck_ref.x")?;
    copy_if_exists(rig, neck_ref, "c_neck.x");
    let neck_x = require(rig, "neck.x")?;
    rig.copy_transforms(neck_ref, neck_x);
    if let Some(tar) = rig.index_of("neck_twist_tar.x") {
        twist_tar_geometry(rig, neck_ref, tar, "head_ref.x")?;
    }
    let head_ref = require(rig, "head_ref.x")?;
    copy_if_exists(rig, head_ref, "c_head.x");
    copy_if_exists(rig, head_ref, "head_scale_fix.x");
    let head_x = require(rig, "head.x")?;
    rig.copy_transforms(head_ref, head_x);
    if let Some(nt) = rig.index_of("neck_twist.x") {
        rig.copy_transforms(head_ref, nt);
        let head = rig.bone(nt).head;
        let tail = rig.bone(nt).tail;
        rig.set_tail(nt, head + (tail - head) * 0.5);
    }
    align_subnecks(rig, head_ref)?;
    Ok(())
}

fn twist_tar_geometry(
    rig: &mut EditRig,
    src: usize,
    tar: usize,
    head_ref_name: &str,
) -> Result<(), SkeletonError> {
    let head_ref = require(rig, head_ref_name)?;
    rig.copy_transforms(src, tar);
    let head = rig.bone(tar).head;
    let tail = rig.bone(tar).tail;
    rig.set_tail(tar, head + (tail - head) * 0.5);
    let target = rig.bone(head_ref).head;
    let cur_head = rig.bone(tar).head;
    let cur_tail = rig.bone(tar).tail;
    let delta = target - cur_head;
    rig.set_head(tar, cur_head + delta);
    rig.set_tail(tar, cur_tail + delta);
    Ok(())
}

fn align_subnecks(rig: &mut EditRig, head_ref: usize) -> Result<(), SkeletonError> {
    for ni in 1..16 {
        let Some(sref) = rig.index_of(&format!("subneck_{ni}_ref.x")) else {
            continue;
        };
        copy_if_exists(rig, sref, &format!("c_subneck_{ni}.x"));
        if let Some(tw) = rig.index_of(&format!("subneck_twist_{ni}.x")) {
            rig.copy_transforms(sref, tw);
        }
        if let Some(tar) = rig.index_of(&format!("subneck_twist_tar_{ni}.x")) {
            rig.copy_transforms(sref, tar);
            let head = rig.bone(tar).head;
            let tail = rig.bone(tar).tail;
            rig.set_tail(tar, head + (tail - head) * 0.5);
            let target = rig.bone(head_ref).head;
            let cur_head = rig.bone(tar).head;
            let cur_tail = rig.bone(tar).tail;
            let delta = target - cur_head;
            rig.set_head(tar, cur_head + delta);
            rig.set_tail(tar, cur_tail + delta);
        }
    }
    Ok(())
}
