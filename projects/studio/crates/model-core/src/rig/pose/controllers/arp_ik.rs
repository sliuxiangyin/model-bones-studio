//! Default ARP two-segment IK translation and rotation, one twist per segment.
//! Resolve the evaluated rotations on the deform-only hierarchy.
use super::{Mat3, PoseState, Quat, RigBind, Vec3, compute_joint_matrices};

impl PoseState {
    /// Absolute c_shoulder.arm_twist and c_arm_twist_offset local Y in radians.
    /// Set before solving the corresponding hand target or FK chain.
    pub fn set_arp_arm_twist(&mut self, id: &str, shoulder: f32, offset: f32) -> bool {
        let side = match id {
            "hand_l" => 0,
            "hand_r" => 1,
            _ => return false,
        };
        let angle = shoulder + offset;
        if !angle.is_finite() {
            return false;
        }
        self.arm_twist[side] = angle;
        true
    }

    /// Absolute c_thigh_b.thigh_twist in radians for the next leg solves.
    pub fn set_arp_thigh_twist(&mut self, id: &str, angle: f32) -> bool {
        let side = match id {
            "foot_l" => 0,
            "foot_r" => 1,
            _ => return false,
        };
        if !angle.is_finite() {
            return false;
        }
        self.thigh_twist[side] = angle;
        true
    }

    /// Set c_hand_ik / c_foot_ik properties for subsequent target solves.
    pub fn set_arp_stretch(&mut self, end: usize, length: f32, auto: bool) {
        if end >= self.angles.len() || !length.is_finite() || length <= 0.0 { return; }
        self.stretch_controls.retain(|entry| entry.0 != end);
        if auto || length != 1.0 { self.stretch_controls.push((end, length, auto)); }
    }

    /// Evaluate the two endpoints of ik_fk_switch. FK channels are local
    /// matrices in proximal, distal, hand/foot order. IK keeps its own target.
    pub fn solve_arp_limb(&mut self, bind: &RigBind, id: &str, target: Vec3, ik_delta: Mat3, fk: Option<[Mat3; 3]>) -> bool {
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
            let m = s + a * (bind.bone_head(mid) - bind.bone_head(root));
            let e = m + b * (bind.bone_head(end) - bind.bone_head(mid));
            if !apply_segments(bind, &mut next, [root,mid,end], [s,m,e], arm, Vec3::ZERO, Vec3::ZERO,
                Some([a * rest(upper), b * rest(mid), c * rest(end)])) { return false; }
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

    fn trajectory(&self, bind: &RigBind, root: usize) -> (Mat3, Vec3) {
        let total = Mat3::from_mat4(compute_joint_matrices(bind, self)[root]) / self.scale(root);
        let global = total * Mat3::from_quat(self.cog.1).transpose();
        let offset = bind.bone_head(root) - bind.bone_tail(root);
        let displacement = (global * self.cog.0 + (total - global) * offset) * self.scale(root);
        (global, displacement)
    }

    pub fn reset_arp_body(&mut self, bind: &RigBind, id: &str, rotation: bool) {
        let Some(root) = bind.bone_index("root.x") else { return };
        let (global, displacement) = self.trajectory(bind, root);
        match (id, rotation) {
            ("cog", true) => self.apply_arp_cog(bind, Vec3::ZERO, global * Mat3::from_quat(self.cog.1).transpose() * global.transpose()),
            ("cog", false) => self.apply_arp_cog(bind, -(global * self.cog.0) * self.scale(root), Mat3::IDENTITY),
            ("root", true) => {
                self.apply_world_delta(bind, root, global.transpose());
                self.translations[root] += global.transpose() * displacement - displacement;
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
    assert_eq!(pose.arm_twist, [0.25, 0.0]);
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
            let step = axis * (projected.dot(target - tip) / (sigma * sigma));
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
        let twist = Mat3::from_rotation_y(pose.arm_twist[side]);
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
