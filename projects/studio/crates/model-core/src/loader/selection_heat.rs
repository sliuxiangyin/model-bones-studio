//! Blender meshlaplacian.cc ARMATURE_AUTO with one Eigen factorization per mesh.
use super::{Bone, Row, Weights};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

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

/// `ARMATURE_AUTO` 原始列解（不缩放坐标、不过滤/不 remap），供 ARP `HEAT_MAP`
/// 按 Blender bbone 语义合成组权重；返回每个骨段一列（列内为顶点顺序的 f32 解）。
pub(super) fn auto_raw_columns<'a>(
    vertices: &[Vec3],
    faces: &[[usize; 3]],
    segments: impl IntoIterator<Item = (&'a str, Vec3, Vec3)>,
) -> Result<Vec<Vec<f32>>> {
    let mut bones = Vec::new();
    for (name, head, tail) in segments {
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
    ensure!(vertices.iter().all(|p| p.is_finite()), "绑定坐标溢出");
    #[cfg(test)]
    let timer = std::time::Instant::now();
    let rows = super::heat_rows(vertices, faces, &bones, true);
    #[cfg(test)]
    eprintln!("heat rows {:?}", timer.elapsed());
    let rhs = solve_columns(&rows, &bones, false).map_err(|err| {
        if err.is::<SingularHeat>() {
            err.context("ARP 骨热 SparseLU 分解失败，请调整体素分辨率或检查参与绑定的网格")
        } else {
            err
        }
    })?;
    #[cfg(test)]
    eprintln!("heat solve {:?}", timer.elapsed());
    let n = vertices.len();
    Ok((0..bones.len())
        .map(|b| (0..n).map(|i| rhs[b * n + i] as f32).collect())
        .collect())
}

#[derive(Debug)]
pub(super) struct SingularHeat;
impl std::fmt::Display for SingularHeat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("热扩散矩阵分解失败")
    }
}
impl std::error::Error for SingularHeat {}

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
        let size = (a - b).cross(b - c).length();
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

/// 解出每个骨段一列的原始解（`rhs[b * n + i]`），不筛选不 remap。
fn solve_columns(rows: &[Row], bones: &[Bone], allow_qr: bool) -> Result<Vec<f64>> {
    unsafe extern "C" {
        fn face_heat_solve(
            n: i32,
            bones: i32,
            count: i32,
            rows: *const i32,
            cols: *const i32,
            values: *const f64,
            rhs: *mut f64,
            allow_qr: i32,
        ) -> i32;
    }
    let n = rows.len();
    ensure!(n > 0 && !bones.is_empty(), "热扩散缺少顶点或骨段");
    let mut rhs = vec![
        0.;
        n.checked_mul(bones.len())
            .ok_or_else(|| anyhow::anyhow!("热扩散矩阵过大"))?
    ];
    let (mut ri, mut ci, mut values) = (Vec::new(), Vec::new(), Vec::new());
    for (i, r) in rows.iter().enumerate() {
        for &b in &r.sources {
            rhs[b * n + i] = r.heat;
        }
        for (j, x) in std::iter::once((i, r.diag)).chain(r.neighbors.iter().map(|&(j, w)| (j, -w)))
        {
            ensure!(j < n, "热扩散顶点越界");
            ri.push(i32::try_from(i)?);
            ci.push(i32::try_from(j)?);
            values.push(x);
        }
    }
    // SAFETY: triplets have equal lengths, bounded indices and rhs holds n values per bone.
    let code = unsafe {
        face_heat_solve(
            n.try_into()?,
            bones.len().try_into()?,
            values.len().try_into()?,
            ri.as_ptr(),
            ci.as_ptr(),
            values.as_ptr(),
            rhs.as_mut_ptr(),
            i32::from(allow_qr),
        )
    };
    if code == 1 {
        return Err(SingularHeat.into());
    }
    ensure!(code == 0, "热扩散最小二乘求解失败 {code}");
    Ok(rhs)
}

// meshlaplacian.cc heat_limit_weight rounds t before rescaling. Algebraically
// reducing this to 2*x - 0.05 changes comparisons during lid expansion.
fn heat_limit_weight(x: f32) -> f32 {
    if x < 0.025 {
        0.
    } else if x < 0.05 {
        let t = (x - 0.025) / (0.05 - 0.025);
        t * 0.05
    } else {
        x
    }
}

#[test]
fn heat_remap_keeps_blender_intermediate_rounding() {
    assert_eq!(heat_limit_weight(0.025), 0.);
    assert_eq!(heat_limit_weight(0.04), 0.03);
    assert_eq!(heat_limit_weight(0.05), 0.05);
    assert_eq!(heat_limit_weight(0.8), 0.8);
}

pub(super) fn solve_signed(rows: &[Row], bones: &[Bone]) -> Result<Weights> {
    let n = rows.len();
    let rhs = solve_columns(rows, bones, true)?;
    // Preserve the raw sum until both smooth passes and transfer have finished.
    Ok((0..n)
        .map(|i| {
            (0..bones.len())
                .map(|b| rhs[b * n + i])
                .zip(bones)
                .filter_map(|(x, b)| {
                    let weight = heat_limit_weight(x as f32);
                    (weight > 0.).then(|| (b.name.clone(), f64::from(weight)))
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
