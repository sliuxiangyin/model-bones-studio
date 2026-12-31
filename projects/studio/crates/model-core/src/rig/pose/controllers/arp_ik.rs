//! Default ARP two-segment IK translation and rotation, one twist per segment.
//! Resolve the evaluated rotations on the deform-only hierarchy.
use super::{Mat3, PoseState, Quat, RigBind, Vec3, compute_joint_matrices};

pub(super) mod blend;
pub use blend::ArpLimbBlend;

impl PoseState {
    /// ARP's neutral controls still evaluate the limb constraints.
    pub fn reset_arp_controls(&mut self, bind: &RigBind) {
        self.reset_all();
        let mut neutral = self.clone();
        for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
            let Some(end) = super::controller_by_id(id).and_then(|def| bind.bone_index(def.bone)) else { return };
            if !neutral.solve_arp_limb(bind, id, bind.bone_head(end), Mat3::IDENTITY, None) {
                return;
            }
        }
        *self = neutral;
    }

    /// Absolute c_shoulder.arm_twist and c_arm_twist_offset local Y in radians.
    /// Set before solving the corresponding hand target or FK chain.
    pub fn set_arp_arm_twist(&mut self, id: &str, shoulder: f32, offset: f32) -> bool {
        let side = match id {
            "hand_l" => 0,
            "hand_r" => 1,
            _ => return false,
        };
        if !(-6.0..=6.0).contains(&shoulder) || !offset.is_finite() {
            return false;
        }
        self.arm_twist[side] = shoulder;
        self.arm_twist_offset[side] = offset;
        true
    }

    /// Absolute c_thigh_b.thigh_twist in radians for the next leg solves.
    pub fn set_arp_thigh_twist(&mut self, id: &str, angle: f32) -> bool {
        let side = match id {
            "foot_l" => 0,
            "foot_r" => 1,
            _ => return false,
        };
        if !(-6.0..=6.0).contains(&angle) {
            return false;
        }
        self.thigh_twist[side] = angle;
        true
    }

    /// Set c_hand_ik / c_foot_ik properties for subsequent target solves.
    pub fn set_arp_stretch(&mut self, end: usize, length: f32, auto: bool) {
        self.set_arp_stretch_influence(end, length, if auto { 1.0 } else { 0.0 });
    }

    /// Evaluate the two endpoints of ik_fk_switch. FK channels are local
    /// matrices in proximal, distal, hand/foot order. IK keeps its own target.
    pub fn solve_arp_limb(&mut self, bind: &RigBind, id: &str, target: Vec3, ik_delta: Mat3, fk: Option<[Mat3; 3]>) -> bool {
        self.solve_arp_limb_with_length(bind, id, target, ik_delta, fk, self.arp_fk_length(id).unwrap_or(1.0))
    }

    fn solve_arp_limb_with_length(&mut self, bind: &RigBind, id: &str, target: Vec3, ik_delta: Mat3, fk: Option<[Mat3; 3]>, fk_length: f32) -> bool {
        // FK tracking and rest-axis extraction both require unit-length axes.
        // Keep c_traj scale outside the segment solver, as for direct IK edits.
        if let Some((scale, local)) = self.unscaled_ik_target(bind, target) {
            let mut next = self.clone();
            next.set_arp_root_scale(bind, 1.0);
            if !next.solve_arp_limb_with_length(bind, id, local, ik_delta, fk, fk_length) { return false; }
            next.set_arp_root_scale(bind, scale);
            *self = next;
            return true;
        }
        let Some(chain) = super::controller_by_id(id).and_then(|d| d.ik_chain) else { return false };
        let [Some(root), Some(mid), Some(end)] = chain.map(|n| bind.bone_index(n)) else { return false };
        let (Some(upper), Some(lower), Some(parent)) = (bind.parent_index[mid], bind.parent_index[end], bind.parent_index[root]) else { return false };
        let arm = id.starts_with("hand");
        let neutral = Self::rest(bind.bone_count());
        let rest = |i| bind.world_rotation(i, &neutral);
        let basis = if arm {
            rest(end)
        } else {
            let Some(basis) = super::arp_foot::ik_basis(rest(end)) else { return false };
            basis
        };
        let mut next = self.clone();
        for i in [root, upper, mid, lower] { next.limb_lengths[i] = 1.0; }
        next.set_ik_offset(end, Vec3::ZERO, Mat3::IDENTITY);
        if let Some([first, second, last]) = fk {
            let joints = compute_joint_matrices(bind, &next);
            let s = joints[root].transform_point3(bind.bone_head(root));
            let base = if arm { bind.parent_index[parent].unwrap_or(parent) } else { parent };
            let a = Mat3::from_mat4(joints[base]) * rest(upper) * first * rest(upper).transpose();
            let b = a * rest(mid) * second * rest(mid).transpose();
            let c = b * basis * last * basis.transpose();
            let length = fk_length;
            let m = s + a * (bind.bone_head(mid) - bind.bone_head(root)) * length;
            let e = m + b * (bind.bone_head(end) - bind.bone_head(mid)) * length;
            if !apply_segments(bind, &mut next, [root,mid,end], [s,m,e], arm, Vec3::ZERO, Vec3::ZERO,
                Some([a * rest(upper), b * rest(mid), c * rest(end)])) { return false; }
            for i in [root, upper, mid, lower] { next.limb_lengths[i] = length; }
        } else {
            let control = basis * ik_delta * basis.transpose() * rest(end);
            next.apply_world_delta(bind, end, control * bind.world_rotation(end, &next).transpose());
            super::solve_two_bone_ik(bind, &mut next, chain, target, if arm { Vec3::Y } else { -Vec3::Y });
        }
        // Neutral c_toes_fk inherits foot_fk, c_toes_ik follows the IK
        // controller even when foot_ik tracks a target outside leg reach.
        if !arm {
            let delta = if fk.is_some() { bind.world_rotation(end, &next) * rest(end).transpose() }
                else { basis * ik_delta * basis.transpose() };
            for (i, p) in bind.parent_index.iter().enumerate() {
                if *p == Some(end) && bind.names[i].starts_with("toes_01.") {
                    next.apply_world_delta(bind, i, delta * rest(i) * bind.world_rotation(i, &next).transpose());
                }
            }
        }
        *self = next;
        true
    }

    /// Convert a local control rotation to world space. In the default ARP
    /// alignment c_foot_ik is horizontal even when the foot bone points down.
    pub fn rotate_arp_local(&mut self, bind: &RigBind, end: usize, local: Mat3) {
        let mut axes = bind.world_rotation(end, self) * self.ik_offset(end).1;
        if bind.names[end].starts_with("foot.") {
            let rest = bind.world_rotation(end, &Self::rest(bind.bone_count()));
            if let Some(basis) = super::arp_foot::ik_basis(rest) {
                axes = axes * rest.transpose() * basis;
            }
        }
        self.apply_world_delta(bind, end, axes * local * axes.transpose());
    }

    /// c_root_master.x starts at the tail of the reversed root.x. Keep c_traj
    /// controls fixed, unlike a global move of the entire character.
    pub fn apply_arp_cog(&mut self, bind: &RigBind, shift: Vec3, rotation: Mat3) {
        let Some(root) = bind.bone_index("root.x") else { return };
        let before = self.clone();
        let joint = compute_joint_matrices(bind, &before)[root];
        let offset = joint.transform_vector3(bind.bone_head(root) - bind.bone_tail(root));
        let global = Mat3::from_mat4(joint) * Mat3::from_quat(self.cog.1).transpose() / self.scale(root);
        self.cog.0 += global.transpose() * shift / self.scale(root);
        self.cog.1 = (Quat::from_mat3(&(global.transpose() * rotation * global)) * self.cog.1).normalize();
        self.translations[root] += shift + (rotation * offset - offset);
        self.apply_world_delta(bind, root, rotation);
        self.retarget_arp(bind, &before, root, true);
    }

    pub(super) fn trajectory(&self, bind: &RigBind, root: usize) -> (Mat3, Vec3) {
        let total = bind.world_rotation(root, self) * bind.bone_axes(root).transpose();
        let global = total * Mat3::from_quat(self.cog.1).transpose();
        let offset = bind.bone_head(root) - bind.bone_tail(root);
        let scale = self.scale(root);
        let pivot = bind.bone_head(root);
        let displacement = (global * self.cog.0 + (total - global) * offset) * scale
            + (global * pivot * scale - pivot);
        (global, displacement)
    }

    /// Scale c_traj about its origin, keeping global translation and COG channels.
    pub fn set_arp_root_scale(&mut self, bind: &RigBind, scale: f32) {
        let Some(root) = bind.bone_index("root.x") else { return };
        let old = self.scale(root);
        self.set_scale(root, scale);
        let ratio = self.scale(root) / old;
        let (_, displacement) = self.trajectory(bind, root);
        self.translations[root] += (displacement + bind.bone_head(root)) * (1.0 - ratio.recip());
        for (_, offset, _) in &mut self.ik_offsets { *offset *= ratio; }
    }

    pub(super) fn unscaled_ik_target(&self, bind: &RigBind, target: Vec3) -> Option<(f32, Vec3)> {
        let root = bind.bone_index("root.x")?;
        let scale = self.scale(root);
        if scale == 1.0 { return None; }
        let (_, displacement) = self.trajectory(bind, root);
        let origin = self.translation(root) - displacement;
        Some((scale, origin + (target - origin) / scale))
    }

    /// Default human c_traj has rest axes (-X, -Y, Z) in armature space.
    pub fn rotate_arp_root_local(&mut self, bind: &RigBind, local: Mat3) {
        let Some(root) = bind.bone_index("root.x") else { return };
        let (global, _) = self.trajectory(bind, root);
        let axes = global * Mat3::from_cols(-Vec3::X, -Vec3::Y, Vec3::Z);
        self.apply_world_delta(bind, root, axes * local * axes.transpose());
    }

    pub fn reset_arp_body(&mut self, bind: &RigBind, id: &str, rotation: bool) {
        let Some(root) = bind.bone_index("root.x") else { return };
        let (global, displacement) = self.trajectory(bind, root);
        match (id, rotation) {
            ("cog", true) => self.apply_arp_cog(bind, Vec3::ZERO, global * Mat3::from_quat(self.cog.1).transpose() * global.transpose()),
            ("cog", false) => self.apply_arp_cog(bind, -(global * self.cog.0) * self.scale(root), Mat3::IDENTITY),
            ("root", true) => {
                self.apply_world_delta(bind, root, global.transpose());
                let (_, reset) = self.trajectory(bind, root);
                self.translations[root] += reset - displacement;
            }
            ("root", false) => self.translations[root] = displacement,
            _ => {}
        }
    }

    /// Re-evaluate c_traj-parented targets after a viewport rotation. Shoulder
    /// and spine motion must not carry the hand control along with the mesh.
    pub fn update_arp_rotation(&mut self, bind: &RigBind, before: &Self, changed: usize) {
        if bind.names[changed] == "root.x" {
            let (_, old) = before.trajectory(bind, changed);
            let (_, new) = self.trajectory(bind, changed);
            self.translations[changed] += new - old;
            return;
        }
        self.retarget_arp(bind, before, changed, false);
    }

    fn retarget_arp(&mut self, bind: &RigBind, before: &Self, changed: usize, master: bool) {
        let name = &bind.names[changed];
        let torso = name.starts_with("spine_") || name.starts_with("shoulder.");
        for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
            let Some(chain) = super::controller_by_id(id).and_then(|d| d.ik_chain) else { continue };
            let Some(end) = bind.bone_index(chain[2]) else { continue };
            let arm = id.starts_with("hand");
            if self.arp_fk_active(id) {
                if master || (arm && torso) { self.refresh_fk(bind, id); }
                continue;
            }
            if changed != end {
                if !master && (!arm || !torso) { continue; }
                let mut ancestor = bind.parent_index[end];
                while let Some(i) = ancestor {
                    if i == changed { break; }
                    ancestor = bind.parent_index[i];
                }
                if ancestor.is_none() { continue; }
            }
            let Some(target) = super::ik_end_position(bind, before, chain) else { continue };
            if changed != end {
                let delta = bind.world_rotation(end, before) * bind.world_rotation(end, self).transpose();
                self.apply_world_delta(bind, end, delta);
            }
            super::solve_two_bone_ik(bind, self, chain, target, if arm { Vec3::Y } else { -Vec3::Y });
        }
    }
}

