//! Small secondary meshes can have an indefinite cotangent system at open seams.
//! Eliminate low-degree vertices first, sharing the factorization across all sources.
use super::{Bone, Row, Weights};
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;

/// Smart Bind scales both mesh and rig before ARMATURE_AUTO. Keep the raw
/// rows unnormalized for the separate head and secondary mesh postprocessing.
pub(super) fn auto_weights<'a>(
    vertices: &[Vec3],
    faces: &[[usize; 3]],
    segments: impl IntoIterator<Item = (&'a str, Vec3, Vec3)>,
) -> Result<Weights> {
    let scale = |p: Vec3| p * 100.;
    let mut bones = Vec::new();
    for (name, head, tail) in segments {
        let (head, tail) = (scale(head), scale(tail));
        ensure!(
            head.is_finite() && tail.is_finite() && head != tail,
            "无效绑定骨段 {name}"
        );
        bones.push(Bone {
            name: name.into(),
            head: head.to_array(),
            tail: tail.to_array(),
            deform: true,
            removed: false,
        });
    }
    ensure!(!bones.is_empty(), "缺少绑定骨段");
    let world: Vec<_> = vertices.iter().copied().map(scale).collect();
    ensure!(world.iter().all(|p| p.is_finite()), "绑定坐标溢出");
    let rows = super::heat_rows(&world, faces, &bones, true);
    solve_signed(&rows, &bones)
}

// Round each triangle contribution in f32 before sparse accumulation. Multiplying
// the completed row by its area loses the original diagonal rounding at seams.
pub(super) fn surface(v: &[Vec3], faces: &[[usize; 3]]) -> Vec<Row> {
    let mut rows = vec![Row::default(); v.len()];
    let mut counts = BTreeMap::new();
    let edge = |a: usize, b: usize| (a.min(b), a.max(b));
    let mut terms = Vec::with_capacity(faces.len());
    for &ids in faces {
        let [a, b, c] = ids.map(|i| v[i]);
        let normal = (a - b).cross(b - c).normalize_or_zero();
        let size = (b - a).cross(c - a).length();
        let mut cot = [0f32; 3];
        let mut weighted = [0f32; 3];
        for i in 0..3 {
            let (p, j, k) = (ids[i], ids[(i + 1) % 3], ids[(i + 2) % 3]);
            rows[p].normal += normal;
            *counts.entry(edge(j, k)).or_insert(0usize) += 1;
            let (u, w) = (v[j] - v[p], v[k] - v[p]);
            let cross = u.cross(w).length();
            if cross > f32::EPSILON {
                cot[i] = u.dot(w) / cross;
            }
            let len = v[j].distance(v[k]);
            weighted[i] = cot[i] * (len * len);
        }
        for i in 0..3 {
            let area = if cot.iter().any(|&x| x < 0.) {
                size * if cot[i] < 0. { 0.5 } else { 0.25 }
            } else {
                (weighted[(i + 1) % 3] + weighted[(i + 2) % 3]) * 0.25
            };
            let r = &mut rows[ids[i]];
            r.area = f64::from(r.area as f32 + area);
        }
        terms.push(cot);
    }
    let mut edges = vec![BTreeMap::new(); v.len()];
    for (&ids, cot) in faces.iter().zip(terms) {
        for i in 0..3 {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let p = ids[i];
            let r = &mut rows[p];
            let scale = if r.area > 0. { 0.5 / r.area as f32 } else { 0. };
            let a = cot[k] / counts[&edge(p, ids[j])] as f32;
            let b = cot[j] / counts[&edge(p, ids[k])] as f32;
            r.diag += f64::from((a + b) * scale);
            for (q, x) in [(ids[j], a), (ids[k], b)] {
                if q != p {
                    *edges[p].entry(q).or_insert(0.) += f64::from(x * scale);
                }
            }
        }
    }
    for (r, links) in rows.iter_mut().zip(edges) {
        r.neighbors = links.into_iter().collect();
    }
    rows
}

