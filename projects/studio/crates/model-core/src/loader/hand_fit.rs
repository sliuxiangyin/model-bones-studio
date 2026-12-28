//! Move back-projected surface landmarks to the interior of the finger before
//! constructing the bind pose. Never modify the cached detector output.
use crate::hand_bones::HandPoints;
use glam::Vec3;

/// Intersect the entire line with the local skin. A unique pair of hits is
/// required: an open surface or overlapping fingers give no reliable thickness.
fn chord(center: Vec3, axis: Vec3, faces: &[[Vec3; 3]], scale: f32) -> Option<Vec3> {
    let mut hits = Vec::new();
    for &[a, b, c] in faces {
        let u = b - a;
        let v = c - a;
        let cross = axis.cross(v);
        let det = u.dot(cross);
        if det.abs() <= scale * scale * 1e-9 {
            continue;
        }
        let offset = center - a;
        let s = offset.dot(cross) / det;
        let q = offset.cross(u);
        let t = axis.dot(q) / det;
        if s < -1e-5 || t < -1e-5 || s + t > 1.00001 {
            continue;
        }
        let d = v.dot(q) / det;
        if d.abs() < scale {
            hits.push(d);
        }
    }
    hits.sort_by(f32::total_cmp);
    hits.dedup_by(|a, b| (*a - *b).abs() < scale * 1e-4);
    let [lo, hi] = hits.as_slice() else {
        return None;
    };
    let width = hi - lo;
    if !(0.10 * scale..=scale).contains(&width) || *lo > width * 0.15 || *hi < -width * 0.15 {
        return None;
    }
    Some(center + axis * ((lo + hi) * 0.5))
}

pub(super) fn center_joints(hand: &mut HandPoints, positions: &[Vec3], triangles: &[[u32; 3]]) {
    let original = hand.points;
    let palm = (original[5] - original[0]).cross(original[17] - original[0]);
    let Some(normal) = palm.try_normalize() else {
        return;
    };
    let reach = original
        .iter()
        .map(|p| p.distance(original[0]))
        .fold(0.0, f32::max);
    let limit = (1.4 * reach).powi(2);
    let faces: Vec<_> = triangles
        .iter()
        .filter(|t| {
            t.iter()
                .any(|&v| positions[v as usize].distance_squared(original[0]) < limit)
        })
        .map(|t| t.map(|v| positions[v as usize]))
        .collect();
    if let Some(wrist) = chord(original[0], normal, &faces, reach * 0.45) {
        hand.points[0] = wrist;
    }
    for base in (1..=17).step_by(4) {
        let length = original[base].distance(original[base + 3]);
        if !length.is_finite() || length <= f32::EPSILON {
            continue;
        }
        let mut fitted = [Vec3::ZERO; 4];
        let mut valid = true;
        for j in 0..4 {
            let p = original[base + j];
            let axis = (original[base + (j + 1).min(3)]
                - original[(base + j).saturating_sub(1).max(base)])
            .normalize_or_zero();
            let lateral = normal.cross(axis).normalize_or_zero();
            let depth = if base == 1 && j < 2 {
                normal
            } else {
                axis.cross(lateral)
            };
            let scale = length * if base == 1 && j == 0 { 0.8 } else { 0.5 };
            let Some(mid) = chord(p, depth, &faces, scale) else {
                // At the cap a line can be tangent. Reuse the previous offset
                // only for the terminal marker (not a rotation pivot).
                if j == 3 {
                    fitted[j] = p + (fitted[j - 1] - original[base + j - 1]);
                } else {
                    valid = false;
                }
                break;
            };
            // A lateral cut can cross the entire palm at the base. Do not
            // use it there or let it select an adjacent finger.
            fitted[j] = if j > 0 {
                chord(mid, lateral, &faces, scale * 0.78).unwrap_or(mid)
            } else {
                mid
            };
        }
        // Reject the whole fit on inconsistent samples. This keeps a bad hit
        // from producing a new kink at one joint.
        if valid
            && (0..3).all(|j| {
                let before = original[base + j + 1] - original[base + j];
                let after = fitted[j + 1] - fitted[j];
                before.dot(after) > 0.60 * before.length_squared()
                    && after.length() < 1.4 * before.length()
            })
        {
            hand.points[base..base + 4].copy_from_slice(&fitted);
        }
    }
    // Correcting just one side of a sparse hand can tilt the palm plane.
    // Never let a partial fit reverse the original flexion direction.
    let raw = HandPoints { points: original };
    if raw.dorsal_normal().is_some_and(|before| {
        hand.dorsal_normal()
            .is_none_or(|after| before.dot(after) < 0.7)
    }) {
        hand.points = original;
    }
}
