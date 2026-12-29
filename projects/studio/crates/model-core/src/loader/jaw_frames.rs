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
    for name in snapshot_models(&root) {
        let path = root.join("workspace/characters").join(format!("{name}.glb"));
        let model = crate::loader::load_glb(&path)?;
        let shell = crate::loader::welded_head_shell(&model).unwrap();
        let path = root.join("scratch").join(format!("{name}.bind-shell.json"));
        let bytes = serde_json::to_vec(&(
            shell
                .mesh
                .positions
                .iter()
                .map(|p| p.to_array())
                .collect::<Vec<_>>(),
            shell.mesh.triangles,
        ))?;
        if path.exists() {
            assert!(std::fs::read(path)? == bytes);
        } else {
            std::io::Write::write_all(&mut std::fs::File::create_new(path)?, &bytes)?;
        }
        let mut groups = Vec::new();
        for c in &model.classifications {
            println!("{} {:?} {:?}", c.node, c.kind, c.resolved_kind());
            let group = match c.resolved_kind() {
                PartKind::Brow | PartKind::FacialHair => "faceit_facial_hair",
                PartKind::Eyeball => "shared",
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
        let path = root
            .join("scratch")
            .join(format!("{name}.grouped-eyes.json"));
        let bytes = serde_json::to_vec(&groups)?;
        if path.exists() {
            assert_eq!(std::fs::read(path)?, bytes);
        } else {
            std::io::Write::write_all(&mut std::fs::File::create_new(path)?, &bytes)?;
        }
    }
    Ok(())
}

#[path = "jaw_line_samples.rs"]
mod jaw_line_samples;

#[test]
#[ignore = "requires isolated GLBs and original FaceIt grouped-eye samples"]
fn grouped_eye_roundtrip() -> anyhow::Result<()> {
    use crate::{
        annotation::{face_annotation_points, lip_sides},
        face::{expression_set::ExpressionSet, faceit::snapshot_document},
        loader::{self, expression_preview::PreviewGeometry},
    };
    let root = isolated_snapshot()?;
    let transfer = std::env::var_os("MBS_FACEIT_TRANSFER").is_some_and(|v| v == "1");
    for name in snapshot_models(&root) {
        let mut model =
            loader::load_glb(&root.join("workspace/characters").join(format!("{name}.glb")))?;
        model.face_options.auto_weights = !transfer;
        let dir = root.join("workspace/models").join(name).join("annotations");
        let mut rows = face_annotation_points(&snapshot_document(&std::fs::read(
            dir.join("faceit-landmarks.json"),
        )?)?);
        rows.extend(lip_sides::snapshot_pair(&dir.join("lip-sides.json"))?);
        let loc = loader::mouth::build_faceit_locators(&model);
        let geo =
            PreviewGeometry::capture(&model, loader::welded_head_shell(&model).unwrap()).unwrap();
        assert_eq!(geo.options.auto_weights, !transfer);
        check_landmark_slots(&mut rows)?;
        let preset = std::env::var("FACEIT_ATTACHMENT_SET").unwrap_or_else(|_| "ARKIT".into());
        let set = match preset.as_str() {
            "ARKIT" => ExpressionSet::Arkit,
            "A2F" => ExpressionSet::Audio2Face,
            "PHONEMES" => ExpressionSet::Phoneme,
            "TONGUE" => ExpressionSet::Tongue,
            _ => anyhow::bail!("未知表情集 {preset}"),
        };
        let mut baked = geo.map_baked_sets(&rows, &loc, &[set], |_| {}, |_, rt| Ok(rt))?;
        if baked.is_empty() && set == ExpressionSet::Tongue {
            let view = loader::face_regions::split(&model);
            let parts = loader::mouth_parts(view.as_ref().map_or(&model, |(m, _)| m));
            assert!(
                !parts
                    .iter()
                    .any(|p| p.kind == loader::mouth::MouthKind::Tongue)
            );
            let sample = root.join("scratch").join(format!(
                "{name}.{preset}.grouped{}",
                if transfer { ".transfer" } else { "" }
            ));
            let labels: Vec<String> =
                serde_json::from_slice(&std::fs::read(sample.join("labels.json"))?)?;
            assert_eq!(labels.len(), 12);
            let mut groups = 0;
            while sample.join(format!("{groups}.f32")).exists() {
                let bytes = std::fs::read(sample.join(format!("{groups}.f32")))?;
                assert!(!bytes.is_empty() && bytes.len() % (labels.len() * 12) == 0);
                let stride = bytes.len() / labels.len();
                assert!(
                    bytes
                        .chunks_exact(stride)
                        .all(|frame| frame == &bytes[..stride]),
                    "FaceIt moves a mesh without tongue geometry"
                );
                groups += 1;
            }
            assert!(groups > parts.len());
            println!(
                "NOT APPLICABLE {name} {preset}: no tongue, {groups} stationary reference groups"
            );
            continue;
        }
        anyhow::ensure!(baked.len() == 1, "{name} {preset} missing bake");
        let rt = baked.remove(0);
        let bytes = geo.encode_shapes(&rows, &loc, &rt)?;
        let rt = geo.decode_shapes(&rows, &loc, set, &bytes)?;
        println!("{preset} stationary={:?}", geo.stationary_attachments(&rt));
        if std::env::var_os("FACEIT_TEST_JOIN_LASH").is_some() {
            use crate::face::parts::PartKind;
            let mut joined = model.clone();
            let i = joined
                .classifications
                .iter()
                .position(|c| c.kind == PartKind::Lash)
                .unwrap();
            let c = joined.classifications.remove(i);
            let j = joined
                .parts
                .iter()
                .position(|p| p.node == c.node && p.primitive == c.primitive)
                .unwrap();
            let lash = joined.parts.remove(j);
            let head = loader::head_shell_part(&joined.parts).unwrap().clone();
            let start = joined.vertices.len();
            let first = joined.indices.len();
            for (part, offset) in [(&head, 0), (&lash, head.vertex_count)] {
                joined.vertices.extend_from_slice(
                    &model.vertices[part.vertex_start..part.vertex_start + part.vertex_count],
                );
                joined.indices.extend(
                    model.indices[part.index_start..part.index_start + part.index_count]
                        .iter()
                        .map(|&v| (v as usize - part.vertex_start + start + offset) as u32),
                );
            }
            let h = joined
                .parts
                .iter_mut()
                .find(|p| p.vertex_start == head.vertex_start)
                .unwrap();
            h.vertex_start = start;
            h.index_start = first;
            h.vertex_count += lash.vertex_count;
            h.index_count += lash.index_count;
            joined.face_options.assign(loader::FaceRegion {
                node: h.source_node,
                primitive: h.primitive,
                kind: "lash".into(),
                vertices: (head.vertex_count as u32..h.vertex_count as u32).collect(),
            });
            let g = PreviewGeometry::capture(&joined, loader::welded_head_shell(&joined).unwrap())
                .unwrap();
            let l = loader::mouth::build_faceit_locators(&joined);
            assert_eq!(g.options.auto_weights, !transfer);
            let m = g
                .map_baked_sets(&rows, &l, &[set], |_| {}, |_, m| Ok(m))?
                .remove(0);
            let m = g.decode_shapes(&rows, &l, set, &g.encode_shapes(&rows, &l, &m)?)?;
            for (part, offset) in [(&head, 0), (&lash, head.vertex_count)] {
                for i in 0..part.vertex_count {
                    let a = part.vertex_start + i;
                    let b = start + offset + i;
                    assert_eq!(
                        rt.entries[rt.offsets[a] as usize..rt.offsets[a + 1] as usize],
                        m.entries[m.offsets[b] as usize..m.offsets[b + 1] as usize],
                        "vertex {i}"
                    );
                }
            }
            println!(
                "joined shell and lashes verified {} vertices",
                head.vertex_count + lash.vertex_count
            );
        }
        let sample = root.join("scratch").join(format!(
            "{name}.{preset}.grouped{}",
            if transfer { ".transfer" } else { "" }
        ));
        let labels: Vec<String> =
            serde_json::from_slice(&std::fs::read(sample.join("labels.json"))?)?;
        assert_eq!(labels, rt.names);
        if root.join("manual-locators.json").exists() {
            let expected: loader::FaceOptions =
                serde_json::from_slice(&std::fs::read(root.join("manual-locators.json"))?)?;
            assert_eq!(loc.jaw_pivot, expected.jaw_pivot.map(Vec3::from));
            assert_eq!(loc.upper_locator, expected.upper_locator.map(Vec3::from));
            assert_eq!(loc.lower_locator, expected.lower_locator.map(Vec3::from));
            let mut automatic = loader::mouth::build_faceit_locators(&model);
            automatic.jaw_pivot = None;
            automatic.upper_locator = None;
            automatic.lower_locator = None;
            if loc.jaw_pivot.is_some() || loc.upper_locator.is_some() || loc.lower_locator.is_some()
            {
                assert!(geo.decode_shapes(&rows, &automatic, set, &bytes).is_err());
            }
        }
        std::fs::write(sample.join("studio.bin"), &bytes)?;
        let view = loader::face_regions::split(&model);
        let expanded = view.as_ref().map_or(&model, |(m, _)| m);
        let original = |i: usize| view.as_ref().map_or(i, |(_, order)| order[i] as usize);
        let head = loader::head_shell_part(&expanded.parts).unwrap();
        let shell = loader::welded_head_shell(expanded).unwrap();
        let mut groups = vec![(
            "skin".to_owned(),
            shell.mesh.positions.len(),
            shell
                .raw_to_welded
                .iter()
                .enumerate()
                .map(|(i, &j)| (original(head.vertex_start + i), j as usize))
                .collect::<Vec<_>>(),
        )];
        for part in loader::mouth_parts(expanded) {
            groups.push((
                format!("{:?}", part.kind),
                part.vertex_count,
                (0..part.vertex_count)
                    .map(|i| (original(part.gpu_base + i), i))
                    .collect(),
            ));
        }
        let mut index = groups.len();
        let mut counts = [0; 2];
        let mut passed = true;
        let mut peaks = vec![0f32; labels.len()];
        for (group, (kind, count, vertices)) in groups.into_iter().enumerate() {
            let data = std::fs::read(sample.join(format!("{group}.f32")))?;
            assert_eq!(data.len(), count * labels.len() * 12, "{name} {kind}");
            let mut values = vec![Vec3::ZERO; labels.len()];
            let mut worst = (0f32, 0, 0);
            for (gpu, local) in vertices {
                let xyz = |slot: usize| {
                    Vec3::from_array(std::array::from_fn(|axis| {
                        let offset = (slot * count + local) * 12 + axis * 4;
                        f32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
                    }))
                };
                values.fill(Vec3::ZERO);
                for e in &rt.entries[rt.offsets[gpu] as usize..rt.offsets[gpu + 1] as usize] {
                    values[e[3] as usize] = Vec3::new(e[0], e[1], e[2]);
                }
                let rest = xyz(0);
                for (slot, key) in labels.iter().enumerate().skip(1) {
                    let mut delta = xyz(slot) - rest;
                    if key == "mouthClose" {
                        delta -= xyz(rt.index_of("jawOpen").unwrap()) - rest;
                    }
                    let error = values[slot].distance(delta);
                    assert!(error.is_finite());
                    peaks[slot] = peaks[slot].max(error);
                    if error > worst.0 {
                        worst = (error, slot, local);
                    }
                }
            }
            println!(
                "{name} {preset} {kind} peak_mm={} key={} vertex={}",
                worst.0 * 1000.,
                labels[worst.1],
                worst.2
            );
        }
        for c in &model.classifications {
            let kind = c.resolved_kind();
            use crate::face::parts::PartKind;
            if !kind.is_eye()
                && !matches!(kind, PartKind::Lash | PartKind::Brow | PartKind::FacialHair)
            {
                continue;
            }
            let p = model
                .parts
                .iter()
                .find(|p| p.node == c.node && p.primitive == c.primitive)
                .unwrap();
            let data = std::fs::read(sample.join(format!("{index}.f32")))?;
            index += 1;
            let xyz = |i: usize| {
                glam::Vec3::from_array(std::array::from_fn(|j| {
                    let a = i * 12 + j * 4;
                    f32::from_le_bytes(data[a..a + 4].try_into().unwrap())
                }))
            };
            assert_eq!(data.len(), p.vertex_count * labels.len() * 12);
            let mut peak = 0f32;
            let mut combo_peak = 0f32;
            let combo = rt
                .index_of("eyeLookInLeft")
                .zip(rt.index_of("eyeLookDownLeft"));
            assert!(set != ExpressionSet::Arkit || combo.is_some());
            let mut moved = 0;
            for (local, point) in loader::mouth::positions(p, &model).enumerate() {
                let side = usize::from(point.x < 0.);
                if kind.is_eye() {
                    counts[side] += 1;
                }
                let i = p.vertex_start + local;
                let mut values = vec![glam::Vec3::ZERO; labels.len()];
                for e in &rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize] {
                    values[e[3] as usize] = glam::Vec3::new(e[0], e[1], e[2]);
                }
                let error =
                    |slot: usize| values[slot] - (xyz(slot * p.vertex_count + local) - xyz(local));
                moved += usize::from(values.iter().any(|v| *v != Vec3::ZERO));
                if let Some((inward, down)) = combo {
                    combo_peak =
                        combo_peak.max((error(inward) * 0.63 + error(down) * 0.27).length());
                }
                for (slot, v) in values.iter().enumerate() {
                    if kind.is_eye()
                        && labels[slot].starts_with("eyeLook")
                        && labels[slot].ends_with(["Right", "Left"][side])
                    {
                        assert!(v.length() < 1e-5);
                    }
                    let mut delta = xyz(slot * p.vertex_count + local) - xyz(local);
                    if labels[slot] == "mouthClose" {
                        delta -= xyz(rt.index_of("jawOpen").unwrap() * p.vertex_count + local)
                            - xyz(local);
                    }
                    if v.distance(delta) > peak.max(1e-5) {
                        println!("{kind:?} {local} {} {v:?} vs {delta:?}", labels[slot]);
                    }
                    assert!(delta.is_finite() && v.is_finite());
                    peaks[slot] = peaks[slot].max(v.distance(delta));
                    peak = peak.max(v.distance(delta));
                }
            }
            passed &= combo_peak < 1e-5;
            println!(
                "{name} {preset} {kind:?} n={} moved={moved} peak={peak:e} combo={combo_peak:e}",
                p.vertex_count
            );
            passed &= peak < 1e-5;
        }
        assert!(
            !sample.join(format!("{index}.f32")).exists(),
            "unverified reference group"
        );
        let failed = peaks.iter().skip(1).filter(|&&v| v >= 1e-5).count();
        println!(
            "FULL {name} {preset} groups={index} keys={} failed={failed} max_mm={}",
            labels.len() - 1,
            peaks.iter().copied().fold(0f32, f32::max) * 1000.
        );
        assert!(passed && failed == 0);
        assert!(counts.iter().all(|&n| n > 0));
    }
    Ok(())
}

