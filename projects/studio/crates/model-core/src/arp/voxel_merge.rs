// SPDX-License-Identifier: GPL-2.0-or-later
//! Blender v5.2.3 BLI_kdtree.hh, bmo_removedoubles.cc. All vertices selected, no keep set.
use super::PolyMesh;
use glam::Vec3;
use std::collections::HashSet;

fn balance(ids: &mut [usize], p: &[Vec3], axis: usize) {
    if ids.len() < 2 {
        return;
    }
    let mid = ids.len() / 2;
    let (mut left, mut right) = (0, ids.len() - 1);
    while right > left {
        let pivot = p[ids[right]][axis];
        let (mut i, mut j) = (left, right);
        loop {
            while p[ids[i]][axis] < pivot {
                i += 1;
            }
            j -= 1;
            while j > left && p[ids[j]][axis] > pivot {
                j -= 1;
            }
            if i >= j {
                break;
            }
            ids.swap(i, j);
            i += 1;
        }
        ids.swap(i, right);
        if i >= mid {
            right = i - 1;
        }
        if i <= mid {
            left = i + 1;
        }
    }
    balance(&mut ids[..mid], p, (axis + 1) % 3);
    balance(&mut ids[mid + 1..], p, (axis + 1) % 3);
}

struct Search<'a> {
    p: &'a [Vec3],
    taken: &'a [usize],
    radius: f32,
    center: Vec3,
}
impl Search<'_> {
    fn visit(&self, ids: &[usize], axis: usize, found: &mut Vec<usize>) {
        if ids.is_empty() {
            return;
        }
        let mid = ids.len() / 2;
        let i = ids[mid];
        let v = self.p[i];
        let left = self.center[axis] - self.radius <= v[axis];
        let right = self.center[axis] + self.radius >= v[axis];
        if left
            && right
            && self.taken[i] == usize::MAX
            && self.center.distance_squared(v) <= self.radius * self.radius
        {
            found.push(i);
        }
        // The Blender stack visits the right subtree first.
        if right {
            self.visit(&ids[mid + 1..], (axis + 1) % 3, found);
        }
        if left {
            self.visit(&ids[..mid], (axis + 1) % 3, found);
        }
    }
}

fn targets(p: &[Vec3], radius: f32) -> Vec<usize> {
    let mut ids: Vec<_> = (0..p.len()).collect();
    balance(&mut ids, p, 0);
    let mut taken = vec![usize::MAX; p.len()];
    let mut cluster = Vec::new();
    for &i in &ids {
        if taken[i] != usize::MAX {
            continue;
        }
        cluster.clear();
        Search {
            p,
            taken: &taken,
            radius,
            center: p[i],
        }
        .visit(&ids, 0, &mut cluster);
        // kdtree_calc_duplicates_cb explicitly appends the origin after the range search.
        cluster.push(i);
        let mut best = i;
        if cluster.len() == 2 {
            best = best.min(cluster[0]);
        } else {
            let center = cluster.iter().fold(Vec3::ZERO, |s, &j| s + p[j]) / cluster.len() as f32;
            let mut d = center.distance_squared(p[i]);
            for &j in &cluster {
                let test = center.distance_squared(p[j]);
                if test < d || (test == d && j < best) {
                    best = j;
                    d = test;
                }
            }
        }
        for &j in &cluster {
            taken[j] = best;
        }
    }
    taken
}

fn face_key(f: &[u32]) -> [u32; 4] {
    let mut key = [u32::MAX; 4];
    let start = f.iter().enumerate().min_by_key(|&(_, v)| v).unwrap().0;
    let reverse = f[(start + 1) % f.len()] > f[(start + f.len() - 1) % f.len()];
    for i in 0..f.len() {
        key[i] = f[(start + if reverse { f.len() - i } else { i }) % f.len()];
    }
    key
}

