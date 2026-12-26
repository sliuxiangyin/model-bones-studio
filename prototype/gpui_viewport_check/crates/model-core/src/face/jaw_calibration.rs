//! Ear-front grid and pose-independent calibration in SHA coordinates (-Y forward).
//! No file access, model identity, Blender calls or viewport state.
use super::jaw_geometry::{edges, nearest_five};
use anyhow::{Result, bail, ensure};
use glam::{DMat4, DVec2, DVec3 as V};

#[derive(Clone, Copy)]
pub struct Landmarks {
    pub chin: V,
    pub lower: V,
    pub corners: [V; 2],
    pub upper: V,
}
impl Landmarks {
    pub fn width(self) -> Result<f64> {
        let w = self.corners[0].distance(self.corners[1]);
        ensure!(
            w.is_finite()
                && w > 1e-10
                && self.chin.is_finite()
                && self.upper.is_finite()
                && self.lower.is_finite(),
            "invalid mouth landmarks"
        );
        Ok(w)
    }
}

// Linear interpolation between order statistics, matching NumPy's default percentile.
fn quantile(values: &mut [f64], fraction: f64) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let index = (values.len() - 1) as f64 * fraction;
    let lo = values[index.floor() as usize];
    lo + (values[index.ceil() as usize] - lo) * index.fract()
}
fn ear(vertices: &[V], sign: f64) -> Result<DVec2> {
    let side: Vec<_> = vertices
        .iter()
        .copied()
        .filter(|p| sign * p.x > 0.85 && p.y > 0.55 && p.y < 3.4 && p.z > 0.3 && p.z < 2.35)
        .collect();
    ensure!(side.len() >= 80, "insufficient lateral skin");
    let mut widths: Vec<_> = side.iter().map(|p| sign * p.x).collect();
    let peak = quantile(&mut widths, 0.995);
    let rim: Vec<_> = side.iter().filter(|p| sign * p.x > peak - 0.10).collect();
    ensure!(rim.len() >= 12, "insufficient ear rim");
    let [y, z] = [1, 2].map(|i| quantile(&mut rim.iter().map(|p| p[i]).collect::<Vec<_>>(), 0.5));
    let mut front: Vec<_> = side
        .iter()
        .filter(|p| p.y < y - 0.55 && p.y > y - 1.1)
        .map(|p| sign * p.x)
        .collect();
    ensure!(
        front.len() >= 12 && peak - quantile(&mut front, 0.98) >= 0.12,
        "ambiguous ear relief"
    );
    Ok(DVec2::new(y, z))
}

/// Row-major, top to bottom and front to back. Site 1 corresponds to index 0.
pub fn grid(v: &[V], marks: Landmarks, hinges: [V; 2], head_depth: f64) -> Result<[V; 9]> {
    let w = marks.width()?;
    ensure!(
        head_depth.is_finite() && hinges.iter().chain(v).all(|p| p.is_finite()),
        "invalid head geometry"
    );
    let origin = (marks.corners[0] + marks.corners[1]) * 0.5;
    let normalized: Vec<_> = v.iter().map(|p| (*p - origin) / w).collect();
    let left = ear(&normalized, -1.)?;
    let right = ear(&normalized, 1.)?;
    ensure!(left.distance(right) <= 0.5, "ear mismatch");
    let center = (left + right) * 0.5 - DVec2::new(0.55, 0.43);
    ensure!(
        (center.x - (head_depth - origin.y) / w).abs() <= 0.65,
        "inconsistent head depth"
    );
    let x = (hinges[0].x + hinges[1].x) * 0.5;
    Ok(std::array::from_fn(|i| {
        V::new(
            x,
            origin.y + w * (center.x + [-0.22, 0., 0.22][i % 3]),
            origin.z + w * (center.y + [0.22, 0., -0.22][i / 3]),
        )
    }))
}

