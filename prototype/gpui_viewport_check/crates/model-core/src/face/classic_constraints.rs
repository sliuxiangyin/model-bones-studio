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

impl ClassicConstraints {
    pub fn embedded(assets: &FaceItAssets) -> Result<Self> {
        Self::parse(include_bytes!("../../../../../../assets/faceit/classic_constraints.json"), assets)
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
        let lengths: HashMap<_, _> = active
            .clone()
            .map(|b| {
                (
                    b.name.as_str(),
                    Vec3::from(b.head).distance(Vec3::from(b.tail)),
                )
            })
            .collect();
        let mut stacks = HashMap::new();
        for b in active {
            let mut stack = self.stacks.get(&b.name).context("模板缺少约束栈")?.clone();
            for c in &mut stack {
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
            stacks.insert(b.name.clone(), stack);
        }
        Ok(stacks)
    }

    fn calibrate(&self, graph: &mut [BoneInput]) -> Result<()> {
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
        let (segments, pose) = rig.classic_neutral(graph, self.properties())?;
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
                Ok((
                    [top, bottom],
                    pose[top].w_axis.distance(pose[bottom].w_axis),
                ))
            };
            let (mid, gap) = pair(2)?;
            ensure!(gap > 0. && gap.is_finite(), "眼睑中段间距退化 {side}");
            for i in [1, 3] {
                let (ends, d) = pair(i)?;
                let factor = (d / gap).clamp(0., 1.);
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
