//! stage 二进制入口：解析参数、装配渲染层、落盘并打印可复现的报告。
//!
//! 入口层负责文件读写与报告，场景层、资产层和渲染层都不写盘。

mod report;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use glam::Vec3;
use stage::{
    asset::{AssetCache, AssetData, declared_external_inputs},
    camera::{Camera, default_view_direction, frame_bounds},
    cli::{self, Command, InspectArgs, SceneArgs, SceneOp},
    image_io,
    preflight::{self, IoPath},
    render,
    scene::{Aabb, AssetId, InstanceId, Scene, SceneSnapshot, Transform, instance},
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = match cli::parse_args(&args) {
        Ok(Command::Help) => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(Command::Clear(clear)) => run_clear(&clear),
        Ok(Command::Inspect(inspect)) => run_inspect(&inspect),
        Ok(Command::Scene(scene)) => run_scene(&scene),
        Err(error) => {
            eprintln!(
                "stage: 参数无效：{error}

{}",
                cli::USAGE
            );
            return ExitCode::from(2);
        }
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("stage: 运行失败：{error:#}");
            ExitCode::FAILURE
        }
    }
}

/// 清屏模式只有一个输出，预检输出路径本身。
fn preflight_clear(args: &cli::ClearArgs) -> Result<()> {
    preflight::check_io(&[], &[IoPath::new("--output", &args.output)])
}

/// 记下一个资产及其声明的外部 bin、贴图输入。
fn push_asset_inputs(label: String, path: &Path, inputs: &mut Vec<IoPath>) {
    inputs.push(IoPath::new(label, path));
    for external in declared_external_inputs(path) {
        inputs.push(IoPath::new(
            format!("外部资源 {}", external.display()),
            external,
        ));
    }
}

/// 资产检查模式：输入为被检查资产及其外部资源，输出为可选的 JSON 报告。
fn preflight_inspect(args: &InspectArgs) -> Result<()> {
    let mut inputs = Vec::new();
    push_asset_inputs(
        format!("--inspect {}", args.path.display()),
        &args.path,
        &mut inputs,
    );
    let mut outputs = Vec::new();
    if let Some(path) = &args.report {
        outputs.push(IoPath::new("--report", path));
    }
    preflight::check_io(&inputs, &outputs)
}

/// 场景模式：输入为全部资产、重载、外部资源与比较图，输出为 PNG 与可选报告。
fn preflight_scene(args: &SceneArgs) -> Result<()> {
    let mut inputs = Vec::new();
    for op in &args.ops {
        match op {
            SceneOp::RegisterAsset { id, path } => {
                push_asset_inputs(format!("--asset {id}"), path, &mut inputs);
            }
            SceneOp::ReloadAsset { id, path } => {
                push_asset_inputs(format!("--reload {id}"), path, &mut inputs);
            }
            _ => {}
        }
    }
    if let Some(path) = &args.compare {
        inputs.push(IoPath::new("--compare", path));
    }
    let mut outputs = vec![IoPath::new("--output", &args.output)];
    if let Some(path) = &args.report {
        outputs.push(IoPath::new("--report", path));
    }
    preflight::check_io(&inputs, &outputs)
}

/// 执行一次无头清屏验证：先校验输出路径，再渲染、落盘、独立解码校验。
fn run_clear(args: &cli::ClearArgs) -> Result<()> {
    preflight_clear(args)?;
    let context = render::create_context()?;
    let frame = render::render_clear(&context, args.width, args.height, render::CLEAR_COLOR)?;
    let png = image_io::encode_png(frame.width, frame.height, &frame.rgba)?;
    image_io::write_atomic(&args.output, &png)?;

    let decoded = image_io::decode_png(&args.output)?;
    let report = image_io::check_pixels(&decoded, render::CLEAR_COLOR)?;
    print_report(&context.info, &frame, &args.output, png.len(), &report);
    ensure!(
        report.mismatches.is_empty(),
        "PNG 像素校验失败：{}",
        report.mismatches.join("；")
    );
    Ok(())
}