struct Metrics {
    gap: f64,
    back: f64,
    chin: f64,
    down: f64,
    strain: [f64; 8],
}
struct Probe<'a> {
    v: &'a [V],
    width: f64,
    ids: [[usize; 5]; 3],
    edges: Vec<[usize; 2]>,
}
impl Probe<'_> {
    fn metrics(&self, d: &[V]) -> Result<Metrics> {
        ensure!(
            d.len() == self.v.len() && d.iter().all(|p| p.is_finite()),
            "invalid candidate displacement"
        );
        let [chin, low, high] = self
            .ids
            .map(|ids| ids.iter().map(|&i| d[i]).sum::<V>() / (5. * self.width));
        let mut strain = [0.; 8];
        for (step, t) in [0.25, 0.5, 0.75, 1.].into_iter().enumerate() {
            let mut ratios: Vec<_> = self
                .edges
                .iter()
                .map(|&[i, j]| {
                    let e = self.v[i] - self.v[j];
                    (e + (d[i] - d[j]) * t).length() / e.length()
                })
                .collect();
            strain[step * 2] = quantile(&mut ratios, 0.95);
            strain[step * 2 + 1] = ratios[ratios.len() - 1];
        }
        Ok(Metrics {
            gap: high.z - low.z,
            back: low.y - high.y,
            chin: chin.y,
            down: -chin.z,
            strain,
        })
    }
}
/// Candidate displacement fields are supplied by the skin evaluator. None keeps the baseline.
pub fn select(
    v: &[V],
    faces: &[[usize; 3]],
    marks: Landmarks,
    base: &[V],
    candidates: &[Vec<V>],
) -> Result<Option<usize>> {
    let width = marks.width()?;
    ensure!(
        v.len() >= 5 && v.iter().all(|p| p.is_finite()) && candidates.len() == 9,
        "invalid calibration geometry"
    );
    let ids = [marks.chin, marks.lower, marks.upper].map(|p| nearest_five(v, p));
    let edges = edges(v, faces, |p, length| {
        length > 0.001 * width && marks.corners.iter().any(|c| p.distance(*c) < 0.16 * width)
    })?;
    ensure!(edges.len() >= 10, "insufficient corner edges");
    let probe = Probe {
        v,
        width,
        ids,
        edges,
    };
    let baseline = probe.metrics(base)?;
    ensure!(baseline.gap > 0., "closed baseline");
    let mut winner = None;
    let mut back = baseline.back;
    for (i, d) in candidates.iter().enumerate() {
        let m = probe.metrics(d)?;
        if (m.gap - baseline.gap).abs() <= 0.001 * baseline.gap
            && m.back >= 0.
            && m.back < back
            && m.chin >= 0.
            && m.chin <= baseline.chin
            && m.down > 0.
            && m.strain
                .iter()
                .zip(baseline.strain)
                .all(|(x, y)| *x <= y + 1e-5)
        {
            winner = Some(i + 1);
            back = m.back;
        }
    }
    Ok(winner)
}

/// Frozen eight-anchor lip controls, ordered center, sides, corners.
/// Each pair is (funnel, pucker). The sampler measures the central slit in mouth widths.
pub fn match_lips(
    step: usize,
    limit: f64,
    target: f64,
    mut opening: impl FnMut(f64, [[f64; 2]; 3]) -> Result<f64>,
) -> Result<f64> {
    ensure!(
        (1..=3).contains(&step)
            && limit.is_finite()
            && limit > 0.
            && limit <= 1.
            && target.is_finite()
            && target > 0.,
        "invalid lip target"
    );
    let strength = (step as f64 / 3.).powi(2);
    let gains = [[0.46, 0.], [1., 0.7], [0.1, 0.25]].map(|pair| pair.map(|x| x * strength));
    let mut measure = |t| {
        let value = opening(t, gains)?;
        ensure!(value.is_finite() && value > 0., "invalid lip opening");
        Ok(value - target)
    };
    ensure!(measure(limit)? >= 0., "unreachable lip target");
    let (mut lo, mut hi) = (0., limit);
    for iteration in 1..=15 {
        let t = (lo + hi) * 0.5;
        let error = measure(t)?;
        if error.abs() < 0.00005 || (iteration == 15 && error.abs() < 0.0001) {
            return Ok(t);
        }
        if error > 0. {
            hi = t;
        } else {
            lo = t;
        }
    }
    bail!("lip opening did not converge")
}

/// Rotation of the rigid jaw only. The rest of the facial rig requires its own constraints.
pub fn jaw_transform(pivot: V, angle: f64, influence: f64) -> Result<DMat4> {
    ensure!(
        pivot.is_finite() && angle.is_finite() && angle > 0. && (0.0..=1.).contains(&influence),
        "invalid jaw pose"
    );
    let mut m = DMat4::from_rotation_x(angle * influence);
    m.w_axis = (pivot - m.transform_vector3(pivot)).extend(1.);
    Ok(m)
}

