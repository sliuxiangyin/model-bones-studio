//! ARP _align_leg_limbs（auto_rig.py 16632-18026）首期变形骨段 1:1 移植。
//!
//! 仅覆盖默认 arp_secondary_type=NONE 的非 bendy 路径：大腿/小腿/扭转与拉伸骨几何、
//! 参考骨 roll 重算（POS_Z + ACTIVE）、roll 拷贝、foot 拷贝、toes_01 对齐与变形开关、
//! set_leg_twist、NONE 分支 use_deform 开关；`c_thigh_b` 由 thigh_ref 派生（17240-17298，
//! Improve Hips 绑定会把它设为变形骨）。其余控制器/IK/FK/自定义形状/驱动/
//! 三骨腿/半骨与 TWIST_BASED/ADDITIVE/BENDY_BONES 分支延后。

use super::edit_rig::EditRig;
use super::math::ebone_roll_to_vector;
use super::ref_rig::TangentRoll;
use super::smart_skeleton::SkeletonError;
use super::twist::set_leg_twist;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct LegAlignOptions {
    /// 对应 thigh_ref['twist_bones_amount']（由 _set_skeleton/set_leg_twist 保存）。
    pub twist_count: usize,
    /// thigh_ref 的 auto_ik_roll 属性（缺省 True）。
    pub auto_ik_roll: bool,
}

impl Default for LegAlignOptions {
    fn default() -> Self {
        Self {
            twist_count: 1,
            auto_ik_roll: true,
        }
    }
}

const SIDES: [&str; 2] = [".l", ".r"];

/// 对应 _align_leg_limbs 的 BODY 变形骨段（默认 NONE 分支）。
pub fn align_leg_limbs(
    rig: &mut EditRig,
    opts: &LegAlignOptions,
) -> Result<(), SkeletonError> {
    align_leg_geometry(rig);
    align_ref_rolls(rig, opts);
    copy_limb_rolls(rig);
    align_feet(rig);
    align_toes(rig);
    for side in SIDES {
        set_leg_twist(rig, opts.twist_count, side)?;
    }
    apply_none_deform_flags(rig, opts.twist_count);
    Ok(())
}

fn copy_from(rig: &mut EditRig, from: &str, to: &str) {
    if let (Some(a), Some(b)) = (rig.index_of(from), rig.index_of(to)) {
        rig.copy_transforms(a, b);
    }
}

/// 16702-16748：大腿/小腿及其扭转/拉伸骨的初始几何（控制器跳过）。
fn align_leg_geometry(rig: &mut EditRig) {
    for side in SIDES {
        align_thigh_geometry(rig, side);
        align_calf_geometry(rig, side);
    }
}

fn align_thigh_geometry(rig: &mut EditRig, side: &str) {
    let Some(tr) = rig.index_of(&format!("thigh_ref{side}")) else {
        return;
    };
    let (head, tail) = {
        let b = rig.bone(tr);
        (b.head, b.tail)
    };
    let vec = tail - head;
    // 16706-16711：c_thigh_ik/c_thigh_fk/thigh_fk/thigh_ik_nostr/thigh_ik 为控制器跳过，
    // 仅拷贝变形骨 thigh。
    copy_from(rig, &format!("thigh_ref{side}"), &format!("thigh{side}"));
    // 17240-17298：存在 thigh_b_ref 时拷贝它，否则由 thigh_fk 派生 c_thigh_b
    //（thigh_fk 已在 16706-16711 拷贝 thigh_ref，控制器层延后直接读 thigh_ref）。
    if let Some(ctb) = rig.index_of(&format!("c_thigh_b{side}")) {
        if let Some(tb) = rig.index_of(&format!("thigh_b_ref{side}")) {
            rig.copy_transforms(tb, ctb);
        } else {
            rig.set_head(ctb, head - (tail - head) / 7.0);
            rig.set_tail(ctb, head);
        }
    }
    if let Some(i) = rig.index_of(&format!("thigh_twist{side}")) {
        rig.set_head(i, head);
        rig.set_tail(i, head + vec * 0.5);
    }
    if let Some(i) = rig.index_of(&format!("thigh_stretch{side}")) {
        rig.set_head(i, head + vec * 0.5);
        rig.set_tail(i, tail);
    }
}

fn align_calf_geometry(rig: &mut EditRig, side: &str) {
    let Some(lr) = rig.index_of(&format!("leg_ref{side}")) else {
        return;
    };
    let (head, tail) = {
        let b = rig.bone(lr);
        (b.head, b.tail)
    };
    let vec = tail - head;
    // 16729-16747：legs 列表中的控制器与 leg 基骨；变形骨为 leg_twist/leg_stretch/leg。
    if let Some(i) = rig.index_of(&format!("leg_twist{side}")) {
        rig.set_head(i, head + vec * 0.5);
        rig.set_tail(i, tail);
    }
    if let Some(i) = rig.index_of(&format!("leg_stretch{side}")) {
        rig.set_head(i, head);
        rig.set_tail(i, head + vec * 0.5);
    }
    if let Some(i) = rig.index_of(&format!("leg{side}")) {
        rig.set_head(i, head);
        rig.set_tail(i, tail);
    }
}