#[test]
fn twist_channels_are_absolute_and_reset_with_pose() {
    let mut pose = PoseState::rest(0);
    assert!(pose.set_arp_arm_twist("hand_l", 0.5, -0.25));
    assert!(pose.set_arp_arm_twist("hand_l", 0.5, -0.25));
    assert!(pose.set_arp_thigh_twist("foot_r", -0.5));
    assert!(!pose.set_arp_arm_twist("foot_l", 0.0, 0.0));
    assert!(!pose.set_arp_arm_twist("hand_l", f32::NAN, 0.0));
    assert!(!pose.set_arp_thigh_twist("foot_r", f32::INFINITY));
    assert!(!pose.set_arp_arm_twist("hand_l", 6.01, 0.0));
    assert!(!pose.set_arp_thigh_twist("foot_r", -6.01));
    assert_eq!(pose.arm_twist, [0.5, 0.0]);
    assert_eq!(pose.arm_twist_offset, [-0.25, 0.0]);
    assert_eq!(pose.thigh_twist, [0.0, -0.5]);
    pose.reset_all();
    assert!(pose == PoseState::rest(0));
}

#[cfg(test)]
pub(super) fn drive_switch(
    pose: &mut PoseState,
    bind: &RigBind,
    case: &serde_json::Value,
    step: usize,
    scale: f32,
) -> anyhow::Result<()> {
    let id = ["hand_l", "foot_l", "hand_r", "foot_r"][step / 6];
    let tag = ["ik", "fk", "return", "reverse_fk", "reverse_ik", "release"][step % 6];
    assert_eq!(case["label"], format!("switch/{id}/{tag}"));
    let fk = matches!(tag, "fk" | "reverse_fk");
    assert_eq!(case["fk"], fk);
    let angle = |name: &str| case[name].as_f64().unwrap() as f32;
    let arm = id.starts_with("hand");
    // Only write changed properties. A mode switch must preserve both channels.
    if matches!(tag, "ik" | "reverse_fk" | "release") {
        if arm {
            assert!(pose.set_arp_arm_twist(id, angle("twist"), angle("offset")));
        } else {
            assert!(pose.set_arp_thigh_twist(id, angle("twist")));
        }
    }
    let local = if arm { Mat3::from_rotation_y(angle("turn")) }
        else { Mat3::from_rotation_z(angle("turn")) };
    let rotations: [[[f32; 3]; 3]; 3] = serde_json::from_value(case["rotations"].clone())?;
    let channels = fk.then(|| rotations.map(|m| Mat3::from_cols_array_2d(&m).transpose()));
    let target = Vec3::from_array(serde_json::from_value(case["target"].clone())?) * scale;
    assert!(pose.solve_arp_limb(bind, id, target, local, channels));
    Ok(())
}

