//! Render one frame with the post-FXAA Chinese text overlay and save a PNG.
//!
//! Usage (from projects/studio):
//! cargo run --locked -p viewport-render --example text_overlay -- [model.glb] [out.png]

use std::path::PathBuf;

use model_core::{config::RUNTIME_JOINT_CAPACITY, pose::PoseState};
use viewport_render::{CameraState, backend::GpuRenderer};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let model = match args.next() {
        Some(path) => path,
        None => viewport_render::runtime::model_path()?,
    };
    let out = args
        .next()
        .unwrap_or_else(|| PathBuf::from("artifacts/text-overlay-check.png"));
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    const SIZE: u32 = 768;
    let mut renderer = pollster::block_on(GpuRenderer::new_with_size(&model, SIZE, SIZE))?;
    let camera = CameraState {
        orthographic: false,
        yaw: 0.0,
        pitch: 0.0,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);

    let before = renderer
        .render_interactive(camera, &pose, None, None, None, None)?
        .color;
    renderer.set_overlay_text(Some("中文渲染验证 · wgpu_text"));
    let after = renderer
        .render_interactive(camera, &pose, None, None, None, None)?
        .color;
    anyhow::ensure!(
        !before.is_empty() && before.len() == after.len(),
        "unexpected frame size"
    );
    anyhow::ensure!(
        renderer.overlay_text() == Some("中文渲染验证 · wgpu_text"),
        "overlay text getter mismatch"
    );

    let changed = before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    anyhow::ensure!(changed > 1000, "text overlay changed only {changed} pixels");

    // The overlay sits top-left; readback is BGRA, so white text is high on all
    // three channels while the translucent panel only darkens the background.
    let (width, height) = (SIZE as usize, SIZE as usize);
    let mut bright = 0usize;
    for y in 0..height.min(160) {
        for x in 0..width.min(640) {
            let offset = (y * width + x) * 4;
            let pixel = &after[offset..offset + 4];
            if pixel[0] > 180 && pixel[1] > 180 && pixel[2] > 180 {
                bright += 1;
            }
        }
    }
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
        "text overlay -> {} (changed={} bright={})",
        out.display(),
        changed,
        bright
    );
    anyhow::ensure!(bright > 200, "expected Chinese glyph pixels, got {bright}");
    Ok(())
}
