//! The paired rim is a contact constraint. Transport the surrounding skin
//! along the eye hinge, then relax relative edges rather than absolute positions.
use super::{Project, Rim, Solution, contact};
use glam::{Quat, Vec3};

fn smooth(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy)]
pub(super) struct Hinge {
    pub center: Vec3,
    pub axis: Vec3,
}
impl Hinge {
    fn fit(rim: &Rim, p: &[Vec3], width: f32) -> Option<Self> {
        let (lo, hi) = rim
            .eye
            .iter()
            .flatten()
            .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), &q| {
                (lo.min(q), hi.max(q))
            });
        let center = (lo + hi) * 0.5;
        let span = hi - lo;
        let [a, b, u, d] = rim.anchors.map(|i| p[i]);
        let axis = (b - a).try_normalize()?;
        // Incomplete eye planes, unrelated meshes, or implausible pivots:
        // preserve the previous contact solution, including its middle poses.
        if !center.is_finite()
            || !width.is_finite()
            || width <= 0.
            || span.min_element() < 0.08 * width
            || span.max_element() > 4. * width
            || center.distance((a + b) * 0.5) > width * 1.5
            || center.y <= (u.y + d.y) * 0.5
            || (u - d).cross(axis).length() < width * 0.02
        {
            return None;
        }
        Some(Self { center, axis })
    }
    pub(super) fn angle(&self, a: Vec3, b: Vec3) -> f32 {
        let radial = |q: Vec3| {
            let d = q - self.center;
            d - self.axis * d.dot(self.axis)
        };
        let (u, v) = (radial(a), radial(b));
        self.axis.dot(u.cross(v)).atan2(u.dot(v)).clamp(-1.4, 1.4)
    }
}

