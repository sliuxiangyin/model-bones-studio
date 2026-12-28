//! Rest-template transfer. Convert the official NPZ with tools/convert_smplx.py first.
//! Local face and hand refinements remain the loader's responsibility.
mod surface;
#[cfg(test)]
mod tests;

use crate::config::BoneName::{self, *};
use crate::skeleton::DraftSkeleton;
use crate::skinning::{BodyMesh, Influence, SkinWeights};
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec3};
use std::path::Path;

// Official SMPL-X LBS order. SHA eyes are controls, so their mass goes to Head.
const MAP: [BoneName; 55] = [
    Pelvis, ThighL, ThighR, Spine01, ShinL, ShinR, Spine02, FootL, FootR, Chest, ToeL, ToeR, Neck,
    ClavicleL, ClavicleR, Head, UpperArmL, UpperArmR, ForearmL, ForearmR, HandL, HandR, Jaw, Head,
    Head, Index01L, Index02L, Index03L, Middle01L, Middle02L, Middle03L, Pinky01L, Pinky02L,
    Pinky03L, Ring01L, Ring02L, Ring03L, Thumb01L, Thumb02L, Thumb03L, Index01R, Index02R,
    Index03R, Middle01R, Middle02R, Middle03R, Pinky01R, Pinky02R, Pinky03R, Ring01R, Ring02R,
    Ring03R, Thumb01R, Thumb02R, Thumb03R,
];

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    format: String,
    vertices: Vec<[f32; 3]>,
    faces: Vec<[usize; 3]>,
    joints: Vec<[f32; 3]>,
    weights: Vec<Vec<f32>>,
}

impl Template {
    fn validate(&self) -> Result<()> {
        ensure!(self.format == "smplx-rest-v1", "expected smplx-rest-v1");
        ensure!(
            self.vertices.len() == 10475
                && self.faces.len() == 20908
                && self.joints.len() == MAP.len()
                && self.weights.len() == self.vertices.len(),
            "expected 10475 SMPL-X vertices and weight rows, 20908 faces, 55 joints"
        );
        ensure!(
            self.vertices
                .iter()
                .chain(&self.joints)
                .flatten()
                .all(|x| x.is_finite()),
            "non-finite SMPL-X coordinates"
        );
        ensure!(
            self.joints[1][0] > self.joints[2][0] && self.joints[15][1] > self.joints[0][1],
            "expected SMPL-X +X left, +Y up"
        );
        for (i, &[a, b, c]) in self.faces.iter().enumerate() {
            ensure!(
                a.max(b).max(c) < self.vertices.len() && a != b && a != c && b != c,
                "invalid SMPL-X face {i}"
            );
        }
        for (i, row) in self.weights.iter().enumerate() {
            ensure!(
                row.len() == MAP.len()
                    && row.iter().all(|w| w.is_finite() && *w >= 0.)
                    && (row.iter().sum::<f32>() - 1.).abs() <= 0.0002,
                "invalid SMPL-X weights at vertex {i}"
            );
        }
        Ok(())
    }
}

pub(super) fn transfer(
    template: &Path,
    mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
) -> Result<SkinWeights> {
    let bytes = std::fs::read(template)
        .with_context(|| format!("read SMPL-X template {}", template.display()))?;
    let source: Template = serde_json::from_slice(&bytes).with_context(|| {
        format!(
            "expected SMPL-X JSON at {} (convert NPZ with tools/convert_smplx.py)",
            template.display()
        )
    })?;
    source
        .validate()
        .and_then(|_| solve(&source, mesh, skeleton))
        .with_context(|| format!("SMPL-X transfer from {}", template.display()))
}

fn sha([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, -z, y)
}

struct Segment {
    source: Vec3,
    target: Vec3,
    axis: Vec3,
    rotation: Quat,
    stretch: f32,
    radial: f32,
    bone: u16,
}

impl Segment {
    fn apply(&self, p: Vec3) -> Vec3 {
        let v = p - self.source;
        self.target
            + self.rotation
                * (v * self.radial + self.axis * (v.dot(self.axis) * (self.stretch - self.radial)))
    }
}