#[cfg(test)]
pub(super) fn drive_twist(
    pose: &mut PoseState,
    bind: &RigBind,
    case: &serde_json::Value,
    side: usize,
    scale: f32,
) -> anyhow::Result<()> {
    let angle = |name: &str| case[name].as_f64().unwrap() as f32;
    let target = Vec3::from_array(serde_json::from_value(case["target"].clone())?) * scale;
    let (id, rotation) = if case.get("yaw").is_some() {
        let id = ["foot_l", "foot_r"][side];
        assert!(pose.set_arp_thigh_twist(id, angle("twist")));
        (id, Mat3::from_rotation_z(angle("yaw")))
    } else {
        let id = ["hand_l", "hand_r"][side];
        let shoulder = bind.bone_index(["shoulder.l", "shoulder.r"][side]).unwrap();
        pose.set_axis_rotation(shoulder, 2, angle("shoulder").to_degrees());
        assert!(pose.set_arp_arm_twist(id, angle("twist"), angle("offset")));
        (id, Mat3::from_rotation_y(angle("wrist")))
    };
    assert!(pose.solve_arp_limb(bind, id, target, rotation, None));
    Ok(())
}

// Blender intern/iksolver: IK_QJacobianSolver::Solve and InvertSDLS,
// specialized to one position target and two unit-weight hinges after pole alignment.
// Return the elbow/knee and tip in the target-direction / pole plane.
pub(super) fn solve_plane(upper: Vec3, lower: Vec3, distance: f32) -> Option<[(f32, f32); 2]> {
    use glam::DVec2;
    use std::f64::consts::FRAC_PI_4;
    let a = upper.as_dvec3();
    let b = lower.as_dvec3();
    let span = a + b;
    let scale = a.length() + b.length();
    let target = DVec2::X * (f64::from(distance) / scale);
    let height = a.cross(span).length();
    if height <= 1e-10 * scale * scale {
        return None;
    }
    let mut first = height.atan2(a.dot(span));
    let mut second = -height.atan2(b.dot(span));
    let points = |x, y| {
        let joint = DVec2::from_angle(x) * (a.length() / scale);
        let tip = joint + DVec2::from_angle(y) * (b.length() / scale);
        (joint, tip)
    };
    for iteration in 0..500 {
        let (joint, tip) = points(first, second);
        // IK_QPositionTask::ComputeJacobian clamps beta before projecting it.
        // ComputeScale normalizes the sum of the two maximum extensions to one.
        let beta = (target - tip).clamp_length_max(1.0 / (2.0 * 2.0));
        let j0 = tip.perp();
        let j1 = (tip - joint).perp();
        // Right singular vectors from the symmetric 2x2 J^T J.
        let angle = 0.5 * (2.0 * j0.dot(j1)).atan2(j0.length_squared() - j1.length_squared());
        let v = DVec2::from_angle(angle);
        let mut delta = DVec2::ZERO;
        let norms = DVec2::new(j0.length(), j1.length());
        for axis in [v, v.perp()] {
            let projected = j0 * axis.x + j1 * axis.y;
            let sigma = projected.length();
            if sigma <= 1e-10 {
                continue;
            }
            let step = axis * (projected.dot(beta) / (sigma * sigma));
            let bound = FRAC_PI_4 * (sigma / axis.abs().dot(norms)).min(1.0);
            delta += step * (0.8 * (bound / step.abs().max_element()).min(1.0));
        }
        let peak = delta.abs().max_element();
        if peak > FRAC_PI_4 {
            delta *= FRAC_PI_4 / (FRAC_PI_4 + peak);
        }
        first += delta.x;
        second += delta.x + delta.y;
        if iteration > 10 && delta.abs().max_element() < 1e-3 {
            break;
        }
    }
    let (joint, tip) = points(first, second);
    Some([joint, tip].map(|p| ((p.x * scale) as f32, (p.y * scale) as f32)))
}

