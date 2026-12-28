//! Fixed classic constraint topology. Target distances are resolved per fitted rig.
use super::{FaceItAssets, LocatorInputs, PlacedRig};
use crate::face::constraint_pose::{BoneInput, Constraint, PoseGraph};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use serde::Deserialize;
use std::collections::HashMap;

pub struct ClassicConstraints {
    stacks: HashMap<String, Vec<Constraint>>,
    properties: HashMap<String, f32>,
}

// mathutils.Vector.length squares float components, then accumulates in double.
fn lid_distance(delta: Vec3) -> f64 {
    (delta * delta).as_dvec3().element_sum().sqrt()
}

#[test]
fn lid_distance_matches_mathutils() {
    let delta = Vec3::new(0.00231, 0.00431, 0.00579);
    assert_eq!(lid_distance(delta), 0.0075786740141170076);
}

impl ClassicConstraints {
    pub fn embedded(assets: &FaceItAssets) -> Result<Self> {
        Self::parse(
            include_bytes!("../../../../../../assets/faceit/classic_constraints.json"),
            assets,
        )
    }

    pub fn parse(bytes: &[u8], assets: &FaceItAssets) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct File {
            source: String,
            properties: HashMap<String, f32>,
            stacks: HashMap<String, Vec<serde_json::Value>>,
        }
        let data: File = serde_json::from_slice(bytes).context("经典约束模板解析失败")?;
        ensure!(
            !data.source.is_empty()
                && data.stacks.len() == assets.bones.len()
                && assets
                    .bones
                    .iter()
                    .all(|b| data.stacks.contains_key(&b.name)),
            "约束模板与骨架不匹配"
        );
        let mut stacks = HashMap::new();
        for (name, rows) in data.stacks {
            let mut stack = Vec::new();
            for mut row in rows {
                if row["kind"] == "STRETCH_TO" {
                    ensure!(row.get("length").is_none(), "模板不能含拟合长度 {name}");
                    // Unit value only for graph validation. Calibration measures the
                    // actual neutral target in dependency order before using it.
                    row["length"] = 1.into();
                }
                let entry: Constraint =
                    serde_json::from_value(row).with_context(|| format!("约束格式错误 {name}"))?;
                stack.push(entry);
            }
            stacks.insert(name, stack);
        }
        Ok(Self {
            stacks,
            properties: data.properties,
        })
    }

    pub fn properties(&self) -> &HashMap<String, f32> {
        &self.properties
    }

    pub fn fit(
        &self,
        assets: &FaceItAssets,
        points: &[Vec3],
        locators: &LocatorInputs,
    ) -> Result<(PlacedRig, Vec<BoneInput>)> {
        let (rig, axes) = super::classic_placement::classic_edit_axes(assets, points, locators)?;
        let stacks = self.fitted_stacks(&rig)?;
        let mut graph = rig.classic_rest_graph(&axes, assets, stacks)?;
        self.calibrate(&mut graph)?;
        Ok((rig, graph))
    }

    fn fitted_stacks(&self, rig: &PlacedRig) -> Result<HashMap<String, Vec<Constraint>>> {
        let active = rig.bones.iter().filter(|b| !b.removed);
        active
            .map(|b| {
                Ok((
                    b.name.clone(),
                    self.stacks.get(&b.name).context("模板缺少约束栈")?.clone(),
                ))
            })
            .collect()
    }

    fn calibrate(&self, graph: &mut [BoneInput]) -> Result<()> {
        // Blender pose_tail uses the finalized parent-space bone length. A world-space
        // distance between edit endpoints rounds differently for short target bones.
        let lengths: HashMap<_, _> = graph
            .iter()
            .map(|b| Ok((b.name.clone(), b.length.context("缺少静止骨长度")?)))
            .collect::<Result<_>>()?;
        for b in graph.iter_mut() {
            for c in &mut b.stack {
                match c {
                    Constraint::WorldLocation { target, tail }
                    | Constraint::DampedTrack { target, tail }
                    | Constraint::StretchTo { target, tail, .. } => {
                        ensure!(*tail == 0. || *tail == 1., "目标必须为骨头或骨尾 {target}");
                        *tail *= lengths
                            .get(target.as_str())
                            .with_context(|| format!("目标骨缺失 {target}"))?;
                    }
                    _ => {}
                }
            }
        }
        let lengths = PoseGraph::compile(graph.to_vec())?.neutral_lengths(&self.properties)?;
        for b in graph {
            for c in &mut b.stack {
                if let Constraint::StretchTo { length, .. } = c {
                    *length = *lengths.get(&b.name).context("缺少拉伸标定值")?;
                }
            }
        }
        Ok(())
    }

    /// Freeze the neutral pose into the armature, then recalibrate for animation.
    pub fn fit_applied(
        &self,
        assets: &FaceItAssets,
        points: &[Vec3],
        locators: &LocatorInputs,
    ) -> Result<(PlacedRig, Vec<BoneInput>)> {
        let (mut rig, graph) = self.fit(assets, points, locators)?;
        #[cfg(test)]
        let initial: Vec<_> = graph.iter().map(|b| (b.name.clone(), b.rest)).collect();
        #[cfg(test)]
        if std::env::var_os("MBS_AUDIT_BIND").is_some() {
            let path = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?)
                .join("scratch")
                .join(format!(
                    "{}.lid-stages.json",
                    std::env::var("FACEIT_ATTACHMENT_MODEL")?
                ));
            if path.exists() {
                let stages: HashMap<String, [[f32; 16]; 4]> =
                    serde_json::from_slice(&std::fs::read(path)?)?;
                for count in 0..=3 {
                    let mut probe = graph.clone();
                    for b in &mut probe {
                        if stages.contains_key(&b.name) {
                            b.stack.truncate(count);
                        }
                    }
                    let (_, matrices) = rig.classic_neutral(probe, self.properties())?;
                    let bad: Vec<_> = initial
                        .iter()
                        .zip(&matrices)
                        .filter_map(|((name, _), m)| {
                            let expected = stages.get(name)?[count];
                            (expected != m.to_cols_array()).then_some(name)
                        })
                        .collect();
                    eprintln!("STAGE {count} {} {bad:?}", bad.len());
                }
            }
        }
        let (segments, pose) = rig.classic_neutral(graph, self.properties())?;
        #[cfg(test)]
        if std::env::var_os("MBS_AUDIT_BIND").is_some() {
            let path = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?)
                .join("scratch")
                .join(format!(
                    "{}.lid-pose.json",
                    std::env::var("FACEIT_ATTACHMENT_MODEL")?
                ));
            if path.exists() {
                type Sample = ([f32; 16], [f32; 16], [f32; 3], [f32; 3]);
                let reference: HashMap<String, Sample> =
                    serde_json::from_slice(&std::fs::read(path)?)?;
                for ((name, rest), m) in initial.iter().zip(&pose) {
                    if let Some((r, p, h, t)) = reference.get(name) {
                        let flags = [
                            rest != r,
                            m.to_cols_array() != *p,
                            segments[name][0] != *h,
                            segments[name][1] != *t,
                        ];
                        if flags.contains(&true) {
                            eprintln!(
                                "PRE {name} {flags:?} dy={:?}",
                                m.y_axis - glam::Mat4::from_cols_array(p).y_axis
                            );
                        }
                    }
                }
            }
        }
        for b in rig.bones.iter_mut().filter(|b| !b.removed) {
            [b.head, b.tail] = *segments.get(&b.name).context("缺少中性骨段")?;
        }
        let mut graph = rig.applied_rest_graph(&pose, self.fitted_stacks(&rig)?)?;
        self.calibrate(&mut graph)?;
        self.lid_follow(&mut graph)?;
        Ok((rig, graph))
    }

    fn lid_follow(&self, bones: &mut [BoneInput]) -> Result<()> {
        let neutral = bones
            .iter()
            .map(|b| (b.name.clone(), glam::Mat4::IDENTITY.to_cols_array()))
            .collect();
        let pose = PoseGraph::compile(bones.to_vec())?
            .evaluate(&neutral, &self.properties)?
            .pose;
        let ids: HashMap<_, _> = bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.name.clone(), i))
            .collect();
        for side in ["L", "R"] {
            let pair = |i: usize| -> Result<_> {
                let top = *ids
                    .get(&format!("lid.T.{side}.{i:03}"))
                    .context("缺少上睑控制骨")?;
                let bottom = *ids
                    .get(&format!("lid.B.{side}.{:03}", 4 - i))
                    .context("缺少下睑控制骨")?;
                let delta = (pose[top].w_axis - pose[bottom].w_axis).truncate();
                Ok(([top, bottom], lid_distance(delta)))
            };
            let (mid, gap) = pair(2)?;
            ensure!(gap > 0. && gap.is_finite(), "眼睑中段间距退化 {side}");
            for i in [1, 3] {
                let (ends, d) = pair(i)?;
                let factor = (d / gap).clamp(0., 1.) as f32;
                for (end, center) in ends.into_iter().zip(mid) {
                    let name = bones[center].name.clone();
                    let influence = bones[end]
                        .stack
                        .iter_mut()
                        .find_map(|c| match c {
                            Constraint::LocalOffset {
                                target, influence, ..
                            } if target == &name => Some(influence),
                            _ => None,
                        })
                        .context("缺少眼睑跟随约束")?;
                    *influence = factor;
                }
            }
        }
        Ok(())
    }
}
