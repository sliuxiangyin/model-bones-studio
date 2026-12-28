//! Feed evaluated control frames into the shared, full-palette morph baker.
use super::PoseGraph;
use super::armature_inverse;
use crate::face::pose_bake::{ExpressionPose, PoseTable, mat4_to_delta};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
pub struct ControlFrame {
    pub label: String,
    pub frame: u32,
    pub basis: HashMap<String, [f32; 16]>,
    pub properties: HashMap<String, f32>,
}

impl PoseGraph {
    /// In Studio space only the duplicate mesh goes through the global resize
    /// round trip. Blender applies the resize as a delta from unit scale.
    pub fn classic_bind_modifier(
        &self,
        properties: &HashMap<String, f32>,
    ) -> Result<crate::face::jaw_heat::BindModifier> {
        let scale = 100.0_f32;
        let restored = scale * (1. + (scale.recip() - 1.));
        let source = glam::Mat4::from_scale(glam::Vec3::splat(restored));
        // FaceIt sets ARM_RESTPOS throughout Smart Bind. Pose constraints and
        // animated properties are inactive until after the transfer.
        let _ = properties;
        let mut channels = std::collections::BTreeMap::new();
        for joint in &self.joints {
            let inverse = armature_inverse::rest_inverse(joint.rest)
                .with_context(|| format!("静止矩阵不可逆 {}", joint.name))?;
            let m = super::armature_product(joint.rest, inverse);
            anyhow::ensure!(m.is_finite(), "静止变形矩阵无效 {}", joint.name);
            channels.insert(joint.name.clone(), m);
        }
        #[cfg(test)]
        if std::env::var_os("MBS_AUDIT_BIND").is_some() {
            let path = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?)
                .join("scratch")
                .join(format!(
                    "{}.lid.json",
                    std::env::var("FACEIT_ATTACHMENT_MODEL")?
                ));
            if path.exists() {
                let data: std::collections::BTreeMap<String, [[f32; 16]; 2]> =
                    serde_json::from_slice(&std::fs::read(path)?)?;
                let mut mismatches = [0; 3];
                for (name, [rest, channel]) in &data {
                    let rest = glam::Mat4::from_cols_array(rest);
                    let expected = glam::Mat4::from_cols_array(channel);
                    let actual = self
                        .joints
                        .iter()
                        .find(|j| j.name == *name)
                        .context("missing lid joint")?
                        .rest;
                    let replay = super::armature_product(
                        rest,
                        armature_inverse::rest_inverse(rest).context("invalid lid rest")?,
                    );
                    if rest != actual {
                        eprintln!("LID DELTA {name} {:?}", (actual - rest).to_cols_array());
                    }
                    mismatches[0] += usize::from(rest != actual);
                    mismatches[1] += usize::from(replay != expected);
                    mismatches[2] += usize::from(channels[name] != expected);
                }
                eprintln!(
                    "LID REST n={} differences [rest, replay, independent]={mismatches:?}",
                    data.len()
                );
            }
        }
        #[cfg(test)]
        if std::env::var_os("MBS_ORAL_STAGES_ONLY").is_some() {
            let prefix = std::env::var("FACEIT_STAGE_PREFIX")?;
            let reference: std::collections::BTreeMap<String, [f32; 16]> =
                serde_json::from_slice(&std::fs::read(format!("{prefix}-rest.json"))?)?;
            let fixture = crate::face::jaw_heat::BindModifier::fixture()?;
            for (key, cols) in reference {
                let rest = glam::Mat4::from_cols_array(&cols);
                let inv = armature_inverse::rest_inverse(rest).context("invalid reference rest")?;
                let replay = super::armature_product(rest, inv);
                let actual = self
                    .joints
                    .iter()
                    .find(|j| j.name == key)
                    .context("missing joint")?;
                eprintln!(
                    "REST {key} replay_exact={} delta={:?}",
                    replay == fixture.channels[&key],
                    (actual.rest - rest).to_cols_array()
                );
            }
        }
        Ok(crate::face::jaw_heat::BindModifier {
            source_world: source,
            target_world: glam::Mat4::IDENTITY,
            armature_world: glam::Mat4::IDENTITY,
            channels,
        })
    }

    /// Evaluate the neutral Armature modifier after pose-as-rest. Mesh and rig
    /// transforms are supplied by the caller, independently of animation frames.
    pub fn bind_modifier(
        &self,
        properties: &HashMap<String, f32>,
        source_world: glam::Mat4,
        target_world: glam::Mat4,
        armature_world: glam::Mat4,
    ) -> Result<crate::face::jaw_heat::BindModifier> {
        let basis = self
            .joints
            .iter()
            .map(|b| (b.name.clone(), glam::Mat4::IDENTITY.to_cols_array()))
            .collect();
        let neutral = self.evaluate(&basis, properties)?;
        let channels = self
            .joints
            .iter()
            .zip(neutral.skin)
            .map(|(b, m)| (b.name.clone(), m))
            .collect();
        Ok(crate::face::jaw_heat::BindModifier {
            source_world,
            target_world,
            armature_world,
            channels,
        })
    }

    /// The palette is supplied by the binding. Never truncate it to the body joint slots.
    pub fn pose_table(&self, palette: &[String], frames: &[ControlFrame]) -> Result<PoseTable> {
        ensure!(
            !frames.is_empty() && !palette.is_empty(),
            "缺少动作帧或变形骨"
        );
        let ids: HashMap<_, _> = self
            .joints
            .iter()
            .enumerate()
            .map(|(i, j)| (j.name.as_str(), i))
            .collect();
        let mut seen = HashSet::new();
        let mut indices = Vec::with_capacity(palette.len());
        for name in palette {
            ensure!(seen.insert(name), "重复的变形骨 {name}");
            indices.push(
                *ids.get(name.as_str())
                    .with_context(|| format!("绑定引用未知骨 {name}"))?,
            );
        }
        let mut expressions = Vec::with_capacity(frames.len());
        let mut labels = HashSet::new();
        for frame in frames {
            ensure!(
                !frame.label.trim().is_empty() && labels.insert(&frame.label),
                "表情名称为空或重复"
            );
            let result = self
                .evaluate(&frame.basis, &frame.properties)
                .with_context(|| format!("求值失败 {} 帧 {}", frame.label, frame.frame))?;
            let bones = palette
                .iter()
                .zip(&indices)
                .map(|(name, &i)| (name.clone(), mat4_to_delta(result.skin[i])))
                .collect();
            expressions.push(ExpressionPose {
                name: frame.label.clone(),
                frame: frame.frame,
                procedural: None,
                subtract: None,
                bones,
            });
        }
        Ok(PoseTable {
            expressions,
            deform_bones: palette.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::BoneInput;
    use super::*;
    use crate::face::morph_bake::{WeightRow, bake_with_palette};
    use glam::{Mat4, Vec3};
    #[test]
    #[ignore = "requires Blender rest matrices and tongue channels"]
    fn reference_rest_channels() -> Result<()> {
        #[derive(Deserialize)]
        struct Sample {
            bones: Vec<super::super::BoneInput>,
        }
        let path = std::env::var("FACEIT_BAKE_SAMPLE")?;
        let sample: Sample = serde_json::from_slice(&std::fs::read(path)?)?;
        let graph = PoseGraph::compile(sample.bones)?;
        let actual = graph.classic_bind_modifier(&HashMap::new())?;
        let expected = crate::face::jaw_heat::BindModifier::fixture()?;
        ensure!(expected.channels.len() == 3, "舌骨参考通道不完整");
        let mut exact = true;
        for (name, target) in expected.channels {
            let value = actual.channels.get(&name).context("缺少舌骨通道")?;
            let peak = (*value - target)
                .to_cols_array()
                .into_iter()
                .map(f32::abs)
                .fold(0., f32::max);
            eprintln!(
                "{name} rest channel peak {peak:e} translation {:?} expected {:?}",
                value.w_axis, target.w_axis
            );
            exact &= peak == 0.;
        }
        ensure!(exact, "参考静止矩阵未复现原版通道");
        Ok(())
    }

    #[test]
    fn palette_order_is_independent_of_graph_order() -> Result<()> {
        let rest = Mat4::IDENTITY.to_cols_array();
        let graph = PoseGraph::compile(
            ["a", "b"]
                .map(|name| BoneInput {
                    name: name.into(),
                    parent: None,
                    parent_rest: None,
                    length: None,
                    rest,
                    stack: vec![],
                })
                .into(),
        )?;
        let frames = [ControlFrame {
            label: "move".into(),
            frame: 10,
            basis: [
                ("a".into(), rest),
                ("b".into(), Mat4::from_translation(Vec3::Y).to_cols_array()),
            ]
            .into(),
            properties: HashMap::new(),
        }];
        let table = graph.pose_table(&["b".into(), "a".into()], &frames)?;
        assert_eq!(table.expressions[0].bones["b"].loc, [0., 1., 0.]);
        assert!(graph.pose_table(&["missing".into()], &frames).is_err());
        assert!(
            graph
                .pose_table(&["a".into(), "a".into()], &frames)
                .is_err()
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires isolated fitted rig and skin samples"]
    fn fitted_morph_bake() -> Result<()> {
        #[derive(Deserialize)]
        struct Fixture {
            bones: Vec<BoneInput>,
            frames: Vec<ControlFrame>,
            palette: Vec<String>,
            positions: Vec<[f32; 3]>,
            weights: Vec<Vec<WeightRow>>,
        }
        let path = std::path::PathBuf::from(
            std::env::var_os("FACEIT_BAKE_SAMPLE").context("FACEIT_BAKE_SAMPLE")?,
        );
        let data: Fixture = serde_json::from_slice(&std::fs::read(&path)?)?;
        let mut matrix_peak = 0f32;
        let bones = if let Ok(name) = std::env::var("FACEIT_APPLIED_MODEL") {
            let native = crate::face::rig_fit::PlacedRig::sample_applied(
                path.parent().context("缺少快照路径")?,
                &name,
            )?;
            assert_eq!(native.len(), data.bones.len());
            for local in [false, true] {
                let mut errors = Vec::new();
                for b in &native {
                    let r = data
                        .bones
                        .iter()
                        .find(|x| x.name == b.name)
                        .context("缺少原版骨")?;
                    assert_eq!(b.parent, r.parent);
                    let (a, e) = if local {
                        assert_eq!(b.parent_rest.is_some(), r.parent_rest.is_some());
                        let Some(m) = b.parent_rest else { continue };
                        (m, r.parent_rest.unwrap())
                    } else {
                        (b.rest, r.rest)
                    };
                    errors.push((
                        a.iter()
                            .zip(e)
                            .map(|(x, y)| (x - y).abs())
                            .fold(0f32, f32::max),
                        &b.name,
                    ));
                }
                errors.sort_by(|a, b| b.0.total_cmp(&a.0));
                println!(
                    "{name} applied local={local} outside {} {:?}",
                    errors.iter().filter(|e| e.0 >= 1e-5).count(),
                    &errors[..4]
                );
                if !local {
                    let by_name: HashMap<_, _> = native.iter().map(|b| (&b.name, b)).collect();
                    let positions = data
                        .bones
                        .iter()
                        .map(|b| {
                            let native = Mat4::from_cols_array(&by_name[&b.name].rest);
                            native
                                .w_axis
                                .distance(Mat4::from_cols_array(&b.rest).w_axis)
                        })
                        .fold(0f32, f32::max);
                    println!("applied head peak {positions}");
                }
                matrix_peak = matrix_peak.max(errors[0].0);
            }
            native
        } else {
            data.bones
        };
        let graph = PoseGraph::compile(bones)?;
        let frames = if let Some(action) = std::env::var_os("FACEIT_CLASSIC_ACTION") {
            let file =
                crate::face::expression_file::ExpressionFile::parse(&std::fs::read(action)?)?;
            let frames = graph.classic_local_peaks(&file)?;
            assert_eq!(frames.len(), data.frames.len());
            let mut worst = (0f32, "", "");
            for (actual, expected) in frames.iter().zip(&data.frames) {
                assert_eq!(
                    (&actual.label, actual.frame),
                    (&expected.label, expected.frame)
                );
                assert_eq!(actual.properties, expected.properties);
                assert_eq!(actual.basis.len(), expected.basis.len());
                for (name, m) in &expected.basis {
                    for (a, b) in actual.basis[name].iter().zip(m) {
                        ensure!(a.is_finite() && b.is_finite());
                        if (a - b).abs() > worst.0 {
                            worst = ((a - b).abs(), &expected.label, name);
                        }
                    }
                }
            }
            println!("local basis peak {worst:?}");
            ensure!(worst.0 < 1e-5, "局部输入超差 {worst:?}");
            frames
        } else {
            data.frames
        };
        let table = graph.pose_table(&data.palette, &frames)?;
        let positions: Vec<_> = data.positions.into_iter().map(Vec3::from_array).collect();
        let baked = bake_with_palette(&positions, &data.weights, &data.palette, &table, 0., &[])?;
        assert_eq!(baked.shapes.len(), 53);
        let truth = std::fs::read(path.with_extension("f32"))?;
        let stride = positions.len() * 12;
        ensure!(stride > 0 && truth.len() == stride * baked.shapes.len());
        let mut peak = 0f32;
        let mut worst = (0, 0);
        for (frame, (shape, bytes)) in baked
            .shapes
            .iter()
            .zip(truth.chunks_exact(stride))
            .enumerate()
        {
            let mut actual = positions.clone();
            for delta in &shape.deltas {
                actual[delta.vertex as usize] += Vec3::from_array(delta.delta);
            }
            for (vertex, (p, v)) in actual.iter().zip(bytes.chunks_exact(12)).enumerate() {
                let reference = Vec3::from_array(std::array::from_fn(|i| {
                    f32::from_le_bytes(v[4 * i..4 * i + 4].try_into().unwrap())
                }));
                ensure!(p.is_finite() && reference.is_finite());
                let distance = p.distance(reference);
                if distance > peak {
                    peak = distance;
                    worst = (frame, vertex);
                }
            }
        }
        println!(
            "{} vertex-frames peak {peak} at {} vertex {}",
            positions.len() * 53,
            frames[worst.0].label,
            worst.1
        );
        ensure!(peak < 1e-5, "顶点偏差 {peak}");
        ensure!(matrix_peak < 1e-5, "应用后静止矩阵超差 {matrix_peak}");
        Ok(())
    }
}