/// 16913-16930：auto_ik_roll 时 leg_ref 用 POS_Z，再由 active 的 leg_ref 对齐 thigh_ref。
fn align_ref_rolls(rig: &mut EditRig, opts: &LegAlignOptions) {
    if !opts.auto_ik_roll {
        return;
    }
    for side in SIDES {
        let Some(lr) = rig.index_of(&format!("leg_ref{side}")) else {
            continue;
        };
        rig.calculate_roll_tangent(lr, TangentRoll::PosZ);
        if let Some(tr) = rig.index_of(&format!("thigh_ref{side}")) {
            let z = rig.z_axis(lr);
            let (head, tail) = {
                let b = rig.bone(tr);
                (b.head, b.tail)
            };
            let roll = ebone_roll_to_vector(head, tail, z, false);
            rig.set_roll(tr, roll);
        }
        if side.ends_with(".r") {
            rig.set_roll(lr, rig.bone(lr).roll - PI);
            if let Some(tr) = rig.index_of(&format!("thigh_ref{side}")) {
                rig.set_roll(tr, rig.bone(tr).roll - PI);
            }
        }
    }
}

/// 16932-16947：参考骨 roll 拷贝到腿/大腿的变形骨（控制器略过）。
fn copy_limb_rolls(rig: &mut EditRig) {
    for side in SIDES {
        if let Some(lr) = rig.index_of(&format!("leg_ref{side}")) {
            let roll = rig.bone(lr).roll;
            for base in ["leg_twist", "leg_stretch", "leg"] {
                if let Some(i) = rig.index_of(&format!("{base}{side}")) {
                    rig.set_roll(i, roll);
                }
            }
        }
        if let Some(tr) = rig.index_of(&format!("thigh_ref{side}")) {
            let roll = rig.bone(tr).roll;
            for base in ["thigh_twist", "thigh_stretch", "thigh", "c_thigh_b"] {
                if let Some(i) = rig.index_of(&format!("{base}{side}")) {
                    rig.set_roll(i, roll);
                }
            }
        }
    }
}

/// 16975-17011：feet 列表中的变形骨 foot 从 foot_ref、三个 bank/heel 支点骨从各自 *_ref 拷贝几何与 roll。
fn align_feet(rig: &mut EditRig) {
    for side in SIDES {
        copy_from(rig, &format!("foot_ref{side}"), &format!("foot{side}"));
        // auto_rig.py 17005-17007
        for stem in ["foot_bank_01", "foot_bank_02", "foot_heel"] {
            copy_from(rig, &format!("{stem}_ref{side}"), &format!("{stem}{side}"));
        }
    }
}

/// 17030-17098：toes_01 依 toes_ref 对齐 X 轴并 roll+180，按趾指骨存在性设变形开关。
fn align_toes(rig: &mut EditRig) {
    for side in SIDES {
        let (Some(tr), Some(_)) = (
            rig.index_of(&format!("toes_ref{side}")),
            rig.index_of(&format!("foot_ref{side}")),
        ) else {
            continue;
        };
        let Some(t1) = rig.index_of(&format!("toes_01{side}")) else {
            continue;
        };
        let (head, tail, x_axis) = {
            let b = rig.bone(tr);
            (b.head, b.tail, rig.x_axis(tr))
        };
        rig.set_head(t1, head);
        rig.set_tail(t1, head + (tail - head));
        rig.align_bone_x_axis(t1, x_axis);
        rig.set_roll(t1, rig.bone(t1).roll + PI);
        // auto_rig.py 17042-17047: toes_end 支点骨为 toes_ref 后半段，X 轴对齐并 roll+180。
        if let Some(te) = rig.index_of(&format!("toes_end{side}")) {
            rig.set_head(te, tail);
            rig.set_tail(te, tail + (tail - head) / 2.0);
            rig.align_bone_x_axis(te, x_axis);
            rig.set_roll(te, rig.bone(te).roll + PI);
        }
        let has_fingers = toe_finger_child(rig, tr);
        rig.set_deform(t1, !has_fingers);
    }
}

fn toe_finger_child(rig: &EditRig, ref_idx: usize) -> bool {
    const PREFIXES: [&str; 5] = [
        "toes_thumb",
        "toes_index",
        "toes_middle",
        "toes_ring",
        "toes_pinky",
    ];
    rig.bones().iter().any(|b| {
        b.parent == Some(ref_idx)
            && PREFIXES.iter().any(|p| b.name.starts_with(p))
    })
}

/// 17931-17976：NONE 分支的 use_deform 开关与扭旋控制器清理。
fn apply_none_deform_flags(rig: &mut EditRig, twist_count: usize) {
    for side in SIDES {
        if rig.index_of(&format!("c_thigh_ik{side}")).is_some() {
            for base in ["thigh_twist", "leg_twist"] {
                if let Some(i) = rig.index_of(&format!("{base}{side}")) {
                    rig.set_deform(i, true);
                }
            }
        }
        for name in twist_bone_names(side, twist_count) {
            rig.remove_bone(&format!("c_{name}"));
            if let Some(i) = rig.index_of(&name) {
                rig.set_deform(i, true);
            }
        }
    }
}

fn twist_bone_names(side: &str, twist_count: usize) -> Vec<String> {
    let mut names = Vec::new();
    for limb in ["thigh", "leg"] {
        for idx in 1..=twist_count {
            let suffix = if idx == 1 {
                String::new()
            } else {
                format!("_{idx}")
            };
            names.push(format!("{limb}_twist{suffix}{side}"));
        }
        names.push(format!("{limb}_stretch{side}"));
    }
    names
}