fn weld(mesh: &mut PolyMesh, radius: f32) {
    let dest = targets(&mesh.vertices, radius);
    // editmesh_tools.cc uses weld_verts(use_centroid=true). Accumulate survivor first.
    let mut counts = vec![1u32; dest.len()];
    for (i, &j) in dest.iter().enumerate() {
        if i != j {
            let duplicate = mesh.vertices[i];
            mesh.vertices[j] += duplicate;
            counts[j] += 1;
        }
    }
    for (p, count) in mesh.vertices.iter_mut().zip(counts) {
        if count > 1 {
            *p *= 1.0 / count as f32;
        }
    }
    let mut map = vec![0; dest.len()];
    let mut n = 0;
    for (i, &j) in dest.iter().enumerate() {
        if i == j {
            map[i] = n as u32;
            mesh.vertices[n] = mesh.vertices[i];
            n += 1;
        }
    }
    if n == dest.len() {
        return;
    }
    mesh.vertices.truncate(n);
    let changed = |f: &[u32]| f.iter().any(|&i| dest[i as usize] != i as usize);
    let mut existing = HashSet::new();
    for f in &mesh.faces {
        if !changed(f) {
            existing.insert(face_key(f));
        }
    }
    mesh.faces.retain_mut(|f| {
        if changed(f) {
            let mut mapped = [0u32; 4];
            let mut len = 0;
            for i in 0..f.len() {
                let v = dest[f[i] as usize];
                if v == dest[f[(i + 1) % f.len()] as usize] {
                    continue;
                }
                if mapped[..len].contains(&(v as u32)) {
                    return false;
                }
                mapped[len] = v as u32;
                len += 1;
            }
            if len < 3 || !existing.insert(face_key(&mapped[..len])) {
                return false;
            }
            f.clear();
            f.extend_from_slice(&mapped[..len]);
        }
        for v in f {
            *v = map[*v as usize];
        }
        true
    });
}

// auto_rig.py 14511–14533. Python keeps the threshold in double precision.
pub(super) fn reduce(mesh: &mut PolyMesh, extent: f32) -> Vec<[usize; 2]> {
    let mut threshold = f64::from(extent) / 1000.;
    let mut steps = Vec::new();
    while mesh.faces.len() > 70_000 && steps.len() < 40 {
        let before = mesh.faces.len();
        weld(mesh, threshold as f32);
        let count = mesh.faces.len();
        let removed = before - count;
        threshold *= if count < 100_000 && removed > 30_000 {
            1.06
        } else if count < 120_000 && removed > 30_000 {
            1.15
        } else if count > 200_000 && removed < 500 {
            4.
        } else {
            1.3
        };
        steps.push([mesh.vertices.len(), count]);
    }
    steps
}

#[test]
#[ignore = "diagnostic: needs ARP_SHARP_TOPOLOGY and associated bone data"]
fn sharp_reference_sources() -> anyhow::Result<()> {
    use crate::arp::{bind_heat::*, bind_heat_fixture::*, pipeline_fixture::build_case_rig};
    let path = std::path::PathBuf::from(std::env::var("ARP_SHARP_TOPOLOGY")?);
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    let bones: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.with_file_name("sharp-bones.json"))?)?;
    let input = pipeline_default();
    let mut rig = build_case_rig(&input);
    let mut prep = prepare_heat_bind(
        &mut rig,
        input["rig_scale"].as_f64().unwrap() as f32,
        BindHeatOptions {
            improve_hips: true,
            improve_heels: true,
        },
    );
    for (i, (name, h, t)) in prep.bones.iter_mut().enumerate() {
        let b = &bones[&*name];
        let peak = h.distance(vec3(&b[0])).max(t.distance(vec3(&b[1])));
        if peak > 0.0 {
            eprintln!("{name} endpoints {peak}");
        }
        *h = vec3(&b[0]);
        *t = vec3(&b[1]);
        for (p, q) in prep.bbone_points[i]
            .iter_mut()
            .zip(b[3].as_array().into_iter().flatten())
        {
            let delta = p.distance(vec3(q));
            if delta > 0.0 {
                eprintln!("{name} spline {delta}");
            }
            *p = vec3(q);
        }
        if let Some(last) = prep.bbone_points[i].last_mut() {
            *last = *t;
        }
    }
    let pts: Vec<_> = data["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(vec3)
        .collect();
    let tris: Vec<[u32; 3]> = serde_json::from_value(data["triangles"].clone())?;
    let got = heat_weights(&pts, &tris, &prep)?;
    let rows: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.with_file_name("sharp-14594.json"))?)?;
    assert_rows(
        "reference heat",
        &mesh_rows(&got),
        &fixture_rows(&serde_json::json!({"weights":rows})),
    );
    Ok(())
}

