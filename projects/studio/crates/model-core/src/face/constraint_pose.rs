//! Classic FaceIt, full parent inheritance, same-armature world Copy Transforms (Replace).
//! Input matrices are column-major. No access to Blender or evaluated pose tables.
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoneInput {
    pub name: String,
    pub parent: Option<String>,
    pub rest: [f32; 16],
    /// Direct parent-space rest avoids subtracting large world positions for short bones.
    pub parent_rest: Option<[f32; 16]>,
    #[serde(default)]
    pub length: Option<f32>,
    pub stack: Vec<Constraint>,
}

#[derive(Clone, Deserialize, serde::Serialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Constraint {
    #[serde(rename = "ROTATION_BEFORE")]
    Before { target: String },
    #[serde(rename = "ROTATION_AFTER")]
    After { target: String },
    #[serde(rename = "ROTATION_ADD")]
    AddX { target: String },
    #[serde(rename = "COPY_SCALE")]
    Scale { target: String },
    #[serde(rename = "COPY_TRANSFORMS")]
    CopyTransforms {
        target: String,
        influence: f32,
        properties: Vec<String>,
    },
    #[serde(rename = "LOCAL_OFFSET")]
    LocalOffset {
        target: String,
        signs: [f32; 3],
        influence: f32,
    },
    #[serde(rename = "WORLD_LOCATION")]
    WorldLocation { target: String, tail: f32 },
    #[serde(rename = "DAMPED_TRACK")]
    DampedTrack { target: String, tail: f32 },
    #[serde(rename = "STRETCH_TO")]
    StretchTo {
        target: String,
        tail: f32,
        length: f32,
        bulge: f32,
    },
}

enum Step {
    Before(usize),
    After(usize),
    AddX(usize),
    Scale(usize),
    Copy(CopyStep),
    Offset(usize, Vec3, f32),
    Location(usize, f32),
    Track(usize, f32),
    Stretch {
        target: usize,
        tail: f32,
        length: f32,
        bulge: f32,
    },
}

struct CopyStep {
    target: usize,
    influence: f32,
    properties: Vec<String>,
}

struct Joint {
    name: String,
    parent: Option<usize>,
    rest: Mat4,
    local_rest: Mat4,
    inverse_rest: Mat4,
    skin_inverse: glam::DMat4,
    stack: Vec<Step>,
}

pub struct PoseGraph {
    joints: Vec<Joint>,
    order: Vec<usize>,
}

pub struct EvaluatedPose {
    /// Both arrays follow the original bone order, independent of graph traversal.
    pub pose: Vec<Mat4>,
    pub skin: Vec<Mat4>,
}

fn validate(m: Mat4, name: &str) -> Result<()> {
    ensure!(
        m.is_finite()
            && m.determinant().is_finite()
            && m.determinant() > 1e-12
            && m.row(3).abs_diff_eq(glam::Vec4::W, 1e-6),
        "不支持的骨骼矩阵 {name}"
    );
    Ok(())
}

#[path = "armature_inverse.rs"]
mod armature_inverse;
pub(super) use armature_inverse::rest_inverse;
#[path = "constraint_bake.rs"]
mod bake;
#[path = "classic_action.rs"]
mod classic_action;
pub use bake::ControlFrame;