fn check_landmark_slots(rows: &mut [crate::annotation::AnnotationPoint]) -> anyhow::Result<()> {
    use crate::face::jaw_package::draft_points;
    let mapped = draft_points(rows)?;
    for (i, point) in mapped.iter().enumerate() {
        let source = match i {
            7 => 73,
            8 => 72,
            12 => 8,
            13 => 7,
            _ => i,
        };
        assert_eq!(
            *point,
            rows.iter().find(|p| p.index == source).unwrap().position
        );
    }
    for i in 0..rows.len() {
        let name = std::mem::take(&mut rows[i].name);
        assert!(draft_points(rows).is_err());
        rows[i].name = name;
    }
    Ok(())
}

fn snapshot_models(root: &std::path::Path) -> Vec<&'static str> {
    if let Ok(name) = std::env::var("FACEIT_ATTACHMENT_MODEL") {
        return vec![
            [
                "nren-12_preview",
                "role-1_export",
                "role-1",
                "Untitled-game",
                "Petite-01",
                "Petite-01-game",
            ]
            .into_iter()
            .find(|&m| m == name)
            .expect("未知附件测试模型"),
        ];
    }
    if root.join("workspace/characters/Untitled-game.glb").is_file() {
        vec!["Untitled-game"]
    } else {
        vec!["role-1_export", "nren-12_preview", "role-1"]
    }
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
    for name in snapshot_models(&root) {
        let path = root.join("workspace/characters").join(format!("{name}.glb"));
        let model = crate::loader::load_glb(&path)?;
        let loc = build_faceit_locators(&model);
        let split = crate::loader::face_regions::split(&model);
        let parts = mouth_parts(split.as_ref().map_or(&model, |(view, _)| view));
        for p in &model.parts {
            println!("{} {} {}", p.node, p.vertex_start, p.vertex_count);
        }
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
    for name in snapshot_models(&root) {
        let path = root.join("workspace/characters").join(format!("{name}.glb"));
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