// SMPL-X joint i is the pivot of the outgoing segment. Terminal segments
// inherit their parent's orientation, with a new pivot if present in SHA.
fn segments(
    source: &Template,
    skeleton: &DraftSkeleton,
    palette: &[String],
) -> Result<Vec<Segment>> {
    let joints: Vec<_> = source.joints.iter().copied().map(sha).collect();
    let (low, high) = source
        .vertices
        .iter()
        .map(|v| v[1])
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), y| {
            (a.min(y), b.max(y))
        });
    let radial = skeleton.character_height / (high - low);
    ensure!(
        radial.is_finite() && radial > 0.,
        "invalid template or SHA height"
    );
    let mut result: Vec<Segment> = Vec::new();
    for (i, &name) in MAP.iter().enumerate() {
        let index = palette.iter().position(|n| n == name.as_str());
        // Missing optional finger chains collapse onto the corresponding palm.
        let alias = match i {
            22..=24 => Some(15),
            25.. if index.is_none() => Some(if i < 40 { 20 } else { 21 }),
            _ => None,
        };
        let bone = index
            .or_else(|| {
                alias
                    .filter(|_| name.is_finger())
                    .map(|a| result[a].bone as usize)
            })
            .with_context(|| format!("missing SHA deform bone {}", name.as_str()))?
            as u16;
        if let Some(a) = alias {
            result.push(Segment { bone, ..result[a] });
            continue;
        }
        let target = skeleton
            .bone(name.as_str())
            .context("missing SHA segment")?;
        let direction = target.tail - target.head;
        let has_middle = match i {
            20 => skeleton.bone(Middle01L.as_str()).is_some(),
            21 => skeleton.bone(Middle01R.as_str()).is_some(),
            _ => false,
        };
        let (axis, rotation, stretch) =
            segment_frame(i, &joints, &result, direction, radial, has_middle)?;
        result.push(Segment {
            source: joints[i],
            target: target.head,
            axis,
            rotation,
            stretch,
            radial,
            bone,
        });
    }
    Ok(result)
}

fn segment_frame(
    i: usize,
    joints: &[Vec3],
    previous: &[Segment],
    direction: Vec3,
    radial: f32,
    has_middle: bool,
) -> Result<(Vec3, Quat, f32)> {
    let target_axis = direction
        .try_normalize()
        .with_context(|| format!("invalid SHA segment {}", MAP[i].as_str()))?;
    let child = match i {
        0..=8 => Some(i + 3),
        9 => Some(12),
        12..=14 => Some(i + 3),
        16..=19 => Some(i + 2),
        20 => Some(28),
        21 => Some(43),
        25.. if (i - 25) % 3 != 2 => Some(i + 1),
        _ => None,
    };
    let (axis, rotation, stretch) = if let Some(child) = child {
        let delta = joints[child] - joints[i];
        let axis = delta
            .try_normalize()
            .with_context(|| format!("invalid SMPL-X segment {i} -> {child}"))?;
        // Without finger landmarks SHA hand.tail is the fingertip, not MCP.
        let stretch = if matches!(i, 20 | 21) && !has_middle {
            radial
        } else {
            direction.length() / delta.length()
        };
        (axis, Quat::from_rotation_arc(axis, target_axis), stretch)
    } else {
        let parent = &previous[match i {
            10 | 11 => i - 3,
            15 => 12,
            _ => i - 1,
        }];
        (parent.axis, parent.rotation, radial)
    };
    Ok((axis, rotation, stretch))
}

