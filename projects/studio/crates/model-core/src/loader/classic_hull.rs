//! FaceIt create_facial_hull: Bullet fan order, Blender join_triangles, MEDIAN_POINT scale.
use super::Vec3;
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
type Tri = [usize; 3];
unsafe extern "C" {
    fn mbs_hull_faces(xyz: *const f32, count: i32, out: *mut i32, capacity: i32) -> i32;
}
fn fans(points: &[Vec3]) -> Result<Vec<Tri>> {
    ensure!(
        points.len() == 72 && points.iter().all(|v| v.is_finite()),
        "经典凸包需要 72 个有效点"
    );
    let lo = points.iter().copied().reduce(Vec3::min).unwrap();
    let hi = points.iter().copied().reduce(Vec3::max).unwrap();
    ensure!(
        (hi - lo).is_finite() && (hi - lo).min_element() > 0.,
        "degenerate face hull"
    );
    let xyz: Vec<_> = points.iter().map(|v| v.to_array()).collect();
    let mut out = [[0i32; 3]; 140];
    // SAFETY: tightly packed xyz triples, capacity in triangles, no pointers retained.
    let n = unsafe { mbs_hull_faces(xyz.as_ptr().cast(), 72, out.as_mut_ptr().cast(), 140) };
    ensure!((4..=140).contains(&n), "degenerate face hull");
    let rows = &out[..n as usize];
    ensure!(
        rows.iter().flatten().all(|i| (0..72).contains(i)),
        "invalid hull index"
    );
    Ok(rows.iter().map(|t| t.map(|i| i as usize)).collect())
}
// Blender bmo_join_triangles: 40 degree face and shape limits, topology influence zero.
fn score([a, b, c, d]: [Vec3; 4]) -> Option<f32> {
    let limit = 40_f32.to_radians();
    let edges = [b - a, c - b, d - c, a - d];
    let mut area = [0.; 2];
    let mut normals = [Vec3::ZERO; 4];
    let mut corners = 0.;
    for i in 0..4 {
        let u = edges[i];
        let v = edges[(i + 1) % 4];
        let change = (u.angle_between(v) - std::f32::consts::FRAC_PI_2).abs();
        if change > limit {
            return None;
        }
        corners += change;
        let cross = u.cross(v);
        area[i % 2] += cross.length();
        normals[i] = cross.try_normalize()?;
    }
    let face = normals[0].angle_between(normals[2]);
    if face > limit {
        return None;
    }
    Some(
        (face + normals[1].angle_between(normals[3]) + corners) / std::f32::consts::TAU
            + (1. - area[0].min(area[1]) / area[0].max(area[1])),
    )
}
fn join(points: &[Vec3], mut faces: Vec<Tri>) -> Vec<Tri> {
    let mut seen = BTreeMap::new();
    let mut pairs = vec![];
    for (i, &[a, b, c]) in faces.iter().enumerate() {
        for [u, v, w] in [[a, b, c], [b, c, a], [c, a, b]] {
            if let Some(&(j, z)) = seen.get(&(v, u)) {
                let q = [v, w, u, z];
                if let Some(error) = score(q.map(|k| points[k])) {
                    pairs.push((error, i, j, q));
                }
            }
            seen.insert((u, v), (i, w));
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used = vec![false; faces.len()];
    for (_, i, j, q) in pairs {
        if used[i] || used[j] {
            continue;
        }
        used[i] = true;
        used[j] = true;
        // The joined loop begins at the first surviving edge of the second triangle.
        let first = faces[i].into_iter().find(|&k| k != q[2]).unwrap();
        if first == q[1] {
            let [a, b, c, d] = q;
            faces[i] = [b, c, d];
            faces[j] = [b, d, a];
        }
    }
    faces
}
fn closest(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0. && d2 <= 0. {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0. && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0. && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && d4 >= d3 && d5 >= d6 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let inv = (va + vb + vc).recip();
    a + ab * (vb * inv) + ac * (vc * inv)
}
pub(super) fn classify(points: &[Vec3], vertices: &[Vec3]) -> Result<Vec<f64>> {
    let raw = fans(points)?;
    let ids: BTreeSet<_> = raw.iter().flatten().copied().collect();
    let center = ids.iter().map(|&i| points[i]).sum::<Vec3>() / ids.len() as f32;
    #[cfg(test)]
    if std::env::var_os("MBS_AUDIT_BIND").is_some() {
        let lookup: Vec<_> = ids.iter().copied().collect();
        let remap = |t: Tri| t.map(|i| lookup.binary_search(&i).unwrap());
        ensure!(lookup.len() >= 4, "insufficient hull vertices");
        let path = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?)
            .join("scratch")
            .join(format!(
                "{}.surface-tri.json",
                std::env::var("FACEIT_ATTACHMENT_MODEL")?
            ));
        let original: Vec<Tri> = serde_json::from_slice(&std::fs::read(path)?)?;
        let canonical = |mut t: Tri| {
            let min = t.iter().min().unwrap();
            let n = t.iter().position(|v| v == min).unwrap();
            t.rotate_left(n);
            t
        };
        let expected: BTreeSet<_> = original.into_iter().map(canonical).collect();
        let actual: BTreeSet<_> = join(points, raw.clone())
            .into_iter()
            .map(remap)
            .map(canonical)
            .collect();
        ensure!(
            actual == expected && actual.len() == raw.len(),
            "FaceIt hull triangle mismatch"
        );
        eprintln!(
            "HULL {} vertices, {} oriented triangles matched",
            ids.len(),
            actual.len()
        );
    }
    let faces = join(points, raw);
    let mut surface = vec![];
    for t in faces {
        let tri = t.map(|i| center + (points[i] - center) * Vec3::new(2., 1.1, 1.2));
        let [a, b, c] = tri;
        let Some(normal) = (b - a).cross(c - a).try_normalize() else {
            continue;
        };
        surface.push((tri, normal));
    }
    ensure!(
        surface.len() >= 4 && surface.iter().any(|(t, n)| n.dot(t[0] - center) > 0.),
        "degenerate face hull"
    );
    let limit = 0.05f32.to_radians().sin();
    Ok(vertices
        .iter()
        .map(|&p| {
            let mut best = f32::INFINITY;
            let mut dot = 0.;
            for &(tri, n) in &surface {
                let offset = closest(p, tri) - p;
                let distance = offset.length_squared();
                if distance < best {
                    best = distance;
                    dot = offset.dot(n);
                }
            }
            if dot > limit * best.sqrt() { 1. } else { 0. }
        })
        .collect())
}

#[test]
fn bullet_fans_and_scale() -> Result<()> {
    let mut p = [Vec3::ZERO; 72];
    assert!(fans(&p).is_err());
    for i in 0..8 {
        p[i] = Vec3::new(
            if i & 1 == 0 { -1. } else { 1. },
            if i & 2 == 0 { -1. } else { 1. },
            if i & 4 == 0 { -1. } else { 1. },
        );
    }
    let tris = fans(&p)?;
    assert_eq!(tris.len(), 12);
    assert!(tris.iter().all(|&[a, b, c]| a != b && b != c && c != a));
    if std::env::var_os("MBS_AUDIT_BIND").is_none() {
        assert_eq!(
            classify(
                &p,
                &[Vec3::ZERO, Vec3::X * 1.9, Vec3::Y * 1.2, Vec3::Z * 1.3]
            )?,
            [1., 1., 0., 0.]
        );
    }
    Ok(())
}
#[test]
fn joined_quad_uses_surviving_edge() {
    let p = [Vec3::ZERO, Vec3::X, Vec3::new(1., 1., 0.02), Vec3::Y];
    assert_eq!(join(&p, vec![[2, 3, 0], [1, 2, 0]]), [[1, 3, 0], [1, 2, 3]]);
}
