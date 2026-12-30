//! ARP _align_arm_limbs（auto_rig.py 15034-16235）首期变形骨段 1:1 移植。
//!
//! 仅覆盖默认 arp_secondary_type=NONE 的非 bendy 路径：参考骨 roll 重算、
//! arm/forearm/shoulder/hand 拷贝、扭旋/拉伸骨端点与 roll、手指变形骨拷贝、
//! NONE 分支 use_deform 开关。控制器/IK/FK/自定义形状/驱动与 TWIST_BASED/
//! ADDITIVE/BENDY_BONES 分支延后。

use super::edit_rig::EditRig;
use super::ref_rig::TangentRoll;
use super::smart_skeleton::SkeletonError;
use super::twist::set_arm_twist;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct ArmAlignOptions {
    /// 对应 arm_ref['twist_bones_amount']（由 _set_skeleton/set_arm_twist 保存）。
    pub twist_count: usize,
    /// scene.arp_retro_axes。
    pub retro_axes: bool,
    /// arm_ref 的 auto_ik_roll 属性（缺省 True）。
    pub auto_ik_roll: bool,
}

impl Default for ArmAlignOptions {
    fn default() -> Self {
        Self {
            twist_count: 1,
            retro_axes: false,
            auto_ik_roll: true,
        }
    }
}

const SIDES: [&str; 2] = [".l", ".r"];

/// 手指参考骨 → 变形骨拷贝表（仅模板 use_deform 指骨；控制器跳过）。
const FINGER_DEFORM: &[(&str, &[&str])] = &[
    ("thumb1_ref", &["thumb1"]),
    ("thumb2_ref", &["c_thumb2"]),
    ("thumb3_ref", &["c_thumb3"]),
    ("index1_base_ref", &["c_index1_base"]),
    ("index1_ref", &["index1"]),
    ("index2_ref", &["c_index2"]),
    ("index3_ref", &["c_index3"]),
    ("middle1_base_ref", &["c_middle1_base"]),
    ("middle1_ref", &["middle1"]),
    ("middle2_ref", &["c_middle2"]),
    ("middle3_ref", &["c_middle3"]),
    ("ring1_base_ref", &["c_ring1_base"]),
    ("ring1_ref", &["ring1"]),
    ("ring2_ref", &["c_ring2"]),
    ("ring3_ref", &["c_ring3"]),
    ("pinky1_base_ref", &["c_pinky1_base"]),
    ("pinky1_ref", &["pinky1"]),
    ("pinky2_ref", &["c_pinky2"]),
    ("pinky3_ref", &["c_pinky3"]),
];

/// 对应 _align_arm_limbs 的 BODY 变形骨段（默认 NONE 分支）。
pub fn align_arm_limbs(
    rig: &mut EditRig,
    opts: &ArmAlignOptions,
) -> Result<(), SkeletonError> {
    align_arm_geometry(rig);
    align_ref_rolls(rig, opts);
    copy_limb_rolls(rig);
    align_hands_and_twists(rig, opts)?;
    apply_none_deform_flags(rig, opts.twist_count);
    align_fingers(rig);
    Ok(())
}

fn copy_from(rig: &mut EditRig, from: &str, to: &str) {
    if let (Some(a), Some(b)) = (rig.index_of(from), rig.index_of(to)) {
        rig.copy_transforms(a, b);
    }
}

/// 15092-15222：手臂/前臂/肩的变形骨端点与拷贝（跳过控制器与 IK 骨）。
fn align_arm_geometry(rig: &mut EditRig) {
    for side in SIDES {
        if let Some(ri) = rig.index_of(&format!("arm_ref{side}")) {
            let (head, tail) = {
                let b = rig.bone(ri);
                (b.head, b.tail)
            };
            let arm_vec = tail - head;
            if let Some(ti) = rig.index_of(&format!("arm_twist{side}")) {
                rig.set_head(ti, head);
                rig.set_tail(ti, head + arm_vec * 0.5);
            }
            if let Some(si) = rig.index_of(&format!("arm_stretch{side}")) {
                rig.set_head(si, head + arm_vec * 0.5);
                rig.set_tail(si, tail);
            }
            if let Some(ai) = rig.index_of(&format!("arm{side}")) {
                rig.copy_transforms(ri, ai);
            }
            if let Some(oi) = rig.index_of(&format!("c_arm_twist_offset{side}")) {
                rig.set_head(oi, head);
                rig.set_tail(oi, head + arm_vec * 0.4);
            }
        }
    }
    for side in SIDES {
        if let Some(fri) = rig.index_of(&format!("forearm_ref{side}")) {
            let (head, tail) = {
                let b = rig.bone(fri);
                (b.head, b.tail)
            };
            let vec = tail - head;
            if let Some(fi) = rig.index_of(&format!("forearm{side}")) {
                rig.copy_transforms(fri, fi);
            }
            if let Some(ti) = rig.index_of(&format!("forearm_twist{side}")) {
                rig.set_head(ti, head + vec * 0.5);
                rig.set_tail(ti, tail);
            }
            if let Some(si) = rig.index_of(&format!("forearm_stretch{side}")) {
                rig.set_head(si, head);
                rig.set_tail(si, head + vec * 0.5);
            }
        }
        copy_from(rig, &format!("shoulder_ref{side}"), &format!("shoulder{side}"));
    }
}

