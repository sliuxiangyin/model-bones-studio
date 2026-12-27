//! Test-only mouth inspection using the viewport controller and GPU influence slots.
use crate::pose::{
    ControllerValues, PoseState, RigBind, apply_face_controllers, compute_joint_matrices,
};
use glam::Vec3;

pub(super) fn dump_frames(model: &crate::loader::LoadedCharacter, output: &std::path::Path) {
    let bind = RigBind::build(&model.skeleton);
    let shell = model.head_shell.unwrap();
    let mut frames = Vec::new();
    for step in 0..=4 {
        let mut pose = PoseState::rest(bind.bone_count());
        let mut controls = ControllerValues::default();
        controls.jaw = step as f32 / 4.0;
        apply_face_controllers(&bind, &mut pose, &controls);
        let matrices = compute_joint_matrices(&bind, &pose);
        let mut points = Vec::new();
        for i in 0..shell.count {
            let v = &model.vertices[shell.gpu_base + i];
            let rest = model.body_mesh.positions[shell.body_base + i];
            let mut p = Vec3::ZERO;
            for k in 0..4 {
                if v.weights[k] > 0.0 {
                    p += matrices[v.joints[k] as usize].transform_point3(rest) * v.weights[k];
                }
            }
            assert!(p.is_finite());
            points.push(p.to_array());
        }
        frames.push(points);
    }
    let range = shell.body_base..shell.body_base + shell.count;
    let faces: Vec<_> = model
        .body_mesh
        .triangles
        .iter()
        .filter(|f| f.iter().all(|&i| range.contains(&(i as usize))))
        .map(|f| f.map(|i| i as usize - shell.body_base))
        .collect();
    assert!(!faces.is_empty());
    let (base, map) = crate::loader::head_shell_morph_map(model).unwrap();
    assert_eq!(base, shell.gpu_base);
    assert_eq!(map.len(), shell.count);
    serde_json::to_writer(
        std::fs::File::create(output.with_extension("map.json")).unwrap(),
        &map,
    )
    .unwrap();
    serde_json::to_writer(std::fs::File::create(output).unwrap(), &(frames, faces)).unwrap();
}

#[test]
#[ignore = "requires isolated GLBs for Blender eye sampling"]
fn export_real_eyes() -> anyhow::Result<()> {
    use crate::{face::parts::PartKind, loader::mouth};
    use serde_json::json;
    let root = isolated_snapshot()?;
    for name in ["role-1_export", "nren-12_preview", "role-1"] {
        let path = root.join("assets/characters").join(format!("{name}.glb"));
        let model = crate::loader::load_glb(&path)?;
        let mut groups = Vec::new();
        for c in &model.classifications {
            let group = match c.resolved_kind() {
                PartKind::EyeLeft => "faceit_left_eyeball",
                PartKind::EyeRight => "faceit_right_eyeball",
                PartKind::Lash => "faceit_eyelashes",
                _ => continue,
            };
            let p = model
                .parts
                .iter()
                .find(|p| p.node == c.node && p.primitive == c.primitive)
                .unwrap();
            let positions: Vec<_> = mouth::positions(p, &model).map(|v| v.to_array()).collect();
            let triangles = mouth::local_triangles(p, &model).unwrap();
            println!("{name} {group} {} {}", positions.len(), triangles.len());
            groups.push(json!({"group":group,"positions":positions,"triangles":triangles}));
        }
        let path = root.join("scratch").join(format!("{name}.eyes.json"));
        let bytes = serde_json::to_vec(&groups)?;
        if path.exists() {
            assert_eq!(std::fs::read(path)?, bytes);
        } else {
            std::io::Write::write_all(&mut std::fs::File::create_new(path)?, &bytes)?;
        }
    }
    Ok(())
}

