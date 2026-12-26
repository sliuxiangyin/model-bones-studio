//! Opt-in real-asset test. All writes are confined to a fresh build directory.
use crate::{
    annotation::*,
    loader,
    render::{AnnotationOverlayState, CameraState, RenderCommand, backend::GpuRenderer},
    runtime,
};
use std::{fs, sync::mpsc};

#[test]
#[ignore = "requires isolated editor-jaw-* workspace and real assets"]
fn native_jaw_save_live() -> anyhow::Result<()> {
    use crate::render::backend::sculpt::StudioSculpt;
    let dir = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?).canonicalize()?;
    assert!(dir.file_name().unwrap().to_string_lossy().starts_with("editor-jaw-"));
    for name in ["role-1_export", "nren-12_preview"] {
        let model = runtime::resource(&format!("assets/characters/{name}.glb"))?;
        let out = crate::regen::face_artifact(&model, "morphs")?;
        assert!(out.canonicalize()?.starts_with(&dir));
        let load = || StudioSculpt::load(&loader::load_glb(&model)?, &out).map(|s| s.unwrap());
        let jaw = out.with_file_name("jaw-native.json");
        let mut gpu = pollster::block_on(GpuRenderer::new_with_size(&model, 384, 384))?;
        let live = gpu.sculpt_handle().expect("missing live sculpt");
        let neutral = |gpu: &mut GpuRenderer| -> anyhow::Result<Vec<u8>> {
            let camera = CameraState {
                orthographic: false, yaw: 0., pitch: 0.12, zoom: 1.12, pan_x: 0., pan_y: 0.,
            };
            let pose = crate::pose::PoseState::rest(crate::config::JOINT_COUNT);
            Ok(gpu.render_interactive(camera, &pose, None, None, None, None)?.color)
        };
        gpu.sync_sculpt();
        let reference = neutral(&mut gpu)?;
        assert!(reference.chunks_exact(4).any(|pixel| pixel != &reference[..4]));
        for index in [6, 72, 73, 7] {
            let mut points = face_annotation_points(&crate::faceit_landmarks::load_document(&model)?.unwrap());
            lip_sides::append(&model, &mut points)?;
            let draft = crate::regen::Draft { baseline: points.clone(), ..Default::default() };
            let before = live.lock().unwrap().runtime()?.entries;
            let previous = fs::read(&jaw).ok();
            let point = points.iter_mut().find(|p| p.index == index).unwrap();
            point.position.z += 0.0005;
            point.edited = true;
            let (tx, rx) = mpsc::channel();
            let result = std::thread::scope(|scope| {
                let worker = scope.spawn(|| crate::regen::save_and_rebuild(
                    &model, &points, "", false, true, draft, Some(live.clone()), &tx, |s| println!("{s}")));
                let mut inject = index == 7;
                while !worker.is_finished() {
                    if let Ok(RenderCommand::ReloadBody { reply }) = rx.recv_timeout(std::time::Duration::from_millis(50)) {
                        reply.send(if std::mem::take(&mut inject) { Err("injected reload failure".into()) } else { gpu.reload_body(&model).map_err(|e| e.to_string()) }).unwrap();
                    }
                }
                worker.join().unwrap()
            });
            let synced = gpu.sync_sculpt();
            let pixels = neutral(&mut gpu)?;
            let changed = reference.chunks_exact(4).zip(pixels.chunks_exact(4))
                .filter(|(a, b)| a != b).count();
            println!("{name} point {index} neutral changed pixels = {changed}");
            assert_eq!(changed, 0, "{name} point {index} changed the neutral render");
            if index == 7 {
                let reason = format!("{:#}", result.unwrap_err());
                println!("{name} rollback: {reason}");
                assert!(reason.contains("injected reload failure") && !reason.contains("回滚不完整"), "{reason}");
                assert!(previous == Some(fs::read(&jaw)?));
                assert!(before == live.lock().unwrap().runtime()?.entries);
                continue;
            }
            println!("{name} {index} {}", result?);
            assert!(synced);
            assert!(gpu.set_auto_jaw_snapshot(1.0, true));
            assert!(gpu.set_auto_jaw_snapshot(0.0, true));
            let after = live.lock().unwrap().runtime()?;
            let saved = fs::read(&jaw)?;
            println!("{name} {index} package {}", model_core::face::jaw_native::annotation_hash(&saved));
            assert!(previous.as_ref() != Some(&saved));
            assert!(after.entries != before);
            assert!(after.entries == load()?.runtime()?.entries);
            assert_eq!(after.names.last().unwrap(), model_core::face::morph::jaw_preview::SLOT);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires an isolated editor-* workspace with both lower lip seeds"]
fn lip_sides_save_roundtrip() -> anyhow::Result<()> {
    use crate::faceit_landmarks as face;
    let dir = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?).canonicalize()?;
    assert!(dir.file_name().unwrap().to_string_lossy().starts_with("editor-"));
    for name in ["role-1_export", "nren-12_preview"] {
        let model = dir.ancestors().find(|p| p.join("assets/characters").is_dir()).unwrap()
            .join("assets/characters").join(format!("{name}.glb"));
        let path = lip_sides::path(&model)?;
        assert!(path.parent().unwrap().canonicalize()?.starts_with(&dir) && !path.exists());
        let project = path.parent().unwrap().parent().unwrap();
        let originals = || ["annotations/faceit-landmarks.json", "rig/faceit-rig.json",
            "skin/faceit-weights.json", "skin/painted-weights.json", "morphs/faceit-morphs.json",
            "morphs/sculpt.json"].map(|p| match fs::read(project.join(p)) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound
                    && matches!(p, "skin/painted-weights.json" | "morphs/sculpt.json") => None,
                Err(e) => panic!("{name} {p} {e}"),
            });
        let before = originals();
        let mut points = face_annotation_points(&face::load_document(&model)?.unwrap());
        assert_eq!(points.len(), 72);
        let mut fallback = points.clone();
        lip_sides::estimate(&mut fallback);
        lip_sides::append(&model, &mut points)?;
        assert_eq!(points.len(), 74);
        assert_ne!(points[72].position, fallback[72].position);
        let links = lip_sides::connections(&[Some(0); 74]);
        for pair in [(6,72),(72,8),(6,73),(73,7)] { assert!(links.contains(&pair)); }
        assert!(!links.iter().any(|&(a,b)| matches!((a,b),(6,7|8)|(7|8,6))));
        let draft = crate::regen::Draft {baseline: points.clone(), ..Default::default()};
        points[72].position.z += 0.001;
        points[72].edited = true;
        points[73].confirmed = true;
        let (tx, rx) = mpsc::channel();
        let message = crate::regen::save_and_rebuild(&model, &points, "", false, true, draft, None, &tx, |_| {})?;
        assert!(message.contains("下唇侧点") && rx.try_recv().is_err());
        let mut loaded = face_annotation_points(&face::load_document(&model)?.unwrap());
        lip_sides::append(&model, &mut loaded)?;
        assert_eq!(loaded, points);
        assert!(before == originals());
        println!("{name} 72+2 roundtrip OK");
    }
    Ok(())
}