/// The evaluator returns the upper minus lower lip displacement in model units.
/// Carry the last solved lower bound into the next interval, never extrapolate.
pub fn solve(
    marks: Landmarks,
    pivot: V,
    angle: f64,
    goal: f64,
    mut gap: impl FnMut(f64) -> Result<f64>,
) -> Result<[f64; 3]> {
    let width = marks.width()?;
    let arm = (pivot - marks.chin) / width;
    let radius = arm.y.hypot(arm.z);
    ensure!(
        pivot.is_finite()
            && radius.is_finite()
            && arm.y > 0.
            && angle.is_finite()
            && angle > 0.
            && goal.is_finite()
            && goal > 0.,
        "invalid jaw geometry"
    );
    let maximum = gap(1.)? / width;
    ensure!(
        maximum.is_finite() && maximum >= goal / width,
        "unreachable opening"
    );
    let mut result = [0.; 3];
    let (mut lo, mut a) = (0., 0.);
    for (i, slot) in result.iter_mut().enumerate() {
        let target = (i + 1) as f64 / 3. * goal / width;
        let mut t =
            (((arm.z + target) / radius).clamp(-1., 1.).asin() - arm.z.atan2(arm.y)) / angle;
        let (mut hi, mut b) = (1., maximum);
        for _ in 0..20 {
            if !(lo < t && t < hi) {
                t = (lo + hi) * 0.5;
            }
            let value = gap(t)? / width;
            ensure!(
                value.is_finite() && a - 1e-5 <= value && value <= b + 1e-5,
                "non-monotonic jaw pose"
            );
            if (value - target).abs() < target * 0.0005 {
                *slot = t;
                lo = t;
                a = value;
                break;
            }
            if value < target {
                lo = t;
                a = value;
            } else {
                hi = t;
                b = value;
            }
            t = lo + (hi - lo) * (target - a) / (b - a);
        }
        if *slot == 0. {
            bail!("opening did not converge at step {}", i + 1);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks() -> Landmarks {
        Landmarks {
            chin: -V::Z,
            lower: -V::Z * 0.1,
            upper: V::Z * 0.1,
            corners: [-V::X * 0.5, V::X * 0.5],
        }
    }

    #[test]
    fn grid_scales_and_rejects_unreliable_ears() -> Result<()> {
        let mut v = Vec::new();
        for sign in [-1., 1.] {
            v.extend([V::new(sign, 1.2, 1.); 64]);
            v.extend([V::new(sign * 1.3, 2., 1.); 16]);
        }
        let sites = grid(&v, marks(), [V::ZERO; 2], 1.45)?;
        let mut m = marks();
        m.corners = m.corners.map(|p| p * 2.);
        let scaled: Vec<_> = v.iter().map(|p| *p * 2.).collect();
        assert_eq!(grid(&scaled, m, [V::ZERO; 2], 2.9)?, sites.map(|p| p * 2.));
        assert!(grid(&v[..79], marks(), [V::ZERO; 2], 1.45).is_err());
        for p in &mut v[144..] {
            p.z += 0.6;
        }
        assert!(grid(&v, marks(), [V::ZERO; 2], 1.45).is_err());
        v[0] = V::NAN;
        assert!(grid(&v, marks(), [V::ZERO; 2], 1.45).is_err());
        m.corners = [V::ZERO; 2];
        assert!(m.width().is_err());
        Ok(())
    }

    #[test]
    fn unchanged_candidates_keep_baseline() -> Result<()> {
        let mut v = Vec::new();
        for p in [marks().chin, marks().lower, marks().upper] {
            v.extend([p; 5]);
        }
        for i in 0..7 {
            v.push(marks().corners[0] + V::new(0.01 * i as f64, 0., 0.01 * (i % 2) as f64));
        }
        let faces: Vec<_> = (15..20).map(|i| [i, i + 1, i + 2]).collect();
        let mut base = vec![V::ZERO; v.len()];
        base[..10].fill(V::Y * 0.1 - V::Z * 0.2);
        let mut candidates = vec![base.clone(); 9];
        assert_eq!(select(&v, &faces, marks(), &base, &candidates)?, None);
        candidates[3][5..10].fill(-V::Z * 0.2);
        assert_eq!(select(&v, &faces, marks(), &base, &candidates)?, Some(4));
        Ok(())
    }

    #[test]
    fn rigid_hinge_is_fixed() -> Result<()> {
        let p = V::new(1., 2., 3.);
        assert_eq!(jaw_transform(p, 0.4, 0.)?, DMat4::IDENTITY);
        let m = jaw_transform(p, 0.4, 0.5)?;
        assert!(m.transform_point3(p).distance(p) < 1e-12);
        assert!((m.transform_vector3(V::Y).z - 0.2_f64.sin()).abs() < 1e-12);
        assert!(jaw_transform(p, 0.4, f64::NAN).is_err());
        Ok(())
    }

    #[test]
    fn opening_requires_reachable_ordered_samples() -> Result<()> {
        let run = |f: fn(f64) -> f64| solve(marks(), V::Y, 0.4, 0.6, |t| Ok(f(t)));
        for (a, b) in run(|t| t)?.into_iter().zip([0.2, 0.4, 0.6]) {
            assert!((a - b).abs() < 0.0003);
        }
        assert!(run(|_| 0.1).is_err());
        assert!(run(|t| if t == 1. { 1. } else { -1. }).is_err());
        assert!(run(|_| f64::NAN).is_err());
        Ok(())
    }

    #[test]
    fn lip_match_preserves_gains_and_rejects_bad_samples() -> Result<()> {
        let t = match_lips(3, 0.8, 0.4, |t, g| {
            assert_eq!(g, [[0.46, 0.], [1., 0.7], [0.1, 0.25]]);
            Ok(t)
        })?;
        assert_eq!(t, 0.4);
        assert!(match_lips(1, 0.8, 0.4, |_, _| Ok(0.2)).is_err());
        assert!(match_lips(1, 0.8, 0.4, |_, _| Ok(f64::NAN)).is_err());
        assert!(match_lips(1, 0.8, 0.4, |_, _| Ok(0.6)).is_err());
        Ok(())
    }
}
