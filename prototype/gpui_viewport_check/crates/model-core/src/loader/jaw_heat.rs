//! Test-only Bone Heat experiment, based on Blender v5.2.3 meshlaplacian.cc.
//! Reuse the private correction BVH without exposing a production API.
#[path = "jaw_hull.rs"]
mod jaw_hull;
#[path = "../correction/mesh.rs"]
#[allow(dead_code)]
mod mesh;
use glam::Vec3;
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Deserialize)]
struct Bone {
    name: String,
    head: [f32; 3],
    tail: [f32; 3],
    deform: bool,
    removed: bool,
}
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
        let w = (sum / count as f64).max(0.);
        if w > 0. {
            rows[i].neighbors.push((j, w));
            rows[j].neighbors.push((i, w));
        }
    }
    rows
}

fn source(row: &mut Row, p: Vec3, bones: &[Bone], tree: &mesh::Mesh) {
    let normal = row.normal.normalize_or_zero();
    let mut best = f32::INFINITY;
    let distances: Vec<_> = bones
        .iter()
        .map(|bone| {
            let a = Vec3::from(bone.head);
            let axis = Vec3::from(bone.tail) - a;
            let d =
                p - a - axis * ((p - a).dot(axis) / axis.length_squared().max(1e-30)).clamp(0., 1.);
            let dist = 2. * d.length() / (1.001 + normal.dot(d.normalize_or_zero()));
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
        if len > 0. {
            tree.line(p, -d / len, len, |t, dot| {
                blocked |= dot < -1e-5 && t > len * 1e-5 && t < len * (1. - 1e-5);
            });
        }
        if !blocked {
            row.sources.push(i);
        }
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
// Jacobi-preconditioned conjugate gradients. Unseeded components stay zero.
fn diffuse(rows: &[Row], bone: usize) -> Vec<f64> {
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
        return x;
    }
    for _ in 0..3000 {
        for (i, s) in rows.iter().enumerate() {
            ap[i] = s.diag * p[i] - s.neighbors.iter().map(|&(j, w)| p[j] * w).sum::<f64>();
        }
        let alpha = rz / dot(&p, &ap);
        assert!(alpha.is_finite() && alpha > 0.);
        let mut next = 0.;
        for (i, s) in rows.iter().enumerate() {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            next += r[i] * r[i] / s.diag;
        }
        if next <= tol {
            return x;
        }
        for (i, s) in rows.iter().enumerate() {
            p[i] = r[i] / s.diag + (next / rz) * p[i];
        }
        rz = next;
    }
    panic!("heat failed to converge for bone {bone}")
}

type Weights = Vec<Vec<(String, f64)>>;
fn solve(v: &[Vec3], f: &[[usize; 3]], bones: &[Bone]) -> Weights {
    let mut rows = surface(v, f);
    let ids: Vec<_> = f.iter().flatten().map(|&i| i as u32).collect();
    let tree = mesh::Mesh::new((v, &ids));
    for (s, &p) in rows.iter_mut().zip(v) {
        source(s, p, bones, &tree);
    }
    let mut result: Weights = vec![vec![]; v.len()];
    for (i, b) in bones.iter().enumerate() {
        for (row, x) in result.iter_mut().zip(diffuse(&rows, i)) {
            assert!(x.is_finite());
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
        assert!((row.iter().map(|x| x.1).sum::<f64>() - 1.).abs() < 1e-8);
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
    result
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
    let w = solve(&v, &[[0, 1, 2], [1, 1, 2]], &bones);
    for row in &w[..3] {
        assert_eq!(row.len(), 2);
        assert!((row[0].1 - 0.5).abs() < 1e-7);
    }
    assert_eq!(w[3][0].0, "DEF-face");
    assert!(solve(&v, &[], &[]).iter().all(|r| r[0].0 == "DEF-face"));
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
        let mut w = solve(&v, &f, &rig.bones);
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