// ARP's autostretch constraint follows the nostr solve. In the bend plane
// the spherical root and locked child contribute one rotation each. Blender
// inserts a local Y translation after each rotation (IK_SetTransform).
mod stretch;
pub(super) use stretch::solve as stretch_plane;

fn stretch_target(
    lengths: [f32; 2], goal: (f32, f32), joint: (f32, f32), tip: (f32, f32), realign: bool,
) -> ([(f32, f32); 2], [f32; 2]) {
    use glam::DVec2;
    use std::f64::consts::FRAC_PI_4;
    let original = lengths.map(f64::from);
    let scale = original[0] + original[1];
    let longest = original[0].max(original[1]);
    // ARP _align_arm_limbs / _align_leg_limbs, iksolver_plugin.cc.
    let weights = original.map(|len| {
        let stretch = (len.cbrt() / longest.cbrt()) as f32;
        f64::from(1.0 - (1.0 - stretch * stretch))
    });
    let w = [1.0, weights[0], 1.0, weights[1]];
    let point = |(x, y): (f32, f32)| DVec2::new(x.into(), y.into());
    let mut a = point(joint).to_angle();
    let mut b = (point(tip) - point(joint)).to_angle();
    if realign {
        let angle = point(tip).to_angle();
        a -= angle;
        b -= angle;
    }
    let mut len = original.map(|x| x / scale);
    let target = point(goal) / scale;
    for iteration in 0..500 {
        let (u, v) = (DVec2::from_angle(a), DVec2::from_angle(b));
        let lower = v * len[1];
        let end = u * len[0] + lower;
        let beta = (target - end).clamp_length_max(0.125);
        let j = [end.perp(), u * w[1].sqrt(), lower.perp(), v * w[3].sqrt()];
        // Left singular vectors of the two-row position Jacobian.
        let xy = j.iter().map(|p| p.x * p.y).sum::<f64>();
        let diff = j.iter().map(|p| p.x * p.x - p.y * p.y).sum::<f64>();
        let axis = DVec2::from_angle(0.5 * (2.0 * xy).atan2(diff));
        let mut delta = [0.0; 4];
        for left in [axis, axis.perp()] {
            let projected = j.map(|p| p.dot(left));
            let sigma = projected.iter().map(|x| x * x).sum::<f64>().sqrt();
            if sigma <= 1e-10 { continue; }
            let right = projected.map(|x| x / sigma);
            let m = (0..4).map(|i| right[i].abs() * j[i].length()).sum::<f64>() / sigma;
            let step = right.map(|x| x * left.dot(beta) / sigma);
            let peak = (0..4).map(|i| step[i].abs() * w[i].sqrt()).fold(0.0, f64::max);
            let damp = (FRAC_PI_4 / m.max(1.0) / peak).min(1.0);
            for i in 0..4 { delta[i] += 0.8 * (damp / w[i]).min(1.0) * step[i]; }
        }
        for i in 0..4 { delta[i] *= w[i]; }
        let peak = delta.iter().copied().map(f64::abs).fold(0.0, f64::max);
        if peak > FRAC_PI_4 { delta = delta.map(|d| d * FRAC_PI_4 / (FRAC_PI_4 + peak)); }
        a += delta[0];
        b += delta[0] + delta[2];
        len[0] += delta[1];
        len[1] += delta[3];
        if iteration > 10 && delta[0].abs().max(delta[2].abs()) < 1e-3
            && delta[1].abs().max(delta[3].abs()) < 1e-5 { break; }
    }
    let mid = DVec2::from_angle(a) * (scale * len[0]);
    let end = mid + DVec2::from_angle(b) * (scale * len[1]);
    ([mid, end].map(|p| (p.x as f32, p.y as f32)),
        std::array::from_fn(|i| (len[i] * scale / original[i]) as f32))
}

