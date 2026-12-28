//! Horizontal correction on the welded skin only, before relative mouthClose.
use super::{Vec3, smooth};
const MID: usize = 200;
const N: usize = MID * 2 + 1;
fn height(i: usize) -> f32 {
    (i as f32 - MID as f32) * 0.01
}

// Intersect edges with equally spaced horizontal planes. Each entry stores
// distances to the inner left/right lip, in neutral half-mouth widths.
fn profile(q: &[Vec3], faces: &[[u32; 3]]) -> [[f32; 2]; N] {
    let mut rows = [[2f32; 2]; N];
    for f in faces {
        let p = f.map(|i| q[i as usize]);
        if p.iter().all(|v| v.y > 1.12) || p.iter().all(|v| v.z.abs() > 2.5) {
            continue;
        }
        for (mut a, mut b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
            if a.z > b.z {
                std::mem::swap(&mut a, &mut b);
            }
            if b.z <= a.z || a.z > 2. || b.z <= -2. {
                continue;
            }
            let index = |z: f32| ((z * 100. + MID as f32).floor() as usize).min(N - 1);
            let start = index(a.z);
            let end = index(b.z);
            for (k, row) in rows[start..=end].iter_mut().enumerate() {
                let z = height(start + k);
                if z < a.z || z >= b.z {
                    continue;
                }
                let point = a.lerp(b, (z - a.z) / (b.z - a.z));
                if point.y < 1.12 {
                    let side = usize::from(point.x < 0.);
                    row[side] = row[side].min(point.x.abs());
                }
            }
        }
    }
    rows
}
fn correction(rows: &[[f32; 2]; N]) -> Option<[f32; N]> {
    let widths = rows.map(|[a, b]| (a + b) * 0.5);
    let closed = |i: usize| widths[i] <= 0.13 || rows[i].iter().any(|&w| w >= 1.65);
    let lo = (0..=MID).rev().find(|&i| closed(i))? + 1;
    let hi = (MID..N).find(|&i| closed(i))? - 1;
    if hi < lo + 56 || lo < 8 || hi >= N - 8 || widths[lo - 1] > 0.13 || widths[hi + 1] > 0.13 {
        return None;
    }
    let center = (height(lo) + height(hi)) * 0.5;
    let half = (height(hi) - height(lo)) * 0.5;
    let z = |i| (height(i) - center) / half;
    let mut mid: Vec<_> = (lo..=hi)
        .filter(|&i| z(i).abs() < 0.4)
        .map(|i| widths[i])
        .collect();
    mid.sort_unstable_by(f32::total_cmp);
    let current = mid[mid.len() / 2];
    // Leave broad openings and strongly asymmetric/occluded profiles alone.
    if current >= half * 1.04
        || current < 0.24
        || (lo..=hi).any(|i| (rows[i][0] - rows[i][1]).abs() > 0.45)
    {
        return None;
    }
    let target = (half * 1.04).min(current + 0.21).min(1.12);
    let gain = smooth((target - current) / 0.11);
    let mut raw = [0.; N];
    for i in lo..=hi {
        let t = z(i).abs();
        let ideal = target * (1. - t * t).max(0.).sqrt();
        raw[i] = (ideal - widths[i]).clamp(-0.10, 0.24) * smooth((1.02 - t) / 0.25) * gain;
    }
    let mut result = [0.; N];
    for i in lo - 7..=hi + 7 {
        for j in i.saturating_sub(7)..=(i + 7).min(N - 1) {
            let angle = std::f32::consts::PI * i.abs_diff(j) as f32 / 7.;
            result[i] += raw[j] * (1. + angle.cos()) / 14.;
        }
    }
    Some(result)
}
pub(super) fn apply(v: &[Vec3], faces: &[[u32; 3]], lm: &[Vec3], d: &mut [Vec3]) {
    // draft_points moves Studio mouth corners 7/8 to Classic slots 13/12.
    let r = lm[13].distance(lm[12]) * 0.5;
    if !r.is_finite() || r < 1e-6 || (lm[13].x - lm[12].x).abs() < 1.8 * r {
        return;
    }
    let center = (lm[13] + lm[12]) * 0.5 - Vec3::Z * 0.32 * r;
    let q: Vec<_> = v
        .iter()
        .zip(d.iter())
        .map(|(&p, &a)| (p + a - center) / r)
        .collect();
    let Some(curve) = correction(&profile(&q, faces)) else {
        return;
    };
    let dx: Vec<_> = q
        .iter()
        .map(|p| {
            let t = p.z * 100. + MID as f32;
            if !(0.0..(N - 1) as f32).contains(&t) {
                return 0.;
            }
            let i = t as usize;
            let off = curve[i] + (curve[i + 1] - curve[i]) * t.fract();
            let x = p.x.abs();
            let weight = smooth(x / 0.50)
                * smooth((1.67 - x) / 0.87)
                * smooth((1.35 - p.y) / 0.52)
                * smooth((0.96 + p.y) / 0.55);
            p.x.signum() * weight * off
        })
        .collect();
    // Reject locally inverted or severely compressed faces, including half open.
    for f in faces {
        let ids = f.map(|i| i as usize);
        if ids.iter().all(|&i| dx[i] == 0.) {
            continue;
        }
        let normal = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a);
        let rest = normal(ids.map(|i| (v[i] - center) / r)).length_squared();
        if rest < 1e-16 {
            continue;
        }
        for t in [0.25, 0.5, 0.75, 1.] {
            let pt = |i: usize| (v[i] - center + d[i] * t) / r;
            let a = normal(ids.map(pt));
            let b = normal(ids.map(|i| pt(i) + Vec3::X * dx[i] * t));
            if a.dot(b) <= 0. || b.length_squared() < 0.0625 * rest.min(a.length_squared()) {
                return;
            }
        }
    }
    for (a, x) in d.iter_mut().zip(dx) {
        a.x += x * r;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_only() {
        let mut rows = [[0.; 2]; N];
        rows[130..271].fill([0.52; 2]);
        let c = correction(&rows).unwrap();
        assert!(c[MID] > 0.18 && c[MID] > c[MID + 40]);
        assert_eq!(c[100], 0.);
        rows[130..271].fill([0.94; 2]);
        assert!(correction(&rows).is_none());
        assert!(correction(&[[2.; 2]; N]).is_none());
        assert!(correction(&[[0.; 2]; N]).is_none());
    }
}