#[test]
#[ignore = "needs sample GLB, FaceIt assets and a GPU"]
fn annotation_gpu_and_save() -> anyhow::Result<()> {
    let source = runtime::model_path()?;
    let dir = std::env::current_dir()?.join("target").join(format!(
        "annotation-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir_all(&dir)?;
    let model = dir.join(source.file_name().unwrap());
    for suffix in [
        ".glb",
        "_faceit_landmarks.json",
        "_hand_joints.json",
        "_faceit_morphs.json",
        "_faceit_morphs.sculpt.json",
    ] {
        let src = source.with_file_name(format!(
            "{}{suffix}",
            source.file_stem().unwrap().to_string_lossy()
        ));
        if src.try_exists()? {
            fs::copy(&src, dir.join(src.file_name().unwrap()))?;
        }
    }
    let loaded = loader::load_glb(&model)?;
    let signature = loader::body_annotation_signature(&loaded.body_mesh.positions);
    let mut points = body_annotation_points(&loaded.landmarks);
    points.extend(face_annotation_points(
        &crate::faceit_landmarks::load_document(&model)?.unwrap(),
    ));
    assert_eq!(points.len(), 98 + 40);
    drop(loaded);
    let mut gpu = pollster::block_on(GpuRenderer::new_with_size(&model, 768, 768))?;
    println!("{} / {}", gpu.adapter_name, dir.display());
    let camera = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.12,
        zoom: 1.12,
        pan_x: 0.,
        pan_y: 0.,
    };
    let pose = crate::pose::PoseState::rest(crate::config::JOINT_COUNT);
    let frame = |gpu: &mut GpuRenderer, label: &str| -> anyhow::Result<Vec<u8>> {
        let mut pixels = gpu
            .render_interactive(camera, &pose, None, None, None, None)?
            .color;
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        image::save_buffer(
            dir.join(format!("{label}.png")),
            &pixels,
            768,
            768,
            image::ColorType::Rgba8,
        )?;
        Ok(pixels)
    };
    let original = frame(&mut gpu, "skeleton")?;
    let mut state = AnnotationOverlayState {
        visible: true,
        points,
        ..Default::default()
    };
    gpu.set_annotation_overlay(state.clone());
    let marked = frame(&mut gpu, "adjust")?;
    assert!(marked != original);
    // Locator flash: a white ring around one marker, gone again once it ends.
    state.flash = Some(crate::render::AnnotationFlash::new("body:pelvis", 1.0));
    gpu.set_annotation_overlay(state.clone());
    let flashed = frame(&mut gpu, "flash")?;
    assert!(flashed != marked);
    state.flash = None;
    gpu.set_annotation_overlay(state.clone());
    assert!(frame(&mut gpu, "flash-ended")? == marked);
    let mut no_fingers = state.clone();
    no_fingers.points.retain(|p| !is_finger_marker(&p.name));
    assert_eq!(no_fingers.points.len(), 98);
    gpu.set_annotation_overlay(no_fingers);
    assert!(frame(&mut gpu, "without-fingers")? != marked);
    let body = state.find_mut("body:hand_tip_l").unwrap();
    body.position.x += 0.03;
    body.edited = true;
    gpu.set_annotation_overlay(state.clone());
    assert!(frame(&mut gpu, "hidden-tip-moved")? == marked);
    let finger = state.find_mut("body:index_2_r").unwrap();
    finger.position.z += 0.002;
    finger.edited = true;
    finger.confirmed = true;
    let moved_joint = finger.position;
    // A confirmed but unedited root must survive the automatic hand refit.
    let root = state.find_mut("body:pinky_1_r").unwrap();
    root.confirmed = true;
    root.edited = false;
    let root_position = root.position;
    gpu.set_annotation_overlay(state.clone());
    assert!(frame(&mut gpu, "finger-only")? != marked);
    let face = state.find_mut("face:29").unwrap();
    face.position.z += 0.001;
    face.edited = true;
    face.confirmed = true;
    gpu.set_annotation_overlay(state.clone());
    assert!(frame(&mut gpu, "moved")? != marked);
    gpu.set_annotation_overlay(Default::default());
    assert!(frame(&mut gpu, "restored")? == original);
    let name = gpu.components()[1].name.clone();
    gpu.set_visible_parts(&|node, _| node == name);
    assert!(frame(&mut gpu, "solo")? != original);
    gpu.set_visible_parts(&|_, _| true);
    assert!(frame(&mut gpu, "all")? == original);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| -> anyhow::Result<()> {
        let worker = scope.spawn(|| {
            crate::regen::save_and_rebuild(
                &model,
                &state.points,
                &signature,
                true,
                true,
                Default::default(),
                None,
                &tx,
                |msg| println!("{msg}"),
            )
        });
        while !worker.is_finished() {
            if let Ok(RenderCommand::ReloadBody { reply }) =
                rx.recv_timeout(std::time::Duration::from_millis(100))
            {
                reply
                    .send(gpu.reload_body(&model).map_err(|e| e.to_string()))
                    .unwrap();
            }
        }
        println!("{}", worker.join().unwrap()?);
        Ok(())
    })?;
    let reloaded = loader::load_glb(&model)?;
    assert!(
        reloaded.landmarks.iter().any(|p| p.id == "pinky_1_r"
            && p.confirmed
            && !p.edited
            && p.position == root_position)
    );
    assert!(
        reloaded
            .landmarks
            .iter()
            .any(|p| p.id == "index_2_r" && p.edited && p.confirmed)
    );
    assert!(
        crate::faceit_landmarks::load_document(&model)?
            .unwrap()
            .landmarks[29]
            .confirmed
    );
    assert_eq!(
        reloaded.hands.unwrap().right.unwrap().points[6],
        moved_joint
    );
    assert!(
        reloaded
            .landmarks
            .iter()
            .any(|p| p.id == "hand_tip_l" && p.edited)
    );
    assert!(
        crate::faceit_landmarks::load_document(&model)?
            .unwrap()
            .landmarks[29]
            .edited
    );
    Ok(())
}

