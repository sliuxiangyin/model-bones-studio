//! Opt-in real-asset test. All writes are confined to a fresh build directory.
use crate::{
    annotation::*,
    loader,
    render::{AnnotationOverlayState, CameraState, RenderCommand, backend::GpuRenderer},
    runtime,
};
use std::{fs, sync::mpsc};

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
    let moved_joint = finger.position;
    gpu.set_annotation_overlay(state.clone());
    assert!(frame(&mut gpu, "finger-only")? != marked);
    let face = state.find_mut("face:29").unwrap();
    face.position.z += 0.001;
    face.edited = true;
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
