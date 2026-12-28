//! Estimate a local shaft from the picked surface only. No rig or label input.
use super::{Editor, Ring, Vec3};
use glam::Mat3;
use std::collections::{HashSet, VecDeque};

fn principal(samples: &[Vec3]) -> Option<Vec3> {
    if samples.len() < 16 {
        return None;
    }
    let mean = samples.iter().copied().sum::<Vec3>() / samples.len() as f32;
    let mut cov = Mat3::ZERO;
    for p in samples {
        let d = *p - mean;
        cov += Mat3::from_cols(d * d.x, d * d.y, d * d.z);
    }
    // Multiple starts avoid a zero projection on horizontal or diagonal arms.
    let dominant = |m: Mat3| {
        [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .map(|mut v| {
                for _ in 0..10 {
                    v = (m * v).normalize_or_zero();
                }
                (v.dot(m * v), v)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
    };
    let (first, n) = dominant(cov);
    let (second, _) = dominant(cov - Mat3::from_cols(n * n.x, n * n.y, n * n.z) * first);
    let third = cov.x_axis.x + cov.y_axis.y + cov.z_axis.z - first - second;
    // Reject flat patches, spheres and ambiguous branch points.
    if !n.is_normalized() || first < 1.6 * second || third < 0.09 * second || second <= 0. {
        return None;
    }
    Some(n)
}

fn orient(n: Vec3, previous: Vec3, side: f32) -> Vec3 {
    let reference = if n.z.abs() > 0.94 {
        -Vec3::Z
    } else if n.x.abs() > 0.94 {
        Vec3::X * side.signum()
    } else {
        previous
    };
    let n = if n.dot(reference) < 0. { -n } else { n };
    // Avoid small orientation fluctuations on horizontal and upright shafts.
    for axis in [Vec3::X, Vec3::Z] {
        if n.dot(axis).abs() > 0.996 {
            return axis * n.dot(axis).signum();
        }
    }
    n
}

impl Editor {
    fn shaft(&self, seed: usize, span: f32) -> Option<Vec3> {
        let origin = self.points[seed];
        let mut queue = VecDeque::from([seed]);
        let mut seen = HashSet::from([seed]);
        let mut voxels = HashSet::new();
        let mut samples = Vec::new();
        while let Some(i) = queue.pop_front() {
            if seen.len() > 8192 {
                return None;
            }
            let d = (self.points[i] - origin) / span;
            if d.length_squared() > 0.105_f32.powi(2) {
                continue;
            }
            if voxels.insert((d * 180.).round().as_ivec3()) {
                samples.push(d);
            }
            for &j in &self.edges[i] {
                if self.owner[j] == self.owner[seed] && seen.insert(j) {
                    queue.push_back(j);
                }
            }
        }
        let axis = principal(&samples)?;
        // Refine the tangent using two parallel bands. A tapered shaft biases
        // the first component toward the denser end of the picked surface.
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let band = |h: f32| {
            let mut lo = Vec3::MAX;
            let mut hi = Vec3::MIN;
            let mut count = 0;
            for &p in &samples {
                let q = Vec3::new(p.dot(u), p.dot(v), p.dot(axis));
                if (q.z - h).abs() < 0.016 {
                    lo = lo.min(q);
                    hi = hi.max(q);
                    count += 1;
                }
            }
            let mid = (lo + hi) * 0.5;
            (count >= 8).then_some(u * mid.x + v * mid.y + axis * mid.z)
        };
        if let (Some(a), Some(b)) = (band(-0.045), band(0.045)) {
            let tangent = (b - a).normalize_or_zero();
            if tangent.dot(axis) > 0.94 {
                return Some(tangent);
            }
        }
        Some(axis)
    }

    /// Preview walks only local crossing edges. Confirm validates the chosen closed contour.
    pub fn oriented_ring(
        &self,
        r: &Ring,
        seed: usize,
        span: f32,
        visible: &[bool],
        confirm: bool,
    ) -> Option<Ring> {
        let p = *self.points.get(seed)?;
        if !self.selected(seed) || !*visible.get(self.owner[seed])? {
            return None;
        }
        let side = p.x - self.record.symmetry;
        let previous = Vec3::from_array(r.normal);
        let n = orient(self.shaft(seed, span)?, previous, side);
        let base = Ring {
            center: p.to_array(),
            normal: n.to_array(),
            ..r.clone()
        };
        let (u, v, _) = base.axes();
        let mut best = None;
        let mut score = f32::INFINITY;
        let offsets = [Vec3::ZERO, u, -u, v, -v];
        for offset in offsets.into_iter().take(if confirm { 5 } else { 1 }) {
            let axis = (n + offset * 0.14).normalize();
            let probe = Ring {
                normal: axis.to_array(),
                ..base.clone()
            };
            let Some(f) = self.preview_ring(&probe, seed, span, visible) else {
                continue;
            };
            let [a, b] = f.radii;
            if a.max(b) > span * 0.085 || a.max(b) > a.min(b) * 2.4 {
                continue;
            }
            let center = Vec3::from_array(f.center);
            // A horizontal plane is the safer default where a limb joins the torso.
            if axis.x.abs() > 0.5 && (center.x - self.record.symmetry).abs() < a.max(b) * 1.3 {
                continue;
            }
            let cost = a * b * (1. + 0.08 * (a / b + b / a - 2.) + 0.045 * offset.length_squared());
            if cost < score {
                score = cost;
                best = Some((probe, f));
            }
        }
        let (probe, preview) = best?;
        if !confirm {
            return Some(preview);
        }
        let fit = self.fitted_ring(&probe, visible, span)?;
        let radius = preview.radii[0].max(preview.radii[1]);
        if Vec3::from_array(fit.center).distance(Vec3::from_array(preview.center)) > radius * 0.45
            || fit.radii[0].max(fit.radii[1]) > radius * 1.5
        {
            return None;
        }
        Some(fit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn horizontal_diagonal_and_depth() {
        for axis in [
            Vec3::X,
            Vec3::new(0.7, 0., -0.7),
            Vec3::new(-0.6, 0.4, -0.7),
            Vec3::Z,
        ] {
            let n = axis.normalize();
            let u = n.any_orthonormal_vector();
            let mut samples = vec![];
            for j in -10..=10 {
                for i in 0..24 {
                    let (x, y) = (std::f32::consts::TAU * i as f32 / 24.).sin_cos();
                    samples.push(n * j as f32 * 0.009 + u * x * 0.03 + n.cross(u) * y * 0.023);
                }
            }
            assert!(principal(&samples).unwrap().dot(n).abs() > 0.999);
        }
    }
    #[test]
    fn reject_ambiguous_patches() {
        let flat = (0..64)
            .map(|i| Vec3::new((i % 8) as f32, (i / 8) as f32, 0.))
            .collect::<Vec<_>>();
        assert!(principal(&flat).is_none());
        assert!(principal(&[Vec3::ZERO; 24]).is_none());
    }
}