#[test]
#[ignore = "requires ARP_SHARP_TOPOLOGY capture"]
fn sharp_topology_matches_blender() -> anyhow::Result<()> {
    let src: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/bind_sharp_high_fixture.json"
    ))?;
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(std::env::var("ARP_SHARP_TOPOLOGY")?)?)?;
    let points = |v: &serde_json::Value| {
        serde_json::from_value::<Vec<[f32; 3]>>(v.clone())
            .unwrap()
            .into_iter()
            .map(Vec3::from_array)
            .collect::<Vec<_>>()
    };
    let base = PolyMesh::new(
        points(&src["mesh"]["vertices"]),
        serde_json::from_value(src["mesh"]["triangles"].clone())?,
    );
    let (mut mesh, info) = super::voxelize_sharp(&base, 8)?;
    eprintln!(
        "{:?}",
        reduce(&mut mesh, info.original_dimensions.max_element())
    );
    let expected = points(&data["points"]);
    let faces: Vec<Vec<u32>> = serde_json::from_value(data["faces"].clone())?;
    let tris: Vec<[u32; 3]> = serde_json::from_value(data["triangles"].clone())?;
    let actual = mesh.triangles();
    eprintln!(
        "point diffs {} face diffs {} tri diffs {}",
        mesh.vertices
            .iter()
            .zip(&expected)
            .filter(|(a, b)| a != b)
            .count(),
        mesh.faces
            .iter()
            .zip(&faces)
            .filter(|(a, b)| a != b)
            .count(),
        actual.iter().zip(&tris).filter(|(a, b)| a != b).count()
    );
    assert_eq!(mesh.vertices.len(), expected.len());
    for (i, (a, b)) in mesh.vertices.iter().zip(expected).enumerate() {
        assert_eq!(*a, b, "point {i}");
    }
    assert_eq!(mesh.faces.len(), faces.len());
    for (i, (a, b)) in mesh.faces.iter().zip(faces).enumerate() {
        assert_eq!(a, &b, "face {i}");
    }
    assert_eq!(actual.len(), tris.len());
    for (i, (a, b)) in actual.iter().zip(tris).enumerate() {
        assert_eq!(a, &b, "tri {i}");
    }
    Ok(())
}

#[cfg(all(test, arp_openvdb))]
#[test]
#[ignore = "needs ARP_VDB_LARGE Blender capture"]
fn merge_matches_blender() -> anyhow::Result<()> {
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(std::env::var("ARP_VDB_LARGE")?)?)?;
    let points = |k: &str| {
        serde_json::from_value::<Vec<[f32; 3]>>(data[k].clone())
            .unwrap()
            .into_iter()
            .map(Vec3::from_array)
            .collect::<Vec<_>>()
    };
    let base = PolyMesh::new(
        points("vertices"),
        serde_json::from_value(data["triangles"].clone())?,
    );
    let (mut mesh, _) = super::openvdb::remesh(&base, 9)?;
    let steps = reduce(&mut mesh, 2.);
    assert_eq!(serde_json::json!(steps), data["steps"]);
    let expected = points("points");
    assert_eq!(mesh.vertices.len(), expected.len());
    for (i, (a, b)) in mesh.vertices.iter().zip(expected).enumerate() {
        assert_eq!(*a, b, "vertex {i}");
    }
    let faces: Vec<Vec<u32>> = serde_json::from_value(data["faces"].clone())?;
    assert_eq!(mesh.faces.len(), faces.len());
    for (i, (a, b)) in mesh.faces.iter().zip(faces).enumerate() {
        assert_eq!(a, &b, "face {i}");
    }
    Ok(())
}