pub(super) fn refine(rim: &Rim, project: &Project, sol: &mut Solution) {
    let p = &project.positions;
    let width = sol.width;
    let Some(hinge) = Hinge::fit(rim, p, width) else {
        return;
    };
    let Ok(arcs) = rim.arcs(p) else { return };
    let mut band = rim.ids.clone();
    let mut depth = vec![usize::MAX; p.len()];
    let mut distance = vec![f32::INFINITY; p.len()];
    for &i in &band {
        depth[i] = 0;
        distance[i] = 0.;
    }
    let mut cursor = 0;
    while cursor < band.len() {
        let i = band[cursor];
        cursor += 1;
        for &j in &project.edges[i] {
            if depth[j] != usize::MAX || p[j].x * p[rim.anchors[0]].x <= 0. {
                continue;
            }
            let dist = rim
                .ids
                .iter()
                .map(|&k| p[j].distance_squared(p[k]))
                .fold(f32::INFINITY, f32::min)
                .sqrt()
                / width;
            if dist < 0.76 {
                depth[j] = depth[i] + 1;
                distance[j] = dist;
                band.push(j);
            }
        }
    }
    let mut timing = vec![1.; p.len()];
    let (side, mut guard) =
        contact::contact_guard(project, &arcs, &band, &depth, width, &mut timing);
    let [a, b, _, _] = rim.anchors.map(|i| p[i]);
    let local: Vec<_> = project
        .faces
        .iter()
        .filter_map(|face| {
            let ids = face.map(|v| v as usize);
            if ids.iter().any(|&i| distance[i] > 0.52) {
                return None;
            }
            let [x, y, z] = ids.map(|i| p[i]);
            let normal = (y - x).cross(z - x);
            (normal.length() > width * width * 1e-6).then_some((ids, normal))
        })
        .collect();
    let mut frames = Vec::new();
    for step in 1..=4 {
        let t = step as f32 / 4.;
        let mut frame: Vec<_> = sol.delta.iter().map(|d| d * t).collect();
        for (&i, row) in &sol.stages {
            frame[i] += contact::sample(row, t);
        }
        let mut rotations = vec![Quat::IDENTITY; p.len()];
        let mut prior = frame.clone();
        // Each column has its own measured rotation. The angle decays across
        // the socket and at the canthi, without assuming a world-space size.
        for &i in &band {
            if side[i] == 0 {
                continue;
            }
            let arc = &arcs[usize::from(side[i] < 0)];
            let mut sum = 0.;
            let mut angle = 0.;
            for &j in arc {
                let dx = (p[i] - p[j]).dot(hinge.axis) / width;
                let w = (-0.5 * (dx / 0.115).powi(2)).exp();
                sum += w;
                angle += w * hinge.angle(p[j], p[j] + frame[j]);
            }
            let corner = p[i].distance(a).min(p[i].distance(b)) / width;
            let falloff = 1. - smooth((distance[i] - 0.06) / 0.59);
            let turn = angle / sum.max(1e-8) * falloff * smooth(corner / 0.18);
            let rot = Quat::from_axis_angle(hinge.axis, turn);
            rotations[i] = rot;
            let offset = p[i] - hinge.center;
            let travel = rot * offset - offset;
            if depth[i] > 0 {
                let influence = (1. - smooth(distance[i] / 0.7)) * 0.78;
                prior[i] = frame[i].lerp(travel, influence);
            }
        }
        // Local shape preservation: rotate each rest edge about its own
        // midpoint, propagate the residual required for exact rim contact.
        let mut next = frame.clone();
        for _ in 0..32 {
            for &i in &band {
                if depth[i] == 0 || distance[i] >= 0.7 {
                    continue;
                }
                let mut avg = Vec3::ZERO;
                let mut total = 0.;
                for &j in &project.edges[i] {
                    let edge = p[i] - p[j];
                    let len = edge.length().max(width * 0.002);
                    let rotated = (rotations[i] * edge + rotations[j] * edge) * 0.5;
                    let mut candidate = frame[j] + rotated - edge;
                    let deformed = edge + frame[i] - frame[j];
                    let ratio = deformed.length() / len;
                    if ratio > 1.55 {
                        candidate =
                            candidate.lerp(frame[j] + deformed * (1.55 / ratio) - edge, 0.7);
                    }
                    avg += candidate / len;
                    total += 1. / len;
                }
                let blend = 0.95 * (1. - smooth((distance[i] - 0.46) / 0.24));
                next[i] = frame[i].lerp(prior[i].lerp(avg / total.max(1e-9), blend), 0.68);
            }
            std::mem::swap(&mut frame, &mut next);
        }
        for &i in &band {
            if depth[i] == 0 || distance[i] > 0.36 {
                continue;
            }
            let q = p[i] + frame[i];
            frame[i].y -= (q.y - rim.front(q) + width * 0.003).max(0.);
        }
        // Project over-expanded and reversed triangles back toward a
        // plausible local area. The contacted rim has zero inverse mass.
        for _ in 0..10 {
            for &(ids, rest) in &local {
                let [x, y, z] = ids.map(|i| p[i] + frame[i]);
                let n = (y - x).cross(z - x);
                let area = rest.length();
                let dir = rest / area;
                let (axis, error) = if n.dot(dir) < area * 0.06 {
                    (dir, n.dot(dir) - area * 0.06)
                } else if n.length() > area * 2.05 {
                    (n.normalize_or_zero(), n.length() - area * 2.05)
                } else {
                    continue;
                };
                let mut grad = [
                    (y - z).cross(axis),
                    (z - x).cross(axis),
                    (x - y).cross(axis),
                ];
                for (g, &i) in grad.iter_mut().zip(&ids) {
                    if depth[i] == 0 {
                        *g = Vec3::ZERO;
                    }
                }
                let denom = grad.iter().map(|g| g.length_squared()).sum::<f32>();
                if denom < width * width * 1e-10 {
                    continue;
                }
                for (&i, g) in ids.iter().zip(grad) {
                    frame[i] -= (g * (0.58 * error / denom)).clamp_length_max(width * 0.012);
                }
            }
        }
        guard(&mut frame);
        for &i in &band {
            if depth[i] == 0 || distance[i] > 0.36 {
                continue;
            }
            let q = p[i] + frame[i];
            frame[i].y -= (q.y - rim.front(q) + width * 0.003).max(0.);
        }
        if band
            .iter()
            .any(|&i| !frame[i].is_finite() || frame[i].length() > width * 1.25)
        {
            return;
        }
        frames.push(frame);
    }
    // Preserve any correction outside this local patch. contact_guard never
    // changes rim vertices, including the pinned inner and outer corners.
    for &i in &band {
        sol.delta[i] = frames[3][i];
        let row = std::array::from_fn(|k| {
            (frames[k][i] - sol.delta[i] * ((k + 1) as f32 * 0.25)).to_array()
        });
        if row.iter().flatten().any(|v| v.abs() > 1e-9) {
            sol.stages.insert(i, row);
        } else {
            sol.stages.remove(&i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    // A hollow lid with nonuniform rings. No reference character or sidecar.
    fn fixture(scale: f32, sign: f32, height: f32, n: usize) -> (Project, Rim) {
        let mut points = vec![];
        let mut faces = vec![];
        let pt = |x: f32, y: f32, z: f32| Vec3::new(sign * (1.2 + x), y, 2. + z + 0.06 * x) * scale;
        for row in 0..6 {
            for i in 0..n {
                let a = i as f32 * std::f32::consts::TAU / n as f32;
                let r = row as f32 / 5.;
                points.push(pt(
                    -(0.5 + r * 0.35) * a.cos(),
                    -0.59 + 0.08 * r,
                    (height + r * 0.5) * a.sin(),
                ));
                if row > 0 {
                    let u = (row * n + i) as u32;
                    let v = (row * n + (i + 1) % n) as u32;
                    faces.extend([[u - n as u32, u, v], [u - n as u32, v, v - n as u32]]);
                }
            }
        }
        let eye = vec![
            [pt(-0.53, 0., 0.), pt(0., -0.54, 0.), pt(0., 0., 0.54)],
            [pt(0.53, 0., 0.), pt(0., 0.54, 0.), pt(0., 0., -0.54)],
        ];
        let rim = Rim {
            ids: (0..n).collect(),
            anchors: [0, n / 2, n / 4, n * 3 / 4],
            eye,
        };
        (
            Project::blank(Path::new("synthetic.json"), points, faces).unwrap(),
            rim,
        )
    }
    #[test]
    fn mirrored_scaled_lids_keep_contact_and_both_corners() {
        for (scale, sign, height, n) in [
            (0.01, 1., 0.16, 24),
            (1., -1., 0.23, 40),
            (100., 1., 0.28, 64),
        ] {
            let (project, rim) = fixture(scale, sign, height, n);
            let mut sol = rim
                .solve(
                    &project,
                    &vec![Vec3::ZERO; project.positions.len()],
                    5,
                    0.78,
                    &[0.; 5],
                )
                .unwrap();
            let before = sol.delta.clone();
            refine(&rim, &project, &mut sol);
            assert!(sol.valid());
            assert_ne!(sol.delta, before);
            for &i in &rim.ids {
                assert_eq!(before[i], sol.delta[i]);
            }
            for &i in &rim.anchors[..2] {
                assert_eq!(sol.delta[i], Vec3::ZERO);
                assert!(!sol.stages.contains_key(&i));
            }
            for &[a, b] in &sol.pairs {
                let q = |i: usize| project.positions[i] + sol.delta[i];
                assert!(q(a).distance(q(b)) < scale * 1e-5);
            }
            for row in sol.stages.values() {
                assert!(row.iter().flatten().all(|x| x.is_finite()));
            }
        }
    }
    #[test]
    fn unreliable_pivots_keep_calibrated_solution() {
        let (p, mut rim) = fixture(1., -1., 0.22, 40);
        let mut sol = rim
            .solve(&p, &vec![Vec3::ZERO; p.positions.len()], 5, 0.8, &[0.; 5])
            .unwrap();
        let original = (sol.delta.clone(), sol.stages.clone());
        for eye in [
            vec![],
            vec![[Vec3::ZERO; 3]],
            vec![[Vec3::X, Vec3::Y, Vec3::Z].map(|v| v + Vec3::splat(20.))],
        ] {
            rim.eye = eye;
            refine(&rim, &p, &mut sol);
            assert_eq!(sol.delta, original.0);
            assert_eq!(sol.stages, original.1);
        }
    }
}
