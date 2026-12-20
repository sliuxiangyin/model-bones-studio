use anyhow::{Result, ensure};
use glam::Vec3;
use model_core::skinning::BodyMesh;

#[derive(Clone, Copy)]
struct Capsule {
    a: Vec3,
    ab: Vec3,
    radius: f32,
    capped: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Region([Option<Capsule>; 4]);

impl Region {
    pub(super) fn new(a: Vec3, b: Vec3, start: f32, end: f32, radius: f32) -> Result<Self> {
        let length = a.distance(b);
        ensure!(length.is_finite() && length > 0., "invalid bind segment");
        let capsule = Capsule {
            a: a.lerp(b, start),
            ab: (b - a) * (end - start),
            radius: length * radius,
            capped: true,
        };
        Ok(Self([Some(capsule), None, None, None]))
    }

    pub(super) fn without_caps(mut self) -> Self {
        for c in self.0.iter_mut().flatten() {
            c.capped = false;
        }
        self
    }

    pub(super) fn union(mut self, other: Self) -> Self {
        for c in other.0.into_iter().flatten() {
            let slot = self
                .0
                .iter_mut()
                .find(|v| v.is_none())
                .expect("at most four fingertips");
            *slot = Some(c);
        }
        self
    }

    fn contains(&self, p: Vec3) -> bool {
        self.0.iter().flatten().any(|c| {
            let d = p - c.a;
            let t = d.dot(c.ab) / c.ab.length_squared();
            if !c.capped && !(0.0..=1.0).contains(&t) {
                return false;
            }
            let t = t.clamp(0., 1.);
            (d - c.ab * t).length_squared() <= c.radius * c.radius
        })
    }
}

pub(super) struct Stats {
    pub target_n: usize,
    pub guard_n: usize,
    pub mean: f64,
    pub p95: f64,
    pub max: f64,
}

// Nearest rank: sorted[ceil(p*n/100)-1], non-empty finite samples only.
fn percentile(values: &mut [f64], p: usize) -> f64 {
    let rank = (p * values.len()).div_ceil(100);
    *values.select_nth_unstable_by(rank - 1, f64::total_cmp).1
}

pub(super) fn sample(
    points: &[Vec3],
    neutral: &[Vec3],
    posed: &[Vec3],
    height: f32,
    target: Region,
    guard: Region,
) -> Result<Stats> {
    let mut sum = 0.;
    let mut target_n = 0;
    let mut guards = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        let delta = neutral[i].as_dvec3().distance(posed[i].as_dvec3()) * 100. / f64::from(height);
        ensure!(delta.is_finite(), "non-finite displacement at {i}");
        // Exclude ambiguous vertices from both selections.
        match (target.contains(p), guard.contains(p)) {
            (true, false) => {
                sum += delta;
                target_n += 1;
            }
            (false, true) => guards.push(delta),
            _ => {}
        }
    }
    let guard_n = guards.len();
    ensure!(
        target_n > 0 && guard_n > 0,
        "empty region: target={target_n}, guard={guard_n}"
    );
    Ok(Stats {
        target_n,
        guard_n,
        mean: sum / target_n as f64,
        p95: percentile(&mut guards, 95),
        max: guards.into_iter().fold(0., f64::max),
    })
}

/// Each non-collinear bind triangle votes once, including those that collapse
/// after skinning. Ratios use corresponding edges (not longest / longest).
pub(super) fn surface(mesh: &BodyMesh, posed: &[Vec3]) -> Result<(usize, f64, f64, usize, usize)> {
    let mut stretch = Vec::with_capacity(mesh.triangles.len());
    let mut min = f64::INFINITY;
    let (mut stretched, mut compressed) = (0usize, 0usize);
    for &tri in &mesh.triangles {
        let edges = |points: &[Vec3]| {
            let [a, b, c] = tri.map(|i| points[i as usize].as_dvec3());
            [b - a, c - a, c - b]
        };
        let before = edges(&mesh.positions);
        let area = before[0].cross(before[1]).length();
        if area == 0. {
            continue;
        }
        let after = edges(posed);
        let ratio = after[0].cross(after[1]).length() / area;
        min = min.min(ratio);
        compressed += usize::from(ratio < 0.5);
        let max_sq = after
            .into_iter()
            .zip(before)
            .map(|(a, b)| a.length_squared() / b.length_squared())
            .fold(0., f64::max);
        stretched += usize::from(max_sq > 2.25);
        stretch.push(max_sq.sqrt());
    }
    ensure!(!stretch.is_empty(), "no nondegenerate body triangles");
    Ok((
        stretch.len(),
        percentile(&mut stretch, 99),
        min,
        stretched,
        compressed,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_without_caps_excludes_neck() {
        let region = Region::new(Vec3::ZERO, Vec3::Z, 0., 0.4, 0.85)
            .unwrap()
            .without_caps();
        assert!(!region.contains(Vec3::Z));
        assert!(region.contains(Vec3::new(0.3, 0.2, 0.2)));
    }

    #[test]
    fn collapse_is_counted_but_bind_degeneracy_is_not() {
        let mesh = BodyMesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y * 4.],
            triangles: vec![[0, 1, 2], [0, 0, 1]],
        };
        let posed = [Vec3::ZERO, Vec3::X * 3., Vec3::X];
        assert_eq!(surface(&mesh, &posed).unwrap(), (1, 3., 0., 1, 1));
        assert_eq!(surface(&mesh, &mesh.positions).unwrap(), (1, 1., 1., 0, 0));
    }

    #[test]
    fn nearest_rank_ignores_top_one_percent() {
        let mut values: Vec<_> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(percentile(&mut values, 99), 99.);
        assert_eq!(percentile(&mut values, 95), 95.);
    }

    #[test]
    fn bind_membership_survives_motion_and_overlap_is_not_a_zero_guard() {
        let target = Region::new(Vec3::ZERO, Vec3::X, 0., 0.5, 0.1).unwrap();
        let guard = Region::new(Vec3::ZERO, Vec3::X, 0.5, 1., 0.1).unwrap();
        let bind = [Vec3::ZERO, Vec3::X * 0.5, Vec3::X];
        let posed = [Vec3::X, Vec3::Z, Vec3::X];
        let stats = sample(&bind, &bind, &posed, 2., target, guard).unwrap();
        assert_eq!(
            (stats.target_n, stats.guard_n, stats.mean, stats.p95),
            (1, 1, 50., 0.)
        );
        assert!(sample(&bind, &bind, &posed, 2., target, target).is_err());
    }
}
