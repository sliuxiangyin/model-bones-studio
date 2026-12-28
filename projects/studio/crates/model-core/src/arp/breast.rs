//! ARP set_breast（auto_rig.py 20709-20797）的 1:1 移植（阶段 2.9，首期纳入）。
//!
//! 生成 breast_01/02_ref.{l,r} 参考骨与 c_breast_01/02.{l,r} 变形骨（原版
//! create_edit_bone(deform=True)）；几何只依赖末节脊柱参考骨（无对应骨骼时回退 c_traj）。
//! 控制器颜色/自定义形状/骨骼代理层切换（c_breast_*_proxy 不在模板中）不建模。

use super::edit_rig::EditRig;
use super::smart_skeleton::SkeletonError;
use glam::Vec3;

fn require(rig: &EditRig, name: &str) -> Result<usize, SkeletonError> {
    rig.index_of(name)
        .ok_or_else(|| SkeletonError::MissingBone(name.to_string()))
}

fn create_or_get(rig: &mut EditRig, name: &str, deform: bool, reference: bool) -> usize {
    match rig.index_of(name) {
        Some(i) => i,
        None => rig.create_bone(name, deform, reference),
    }
}

/// set_breast(breast_state)：enabled=false 时删除 breast 参考骨与 c_breast 变形骨。
pub fn set_breast(
    rig: &mut EditRig,
    enabled: bool,
    spine_count: usize,
) -> Result<(), SkeletonError> {
    for breast in ["breast_01", "breast_02"] {
        for side in [".l", ".r"] {
            let ref_name = format!("{breast}_ref{side}");
            let ctl_name = format!("c_{breast}{side}");
            if !enabled {
                rig.remove_bone(&ctl_name);
                rig.remove_bone(&ref_name);
                continue;
            }
            let b_ref = create_or_get(rig, &ref_name, false, true);
            let b_ctl = create_or_get(rig, &ctl_name, true, false);
            let fac = if side == ".r" { -1.0_f32 } else { 1.0_f32 };
            let spine_last_name = format!("spine_{:02}_ref.x", spine_count.saturating_sub(1));
            let spine_last = rig.index_of(&spine_last_name);
            if breast == "breast_01" {
                breast01_geometry(rig, b_ref, spine_last, fac)?;
            } else {
                let b1_name = format!("breast_01_ref{side}");
                let b1 = require(rig, &b1_name)?;
                breast02_geometry(rig, b_ref, b1, fac);
            }
            rig.copy_transforms(b_ref, b_ctl);
            if let Some(sl) = spine_last {
                rig.set_parent(b_ref, Some(sl));
            }
        }
    }
    Ok(())
}

fn breast01_geometry(
    rig: &mut EditRig,
    b_ref: usize,
    spine_last: Option<usize>,
    fac: f32,
) -> Result<(), SkeletonError> {
    match spine_last {
        Some(sl) => {
            let s_head = rig.bone(sl).head;
            let s_tail = rig.bone(sl).tail;
            let len = (s_tail - s_head).length();
            let x = rig.x_axis(sl).normalize_or_zero();
            let z = rig.z_axis(sl).normalize_or_zero();
            let head = s_head + x * fac * len * 0.5 + z * len;
            let tail = head + (s_tail - s_head) * 0.25;
            rig.set_head(b_ref, head);
            rig.set_tail(b_ref, tail);
            rig.set_roll(b_ref, std::f32::consts::FRAC_PI_2 * fac);
        }
        None => {
            let c_traj = require(rig, "c_traj")?;
            let length = (rig.bone(c_traj).tail - rig.bone(c_traj).head).length();
            let head = Vec3::new(length * 0.5 * fac, 0.0, 0.0);
            let tail = head + Vec3::new(0.0, 0.0, length * 0.2);
            rig.set_head(b_ref, head);
            rig.set_tail(b_ref, tail);
            rig.set_roll(b_ref, std::f32::consts::FRAC_PI_2 * fac);
        }
    }
    Ok(())
}

fn breast02_geometry(rig: &mut EditRig, b_ref: usize, b1: usize, fac: f32) {
    let b1_head = rig.bone(b1).head;
    let b1_tail = rig.bone(b1).tail;
    let b1_len = (b1_tail - b1_head).length();
    let x = rig.x_axis(b1).normalize_or_zero();
    let roll = rig.bone(b1).roll;
    let head = b1_tail + x * fac * b1_len * 0.5;
    let tail = head + (b1_tail - b1_head);
    rig.set_head(b_ref, head);
    rig.set_tail(b_ref, tail);
    rig.set_roll(b_ref, roll);
}
