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
    let z = old_x.cross(y).try_normalize().context("拉伸平面退化")?;
    let x = y.cross(z);
    let size_y = m.y_axis.truncate().length();
    // Keep the existing FaceIt calibration until inherited scale is matched
    // upstream. Dividing by the fitted Y scale currently shifts seam hits.
    let distance = offset.length();
    ensure!(distance.is_finite() && distance > 0., "拉伸标定无效");
    let rest = if calibrate { distance } else { length };
    let scale = distance / rest;
    let width = (size_y / scale).powf(0.5 * bulge);
    let result = Mat4::from_cols(
        (x * width * old_x.length()).extend(0.),
        (y * scale).extend(0.),
        (z * width * m.z_axis.truncate().length()).extend(0.),
        m.w_axis,
    );
    Ok((result, rest))
}

#[cfg(test)]
mod tests {
    use super::*;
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
