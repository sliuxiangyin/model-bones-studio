//! Offline face-only Bone Heat candidate. Independent of the four-slot SHA skin.
#[path = "jaw_hull.rs"]
mod jaw_hull;
use super::{
    faceit_weights::{ROOT_BONE, is_part_bone},
    rig_fit::PlacedRig,
};
use crate::correction::mesh;
use anyhow::{Result, ensure};
use glam::Vec3;
use serde::Deserialize;
use std::collections::BTreeMap;
#[cfg(test)]
use std::{fs, path::Path};

#[derive(Deserialize, PartialEq)]
struct Bone {
    name: String,
    head: [f32; 3],
    tail: [f32; 3],
    deform: bool,
    removed: bool,
}
#[cfg(test)]
#[derive(Deserialize)]
struct Rig {
    bones: Vec<Bone>,
}

#[derive(Default, Clone)]
struct Row {
    normal: Vec3,
    area: f64,
    neighbors: Vec<(usize, f64)>,
    sources: Vec<usize>,
    heat: f64,
    diag: f64,
}

#[path = "selection_heat.rs"]
mod selection_heat;
#[path = "selection_transfer.rs"]
pub(crate) mod selection_transfer;
pub use selection_transfer::BindModifier;
#[path = "classic_bind.rs"]
mod classic_bind;
pub use classic_bind::bind_classic_head;
pub(crate) use classic_bind::{bind_secondary, prepare_head};

fn surface(v: &[Vec3], faces: &[[usize; 3]]) -> Vec<Row> {
    let mut rows = vec![Row::default(); v.len()];
    let mut edges = BTreeMap::<(usize, usize), (f64, usize)>::new();
    for &ids in faces {
        let [a, b, c] = ids.map(|i| v[i]);
        let cross = (b - a).cross(c - a);
        let size = cross.length();
        if size <= 1e-15 {
            continue;
        }
        let mut cot = [0.; 3];
        let mut sq = [0.; 3];
        for i in 0..3 {
            let (p, j, k) = (ids[i], ids[(i + 1) % 3], ids[(i + 2) % 3]);
            rows[p].normal += cross / size;
            cot[i] = ((v[j] - v[p]).dot(v[k] - v[p]) / size) as f64;
            sq[i] = v[j].distance_squared(v[k]) as f64;
            let edge = edges.entry((j.min(k), j.max(k))).or_default();
            edge.0 += cot[i];
            edge.1 += 1;
        }
        for i in 0..3 {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            rows[ids[i]].area += if cot.iter().any(|&x| x < 0.) {
                size as f64 * if cot[i] < 0. { 0.5 } else { 0.25 }
            } else {
                (cot[j] * sq[j] + cot[k] * sq[k]) * 0.25
            };
        }
    }
    for ((i, j), (sum, count)) in edges {
        // Nonnegative stencil keeps the iterative system positive on non-manifold edges.
        let w = sum / count as f64;
        if w > 0. {
            rows[i].neighbors.push((j, w));
            rows[j].neighbors.push((i, w));
        }
    }
    rows
}

