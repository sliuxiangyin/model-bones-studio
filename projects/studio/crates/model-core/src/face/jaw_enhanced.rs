//! Isolated ARKit jawOpen pass. Never mutate the fitted Classic graph or its other frames.
use super::{BakedPart, ClassicBinding, ClassicMesh, ClassicPart, PoseGraph};
use crate::face::{
    constraint_pose::{Constraint, ControlFrame},
    morph_bake::bake_with_palette,
};
use crate::loader::MouthKind;
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec3};

const MASTER: &str = "jaw_master";
impl ClassicBinding {
    pub(crate) fn jaw_points(&self) -> &[Vec3] {
        &self.points
    }
    fn jaw_graph(&self) -> Result<PoseGraph> {
        let mut bones = self.bones.clone();
        let mid = bones
            .iter_mut()
            .find(|b| b.name == "MCH-jaw_master.001")
            .context("缺少下颌中间骨")?;
        for c in &mut mid.stack {
            if let Constraint::CopyTransforms {
                target, influence, ..
            } = c
                && target == MASTER
            {
                ensure!((*influence - 0.75).abs() < 1e-5, "下颌中间骨原始约束已改变");
                *influence = 0.90;
                return PoseGraph::compile(bones);
            }
        }
        anyhow::bail!("缺少下颌复制变换约束")
    }
    fn jaw_slide(
        &self,
        frame: &ControlFrame,
        parts: &[ClassicPart<'_>],
        baked: &[BakedPart],
    ) -> Result<f32> {
        let table = self
            .graph
            .pose_table(&self.palette, std::slice::from_ref(frame))?;
        let mut rest = [f32::INFINITY; 2];
        let mut open = rest;
        for (p, b) in parts.iter().zip(baked) {
            let ClassicMesh::Mouth(m) = p.mesh else {
                continue;
            };
            let side = match m.kind {
                MouthKind::TeethUpper => 0,
                MouthKind::TeethLower => 1,
                _ => continue,
            };
            let shape =
                bake_with_palette(&m.positions, &b.weights, &self.palette, &table, 0., &[])?;
            let mut y: Vec<_> = m.positions.iter().map(|v| v.y).collect();
            for a in &y {
                rest[side] = rest[side].min(*a);
            }
            for d in &shape.shapes[0].deltas {
                y[d.vertex as usize] += d.delta[1];
            }
            for a in y {
                open[side] = open[side].min(a);
            }
        }
        if rest.iter().any(|v| !v.is_finite()) {
            return Ok(0.);
        }
        Ok(((open[1] - open[0]) - (rest[1] - rest[0])).max(0.) * 0.5)
    }
    pub(crate) fn enhance_jaw(
        &self,
        frames: &mut [ControlFrame],
        parts: &[ClassicPart<'_>],
        baked: &mut [BakedPart],
    ) -> Result<()> {
        let frame = frames
            .iter_mut()
            .find(|f| f.label == "jawOpen")
            .context("缺少 ARKit jawOpen")?;
        let basis = Mat4::from_cols_array(frame.basis.get(MASTER).context("缺少下颌控制帧")?);
        let (scale, rot, loc) = basis.to_scale_rotation_translation();
        let axis = rot.to_axis_angle().0;
        let mut local = Mat4::from_scale_rotation_translation(
            scale,
            Quat::from_axis_angle(axis, 20f32.to_radians()),
            loc,
        );
        frame.basis.insert(MASTER.into(), local.to_cols_array());
        let slide = self.jaw_slide(frame, parts, baked)?;
        // Convert the world-space forward slide to the animated bone's basis.
        let pose = self.graph.evaluate(&frame.basis, &frame.properties)?;
        let id = self
            .bones
            .iter()
            .position(|b| b.name == MASTER)
            .context("缺少下颌主骨")?;
        let translation = (local * pose.pose[id].inverse()).transform_vector3(-Vec3::Y * slide);
        local.w_axis += translation.extend(0.);
        frame.basis.insert(MASTER.into(), local.to_cols_array());
        for name in ["lip.B", "lip.B.L.001", "lip.B.R.001"] {
            if let Some(v) = frame.basis.get_mut(name) {
                v[12..15].fill(0.);
            }
        }
        let table = self
            .jaw_graph()?
            .pose_table(&self.palette, std::slice::from_ref(frame))?;
        for (p, b) in parts.iter().zip(baked) {
            let mut result = bake_with_palette(
                p.mesh.positions(),
                &b.weights,
                &self.palette,
                &table,
                0.,
                &[],
            )?;
            let target = b
                .morphs
                .shapes
                .iter_mut()
                .find(|s| s.name == "jawOpen")
                .context("缺少张嘴形态键")?;
            *target = result.shapes.pop().context("张嘴烘焙失败")?;
        }
        Ok(())
    }
}