fn isolated_snapshot() -> anyhow::Result<std::path::PathBuf> {
    use anyhow::{Context, ensure};
    use std::{env, path::PathBuf};
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../workspace/tests/faceit-p0")
        .canonicalize()?;
    let root =
        PathBuf::from(env::var_os("FACEIT_SNAPSHOT").context("FACEIT_SNAPSHOT")?).canonicalize()?;
    ensure!(root.parent() == Some(base.as_path()) && root.join("snapshot.json").is_file());
    let work = PathBuf::from(env::var_os("MODEL_BONES_STUDIO_WORKDIR").context("workdir")?);
    ensure!(work.canonicalize()? == root.join("scratch"));
    Ok(root)
}

#[test]
#[ignore = "needs an isolated FaceIt P0 snapshot"]
fn export_snapshot_parts() -> anyhow::Result<()> {
    use crate::loader::{MouthKind, mouth::build_faceit_locators, mouth_parts};
    use serde_json::json;
    let root = isolated_snapshot()?;
    for name in ["role-1_export", "nren-12_preview", "role-1"] {
        let path = root.join("assets/characters").join(format!("{name}.glb"));
        let model = crate::loader::load_glb(&path)?;
        let loc = build_faceit_locators(&model);
        let parts = mouth_parts(&model);
        for (kind, points) in [
            (MouthKind::TeethUpper, loc.upper_teeth),
            (MouthKind::TeethLower, loc.lower_teeth),
            (MouthKind::Tongue, loc.tongue),
        ] {
            let expected = parts
                .iter()
                .filter(|p| p.kind == kind)
                .flat_map(|p| &p.positions);
            assert!(expected.eq(points.as_deref().unwrap_or_default()));
        }
        let eyes = [loc.eye_pivot_l, loc.eye_pivot_r].map(|p| p.map(|v| v.to_array()));
        let mut groups = Vec::new();
        for part in parts {
            assert!(part.positions.iter().all(|p| p.is_finite()));
            groups.push(json!({"group":part.kind.faceit_group(), "node":part.node,
                "primitive":part.primitive, "positions":part.positions.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
                "triangles":part.triangles}));
        }
        println!(
            "{name} eyes={eyes:?} groups={:?}",
            groups.iter().map(|g| &g["group"]).collect::<Vec<_>>()
        );
        let file = std::fs::File::create_new(root.join(format!("{name}.parts.json")))?;
        serde_json::to_writer(file, &json!({"eyes":eyes,"parts":groups}))?;
    }
    Ok(())
}

#[test]
#[ignore = "needs an isolated FaceIt P0 snapshot"]
fn export_snapshot_shells() -> anyhow::Result<()> {
    use anyhow::ensure;
    use std::fs;
    let root = isolated_snapshot()?;
    let output = root.join("shells");
    fs::create_dir_all(&output)?;
    for name in ["role-1_export", "nren-12_preview", "role-1"] {
        let path = root.join("assets/characters").join(format!("{name}.glb"));
        let file = output.join(format!("{name}.glb.json"));
        ensure!(!file.exists() && !file.with_extension("map.json").exists());
        let model = crate::loader::load_glb(&path)?;
        dump_frames(&model, &file);
    }
    Ok(())
}

