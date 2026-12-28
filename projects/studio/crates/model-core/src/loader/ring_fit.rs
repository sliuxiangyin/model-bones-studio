//! Intersect the locked plane with one visible body surface at a time.
use super::{Editor, Ring, Vec3};
use glam::Vec2;
use std::collections::HashMap;

impl Editor {
    /// Cheap provisional section, walking only triangles along the picked contour.
    /// The full closed-loop check still runs when the user confirms.
    pub fn preview_ring(&self, r: &Ring, seed: usize, span: f32, visible: &[bool]) -> Option<Ring> {
        let (u, v, n) = r.axes();
        let c = Vec3::from_array(r.center);
        let mut todo = vec![seed];
        let mut seen = std::collections::HashSet::new();
        let mut samples = Vec::new();
        while let Some(i) = todo.pop() {
            if !seen.insert(i) || !self.selected(i) || !visible[self.owner[i]] {
                continue;
            }
            if seen.len() > 4096 {
                return None;
            }
            let a = self.points[i] - c;
            let da = a.dot(n);
            for &j in &self.edges[i] {
                let b = self.points[j] - c;
                let db = b.dot(n);
                if (da >= 0.) != (db >= 0.) {
                    let p = a.lerp(b, da / (da - db));
                    samples.push(Vec2::new(p.dot(u), p.dot(v)));
                    todo.push(j);
                } else if a == b || (da == 0. && db == 0.) {
                    todo.push(j);
                }
            }
        }
        enclose(r, &samples, span)
    }
    pub fn fitted_ring(&self, ring: &Ring, visible: &[bool], span: f32) -> Option<Ring> {
        let mut candidates = self
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| self.record.body[*i] && visible[*i])
            .filter_map(|(_, p)| {
                section(
                    ring,
                    Some(self.record.symmetry),
                    &self.points,
                    &self.indices[p.index_start..p.index_start + p.index_count],
                    span,
                )
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        candidates.into_iter().next()?.1
    }
}

// Weld coincident UV seams in plane coordinates only. Never change mesh topology.
fn section(
    r: &Ring,
    symmetry: Option<f32>,
    points: &[Vec3],
    indices: &[u32],
    span: f32,
) -> Option<(f32, Option<Ring>)> {
    let (u, v, n) = r.axes();
    let c = Vec3::from_array(r.center);
    let eps = span * 0.000002;
    let mut graph = HashMap::new();
    let mut pos = HashMap::new();
    for t in indices.chunks_exact(3) {
        let p = [t[0], t[1], t[2]].map(|i| points[i as usize] - c);
        let d = p.map(|q| q.dot(n));
        if d.iter().all(|&x| x >= 0.) || d.iter().all(|&x| x < 0.) {
            continue;
        }
        let mut ends = Vec::with_capacity(2);
        for i in 0..3 {
            let j = (i + 1) % 3;
            if (d[i] >= 0.) == (d[j] >= 0.) {
                continue;
            }
            // Shared edges must round identically in both triangle windings.
            let (i, j) = if d[i] < 0. { (i, j) } else { (j, i) };
            let q = p[i].lerp(p[j], d[i] / (d[i] - d[j]));
            let xy = Vec2::new(q.dot(u), q.dot(v));
            let key = (xy / eps).round().as_ivec2();
            pos.insert(key, xy);
            ends.push(key);
        }
        if let [a, b] = ends[..]
            && a != b
        {
            for (i, j) in [(a, b), (b, a)] {
                let edges = graph.entry(i).or_insert_with(Vec::new);
                if !edges.contains(&j) {
                    edges.push(j)
                }
            }
        }
    }
    let start = *graph
        .keys()
        .min_by_key(|k| pos[k].length_squared().to_bits())?;
    let distance = pos[&start].length();
    let mut contour = vec![];
    let mut stack = vec![start];
    while let Some(i) = stack.pop() {
        let Some(neighbors) = graph.remove(&i) else {
            continue;
        };
        if neighbors.len() != 2 {
            return Some((distance, None));
        }
        stack.extend(neighbors);
        contour.push(pos[&i]);
    }
    let fit = enclose(r, &contour, span).filter(|f| {
        let shift = Vec3::from_array(f.center) - c;
        let delta = Vec2::new(shift.dot(u), shift.dot(v));
        let radii = Vec2::from_array(f.radii);
        // A closed torso contour can surround inner shells. Accept only the
        // picked loop when its actual points straddle the model midline.
        if let Some(x) = symmetry {
            let dx = |p: &Vec2| c.x + u.x * p.x + v.x * p.y - x;
            if contour.iter().any(|p| dx(p) < -eps) && contour.iter().any(|p| dx(p) > eps) {
                return true;
            }
        }
        // Do not silently cut a neighbouring limb as well.
        !graph
            .keys()
            .any(|k| ((pos[k] - delta) / radii).length_squared() <= 1.)
    });
    Some((distance, fit))
}
fn enclose(r: &Ring, points: &[Vec2], span: f32) -> Option<Ring> {
    let (u, v, _) = r.axes();
    let (lo, hi) = points.iter().fold((Vec2::MAX, Vec2::MIN), |(lo, hi), &p| {
        (lo.min(p), hi.max(p))
    });
    let mid = (lo + hi) * 0.5;
    let half = (hi - lo) * 0.5;
    if points.len() < 4
        || half.min_element() < span * 0.001
        || half.max_element() > half.min_element() * 5.
        || (mid / half).length() > 1.5
    {
        return None;
    }
    let scale = points
        .iter()
        .map(|&p| ((p - mid) / half).length())
        .fold(1., f32::max);
    let radii = half * scale * 1.025;
    if !radii.is_finite() || radii.max_element() > span * 0.28 {
        return None;
    }
    Some(Ring {
        center: (Vec3::from_array(r.center) + mid.x * u + mid.y * v).to_array(),
        radii: radii.to_array(),
        ..r.clone()
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_sections() {
        for n in [Vec3::Z, Vec3::X, Vec3::new(0.86, 0., -0.5).normalize()] {
            let mut ring = Ring {
                normal: n.to_array(),
                label: 4,
                center: [0.; 3],
                radii: [3.; 2],
            };
            let (u, v, _) = ring.axes();
            let mut vertices = vec![];
            let mut indices = vec![];
            for offset in [0., 4.] {
                let base = vertices.len() as u32;
                for i in 0..32 {
                    let (a, b) = (std::f32::consts::TAU * i as f32 / 32.).sin_cos();
                    let p = u * (offset + a) + v * b * 0.5;
                    vertices.extend([p - n, p + n]);
                    let k = base + i * 2;
                    let j = base + (i + 1) % 32 * 2;
                    indices.extend([k, j, k + 1, j, j + 1, k + 1]);
                }
            }
            ring.center = (u * 0.9).to_array();
            let f = section(&ring, None, &vertices, &indices, 10.)
                .unwrap()
                .1
                .unwrap();
            assert_eq!(f.normal, ring.normal);
            assert!(Vec3::from_array(f.center).length() < 1e-5);
            assert!((f.radii[0] - 1.025).abs() < 1e-4);
            assert!(
                section(&ring, None, &vertices, &indices[6..], 10.)
                    .unwrap()
                    .1
                    .is_none()
            );
        }
    }
}
