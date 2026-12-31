//! ARP ik_fk_switch endpoints. Each limb keeps its inactive controls.
use super::{Mat3, PoseState, RigBind, Vec3, controller_by_id, ik_end_position, solve_two_bone_ik};

#[derive(Clone, Copy, PartialEq, Default)]
pub(in crate::rig::pose) struct LimbMode {
    euler: [Vec3; 3],
    toe: Vec3,
    length: Option<f32>,
    pole: Option<Vec3>,
    // Unrolled control in c_traj space, retained while FK is active.
    ik: Option<(Vec3, Mat3)>,
    blend: f32,
}

fn slot(id: &str) -> Option<usize> {
    ["hand_l", "hand_r", "foot_l", "foot_r"]
        .iter()
        .position(|&s| s == id)
}

impl PoseState {
    pub(super) fn matched_pole(&self, end: &str) -> Option<Vec3> {
        let i = ["hand.l", "hand.r", "foot.l", "foot.r"]
            .iter()
            .position(|&s| s == end)?;
        self.limb_modes[i].pole
    }

    pub fn arp_fk_toes(&self, id: &str) -> Option<Vec3> {
        let i = slot(id).filter(|&i| i >= 2)?;
        Some(self.limb_modes[i].toe)
    }

    pub fn change_arp_fk_toes(&mut self, bind: &RigBind, id: &str, toe: Vec3) -> bool {
        let Some(i) = slot(id).filter(|&i| i >= 2) else {
            return false;
        };
        if !self.arp_fk_active(id) || !toe.is_finite() {
            return false;
        }
        let mut next = self.clone();
        next.limb_modes[i].toe = toe;
        if !next.refresh_fk(bind, id) {
            return false;
        }
        *self = next;
        true
    }

    /// ARP get_ik_pole_pos for a two-bone chain, with the default pole distance.
    pub fn match_arp_ik(&mut self, bind: &RigBind, id: &str) -> bool {
        let Some(i) = slot(id) else { return false };
        if self.arp_fk_influence(id) != Some(1.0) {
            return false;
        }
        let Some(root) = bind.bone_index("root.x") else {
            return false;
        };
        let Some(chain) = controller_by_id(id).and_then(|d| d.ik_chain) else {
            return false;
        };
        let [Some(a), Some(b), Some(end)] = chain.map(|n| bind.bone_index(n)) else {
            return false;
        };
        let joints = super::compute_joint_matrices(bind, self);
        let [start, middle, target] =
            [a, b, end].map(|j| joints[j].transform_point3(bind.bone_head(j)));
        let Some(axis) = (target - start).try_normalize() else {
            return false;
        };
        let offset = middle - (start + target) * 0.5;
        let Some(bend) = (offset - axis * offset.dot(axis)).try_normalize() else {
            return false;
        };
        let pole = middle + bend * middle.distance(start);
        let scale = self.scale(root);
        let (global, displacement) = self.trajectory(bind, root);
        let origin = self.translation(root) - displacement;
        let axes = bind.world_rotation(end, self);
        let local_pole = if i < 2 {
            joints[root].inverse().transform_point3(pole)
        } else {
            let rest = bind.world_rotation(end, &Self::rest(bind.bone_count()));
            bind.bone_head(end) + rest * axes.transpose() * (pole - target) / scale
        };
        if !local_pole.is_finite() {
            return false;
        }
        let mut next = self.clone();
        next.limb_modes[i].pole = Some(local_pole);
        next.limb_modes[i].ik = Some((
            global.transpose() * (target - origin) / scale,
            global.transpose() * axes,
        ));
        let Some((_, auto)) = self.arp_stretch(end) else {
            return false;
        };
        if !next.set_arp_stretch_influence(end, self.arp_fk_length(id).unwrap(), auto) {
            return false;
        }
        if i >= 2 {
            next.foot_cursor[i - 2] = Vec3::ZERO;
            next.toe_euler[i - 2] = next.limb_modes[i].toe;
        }
        if !next.switch_arp_fk(bind, id, false) {
            return false;
        }
        *self = next;
        true
    }

    pub fn arp_fk_length(&self, id: &str) -> Option<f32> {
        Some(self.limb_modes[slot(id)?].length.unwrap_or(1.0))
    }

    pub fn change_arp_fk_length(&mut self, bind: &RigBind, id: &str, length: f32) -> bool {
        let Some(i) = slot(id) else { return false };
        if !self.arp_fk_active(id) || !length.is_finite() || length <= 0.0 {
            return false;
        }
        let mut next = self.clone();
        next.limb_modes[i].length = Some(length);
        if !next.refresh_fk(bind, id) {
            return false;
        }
        *self = next;
        true
    }

