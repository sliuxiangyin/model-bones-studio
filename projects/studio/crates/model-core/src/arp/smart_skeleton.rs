//! ARP `_set_skeleton`（auto_rig_smart.py 3180-3282）与 `set_spine`（auto_rig.py 29705 起）
//! 变形骨相关部分的 1:1 移植（阶段 2 进行中）。
//!
//! 已移植：脊柱数量 3–6、三种脊柱形状（STRAIGHT/MODEL_FIT/ARCHED）、`root_vertical`、
//! ARCHED+6 骨尾比例、锁骨三种对齐（STRAIGHT/MODEL_FIT/TILTED）；参考骨
//! （`root_ref.x`/`spine_XX_ref.x`）与脊柱变形骨（`spine_XX.x`，位置取自统一网格拷取，
//! 保留父级控制骨）按原版顺序更新。已接入 `set_neck`（neck_count）与
//! `set_arm_twist`/`set_leg_twist`（twist_count）。
//! `set_spine` 支持底部骨开关与变段，已有组见 `group_update`。延后脊柱主控、反向、拉伸和自定义属性。
//! TILTED 的 `c_shoulder` 自定义形状顶点偏移（控制器层）；bendy 分支
//! （arp_secondary_type=BENDY_BONES）按非 bendy 处理。

use super::curve::{generate_nurbs_curve, get_curve_length, resample_curve};
use super::edit_rig::EditRig;
use glam::Vec3;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpineShape {
    Straight,
    ModelFit,
    Arched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShouldersAlign {
    ModelFit,
    Straight,
    Tilted,
}

#[derive(Clone, Debug)]
pub struct SmartSkeletonSettings {
    pub spine_count: usize,
    pub spine_shape: SpineShape,
    pub root_vertical: bool,
    pub neck_count: usize,
    pub twist_count: usize,
    pub shoulders_align: ShouldersAlign,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkeletonError {
    MissingBone(String),
    /// 原版参数分支尚未移植（控制器/颈部多段/扭转多段/锁骨对齐变体）。
    Unsupported(&'static str),
}

impl std::fmt::Display for SkeletonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkeletonError::MissingBone(name) => write!(f, "缺少骨骼 {name}"),
            SkeletonError::Unsupported(what) => write!(f, "尚未移植: {what}"),
        }
    }
}

impl std::error::Error for SkeletonError {}

fn require(rig: &EditRig, name: &str) -> Result<usize, SkeletonError> {
    rig.index_of(name)
        .ok_or_else(|| SkeletonError::MissingBone(name.to_string()))
}

/// `_set_skeleton`（auto_rig_smart.py 3180-3282）。
pub fn apply_set_skeleton(
    rig: &mut EditRig,
    settings: &SmartSkeletonSettings,
) -> Result<(), SkeletonError> {
    // 3186-3190 捕获 match_ref 后的四个参考骨 head（脊柱造型用）。
    let spine_points = prepare_spine(rig, settings)?;
    let count = settings.spine_count;
    // 3191-3192：非 3 段或 STRAIGHT 才重建脊柱网格。
    if count != 3 || settings.spine_shape == SpineShape::Straight {
        set_spine(rig, count, true, true, false)?;
    }
    // 3195-3226 MODEL_FIT / ARCHED 重排参考骨 head。
    apply_spine_shape(rig, settings, &spine_points)?;
    // 3230-3234 root_vertical：仅非 ARCHED 断开 spine_01_ref，根骨尾始终对齐 x/y。
    if settings.root_vertical {
        apply_root_vertical(rig, settings.spine_shape)?;
    }

    // 3235-3251 ARCHED 且 6 段：先按比例改尾再统一拉到 1.5 倍根长，并断开下一节连接。
    if settings.spine_shape == SpineShape::Arched && count == 6 {
        arched_six_finish(rig)?;
    }

    // 3252 set_neck(neck_count, twist=True, bendy_segments=1)。
    super::neck::set_neck(rig, settings.neck_count, true)?;
    // 3253/3254 set_leg_twist、3255/3256 set_arm_twist（先腿后臂，各 .l/.r）。
    for side in [".l", ".r"] {
        super::twist::set_leg_twist(rig, settings.twist_count, side)?;
    }
    for side in [".l", ".r"] {
        super::twist::set_arm_twist(rig, settings.twist_count, side)?;
    }

    // 3258-3282 锁骨对齐：MODEL_FIT 保持 _match_ref 拟合结果（原版无对应分支）。
    match settings.shoulders_align {
        ShouldersAlign::Straight => straight_shoulders(rig)?,
        ShouldersAlign::ModelFit => {}
        ShouldersAlign::Tilted => tilt_shoulders(rig)?,
    }
    Ok(())
}