fn source(row: &mut Row, p: Vec3, bones: &[Bone], tree: &mesh::Mesh, selection: bool) {
    let normal = row.normal.normalize_or_zero();
    let mut best = f32::INFINITY;
    let distances: Vec<_> = bones
        .iter()
        .map(|bone| {
            let a = Vec3::from(bone.head);
            let axis = Vec3::from(bone.tail) - a;
            let t = ((p - a).dot(axis) / axis.length_squared().max(1e-30)).clamp(0., 1.);
            let d = if selection {
                p - if t == 1. {
                    Vec3::from(bone.tail)
                } else {
                    a + axis * t
                }
            } else {
                p - a - axis * t
            };
            let len = d.length();
            let dunit = if len > 0. { d * (1. / len) } else { Vec3::ZERO };
            let cosine = dunit.dot(normal);
            let dist = len / (0.5 * (cosine + 1.001));
            best = best.min(dist);
            (dist, d)
        })
        .collect();
    for (i, (dist, d)) in distances.into_iter().enumerate() {
        if dist > best * 1.0001 {
            continue;
        }
        let len = d.length();
        let mut blocked = false;
        if selection && len > 0. {
            let ray = -d * (1. - 2e-5);
            blocked = tree.front_occluded(p - d * 1e-5, ray);
        } else if len > 0. {
            tree.line(p, -d / len, len, |t, dot| {
                blocked |= dot < -1e-5 && t > len * 1e-5 && t < len * (1. - 1e-5);
            });
        }
        if !blocked {
            row.sources.push(i);
        }
    }
    if selection {
        let count = row.sources.len() as f32;
        let d = best.max(1e-4);
        let h = count / (d * d);
        row.diag += f64::from(h);
        row.heat = if count > 0. {
            f64::from(h * count.recip())
        } else {
            0.
        };
        return;
    }
    // Multiply the equation by 2*area to obtain a symmetric system.
    row.heat = 2. * row.area / (best.max(1e-4) as f64).powi(2);
    row.diag = row.neighbors.iter().map(|x| x.1).sum::<f64>() + row.heat * row.sources.len() as f64;
    if row.diag == 0. {
        row.diag = 1.;
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
// Compact once for the repeated matrix products. Preserve each row's summation order.
struct Diffusion {
    offsets: Vec<usize>,
    edges: Vec<(usize, f64)>,
    diag: Vec<f64>,
}
impl Diffusion {
    fn new(rows: &[Row]) -> Self {
        let mut offsets = vec![0];
        let mut edges = Vec::new();
        for row in rows {
            edges.extend_from_slice(&row.neighbors);
            offsets.push(edges.len());
        }
        Self {
            offsets,
            edges,
            diag: rows.iter().map(|s| s.diag).collect(),
        }
    }
}

// Jacobi-preconditioned conjugate gradients. Unseeded components stay zero.
fn diffuse(rows: &[Row], matrix: &Diffusion, bone: usize) -> Result<Vec<f64>> {
    let mut r: Vec<_> = rows
        .iter()
        .map(|s| {
            if s.sources.contains(&bone) {
                s.heat
            } else {
                0.
            }
        })
        .collect();
    let mut x = vec![0.; rows.len()];
    let mut ap = x.clone();
    let mut p: Vec<_> = rows.iter().zip(&r).map(|(s, y)| y / s.diag).collect();
    let mut rz = dot(&r, &p);
    let tol = rz * 1e-18;
    if rz == 0. {
        return Ok(x);
    }
    for _ in 0..3000 {
        for (i, range) in matrix.offsets.windows(2).enumerate() {
            let neighbors = &matrix.edges[range[0]..range[1]];
            ap[i] = matrix.diag[i] * p[i] - neighbors.iter().map(|&(j, w)| p[j] * w).sum::<f64>();
        }
        let alpha = rz / dot(&p, &ap);
        ensure!(
            alpha.is_finite() && alpha > 0.,
            "invalid diffusion step for bone {bone}"
        );
        let mut next = 0.;
        for (i, &diag) in matrix.diag.iter().enumerate() {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            next += r[i] * r[i] / diag;
        }
        if next <= tol {
            return Ok(x);
        }
        for (i, &diag) in matrix.diag.iter().enumerate() {
            p[i] = r[i] / diag + (next / rz) * p[i];
        }
        rz = next;
    }
    anyhow::bail!("heat failed to converge for bone {bone}")
}

/// Sparse, untruncated weights in welded vertex order.
pub type Weights = Vec<Vec<(String, f64)>>;

/// Input coordinates must share the same SHA frame. No reference weights or matrices are read.
pub fn bind(
    v: &[Vec3],
    triangles: &[[u32; 3]],
    rig: &PlacedRig,
    points: &[Vec3],
) -> Result<Weights> {
    let bones: Vec<_> = rig
        .bones
        .iter()
        .filter(|b| b.deform && !b.removed && !is_part_bone(&b.name))
        .map(|b| Bone {
            name: b.name.clone(),
            head: b.head,
            tail: b.tail,
            deform: b.deform,
            removed: b.removed,
        })
        .collect();
    let f: Vec<_> = triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    ensure!(
        !v.is_empty() && v.len() <= u32::MAX as usize && v.iter().all(|p| p.is_finite()),
        "invalid shell"
    );
    ensure!(
        !f.is_empty() && f.iter().flatten().all(|&i| i < v.len()),
        "invalid triangle indices"
    );
    ensure!(
        points.len() == 72 && points.iter().all(|p| p.is_finite()),
        "expected 72 finite landmarks"
    );
    ensure!(
        bones.iter().any(|b| b.name == ROOT_BONE) && bones.len() > 1,
        "missing face root or controls"
    );
    let mut names = std::collections::BTreeSet::new();
    ensure!(
        bones.iter().all(|b| b.deform
            && !b.removed
            && names.insert(&b.name)
            && Vec3::from(b.head).is_finite()
            && Vec3::from(b.tail).is_finite()),
        "invalid bone palette"
    );
    // Side guides are applied later by jaw_native::band. Keep only the last unmodified skin.
    struct Cached {
        mesh: Vec<Vec3>,
        triangles: Vec<[u32; 3]>,
        bones: Vec<Bone>,
        marks: Vec<Vec3>,
        skin: Weights,
    }
    static LAST: std::sync::Mutex<Option<Cached>> = std::sync::Mutex::new(None);
    if let Ok(cache) = LAST.lock()
        && let Some(c) = cache.as_ref()
        && c.marks == points
        && c.bones == bones
        && c.mesh == v
        && c.triangles == triangles
    {
        eprintln!("[Rust 八点嘴型] 复用热扩散权重");
        return Ok(c.skin.clone());
    }
    let mut weights = solve(v, &f, &bones)?;
    jaw_hull::apply(points, v, &f, &mut weights)?;
    let skin = smooth_skin(&weights, &f);
    let entry = Cached {
        mesh: v.to_vec(),
        triangles: triangles.to_vec(),
        bones,
        marks: points.to_vec(),
        skin: skin.clone(),
    };
    if let Ok(mut cache) = LAST.lock() {
        *cache = Some(entry);
    }
    Ok(skin)
}

// Smart Bind's final BONE_DEFORM pass, factor 0.5, one synchronous iteration.
fn smooth_skin(weights: &Weights, faces: &[[usize; 3]]) -> Weights {
    let adj = adjacency(weights.len(), faces);
    smooth_neighbors(weights, &adj)
}

type Neighbors = std::collections::BTreeSet<usize>;
fn adjacency(count: usize, faces: &[[usize; 3]]) -> Vec<Neighbors> {
    let mut adj = vec![Neighbors::new(); count];
    for face in faces {
        for &i in face {
            adj[i].extend(face.iter().copied().filter(|&j| i != j));
        }
    }
    adj
}

#[path = "selection_smooth.rs"]
mod selection_smooth;
use selection_smooth::expand_selection;

fn smooth_neighbors(weights: &Weights, adj: &[Neighbors]) -> Weights {
    adj.iter()
        .enumerate()
        .map(|(i, neighbors)| {
            if neighbors.is_empty()
                || (weights[i].len() == 1
                    && weights[i][0].0 == ROOT_BONE
                    && neighbors.iter().all(|&j| weights[j] == weights[i]))
            {
                return weights[i].clone();
            }
            let mut sums = BTreeMap::<&str, f64>::new();
            for &j in neighbors {
                for (name, w) in &weights[j] {
                    *sums.entry(name.as_str()).or_default() += w;
                }
            }
            for value in sums.values_mut() {
                *value /= neighbors.len() as f64;
            }
            for (name, w) in &weights[i] {
                *sums.entry(name.as_str()).or_default() += w;
            }
            sums.into_iter()
                .map(|(name, w)| (name.to_owned(), w * 0.5))
                .collect()
        })
        .collect()
}

#[test]
fn smooth_uses_unique_neighbors_and_preserves_mass() {
    let w = vec![
        vec![("a".into(), 1.)],
        vec![("b".into(), 1.)],
        vec![("a".into(), 1.)],
        vec![("b".into(), 1.)],
    ];
    let out = smooth_skin(&w, &[[0, 1, 2], [2, 1, 0]]);
    assert_eq!(out[0], vec![("a".into(), 0.75), ("b".into(), 0.25)]);
    assert_eq!(out[3], w[3]);
    assert!(
        out.iter()
            .all(|row| row.iter().map(|x| x.1).sum::<f64>() == 1.)
    );
}

// Each bone has an independent right-hand side. Merge in palette order, never completion order.
fn diffuse_all(rows: &[Row], matrix: &Diffusion, count: usize) -> Result<Vec<Vec<f64>>> {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        thread,
    };
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(12)
        .min(count);
    let next = AtomicUsize::new(0);
    let mut columns = vec![Vec::new(); count];
    thread::scope(|scope| -> Result<()> {
        let mut handles = Vec::new();
        for _ in 0..workers {
            handles.push(thread::Builder::new().spawn_scoped(scope, || -> Result<_> {
                let mut batch = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= count {
                        break;
                    }
                    batch.push((i, diffuse(rows, matrix, i)?));
                }
                Ok(batch)
            })?);
        }
        for handle in handles {
            for (i, column) in handle
                .join()
                .map_err(|_| anyhow::anyhow!("热扩散线程异常"))??
            {
                columns[i] = column;
            }
        }
        Ok(())
    })?;
    Ok(columns)
}

