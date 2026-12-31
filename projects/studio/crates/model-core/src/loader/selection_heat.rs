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
    // meshlaplacian.cc 269–282 inserts H before every triangle contribution.
    let rows = surface_with_sources(vertices, faces, true, |rows| {
        let ids: Vec<_> = faces.iter().flatten().map(|&i| i as u32).collect();
        let tree = crate::correction::mesh::Mesh::new((vertices, &ids));
        for (row, &p) in rows.iter_mut().zip(vertices) {
            super::source(row, p, &bones, &tree, true);
        }
    });
    #[cfg(test)]
    eprintln!("heat rows {:?}", timer.elapsed());
    #[cfg(test)]
    if let Some(path) = std::env::var_os("ARP_PROXY_BEFORE_HEAT") {
        let output = std::path::Path::new(&path).join(format!("heat-{}.json", rows.len()));
        let records: Vec<_> = rows
            .iter()
            .map(|row| (row.heat, row.diag, &row.neighbors))
            .collect();
        serde_json::to_writer(
            std::io::BufWriter::new(std::fs::File::create_new(output)?),
            &records,
        )?;
    }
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
    surface_with_sources(v, faces, false, |_| {})
}

// Blender math_vector.cc angle_v3v3v3 and angle_normalized_v3v3.
fn obtuse_corner(points: [Vec3; 3]) -> Option<usize> {
    (0..3).find(|&i| {
        let unit = |v: Vec3| if v.length_squared() > 1e-35 { v.normalize() } else { Vec3::ZERO };
        let a = unit(points[i] - points[(i + 1) % 3]);
        let b = unit(points[i] - points[(i + 2) % 3]);
        let angle = if a.dot(b) >= 0.0 {
            2.0 * (a.distance(b) * 0.5).min(1.0).asin()
        } else {
            std::f32::consts::PI - 2.0 * (a.distance(-b) * 0.5).min(1.0).asin()
        };
        angle > std::f32::consts::FRAC_PI_2
    })
}

#[test]
fn arp_obtuse_area_survives_cotangent_cutoff() {
    // Binary-exact lengths isolate angle classification from cyclic cross-product rounding.
    let unit = 1.0 / 8192.0;
    let vertices = [Vec3::ZERO, Vec3::X * (2.0 * unit), Vec3::new(-unit, unit, 0.0)];
    let size = vertices[1].cross(vertices[2]).length();
    assert!(size > 0.0 && size < f32::EPSILON);
    for tri in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        let rows = surface_with_sources(&vertices, &[tri], true, |_| {});
        assert_eq!(rows[0].area, f64::from(size * 0.5));
        assert_eq!(rows[1].area, f64::from(size * 0.25));
        assert_eq!(rows[2].area, rows[1].area);
    }
}

fn surface_with_sources(v: &[Vec3], faces: &[[usize; 3]], arp: bool, init: impl FnOnce(&mut [Row])) -> Vec<Row> {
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
        // Blender tests the angle independently of the FLT_EPSILON cotangent cutoff.
        let obtuse = if arp { obtuse_corner([a, b, c]) } else { None };
        for i in 0..3 {
            let area = if let Some(corner) = obtuse {
                size * if corner == i { 0.5 } else { 0.25 }
            } else if !arp && cot.iter().any(|&x| x < 0.) {
                size * if cot[i] < 0. { 0.5 } else { 0.25 }
            } else {
                (weighted[(i + 1) % 3] + weighted[(i + 2) % 3]) * 0.25
            };
            let r = &mut rows[ids[i]];
            r.area = f64::from(r.area as f32 + area);
        }
        terms.push(cot);
    }
    init(&mut rows);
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
        fn arp_heat_solve(
            n: i32,
            bones: i32,
            count: i32,
            rows: *const i32,
            cols: *const i32,
            values: *const f64,
            rhs: *mut f64,
        ) -> i32;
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
        let size = n.try_into()?;
        let columns = bones.len().try_into()?;
        let count = values.len().try_into()?;
        let (r, c, v, b) = (ri.as_ptr(), ci.as_ptr(), values.as_ptr(), rhs.as_mut_ptr());
        if allow_qr {
            face_heat_solve(size, columns, count, r, c, v, b, 1)
        } else {
            arp_heat_solve(size, columns, count, r, c, v, b)
        }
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