/// 只解码一个资产并打印结构与未实现特性。
fn run_inspect(args: &InspectArgs) -> Result<()> {
    preflight_inspect(args)?;
    let mut cache = AssetCache::new();
    let data = cache.load(&args.path)?;
    print_asset(&args.path.display().to_string(), &data);
    if let Some(path) = &args.report {
        let json = report::inspect_report_json(&report::InspectReport {
            path: &args.path,
            data: &data,
        });
        image_io::write_atomic(path, json.as_bytes())?;
        println!("report: {} ({} bytes)", path.display(), json.len());
    }
    Ok(())
}

/// 一次场景绘制：装配场景、上传资产、绘制、落盘并写报告。
fn run_scene(args: &SceneArgs) -> Result<()> {
    preflight_scene(args)?;
    let (build, cache) = build_scene(&args.ops)?;
    let snapshot = build.scene.snapshot()?;
    let camera = resolve_camera(args, &snapshot)?;

    let context = render::create_context()?;
    let pipeline = render::ScenePipeline::new(&context)?;
    let mut resources = render::SceneResources::new();
    for entry in &build.assets {
        resources.insert(
            &context,
            &pipeline,
            entry.id.clone(),
            Arc::clone(&entry.data),
        )?;
    }
    let options = render::RenderOptions {
        reverse_order: args.reverse_order,
        ..render::RenderOptions::default()
    };
    let (frame, stats) = render::render_scene(
        &context,
        &pipeline,
        &resources,
        &snapshot,
        &camera,
        args.width,
        args.height,
        &options,
    )?;

    let png = image_io::encode_png(frame.width, frame.height, &frame.rgba)?;
    image_io::write_atomic(&args.output, &png)?;
    let decoded = image_io::decode_png(&args.output)?;
    ensure!(
        decoded.width == frame.width
            && decoded.height == frame.height
            && decoded.rgba == frame.rgba,
        "写出的 PNG 与本次帧不一致"
    );

    let compare = match &args.compare {
        Some(path) => Some(report::compare_png(
            path,
            frame.width,
            frame.height,
            &frame.rgba,
        )?),
        None => None,
    };

    let asset_reports: Vec<report::AssetReport> = build
        .assets
        .iter()
        .map(|entry| report::AssetReport {
            id: entry.id.as_str().to_string(),
            path: entry.path.display().to_string(),
            request_count: cache.request_count(&entry.path),
            decode_count: cache.decode_count(&entry.path),
            data: Arc::clone(&entry.data),
        })
        .collect();
    if let Some(path) = &args.report {
        let json = report::scene_report_json(&report::SceneReport {
            backend: &context.info,
            width: frame.width,
            height: frame.height,
            camera: &camera,
            snapshot: &snapshot,
            assets: &asset_reports,
            reloads: &build.reloads,
            gpu: resources.gpu_stats(),
            render: stats,
            reverse_order: args.reverse_order,
            output: &args.output,
            png_bytes: png.len(),
            frame_hash: report::frame_hash(&frame.rgba),
            compare: compare.as_ref(),
        });
        image_io::write_atomic(path, json.as_bytes())?;
        println!("report: {} ({} bytes)", path.display(), json.len());
    }

    print_scene_summary(
        &context.info,
        &frame,
        &camera,
        &build,
        &resources,
        stats,
        &args.output,
        png.len(),
        compare.as_ref(),
    );
    Ok(())
}

/// 已登记的一个资产：ID、来源路径与 CPU 数据。
struct AssetEntry {
    id: AssetId,
    path: PathBuf,
    data: Arc<AssetData>,
}

/// 按操作顺序装配出的场景。
struct SceneBuild {
    scene: Scene,
    assets: Vec<AssetEntry>,
    reloads: Vec<report::ReloadRecord>,
}