/// Blender `ARMATURE_AUTO` Bone Heat 原始列解（每展开骨段一列、f32），供 ARP 身体
/// `HEAT_MAP` 绑定按 Blender bbone 语义合成组权重。输入坐标即 Blender 世界空间。
pub(crate) fn auto_heat_columns<'a>(
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    segments: impl IntoIterator<Item = (&'a str, Vec3, Vec3)>,
) -> Result<Vec<Vec<f32>>> {
    ensure!(
        vertices.iter().all(|p| p.is_finite()),
        "invalid heat vertices"
    );
    ensure!(
        triangles
            .iter()
            .flatten()
            .all(|&i| (i as usize) < vertices.len()),
        "invalid heat triangles"
    );
    let faces: Vec<[usize; 3]> = triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    selection_heat::auto_raw_columns(vertices, &faces, segments)
}

/// Smart Bind secondary mesh. No face hull or face-root fallback on this selection.
pub(crate) fn bind_selection(
    v: &[Vec3],
    triangles: &[[u32; 3]],
    segments: &[(&str, Vec3, Vec3)],
) -> Result<Weights> {
    ensure!(
        !v.is_empty() && v.iter().all(|p| p.is_finite()),
        "invalid selection vertices"
    );
    ensure!(
        !triangles.is_empty() && triangles.iter().flatten().all(|&i| (i as usize) < v.len()),
        "invalid selection triangles"
    );
    let faces: Vec<_> = triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    let weights = selection_heat::auto_weights(v, &faces, segments.iter().copied())?;
    #[cfg(test)]
    selection_heat::compare_stage("auto", &weights)?;
    let adj = adjacency(weights.len(), &faces);
    let expanded = expand_selection(&weights, &adj, segments);
    #[cfg(test)]
    selection_heat::compare_stage("expanded", &expanded)?;
    let mut result = smooth_neighbors(&expanded, &adj);
    for (_, weight) in result.iter_mut().flatten() {
        *weight = weight.min(1.);
    }
    #[cfg(test)]
    selection_heat::compare_stage("transfer", &result)?;
    // The modifier needs the unnormalized source rows before NEAREST transfer.
    Ok(result)
}

