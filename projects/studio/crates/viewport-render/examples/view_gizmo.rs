//! Render one frame with the post-FXAA wgpu view gizmo and save a PNG.
//!
//! Usage (from projects/studio):
//! cargo run --locked -p viewport-render --example view_gizmo -- [model.glb] [out.png]

use std::path::PathBuf;

use model_core::{config::RUNTIME_JOINT_CAPACITY, pose::PoseState};
use viewport_render::{CameraState, ViewGizmoState, backend::GpuRenderer};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let model = match args.next() {
        Some(path) => path,
        None => viewport_render::runtime::model_path()?,
    };
    let out = args
        .next()
        .unwrap_or_else(|| PathBuf::from("artifacts/gizmo-overlay-check.png"));
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    const SIZE: u32 = 768;
    // A 768-logical-pixel-high panel maps 1280 reference pixels with scale 0.6.
    let panel_scale = SIZE as f32 / viewport_render::config::HEIGHT as f32;
    let mut renderer = pollster::block_on(GpuRenderer::new_with_size(&model, SIZE, SIZE))?;
    let camera = CameraState {
        orthographic: false,
        yaw: 0.55,
        pitch: 0.35,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let state = ViewGizmoState {
        visible: true,
        hover: Some(0),
        panel_scale,
    };
    let hidden = ViewGizmoState {
        visible: false,
        ..state
    };
    renderer.set_view_gizmo(hidden);
    let baseline = renderer
        .render_interactive(camera, &pose, None, None, None, None)?
        .color;
    renderer.set_view_gizmo(state);
    anyhow::ensure!(renderer.view_gizmo() == state, "gizmo getter mismatch");
    let after = renderer
        .render_interactive(camera, &pose, None, None, None, None)?
        .color;
    anyhow::ensure!(
        !baseline.is_empty() && baseline.len() == after.len(),
        "unexpected frame size"
    );

    let width = SIZE as usize;
    let pixel = |frame: &[u8], x: usize, y: usize| {
        let offset = (y * width + x) * 4;
        [frame[offset], frame[offset + 1], frame[offset + 2], frame[offset + 3]]
    };
    let changed = baseline
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    anyhow::ensure!(changed > 500, "gizmo overlay changed only {changed} pixels");

    // The old GPUI widget filled a 164-ref-pixel box with the viewport clear
    // colour. The wgpu overlay must leave the box corners transparent.
    let box_left = (width as f32 - 164.0 * panel_scale).floor() as usize;
    let corners = [
        (box_left + 2, 2),
        (width - 3, 2),
        (box_left + 2, (164.0 * panel_scale) as usize - 3),
        (width - 3, (164.0 * panel_scale) as usize - 3),
    ];
    for &(x, y) in &corners {
        anyhow::ensure!(
            pixel(&baseline, x, y) == pixel(&after, x, y),
            "gizmo background must be transparent at ({x}, {y})"
        );
    }
    let disc_center = (
        (width as f32 - 78.0 * panel_scale).round() as usize,
        (78.0 * panel_scale).round() as usize,
    );
    anyhow::ensure!(
        pixel(&baseline, disc_center.0, disc_center.1) != pixel(&after, disc_center.0, disc_center.1),
        "gizmo disc must paint over the scene"
    );

    let mut rgba = vec![0u8; after.len()];
    for (src, dst) in after.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
    image::save_buffer_with_format(
        &out,
        &rgba,
        SIZE,
        SIZE,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )?;
    println!(
        "view gizmo -> {} (changed={}, disc_center=({}, {}))",
        out.display(),
        changed,
        disc_center.0,
        disc_center.1
    );
    Ok(())
}
