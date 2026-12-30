//! ARP 3.78.46 `auto_rig_smart._match_ref` BODY 分支的逐行移植（躯干与四肢）。
//!
//! 对照基准是原版源码与后台 Blender 5.2.3 实跑结果（`assets/arp/match_ref_fixture.json`）。
//! 首期不接控制器层，也不处理面部：`chin_loc`/`arp_chin_loc` 写入与面部块全部省略。
//! 手与手指部分见 `match_ref_hand.rs`。

use super::body_markers::BodyMarkers;
use super::math::{project_point_onto_plane, signed_angle};
use super::ref_rig::{RefRig, TangentRoll};
use super::template::HumanTemplate;
use glam::{Mat3, Vec3};
use std::f32::consts::PI;

/// `_match_ref` 开头对 rig 物体做的初始缩放（首期无 Picker，`fac = 1`）。
///
/// 原版执行 `rig.dimensions[2] = body.dimensions[2] * fac`，即统一缩放到
/// `body_z / 模板初始 Z 尺寸`；模板初始尺寸是 human.blend 快照常量。
pub fn initial_scale(body_dimensions_z: f32) -> f32 {
    body_dimensions_z / HumanTemplate::get().armature.initial_dimensions[2]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn suffix(self) -> &'static str {
        match self {
            Side::Left => ".l",
            Side::Right => ".r",
        }
    }

    /// ARP 标记对象的右名后缀（`used_marker_side`）。
    pub fn marker_suffix(self) -> &'static str {
        match self {
            Side::Left => "",
            Side::Right => "_sym",
        }
    }

    pub fn is_right(self) -> bool {
        self == Side::Right
    }

    pub fn index(self) -> usize {
        match self {
            Side::Left => 0,
            Side::Right => 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MatchRefInput {
    /// 世界 → 骨架空间的缩放（`rig_matrix_world_inv` 的缩放部分）。
    pub rig_scale: f32,
    /// `scn.arp_foot_dir_l/r`，下标与 `Side::index` 对应。
    pub foot_dir: [Vec3; 2],
    pub fingers_enable: bool,
    pub fingers_to_detect: u8,
    pub smart_depth: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchRefError {
    MissingMarker(String),
    MissingBone(String),
}

impl std::fmt::Display for MatchRefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MatchRefError::MissingMarker(n) => write!(f, "缺少标记 {n}"),
            MatchRefError::MissingBone(n) => write!(f, "模板缺少骨骼 {n}"),
        }
    }
}

impl std::error::Error for MatchRefError {}

pub(super) type Result<T> = std::result::Result<T, MatchRefError>;

/// 执行 `_match_ref` 的 BODY 分支（无头部、无镜像，左右两侧都按自身标记拟合）。
pub fn match_ref(rig: &mut RefRig, markers: &BodyMarkers, input: &MatchRefInput) -> Result<()> {
    let mut fit = Fit { rig, markers, input };
    for side in [Side::Left, Side::Right] {
        fit.fit_foot(side)?;
        fit.fit_leg(side)?;
    }
    fit.fit_spine()?;
    for side in [Side::Left, Side::Right] {
        fit.fit_arm(side)?;
        fit.fit_hand(side)?;
        fit.fit_fingers(side)?;
    }
    Ok(())
}

pub(super) struct Fit<'a> {
    pub(super) rig: &'a mut RefRig,
    pub(super) markers: &'a BodyMarkers,
    pub(super) input: &'a MatchRefInput,
}

