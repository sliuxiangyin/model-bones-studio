//! Evaluate the original continuous limb constraint stack from both controls.

use super::{Mat3, PoseState, Quat, RigBind, Vec3, apply_segments, compute_joint_matrices};
use anyhow::{Context, Result, ensure};
use glam::Mat4;

/// Independent IK and FK inputs for the default two-segment limb.
#[derive(Clone, Copy)]
pub struct ArpLimbBlend {
    pub target: Vec3,
    pub ik_rotation: Mat3,
    pub fk_rotations: [Mat3; 3],
    pub fk_toe_rotation: Mat3,
    pub fk_length: f32,
    pub influence: f32,
}

impl PoseState {
    /// Evaluate the limb with its current IK length and auto stretch settings
    /// and an explicit, independent set of control transforms.
    pub fn solve_arp_limb_blend(&mut self, bind: &RigBind, id: &str, input: ArpLimbBlend) -> bool {
        let Ok(next) = evaluate(bind, id, self, input) else {
            return false;
        };
        *self = next;
        true
    }
}

fn evaluate(
    bind: &RigBind,
    id: &str,
    base: &PoseState,
    mut input: ArpLimbBlend,
) -> Result<PoseState> {
    ensure!(
        (0.0..=1.0).contains(&input.influence)
            && input.fk_length.is_finite()
            && input.fk_length > 0.0
    );
    ensure!(
        input.target.is_finite()
            && input.ik_rotation.is_finite()
            && input.fk_toe_rotation.is_finite()
    );
    ensure!(input.fk_rotations.iter().all(|m| m.is_finite()));
    if let Some((scale, target)) = base.unscaled_ik_target(bind, input.target) {
        let mut unit = base.clone();
        unit.set_arp_root_scale(bind, 1.0);
        input.target = target;
        let mut result = evaluate(bind, id, &unit, input)?;
        result.set_arp_root_scale(bind, scale);
        return Ok(result);
    }
    let mut ik = base.clone();
    ensure!(ik.solve_arp_limb(bind, id, input.target, input.ik_rotation, None));
    if input.influence == 0.0 {
        return Ok(ik);
    }
    let mut fk = base.clone();
    ensure!(fk.solve_arp_limb_with_length(
        bind,
        id,
        input.target,
        input.ik_rotation,
        Some(input.fk_rotations),
        input.fk_length
    ));
    if !id.starts_with("hand") {
        let toe = toe_index(bind, id)?;
        let orientation = bind.world_rotation(toe, &fk);
        fk.apply_world_delta(
            bind,
            toe,
            orientation * input.fk_toe_rotation * orientation.transpose(),
        );
    }
    if input.influence == 1.0 {
        return Ok(fk);
    }
    blend(bind, id, base, &ik, &fk, input.influence)
}

fn toe_index(bind: &RigBind, id: &str) -> Result<usize> {
    bind.bone_index(if id == "foot_l" {
        "toes_01.l"
    } else {
        "toes_01.r"
    })
    .context("toe")
}

fn rotate_towards(a: Mat3, b: Mat3, influence: f32) -> Mat3 {
    Mat3::from_quat(Quat::from_mat3(&a).slerp(Quat::from_mat3(&b), influence))
}

fn stretch_plane_x(x: Vec3, y: Vec3) -> Mat3 {
    let z = x.cross(y).normalize();
    Mat3::from_cols(y.cross(z), y, z)
}

pub(in crate::rig::pose::controllers) fn blend(
    bind: &RigBind,
    id: &str,
    base: &PoseState,
    ik: &PoseState,
    fk: &PoseState,
    amount: f32,
) -> Result<PoseState> {
    let chain = super::super::controller_by_id(id)
        .and_then(|d| d.ik_chain)
        .context(id.to_owned())?;
    let [Some(root), Some(mid), Some(end)] = chain.map(|n| bind.bone_index(n)) else {
        anyhow::bail!("incomplete limb {id}");
    };
    let upper = bind.parent_index[mid].context("upper segment")?;
    let lower = bind.parent_index[end].context("lower segment")?;
    let arm = id.starts_with("hand");
    let ik_joints = compute_joint_matrices(bind, ik);
    let fk_joints = compute_joint_matrices(bind, fk);
    let head = |joints: &[Mat4], i: usize| joints[i].transform_point3(bind.bone_head(i));
    let a = bind.bone_head(root);
    let b = bind.bone_head(mid);
    let c = bind.bone_head(end);
    let start = head(&ik_joints, root);
    let upper_rot = rotate_towards(
        bind.world_rotation(upper, ik),
        bind.world_rotation(upper, fk),
        amount,
    );
    let lower_rot = rotate_towards(
        bind.world_rotation(mid, ik),
        bind.world_rotation(mid, fk),
        amount,
    );
    let length = |i| ik.limb_lengths[i] + (fk.limb_lengths[i] - ik.limb_lengths[i]) * amount;
    let middle = start + upper_rot * bind.bone_axes(upper).transpose() * (b - a) * length(upper);
    // The hand inherits the mixed forearm. The foot inherits leg_fk.
    let inherited = if arm {
        // The unconnected forearm's locFK moves the control proxy, while
        // the deform forearm starts at c_stretch_arm on the mixed upper arm.
        let proxy_head = head(&ik_joints, mid).lerp(head(&fk_joints, mid), amount);
        proxy_head + lower_rot * bind.bone_axes(mid).transpose() * (c - b) * length(mid)
    } else {
        head(&fk_joints, end)
    };
    let tip = inherited.lerp(head(&ik_joints, end), 1.0 - amount);
    let end_rot = rotate_towards(
        bind.world_rotation(end, ik),
        bind.world_rotation(end, fk),
        amount,
    );
    let upper_stretch = stretch_plane_x(upper_rot.x_axis, (middle - start).normalize());
    let lower_stretch = stretch_plane_x(lower_rot.x_axis, (tip - middle).normalize());
    let mut result = base.clone();
    // apply_segments extracts rest axes from the incoming joint matrices.
    // Previous stretch must not enter that orthonormal basis.
    for i in [root, upper, mid, lower] {
        result.limb_lengths[i] = 1.0;
    }
    ensure!(apply_segments(
        bind,
        &mut result,
        [root, mid, end],
        [start, middle, tip],
        arm,
        Vec3::ZERO,
        Vec3::ZERO,
        Some([upper_stretch, lower_stretch, end_rot])
    ));
    let upper_length = (middle - start).length() / (b - a).length();
    let lower_length = (tip - middle).length() / (c - b).length();
    for (i, factor) in [
        (root, upper_length),
        (upper, upper_length),
        (mid, lower_length),
        (lower, lower_length),
    ] {
        result.limb_lengths[i] = factor;
    }
    if !arm {
        let toe = toe_index(bind, id)?;
        let rotation = rotate_towards(
            bind.world_rotation(toe, ik),
            bind.world_rotation(toe, fk),
            amount,
        );
        result.apply_world_delta(
            bind,
            toe,
            rotation * bind.world_rotation(toe, &result).transpose(),
        );
    }
    let axes = bind.world_rotation(end, &result);
    let ik_axes = bind.world_rotation(end, ik);
    let (shift, rotation) = ik.ik_offset(end);
    result.set_ik_offset(
        end,
        axes.transpose() * (head(&ik_joints, end) + ik_axes * shift - tip),
        axes.transpose() * ik_axes * rotation,
    );
    Ok(result)
}

#[cfg(test)]
mod replay;
