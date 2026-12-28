//! Classic main mesh binding in the common Studio coordinate frame.
use super::{
    BindModifier, Neighbors, PlacedRig, ROOT_BONE, Weights, adjacency, is_part_bone, jaw_hull,
    selection_heat, smooth_neighbors,
};
#[cfg(test)]
use super::{Bone, heat_rows};
use anyhow::{Result, ensure};
use glam::Vec3;
use std::collections::BTreeSet;

// Compare against faceit_reference.py MBS_TRACE_LIDS snapshots before baking.
#[cfg(test)]
fn audit_weights(stage: &str, rows: &Weights) -> Result<()> {
    use std::{collections::BTreeMap, env, fs, path::PathBuf};
    if env::var_os("MBS_AUDIT_BIND").is_none() {
        return Ok(());
    }
    let name = env::var("FACEIT_ATTACHMENT_MODEL")?;
    let path = PathBuf::from(env::var("FACEIT_SNAPSHOT")?)
        .join("scratch")
        .join(format!("{name}.{stage}.json"));
    let truth: Vec<BTreeMap<String, f64>> = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(truth.len() == rows.len(), "{stage} vertex count mismatch");
    let mut errors = Vec::new();
    for (i, (row, expected)) in rows.iter().zip(&truth).enumerate() {
        let actual: BTreeMap<_, _> = row.iter().map(|(key, w)| (key, *w)).collect();
        let mut peak = (0., "", 0., 0.);
        for key in expected.keys().chain(actual.keys().copied()) {
            if stage == "skin.522" && key != ROOT_BONE {
                continue;
            }
            let a = actual.get(key).copied().unwrap_or_default();
            let b = expected.get(key).copied().unwrap_or_default();
            ensure!(a.is_finite() && b.is_finite(), "{stage} invalid weight");
            if (a - b).abs() > peak.0 {
                peak = ((a - b).abs(), key.as_str(), a, b);
            }
        }
        if peak.0 >= 1e-5 {
            errors.push((peak, i));
        }
    }
    errors.sort_by(|a, b| b.0.0.total_cmp(&a.0.0));
    eprintln!(
        "AUDIT {stage} count={} worst={:?}",
        errors.len(),
        &errors[..errors.len().min(3)]
    );
    Ok(())
}

/// Use the applied neutral rig and its evaluated modifier, never the animation pose.
pub fn bind_classic_head(
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    rig: &PlacedRig,
    points: &[Vec3],
    modifier: &BindModifier,
) -> Result<Weights> {
    Ok(prepare_head(vertices, triangles, rig, points, modifier)?.0)
}

pub(crate) fn prepare_head(
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    rig: &PlacedRig,
    points: &[Vec3],
    modifier: &BindModifier,
) -> Result<(Weights, Weights)> {
    ensure!(
        !vertices.is_empty() && vertices.iter().all(|p| p.is_finite()),
        "头壳顶点无效"
    );
    ensure!(
        !triangles.is_empty()
            && triangles
                .iter()
                .flatten()
                .all(|&i| (i as usize) < vertices.len()),
        "头壳索引无效"
    );
    ensure!(points.len() == 72, "经典绑定需要 72 点");
    let mut names = BTreeSet::new();
    let mut bones = Vec::new();
    for b in rig
        .bones
        .iter()
        .filter(|b| b.deform && !b.removed && !is_part_bone(&b.name))
    {
        ensure!(
            names.insert(b.name.as_str()) && modifier.channels.contains_key(&b.name),
            "头壳绑定骨无效 {}",
            b.name
        );
        bones.push((b.name.as_str(), Vec3::from(b.head), Vec3::from(b.tail)));
    }
    ensure!(
        names.contains(ROOT_BONE) && names.len() > 1,
        "缺少面部根骨或变形骨"
    );
    let faces: Vec<_> = triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    let neighbors = adjacency(vertices.len(), &faces);
    let mut inside: Vec<_> = jaw_hull::classic_inside(points, vertices)?
        .into_iter()
        .map(|w| w > 0.)
        .collect();
    keep_main_island(&mut inside, &neighbors);
    #[cfg(test)]
    if std::env::var_os("MBS_AUDIT_BIND").is_some() {
        let mask: Weights = inside
            .iter()
            .map(|&v| {
                if v {
                    vec![]
                } else {
                    vec![(ROOT_BONE.into(), 1.)]
                }
            })
            .collect();
        audit_weights("skin.522", &mask)?;
    }
    let mut weights = selection_heat::auto_weights(vertices, &faces, bones)?;
    #[cfg(test)]
    audit_weights("skin.503", &weights)?;
    lock_face_root(
        &mut weights,
        &inside,
        &smoothing_order(vertices.len(), &faces),
    );
    let smoothed = smooth_neighbors(&weights, &neighbors);
    #[cfg(test)]
    {
        audit_weights("skin.541", &weights)?;
        audit_weights("skin.552", &smoothed)?;
    }
    Ok((modifier.transfer(vertices, &smoothed)?, weights))
}