/// 依次应用场景操作。资产登记失败直接中止；重载失败只记录，保留原资产。
fn build_scene(ops: &[SceneOp]) -> Result<(SceneBuild, AssetCache)> {
    let mut cache = AssetCache::new();
    let mut scene = Scene::new();
    let mut assets: Vec<AssetEntry> = Vec::new();
    let mut reloads = Vec::new();

    for op in ops {
        match op {
            SceneOp::RegisterAsset { id, path } => {
                let asset_id = AssetId::new(id.clone())?;
                let data = cache
                    .load(path)
                    .with_context(|| format!("登记资产 {id} 失败"))?;
                scene
                    .register_asset(asset_id.clone(), data.bounds)
                    .with_context(|| format!("登记资产 {id} 失败"))?;
                assets.push(AssetEntry {
                    id: asset_id,
                    path: path.clone(),
                    data,
                });
            }
            SceneOp::ReloadAsset { id, path } => {
                let asset_id = AssetId::new(id.clone())?;
                ensure!(
                    assets.iter().any(|entry| entry.id == asset_id),
                    "重载的资产 {id} 尚未登记"
                );
                match cache.reload(path) {
                    Ok(data) => {
                        scene.replace_asset(&asset_id, data.bounds)?;
                        if let Some(entry) = assets.iter_mut().find(|entry| entry.id == asset_id) {
                            entry.path = path.clone();
                            entry.data = data;
                        }
                        reloads.push(report::ReloadRecord {
                            id: id.clone(),
                            path: path.display().to_string(),
                            ok: true,
                            error: None,
                        });
                    }
                    Err(error) => reloads.push(report::ReloadRecord {
                        id: id.clone(),
                        path: path.display().to_string(),
                        ok: false,
                        error: Some(format!("{error:#}")),
                    }),
                }
            }
            SceneOp::AddInstance { id, asset } => {
                scene.add_instance(instance(id, asset, Transform::IDENTITY, None)?)?;
            }
            SceneOp::SetParent { id, parent } => {
                let parent = parent.clone().map(InstanceId::new).transpose()?;
                scene.set_parent(&InstanceId::new(id.clone())?, parent)?;
            }
            SceneOp::SetTransform {
                id,
                translation,
                yaw_degrees,
                scale,
            } => {
                let transform = Transform::from_rotation_y(*yaw_degrees)
                    .with_translation(Vec3::from_array(*translation))
                    .with_scale(Vec3::from_array(*scale));
                scene.set_transform(&InstanceId::new(id.clone())?, transform)?;
            }
            SceneOp::RemoveInstance { id } => {
                scene.remove_instance(&InstanceId::new(id.clone())?)?;
            }
        }
    }
    Ok((
        SceneBuild {
            scene,
            assets,
            reloads,
        },
        cache,
    ))
}

/// 固定相机按场景包围盒定近远裁剪面，否则按包围盒取景。
fn resolve_camera(args: &SceneArgs, snapshot: &SceneSnapshot) -> Result<Camera> {
    let aspect = args.width as f32 / args.height as f32;
    let camera = match args.camera {
        Some((position, target)) => {
            let position = Vec3::from_array(position);
            let (near, far) = depth_range(position, &snapshot.bounds);
            Camera {
                position,
                target: Vec3::from_array(target),
                up: Vec3::Y,
                fov_y_degrees: args.fov_y_degrees,
                aspect,
                near,
                far,
            }
        }
        None => {
            let direction = args
                .view_direction
                .map_or_else(default_view_direction, Vec3::from_array);
            frame_bounds(&snapshot.bounds, aspect, args.fov_y_degrees, direction)
        }
    };
    camera.validate()?;
    Ok(camera)
}

/// 相机到包围盒八个角点的最近与最远距离，留出余量。
fn depth_range(position: Vec3, bounds: &Aabb) -> (f32, f32) {
    if bounds.is_empty() {
        return (0.05, 1000.0);
    }
    let mut nearest = f32::MAX;
    let mut farthest = 0.0f32;
    for corner in bounds.corners() {
        let distance = (corner - position).length();
        nearest = nearest.min(distance);
        farthest = farthest.max(distance);
    }
    (
        (nearest * 0.5).max(0.01),
        (farthest * 1.5).max(nearest + 1.0),
    )
}

