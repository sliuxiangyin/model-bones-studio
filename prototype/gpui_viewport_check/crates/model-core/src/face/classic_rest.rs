//! Classic edit-bone orientation and parent-relative rest transforms.
use super::{FaceItAssets, PlacedRig, RigBoneFile};
use crate::face::constraint_pose::{BoneInput, Constraint};
use anyhow::{Context, Result, ensure};
use glam::{DMat3, DVec3, Mat4, Vec3};
use std::collections::HashMap;

// Shortest rotation from +Y. Near -Y avoid cancellation in 1 + y.
fn frame(axis: Vec3) -> Result<DMat3> {
    let v = axis.as_dvec3().try_normalize().context("静止骨方向退化")?;
    let DVec3 { x, y, z } = v;
    let radial = x * x + z * z;
    if y < 0. && radial < 1e-18 {
        return Ok(DMat3::from_diagonal(DVec3::new(-1., -1., 1.)));
    }
    let inv = if y < 0. {
        (1. - y) / radial
    } else {
        (1. + y).recip()
    };
    Ok(DMat3::from_cols(
        DVec3::new(1. - x * x * inv, -x, -x * z * inv),
        v,
        DVec3::new(-x * z * inv, -z, 1. - z * z * inv),
    ))
}

// Pose as rest uses the stored edit endpoints, then extracts the twist around
// local Y from the visual pose relative to the zero-roll frame.
fn applied_basis(axis: Vec3, visual: glam::Mat3) -> Result<glam::Mat3> {
    use glam::{Mat3, Quat};
    let unit_axis = axis.try_normalize().context("中性骨段退化")?;
    let base = zero_roll(unit_axis);
    let relative = base.inverse() * visual;
    let unit = |v: Vec3| v.try_normalize().context("中性骨轴退化");
    let normalized = Mat3::from_cols(
        unit(relative.x_axis)?,
        unit(relative.y_axis)?,
        unit(relative.z_axis)?,
    );
    ensure!(normalized.determinant() > 0., "中性姿态方向无效");
    let q = Quat::from_mat3(&normalized);
    ensure!(q.is_finite() && q.w.hypot(q.y) > 1e-8, "中性骨滚转退化");
    let roll = 2. * q.y.atan2(q.w);
    Ok(Mat3::from_axis_angle(unit_axis, roll) * base)
}

// Blender subtracts the stored edit tail before transforming each endpoint.
// Transforming the direction directly changes rounding for short children.
pub(super) fn parent_segment(
    parent: Mat4,
    anchor: Vec3,
    head: Vec3,
    tail: Vec3,
) -> Result<(Vec3, Vec3)> {
    let inv = crate::face::constraint_pose::rest_inverse(parent).context("父骨静止矩阵不可逆")?;
    let linear = glam::Mat3::from_mat4(inv);
    let start = linear * (head - anchor);
    Ok((start, linear * (tail - anchor) - start))
}

fn finalize_bone(
    (parent, length, anchor): (Mat4, f32, Vec3),
    head: Vec3,
    tail: Vec3,
    edit: Mat4,
) -> Result<(Mat4, Mat4, f32)> {
    use glam::Mat3;
    let (start, axis) = parent_segment(parent, anchor, head, tail)?;
    let unit = axis.try_normalize().context("父空间骨段退化")?;
    let base = zero_roll(unit);
    let z = Mat3::from_mat4(edit).inverse() * (Mat3::from_mat4(parent) * base.z_axis);
    let roll = -z.x.atan2(z.z);
    let mut local = Mat4::from_mat3(Mat3::from_axis_angle(unit, roll) * base);
    local.w_axis = (start + Vec3::Y * length).extend(1.);
    ensure!(local.is_finite(), "应用后局部矩阵无效");
    Ok((
        crate::face::constraint_pose::armature_product(parent, local),
        local,
        axis.length(),
    ))
}

fn zero_roll(Vec3 { x, y, z }: Vec3) -> glam::Mat3 {
    let mut theta = 1. + y;
    if theta <= 6.1e-3 {
        let r = x * x + z * z;
        if r <= 2.5e-4_f32.powi(2) {
            return glam::Mat3::from_diagonal(Vec3::new(-1., -1., 1.));
        }
        theta = r * 0.5 + r * r * 0.125;
    }
    glam::Mat3::from_cols(
        Vec3::new(1. - x * x / theta, -x, -x * z / theta),
        Vec3::new(x, y, z),
        Vec3::new(-x * z / theta, -z, 1. - z * z / theta),
    )
}

impl RigBoneFile {
    fn roll(&self) -> Result<f64> {
        let rows = self.matrix_local.context("经典模板缺少 matrix_local")?;
        let template = Mat4::from_cols_array_2d(&rows).transpose();
        let base = frame(Vec3::from(self.tail) - Vec3::from(self.head))?;
        let z = base.transpose() * template.z_axis.truncate().as_dvec3();
        ensure!(
            z.is_finite() && z.x.hypot(z.z) > 1e-8,
            "模板滚转角无效 {}",
            self.name
        );
        Ok(z.x.atan2(z.z))
    }
}

