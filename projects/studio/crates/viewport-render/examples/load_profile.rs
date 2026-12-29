//! Measure a cold renderer and subsequent swaps without writing snapshots.
use model_core::{config::RUNTIME_JOINT_CAPACITY, pose::PoseState};
use std::{
    hash::{DefaultHasher, Hasher},
    path::PathBuf,
    time::Instant,
};
use viewport_render::{backend::GpuRenderer, camera::CameraState};

fn main() -> anyhow::Result<()> {
    let paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    anyhow::ensure!(!paths.is_empty(), "expected one or more GLB paths");
    let mut renderer: Option<GpuRenderer> = None;
    let camera = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        pan_x: 0.,
        pan_y: 0.,
    };
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    for path in paths {
        println!("open {} cold_device={}", path.display(), renderer.is_none());
        let start = Instant::now();
        if let Some(active) = &mut renderer {
            active.reload_model(&path)?;
        } else {
            renderer = Some(pollster::block_on(GpuRenderer::new_with_size(
                &path, 256, 256,
            ))?);
        }
        let ready = start.elapsed();
        let frame = renderer.as_mut().unwrap().render_raw(camera, &pose, None)?;
        let total = start.elapsed();
        let mut digest = DefaultHasher::new();
        digest.write(&frame.color);
        digest.write(bytemuck::cast_slice(&frame.depth));
        println!(
            "ready={}ms with_readback={}ms frame={:016x}",
            ready.as_millis(),
            total.as_millis(),
            digest.finish()
        );
    }
    Ok(())
}