/// 打印资产结构、规模与未实现特性。
fn print_asset(path: &str, data: &AssetData) {
    let stats = data.stats;
    println!("asset: {path}");
    println!(
        "scene: index={} default={} nodes={} roots={}",
        data.scene_index,
        data.used_default_scene,
        stats.nodes,
        data.roots.len()
    );
    println!(
        "geometry: meshes={} primitives={} vertices={} indices={} triangles={}",
        stats.meshes, stats.primitives, stats.vertices, stats.indices, stats.triangles
    );
    println!(
        "materials: {} images={} texture_bytes={}",
        stats.materials, stats.images, stats.texture_bytes
    );
    if data.bounds.is_empty() {
        println!("bounds: empty");
    } else {
        println!(
            "bounds: min={:?} max={:?}",
            data.bounds.min.to_array(),
            data.bounds.max.to_array()
        );
    }
    for note in &data.unsupported {
        println!("unsupported: {note}");
    }
    for note in &data.skipped {
        println!("skipped: {note}");
    }
}

/// 打印场景绘制的可复现摘要。
#[allow(clippy::too_many_arguments)]
fn print_scene_summary(
    info: &render::BackendInfo,
    frame: &render::Frame,
    camera: &Camera,
    build: &SceneBuild,
    resources: &render::SceneResources,
    stats: render::RenderStats,
    output: &std::path::Path,
    png_bytes: usize,
    compare: Option<&report::CompareReport>,
) {
    println!(
        "backend: name={} backend={} device_type={} driver={} software={}",
        info.name, info.backend, info.device_type, info.driver, info.software
    );
    if info.software {
        println!("注意：当前是软件后端（CPU 渲染），结果不代表硬件渲染。");
    }
    println!(
        "target: {}x{} format={:?}",
        frame.width,
        frame.height,
        render::TARGET_FORMAT
    );
    println!(
        "camera: position={:?} target={:?} fov={} near={} far={}",
        camera.position.to_array(),
        camera.target.to_array(),
        camera.fov_y_degrees,
        camera.near,
        camera.far
    );
    println!(
        "scene: assets={} instances={} visible={}",
        build.assets.len(),
        stats.instances,
        stats.visible_instances
    );
    let gpu = resources.gpu_stats();
    println!(
        "gpu: logical_assets={} physical_assets={} vertex_buffers={} index_buffers={} textures={} vertices={} indices={} texture_bytes={}",
        gpu.logical_assets,
        gpu.physical_assets,
        gpu.vertex_buffers,
        gpu.index_buffers,
        gpu.textures,
        gpu.vertices,
        gpu.indices,
        gpu.texture_bytes
    );
    println!(
        "render: draw_calls={} triangles={}",
        stats.draw_calls, stats.triangles
    );
    for reload in &build.reloads {
        println!(
            "reload: id={} path={} ok={} error={}",
            reload.id,
            reload.path,
            reload.ok,
            reload.error.as_deref().unwrap_or("-")
        );
    }
    println!("png: {} ({} bytes)", output.display(), png_bytes);
    if let Some(compare) = compare {
        println!(
            "compare: path={} differing_pixels={} total_pixels={} bbox={:?}",
            compare.path, compare.differing_pixels, compare.total_pixels, compare.bbox
        );
    }
}

/// 打印后端、目标、读回与校验结果，便于复现与比对。
fn print_report(
    info: &render::BackendInfo,
    frame: &render::Frame,
    output: &std::path::Path,
    png_bytes: usize,
    report: &image_io::PixelReport,
) {
    let tight = frame.rgba.len() / usize::try_from(frame.height).unwrap_or(1);
    println!(
        "backend: name={} backend={} device_type={} driver={} software={}",
        info.name, info.backend, info.device_type, info.driver, info.software
    );
    if info.software {
        println!("注意：当前是软件后端（CPU 渲染），结果不代表硬件渲染。");
    }
    println!(
        "target: {}x{} format={:?} clear={:?} expected_bytes={:?}",
        frame.width,
        frame.height,
        render::TARGET_FORMAT,
        render::CLEAR_COLOR,
        report.expected
    );
    println!(
        "readback: padded_bytes_per_row={} tight_bytes_per_row={} bytes={}",
        frame.padded_bytes_per_row,
        tight,
        frame.rgba.len()
    );
    println!("png: {} ({} bytes)", output.display(), png_bytes);
    println!(
        "verify: size={}x{} samples={} mismatches={} max_quantization_error={:.6}",
        frame.width,
        frame.height,
        report.samples.len(),
        report.mismatches.len(),
        report.max_quantization_error
    );
}