fn bake_reference(data: &Reference, root: &std::path::Path, name: &str) {
    use crate::face::morph_bake::{WeightRow, bake_with_palette};
    use crate::face::pose_bake::{PoseTable, mat4_to_delta};
    use glam::Mat4;
    use serde_json::json;
    let mut palette: Vec<_> = data.opened.keys().cloned().collect();
    palette.sort();
    let mut bones = std::collections::HashMap::new();
    for key in &palette {
        let at = |m| Mat4::from_cols_array_2d(m).transpose();
        let matrix = Mat4::IDENTITY + (at(&data.opened[key]) - at(&data.neutral[key]));
        bones.insert(key.clone(), mat4_to_delta(matrix));
    }
    let table: PoseTable = serde_json::from_value(json!({
        "expressions": [{"name":"jawOpen", "bones":bones}]
    }))
    .unwrap();
    let rows: Vec<Vec<WeightRow>> = data
        .weights
        .iter()
        .map(|row| {
            let total: f32 = row.iter().map(|(_, w)| *w).sum();
            row.iter()
                .map(|(key, w)| {
                    assert!(total > 0.0 && *w >= 0.0);
                    serde_json::from_value(
                        json!({"bone":palette.binary_search(key).unwrap(), "weight":w/total}),
                    )
                    .unwrap()
                })
                .collect()
        })
        .collect();
    let points: Vec<_> = data.rest.iter().copied().map(Vec3::from_array).collect();
    let original = root
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("models")
        .join(name)
        .join("morphs/faceit-morphs.json");
    let mut doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(original).unwrap()).unwrap();
    assert_eq!(doc["vertex_count"].as_u64().unwrap() as usize, points.len());
    let threshold = doc["threshold"].as_f64().unwrap() as f32;
    let baked =
        bake_with_palette(&points, &rows, &palette, &table, threshold, &["jawOpen"]).unwrap();
    let shape = &baked.shapes[0];
    let mut actual = vec![Vec3::ZERO; points.len()];
    for delta in &shape.deltas {
        actual[delta.vertex as usize] = Vec3::from_array(delta.delta);
    }
    let peak = actual
        .iter()
        .zip(&data.delta)
        .map(|(a, b)| a.distance(Vec3::from_array(*b)))
        .fold(0.0, f32::max);
    assert!(peak <= threshold + 5e-6);
    let shapes = doc["shapes"].as_array_mut().unwrap();
    assert_eq!(shapes.iter().filter(|s| s["name"] == "jawOpen").count(), 1);
    *shapes.iter_mut().find(|s| s["name"] == "jawOpen").unwrap() =
        serde_json::to_value(shape).unwrap();
    eprintln!("{name} baked {} vertices, peak {peak}", shape.deltas.len());
    let out = root.join(format!("{name}.candidate.json"));
    std::fs::write(out, serde_json::to_vec(&doc).unwrap()).unwrap();
}

#[derive(serde::Deserialize)]
struct Reference {
    rest: Vec<[f32; 3]>,
    delta: Vec<[f32; 3]>,
    weights: Vec<Vec<(String, f32)>>,
    neutral: std::collections::HashMap<String, [[f32; 4]; 4]>,
    opened: std::collections::HashMap<String, [[f32; 4]; 4]>,
}

#[test]
#[ignore = "requires paired Blender FaceIt reference exports"]
fn replay_faceit_jaw() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../workspace/tests/mouth5-guide");
    for name in ["role-1_export", "nren-12_preview"] {
        let file = std::fs::File::open(root.join(format!("{name}.ref.json"))).unwrap();
        let data: Reference = serde_json::from_reader(std::io::BufReader::new(file)).unwrap();
        assert_eq!(data.rest.len(), data.weights.len());
        assert_eq!(data.rest.len(), data.delta.len());
        bake_reference(&data, &root, name);
        let mut peak = 0.0_f32;
        let mut replay = Vec::new();
        for (i, row) in data.weights.iter().enumerate() {
            let p = Vec3::from_array(data.rest[i]);
            let mut delta = Vec3::ZERO;
            let mut sum = 0.0;
            for (bone, w) in row {
                let at = |m| {
                    glam::Mat4::from_cols_array_2d(m)
                        .transpose()
                        .transform_point3(p)
                };
                delta += (at(&data.opened[bone]) - at(&data.neutral[bone])) * *w;
                sum += *w;
            }
            if sum > 0.0 {
                delta /= sum;
            }
            assert!(delta.is_finite());
            peak = peak.max(delta.distance(Vec3::from_array(data.delta[i])));
            replay.push(delta.to_array());
        }
        let scale = data
            .delta
            .iter()
            .map(|p| Vec3::from_array(*p).length())
            .fold(0.0, f32::max);
        eprintln!("{name} max error {peak}, relative {}", peak / scale);
        assert!(scale > 0.0 && peak / scale < 0.001);
        let out = std::fs::File::create(root.join(format!("{name}.replay.json"))).unwrap();
        serde_json::to_writer(out, &replay).unwrap();
    }
}