    pub fn arp_fk_active(&self, id: &str) -> bool {
        slot(id).is_some_and(|i| self.limb_modes[i].ik.is_some())
    }

    pub fn arp_fk_angles(&self, id: &str) -> Option<[Vec3; 3]> {
        Some(self.limb_modes[slot(id)?].euler)
    }

    pub fn arp_fk_influence(&self, id: &str) -> Option<f32> {
        let mode = self.limb_modes[slot(id)?];
        Some(if mode.ik.is_some() { mode.blend } else { 0.0 })
    }

    /// Change ik_fk_switch while retaining both independent control poses.
    pub fn set_arp_fk_influence(&mut self, bind: &RigBind, id: &str, value: f32) -> bool {
        let Some(i) = slot(id) else { return false };
        if !(0.0..=1.0).contains(&value) {
            return false;
        }
        if self.arp_fk_influence(id) == Some(value) {
            return true;
        }
        if matches!(value, 0.0 | 1.0) {
            return self.switch_arp_fk(bind, id, value == 1.0);
        }
        let mut next = self.clone();
        if !next.switch_arp_fk(bind, id, true) {
            return false;
        }
        next.limb_modes[i].blend = value;
        if !next.refresh_fk(bind, id) {
            return false;
        }
        *self = next;
        true
    }

    /// Edit the IK controls at their endpoint and reapply the current blend.
    pub fn edit_arp_ik(
        &mut self,
        bind: &RigBind,
        id: &str,
        edit: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        let Some(amount) = self.arp_fk_influence(id) else {
            return false;
        };
        if amount == 1.0 {
            return false;
        }
        let mut next = self.clone();
        if !next.switch_arp_fk(bind, id, false)
            || !edit(&mut next)
            || !next.set_arp_fk_influence(bind, id, amount)
        {
            return false;
        }
        *self = next;
        true
    }

    pub(super) fn refresh_fk(&mut self, bind: &RigBind, id: &str) -> bool {
        let Some(i) = slot(id) else { return false };
        let amount = self.limb_modes[i].blend;
        if self.limb_modes[i].ik.is_none() || amount == 1.0 {
            return self.evaluate_fk(bind, id);
        }
        if let Some((scale, _)) = self.unscaled_ik_target(bind, Vec3::ZERO) {
            let mut unit = self.clone();
            unit.set_arp_root_scale(bind, 1.0);
            if !unit.refresh_fk(bind, id) {
                return false;
            }
            unit.set_arp_root_scale(bind, scale);
            *self = unit;
            return true;
        }
        let mut ik = self.clone();
        let mut fk = self.clone();
        if !ik.switch_arp_fk(bind, id, false) || !fk.evaluate_fk(bind, id) {
            return false;
        }
        let Ok(pose) = super::arp_ik::blend::blend(bind, id, self, &ik, &fk, amount) else {
            return false;
        };
        *self = pose;
        true
    }

    fn evaluate_fk(&mut self, bind: &RigBind, id: &str) -> bool {
        let Some(angles) = self.arp_fk_angles(id) else {
            return false;
        };
        let channels = angles.map(|v| {
            Mat3::from_rotation_z(v.z) * Mat3::from_rotation_y(v.y) * Mat3::from_rotation_x(v.x)
        });
        if !self.solve_arp_limb(bind, id, Vec3::ZERO, Mat3::IDENTITY, Some(channels)) {
            return false;
        }
        if let Some(i) = slot(id).filter(|&i| i >= 2) {
            let v = self.limb_modes[i].toe;
            if v != Vec3::ZERO {
                let Some(toe) = bind.bone_index(if i == 2 { "toes_01.l" } else { "toes_01.r" })
                else {
                    return false;
                };
                let basis = bind.world_rotation(toe, self);
                let local = Mat3::from_rotation_z(v.z)
                    * Mat3::from_rotation_y(v.y)
                    * Mat3::from_rotation_x(v.x);
                self.apply_world_delta(bind, toe, basis * local * basis.transpose());
            }
        }
        true
    }

