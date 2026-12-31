//! ARP default IK foot, without the optional roll-break driver.
use super::{Mat3, PoseState, RigBind, Vec3};
use glam::Mat4;

/// Rest pivot in Studio coordinates, TRANSFORM ranges in armature units/radians.
#[derive(Clone, Copy, Debug)]
pub struct ArpFootPivot {
    pub center: Vec3,
    pub axis: Vec3,
    pub input: [f32; 2],
    pub output: [f32; 2],
    pub limits: [f32; 2],
    pub extrapolate: bool,
}

impl ArpFootPivot {
    fn rotation(self, value: f32) -> Option<Mat4> {
        let [lo, hi] = self.input;
        let [min, max] = self.limits;
        if hi <= lo || min > max || !min.is_finite() || !max.is_finite() { return None; }
        let t = (value - lo) / (hi - lo);
        let t = if self.extrapolate { t } else { t.clamp(0.0, 1.0) };
        let angle = self.output[0] + t * (self.output[1] - self.output[0]);
        // LIMIT_ROTATION reads the Euler decomposition of the local matrix.
        let angle = angle.sin().atan2(angle.cos()).clamp(min, max);
        let r = Mat3::from_axis_angle(self.axis.try_normalize()?, angle);
        let m = Mat4::from_mat3_translation(r, self.center - r * self.center);
        m.is_finite().then_some(m)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ArpFootRoll {
    pub banks: [ArpFootPivot; 2],
    pub heel: ArpFootPivot,
    pub tip: ArpFootPivot,
}

impl ArpFootRoll {
    /// Cumulative rest-to-pose matrices, in ARP parent order.
    pub fn stages(&self, cursor: Vec3) -> Option<[Mat4; 4]> {
        if !cursor.is_finite() { return None; }
        let x = cursor.x.clamp(-1.0, 1.0);
        let first = self.banks[0].rotation(cursor.z)?;
        let second = first * self.banks[1].rotation(cursor.z)?;
        let heel = second * self.heel.rotation(x)?;
        let tip = heel * self.tip.rotation(x)?;
        Some([first, second, heel, tip])
    }
}

pub(super) fn ik_basis(rest: Mat3) -> Option<Mat3> {
    let y = rest.y_axis.reject_from_normalized(Vec3::Z).try_normalize()?;
    Some(Mat3::from_cols(y.cross(Vec3::Z), y, Vec3::Z))
}

fn ik_parent(bind: &RigBind, end: usize, rest: &PoseState, local: Mat4) -> Option<Mat4> {
    let basis = ik_basis(bind.world_rotation(end, rest))?;
    let origin = Mat4::from_mat3_translation(basis, bind.bone_head(end));
    let parent = origin * local * origin.inverse();
    parent.is_finite().then_some(parent)
}

impl PoseState {
    pub fn arp_toe_rotation(&self, bind: &RigBind, id: &str) -> Option<Vec3> {
        self.arp_foot_cursor(bind, id)?;
        Some(self.toe_euler[usize::from(id == "foot_r")])
    }

    /// Local c_toes_ik XYZ angles in radians, independent of the foot cursor.
    pub fn change_arp_toe_rotation(&mut self, bind: &RigBind, id: &str, angles: Vec3) -> bool {
        let Some(cursor) = self.arp_foot_cursor(bind, id) else { return false };
        if !angles.is_finite() { return false; }
        let side = usize::from(id == "foot_r");
        let old = self.toe_euler[side];
        if angles == old { return true; }
        let Some(chain) = super::controller_by_id(id).and_then(|d| d.ik_chain) else { return false };
        let Some(target) = super::ik_end_position(bind, self, chain) else { return false };
        self.toe_euler[side] = angles;
        if self.solve_cursor_target(bind, chain, target, cursor) { return true; }
        self.toe_euler[side] = old;
        false
    }

    pub fn arp_foot_cursor(&self, bind: &RigBind, id: &str) -> Option<Vec3> {
        let side = match id { "foot_l" => 0, "foot_r" => 1, _ => return None };
        bind.foot_rolls[side]?;
        Some(self.foot_cursor[side])
    }

    pub fn change_arp_foot_cursor(&mut self, bind: &RigBind, id: &str, cursor: Vec3) -> bool {
        let Some(old) = self.arp_foot_cursor(bind, id) else { return false };
        if !cursor.is_finite() || cursor.y != 0.0 { return false; }
        if old == cursor { return true; }
        let Some(chain) = super::controller_by_id(id).and_then(|d| d.ik_chain) else { return false };
        let Some(target) = super::ik_end_position(bind, self, chain) else { return false };
        self.solve_cursor_target(bind, chain, target, cursor)
    }

    pub(super) fn solve_cursor_target(&mut self, bind: &RigBind, chain: [&str; 3], target: Vec3, cursor: Vec3) -> bool {
        if let Some((scale, local)) = self.unscaled_ik_target(bind, target) {
            let mut next = self.clone();
            next.set_arp_root_scale(bind, 1.0);
            if !next.solve_cursor_target(bind, chain, local, cursor) { return false; }
            next.set_arp_root_scale(bind, scale);
            *self = next;
            return true;
        }
        let (side, id) = match chain[2] {
            "foot.l" => (0, "foot_l"), "foot.r" => (1, "foot_r"), _ => return false,
        };
        let Some(rig) = bind.foot_rolls[side] else { return false };
        let Some(end) = bind.bone_index(chain[2]) else { return false };
        let rest = Self::rest(bind.bone_count());
        let rest_axes = bind.world_rotation(end, &rest);
        let Some(basis) = ik_basis(rest_axes) else { return false };
        let axes = bind.world_rotation(end, self) * self.ik_offset(end).1;
        let local = Mat4::from_mat3_translation(
            basis.transpose() * axes * rest_axes.transpose() * basis,
            basis.transpose() * (target - bind.bone_head(end)),
        );
        let toe = self.toe_euler[side];
        let toe_local = Mat3::from_rotation_z(toe.z) * Mat3::from_rotation_y(toe.y)
            * Mat3::from_rotation_x(toe.x);
        if !self.solve_arp_foot_ik(bind, id, &rig, local, cursor, toe_local) { return false; }
        // The visible control precedes the bank/heel stack. Its offset is
        // relative to the evaluated ankle, including unreachable IK motion.
        let ankle = super::compute_joint_matrices(bind, self)[end].transform_point3(bind.bone_head(end));
        let inverse = bind.world_rotation(end, self).transpose();
        self.set_ik_offset(end, inverse * (target - ankle), inverse * axes);
        self.foot_cursor[side] = cursor;
        true
    }

    /// Absolute cursor and local c_toes_ik rotation with neutral c_foot_ik.
    pub fn solve_arp_foot_roll(&mut self, bind: &RigBind, id: &str, rig: &ArpFootRoll,
        cursor: Vec3, toe_local: Mat3) -> bool {
        self.solve_arp_foot_ik(bind, id, rig, Mat4::IDENTITY, cursor, toe_local)
    }

    /// c_foot_ik matrix_basis (local translation in Studio units), cursor in
    /// armature units. c_leg_pole inherits the parent before the bank stack.
    pub fn solve_arp_foot_ik(&mut self, bind: &RigBind, id: &str, rig: &ArpFootRoll,
        ik_local: Mat4, cursor: Vec3, toe_local: Mat3) -> bool {
        if !matches!(id, "foot_l" | "foot_r") || !toe_local.is_finite() || !ik_local.is_finite() { return false; }
        let Some([_, _, _, roll]) = rig.stages(cursor) else { return false };
        let Some(end) = super::controller_by_id(id).and_then(|d| bind.bone_index(d.bone)) else { return false };
        let Some(toe) = bind.parent_index.iter().enumerate().position(|(i, p)|
            *p == Some(end) && bind.names[i].starts_with("toes_01.")) else { return false };
        let rest = Self::rest(bind.bone_count());
        let Some(chain) = super::controller_by_id(id).and_then(|d| d.ik_chain) else { return false };
        let [Some(root), Some(mid), _] = chain.map(|n| bind.bone_index(n)) else { return false };
        let (Some(upper), Some(lower)) = (bind.parent_index[mid], bind.parent_index[end]) else { return false };
        let Some(parent) = ik_parent(bind, end, &rest, ik_local) else { return false };
        let delta = parent * roll;
        let rotation = Mat3::from_mat4(delta);
        let target = delta.transform_point3(bind.bone_head(end));
        for i in [root, upper, mid, lower] { self.limb_lengths[i] = 1.0; }
        self.set_ik_offset(end, Vec3::ZERO, Mat3::IDENTITY);
        let foot = rotation * bind.world_rotation(end, &rest);
        self.apply_world_delta(bind, end, foot * bind.world_rotation(end, self).transpose());
        super::solve_with_foot_parent(bind, self, chain, target, -Vec3::Y, Some(parent));
        // toes_01 copies the controller independently of foot_ik tracking.
        let desired = rotation * bind.world_rotation(toe, &rest) * toe_local;
        self.apply_world_delta(bind, toe, desired * bind.world_rotation(toe, self).transpose());
        true
    }
}
