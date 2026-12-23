//! Bind-space wrist cuts. Never inspect skinning weights or their blend support.
use super::{BodyMesh, BodyRegion, BodyRegionMap};
use BodyRegion::{Forearm, Hand};
use glam::Vec3;

type Segment = (u16, BodyRegion, Vec3, Vec3);
const STEP: f32 = 0.02;
const MAX_DELTA: f32 = 0.04;

struct Wrist {
    left: bool,
    origin: Vec3,
    axis: Vec3,
    length: f32,
    slots: [u16; 2],
}

impl Wrist {
    fn new(left: bool, segments: &[Segment]) -> Option<Self> {
        let &(arm, _, elbow, _) = segments.iter().find(|s| s.1 == Forearm(left))?;
        let &(hand, _, origin, palm) = segments.iter().find(|s| s.1 == Hand(left))?;
        let axis = (origin - elbow).try_normalize()?;
        // A folded-back hand can cross the plane again. Keep the initial labels.
        if (palm - origin).dot(axis) <= 0.0 {
            return None;
        }
        Some(Self {
            left,
            origin,
            axis,
            length: origin.distance(elbow),
            slots: [arm, hand],
        })
    }

    fn owns(&self, label: BodyRegion) -> bool {
        label == Hand(self.left) || label == Forearm(self.left)
    }

    fn local(&self, p: Vec3) -> Vec3 {
        (p - self.origin) / self.length
    }

    // Intersect real mesh edges with seven planes. Equal angular bins limit
    // bias from tessellation density. Ignore incomplete or one-sided sections.
    fn offset(&self, points: &[Vec3], labels: &[BodyRegion], edges: &[Vec<u32>]) -> f32 {
        let x = self.axis.any_orthonormal_vector();
        let y = self.axis.cross(x);
        let mut rings = [[f32::INFINITY; 8]; 7];
        for (v, &label) in labels.iter().enumerate() {
            if !self.owns(label) {
                continue;
            }
            let a = self.local(points[v]);
            let start = a.dot(self.axis);
            if start > 3. * STEP {
                continue;
            }
            for &next in &edges[v] {
                let n = next as usize;
                if !self.owns(labels[n]) {
                    continue;
                }
                let b = self.local(points[n]);
                let end = b.dot(self.axis);
                if end <= start || end < -3. * STEP {
                    continue;
                }
                for (i, ring) in rings.iter_mut().enumerate() {
                    let t = (i as f32 - 3.) * STEP;
                    if t < start || t >= end {
                        continue;
                    }
                    let p = a.lerp(b, (t - start) / (end - start));
                    let (u, v) = (p.dot(x), p.dot(y));
                    let r = u.hypot(v);
                    if !(0.01..0.35).contains(&r) {
                        continue;
                    }
                    let k = ((v.atan2(u) / std::f32::consts::FRAC_PI_4).floor() as i32)
                        .rem_euclid(8) as usize;
                    ring[k] = ring[k].min(r);
                }
            }
        }
        narrowest(rings)
    }
}

fn narrowest(rings: [[f32; 8]; 7]) -> f32 {
    let radii = rings.map(|r| r.iter().sum::<f32>() / 8.);
    let mut best = radii[3];
    if !best.is_finite() {
        return 0.;
    }
    let mut offset = 0.;
    for i in [2, 4, 1, 5] {
        let r = radii[i];
        // Require a supported local minimum and a meaningful reduction.
        if radii[i - 1].is_finite()
            && radii[i + 1].is_finite()
            && r <= radii[i - 1]
            && r <= radii[i + 1]
            && r < radii[3] * 0.98
            && r < best
        {
            best = r;
            offset = (i as f32 - 3.) * STEP;
        }
    }
    offset
}

fn paired_offsets(a: f32, b: f32) -> [f32; 2] {
    if (a - b).abs() > MAX_DELTA {
        [0.; 2]
    } else {
        [a, b]
    }
}

pub(super) fn refine(
    map: &mut BodyRegionMap,
    mesh: &BodyMesh,
    edges: &[Vec<u32>],
    segments: &[Segment],
) {
    let wrists = [true, false].map(|left| Wrist::new(left, segments));
    let mut offsets = wrists.each_ref().map(|w| {
        w.as_ref()
            .map_or(0., |w| w.offset(&mesh.positions, &map.labels, edges))
    });
    if wrists.iter().all(Option::is_some) {
        offsets = paired_offsets(offsets[0], offsets[1]);
    }
    for (wrist, offset) in wrists.into_iter().zip(offsets) {
        let Some(w) = wrist else { continue };
        for (i, label) in map.labels.iter_mut().enumerate() {
            if !w.owns(*label) {
                continue;
            }
            let p = w.local(mesh.positions[i]);
            if p.length_squared() > 0.35 * 0.35 {
                continue;
            }
            let distal = p.dot(w.axis) >= offset;
            *label = if distal {
                Hand(w.left)
            } else {
                Forearm(w.left)
            };
            map.fallback[i] = w.slots[distal as usize];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrist_cut_requires_supported_minimum() {
        let mut rings = [[0.12; 8]; 7];
        assert_eq!(narrowest(rings), 0.);
        rings[4] = [0.1; 8];
        assert_eq!(narrowest(rings), STEP);
        rings[4][0] = f32::INFINITY;
        assert_eq!(narrowest(rings), 0.);
        assert_eq!(paired_offsets(-0.04, 0.04), [0., 0.]);
        assert_eq!(paired_offsets(0.02, 0.), [0.02, 0.]);
    }
}