/// 15320-15333：auto_ik_roll 时用切线 roll 重算 forearm_ref/arm_ref。
fn align_ref_rolls(rig: &mut EditRig, opts: &ArmAlignOptions) {
    if !opts.auto_ik_roll {
        return;
    }
    for side in SIDES {
        let Some(fi) = rig.index_of(&format!("forearm_ref{side}")) else {
            continue;
        };
        let kind = if opts.retro_axes { TangentRoll::PosZ } else { TangentRoll::NegZ };
        rig.calculate_roll_tangent(fi, kind);
        if let Some(ai) = rig.index_of(&format!("arm_ref{side}")) {
            let fx = rig.x_axis(fi);
            let x = super::math::normalized(fx.cross(rig.y_axis(ai))).0;
            eprintln!("ROLL {side} {} {:?} {:?} {:?} {:?} {}", rig.bone(ai).roll,fx,rig.y_axis(ai),rig.z_axis(ai),x,(x*rig.z_axis(ai)).as_dvec3().element_sum());
            rig.align_bone_x_axis(ai, fx);
        }
        if side.ends_with(".r") {
            rig.set_roll(fi, rig.bone(fi).roll - PI);
            if let Some(ai) = rig.index_of(&format!("arm_ref{side}")) {
                rig.set_roll(ai, rig.bone(ai).roll - PI);
            }
        }
    }
}

/// 15334-15352：把参考骨 roll 拷贝到臂/前臂的变形骨与基础骨。
fn copy_limb_rolls(rig: &mut EditRig) {
    for side in SIDES {
        if let Some(fi) = rig.index_of(&format!("forearm_ref{side}")) {
            let roll = rig.bone(fi).roll;
            for base in ["forearm", "forearm_twist", "forearm_stretch"] {
                if let Some(i) = rig.index_of(&format!("{base}{side}")) {
                    rig.set_roll(i, roll);
                }
            }
        }
        if let Some(ai) = rig.index_of(&format!("arm_ref{side}")) {
            let roll = rig.bone(ai).roll;
            for base in ["arm_twist", "arm_stretch", "arm", "c_arm_twist_offset"] {
                if let Some(i) = rig.index_of(&format!("{base}{side}")) {
                    rig.set_roll(i, roll);
                }
            }
        }
    }
}

/// 15396-15434：hand.x 拷贝、forearm_twist 对齐手 X 轴，再调用 set_arm_twist。
fn align_hands_and_twists(
    rig: &mut EditRig,
    opts: &ArmAlignOptions,
) -> Result<(), SkeletonError> {
    for side in SIDES {
        let hand_ref = rig.index_of(&format!("hand_ref{side}"));
        let hand_rot = rig.index_of(&format!("hand_rot_twist{side}"));
        if let (Some(hr), Some(_)) = (hand_ref, hand_rot) {
            copy_from(rig, &format!("hand_ref{side}"), &format!("hand{side}"));
            if let Some(ti) = rig.index_of(&format!("forearm_twist{side}")) {
                let x = rig.x_axis(hr);
                rig.align_bone_x_axis(ti, x);
                if opts.retro_axes {
                    rig.set_roll(ti, rig.bone(ti).roll + PI);
                }
            }
            set_arm_twist(rig, opts.twist_count, side)?;
        }
    }
    Ok(())
}

/// 16025-16078：NONE 分支的 use_deform 开关；同时覆盖多段 twist 骨。
fn apply_none_deform_flags(rig: &mut EditRig, twist_count: usize) {
    let mut names: Vec<String> = vec!["forearm_twist".into()];
    names.extend((2..=twist_count).map(|n| format!("forearm_twist_{n}")));
    names.push("forearm_stretch".into());
    names.push("arm_twist".into());
    names.extend((2..=twist_count).map(|n| format!("arm_twist_{n}")));
    names.push("arm_stretch".into());
    for side in SIDES {
        if let Some(i) = rig.index_of(&format!("c_arm_twist_offset{side}")) {
            rig.set_deform(i, true);
        }
        if let Some(i) = rig.index_of(&format!("forearm_twist{side}")) {
            rig.set_deform(i, true);
        }
        for base in &names {
            let name = format!("{base}{side}");
            let Some(i) = rig.index_of(&name) else {
                continue;
            };
            let mut deform = true;
            if (name.contains("twist.") || name.contains("twist_dupli"))
                && !name.contains("forearm")
            {
                deform = false;
            }
            rig.set_deform(i, deform);
        }
    }
}

#[test]
fn finger_segments_map_to_distinct_deform_bones() {
    let names: std::collections::HashSet<_> = crate::skeleton::finger_bone_segments()
        .into_iter()
        .map(|(name, head, _)| finger_deform_name(head, name.ends_with("_r")).unwrap())
        .collect();
    assert_eq!(names.len(), 30);
}

pub fn finger_deform_name(head: usize, right: bool) -> Option<String> {
    // MediaPipe 21 points. Skip the palm bases when counting 15 finger segments.
    let index = head.checked_sub(1)?;
    let digit = ["thumb", "index", "middle", "ring", "pinky"].get(index / 4)?;
    let key = format!("{digit}{}_ref", index % 4 + 1);
    let (_, names) = FINGER_DEFORM.iter().find(|(reference, _)| *reference == key)?;
    Some(format!("{}.{}", names.first()?, if right { "r" } else { "l" }))
}

/// 16083-16112：手指参考骨拷贝到变形指骨（控制器/自定义形状跳过）。
fn align_fingers(rig: &mut EditRig) {
    for side in SIDES {
        if rig.index_of(&format!("hand{side}")).is_none() {
            continue;
        }
        for (ref_base, targets) in FINGER_DEFORM {
            let ref_name = format!("{ref_base}{side}");
            let Some(ri) = rig.index_of(&ref_name) else {
                continue;
            };
            for target in *targets {
                let target_name = format!("{target}{side}");
                if let Some(ti) = rig.index_of(&target_name) {
                    rig.copy_transforms(ri, ti);
                }
            }
        }
    }
}
