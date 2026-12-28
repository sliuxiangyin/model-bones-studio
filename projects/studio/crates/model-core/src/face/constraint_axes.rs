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

// Blender orthogonalize_m4_stable(target, 1, true). Keep the bone's Y axis.
fn stable_y(target: Mat4) -> Mat3 {
    let y = target.y_axis.truncate();
    let project = |v: Vec3| (v + y * (-v.dot(y) / y.length_squared())).normalize_or_zero();
    let mut x = project(target.x_axis.truncate());
    let mut z = project(target.z_axis.truncate());
    let c = x.dot(z);
    if c.abs() > 1e-4 && c.abs() < 1. - f32::EPSILON {
        let angle = c.acos();
        let half = angle + (std::f32::consts::FRAC_PI_2 - angle) * 0.5;
        x -= z * c;
        x *= half.sin() / x.length();
        x += z * half.cos();
        z = x.cross(z).cross(x).normalize_or_zero();
    }
    Mat3::from_cols(x, y.normalize_or_zero(), z)
}

fn xyz_candidates(m: Mat3) -> [Vec3; 2] {
    let [x, y, z] = [m.x_axis, m.y_axis, m.z_axis].map(Vec3::normalize_or_zero);
    let cy = (x.x * x.x + x.y * x.y).sqrt();
    if cy <= 16. * f32::EPSILON {
        return [Vec3::new((-z.y).atan2(y.y), (-x.z).atan2(cy), 0.); 2];
    }
    [1., -1.].map(|s| {
        Vec3::new(
            (s * y.z).atan2(s * z.z),
            (-x.z).atan2(s * cy),
            (s * x.y).atan2(s * x.x),
        )
    })
}

// FaceIt classic lid constraints use XYZ, all axes, ROTLIKE_MIX_BEFORE.
pub(super) fn rotation_before(owner: Mat4, target: Mat4) -> Mat4 {
    let m = Mat3::from_mat4(owner);
    let (_, e) = copy_angles(m, target);
    let rot = xyz_matrix(e);
    let mut result = owner;
    for i in 0..3 {
        let col = m.col(i);
        *result.col_mut(i) = ((rot * col.normalize_or_zero()) * col.length()).extend(0.);
    }
    result
}

// ROTLIKE_MIX_ADD adds enabled Euler components before restoring owner scale.
pub(super) fn rotation_add_x(owner: Mat4, target: Mat4) -> Mat4 {
    let m = Mat3::from_mat4(owner);
    let (mut old, e) = copy_angles(m, target);
    old.x += e.x;
    let rot = xyz_matrix(old);
    let mut result = owner;
    for i in 0..3 {
        *result.col_mut(i) = (rot.col(i) * m.col(i).length()).extend(0.);
    }
    result
}

fn copy_angles(m: Mat3, target: Mat4) -> (Vec3, Vec3) {
    let [a, b] = xyz_candidates(m);
    let old = if a.abs().element_sum() > b.abs().element_sum() {
        b
    } else {
        a
    };
    let [a, b] = xyz_candidates(stable_y(target)).map(|mut e| {
        for i in 0..3 {
            let d = e[i] - old[i];
            if d.abs() > std::f32::consts::PI {
                e[i] -= (d / std::f32::consts::TAU).round() * std::f32::consts::TAU;
            }
        }
        e
    });
    let e = if (a - old).abs().element_sum() > (b - old).abs().element_sum() {
        b
    } else {
        a
    };
    (old, e)
}

fn xyz_matrix(e: Vec3) -> Mat3 {
    // eulO_to_mat3 uses double intermediates, then stores single precision.
    let [(si, ci), (sj, cj), (sh, ch)] = e.to_array().map(|v| f64::from(v).sin_cos());
    let (cc, cs, sc, ss) = (ci * ch, ci * sh, si * ch, si * sh);
    Mat3::from_cols_array(
        &[
            cj * ch,
            cj * sh,
            -sj,
            sj * sc - cs,
            sj * ss + cc,
            cj * si,
            sj * cc + ss,
            sj * cs - sc,
            cj * ci,
        ]
        .map(|v| v as f32),
    )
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