impl PlacedRig {
    /// Consume named constraint stacks only. No fitted matrices are needed.
    pub(super) fn classic_rest_graph(
        &self,
        axes: &HashMap<String, Vec3>,
        assets: &FaceItAssets,
        stacks: HashMap<String, Vec<Constraint>>,
    ) -> Result<Vec<BoneInput>> {
        let templates: HashMap<_, _> = assets.bones.iter().map(|b| (b.name.as_str(), b)).collect();
        let active = self.bones.iter().filter(|b| !b.removed);
        let mut rest = HashMap::new();
        for b in active.clone() {
            let t = templates.get(b.name.as_str()).context("找不到模板骨")?;
            let head = Vec3::from(b.head);
            let pre = frame(*axes.get(&b.name).context("缺少编辑态方向")?)?
                * DMat3::from_rotation_y(t.roll()?);
            let post = frame(Vec3::from(b.tail) - head).with_context(|| b.name.clone())?;
            let z = post.transpose() * pre.z_axis;
            let basis = post * DMat3::from_rotation_y(z.x.atan2(z.z));
            let mut m = Mat4::from_mat3(basis.as_mat3());
            m.w_axis = head.extend(1.);
            ensure!(
                m.is_finite() && rest.insert(b.name.as_str(), m).is_none(),
                "静止骨无效或重复 {}",
                b.name
            );
        }
        self.finalize_graph(rest, stacks)
    }

    pub(super) fn applied_rest_graph(
        &self,
        pose: &[Mat4],
        stacks: HashMap<String, Vec<Constraint>>,
    ) -> Result<Vec<BoneInput>> {
        let active = self.bones.iter().filter(|b| !b.removed);
        ensure!(
            active.clone().count() == pose.len(),
            "中性姿态与骨架数量不一致"
        );
        let mut rest = HashMap::new();
        for (b, m) in active.zip(pose) {
            let head = Vec3::from(b.head);
            let basis = applied_basis(Vec3::from(b.tail) - head, glam::Mat3::from_mat4(*m))
                .with_context(|| format!("应用中性姿态失败 {}", b.name))?;
            let mut r = Mat4::from_mat3(basis);
            r.w_axis = head.extend(1.);
            rest.insert(b.name.as_str(), r);
        }
        self.finalize_graph(rest, stacks)
    }

    fn finalize_graph(
        &self,
        rest: HashMap<&str, Mat4>,
        mut stacks: HashMap<String, Vec<Constraint>>,
    ) -> Result<Vec<BoneInput>> {
        ensure!(
            !rest.is_empty() && rest.len() == stacks.len(),
            "约束栈与骨架数量不一致"
        );
        let mut graph = Vec::with_capacity(rest.len());
        for b in self.bones.iter().filter(|b| !b.removed) {
            graph.push(BoneInput {
                name: b.name.clone(),
                parent: b.parent.clone(),
                rest: rest[b.name.as_str()].to_cols_array(),
                parent_rest: None,
                stack: stacks.remove(&b.name).context("缺少应用后约束")?,
            });
        }
        let mut resolved = HashMap::<String, (Mat4, f32, Vec3)>::new();
        while resolved.len() < graph.len() {
            let previous = resolved.len();
            for (input, bone) in graph
                .iter_mut()
                .zip(self.bones.iter().filter(|b| !b.removed))
            {
                if resolved.contains_key(&input.name) {
                    continue;
                }
                let parent = match &input.parent {
                    Some(name) => match resolved.get(name) {
                        Some(value) => *value,
                        None => continue,
                    },
                    None => (Mat4::IDENTITY, 0., Vec3::ZERO),
                };
                let (world, local, length) = finalize_bone(
                    parent,
                    Vec3::from(bone.head),
                    Vec3::from(bone.tail),
                    Mat4::from_cols_array(&input.rest),
                )?;
                input.rest = world.to_cols_array();
                input.parent_rest = input.parent.as_ref().map(|_| local.to_cols_array());
                resolved.insert(input.name.clone(), (world, length, Vec3::from(bone.tail)));
            }
            ensure!(resolved.len() > previous, "应用后父骨缺失或成环");
        }
        Ok(graph)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn applied_twist_preserves_roll_without_pose_scale() -> Result<()> {
        use glam::Mat3;
        let axis = Vec3::new(-0.3, 0.4, 0.7).normalize();
        let expected = Mat3::from_axis_angle(axis, -1.3) * zero_roll(axis);
        let visual = expected * Mat3::from_diagonal(Vec3::new(0.8, 2., 1.25));
        assert!(applied_basis(axis * 0.002, visual)?.abs_diff_eq(expected, 1e-6));
        assert!(applied_basis(Vec3::ZERO, visual).is_err());
        Ok(())
    }

    #[test]
    fn parent_tail_offset_round_trips_short_child() -> Result<()> {
        let parent =
            Mat4::from_rotation_translation(glam::Quat::from_rotation_x(0.6), Vec3::Z * 5.);
        let head = parent.transform_point3(Vec3::Y * 0.05);
        let tail = head + Vec3::Y * 0.002;
        let (world, local, length) =
            finalize_bone((parent, 0.05, head), head, tail, Mat4::IDENTITY)?;
        assert!(world.abs_diff_eq(parent * local, 1e-6));
        assert!(world.w_axis.truncate().abs_diff_eq(head, 1e-6));
        assert!(
            world
                .transform_point3(Vec3::Y * length)
                .abs_diff_eq(tail, 1e-6)
        );
        Ok(())
    }

    #[test]
    fn rest_axes_are_right_handed() -> Result<()> {
        assert!(frame(Vec3::ZERO).is_err());
        for axis in [
            Vec3::Y,
            -Vec3::Y,
            Vec3::new(1e-6, -1., 1e-5),
            Vec3::new(-3., 4., 2.),
        ] {
            let m = frame(axis)?;
            assert!(m.y_axis.abs_diff_eq(axis.as_dvec3().normalize(), 1e-10));
            assert!(m.x_axis.cross(m.y_axis).abs_diff_eq(m.z_axis, 1e-10));
        }
        Ok(())
    }
}