#[test]
fn stretch_realigns_the_nostr_tip_before_solving() {
    // Blender 5.2.3 c_foot_ik.r/auto, projected into the target/pole plane.
    let ([mid, end], factors) = stretch_plane(
        [0.4266278, 0.4387652], 0.983282,
        (0.4266265, 0.0010564333), (0.8653906, 0.000059745), true, 1.0,
    );
    for (got, expected) in [(mid.0, 0.48474535), (mid.1, 0.0011572624),
                            (end.0, 0.983282), (end.1, 0.0),
                            (factors[0], 1.1362283), (factors[1], 1.1362295)] {
        assert!((got - expected).abs() < 0.00001, "{got} vs {expected}");
    }
}

#[test]
fn position_task_clamps_before_sdls() {
    // Blender 5.2.3 e13b728c6880, tools/arp_plane_reference.py.
    let a = Vec3::new(0.4, 0.2, 0.0);
    let b = Vec3::new(0.6, -0.2, 0.0);
    for (distance, expected) in [
        (0.12, [-0.44720665, 0.00248423, 0.18524274, -0.00034340]),
        (0.25, [-0.27491322, 0.35273606, 0.25001404, -0.00004068]),
        (0.50, [0.05002749, 0.44440654, 0.50001436, -0.00001654]),
        (1.90, [0.44720942, 0.00192430, 1.07966352, 0.00045037]),
        (3.00, [0.44720942, 0.00193127, 1.07966411, 0.00075029]),
    ] {
        let [(x, y), (tx, ty)] = solve_plane(a, b, distance).unwrap();
        for (got, want) in [x, y, tx, ty].into_iter().zip(expected) {
            assert!((got - want).abs() < 1e-5, "{distance}: {got} vs {want}");
        }
    }
}