fn heat_rows(v: &[Vec3], f: &[[usize; 3]], bones: &[Bone], signed: bool) -> Vec<Row> {
    let mut rows = if signed {
        selection_heat::surface(v, f)
    } else {
        surface(v, f)
    };
    let ids: Vec<_> = f.iter().flatten().map(|&i| i as u32).collect();
    let tree = mesh::Mesh::new((v, &ids));
    for (s, &p) in rows.iter_mut().zip(v) {
        source(s, p, bones, &tree, signed);
    }
    rows
}

fn solve(v: &[Vec3], f: &[[usize; 3]], bones: &[Bone]) -> Result<Weights> {
    let rows = heat_rows(v, f, bones, false);
    let matrix = Diffusion::new(&rows);
    let mut result: Weights = vec![vec![]; v.len()];
    for (b, column) in bones.iter().zip(diffuse_all(&rows, &matrix, bones.len())?) {
        for (row, x) in result.iter_mut().zip(column) {
            ensure!(x.is_finite(), "invalid weight on {}", b.name);
            if x > 0.025 {
                row.push((b.name.clone(), if x < 0.05 { 2. * x - 0.05 } else { x }));
            }
        }
    }
    let mut fallback = 0;
    for row in &mut result {
        if row.is_empty() {
            fallback += 1;
            row.push(("DEF-face".into(), 1.));
        }
        let z: f64 = row.iter().map(|x| x.1).sum();
        for x in row.iter_mut() {
            x.1 /= z;
        }
        ensure!(
            (row.iter().map(|x| x.1).sum::<f64>() - 1.).abs() < 1e-8,
            "invalid normalized heat weights"
        );
    }
    eprintln!(
        "{} vertices, {} sources (bones), {} seeded vertices, {} fallback",
        v.len(),
        bones.len(),
        rows.iter()
            .filter(|r| !r.sources.is_empty() && r.area > 0.)
            .count(),
        fallback
    );
    Ok(result)
}

