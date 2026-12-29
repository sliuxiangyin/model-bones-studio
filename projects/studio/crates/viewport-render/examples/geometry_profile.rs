//! Measure actual interactive geometry draws (offscreen, including GPU readback).
use model_core::{
    config::{HEIGHT, RUNTIME_JOINT_CAPACITY, WIDTH},
    pose::PoseState,
};
use std::{
    hash::{DefaultHasher, Hasher},
    path::PathBuf,
    time::{Duration, Instant},
};
use viewport_render::{backend::GpuRenderer, camera::CameraState};
fn main() -> anyhow::Result<()> {
    let files: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    anyhow::ensure!(!files.is_empty(), "expected GLB paths");
    let camera = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        pan_x: 0.,
        pan_y: 0.,
    };
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let mut renderer: Option<GpuRenderer> = None;
    let cancel = std::env::var_os("MBS_SWAP_STRESS").is_some();
    for (index, path) in files.iter().enumerate() {
        let start = Instant::now();
        if let Some(gpu) = &mut renderer {
            gpu.reload_progressive(path)?;
        } else {
            renderer = Some(pollster::block_on(GpuRenderer::new_progressive(
                path, WIDTH, HEIGHT,
            ))?);
        }
        let gpu = renderer.as_mut().unwrap();
        let prepared = start.elapsed();
        let first = gpu.render_interactive(camera, &pose, None, None, None, None)?;
        let first_ms = start.elapsed().as_millis();
        gpu.start_background();
        let moved = gpu.render_interactive(
            CameraState {
                orthographic: false,
                yaw: 0.37,
                zoom: 1.1,
                ..camera
            },
            &pose,
            None,
            None,
            None,
            None,
        )?;
        anyhow::ensure!(
            !first.color.is_empty() && first.color != moved.color,
            "no camera response"
        );
        println!(
            "{} cold={} {WIDTH}x{HEIGHT} geometry={}ms first={}ms camera_ok second={}ms",
            path.display(),
            index == 0,
            prepared.as_millis(),
            first_ms,
            start.elapsed().as_millis()
        );
        let points = [25, 37, 48, 55].map(|y| (WIDTH / 2, HEIGHT * y / 100));
        let pick = gpu.render_interactive(camera, &pose, None, None, Some(&points), None)?;
        let ids = pick.pick_ids.unwrap_or_default();
        anyhow::ensure!(ids.iter().any(|id| *id != 0), "no pick on visible geometry");
        gpu.set_visible_parts(&|_, _| false);
        let hidden = gpu.render_interactive(camera, &pose, None, None, Some(&points), None)?;
        anyhow::ensure!(
            hidden.pick_ids.as_deref() == Some(&[0; 4][..]),
            "hidden part picked"
        );
        gpu.set_visible_parts(&|_, _| true);
        println!("pick={ids:?} hide_ok");
        if cancel && index + 1 < files.len() {
            continue;
        }
        while gpu.loading_textures() || gpu.loading_shapes() {
            if gpu.poll_background() {
                println!(
                    "at={}ms textures_pending={} shapes_pending={}",
                    start.elapsed().as_millis(),
                    gpu.loading_textures(),
                    gpu.loading_shapes()
                );
            }
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(180),
                "resource timeout"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        anyhow::ensure!(gpu.stream_errors().is_empty(), "{:?}", gpu.stream_errors());
        let frame = gpu.render_interactive(camera, &pose, None, None, None, None)?;
        let mut digest = DefaultHasher::new();
        digest.write(&frame.color);
        println!(
            "complete={}ms morphs={} final={:016x}",
            start.elapsed().as_millis(),
            gpu.morph_names().len(),
            digest.finish()
        );
    }
    Ok(())
}
