//! Blender 5.2 Y-axis Damped Track and PLANE_X Stretch To constraints.
use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4, Vec3};

// BKE_bone_parent_transform_apply computes translation separately from the
// paired SIMD matrix product. A short local offset can expose the difference.
pub(super) fn apply_parent(parent: Mat4, child: Mat4) -> Mat4 {
    let mut result = super::armature_product(parent, child);
    result.w_axis = parent.transform_point3(child.w_axis.truncate()).extend(1.);
    result
}

// Blender mat3_polar_decompose and mat3_normalized_to_quat_fast.
pub(super) fn polar(m: Mat3) -> Result<(Mat3, glam::Quat)> {
    unsafe extern "C" {
        fn face_svd3(src: *const f32, u: *mut f32, s: *mut f32, v: *mut f32) -> i32;
    }
    let (mut u, mut s, mut v) = ([0.; 9], [0.; 3], [0.; 9]);
    // SAFETY: separate column-major buffers of 9, 9, 3 and 9 elements.
    let ok = unsafe {
        face_svd3(
            m.to_cols_array().as_ptr(),
            u.as_mut_ptr(),
            s.as_mut_ptr(),
            v.as_mut_ptr(),
        )
    };
    ensure!(ok != 0, "约束奇异值分解失败");
    let v = Mat3::from_cols_array(&v);
    let mut r = Mat3::from_cols_array(&u) * v.transpose();
    let mut stretch = v * Mat3::from_diagonal(Vec3::from(s)) * v.transpose();
    if r.determinant() < 0. {
        r = -r;
        stretch = -stretch;
    }
    Ok((stretch, blender_quat(r)))
}

pub(in crate::face) fn blender_quat(r: Mat3) -> glam::Quat {
    let [x, y, z] = [r.x_axis, r.y_axis, r.z_axis].map(Vec3::normalize);
    let (idx, trace, mut q) = if z.z < 0. {
        if x.x > y.y {
            (
                0,
                1. + x.x - y.y - z.z,
                [0., x.y + y.x, z.x + x.z, y.z - z.y],
            )
        } else {
            (
                1,
                1. - x.x + y.y - z.z,
                [x.y + y.x, 0., y.z + z.y, z.x - x.z],
            )
        }
    } else if x.x < -y.y {
        (
            2,
            1. - x.x - y.y + z.z,
            [z.x + x.z, y.z + z.y, 0., x.y - y.x],
        )
    } else {
        (
            3,
            1. + x.x + y.y + z.z,
            [y.z - z.y, z.x - x.z, x.y - y.x, 0.],
        )
    };
    let scale = if q[3] < 0. { -2. } else { 2. } * trace.sqrt();
    q = q.map(|a| a * scale.recip());
    q[idx] = 0.25 * scale;
    glam::Quat::from_array(q)
}

// Blender sizelike_evaluate: all axes, multiplicative offset, power 1.
pub(super) fn copy_scale(owner: &mut Mat4, target: Mat4) {
    for i in 0..3 {
        let size = owner.col(i).truncate().length();
        if size != 0. {
            let factor = (target.col(i).truncate().length() * size) / size;
            let axis = owner.col_mut(i);
            axis.x *= factor;
            axis.y *= factor;
            axis.z *= factor;
        }
    }
}

pub(in crate::face) fn track_y(m: Mat4, offset: Vec3) -> Result<Mat4> {
    ensure!(offset.is_finite(), "跟踪目标无效");
    let Some(to) = offset.try_normalize() else {
        return Ok(m);
    };
    let from = m.y_axis.truncate().try_normalize().unwrap_or(Vec3::Y);
    let axis = from.as_dvec3().cross(to.as_dvec3()).as_vec3();
    let norm = axis.length();
    let mut angle = from.dot(to).clamp(-1., 1.).acos();
    let unit = if norm < f32::EPSILON {
        if angle < std::f32::consts::PI - 0.01 {
            return Ok(m);
        }
        angle = std::f32::consts::PI;
        let Some(unit) = from.cross(m.z_axis.truncate()).try_normalize() else {
            return Ok(m);
        };
        unit
    } else {
        if norm < 0.1 {
            angle = if angle > std::f32::consts::FRAC_PI_2 {
                (std::f64::consts::PI - f64::from(norm.asin())) as f32
            } else {
                norm.asin()
            };
        }
        axis * norm.recip()
    };
    let rotation = Mat3::from_axis_angle(unit, angle);
    let mut out = Mat4::from_mat3(rotation * Mat3::from_mat4(m));
    out.w_axis = m.w_axis;
    Ok(out)
}

pub(super) fn stretch(
    m: Mat4,
    target: Vec3,
    length: f32,
    bulge: f32,
    calibrate: bool,
) -> Result<(Mat4, f32)> {
    let offset = target - m.w_axis.truncate();
    let y = offset.try_normalize().context("拉伸目标与骨头重合")?;
    let old_x = m.x_axis.truncate();
    // Blender stretchto_evaluate: normalize_m4_ex, PLANE_X, VOLUME_XZ.
    let size_x = old_x.length();
    let size_y = m.y_axis.truncate().length();
    let size_z = m.z_axis.truncate().length();
    let xx = old_x.try_normalize().context("拉伸 X 轴退化")?;
    let z = xx.cross(y).try_normalize().context("拉伸平面退化")?;
    let x = y.cross(z).try_normalize().context("拉伸 X 轴退化")?;
    let distance = offset.length() / size_y;
    ensure!(distance.is_finite() && distance > 0., "拉伸标定无效");
    let rest = if calibrate { distance } else { length };
    let scale = distance / rest;
    let width = (rest / distance).powf(bulge).sqrt();
    let result = Mat4::from_cols(
        (x * (size_x * width)).extend(0.),
        (y * (size_y * scale)).extend(0.),
        (z * (size_z * width)).extend(0.),
        m.w_axis,
    );
    Ok((result, rest))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stretch_calibrates_in_inherited_y_space() -> Result<()> {
        let m = Mat4::from_scale(Vec3::new(3., 2., 4.));
        let (neutral, rest) = stretch(m, Vec3::Y * 6., 0., 1., true)?;
        assert_eq!(rest, 3.);
        assert_eq!(neutral, m);
        let (stretched, _) = stretch(m, Vec3::Y * 24., rest, 1., false)?;
        assert_eq!(stretched, Mat4::from_scale(Vec3::new(1.5, 8., 2.)));
        Ok(())
    }
    #[test]
    fn track_opposite_uses_local_z() -> Result<()> {
        let m = Mat4::from_translation(Vec3::Z);
        let r = track_y(m, -Vec3::Y)?;
        assert!(r.y_axis.abs_diff_eq(-m.y_axis, 1e-6));
        assert!(r.x_axis.abs_diff_eq(m.x_axis, 1e-6));
        assert_eq!(r.w_axis, m.w_axis);
        assert_eq!(track_y(m, Vec3::Y + Vec3::X * 1e-8)?, m);
        Ok(())
    }
    #[test]
    fn parent_translation_uses_vector_order() {
        let mut parent = Mat4::IDENTITY;
        parent.x_axis.x = 16777216.;
        parent.z_axis.x = -16777216.;
        parent.w_axis.x = 0.5;
        let child = Mat4::from_translation(Vec3::ONE);
        assert_eq!(apply_parent(parent, child).w_axis.x, 0.5);
        assert_eq!(super::super::armature_product(parent, child).w_axis.x, 0.);
    }
}
