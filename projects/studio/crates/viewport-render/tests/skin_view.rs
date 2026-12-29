//! Separate process: no changes to the selected model, assets or sidecars.
use anyhow::{Context, Result};
use model_core::{
    config::RUNTIME_JOINT_CAPACITY,
    loader,
    pose::PoseState,
    runtime,
};
use viewport_render::{CameraState, backend::GpuRenderer};

fn frame(
    renderer: &mut GpuRenderer,
    pose: &PoseState,
    selected: usize,
    mode: u32,
) -> Result<Vec<u8>> {
    renderer.set_skin_view(mode);
    Ok(renderer
        .render_interactive(camera(), pose, Some(selected), None, None, None)?
        .color)
}

fn camera() -> CameraState {
    CameraState {
        orthographic: false,
        yaw: 0.0,
        pitch: 0.12,
        zoom: 0.85,
        pan_x: 0.0,
        pan_y: 0.0,
    }
}

// Interactive readback is BGRA. Ignore anti-aliased borders.
fn red_pixels(image: &[u8]) -> usize {
    image
        .chunks_exact(4)
        .filter(|p| p[0] < 20 && p[1] < 20 && p[2] > 235)
        .count()
}

#[test]
#[ignore = "requires a GPU adapter and bundled character"]
fn inspect_switch_pose_reload_and_restore() -> Result<()> {
    let path = runtime::test_model_path()?;
    let mut model = loader::load_glb(&path)?;
    model_core::arp::runtime::attach_runtime_rig(&path, &mut model)?;
    let chest = model
        .skeleton
        .bones
        .iter()
        .position(|bone| bone.name == "spine_03.x")
        .unwrap();
    let hidden = model
        .skeleton
        .bones
        .iter()
        .map(|bone| bone.name.clone())
        .collect();
    let body: std::collections::HashSet<_> = model
        .parts
        .iter()
        .filter(|p| p.is_body)
        .map(|p| p.node.clone())
        .collect();
    let radius = model.radius;
    drop(model);
    let mut renderer = pollster::block_on(GpuRenderer::new_with_size(&path, 768, 768))?;
    renderer.set_hidden_bones(&hidden);
    let rest = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let raw = renderer.render_raw(camera(), &rest, None)?.color;
    let normal = frame(&mut renderer, &rest, chest, 4)?;
    for mode in [0, 1] {
        renderer.set_skin_view(mode);
        assert!(
            renderer
                .render_interactive(camera(), &rest, None, None, None, None)?
                .color
                == normal
        );
    }
    let tint = frame(&mut renderer, &rest, chest, 0)?;
    assert!(normal != tint);
    let weights = frame(&mut renderer, &rest, chest, 1)?;
    assert!(weights != tint && weights != normal);
    assert!(
        weights
            .chunks_exact(4)
            .filter(|p| p[0] > 245 && p[1] < 10 && p[2] < 10)
            .count()
            > 100
    );
    assert!(renderer.render_raw(camera(), &rest, None)?.color == raw);
    assert!(frame(&mut renderer, &rest, chest, 1)? == weights);
    let dominant = frame(&mut renderer, &rest, chest, 2)?;
    assert!(dominant != weights && dominant != normal);
    let stretch = frame(&mut renderer, &rest, chest, 3)?;
    assert!(stretch != dominant && stretch != normal);
    let mut posed = rest.clone();
    // A rigid turn alone need not stretch any edge past 1.5. Pull the chest
    // away from the pelvis so the transition band must visibly elongate.
    posed.add_axis_delta(chest, 0, 15.0);
    posed.set_translation(chest, glam::Vec3::Z * (0.35 * radius));
    let bent = frame(&mut renderer, &posed, chest, 3)?;
    let (before, after) = (red_pixels(&stretch), red_pixels(&bent));
    assert!(after > before, "red pixels at rest {before}, bent {after}");
    assert!(frame(&mut renderer, &rest, chest, 3)? == stretch);
    assert!(frame(&mut renderer, &rest, chest, 4)? == normal);
    renderer.set_visible_parts(&|name, _| !body.contains(name));
    let accessories = frame(&mut renderer, &rest, chest, 4)?;
    for mode in 0..=3 {
        assert!(
            frame(&mut renderer, &rest, chest, mode)? == accessories,
            "non-body mode {mode}"
        );
    }
    renderer.reload_body(&path)?;
    renderer.set_hidden_bones(&hidden);
    renderer.set_visible_parts(&|_, _| true);
    assert!(frame(&mut renderer, &rest, chest, 3)? == stretch);
    renderer.reload_model(&path)?;
    renderer.set_hidden_bones(&hidden);
    assert!(
        renderer
            .render_interactive(camera(), &rest, Some(chest), None, None, None)?
            .color
            == stretch
    );
    assert!(frame(&mut renderer, &rest, chest, 4)? == normal);
    Ok(())
}