/// 3258-3261 锁骨 STRAIGHT：head.y = tail.y。
fn straight_shoulders(rig: &mut EditRig) -> Result<(), SkeletonError> {
    for side in [".l", ".r"] {
        let s = require(rig, &format!("shoulder_ref{side}"))?;
        let tail = rig.bone(s).tail;
        let mut head = rig.bone(s).head;
        head.y = tail.y;
        rig.set_head(s, head);
    }
    Ok(())
}

/// 3262-3273 锁骨 TILTED（UE5 Manny）：向中线收 90%、对齐 Y、head 上抬 10% 骨长，
/// X 轴对齐 -Y，右侧 roll 再转 180°。3274-3282 的 `c_shoulder` 自定义形状顶点偏移
/// 属控制器层，未建模。
fn tilt_shoulders(rig: &mut EditRig) -> Result<(), SkeletonError> {
    let l = require(rig, "shoulder_ref.l")?;
    let r = require(rig, "shoulder_ref.r")?;
    let mid = (rig.bone(l).tail + rig.bone(r).tail) * 0.5;
    for (side, idx) in [(".l", l), (".r", r)] {
        let tail = rig.bone(idx).tail;
        let mut head = tail + (mid - tail) * 0.9;
        head.y = tail.y;
        head.z += (tail - head).length() * 0.1;
        rig.set_head(idx, head);
        rig.align_bone_x_axis(idx, Vec3::new(0.0, -1.0, 0.0));
        if side == ".r" {
            let roll = rig.bone(idx).roll;
            rig.set_roll(idx, roll + PI);
        }
    }
    Ok(())
}

fn prepare_spine(rig: &EditRig, settings: &SmartSkeletonSettings) -> Result<Vec<Vec3>, SkeletonError> {
    if settings.spine_count == 0 || settings.spine_count > 64 {
        return Err(SkeletonError::Unsupported("spine_count out of range"));
    }
    let root_i = require(rig, "root_ref.x")?;
    let s1_i = require(rig, "spine_01_ref.x")?;
    let s2_i = require(rig, "spine_02_ref.x")?;
    let neck_i = require(rig, "neck_ref.x")?;
    Ok(vec![
        rig.bone(root_i).head,
        rig.bone(s1_i).head,
        rig.bone(s2_i).head,
        rig.bone(neck_i).head,
    ])
}

fn apply_spine_shape(
    rig: &mut EditRig,
    settings: &SmartSkeletonSettings,
    spine_points: &[Vec3],
) -> Result<(), SkeletonError> {
    let count = settings.spine_count;
    match settings.spine_shape {
        SpineShape::ModelFit => {
            if count != 3 {
                shape_refs(rig, count, spine_points)?;
            }
        }
        SpineShape::Arched => {
            let root = rig.bone(require(rig, "root_ref.x")?).head;
            let neck = rig.bone(require(rig, "neck_ref.x")?).head;
            let spine_vec = neck - root;
            let mag = spine_vec.length();
            let down = Vec3::new(0.0, -1.0, 0.0);
            let p1 = root + spine_vec * 0.33 + down * (mag * 0.1);
            let p2 = root + spine_vec * 0.67 + down * (mag * 0.11);
            shape_refs(rig, count, &[root, p1, p2, neck])?;
        }
        SpineShape::Straight => {}
    }
    Ok(())
}

fn apply_root_vertical(rig: &mut EditRig, shape: SpineShape) -> Result<(), SkeletonError> {
    if shape != SpineShape::Arched {
        let s1 = require(rig, "spine_01_ref.x")?;
        rig.set_connect(s1, false);
    }
    let r = require(rig, "root_ref.x")?;
    let head = rig.bone(r).head;
    let mut tail = rig.bone(r).tail;
    tail.x = head.x;
    tail.y = head.y;
    rig.set_tail(r, tail);
    Ok(())
}

/// 3195-3226：用曲线重采样结果改写 `spine_XX_ref.x` 的 head（相连联动带出父骨 tail）。
fn shape_refs(rig: &mut EditRig, count: usize, points: &[Vec3]) -> Result<(), SkeletonError> {
    let resol = count * 500;
    let nurbs = generate_nurbs_curve(points, 2, resol);
    let length = get_curve_length(&nurbs);
    let pts = resample_curve(&nurbs, length, count, false, true, false);
    if pts.len() < count {
        return Err(SkeletonError::Unsupported("resample_curve 点数不足"));
    }
    for i in 1..count {
        let name = format!("spine_{:02}_ref.x", i);
        let idx = require(rig, &name)?;
        rig.set_head(idx, pts[i]);
    }
    Ok(())
}