#[test]
fn heat_components() {
    let v = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
    let bones = ["a", "b"].map(|s| Bone {
        name: s.into(),
        head: [0., 0., -1.],
        tail: [0., 0., -0.5],
        deform: true,
        removed: false,
    });
    let w = solve(&v, &[[0, 1, 2], [1, 1, 2]], &bones).unwrap();
    for row in &w[..3] {
        assert_eq!(row.len(), 2);
        assert!((row[0].1 - 0.5).abs() < 1e-7);
    }
    assert_eq!(w[3][0].0, "DEF-face");
    assert!(
        solve(&v, &[], &[])
            .unwrap()
            .iter()
            .all(|r| r[0].0 == "DEF-face")
    );
}

#[test]
#[ignore = "requires local jaw frames and fitted rigs"]
fn heat_assets() -> anyhow::Result<()> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../workspace");
    let workspace = if std::env::var_os("MODEL_BONES_JAW_UI_FIXTURE").is_some() {
        workspace.join("tests/jaw-ui")
    } else {
        workspace
    };
    let root = workspace.join("tests/mouth5-guide");
    for name in ["role-1_export", "nren-12_preview"] {
        let read = |suffix: &str| fs::read(root.join(format!("{name}.{suffix}.json")));
        let (frames, f): (Vec<Vec<[f32; 3]>>, Vec<[usize; 3]>) =
            serde_json::from_slice(&read("glb")?)?;
        let m: Vec<usize> = serde_json::from_slice(&read("glb.map")?)?;
        assert_eq!(m.len(), frames[0].len());
        let mut v = vec![Vec3::NAN; 1 + m.iter().max().unwrap()];
        for (&id, &p) in m.iter().zip(&frames[0]) {
            v[id] = Vec3::from(p);
        }
        assert!(v.iter().all(|p| p.is_finite()));
        let f: Vec<_> = f.iter().map(|t| t.map(|i| m[i])).collect();
        let variant = std::env::var("MODEL_BONES_HEAT_TRIAL").unwrap_or_default();
        let (input, suffix) = match variant.as_str() {
            "" => (
                workspace
                    .join("models")
                    .join(name)
                    .join("rig/faceit-rig.json"),
                "",
            ),
            "reference" => (root.join(format!("{name}.ref-rig.json")), "-reference"),
            "corners" => (root.join(format!("{name}.corners-rig.json")), "-corners"),
            _ => anyhow::bail!("unknown heat trial {variant}"),
        };
        let mut rig: Rig = serde_json::from_slice(&fs::read(&input)?)?;
        rig.bones.retain(|b| {
            b.deform
                && !b.removed
                && !b.name.starts_with("DEF-teeth")
                && !b.name.starts_with("DEF-tongue")
        });
        assert!(rig.bones.iter().any(|b| b.name == "DEF-face"));
        let mut w = solve(&v, &f, &rig.bones)?;
        fs::write(
            root.join(format!("{name}.heat{suffix}-raw.json")),
            serde_json::to_vec(&w)?,
        )?;
        if variant.is_empty() && std::env::var_os("MODEL_BONES_PAIRED_EYES").is_some() {
            let mut paired = w.clone();
            jaw_hull::gate(
                &root
                    .join("models")
                    .join(name)
                    .join("annotations/faceit-landmarks.json"),
                Some(&input),
                &v,
                &f,
                &mut paired,
            )?;
            fs::write(
                root.join(format!("{name}.heat-paired.json")),
                serde_json::to_vec(&paired)?,
            )?;
        }
        jaw_hull::gate(
            &root
                .join("models")
                .join(name)
                .join("annotations/faceit-landmarks.json"),
            None,
            &v,
            &f,
            &mut w,
        )?;
        fs::write(
            root.join(format!("{name}.heat{suffix}.json")),
            serde_json::to_vec(&w)?,
        )?;
    }
    Ok(())
}
