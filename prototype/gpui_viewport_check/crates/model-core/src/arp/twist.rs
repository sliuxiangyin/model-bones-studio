//! ARP set_arm_twist（auto_rig.py 29136-29238）与 set_leg_twist（29238-29334）的 1:1 移植
//! （阶段 2.5，twist_bones_amount 与 bbones_ease_out=None 首期参数）。
//!
//! 只更新编辑骨位置/父子/roll 与 *_twist_2..N 骨；twist_bones_amount 自定义属性、
//! pose 约束与 bendy 分支（arp_secondary_type=BENDY_BONES）属二期/控制器，不移植。

use super::edit_rig::EditRig;
use super::smart_skeleton::SkeletonError;
use glam::Vec3;

fn require(rig: &EditRig, name: &str) -> Result<usize, SkeletonError> {
    rig.index_of(name)
        .ok_or_else(|| SkeletonError::MissingBone(name.to_string()))
}

/// set_arm_twist(twist_bones_amount, side)：forearm 再 arm，对应原版两次 set_limb_twist。
pub fn set_arm_twist(rig: &mut EditRig, amount: usize, side: &str) -> Result<(), SkeletonError> {
    if rig.index_of(&format!("arm_ref{side}")).is_none()
        || rig.index_of(&format!("forearm_ref{side}")).is_none()
    {
        return Ok(());
    }
    limb_twist(rig, "forearm", "hand", side, amount)?;
    limb_twist(rig, "arm", "forearm", side, amount)?;
    Ok(())
}

/// set_leg_twist(twist_bones_amount, side)：leg 再 thigh。
pub fn set_leg_twist(rig: &mut EditRig, amount: usize, side: &str) -> Result<(), SkeletonError> {
    if rig.index_of(&format!("thigh_ref{side}")).is_none()
        || rig.index_of(&format!("leg_ref{side}")).is_none()
    {
        return Ok(());
    }
    limb_twist(rig, "leg", "foot", side, amount)?;
    limb_twist(rig, "thigh", "leg", side, amount)?;
    Ok(())
}

/// 对应原版内层 set_limb_twist(bone_name, end_bone_name)。
fn limb_twist(
    rig: &mut EditRig,
    bone: &str,
    end: &str,
    side: &str,
    amount: usize,
) -> Result<(), SkeletonError> {
    if amount == 0 {
        return Err(SkeletonError::Unsupported("twist_bones_amount == 0"));
    }
    let stretch_name = format!("{bone}_stretch{side}");
    let twist_name = format!("{bone}_twist{side}");
    let end_name = format!("{end}{side}");
    let stretch_i = require(rig, &stretch_name)?;
    let twist_i = require(rig, &twist_name)?;
    let end_i = require(rig, &end_name)?;
    let distal = bone == "forearm" || bone == "leg";
    let end_head = rig.bone(end_i).head;
    let vec = if distal {
        end_head - rig.bone(stretch_i).head
    } else {
        end_head - rig.bone(twist_i).head
    };
    let dist = vec / (amount as f32 + 1.0);
    let twist_roll = rig.bone(twist_i).roll;
    if amount == 1 {
        single_twist(rig, bone, side, distal, stretch_i, twist_i, end_head, vec)?;
        delete_twist_range(rig, bone, side, 2, 33);
        return Ok(());
    }
    let twist_head = rig.bone(twist_i).head;
    if distal {
        rig.set_head(twist_i, rig.bone(stretch_i).head + dist * amount as f32);
        rig.set_tail(twist_i, end_head);
    } else {
        rig.set_tail(twist_i, twist_head + dist);
        if bone == "arm" {
            let off = require(rig, &format!("c_arm_twist_offset{side}"))?;
            let tail = rig.bone(twist_i).tail;
            rig.set_tail(off, tail);
        }
    }
    delete_twist_range(rig, bone, side, amount + 1, 33);
    let params = MultiTwist {
        bone, side, amount, distal, stretch_i, twist_i, end_head, twist_head, dist, twist_roll,
    };
    multi_twist(rig, &params)
}

struct MultiTwist<'a> {
    bone: &'a str,
    side: &'a str,
    amount: usize,
    distal: bool,
    stretch_i: usize,
    twist_i: usize,
    end_head: Vec3,
    twist_head: Vec3,
    dist: Vec3,
    twist_roll: f32,
}

fn multi_twist(rig: &mut EditRig, p: &MultiTwist) -> Result<(), SkeletonError> {
    for idx in 2..=p.amount {
        let name = format!("{}_twist_{idx}{}", p.bone, p.side);
        let ti = match rig.index_of(&name) {
            Some(i) => i,
            None => rig.create_bone(&name, false, false),
        };
        let (head, tail) = if p.distal {
            (
                p.end_head + (-p.dist * idx as f32),
                p.end_head + (-p.dist * (idx - 1) as f32),
            )
        } else {
            (
                p.twist_head + p.dist * (idx - 1) as f32,
                p.twist_head + p.dist * idx as f32,
            )
        };
        rig.set_head(ti, head);
        rig.set_tail(ti, tail);
        rig.set_parent(ti, Some(p.stretch_i));
        rig.set_roll(ti, p.twist_roll);
    }
    let last_name = format!("{}_twist_{}{}", p.bone, p.amount, p.side);
    let last_i = require(rig, &last_name)?;
    if p.distal {
        let head = rig.bone(last_i).head;
        rig.set_tail(p.stretch_i, head);
    } else {
        let tail = rig.bone(last_i).tail;
        rig.set_head(p.stretch_i, tail);
        rig.set_parent(p.stretch_i, Some(p.twist_i));
    }
    Ok(())
}

fn single_twist(
    rig: &mut EditRig,
    bone: &str,
    side: &str,
    distal: bool,
    stretch_i: usize,
    twist_i: usize,
    end_head: Vec3,
    vec: Vec3,
) -> Result<(), SkeletonError> {
    if distal {
        let s_head = rig.bone(stretch_i).head;
        rig.set_head(twist_i, s_head + vec / 2.0);
        rig.set_tail(twist_i, end_head);
        let t_head = rig.bone(twist_i).head;
        rig.set_tail(stretch_i, t_head);
    } else {
        let tail = end_head - vec / 2.0;
        rig.set_tail(twist_i, tail);
        if bone == "arm" {
            let off = require(rig, &format!("c_arm_twist_offset{side}"))?;
            rig.set_tail(off, tail);
        }
        rig.set_head(stretch_i, tail);
        rig.set_tail(stretch_i, end_head);
    }
    Ok(())
}

fn delete_twist_range(rig: &mut EditRig, bone: &str, side: &str, from: usize, to: usize) {
    for idx in from..to {
        rig.remove_bone(&format!("{bone}_twist_{idx}{side}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_twist_is_stable_on_default_template() {
        let mut rig = EditRig::from_template();
        let before = rig.bone(rig.index_of("forearm_twist.l").unwrap()).clone();
        set_arm_twist(&mut rig, 1, ".l").unwrap();
        set_leg_twist(&mut rig, 1, ".r").unwrap();
        let after = rig.bone(rig.index_of("forearm_twist.l").unwrap());
        assert!((before.head - after.head).abs().max_element() < 1e-4);
        assert!((before.tail - after.tail).abs().max_element() < 1e-4);
    }
}