    /// Match the default two-segment FK controls to the evaluated IK pose.
    /// Invert the same parent/rest bases used by solve_arp_limb, then apply
    /// ARP's elbow/knee local Z hinge restriction before switching channels.
    pub fn match_arp_fk(&mut self, bind: &RigBind, id: &str) -> bool {
        let Some(i) = slot(id) else { return false };
        if self.arp_fk_active(id) {
            return false;
        }
        let Some(chain) = controller_by_id(id).and_then(|d| d.ik_chain) else {
            return false;
        };
        let [Some(root), Some(mid), Some(end)] = chain.map(|s| bind.bone_index(s)) else {
            return false;
        };
        let (Some(parent), Some(upper)) = (bind.parent_index[root], bind.parent_index[mid]) else {
            return false;
        };
        let base = if i < 2 {
            bind.parent_index[parent].unwrap_or(parent)
        } else {
            parent
        };
        let rest = Self::rest(bind.bone_count());
        let axes = |j| bind.world_rotation(j, &rest);
        let delta = |j| bind.world_rotation(j, self) * axes(j).transpose();
        let local = |basis: Mat3, parent: Mat3, child: Mat3| {
            let m = basis.transpose() * parent.transpose() * child * basis;
            let (z, y, x) = m.to_euler(glam::EulerRot::ZYX);
            Vec3::new(x, y, z)
        };
        let mut next = self.clone();
        let Some((manual, auto)) = self.arp_stretch(end) else {
            return false;
        };
        let length = if auto == 0.0 {
            manual
        } else {
            let a = bind.bone_head(root).distance(bind.bone_head(mid));
            let b = bind.bone_head(mid).distance(bind.bone_head(end));
            (a * self.limb_lengths[root] + b * self.limb_lengths[mid]) / (a + b)
        };
        if !length.is_finite() || length <= 0.0 {
            return false;
        }
        next.limb_modes[i].length = Some(length);
        let mut last = axes(end);
        if i >= 2 {
            let Some(basis) = super::arp_foot::ik_basis(last) else {
                return false;
            };
            last = basis;
            let Some(toe) = bind.bone_index(if i == 2 { "toes_01.l" } else { "toes_01.r" }) else {
                return false;
            };
            next.limb_modes[i].toe = local(axes(toe), delta(end), delta(toe));
        }
        let hinge = local(axes(mid), delta(upper), delta(mid));
        let angles = [
            local(axes(upper), delta(base), delta(upper)),
            Vec3::Z * hinge.z,
            local(last, delta(mid), delta(end)),
        ];
        if !angles.iter().all(|a| a.is_finite()) {
            return false;
        }
        next.limb_modes[i].euler = angles;
        if !next.switch_arp_fk(bind, id, true) {
            return false;
        }
        *self = next;
        true
    }

    pub fn change_arp_fk_angles(&mut self, bind: &RigBind, id: &str, angles: [Vec3; 3]) -> bool {
        let Some(i) = slot(id) else { return false };
        if !self.arp_fk_active(id) || !angles.iter().all(|v| v.is_finite()) {
            return false;
        }
        let old = self.limb_modes[i].euler;
        self.limb_modes[i].euler = angles;
        if self.refresh_fk(bind, id) {
            return true;
        }
        self.limb_modes[i].euler = old;
        false
    }

    pub fn switch_arp_fk(&mut self, bind: &RigBind, id: &str, fk: bool) -> bool {
        let Some(i) = slot(id) else { return false };
        if self.arp_fk_active(id) == fk {
            if !fk || self.limb_modes[i].blend == 1.0 {
                return true;
            }
            let mut next = self.clone();
            next.limb_modes[i].blend = 1.0;
            if !next.evaluate_fk(bind, id) {
                return false;
            }
            *self = next;
            return true;
        }
        let Some(chain) = controller_by_id(id).and_then(|d| d.ik_chain) else {
            return false;
        };
        let Some(root) = bind.bone_index("root.x") else {
            return false;
        };
        let [Some(_), Some(_), Some(end)] = chain.map(|s| bind.bone_index(s)) else {
            return false;
        };
        let (rotation, displacement) = self.trajectory(bind, root);
        let origin = self.translation(root) - displacement;
        let scale = self.scale(root);
        if let Some((point, axes)) = self.limb_modes[i].ik {
            let target = origin + rotation * (point * scale);
            let previous = self.clone();
            self.limb_modes[i].ik = None;
            self.limb_modes[i].blend = 0.0;
            self.set_ik_offset(end, Vec3::ZERO, Mat3::IDENTITY);
            self.apply_world_delta(
                bind,
                end,
                rotation * axes * bind.world_rotation(end, self).transpose(),
            );
            if i >= 2 && bind.foot_rolls[i - 2].is_some() {
                if !self.solve_cursor_target(bind, chain, target, self.foot_cursor[i - 2]) {
                    *self = previous;
                    return false;
                }
                return true;
            }
            solve_two_bone_ik(
                bind,
                self,
                chain,
                target,
                if i < 2 { Vec3::Y } else { -Vec3::Y },
            );
            true
        } else {
            let Some(target) = ik_end_position(bind, self, chain) else {
                return false;
            };
            let axes = bind.world_rotation(end, self) * self.ik_offset(end).1;
            let saved = (
                rotation.transpose() * (target - origin) / scale,
                rotation.transpose() * axes,
            );
            if !self.refresh_fk(bind, id) {
                return false;
            }
            self.limb_modes[i].ik = Some(saved);
            self.limb_modes[i].blend = 1.0;
            true
        }
    }
}