/// Work on a fresh copy: automatic recognition must not need existing hand files.
#[test]
#[ignore = "needs bundled GLB, GPU and MediaPipe"]
fn first_hand_binding() -> anyhow::Result<()> {
    use crate::config::BoneName;
    let source = runtime::model_path()?;
    let dir = std::env::current_dir()?.join("target").join(format!(
        "hand-first-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir_all(&dir)?;
    for name in ["nren-12_preview.glb", "role-1_export.glb"] {
        let source = source.with_file_name(name);
        let model = dir.join(name);
        fs::copy(&source, &model)?;
        let (_, anchors) =
            crate::pose_detect::auto::run_with_hands(&model, |s| println!("{name}: {s}"))?;
        let mut gpu = pollster::block_on(GpuRenderer::new_with_size(&model, 384, 384))?;
        let loaded = loader::load_glb(&model)?;
        let sig = crate::hand_bones::vertex_signature(&loaded.body_mesh.positions);
        let mut set = crate::hand_bones::HandJointSet::default();
        let [left, right] = crate::hand::capture::automatic(&model, [true, true], Some(anchors));
        for (side, result) in [(true, left), (false, right)] {
            match result {
                Ok(points) => {
                    let hand = crate::hand_bones::HandPoints { points };
                    if side {
                        set.left = Some(hand);
                    } else {
                        set.right = Some(hand);
                    }
                }
                Err(e) => println!("{name}: left={side}, rejected: {e:#}"),
            }
        }
        if name.starts_with("nren") {
            assert_eq!(set.side_count(), 2);
        }
        if name.starts_with("role") {
            assert!(set.side_count() >= 1);
        }
        if set.is_empty() {
            continue;
        }
        crate::hand_bones::save_sidecar(&model, sig, &set, vec![])?;
        gpu.reload_body(&model)?;
        let loaded = loader::load_glb(&model)?;
        let fingers = loaded
            .skeleton
            .bones
            .iter()
            .filter(|b| BoneName::parse(&b.name).is_some_and(|n| n.is_finger()))
            .count();
        let active: std::collections::HashSet<_> = loaded
            .weights
            .per_vertex
            .iter()
            .flatten()
            .filter(|w| w.weight > 0.0001)
            .map(|w| &loaded.weights.palette[w.bone as usize])
            .filter(|b| BoneName::parse(b).is_some_and(|n| n.is_finger()))
            .collect();
        println!(
            "{name}: hands={}, finger bones={fingers}, weighted={}",
            set.side_count(),
            active.len()
        );
        assert_eq!(fingers, set.side_count() * 15);
        if name.starts_with("nren") {
            assert_eq!(active.len(), 30);
        }
        let bind = crate::pose::RigBind::build(&loaded.skeleton);
        let palette = crate::pose::palette_to_bone_indices(&bind, &loaded.weights);
        let skin = |pose: &crate::pose::PoseState| {
            crate::pose::cpu_skin(
                &loaded.body_mesh,
                &loaded.weights,
                &crate::pose::compute_joint_matrices(&bind, pose),
                &palette,
            )
        };
        let pose = crate::pose::PoseState::rest(bind.bone_count());
        let rest = skin(&pose);
        for left in [true, false] {
            if set.get(left).is_none() {
                continue;
            }
            let fist = crate::pose::finger_pose(&bind, crate::pose::FingerPoseKind::Fist, left);
            let bent = skin(&fist);
            let moved = rest
                .iter()
                .zip(&bent)
                .filter(|(a, b)| a.distance(**b) > 1e-4)
                .count();
            println!("{name}: left={left} fist moved {moved} vertices");
            assert!(moved > 0 && bent.iter().all(|v| v.is_finite()));
        }
        let _ = gpu.render_interactive(
            CameraState {
                orthographic: false,
                yaw: 0.,
                pitch: 0.,
                zoom: 1.,
                pan_x: 0.,
                pan_y: 0.,
            },
            &pose,
            None,
            None,
            None,
            None,
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "requires role-1_export.glb and its body annotations"]
fn role_teeth_are_bound_without_manual_confirmation() -> anyhow::Result<()> {
    use model_core::face::parts::PartKind;
    let model = runtime::resource("assets/characters/role-1_export.glb")?;
    let loaded = loader::load_glb(&model)?;
    for (kind, bone) in [
        (PartKind::TeethUpper, "head"),
        (PartKind::TeethLower, "jaw"),
    ] {
        let c = loaded
            .classifications
            .iter()
            .find(|c| c.kind == kind)
            .unwrap();
        let part = loaded
            .parts
            .iter()
            .find(|p| p.node == c.node && p.primitive == c.primitive)
            .unwrap();
        println!(
            "{} confirmed={} manual={} note={} bounds={:?}..{:?}",
            c.node, c.confirmed, c.manual, c.note, part.min, part.max
        );
        assert!(c.confirmed && !c.manual);
        assert_eq!(c.bone.as_deref(), Some(bone));
        let joint = loaded
            .skeleton
            .bones
            .iter()
            .position(|b| b.name == bone)
            .unwrap() as u32;
        assert!(
            loaded.vertices[part.vertex_start..part.vertex_start + part.vertex_count]
                .iter()
                .all(|v| v.joints[0] == joint && v.weights[0] == 1.)
        );
    }
    Ok(())
}