/// `auto_rig.set_spine` 的人形参考骨与变形骨，组更新由 group_update 处理。
pub fn set_spine(
    rig: &mut EditRig,
    count: usize,
    grid_align: bool,
    preserve_shape: bool,
    bottom: bool,
) -> Result<(), SkeletonError> {
    if !(3..=6).contains(&count) {
        return Err(SkeletonError::Unsupported("set_spine 人形范围 3–6"));
    }
    rebuild_spine(rig, count, grid_align, preserve_shape)?;
    set_bottom(rig, bottom)
}

fn set_bottom(rig: &mut EditRig, enabled: bool) -> Result<(), SkeletonError> {
    for (side, sign) in [("l", 1.), ("r", -1.)] {
        let reference = format!("bot_bend_ref.{side}");
        let control = format!("c_bot_bend.{side}");
        if !enabled {
            rig.remove_bone(&control);
            rig.remove_bone(&reference);
            continue;
        }
        let idx = match rig.index_of(&reference) {
            Some(i) => i,
            None => {
                let root = require(rig, "root_ref.x")?;
                let bone = rig.bone(root);
                let len = bone.head.distance(bone.tail);
                let back = -rig.z_axis(root).normalize_or_zero() * len;
                let head = bone.head + back + rig.x_axis(root).normalize_or_zero() * len * 0.5 * sign;
                let i = rig.create_bone(&reference, false, true);
                rig.set_head(i, head);
                rig.set_tail(i, head + back * 0.3);
                rig.set_roll(i, 0.);
                i
            }
        };
        if rig.index_of(&control).is_none() {
            let i = rig.create_bone(&control, true, false);
            rig.copy_transforms(idx, i);
            let parent = rig.index_of("c_root_bend.x").or_else(|| rig.index_of("c_root.x"));
            rig.set_parent(i, parent);
        }
    }
    Ok(())
}