fn swing(from: Vec3, to: Vec3) -> Mat3 {
    Mat3::from_quat(Quat::from_rotation_arc(from.normalize(), to.normalize()))
}

// Blender aligns the projected root X axis to the pole before solving the
// hinges. ARP's mirrored 0/pi pole angles select opposite signs of X.
// Preserve the rest bend's signed offset from that axis as reach changes.
pub(super) fn bend_direction(
    upper: Vec3,
    lower: Vec3,
    rest_x: Vec3,
    target_axis: Vec3,
    pole: Vec3,
) -> Vec3 {
    let axis = (upper + lower).normalize_or_zero();
    let normal = upper.cross(axis).normalize_or_zero();
    let along = rest_x.dot(axis.cross(normal));
    let across = rest_x.dot(normal);
    if along.abs() < 1e-6 || !along.is_finite() || !across.is_finite() {
        return pole;
    }
    (pole - pole.cross(target_axis) * (across / along)).normalize_or_zero()
}

#[test]
fn pole_alignment_preserves_rest_twist_on_mirrored_chains() {
    let upper = Vec3::new(1.0, 1.0, 0.0);
    let lower = Vec3::new(-1.0, 1.0, 0.0);
    let rest_x = Vec3::new(-1.0, 1.0, 0.25).normalize();
    for x in [rest_x, -rest_x] {
        let bend = bend_direction(upper, lower, x, Vec3::Z, Vec3::X);
        assert!(bend.distance(Vec3::new(1.0, -0.25, 0.0).normalize()) < 1e-6);
    }
    assert_eq!(
        bend_direction(Vec3::Y, Vec3::Y, rest_x, Vec3::Z, Vec3::X),
        Vec3::X
    );
}