fn solve(source: &Template, mesh: &BodyMesh, skeleton: &DraftSkeleton) -> Result<SkinWeights> {
    ensure!(!mesh.positions.is_empty(), "empty SHA body mesh");
    let palette: Vec<_> = skeleton
        .bones
        .iter()
        .filter(|b| b.deform)
        .map(|b| b.name.clone())
        .collect();
    ensure!(palette.len() <= u16::MAX as usize, "SHA palette too large");
    let segments = segments(source, skeleton, &palette)?;
    let mut fitted = Vec::with_capacity(source.vertices.len());
    let mut rows = Vec::with_capacity(source.vertices.len());
    for (&v, row) in source.vertices.iter().zip(&source.weights) {
        let mut point = Vec3::ZERO;
        let mut mapped = vec![0.; palette.len()];
        for (&weight, segment) in row.iter().zip(&segments) {
            if weight > 0. {
                point += weight * segment.apply(sha(v));
                mapped[segment.bone as usize] += weight;
            }
        }
        ensure!(
            point.is_finite(),
            "invalid fitted SMPL-X vertex {}",
            fitted.len()
        );
        fitted.push(point / row.iter().sum::<f32>());
        rows.push(
            mapped
                .into_iter()
                .enumerate()
                .filter(|&(_, w)| w > 0.)
                .collect::<Vec<_>>(),
        );
    }
    let surface = surface::Surface::new(&fitted, &source.faces)?;
    let mut per_vertex = Vec::with_capacity(mesh.positions.len());
    let mut weights = vec![0.; palette.len()];
    let radius = skeleton.character_height * 0.12;
    for (i, &p) in mesh.positions.iter().enumerate() {
        ensure!(p.is_finite(), "invalid body vertex {i}");
        let (face, bary) = surface.nearest(p, radius).with_context(|| {
            format!("body vertex {i} has no fitted SMPL-X surface within 12% of height")
        })?;
        weights.fill(0.);
        for (vertex, blend) in face.into_iter().zip(bary) {
            for &(index, w) in &rows[vertex] {
                weights[index] += blend * w;
            }
        }
        per_vertex.push(top_four(&weights)?);
    }
    Ok(SkinWeights {
        solver: "smplx-transfer".into(),
        palette,
        per_vertex,
        jaw_region: None,
    })
}

/// The source mesh can cross between nearby limbs. Keep the target rig's
/// wrist and hip transitions and blend the spine where joint spacing differs.
pub(super) fn adapt_regions(
    template: &mut SkinWeights,
    mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
) -> Result<()> {
    use crate::skinning::{NearestSegmentSolver, WeightSolver};
    let local = NearestSegmentSolver::default()
        .solve(mesh, skeleton)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        template.palette == local.palette && template.per_vertex.len() == local.per_vertex.len(),
        "SMPL-X target layout mismatch"
    );
    let ids: Vec<_> = template
        .palette
        .iter()
        .map(|n| BoneName::parse(n))
        .collect();
    let mut dense = vec![0.; ids.len()];
    for (row, target) in template.per_vertex.iter_mut().zip(local.per_vertex) {
        let mut ratio = 1.0_f32;
        for inf in row.iter().chain(&target).filter(|i| i.weight > 0.) {
            match ids[inf.bone as usize] {
                Some(
                    ThighL | ThighR | ShinL | ShinR | FootL | FootR | ToeL | ToeR | HandL | HandR,
                ) => ratio = 0.,
                Some(id) if id.is_finger() => ratio = 0.,
                Some(Pelvis | Spine01 | Spine02 | Chest) => ratio = ratio.min(0.25),
                _ => {}
            }
        }
        if ratio == 0. {
            *row = target;
            continue;
        }
        if ratio == 1. {
            continue;
        }
        dense.fill(0.);
        for (slots, share) in [(&*row, ratio), (&target, 1. - ratio)] {
            for inf in slots {
                dense[inf.bone as usize] += inf.weight * share;
            }
        }
        *row = top_four(&dense)?;
    }
    Ok(())
}

fn top_four(weights: &[f32]) -> Result<[Influence; 4]> {
    let mut slots = [Influence {
        bone: 0,
        weight: 0.,
    }; 4];
    for (i, &weight) in weights.iter().enumerate() {
        if let Some(index) = slots.iter().position(|slot| weight > slot.weight) {
            slots[index..].rotate_right(1);
            slots[index] = Influence {
                bone: i as u16,
                weight,
            };
        }
    }
    let total: f32 = slots.iter().map(|v| v.weight).sum();
    ensure!(
        total.is_finite() && total > 0.,
        "invalid interpolated SMPL-X weights"
    );
    for slot in &mut slots {
        slot.weight /= total;
    }
    Ok(slots)
}