// FaceIt smart_bind defaults to AUTO for secondary meshes (bind_operators.py
// 30, 393–407). Only after bone heat does it remove the non-lid groups.
pub(crate) fn bind_secondary(
    rig: &PlacedRig,
    transfer: Option<(&[Vec3], &Weights)>,
    lashes: bool,
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    modifier: &BindModifier,
) -> Result<Weights> {
    ensure!(
        !vertices.is_empty() && vertices.iter().all(|v| v.is_finite()),
        "睫毛转移输入无效"
    );
    ensure!(
        !triangles.is_empty()
            && triangles
                .iter()
                .flatten()
                .all(|&i| (i as usize) < vertices.len()),
        "睫毛三角形无效"
    );
    let bones = rig
        .bones
        .iter()
        .filter(|b| b.deform && !b.removed && !is_part_bone(&b.name))
        .map(|b| (b.name.as_str(), Vec3::from(b.head), Vec3::from(b.tail)));
    let faces: Vec<_> = triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    // FaceIt _transfer_weights uses NEAREST before global smoothing, preserving raw mass.
    let source: Weights = if let Some((head, rows)) = transfer {
        ensure!(head.len() == rows.len(), "面部主体与权重数量不一致");
        super::selection_transfer::TransferGeometry {
            evaluated: head,
            queries: vertices,
        }
        .indices()?
        .into_iter()
        .map(|i| rows[i].clone())
        .collect()
    } else {
        match selection_heat::auto_weights(vertices, &faces, bones) {
            Ok(weights) => weights,
            // FaceIt keeps the unweighted secondary object when ARMATURE_AUTO fails.
            Err(e) if e.is::<selection_heat::SingularHeat>() => {
                return Ok(vec![Vec::new(); vertices.len()]);
            }
            Err(e) => return Err(e),
        }
    };
    // AUTO parents the duplicate to the rig. TRANSFER retains the object's resize round trip.
    let auto;
    let modifier = if transfer.is_some() {
        modifier
    } else {
        auto = BindModifier {
            source_world: glam::Mat4::IDENTITY,
            target_world: modifier.target_world,
            armature_world: modifier.armature_world,
            channels: modifier.channels.clone(),
        };
        &auto
    };
    if !lashes {
        let mut smooth = smooth_neighbors(&source, &adjacency(vertices.len(), &faces));
        for (_, weight) in smooth.iter_mut().flatten() {
            *weight = weight.min(1.);
        }
        return modifier.transfer_lid_groups(vertices, &smooth);
    }
    #[cfg(test)]
    audit_weights(&format!("{}.422", source.len()), &source)?;
    finish_lashes(&source, vertices, triangles, modifier)
}