impl PoseGraph {
    pub fn compile(input: Vec<BoneInput>) -> Result<Self> {
        let n = input.len();
        ensure!(n > 0, "空骨架");
        let mut ids = HashMap::new();
        let mut inverse = Vec::with_capacity(n);
        for (i, b) in input.iter().enumerate() {
            ensure!(
                !b.name.is_empty() && ids.insert(b.name.clone(), i).is_none(),
                "骨名为空或重复 {}",
                b.name
            );
            let rest = Mat4::from_cols_array(&b.rest);
            validate(rest, &b.name)?;
            inverse.push(rest.inverse());
        }
        let mut users = vec![Vec::new(); n];
        let mut pending = vec![0usize; n];
        let mut joints = Vec::with_capacity(n);
        for (i, b) in input.into_iter().enumerate() {
            let mut link = |name: &str| -> Result<usize> {
                let id = *ids
                    .get(name)
                    .with_context(|| format!("{} 缺少依赖 {name}", b.name))?;
                users[id].push(i);
                pending[i] += 1;
                Ok(id)
            };
            let parent = b.parent.as_deref().map(&mut link).transpose()?;
            let rest = Mat4::from_cols_array(&b.rest);
            let local_rest = if let Some(raw) = b.parent_rest {
                let p = parent.context("根骨不能指定父空间静止矩阵")?;
                let local = Mat4::from_cols_array(&raw);
                validate(local, &b.name)?;
                ensure!(
                    (inverse[p].inverse() * local).abs_diff_eq(rest, 1e-5),
                    "静止矩阵不一致 {}",
                    b.name
                );
                local
            } else {
                parent.map_or(rest, |p| inverse[p] * rest)
            };
            let mut stack = Vec::new();
            for item in b.stack {
                stack.push(match item {
                    Constraint::Before { target } => Step::Before(link(&target)?),
                    Constraint::After { target } => Step::After(link(&target)?),
                    Constraint::AddX { target } => Step::AddX(link(&target)?),
                    Constraint::Scale { target } => Step::Scale(link(&target)?),
                    Constraint::CopyTransforms {
                        target,
                        influence,
                        properties,
                    } => {
                        ensure!((0.0..=1.0).contains(&influence), "无效影响量 {}", b.name);
                        Step::Copy(CopyStep {
                            target: link(&target)?,
                            influence,
                            properties,
                        })
                    }
                    Constraint::LocalOffset {
                        target,
                        influence,
                        signs,
                    } => {
                        ensure!(
                            (0.0..=1.0).contains(&influence) && signs.iter().all(|v| v.abs() == 1.),
                            "无效位置复制参数"
                        );
                        Step::Offset(link(&target)?, Vec3::from_array(signs), influence)
                    }
                    Constraint::WorldLocation { target, tail } => {
                        Step::Location(link(&target)?, tail)
                    }
                    Constraint::DampedTrack { target, tail } => Step::Track(link(&target)?, tail),
                    Constraint::StretchTo {
                        target,
                        tail,
                        length,
                        bulge,
                    } => {
                        ensure!(
                            length.is_finite() && length > 0. && bulge.is_finite(),
                            "拉伸参数无效"
                        );
                        Step::Stretch {
                            target: link(&target)?,
                            tail,
                            length,
                            bulge,
                        }
                    }
                });
            }
            joints.push(Joint {
                name: b.name,
                parent,
                local_rest,
                rest,
                inverse_rest: inverse[i],
                skin_inverse: rest.as_dmat4().inverse(),
                stack,
            });
        }
        let mut ready: VecDeque<_> = (0..n).filter(|&i| pending[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = ready.pop_front() {
            order.push(i);
            for &j in &users[i] {
                pending[j] -= 1;
                if pending[j] == 0 {
                    ready.push_back(j);
                }
            }
        }
        ensure!(order.len() == n, "父骨或约束目标存在循环依赖");
        Ok(Self { joints, order })
    }

    /// Inputs must include every basis, including identities. Property paths are inert map keys.
    pub fn evaluate(
        &self,
        basis: &HashMap<String, [f32; 16]>,
        properties: &HashMap<String, f32>,
    ) -> Result<EvaluatedPose> {
        self.evaluate_inner(basis, properties, None)
    }

    pub(super) fn neutral_lengths(
        &self,
        properties: &HashMap<String, f32>,
    ) -> Result<HashMap<String, f32>> {
        let neutral = self
            .joints
            .iter()
            .map(|b| (b.name.clone(), Mat4::IDENTITY.to_cols_array()))
            .collect();
        let mut lengths = HashMap::new();
        self.evaluate_inner(&neutral, properties, Some(&mut lengths))?;
        Ok(lengths)
    }

    fn evaluate_inner(
        &self,
        basis: &HashMap<String, [f32; 16]>,
        properties: &HashMap<String, f32>,
        mut calibration: Option<&mut HashMap<String, f32>>,
    ) -> Result<EvaluatedPose> {
        let mut pose = vec![Mat4::IDENTITY; self.joints.len()];
        let mut skin = pose.clone();
        let mut local = vec![Mat4::IDENTITY; pose.len()];
        for &i in &self.order {
            let b = &self.joints[i];
            let delta = Mat4::from_cols_array(
                basis
                    .get(&b.name)
                    .with_context(|| format!("缺少局部姿态 {}", b.name))?,
            );
            validate(delta, &b.name)?;
            let origin = b
                .parent
                .map_or(b.local_rest, |p| armature_product(pose[p], b.local_rest));
            let mut current = axes::apply_parent(origin, delta);
            let mut inverse = None;
            let mut to_local = |m| -> Result<Mat4> {
                let inv = *inverse.get_or_insert_with(|| rest_inverse(origin));
                Ok(axes::apply_parent(inv.context("约束父变换不可逆")?, m))
            };
            let target_point = |id: usize, tail: f32| pose[id].transform_point3(Vec3::Y * tail);
            for step in &b.stack {
                match step {
                    Step::Copy(copy) => {
                        current = blend(current, pose[copy.target], copy.weight(properties)?)?
                    }
                    Step::Before(id) => {
                        // LOCAL_WITH_PARENT expresses the pose in the target's rest frame.
                        let target = armature_product(self.joints[*id].inverse_rest, pose[*id]);
                        current = axes::rotation_before(current, target);
                    }
                    Step::Scale(id) => {
                        let mut owner = to_local(current)?;
                        axes::copy_scale(&mut owner, local[*id]);
                        current = axes::apply_parent(origin, owner);
                    }
                    Step::AddX(id) => {
                        let owner = axes::rotation_add_x(to_local(current)?, local[*id]);
                        current = axes::apply_parent(origin, owner);
                    }
                    Step::After(id) => {
                        let (s, mut q, translation) =
                            to_local(current)?.to_scale_rotation_translation();
                        let (_, rotation, _) = local[*id].to_scale_rotation_translation();
                        q *= rotation;
                        current = axes::apply_parent(
                            origin,
                            Mat4::from_scale_rotation_translation(s, q.normalize(), translation),
                        );
                    }
                    Step::Offset(id, signs, influence) => {
                        if *influence == 0. {
                            continue;
                        }
                        // Solve the full local offset first. Blender mixes influence
                        // after returning to pose space, which matters for short bones.
                        let mut owner = to_local(current)?;
                        let target = local[*id].w_axis.truncate() * *signs;
                        owner.w_axis += target.extend(0.);
                        current = blend(current, axes::apply_parent(origin, owner), *influence)?;
                    }
                    Step::Location(id, tail) => {
                        current.w_axis = target_point(*id, *tail).extend(1.)
                    }
                    Step::Stretch {
                        target,
                        tail,
                        length,
                        bulge,
                    } => {
                        let point = target_point(*target, *tail);
                        let (result, rest) =
                            axes::stretch(current, point, *length, *bulge, calibration.is_some())?;
                        if let Some(lengths) = calibration.as_deref_mut() {
                            ensure!(
                                lengths.insert(b.name.clone(), rest).is_none(),
                                "拉伸标定重复 {}",
                                b.name
                            );
                        }
                        current = result;
                    }
                    Step::Track(id, tail) => {
                        let offset = target_point(*id, *tail) - current.w_axis.truncate();
                        current = axes::track_y(current, offset)?;
                    }
                }
            }
            local[i] = to_local(current)?;
            validate(current, &b.name)?;
            pose[i] = current;
            skin[i] = (current.as_dmat4() * b.skin_inverse).as_mat4();
            ensure!(skin[i].is_finite(), "蒙皮矩阵溢出 {}", b.name);
        }
        Ok(EvaluatedPose { pose, skin })
    }
}

// Blender 5.2 mul_m4_m4m4 on SSE2 groups the products in pairs.
pub(super) fn armature_product(a: Mat4, b: Mat4) -> Mat4 {
    let col = |v: glam::Vec4| (a.x_axis * v.x + a.y_axis * v.y) + (a.z_axis * v.z + a.w_axis * v.w);
    Mat4::from_cols(col(b.x_axis), col(b.y_axis), col(b.z_axis), col(b.w_axis))
}

impl CopyStep {
    fn weight(&self, props: &HashMap<String, f32>) -> Result<f32> {
        if self.properties.is_empty() {
            return Ok(self.influence);
        }
        let mut value = 0.;
        for key in &self.properties {
            value += *props
                .get(key)
                .with_context(|| format!("缺少驱动属性 {key}"))?;
        }
        ensure!(value.is_finite(), "驱动值异常");
        Ok(value.clamp(0., 1.))
    }
}

#[path = "constraint_axes.rs"]
mod axes;
pub(super) use axes::blender_quat;
pub(super) use axes::track_y;

fn blend(a: Mat4, b: Mat4, t: f32) -> Result<Mat4> {
    if t == 0. {
        return Ok(a);
    }
    if t == 1. {
        return Ok(b);
    }
    let decompose = |m: Mat4| -> Result<_> {
        validate(m, "Copy Transforms")?;
        let (s, q) = axes::polar(glam::Mat3::from_mat4(m))?;
        let p = m.w_axis.truncate();
        let q = if (q.length_squared() - 1.).abs() >= 0.0006 {
            q.normalize()
        } else {
            q
        };
        Ok((s, q, p))
    };
    let (sa, qa, pa) = decompose(a)?;
    let (sb, qb, pb) = decompose(b)?;
    // Blender's small-angle branch uses linear quaternion weights and does
    // not renormalize before conversion. Normalization loses the scale change.
    let dot = qa.dot(qb);
    let (a, b) = if dot.abs() >= 0.9999 {
        (1. - t, t)
    } else {
        let angle = dot.abs().acos();
        let denom = angle.sin();
        (((1. - t) * angle).sin() / denom, (t * angle).sin() / denom)
    };
    let q = qa * a.copysign(dot) + qb * b;
    // Quaternion products are double precision, matrix storage is single.
    let [x, y, z, w] = q.to_array().map(f64::from);
    let stretch = sa * (1. - t) + sb * t;
    let rotation = glam::DMat3::from_cols(
        glam::DVec3::new(
            1. - 2. * (y * y + z * z),
            2. * (x * y + w * z),
            2. * (x * z - w * y),
        ),
        glam::DVec3::new(
            2. * (x * y - w * z),
            1. - 2. * (x * x + z * z),
            2. * (y * z + w * x),
        ),
        glam::DVec3::new(
            2. * (x * z + w * y),
            2. * (y * z - w * x),
            1. - 2. * (x * x + y * y),
        ),
    )
    .as_mat3();
    let mut result = Mat4::from_mat3(rotation * stretch);
    result.w_axis = pa.lerp(pb, t).extend(1.);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bone(name: &str, parent: Option<&str>) -> BoneInput {
        BoneInput {
            name: name.into(),
            parent: parent.map(str::to_owned),
            rest: Mat4::IDENTITY.to_cols_array(),
            parent_rest: None,
            length: None,
            stack: vec![],
        }
    }
    #[test]
    fn copy_retains_symmetric_stretch() -> Result<()> {
        let mut m = Mat4::IDENTITY;
        m.x_axis.y = 0.25;
        m.y_axis.x = 0.25;
        assert!(blend(Mat4::IDENTITY, m, 0.5)?.abs_diff_eq((Mat4::IDENTITY + m) * 0.5, 1e-6));
        Ok(())
    }

    #[test]
    fn small_angle_copy_retains_blender_scale() -> Result<()> {
        let m = blend(
            Mat4::from_rotation_x(3.0),
            Mat4::from_rotation_x(3.0268654),
            1. / 3.,
        )?;
        assert!((m.y_axis.length() - 0.99992).abs() < 2e-6);
        assert_eq!(m.w_axis, glam::Vec4::W);
        Ok(())
    }
    #[test]
    fn reject_cycles_and_missing_dependencies() {
        assert!(PoseGraph::compile(vec![bone("a", Some("b")), bone("b", Some("a"))]).is_err());
        assert!(PoseGraph::compile(vec![bone("a", Some("b"))]).is_err());
        assert!(PoseGraph::compile(vec![bone("a", None), bone("a", None)]).is_err());
    }
    #[test]
    fn child_uses_constrained_parent_and_inverse_rest() -> Result<()> {
        let mut parent = bone("a", None);
        parent.stack.push(Constraint::CopyTransforms {
            target: "b".into(),
            influence: 0.,
            properties: vec!["x".into()],
        });
        let mut child = bone("c", Some("a"));
        child.rest = Mat4::from_translation(glam::Vec3::Y).to_cols_array();
        let graph = PoseGraph::compile(vec![child, parent, bone("b", None)])?;
        let mut basis: HashMap<_, _> = ["a", "b", "c"]
            .map(|s| (s.to_string(), Mat4::IDENTITY.to_cols_array()))
            .into();
        basis.insert(
            "b".into(),
            Mat4::from_translation(glam::Vec3::X).to_cols_array(),
        );
        assert!(graph.evaluate(&basis, &HashMap::new()).is_err());
        let result = graph.evaluate(&basis, &[("x".into(), 0.5)].into())?;
        assert_eq!(result.skin[0], Mat4::from_translation(glam::Vec3::X * 0.5));
        Ok(())
    }
    #[test]
    #[ignore = "requires Blender probe file"]
    fn compare_copy_stack() -> Result<()> {
        #[derive(Deserialize)]
        struct Probe {
            bones: Vec<BoneInput>,
            frames: Vec<Frame>,
        }
        #[derive(Deserialize)]
        struct Frame {
            #[serde(default)]
            label: String,
            basis: HashMap<String, [f32; 16]>,
            properties: HashMap<String, f32>,
            expected: HashMap<String, [f32; 16]>,
        }
        let data =
            std::fs::read(std::env::var_os("FACEIT_COPY_PROBE").context("FACEIT_COPY_PROBE")?)?;
        let probe: Probe = serde_json::from_slice(&data)?;
        assert!(matches!(
            (probe.bones.len(), probe.frames.len()),
            (13 | 106 | 153 | 199, 4) | (189 | 199, 53)
        ));
        let mut errors = std::collections::BTreeMap::<String, f32>::new();
        let mut worst = String::new();
        let bones = if let Ok(name) = std::env::var("FACEIT_APPLIED_MODEL") {
            let root = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?);
            let fitted = crate::face::rig_fit::PlacedRig::sample_applied(&root, &name)?;
            assert_eq!(fitted.len(), probe.bones.len());
            let reference: HashMap<_, _> = probe.bones.iter().map(|b| (&b.name, b)).collect();
            for b in &fitted {
                let r = reference.get(&b.name).context("缺少对应原版骨骼")?;
                assert_eq!(b.parent, r.parent);
                assert_eq!(
                    serde_json::to_value(&b.stack)?,
                    serde_json::to_value(&r.stack)?,
                    "{}",
                    b.name
                );
                if b.rest != r.rest || b.parent_rest != r.parent_rest {
                    eprintln!("applied rest differs: {}", b.name);
                }
            }
            fitted
        } else {
            probe.bones
        };
        let graph = PoseGraph::compile(bones)?;
        let mut peak = 0f32;
        let mut output = Vec::new();
        let mut position_peak = 0f32;
        for (index, frame) in probe.frames.into_iter().enumerate() {
            let result = graph.evaluate(&frame.basis, &frame.properties)?;
            output.push(
                result
                    .skin
                    .iter()
                    .map(Mat4::to_cols_array)
                    .collect::<Vec<_>>(),
            );
            for &id in &graph.order {
                let joint = &graph.joints[id];
                let pose = result.pose[id];
                let reference = frame.expected[&joint.name];
                position_peak = position_peak
                    .max((pose.w_axis - Mat4::from_cols_array(&reference).w_axis).length());
                for (x, y) in pose.to_cols_array().into_iter().zip(reference) {
                    let error = (x - y).abs();
                    ensure!(
                        error.is_finite(),
                        "{} {} 非有限矩阵",
                        frame.label,
                        joint.name
                    );
                    if error > peak {
                        peak = error;
                        worst = format!("{index} {} {}", frame.label, joint.name);
                        if let Some(Step::Stretch {
                            target,
                            tail: 0.,
                            length,
                            ..
                        }) = joint.stack.last()
                        {
                            let target_name = &graph.joints[*target].name;
                            let ref_pos = |name: &str| {
                                Mat4::from_cols_array(&frame.expected[name])
                                    .w_axis
                                    .truncate()
                            };
                            let head = pose.w_axis.truncate();
                            let end = result.pose[*target].w_axis.truncate();
                            let expected_span = ref_pos(target_name) - ref_pos(&joint.name);
                            let amplified =
                                ((end - head - expected_span) / *length).abs().max_element();
                            worst.push_str(&format!(" length={length} head_err={} target_err={} span_err/length={amplified}", head.distance(ref_pos(&joint.name)), end.distance(ref_pos(target_name))));
                        }
                    }
                    if error >= 1e-5 {
                        let entry = errors.entry(joint.name.clone()).or_default();
                        *entry = entry.max(error);
                    }
                }
            }
        }
        println!(
            "copy stack peak {peak} at {worst}, {} bones above tolerance",
            errors.len()
        );
        println!("head position peak {position_peak}");
        if std::env::var_os("FACEIT_DUMP_SKIN").is_some() {
            let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../../workspace/tests/faceit-p0")
                .canonicalize()?;
            let path = std::path::PathBuf::from(std::env::var_os("FACEIT_COPY_PROBE").unwrap())
                .canonicalize()?;
            ensure!(path.parent() == Some(base.as_path()));
            let file = std::fs::File::create_new(
                path.with_extension(format!("{}.skin.json", std::process::id())),
            )?;
            serde_json::to_writer(file, &output)?;
        }
        assert!(errors.is_empty(), "{errors:?}");
        Ok(())
    }
}
