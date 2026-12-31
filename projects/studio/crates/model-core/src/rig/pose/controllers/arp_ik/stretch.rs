//! ARP auto_stretch drives the second IK constraint's influence.
use super::super::{ik_end_position, solve_two_bone_ik};
use super::{PoseState, RigBind, stretch_target};
use glam::{Mat3, Quat, Vec2, Vec3};

type Point = (f32, f32);
type Solution = ([Point; 2], [f32; 2]);

impl PoseState {
    pub fn arp_ik_twist(&self, id: &str) -> Option<f32> {
        match id {
            "hand_l" => Some(self.arm_twist[0]),
            "hand_r" => Some(self.arm_twist[1]),
            "foot_l" => Some(self.thigh_twist[0]),
            "foot_r" => Some(self.thigh_twist[1]),
            _ => None,
        }
    }

    /// The shoulder property is independent of c_arm_twist_offset's local Y rotation.
    pub fn change_arp_ik_twist(&mut self, bind: &RigBind, id: &str, angle: f32) {
        let Some(chain) = super::super::controller_by_id(id).and_then(|d| d.ik_chain) else {
            return;
        };
        if self.arp_ik_twist(id) == Some(angle)
            || chain.iter().any(|n| bind.bone_index(n).is_none())
        {
            return;
        }
        let Some(target) = ik_end_position(bind, self, chain) else {
            return;
        };
        let arm = id.starts_with("hand");
        let changed = if arm {
            let offset = self.arm_twist_offset[usize::from(id == "hand_r")];
            self.set_arp_arm_twist(id, angle, offset)
        } else {
            self.set_arp_thigh_twist(id, angle)
        };
        if changed {
            solve_two_bone_ik(
                bind,
                self,
                chain,
                target,
                if arm { Vec3::Y } else { -Vec3::Y },
            );
        }
    }

    /// Re-evaluate the selected IK control without losing its unreachable offset.
    pub fn change_arp_stretch(
        &mut self,
        bind: &RigBind,
        chain: [&str; 3],
        length: f32,
        influence: f32,
    ) {
        let [Some(_), Some(_), Some(end)] = chain.map(|name| bind.bone_index(name)) else {
            return;
        };
        if self.arp_stretch(end) == Some((length, influence)) {
            return;
        }
        let Some(target) = ik_end_position(bind, self, chain) else {
            return;
        };
        if self.set_arp_stretch_influence(end, length, influence) {
            let pole = if chain[2].starts_with("hand.") {
                Vec3::Y
            } else {
                -Vec3::Y
            };
            solve_two_bone_ik(bind, self, chain, target, pole);
        }
    }

    /// Reset one c_traj-relative channel. Stretch properties are independent.
    pub fn reset_arp_ik(&mut self, bind: &RigBind, chain: [&str; 3], rotation: bool) {
        let [Some(_), Some(_), Some(end)] = chain.map(|name| bind.bone_index(name)) else {
            return;
        };
        let (global, origin) = if let Some(root) = bind.bone_index("root.x") {
            let (global, displacement) = self.trajectory(bind, root);
            let shift = self.translation(root) - displacement;
            (global, shift + global * bind.bone_head(end) * self.scale(root))
        } else {
            (Mat3::IDENTITY, bind.bone_head(end))
        };
        let target = if rotation {
            let Some(target) = ik_end_position(bind, self, chain) else {
                return;
            };
            let rest = bind.world_rotation(end, &Self::rest(bind.bone_count()));
            let axes = global * rest;
            self.set_ik_offset(end, Vec3::ZERO, Mat3::IDENTITY);
            self.apply_world_delta(bind, end, axes * bind.world_rotation(end, self).transpose());
            target
        } else {
            origin
        };
        let pole = if chain[2].starts_with("hand.") {
            Vec3::Y
        } else {
            -Vec3::Y
        };
        solve_two_bone_ik(bind, self, chain, target, pole);
    }

    /// Return the current length and auto_stretch value for a valid endpoint.
    pub fn arp_stretch(&self, end: usize) -> Option<(f32, f32)> {
        (end < self.angles.len()).then(|| {
            self.stretch_controls
                .iter()
                .find(|entry| entry.0 == end)
                .map(|&(_, length, influence)| (length, influence))
                .unwrap_or((1.0, 0.0))
        })
    }

    /// Set the continuous hand/foot IK influence. Invalid input leaves the pose intact.
    pub fn set_arp_stretch_influence(&mut self, end: usize, length: f32, influence: f32) -> bool {
        if end >= self.angles.len()
            || !(0.1..=4.0).contains(&length)
            || !(0.0..=1.0).contains(&influence)
        {
            return false;
        }
        self.stretch_controls.retain(|entry| entry.0 != end);
        if influence != 0.0 || length != 1.0 {
            self.stretch_controls.push((end, length, influence));
        }
        true
    }
}

pub(in crate::rig::pose::controllers) fn solve(
    lengths: [f32; 2],
    distance: f32,
    joint: Point,
    tip: Point,
    pole: bool,
    influence: f32,
) -> Solution {
    // iksolver_plugin.cc: a disabled constraint is omitted from the tree.
    if influence == 0.0 {
        return ([joint, tip], [1.0; 2]);
    }
    let target = if pole || influence == 1.0 {
        (distance, 0.0)
    } else {
        let keep = 1.0 - influence;
        (influence * distance + keep * tip.0, keep * tip.1)
    };
    let solved = stretch_target(lengths, target, joint, tip, pole);
    if !pole || influence == 1.0 {
        return solved;
    }
    blend_basis([joint, tip], solved, influence)
}

// With a pole Blender blends each local basis change against identity.
// For coplanar segments these rotations have one common normal. The child
// receives its parent's rotation and scale before its own local change.
fn blend_basis(before: [Point; 2], (after, scale): Solution, t: f32) -> Solution {
    let segments = |points: [Point; 2]| {
        let [a, b] = points.map(Vec2::from);
        [a, b - a]
    };
    let [a, b] = segments(before);
    let [c, d] = segments(after);
    let rotation =
        |from: Vec2, to: Vec2| Quat::from_rotation_z(from.perp_dot(to).atan2(from.dot(to)));
    let root = rotation(a, c);
    let local = root.conjugate() * rotation(b, d);
    let first = Quat::IDENTITY.slerp(root, t);
    let second = first * Quat::IDENTITY.slerp(local, t);
    let upper = (1.0 - t) + t * scale[0];
    let relative = if scale[0] == 0.0 {
        1.0
    } else {
        scale[1] / scale[0]
    };
    let lower = upper * ((1.0 - t) + t * relative);
    let mid = first * a.extend(0.0) * upper;
    let end = mid + second * b.extend(0.0) * lower;
    ([mid, end].map(|p: Vec3| (p.x, p.y)), [upper, lower])
}

#[test]
fn invalid_channel_preserves_previous_value_and_reset() {
    let mut pose = PoseState::rest(3);
    assert!(pose.set_arp_stretch_influence(2, 1.2, 0.375));
    for bad in [0.099, 4.001, f32::NAN, f32::INFINITY] {
        assert!(!pose.set_arp_stretch_influence(2, bad, 0.5));
    }
    for bad in [-0.1, 1.01, f32::NAN, f32::INFINITY] {
        assert!(!pose.set_arp_stretch_influence(2, 1.0, bad));
    }
    assert_eq!(pose.stretch_controls, [(2, 1.2, 0.375)]);
    pose.set_arp_stretch(2, 1.0, false);
    assert!(pose.stretch_controls.is_empty());
}
