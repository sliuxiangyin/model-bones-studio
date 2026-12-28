//! FaceIt outer-lip landmarks bound the measured seam. Never join the two lips.
use super::LipCurves;
use glam::Vec3;

fn span(points: &[Option<Vec3>], samples: &[(f32, f32, f32, f32)]) -> Option<(usize, usize)> {
    // FaceIt TABLE indices, final positions include manual edits.
    let [Some(bottom), Some(left), Some(right), Some(top)] = points.get(6..10)? else {
        return None;
    };
    let (mut a, mut b) = (*left, *right);
    if a.x > b.x {
        std::mem::swap(&mut a, &mut b);
    }
    let width = b.x - a.x;
    let height = top.z - bottom.z;
    let mid = (*top + *bottom) * 0.5;
    if ![a, b, *top, *bottom].iter().all(|p| p.is_finite())
        || width <= 1e-6
        || !(0.03..0.85).contains(&(height / width))
        || [top, bottom]
            .iter()
            .any(|p| (p.x - (a.x + b.x) * 0.5).abs() > width * 0.2)
        || [a, b]
            .iter()
            .any(|p| (p.z - mid.z).abs() > height || (p.y - mid.y).abs() > width * 0.6)
    {
        return None;
    }
    // Conservative relative tolerances. Reject an isolated deep fold at either end,
    // but do not cut holes into the interior or infer a seam from landmarks alone.
    let valid = |&(x, y, z, gap): &(f32, f32, f32, f32)| {
        (a.x..=b.x).contains(&x)
            && (y - mid.y).abs() <= width * 0.45
            && (z - mid.z).abs() <= height * 0.9
            && gap <= height
    };
    let lo = samples.iter().position(valid)?;
    let hi = samples.iter().rposition(valid)?;
    if hi < lo + 3
        || samples[hi].0 - samples[lo].0 < width * 0.65
        || !samples[lo..=hi].iter().all(valid)
        || (samples[lo].0 - a.x).abs().max((samples[hi].0 - b.x).abs()) > width * 0.2
    {
        return None;
    }
    Some((lo, hi))
}

pub(super) fn constrain(curves: &mut LipCurves, points: &[Option<Vec3>]) -> bool {
    let samples: Vec<_> = curves
        .xs
        .iter()
        .zip(&curves.edge_a)
        .zip(&curves.edge_b)
        .map(|((&x, &(y, z)), &(v, w))| (x, (y + v) * 0.5, (z + w) * 0.5, (y - v).hypot(z - w)))
        .collect();
    let Some((lo, hi)) = span(points, &samples) else {
        return false;
    };
    let keep = curves.xs[lo]..=curves.xs[hi];
    for d in &mut curves.diagnostics {
        if !keep.contains(&d.x) {
            d.gap = None;
            d.swapped = false;
            d.same_chain = false;
        }
    }
    fn trim<T>(v: &mut Vec<T>, lo: usize, hi: usize) {
        v.truncate(hi + 1);
        v.drain(..lo);
    }
    trim(&mut curves.xs, lo, hi);
    trim(&mut curves.edge_a, lo, hi);
    trim(&mut curves.edge_b, lo, hi);
    trim(&mut curves.seed_head, lo, hi);
    trim(&mut curves.seed_jaw, lo, hi);
    true
}

#[test]
fn guard_outer_lips_and_reject_bad_guides() {
    let mut p = [None; 10];
    p[6] = Some(-Vec3::Z * 0.2);
    p[9] = Some(Vec3::Z * 0.2);
    p[7] = Some(Vec3::X);
    p[8] = Some(-Vec3::X);
    let mut s: Vec<_> = (-5..=5).map(|i| (i as f32 * 0.2, 0., 0., 0.1)).collect();
    s[0].3 = 0.9;
    assert_eq!(span(&p, &s), Some((1, 10)));
    p[7] = Some(Vec3::X * 0.85);
    assert_eq!(span(&p, &s), Some((1, 9)));
    s[5].3 = 0.9;
    assert_eq!(span(&p, &s), None);
    s[5].3 = 0.1;
    p[9] = Some(Vec3::NAN);
    assert_eq!(span(&p, &s), None);
    p[9] = None;
    assert_eq!(span(&p, &s), None);
}