pub(super) fn solve_signed(rows: &[Row], bones: &[Bone]) -> Result<Weights> {
    let mut edges: Vec<BTreeMap<usize, f64>> = rows
        .iter()
        .map(|r| r.neighbors.iter().map(|&(j, w)| (j, -w)).collect())
        .collect();
    let mut diag: Vec<_> = rows.iter().map(|r| r.diag).collect();
    let mut rhs = vec![vec![0.; bones.len()]; rows.len()];
    let mut queue = BTreeSet::new();
    for (i, r) in rows.iter().enumerate() {
        for &b in &r.sources {
            rhs[i][b] = r.heat;
        }
        queue.insert((edges[i].len(), i));
    }
    let mut order = Vec::with_capacity(rows.len());
    while let Some((_, i)) = queue.pop_first() {
        let pivot = diag[i];
        ensure!(
            pivot.is_finite() && pivot.abs() > 1e-14,
            "绑定热扩散主元退化 {i}"
        );
        let neighbors = std::mem::take(&mut edges[i]);
        let source = rhs[i].clone();
        for (&j, &a) in &neighbors {
            queue.remove(&(edges[j].len(), j));
            let reverse = edges[j]
                .remove(&i)
                .ok_or_else(|| anyhow::anyhow!("缺少反向系数 {j} {i}"))?;
            let factor = reverse / pivot;
            diag[j] -= factor * a;
            for (x, b) in rhs[j].iter_mut().zip(&source) {
                *x -= factor * b;
            }
            for (&k, &b) in &neighbors {
                if k != j {
                    *edges[j].entry(k).or_default() -= factor * b;
                }
            }
            queue.insert((edges[j].len(), j));
        }
        order.push((i, neighbors));
    }
    for (i, neighbors) in order.into_iter().rev() {
        for b in 0..bones.len() {
            let sum = neighbors.iter().map(|(&j, &a)| a * rhs[j][b]).sum::<f64>();
            rhs[i][b] = (rhs[i][b] - sum) / diag[i];
            ensure!(rhs[i][b].is_finite(), "热扩散结果无效");
        }
    }
    // Preserve the raw sum until both smooth passes and transfer have finished.
    Ok(rhs
        .into_iter()
        .map(|row| {
            row.into_iter()
                .zip(bones)
                .filter_map(|(x, b)| {
                    let x = x as f32;
                    (x > 0.025).then(|| {
                        (
                            b.name.clone(),
                            if x < 0.05 {
                                (2. * x - 0.05) as f64
                            } else {
                                x as f64
                            },
                        )
                    })
                })
                .collect()
        })
        .collect())
}

#[cfg(test)]
pub(super) fn compare_stage(stage: &str, weights: &Weights) -> Result<()> {
    let Some(prefix) = std::env::var_os("FACEIT_STAGE_PREFIX") else {
        return Ok(());
    };
    #[derive(serde::Deserialize)]
    struct Snapshot {
        rows: Vec<BTreeMap<String, f64>>,
    }
    let reference: Snapshot = serde_json::from_slice(&std::fs::read(format!(
        "{}-{stage}.json",
        prefix.to_string_lossy()
    ))?)?;
    ensure!(weights.len() == reference.rows.len());
    let mut errors = Vec::new();
    for (i, (row, mut expected)) in weights.iter().zip(reference.rows).enumerate() {
        for (name, w) in row {
            *expected.entry(name.clone()).or_default() -= w;
        }
        let peak = expected.values().fold(0f64, |p, v| p.max(v.abs()));
        errors.push((peak, i));
    }
    errors.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!(
        "{stage}: worst {:?}, median {}, >1e-5 {}",
        errors.last(),
        errors[errors.len() / 2].0,
        errors.iter().filter(|e| e.0 > 1e-5).count()
    );
    Ok(())
}