impl Fit<'_> {
    pub(super) fn marker(&self, name: &str) -> Result<Vec3> {
        self.markers
            .get(name)
            .ok_or_else(|| MatchRefError::MissingMarker(name.to_string()))
    }

    pub(super) fn to_arm(&self, world: Vec3) -> Vec3 {
        // Blender applies the inverse of the uniform rig scale to every marker.
        world * self.input.rig_scale.recip()
    }

    pub(super) fn marker_arm(&self, name: &str) -> Result<Vec3> {
        Ok(self.to_arm(self.marker(name)?))
    }

    pub(super) fn idx(&self, name: &str) -> Result<usize> {
        self.rig
            .index_of(name)
            .ok_or_else(|| MatchRefError::MissingBone(name.to_string()))
    }

    pub(super) fn auto(&self, base: &str, side: Side) -> String {
        format!("{base}{}_auto", side.suffix())
    }

    fn fit_foot(&mut self, side: Side) -> Result<()> {
        let s = side.suffix();
        let foot = self.idx(&format!("foot_ref{s}"))?;
        let toes = self.idx(&format!("toes_ref{s}"))?;
        let ankle = self.marker_arm(&self.auto("ankle_loc", side))?;
        let toes_start = self.marker_arm(&self.auto("toes_start", side))?;
        let toes_end = self.marker_arm(&self.auto("toes_end", side))?;
        self.rig.set_head(foot, ankle);
        self.rig.set_tail(foot, toes_start);
        self.rig.align_bone_z_axis(foot, Vec3::Z);
        self.rig.set_head(toes, toes_start);
        self.rig.set_tail(toes, toes_end);
        self.rig.align_bone_z_axis(toes, Vec3::Z);

        let foot_len = self.rig.length(foot);
        let mut foot_dir = self.input.foot_dir[side.index()];
        if foot_dir.length() > 0.0 {
            foot_dir = foot_dir.normalize();
        }
        let banks = [
            ("foot_bank_01_ref", "bank_left_loc"),
            ("foot_bank_02_ref", "bank_right_loc"),
            ("foot_heel_ref", "bank_mid_loc"),
        ];
        for (bone, marker) in banks {
            let i = self.idx(&format!("{bone}{s}"))?;
            let head = self.marker_arm(&self.auto(marker, side))?;
            self.rig.set_head(i, head);
            self.rig.set_tail(i, head + foot_dir * foot_len * 0.2);
        }
        Ok(())
    }

    fn fit_leg(&mut self, side: Side) -> Result<()> {
        let s = side.suffix();
        let thigh = self.idx(&format!("thigh_ref{s}"))?;
        let leg = self.idx(&format!("leg_ref{s}"))?;
        let foot = self.idx(&format!("foot_ref{s}"))?;
        let toes = self.idx(&format!("toes_ref{s}"))?;
        let knee = self.marker_arm(&self.auto("knee_loc", side))?;
        let leg_loc = self.marker_arm(&self.auto("leg_loc", side))?;
        self.rig.set_tail(thigh, knee);
        self.rig.set_head(thigh, leg_loc);

        let thigh_head = self.rig.head(thigh);
        let midpoint = (self.rig.head(foot) + thigh_head) * 0.5;
        let mut thigh_tail = self.rig.tail(thigh);
        if thigh_tail.y > midpoint.y {
            thigh_tail = knee_fix(self.rig, thigh, leg);
        }
        let foot_head = self.rig.head(foot);
        let normal = (self.rig.tail(toes) - foot_head).cross(self.rig.tail(toes) - thigh_head);
        let thigh_tail = project_point_onto_plane(thigh_tail, thigh_head, normal);
        self.rig.set_tail(thigh, thigh_tail);

        self.rig.calculate_roll_tangent(leg, TangentRoll::PosZ);
        let leg_x = self.rig.x_axis(leg);
        self.rig.align_bone_x_axis(thigh, leg_x);
        if side.is_right() {
            self.rig.add_roll(leg, -PI);
            self.rig.add_roll(thigh, -PI);
        }
        self.fit_bot_bend(side)
    }

    fn fit_bot_bend(&mut self, side: Side) -> Result<()> {
        let s = side.suffix();
        let name = format!("bot_bend_ref{s}");
        let Some(i) = self.rig.index_of(&name) else {
            return Ok(());
        };
        let head = self.marker_arm(&self.auto("bot_empty_loc", side))?;
        let toes_end = self.marker(&self.auto("toes_end", side))?;
        let heel = self.marker(&self.auto("bank_mid_loc", side))?;
        let foot_length = (toes_end - heel).length();
        let delta = Vec3::new(0.0, foot_length / 4.0, 0.0) / self.input.rig_scale;
        self.rig.set_head(i, head);
        self.rig.set_tail(i, head + delta);
        Ok(())
    }

    fn fit_spine(&mut self) -> Result<()> {
        let root = self.idx("root_ref.x")?;
        let spine_01 = self.idx("spine_01_ref.x")?;
        let spine_02 = self.idx("spine_02_ref.x")?;
        let neck = self.idx("neck_ref.x")?;
        let head = self.idx("head_ref.x")?;
        let root_loc = self.marker_arm("root_loc_auto")?;
        let spine_01_loc = self.marker_arm("spine_01_loc_auto")?;
        let spine_02_loc = self.marker_arm("spine_02_loc_auto")?;
        let neck_loc = self.marker_arm("neck_loc_auto")?;
        let head_loc = self.marker_arm("head_loc_auto")?;
        let head_end = self.marker_arm("head_end_loc_auto")?;
        self.rig.set_head(root, root_loc);
        self.rig.set_tail(root, spine_01_loc);
        self.rig.set_tail(spine_01, spine_02_loc);
        self.rig.set_tail(spine_02, neck_loc);
        self.rig.set_head(neck, neck_loc);
        self.rig.set_tail(neck, head_loc);
        self.rig.set_tail(head, head_end);
        Ok(())
    }

    fn fit_arm(&mut self, side: Side) -> Result<()> {
        let s = side.suffix();
        let shoulder = self.idx(&format!("shoulder_ref{s}"))?;
        let arm = self.idx(&format!("arm_ref{s}"))?;
        let forearm = self.idx(&format!("forearm_ref{s}"))?;
        let base = self.marker_arm(&self.auto("shoulder_base_loc", side))?;
        let shoulder_tip = self.marker_arm(&self.auto("shoulder_loc", side))?;
        let elbow = self.marker_arm(&self.auto("elbow_loc", side))?;
        let wrist = self.marker_arm(&self.auto("hand_loc", side))?;
        self.rig.set_head(shoulder, base);
        self.rig.set_tail(shoulder, shoulder_tip);
        self.rig.set_tail(arm, elbow);
        self.rig.set_tail(forearm, wrist);

        let arm_head = self.rig.head(arm);
        let forearm_tail = self.rig.tail(forearm);
        let midpoint = (arm_head + forearm_tail) * 0.5;
        if self.rig.head(forearm).y < midpoint.y {
            let elbow = elbow_fix(self.rig, arm, forearm, midpoint);
            self.rig.set_head(forearm, elbow);
        }
        self.rig.calculate_roll_tangent(forearm, TangentRoll::NegZ);
        let forearm_x = self.rig.x_axis(forearm);
        self.rig.align_bone_x_axis(arm, forearm_x);
        if side.is_right() {
            self.rig.add_roll(arm, -PI);
            self.rig.add_roll(forearm, -PI);
        }
        Ok(())
    }
}