/// The legacy face/teeth joints sit above index 60 in the runtime palette.
/// Moving one of them must change the GPU-skinned image; with the old
/// `array<mat4x4<f32>, 60>` shader the matrix was silently dropped and teeth,
/// eyes and other head attachments stayed frozen while `head.x` turned.
#[test]
#[ignore = "requires a GPU adapter and bundled character"]
fn legacy_face_joint_above_60_drives_gpu_skinning() -> Result<()> {
    let path = runtime::test_model_path()?;
    let mut model = loader::load_glb(&path)?;
    model_core::arp::runtime::attach_runtime_rig(&path, &mut model)?;
    let names: Vec<String> = model
        .skeleton
        .bones
        .iter()
        .map(|bone| bone.name.clone())
        .collect();
    let head = names
        .iter()
        .position(|name| name == "head.x")
        .context("runtime skeleton lacks head.x")?;
    let eye = names
        .iter()
        .position(|name| name == model_core::config::BoneName::EyeL.as_str())
        .context("runtime skeleton lacks eye_l")?;
    use model_core::face::PartKind;
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for (part, class) in model.parts.iter().zip(&model.classifications) {
        let group = match class.kind {
            PartKind::Eyeball | PartKind::EyeLeft | PartKind::EyeRight => 0,
            PartKind::TeethUpper => 1,
            PartKind::TeethLower => 2,
            _ => continue,
        };
        groups[group].push((part.node.clone(), part.primitive));
    }
    eprintln!("runtime {} joints, eye index {eye}", names.len());
    assert!(
        eye >= 60,
        "legacy eye_l expected above the old 60-joint shader limit, got {eye}"
    );
    assert!(names.len() <= RUNTIME_JOINT_CAPACITY);
    let pivot = model.skeleton.bones[head].head;
    let center = glam::Vec3::new(pivot.x, pivot.z, -pivot.y);
    let model_radius = model.radius;
    drop(model);

    let mut renderer = pollster::block_on(GpuRenderer::new_with_size(&path, 512, 512))?;
    let rest = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let framing = Some((center, model_radius * 0.45));
    let base = renderer.render_raw(camera(), &rest, framing)?.color;

    let mut eye_posed = rest.clone();
    eye_posed.set_translation(eye, glam::Vec3::X * (0.12 * model_radius));
    let eye_moved = renderer.render_raw(camera(), &eye_posed, framing)?.color;
    let eye_changed = base
        .chunks_exact(4)
        .zip(eye_moved.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        eye_changed > 100,
        "moving legacy eye_l (joint {eye}) did not change GPU skinning: {eye_changed} pixels"
    );

    let mut head_posed = rest.clone();
    head_posed.add_axis_delta(head, 0, 30.0);
    for (label, parts) in ["eyes", "upper teeth", "lower teeth"].into_iter().zip(groups) {
        assert!(!parts.is_empty(), "missing {label} in fixture");
        renderer.set_visible_parts(&|node, primitive| {
            parts.iter().any(|(n, p)| n == node && *p == primitive)
        });
        let before = renderer.render_raw(camera(), &rest, framing)?.color;
        let after = renderer.render_raw(camera(), &head_posed, framing)?.color;
        let changed = before.chunks_exact(4).zip(after.chunks_exact(4))
            .filter(|(a, b)| a != b).count();
        eprintln!("{label}: {changed} pixels");
        assert!(changed > 100, "{label} did not follow head.x: {changed} pixels");
    }
    Ok(())
}
