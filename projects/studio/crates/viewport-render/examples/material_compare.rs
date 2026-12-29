//! Capture the actual offscreen Studio display modes with an orthographic crop.
use model_core::{config::RUNTIME_JOINT_CAPACITY, loader::load_glb_with_images, pose::PoseState};
use viewport_render::{
    backend::GpuRenderer,
    camera::{CameraState, ShadingMode},
};
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1).map(std::path::PathBuf::from);
    let path = args.next().unwrap();
    let dir = args.next().unwrap();
    let y: f32 = args.next().unwrap().to_string_lossy().parse()?;
    let span: f32 = args.next().unwrap().to_string_lossy().parse()?;
    let (model, _, _) = load_glb_with_images(&path)?;
    let center = model.center;
    let radius = model.radius;
    drop(model);
    println!("{center:?} {radius}");
    let camera = CameraState {
        orthographic: true,
        yaw: 0.,
        pitch: 0.,
        zoom: radius * 3.2 * 0.8284271 / span,
        pan_x: -center.x / span,
        pan_y: (y - center.y) / span,
    };
    let mut gpu = pollster::block_on(GpuRenderer::new_progressive(&path, 768, 768))?;
    let start = std::time::Instant::now();
    gpu.start_background();
    while gpu.loading_textures() || gpu.loading_shapes() {
        gpu.poll_background();
        anyhow::ensure!(start.elapsed().as_secs() < 300, "background timeout");
        std::thread::yield_now();
    }
    anyhow::ensure!(gpu.stream_errors().is_empty(), "{:?}", gpu.stream_errors());
    gpu.finish_preview_light();
    let mut overlay = viewport_render::backend::AnnotationOverlayState::default();
    overlay.visible = true;
    gpu.set_annotation_overlay(overlay);
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    for mode in [ShadingMode::Flat, ShadingMode::MaterialPreview] {
        let frame =
            gpu.render_interactive_with_shading(camera, mode, &pose, None, None, None, None)?;
        std::fs::write(dir.join(format!("{mode:?}.raw")), frame.color)?;
        let start = std::time::Instant::now();
        for i in 1..=12 {
            gpu.render_interactive_with_shading(
                CameraState {
                    yaw: i as f32 * 0.002,
                    ..camera
                },
                mode,
                &pose,
                None,
                None,
                None,
                None,
            )?;
        }
        println!(
            "{mode:?} mean including readback {:.2} ms",
            start.elapsed().as_secs_f64() * 1000. / 12.
        );
    }
    Ok(())
}