fn finish_lashes(
    source: &Weights,
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    modifier: &BindModifier,
) -> Result<Weights> {
    let mut lids = BTreeSet::new();
    for side in ["L", "R"] {
        for row in ["T", "B"] {
            for suffix in ["", ".001", ".002", ".003"] {
                lids.insert(format!("DEF-lid.{row}.{side}{suffix}"));
            }
        }
    }
    let rows: Weights = source
        .iter()
        .map(|row| {
            row.iter()
                .filter(|(n, _)| lids.contains(n))
                .cloned()
                .collect()
        })
        .collect();
    let faces: Vec<_> = triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    let adj = adjacency(vertices.len(), &faces);
    let expanded = super::selection_smooth::expand_groups(
        &rows,
        &smoothing_order(vertices.len(), &faces),
        lids.iter().map(String::as_str),
    );
    let mut smooth = smooth_neighbors(&expanded, &adj);
    for (_, weight) in smooth.iter_mut().flatten() {
        *weight = weight.min(1.);
    }
    #[cfg(test)]
    {
        audit_weights(&format!("{}.432", source.len()), &expanded)?;
        audit_weights(&format!("{}.smooth", source.len()), &smooth)?;
    }
    // FaceIt bind_operators.py 422–431 removes non-lid groups without filling gaps.
    modifier.transfer_lid_groups(vertices, &smooth)
}

// FaceIt 2.3.62 leaves the duplicated hull active in edit mode. The head
// receives the island selection, not the hull's select_less/select_more.
fn keep_main_island(inside: &mut [bool], adj: &[Neighbors]) {
    let mut largest = Vec::new();
    let mut max_size = 0;
    for seed in 0..inside.len() {
        if !std::mem::take(&mut inside[seed]) {
            continue;
        }
        let mut island = vec![seed];
        let mut cursor = 0;
        while cursor < island.len() {
            for &j in &adj[island[cursor]] {
                if std::mem::take(&mut inside[j]) {
                    island.push(j);
                }
            }
            cursor += 1;
        }
        // FaceIt removes only islands strictly smaller than the largest.
        if island.len() > max_size {
            max_size = island.len();
            largest.clear();
        }
        if island.len() == max_size {
            largest.extend(island);
        }
    }
    for i in largest {
        inside[i] = true;
    }
}

