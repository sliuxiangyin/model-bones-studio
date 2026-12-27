//! Classic edit-bone orientation and parent-relative rest transforms.
use super::{FaceItAssets, PlacedRig};
use crate::face::constraint_pose::{BoneInput, Constraint};
use anyhow::{Context, Result, ensure};
#[cfg(test)]
use glam::{DMat3, DVec3};
use glam::{Mat4, Vec3};
use std::collections::HashMap;

// Shortest rotation from +Y. Near -Y avoid cancellation in 1 + y.
#[cfg(test)]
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
    let unit_axis = axis.try_normalize().context("中性骨段退化")?;
    let base = zero_roll(unit_axis);
    let relative = inverse_basis(base) * visual;
    ensure!(relative.determinant() > 0., "中性姿态方向无效");
    let q = crate::face::constraint_pose::blender_quat(relative);
    ensure!(q.is_finite() && q.w.hypot(q.y) > 1e-8, "中性骨滚转退化");
    let roll = 2. * q.y.atan2(q.w);
    Ok(roll_matrix(unit_axis, roll) * base)
}

// Blender invert_m3_m3 expands determinant_m3_array along row zero.
// glam expands along column zero, so transpose on both sides of the inverse.
fn inverse_basis(m: glam::Mat3) -> glam::Mat3 {
    let t = m.transpose();
    let (x, y, z) = (t.x_axis, t.y_axis, t.z_axis);
    let a = y.cross(z);
    let det = x.x * a.x + x.y * a.y + x.z * a.z;
    glam::Mat3::from_cols(a, z.cross(x), x.cross(y)) * det.recip()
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
    let post = crate::face::constraint_pose::armature_product(
        parent,
        Mat4::from_mat3(roll_matrix(unit, 0.) * base),
    );
    let z = inverse_basis(Mat3::from_mat4(edit)) * post.z_axis.truncate();
    let roll = -z.x.atan2(z.z);
    let mut local = Mat4::from_mat3(roll_matrix(unit, roll) * base);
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

// Blender axis_angle_normalized_to_mat3_ex multiplies each axis pair first.
fn roll_matrix(axis: Vec3, roll: f32) -> glam::Mat3 {
    let (sin, cos) = roll.sin_cos();
    let s = axis * sin;
    let Vec3 { x, y, z } = axis;
    let k = 1. - cos;
    let (xy, xz, yz) = (x * y * k, x * z * k, y * z * k);
    glam::Mat3::from_cols(
        Vec3::new(x * x * k + cos, xy + s.z, xz - s.y),
        Vec3::new(xy - s.z, y * y * k + cos, yz + s.x),
        Vec3::new(xz + s.y, yz - s.x, z * z * k + cos),
    )
}

impl PlacedRig {
    /// Consume named constraint stacks only. No fitted matrices are needed.
    pub(super) fn classic_rest_graph(
        &self,
        edit: &PlacedRig,
        assets: &FaceItAssets,
        stacks: HashMap<String, Vec<Constraint>>,
    ) -> Result<Vec<BoneInput>> {
        use glam::Mat3;
        let rolls: HashMap<String, f32> = serde_json::from_str(include_str!(
            "../../../../../../assets/faceit/classic-template-roll.json"
        ))?;
        let jaw = &assets
            .entries
            .iter()
            .find(|e| e.index == 102)
            .context("下颌组缺失")?
            .all;
        let mut rest = HashMap::new();
        for b in edit.bones.iter().filter(|b| !b.removed) {
            let head = Vec3::from(b.head);
            let unit = (Vec3::from(b.tail) - head)
                .try_normalize()
                .context("编辑骨段退化")?;
            let base = zero_roll(unit);
            let mut roll = *rolls.get(&b.name).context("模板滚转角缺失")?;
            if jaw.contains(&b.name) {
                // Blender armature_calc_roll_exec, CALC_ROLL_TAN_POS_X.
                let mut parent = b.parent.as_ref();
                while let Some(name) = parent {
                    let p = edit
                        .bones
                        .iter()
                        .find(|p| &p.name == name)
                        .context("下颌父骨缺失")?;
                    let tangent = unit + (Vec3::from(p.head) - Vec3::from(p.tail)).normalize();
                    parent = p.parent.as_ref();
                    if tangent.length() < 1e-5 {
                        continue;
                    }
                    let align = tangent.normalize();
                    let up = align - unit * unit.dot(align);
                    let z = base.z_axis.normalize();
                    roll = if unit.dot(align).abs() >= 1. - f32::EPSILON {
                        0.
                    } else if up.dot(z) >= 0. {
                        2. * (0.5 * up.normalize().distance(z)).min(1.).asin()
                    } else {
                        std::f32::consts::PI
                            - 2. * (0.5 * up.normalize().distance(-z)).min(1.).asin()
                    };
                    if base.z_axis.cross(up).dot(unit) < 0. {
                        roll = -roll;
                    }
                    break;
                }
            }
            let mut m = Mat4::from_mat3(roll_matrix(unit, roll) * base);
            m.w_axis = head.extend(1.);
            ensure!(
                m.is_finite() && rest.insert(b.name.as_str(), m).is_none(),
                "静止骨无效或重复 {}",
                b.name
            );
        }
        let mut graph = edit.finalize_graph(rest, stacks)?;
        #[cfg(test)]
        if let Ok(path) = std::env::var("FACEIT_PRE_SCALE") {
            let rows: HashMap<String, [f32; 18]> = serde_json::from_slice(&std::fs::read(path)?)?;
            ensure!(rows.len() == graph.len(), "缩放前骨数不一致");
            for b in &graph {
                let r = rows.get(&b.name).context("缩放前参考缺骨")?;
                ensure!(
                    b.rest.iter().zip(r).all(|(a, e)| (a - e).abs() < 1e-5)
                        && (b.length.unwrap() - r[16]).abs() < 1e-5,
                    "缩放前矩阵或长度超差 {}",
                    b.name
                );
            }
        }
        // Blender armature_transform_recurse applies object scale to arm_head/arm_tail
        // and preserves the orientation in each bone's own parent space.
        let mut resolved = HashMap::<String, (Mat4, f32, Vec3)>::new();
        while resolved.len() < graph.len() {
            let before = resolved.len();
            for (input, bone) in graph
                .iter_mut()
                .zip(self.bones.iter().filter(|b| !b.removed))
            {
                if resolved.contains_key(&input.name) {
                    continue;
                }
                let (parent, len, anchor) = match &input.parent {
                    Some(name) => match resolved.get(name) {
                        Some(p) => *p,
                        None => continue,
                    },
                    None => (Mat4::IDENTITY, 0., Vec3::ZERO),
                };
                let pre = Mat3::from_mat4(Mat4::from_cols_array(
                    input.parent_rest.as_ref().unwrap_or(&input.rest),
                ));
                let head = Vec3::from(bone.head);
                let tail = Vec3::from(bone.tail);
                let (start, axis) = parent_segment(parent, anchor, head, tail)?;
                let unit = axis.try_normalize().context("缩放骨段退化")?;
                let base = zero_roll(unit);
                let z = inverse_basis(base) * pre.z_axis;
                let mut local = Mat4::from_mat3(roll_matrix(unit, z.x.atan2(z.z)) * base);
                local.w_axis = (start + Vec3::Y * len).extend(1.);
                let world = crate::face::constraint_pose::armature_product(parent, local);
                input.length = Some(axis.length());
                input.rest = world.to_cols_array();
                input.parent_rest = input.parent.as_ref().map(|_| local.to_cols_array());
                resolved.insert(input.name.clone(), (world, axis.length(), tail));
            }
            ensure!(resolved.len() > before, "缩放骨架父子关系无效");
        }
        Ok(graph)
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
                length: None,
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
                input.length = Some(length);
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
    #[ignore = "requires isolated FaceIt placement snapshots"]
    fn classic_neutral_endpoints() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?);
        let mut ok = true;
        for name in ["nren-12_preview", "role-1_export", "role-1"] {
            let [actual, pose, _] = PlacedRig::reference_stages(&root, name)?;
            ensure!(!pose.is_empty() && actual.len() == pose.len(), "骨数不符");
            for (i, label) in ["head", "tail"].into_iter().enumerate() {
                let mut errors = Vec::new();
                for (bone, expected) in &pose {
                    let got = actual.get(bone).context("中性姿态缺骨")?;
                    let delta = Vec3::from(got[i]) - Vec3::from(expected[i]);
                    ensure!(delta.is_finite(), "{name} {bone} {label} 非有限值");
                    if delta != Vec3::ZERO {
                        errors.push((delta.length(), bone, delta));
                    }
                }
                errors.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
                let changed = errors.len();
                ok &= errors.iter().all(|e| e.0 < 1e-5);
                errors.truncate(3);
                println!("{name} neutral {label} changed={changed} worst={errors:?}");
            }
        }
        ensure!(ok, "原版静止骨架输入下中性端点超差");
        Ok(())
    }

    #[test]
    fn applied_twist_preserves_roll_without_pose_scale() -> Result<()> {
        use glam::Mat3;
        let axis = Vec3::new(-0.3, 0.4, 0.7).normalize();
        let expected = roll_matrix(axis, -1.3) * zero_roll(axis);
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
