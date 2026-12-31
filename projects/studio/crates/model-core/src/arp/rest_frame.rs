// SPDX-License-Identifier: GPL-2.0-or-later
//! Blender 5.2.3 armature_finalize_restpose and BKE_armature_where_is_bone.
use super::{bone_rotation, vec_roll_to_mat3, EditRig};
use glam::{Mat3, Mat4, Vec3};

pub(super) struct Frame {
    pub rotation: Mat3,
    pub origin: Vec3,
    pub length: f32,
}

fn inverse(frame: &Frame) -> Mat3 {
    unsafe extern "C" {
        fn face_inverse_m4(input: *const f32, output: *mut f32) -> i32;
    }
    let mut matrix = Mat4::from_mat3(frame.rotation);
    matrix.w_axis = frame.origin.extend(1.);
    let input = matrix.to_cols_array();
    let mut output = [0.; 16];
    // SAFETY: two disjoint 16-float buffers. Eigen only accesses them during this call.
    unsafe {
        // Shared EIG_invert_m4_m4 wrapper leaves the zeroed result intact on failure.
        face_inverse_m4(input.as_ptr(), output.as_mut_ptr());
    }
    Mat3::from_mat4(Mat4::from_cols_array(&output))
}

pub(super) fn frame(rig: &EditRig, idx: usize) -> Frame {
    let mut chain = Vec::new();
    let mut next = Some(idx);
    while let Some(i) = next {
        assert!(chain.len() < rig.bones().len(), "cyclic rest hierarchy");
        chain.push(i);
        next = rig.bone(i).parent;
    }
    let mut result = Frame {
        rotation: Mat3::IDENTITY,
        origin: Vec3::ZERO,
        length: 0.,
    };
    for i in chain.into_iter().rev() {
        let bone = rig.bone(i);
        let (head, tail) = if let Some(parent) = bone.parent {
            let inv = inverse(&result);
            let offset = rig.bone(parent).tail;
            (inv * (bone.head - offset), inv * (bone.tail - offset))
        } else {
            (bone.head, bone.tail)
        };
        let dir = tail - head;
        let compose =
            |roll| result.rotation * Mat3::from_cols_array_2d(&vec_roll_to_mat3(dir, roll));
        let pre = Mat3::from_cols_array_2d(&bone_rotation(rig, i));
        let diff = pre.inverse() * compose(0.);
        let roll = -diff.z_axis.x.atan2(diff.z_axis.z);
        let origin = result.rotation * (head + Vec3::Y * result.length) + result.origin;
        result = Frame {
            rotation: compose(roll),
            origin,
            length: dir.length(),
        };
    }
    result
}
