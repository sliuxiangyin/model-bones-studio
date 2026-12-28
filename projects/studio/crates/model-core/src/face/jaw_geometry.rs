//! Shared welded-shell queries for calibration and lip correction.
use anyhow::{Result, ensure};
use glam::DVec3 as V;
use std::collections::BTreeSet;

pub(super) fn nearest_five(v: &[V], point: V) -> [usize; 5] {
    let mut ids: Vec<_> = (0..v.len()).collect();
    let cmp = |i: &usize, j: &usize| {
        v[*i]
            .distance_squared(point)
            .total_cmp(&v[*j].distance_squared(point))
            .then(i.cmp(j))
    };
    ids.select_nth_unstable_by(4, cmp);
    ids[..5].sort_unstable_by(cmp);
    std::array::from_fn(|i| ids[i])
}

pub(super) fn edges(
    v: &[V],
    faces: &[[usize; 3]],
    keep: impl Fn(V, f64) -> bool,
) -> Result<Vec<[usize; 2]>> {
    let mut result = BTreeSet::new();
    for &[a, b, c] in faces {
        ensure!(a.max(b).max(c) < v.len(), "triangle outside welded shell");
        for (i, j) in [(a, b), (b, c), (c, a)] {
            if i != j && keep((v[i] + v[j]) * 0.5, v[i].distance(v[j])) {
                result.insert([i.min(j), i.max(j)]);
            }
        }
    }
    Ok(result.into_iter().collect())
}
