//! ARP _align_spine_limbs（auto_rig.py 20068-20508）首期变形骨段 1:1 移植。
//!
//! 仅覆盖默认 arp_secondary_type=NONE 的身体段：root.x 经 c_root 反向 z 对齐后拷贝、
//! spine_XX.x 从参考骨重拷（1/2 经 c_spine 控制器，3..N 与参考骨一致）、NONE 分支
//! 弯骨清理与 deform 开关。控制器/主控/反向 snap/权重更新/rig_add/骨骼属性延后。

use super::edit_rig::EditRig;
use super::smart_skeleton::SkeletonError;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct SpineAlignOptions {
    /// 对应 root_ref['spine_count']（由 set_spine 保存）。
    pub spine_count: usize,
}

impl Default for SpineAlignOptions {
    fn default() -> Self {
        Self { spine_count: 3 }
    }
}

/// 对应 _align_spine_limbs 的 BODY 变形骨段（NONE 分支，默认 .x）。
pub fn align_spine_limbs(
    rig: &mut EditRig,
    opts: &SpineAlignOptions,
) -> Result<(), SkeletonError> {
    if rig.index_of("c_root_master.x").is_none() {
        return Ok(());
    }
    align_root(rig);
    for idx in 1..=opts.spine_count {
        align_spine_index(rig, idx);
    }
    Ok(())
}

/// 20103-20168：c_root 由 root_ref 反向构造并 z 对齐后拷贝到 root 变形骨。
fn align_root(rig: &mut EditRig) {
    let Some(rr) = rig.index_of("root_ref.x") else {
        return;
    };
    let (head, tail, z_axis) = {
        let b = rig.bone(rr);
        (b.head, b.tail, rig.z_axis(rr))
    };
    if let Some(c_root) = rig.index_of("c_root.x") {
        rig.set_head(c_root, tail);
        rig.set_tail(c_root, head);
        rig.align_bone_z_axis(c_root, z_axis);
        rig.set_roll(c_root, rig.bone(c_root).roll + PI);
        if let Some(root) = rig.index_of("root.x") {
            rig.copy_transforms(c_root, root);
            rig.set_deform(root, true);
        }
    }
    // NONE 分支：c_root_bend 为控制器且 use_deform=False；root 保持变形。
    if let Some(bend) = rig.index_of("c_root_bend.x") {
        rig.set_deform(bend, false);
    }
}

/// 20186-20413：spine_XX 从参考骨重拷（1/2 经 c_spine 中转），NONE 分支 deform 开关。
fn align_spine_index(rig: &mut EditRig, idx: usize) {
    let ref_name = format!("spine_{idx:02}_ref.x");
    let spine_name = format!("spine_{idx:02}.x");
    let c_name = format!("c_spine_{idx:02}.x");
    let Some(spine_i) = rig.index_of(&spine_name) else {
        return;
    };
    if let Some(ref_i) = rig.index_of(&ref_name) {
        if idx <= 2 {
            if let Some(c_i) = rig.index_of(&c_name) {
                rig.copy_transforms(ref_i, c_i);
                rig.copy_transforms(c_i, spine_i);
            }
        } else {
            // 原版 c_spine_XX 由 set_spine 建立，我们的骨架不建控制器，直接拷贝参考骨。
            rig.copy_transforms(ref_i, spine_i);
        }
    }
    if rig.index_of(&format!("c_spine_{idx:02}_bend.x")).is_some() {
        rig.remove_bone(&format!("c_spine_{idx:02}_bend.x"));
    }
    let str_name = format!("spine_str_cns_{idx:02}.x");
    if let Some(str_i) = rig.index_of(&str_name) {
        rig.set_parent(str_i, Some(spine_i));
        rig.set_deform(spine_i, false);
        rig.set_deform(str_i, true);
    } else {
        rig.set_deform(spine_i, true);
    }
}