fn plane(y: Vec3, normal: Vec3) -> Mat3 {
    Mat3::from_cols(y, normal, y.cross(normal))
}

pub(super) fn apply_segments(
    bind: &RigBind,
    pose: &mut PoseState,
    [root, mid, end]: [usize; 3],
    [s, m, e]: [Vec3; 3],
    arm: bool,
    pole_normal: Vec3,
    excess: Vec3,
    fk: Option<[Mat3; 3]>,
) -> bool {
    let (Some(parent), Some(upper), Some(lower)) = (
        bind.parent_index[root],
        bind.parent_index[mid],
        bind.parent_index[end],
    ) else {
        return false;
    };
    if bind.parent_index[upper] != Some(root) || bind.parent_index[lower] != Some(mid) {
        return false;
    }
    let joints = compute_joint_matrices(bind, pose);
    let rest = |i: usize| Mat3::from_mat4(joints[i]).transpose() * bind.world_rotation(i, pose);
    let a = bind.bone_head(root);
    let b = bind.bone_head(mid);
    let c = bind.bone_head(end);
    let u = (b - a).normalize_or_zero();
    let v = (c - b).normalize_or_zero();
    let y = (m - s).normalize_or_zero();
    let z = (e - m).normalize_or_zero();
    let n = u.cross(v).normalize_or_zero();
    // A fully extended chain still has a pole plane. The cross product of
    // its two segments loses that information at the reach limit.
    let h = pole_normal.normalize_or_zero();
    if (fk.is_none() && (n == Vec3::ZERO || h == Vec3::ZERO)) || y == Vec3::ZERO || z == Vec3::ZERO {
        return false;
    }
    // COPY_ROTATION of the IK segments in the pole plane.
    let upper_rot = plane(y, h) * plane(u, n).transpose() * rest(upper);
    let mid_rot = plane(z, h) * plane(v, n).transpose() * rest(mid);
    let base = Mat3::from_mat4(joints[parent]);
    let [upper_rot, mid_rot, control] = fk.unwrap_or([upper_rot, mid_rot, bind.world_rotation(end, pose) * pose.ik_offset(end).1]);
    // toes_01 copies c_toes_ik rotation independently of foot_ik tracking.
    let toes = bind.parent_index.iter().enumerate().find_map(|(i, parent)| {
        (!arm && *parent == Some(end) && bind.names[i].starts_with("toes_01."))
            .then(|| (i, bind.world_rotation(i, pose)))
    });
    let mut end_rot = control;
    if !arm && excess != Vec3::ZERO {
        // foot_ik: COPY_LOCATION leg tip, TRACK_Y c_foot_01, then LOCK_Y
        // TRACK_Z foot_01_pole. Its offset is parallel to control Z.
        let length = bind.bone_tail(end).distance(c);
        let forward = (control.y_axis * length + excess).normalize_or_zero();
        let right = forward.cross(control.z_axis).normalize_or_zero();
        if right != Vec3::ZERO {
            end_rot = Mat3::from_cols(right, forward, right.cross(forward));
        }
    }
    let distal = end_rot * rest(end).transpose() * rest(lower);
    let side = usize::from(bind.names[end].ends_with(".r"));
    let (root_rot, lower_rot) = if arm {
        // auto_rig.py _align_arm_limbs 15354-15361, DAMPED_TRACK followed
        // by LOCKED_TRACK (-Z around Y) on arm_twist.
        let length = a.distance(b);
        let track = (a + bind.bone_head(parent)) * 0.5 + Vec3::Z * (0.16 * length);
        let pole = a - rest(root).z_axis * (0.8 * length);
        let origin = joints[parent].transform_point3(track);
        let tracked = origin + swing(base * (b - track), m - origin) * base * (pole - track);
        let x = y.cross(s - tracked).normalize_or_zero();
        // hand_rot_twist + STRETCH_TO PLANE_X keeps X in its original XY plane.
        let normal = distal.x_axis.cross(z).normalize_or_zero();
        // arm_twist_twk copies local Y AFTER tracking. Its offset child
        // shares that axis. Keep the independent arm_stretch world target.
        let twist = Mat3::from_rotation_y(pose.arm_twist[side] + pose.arm_twist_offset[side]);
        (
            Mat3::from_cols(x, y, x.cross(y)) * twist,
            Mat3::from_cols(z.cross(normal), z, normal),
        )
    } else {
        // STRETCH_TO SWING_Y from thigh parent and foot_pole respectively.
        (
            swing(base * u, y) * base * rest(root) * Mat3::from_rotation_y(pose.thigh_twist[side]),
            swing(distal.y_axis, z) * distal,
        )
    };
    let rotations = [root_rot, upper_rot, mid_rot, lower_rot, end_rot];
    if rotations.iter().any(|r| !r.is_finite() || r.determinant() < 0.99) {
        return false;
    }
    for (i, rotation) in [root, upper, mid, lower, end].into_iter().zip(rotations) {
        pose.apply_world_delta(bind, i, rotation * bind.world_rotation(i, pose).transpose());
    }
    if let Some((i, rotation)) = toes {
        pose.apply_world_delta(bind, i, rotation * bind.world_rotation(i, pose).transpose());
    }
    pose.set_ik_offset(end, end_rot.transpose() * excess, end_rot.transpose() * control);
    true
}
