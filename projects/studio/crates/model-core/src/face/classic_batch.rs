//! Bake one expression table across primitives without merging their vertex indices.
use super::{ClassicBinding, MouthPart, WeightRow, jaw_heat};
use crate::face::{
    constraint_pose::ControlFrame,
    morph_bake::{MorphSet, bake_with_palette},
};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub enum ClassicMesh<'a> {
    Head(&'a [Vec3], &'a [[u32; 3]]),
    Eyelashes(&'a [Vec3], &'a [[u32; 3]]),
    FacialHair(&'a [Vec3], &'a [[u32; 3]]),
    LeftEye(&'a [Vec3]),
    RightEye(&'a [Vec3]),
    SharedEyes(&'a [Vec3], &'a [bool]),
    Mouth(&'a MouthPart),
}

pub struct ClassicPart<'a> {
    pub node: usize,
    pub primitive: usize,
    pub mesh: ClassicMesh<'a>,
}

pub struct BakedPart {
    pub node: usize,
    pub primitive: usize,
    pub weights: Vec<Vec<WeightRow>>,
    pub morphs: MorphSet,
}

impl<'a> ClassicMesh<'a> {
    pub(super) fn positions(self) -> &'a [Vec3] {
        match self {
            Self::SharedEyes(v, _)
            | Self::Head(v, _)
            | Self::FacialHair(v, _)
            | Self::Eyelashes(v, _)
            | Self::LeftEye(v)
            | Self::RightEye(v) => v,
            Self::Mouth(part) => &part.positions,
        }
    }
}

fn validate(parts: &[ClassicPart<'_>]) -> Result<()> {
    ensure!(!parts.is_empty(), "缺少烘焙对象");
    let mut seen = HashSet::new();
    let mut heads = 0;
    let mut lashes = false;
    for part in parts {
        ensure!(
            seen.insert((part.node, part.primitive)),
            "重复图元 {} / {}",
            part.node,
            part.primitive
        );
        let points = part.mesh.positions();
        ensure!(
            !points.is_empty()
                && points.len() <= u32::MAX as usize
                && points.iter().all(|p| p.is_finite()),
            "图元顶点无效 {} / {}",
            part.node,
            part.primitive
        );
        heads += usize::from(matches!(part.mesh, ClassicMesh::Head(..)));
        lashes |= matches!(part.mesh, ClassicMesh::Eyelashes(..));
    }
    ensure!(
        heads <= 1 && (!lashes || heads == 1),
        "睫毛需要唯一的头壳转移源，多个头壳请先焊接"
    );
    Ok(())
}

impl ClassicBinding {
    /// All positions must already be in the shared Studio frame. No partial result
    /// escapes if binding or baking any primitive fails.
    pub fn bake_parts(
        &self,
        parts: &[ClassicPart<'_>],
        frames: &[ControlFrame],
        threshold: f32,
    ) -> Result<Vec<BakedPart>> {
        self.bake_secondary(parts, frames, threshold, false)
    }
    pub(crate) fn bake_secondary(
        &self,
        parts: &[ClassicPart<'_>],
        frames: &[ControlFrame],
        threshold: f32,
        transfer: bool,
    ) -> Result<Vec<BakedPart>> {
        validate(parts)?;
        ensure!(threshold.is_finite() && threshold >= 0., "烘焙阈值无效");
        let table = self.graph.pose_table(&self.palette, frames)?;
        let head = parts.iter().find_map(|part| match part.mesh {
            ClassicMesh::Head(v, t) => Some((v, t)),
            _ => None,
        });
        let mut source = None;
        let mut main = if let Some((v, t)) = head {
            let (rows, raw) =
                jaw_heat::prepare_head(v, t, &self.rig, &self.points, &self.modifier)?;
            if transfer {
                source = Some((v, raw));
            }
            Some(self.index_rows(rows)?)
        } else {
            None
        };
        let mut output = Vec::with_capacity(parts.len());
        for part in parts {
            let points = part.mesh.positions();
            let weights = match part.mesh {
                ClassicMesh::Head(..) => main.take().context("缺少头壳权重"),
                ClassicMesh::Eyelashes(v, t) | ClassicMesh::FacialHair(v, t) => {
                    ensure!(!transfer || source.is_some(), "权重传递缺少主体");
                    jaw_heat::bind_secondary(
                        &self.rig,
                        source.as_ref().map(|(v, w)| (*v, w)),
                        matches!(part.mesh, ClassicMesh::Eyelashes(..)),
                        v,
                        t,
                        &self.modifier,
                    )
                    .and_then(|r| self.index_rows(r))
                }
                ClassicMesh::LeftEye(_) => self.eyeball(true, points.len()),
                ClassicMesh::RightEye(_) => self.eyeball(false, points.len()),
                ClassicMesh::SharedEyes(_, sides) => {
                    ensure!(sides.len() == points.len(), "左右眼分组与网格不匹配");
                    let left = self.eyeball(true, 1)?;
                    let right = self.eyeball(false, 1)?;
                    Ok(sides
                        .iter()
                        .map(|&l| if l { left[0].clone() } else { right[0].clone() })
                        .collect())
                }
                ClassicMesh::Mouth(p) => self.mouth(p),
            }
            .with_context(|| format!("绑定失败 {} / {}", part.node, part.primitive))?;
            let morphs =
                bake_with_palette(points, &weights, &self.palette, &table, threshold, &[])?;
            output.push(BakedPart {
                node: part.node,
                primitive: part.primitive,
                weights,
                morphs,
            });
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_rejects_ambiguous_sources_and_duplicate_primitives() {
        let points = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let part = |node, mesh| ClassicPart {
            node,
            primitive: 0,
            mesh,
        };
        let head = ClassicMesh::Head(&points, &[[0, 1, 2]]);
        let lashes = ClassicMesh::Eyelashes(&points, &[[0, 1, 2]]);
        assert!(validate(&[part(1, lashes)]).is_err());
        assert!(validate(&[part(1, head), part(2, head)]).is_err());
        assert!(validate(&[part(1, head), part(1, lashes)]).is_err());
        assert!(validate(&[part(2, lashes), part(1, head)]).is_ok());
        assert!(validate(&[part(1, ClassicMesh::LeftEye(&[Vec3::NAN]))]).is_err());
    }
}
