//! Render one frame with the octahedral bone overlay and save a PNG.
//!
//! Usage (from projects/studio):
//! cargo run --locked -p viewport-render --example bone_octa -- [model.glb] [out.png]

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
        .unwrap_or_else(|| PathBuf::from("artifacts/bone-octa-check.png"));
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    const SIZE: u32 = 1024;
    let mut renderer = pollster::block_on(GpuRenderer::new_with_size(&model, SIZE, SIZE))?;
    let camera = CameraState {
        orthographic: false,
        yaw: 0.6,
        pitch: 0.28,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let frame = renderer.render_interactive(camera, &pose, None, None, None, None)?;
    anyhow::ensure!(!frame.color.is_empty(), "empty frame");

    // Readback is BGRA; PNG wants RGBA.
    let mut rgba = vec![0u8; frame.color.len()];
    for (src, dst) in frame.color.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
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
    println!("bone octahedron overlay -> {}", out.display());
    Ok(())
}