// Blender 5.2 mesh_calc_edges: first occurrence, previous corner first,
// then stable buckets by low endpoint. Float sums affect the next pass's < test.
fn smoothing_order(count: usize, faces: &[[usize; 3]]) -> Vec<Vec<usize>> {
    let mut adj = vec![Vec::new(); count];
    for &[a, b, c] in faces {
        for (i, j) in [(c, a), (a, b), (b, c)] {
            if i != j && !adj[i].contains(&j) {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    // The reference Blender host uses eight partitions for large meshes.
    if faces.len() >= 1000 {
        for (i, row) in adj.iter_mut().enumerate() {
            row.sort_by_key(|&j| i.min(j) & 7);
        }
    }
    adj
}

fn smooth_root(inside: &[bool], adj: &[Vec<usize>], mut observe: impl FnMut(&[f32])) -> Vec<f32> {
    let mut root: Vec<f32> = inside.iter().map(|&v| if v { 0. } else { 1. }).collect();
    let mut next = root.clone();
    for _ in 0..10 {
        for (i, neighbors) in adj.iter().enumerate() {
            if neighbors.is_empty() {
                continue;
            }
            let mut sum = 0.;
            let mut mass = 0.;
            for &j in neighbors {
                let (value, factor) = if root[j] < root[i] {
                    (root[i] * 0.1 + root[j] * 0.9, 0.9)
                } else {
                    (root[j], 1.)
                };
                sum += value * factor;
                mass += factor;
            }
            next[i] = 0.5 * (root[i] + sum / mass);
        }
        std::mem::swap(&mut next, &mut root);
        observe(&root);
    }
    root
}

fn lock_face_root(weights: &mut Weights, inside: &[bool], adj: &[Vec<usize>]) {
    let root = smooth_root(inside, adj, |_| {});
    for (row, locked) in weights.iter_mut().zip(root) {
        row.retain(|(name, w)| name != ROOT_BONE && *w > 0.);
        // Blender stores MDeformWeight and accumulates the unlocked mass in float.
        let mass: f32 = row.iter().map(|(_, w)| *w as f32).sum();
        if mass > 0. {
            // BKE_defvert_normalize_ex computes one regular_scale before multiplying.
            // A one-ULP change can alter the next lid expansion's >= comparison.
            let scale = (1. - locked).max(0.) / mass;
            for (_, w) in row.iter_mut() {
                *w = f64::from((*w as f32 * scale).clamp(0., 1.));
            }
            row.retain(|(_, w)| *w > 0.);
        }
        if locked > 0. {
            row.push((ROOT_BONE.into(), locked.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, path::PathBuf};
    #[derive(serde::Deserialize)]
    struct WeightRow {
        bone: usize,
        weight: f32,
    }
    #[derive(serde::Deserialize)]
    struct Sample {
        positions: Vec<[f32; 3]>,
        palette: Vec<String>,
        weights: Vec<Vec<WeightRow>>,
    }
    fn inputs() -> Result<(Sample, Vec<[u32; 3]>, PlacedRig, Vec<Vec3>, BindModifier)> {
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let name = env::var("FACEIT_APPLIED_MODEL")?;
        let sample: Sample = serde_json::from_slice(&fs::read(env::var("FACEIT_BAKE_SAMPLE")?)?)?;
        let triangles = sample_triangles(&root, &name)?;
        let (rig, points, modifier) = PlacedRig::sample_binding(&root, &name)?;
        Ok((sample, triangles, rig, points, modifier))
    }

    fn sample_triangles(root: &std::path::Path, name: &str) -> Result<Vec<[u32; 3]>> {
        let bytes = fs::read(root.join("scratch").join(format!("{name}.triangles.bin")))?;
        ensure!(bytes.len() % 12 == 0, "拓扑数据截断");
        Ok(bytes
            .chunks_exact(12)
            .map(|t| {
                std::array::from_fn(|i| u32::from_le_bytes(t[4 * i..4 * i + 4].try_into().unwrap()))
            })
            .collect())
    }

    include!("classic_heat_samples.rs");

    #[test]
    #[ignore = "requires Blender root selection and ten smoothing passes"]
    fn classic_root_stages() -> Result<()> {
        let (sample, triangles, _, points, _) = inputs()?;
        let vertices: Vec<_> = sample.positions.into_iter().map(Vec3::from).collect();
        let faces: Vec<_> = triangles
            .into_iter()
            .map(|t| t.map(|i| i as usize))
            .collect();
        let adj = adjacency(vertices.len(), &faces);
        let mut inside: Vec<_> = jaw_hull::classic_inside(&points, &vertices)?
            .into_iter()
            .map(|x| x > 0.)
            .collect();
        keep_main_island(&mut inside, &adj);
        let bytes = fs::read(env::var("FACEIT_ROOT_STAGES")?)?;
        assert_eq!(bytes.len(), 44 * vertices.len());
        let truth: Vec<_> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let mut stages = truth.chunks_exact(vertices.len());
        let initial = stages.next().unwrap();
        let bad: Vec<_> = inside
            .iter()
            .zip(initial)
            .enumerate()
            .filter_map(|(i, (&a, &b))| (a != (b == 0.)).then_some(i))
            .collect();
        let mut peaks = Vec::new();
        smooth_root(&inside, &smoothing_order(vertices.len(), &faces), |row| {
            let expected = stages.next().unwrap();
            peaks.push(
                row.iter()
                    .zip(expected)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0f32, f32::max),
            );
        });
        println!(
            "selection outside {} {:?} pass peaks {peaks:?}",
            bad.len(),
            &bad[..bad.len().min(8)]
        );
        ensure!(
            bad.is_empty() && peaks.len() == 10 && peaks.iter().all(|&x| x < 1e-5),
            "根骨选区或平滑超差"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires isolated head mesh, landmarks and reference weights"]
    fn classic_head_weights() -> Result<()> {
        let (sample, triangles, rig, points, modifier) = inputs()?;
        let vertices: Vec<_> = sample.positions.into_iter().map(Vec3::from).collect();
        let rows = bind_classic_head(&vertices, &triangles, &rig, &points, &modifier)?;
        assert_eq!(rows.len(), sample.weights.len());
        let mut errors = Vec::new();
        for (i, (row, expected)) in rows.iter().zip(&sample.weights).enumerate() {
            assert!((row.iter().map(|(_, w)| w).sum::<f64>() - 1.).abs() < 1e-6);
            assert!(row.iter().all(|(n, _)| sample.palette.contains(n)));
            let mut peak = (0f64, i, "");
            for (j, n) in sample.palette.iter().enumerate() {
                let a = row.iter().find(|(k, _)| k == n).map_or(0., |(_, w)| *w);
                let b = expected
                    .iter()
                    .find(|w| w.bone == j)
                    .map_or(0., |w| f64::from(w.weight));
                if (a - b).abs() > peak.0 {
                    peak = ((a - b).abs(), i, n.as_str());
                }
            }
            errors.push(peak);
        }
        errors.sort_by(|a, b| a.0.total_cmp(&b.0));
        let peak = errors.last().unwrap();
        println!(
            "weight peak {peak:?} P95 {} outside {}",
            errors[errors.len() * 95 / 100].0,
            errors.iter().filter(|e| e.0 >= 1e-5).count()
        );
        ensure!(peak.0 < 1e-5, "自主绑定权重超差");
        Ok(())
    }

    #[test]
    fn lashes_copy_only_lids_and_expand_over_empty_neighbors() -> Result<()> {
        use glam::Mat4;
        let v = [Vec3::X, Vec3::Y, Vec3::Z];
        let lid = "DEF-lid.T.L.001".to_string();
        let mut source = vec![vec![(ROOT_BONE.to_owned(), 0.8)]; 3];
        let modifier = BindModifier {
            source_world: Mat4::IDENTITY,
            target_world: Mat4::IDENTITY,
            armature_world: Mat4::IDENTITY,
            channels: [(lid.clone(), Mat4::IDENTITY)].into(),
        };
        let bind = |rows: &Weights| finish_lashes(rows, &v, &[[0, 1, 2]], &modifier);
        let empty = bind(&source)?;
        assert_eq!(empty.len(), v.len());
        assert!(empty.iter().all(Vec::is_empty));
        assert!(modifier.transfer(&v, &empty).is_err());
        source[0].push((lid.clone(), 0.2));
        assert_eq!(bind(&source)?, vec![vec![(lid, 1.)]; 3]);
        Ok(())
    }

    #[test]
    fn head_selection_keeps_a_thin_boundary() {
        let adj = [
            Neighbors::from([1, 2]),
            Neighbors::from([0, 2]),
            Neighbors::from([0, 1]),
        ];
        let mut inside = [true, true, false];
        keep_main_island(&mut inside, &adj);
        assert_eq!(inside, [true, true, false]);
    }

    #[test]
    fn tied_largest_islands_survive_together() {
        let adj = [
            Neighbors::new(),
            Neighbors::from([2]),
            Neighbors::from([1]),
            Neighbors::from([4]),
            Neighbors::from([3]),
            Neighbors::new(),
        ];
        let mut inside = [true; 6];
        keep_main_island(&mut inside, &adj);
        assert_eq!(inside, [false, true, true, true, true, false]);
    }

    #[test]
    #[ignore = "requires MBS_TRACE_LIDS grouped A2F snapshots"]
    fn replay_lash_expansion() -> Result<()> {
        use std::collections::BTreeMap;
        let name = env::var("FACEIT_ATTACHMENT_MODEL")?;
        let dir = PathBuf::from(env::var("FACEIT_SNAPSHOT")?).join("scratch");
        let read = |suffix: &str| fs::read(dir.join(format!("{name}.{suffix}.json")));
        #[derive(serde::Deserialize)]
        struct Part {
            group: String,
            positions: Vec<[f32; 3]>,
            triangles: Vec<[usize; 3]>,
        }
        let parts: Vec<Part> = serde_json::from_slice(&read("grouped-eyes")?)?;
        let mut tested = 0;
        for part in parts.iter().filter(|p| p.group == "faceit_eyelashes") {
            let count = part.positions.len();
            let load = |stage| -> Result<Vec<BTreeMap<String, f64>>> {
                let rows: Vec<BTreeMap<String, f64>> =
                    serde_json::from_slice(&read(&format!("{count}.{stage}"))?)?;
                ensure!(rows.len() == count && count > 0, "invalid lash snapshot");
                Ok(rows)
            };
            let source = load(430)?;
            let expected = load(432)?;
            let groups: BTreeSet<_> = source
                .iter()
                .flat_map(|row| row.keys().map(String::as_str))
                .collect();
            ensure!(!groups.is_empty(), "missing eyelid groups");
            let weights = source
                .iter()
                .map(|row| row.clone().into_iter().collect())
                .collect();
            let adj = smoothing_order(count, &part.triangles);
            let result =
                super::super::selection_smooth::expand_groups(&weights, &adj, groups.into_iter());
            for (i, (row, target)) in result.into_iter().zip(expected).enumerate() {
                assert_eq!(row.len(), target.len(), "lash {i}");
                for (key, w) in row {
                    assert_eq!(w as f32, target[&key] as f32, "lash {i} {key}");
                }
            }
            tested += count;
        }
        ensure!(tested > 0, "no lash mesh");
        Ok(())
    }

    #[test]
    fn locked_root_scales_once_before_lid_expansion() {
        let mut rows = vec![vec![
            ("a".into(), 0.14131781458854675),
            ("b".into(), 0.8390366435050964),
        ]];
        lock_face_root(&mut rows, &[true], &[vec![]]);
        assert_eq!(rows[0][0].1, 0.14414970576763153);
        assert_eq!(rows[0][1].1, 0.8558502793312073);
    }

    #[test]
    fn lashes_accept_exactly_the_sixteen_lid_channels() -> Result<()> {
        let mut names = Vec::new();
        for row in ["T.L", "B.L", "T.R", "B.R"] {
            for suffix in ["", ".001", ".002", ".003"] {
                names.push(format!("DEF-lid.{row}{suffix}"));
            }
        }
        let mut row: Vec<_> = names.iter().map(|n| (n.clone(), 0.05)).collect();
        row.extend([("DEF-lid.T.L.004".into(), 0.1), (ROOT_BONE.into(), 0.1)]);
        let modifier = BindModifier {
            source_world: glam::Mat4::IDENTITY,
            target_world: glam::Mat4::IDENTITY,
            armature_world: glam::Mat4::IDENTITY,
            channels: names
                .iter()
                .map(|n| (n.clone(), glam::Mat4::IDENTITY))
                .collect(),
        };
        let v = [Vec3::X, Vec3::Y, Vec3::Z];
        for result in finish_lashes(&vec![row; 3], &v, &[[0, 1, 2]], &modifier)? {
            assert_eq!(result.len(), 16);
            for name in &names {
                assert!(
                    result
                        .iter()
                        .any(|(n, w)| n == name && (w - 0.0625).abs() < 1e-6)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn disconnected_island_is_bound_to_root() {
        let adj = [Neighbors::from([1]), Neighbors::from([0]), Neighbors::new()];
        let mut inside = [true; 3];
        keep_main_island(&mut inside, &adj);
        assert_eq!(inside, [true, true, false]);
        let mut rows = vec![
            vec![
                (ROOT_BONE.into(), 0.2),
                ("a".into(), 0.4),
                ("b".into(), 0.1)
            ];
            3
        ];
        lock_face_root(&mut rows, &inside, &[vec![1], vec![0], vec![]]);
        assert_eq!(rows[2], [(ROOT_BONE.to_string(), 1.)]);
        assert_eq!(rows[0][0].1, f64::from(0.8_f32));
        assert_eq!(rows[1][1].1, f64::from(0.2_f32));
    }
}