/// 膝盖朝后时的 IK 修正（原版 `_match_ref` 内联段）。
fn knee_fix(rig: &RefRig, thigh: usize, leg: usize) -> Vec3 {
    let thigh_head = rig.head(thigh);
    let leg_tail = rig.tail(leg);
    let leg_axis = leg_tail - thigh_head;
    let leg_midpoint = (thigh_head + leg_tail) * 0.5;
    let mut cur_vec = rig.head(leg) - leg_midpoint;
    cur_vec.z = 0.0;
    let signed = signed_angle(cur_vec, Vec3::new(0.0, -1.0, 0.0), leg_axis);
    let offset_vec = -leg_midpoint;
    let offset_knee = rig.head(leg) + offset_vec;
    if leg_axis.length_squared() == 0.0 {
        return rig.tail(thigh);
    }
    let rot = Mat3::from_axis_angle(leg_axis.normalize(), -signed);
    rot * offset_knee - offset_vec
}

/// 肘部朝前时的 IK 修正（原版 `_match_ref` 内联段）。
fn elbow_fix(rig: &RefRig, arm: usize, forearm: usize, midpoint: Vec3) -> Vec3 {
    let arm_head = rig.head(arm);
    let arm_axis = rig.tail(forearm) - arm_head;
    let mut cur_vec = rig.head(forearm) - midpoint;
    cur_vec.z = 0.0;
    let signed = signed_angle(cur_vec, Vec3::new(0.0, 1.0, 0.0), arm_axis);
    let offset_elbow = rig.head(forearm) - midpoint;
    if arm_axis.length_squared() == 0.0 {
        return rig.head(forearm);
    }
    let rot = Mat3::from_axis_angle(arm_axis.normalize(), signed);
    rot * offset_elbow + midpoint
}
