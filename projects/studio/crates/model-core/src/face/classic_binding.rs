//! One fitted classic rig, shared by all meshes in the Studio coordinate frame.
use super::{BindSegments, WeightRow, bind_oral};
use crate::face::{
    constraint_pose::{BoneInput, PoseGraph},
    jaw_heat::{self, BindModifier},
    rig_fit::{ClassicConstraints, FaceItAssets, LocatorInputs, PlacedRig},
};
use crate::loader::MouthPart;
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use std::collections::HashMap;

#[path = "classic_batch.rs"]
mod batch;
#[path = "jaw_enhanced.rs"]
mod jaw_enhanced;
pub use batch::{BakedPart, ClassicMesh, ClassicPart};

pub struct ClassicBinding {
    rig: PlacedRig,
    bones: Vec<BoneInput>,
    points: Vec<Vec3>,
    segments: BindSegments,
    modifier: BindModifier,
    palette: Vec<String>,
    graph: PoseGraph,
}

impl ClassicBinding {
    pub fn fit(
        assets: &FaceItAssets,
        template: &ClassicConstraints,
        points: &[Vec3],
        locators: &LocatorInputs,
    ) -> Result<Self> {
        let (rig, bones) = template.fit_applied(assets, points, locators)?;
        let graph = PoseGraph::compile(bones.clone())?;
        let modifier = graph.classic_bind_modifier(template.properties())?;
        let segments: BindSegments = rig
            .bones
            .iter()
            .filter(|b| b.deform && !b.removed)
            .map(|b| (b.name.clone(), [b.head, b.tail]))
            .collect();
        let palette: Vec<_> = segments.keys().cloned().collect();
        ensure!(
            !palette.is_empty() && palette.iter().all(|k| modifier.channels.contains_key(k)),
            "缺少变形骨通道"
        );
        Ok(Self {
            rig,
            bones,
            points: points.to_vec(),
            segments,
            modifier,
            palette,
            graph,
        })
    }

    pub fn palette(&self) -> &[String] {
        &self.palette
    }
    pub fn graph(&self) -> &PoseGraph {
        &self.graph
    }

    pub fn head(&self, positions: &[Vec3], triangles: &[[u32; 3]]) -> Result<Vec<Vec<WeightRow>>> {
        let rows = jaw_heat::bind_classic_head(
            positions,
            triangles,
            &self.rig,
            &self.points,
            &self.modifier,
        )?;
        self.index_rows(rows)
    }

    pub(super) fn index_rows(&self, rows: jaw_heat::Weights) -> Result<Vec<Vec<WeightRow>>> {
        let indices: HashMap<_, _> = self
            .palette
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        rows.into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|(name, weight)| {
                        Ok(WeightRow {
                            bone: *indices.get(name.as_str()).context("头壳权重引用未知骨")?,
                            weight: weight as f32,
                        })
                    })
                    .collect()
            })
            .collect()
    }

    pub fn mouth(&self, part: &MouthPart) -> Result<Vec<Vec<WeightRow>>> {
        bind_oral(
            part,
            &self.bones,
            &self.palette,
            &self.segments,
            Some(&self.modifier),
        )
    }

    /// Independent eyeballs are rigid. Side follows the character, not the viewer.
    pub fn eyeball(&self, left: bool, vertex_count: usize) -> Result<Vec<Vec<WeightRow>>> {
        ensure!(vertex_count > 0, "眼球部件为空");
        let name = if left { "DEF_eye.L" } else { "DEF_eye.R" };
        let bone = self
            .palette
            .iter()
            .position(|n| n == name)
            .with_context(|| format!("缺少眼球变形骨 {name}"))?;
        Ok(vec![vec![WeightRow { bone, weight: 1. }]; vertex_count])
    }
}