fn rebuild_spine(rig: &mut EditRig, count: usize, grid_align: bool, preserve_shape: bool) -> Result<(), SkeletonError> {
    let root_idx = require(rig, "root_ref.x")?;
    // 29753-29773 扫描现有脊柱参考骨与 tip 子骨来源。
    let mut spine_root_tip = [rig.bone(root_idx).head, rig.bone(root_idx).tail];
    let mut total_spine_found = 1usize;
    let mut tip_source: Option<usize> = None;
    for idx in 1..=64usize {
        let name = format!("spine_{:02}_ref.x", idx);
        if let Some(sr) = rig.index_of(&name) {
            spine_root_tip[1] = rig.bone(sr).tail;
            total_spine_found += 1;
        } else {
            let prev = if idx == 1 {
                "root_ref.x".to_string()
            } else {
                format!("spine_{:02}_ref.x", idx - 1)
            };
            tip_source = rig.index_of(&prev);
            break;
        }
    }
    if total_spine_found == count && !grid_align {
        return Ok(());
    }
    // Removing bones compacts EditRig indices. Blender saves names before deletion.
    let tip_children: Vec<String> = match tip_source {
        Some(prev) => rig
            .bones()
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                b.parent == Some(prev) && b.reference && !b.name.contains("spine_")
            })
            .map(|(_, b)| b.name.clone())
            .collect(),
        None => Vec::new(),
    };

    // 29774-29780 原参考骨链折线（保形用）。
    let mut spine_points: Vec<Vec3> = Vec::new();
    for idx in 1..total_spine_found {
        let sr = require(rig, &format!("spine_{:02}_ref.x", idx))?;
        if idx == 1 {
            spine_points.push(rig.bone(root_idx).head);
        }
        spine_points.push(rig.bone(sr).head);
        if idx == total_spine_found - 1 {
            spine_points.push(rig.bone(sr).tail);
        }
    }

    // auto_rig.py 29785–29822, count >= 3.
    for idx in count..=64usize {
        for name in [
            format!("spine_{idx:02}_ref.x"), format!("c_spine_{idx:02}.x"),
            format!("c_spine_{idx:02}_bend.x"), format!("spine_{idx:02}.x"),
            format!("c_p_spine_{idx:02}.x"), format!("spine_{idx:02}_cns.x"),
            format!("spine_str_cns_{idx:02}.x"), format!("spine_{idx:02}_rev_cns.x"),
        ] {
            rig.remove_bone(&name);
        }
    }

    // 29821-29915 依次建立/更新参考骨并拷取统一网格到变形骨。
    let mut refs: Vec<String> = Vec::with_capacity(count);
    refs.push("root_ref.x".to_string());
    for idx in 1..count {
        refs.push(format!("spine_{:02}_ref.x", idx));
    }
    let spine_vec = spine_root_tip[1] - spine_root_tip[0];
    let count_f = count as f32;
    for idx in 0..count {
        let ref_name = refs[idx].clone();
        let ref_idx = match rig.index_of(&ref_name) {
            Some(i) => i,
            None => rig.create_bone(&ref_name, false, true),
        };
        if idx + 1 == count {
            for child in &tip_children {
                rig.set_parent(require(rig, child)?, Some(ref_idx));
            }
        }
        let head = spine_root_tip[0] + (spine_vec * idx as f32) / count_f;
        rig.set_head(ref_idx, head);
        rig.set_tail(ref_idx, head + spine_vec / count_f);
        if idx > 0 {
            let prev = rig.index_of(&refs[idx - 1]).expect("前一节参考骨已建立");
            rig.set_parent(ref_idx, Some(prev));
            rig.set_connect(ref_idx, true);
        }
        let def_name = if idx == 0 {
            "root.x".to_string()
        } else {
            format!("spine_{:02}.x", idx)
        };
        let def_idx = match rig.index_of(&def_name) {
            Some(i) => i,
            None => rig.create_bone(&def_name, true, false),
        };
        if idx > 0 {
            rig.copy_transforms(ref_idx, def_idx);
            let control = format!("c_{def_name}");
            let parent = rig.index_of(&control).unwrap_or_else(|| rig.create_bone(&control, false, false));
            rig.copy_transforms(ref_idx, parent);
            let prev = if idx == 1 {
                rig.index_of("c_root_master.x")
            } else {
                rig.index_of(&format!("c_spine_{:02}.x", idx - 1))
            };
            rig.set_parent(parent, prev);
            rig.set_parent(def_idx, Some(parent));
        }
    }

    // 29916-29940 preserve_shape（默认 True）：按原折线 NURBS 重采样改写参考骨 head。
    if preserve_shape && spine_points.len() >= 3 {
        let resol = count * 500;
        let nurbs = generate_nurbs_curve(&spine_points, 2, resol);
        let length = get_curve_length(&nurbs);
        let defs = resample_curve(&nurbs, length, count, false, true, false);
        if defs.len() < count {
            return Err(SkeletonError::Unsupported("set_spine 保形点数不足"));
        }
        for i in 0..count {
            let name = if i == 0 {
                "root_ref.x".to_string()
            } else {
                format!("spine_{:02}_ref.x", i)
            };
            let ri = require(rig, &name)?;
            rig.set_head(ri, defs[i]);
        }
    }
    Ok(())
}

/// 3235-3251：ARCHED + 6 段参考骨的骨尾比例与等比拉长。
fn arched_six_finish(rig: &mut EditRig) -> Result<(), SkeletonError> {
    let names = [
        "root_ref.x",
        "spine_01_ref.x",
        "spine_02_ref.x",
        "spine_03_ref.x",
        "spine_04_ref.x",
        "spine_05_ref.x",
    ];
    let mut idxs = [0usize; 6];
    for (k, name) in names.iter().enumerate() {
        idxs[k] = require(rig, name)?;
    }
    let root = idxs[0];
    let root_ref_length = (rig.bone(root).tail - rig.bone(root).head).length();
    let factors = [0.4_f32, 0.4, 0.45, 0.5, 0.9];
    for (k, factor) in factors.iter().enumerate() {
        let i = idxs[k];
        let head = rig.bone(i).head;
        let tail = rig.bone(i).tail;
        rig.set_tail(i, head + (tail - head) * *factor);
    }
    for k in 0..idxs.len() {
        let i = idxs[k];
        if k + 1 != idxs.len() {
            rig.set_connect(idxs[k + 1], false);
        }
        let head = rig.bone(i).head;
        let tail = rig.bone(i).tail;
        let dir = (tail - head).normalize_or_zero();
        rig.set_tail(i, head + dir * root_ref_length * 1.5);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shoulders_align_is_supported() {
        for align in [ShouldersAlign::ModelFit, ShouldersAlign::Straight, ShouldersAlign::Tilted] {
            let mut rig = EditRig::from_template();
            let settings = SmartSkeletonSettings {
                spine_count: 3,
                spine_shape: SpineShape::Straight,
                root_vertical: true,
                neck_count: 1,
                twist_count: 1,
                shoulders_align: align,
            };
            assert!(apply_set_skeleton(&mut rig, &settings).is_ok(), "{align:?}");
        }
    }
}
