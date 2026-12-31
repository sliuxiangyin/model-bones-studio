//! 性能基线探测（--bench）：固定机位或运镜下的预热、采样、逐帧原始数据与资源趋势。
//!
//! 本探测为无头离屏路径：同步阻塞读回、无窗口呈现与 vsync；报告明确标注口径，
//! 不把离屏帧率当作交互帧率，也不以进程内存替代显存。

use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use stage::{
    asset::AssetCache,
    camera::{Camera, CameraPose, interpolate_pose},
    cli::{BenchArgs, BenchMode},
    editor::{Command, EditorSession, Mode},
    environment, image_io,
    preflight::{self, IoPath},
    render::{self, Frame, GpuContext, ScenePipeline, SceneResources},
    storage,
};

use super::{
    frame::{FrameOutcome, FrameRequest, FrameRenderer},
    metrics::MetricsContext,
    scene, state, stat,
};

struct BenchContext<'a> {
    context: &'a GpuContext,
    pipeline: &'a ScenePipeline,
    renderer: &'a mut FrameRenderer,
    resources: &'a mut SceneResources,
    cache: &'a mut AssetCache,
    metrics: &'a MetricsContext,
}

struct MovePlan {
    from_id: String,
    to_id: String,
    from: CameraPose,
    to: CameraPose,
    aspect: f32,
    cycle_ms: u64,
}

impl MovePlan {
    fn camera_at(&self, elapsed_ms: f64) -> Camera {
        let cycle = self.cycle_ms.max(1) as f64;
        let phase = (elapsed_ms / cycle).rem_euclid(1.0);
        let t = if phase <= 0.5 {
            phase * 2.0
        } else {
            2.0 - phase * 2.0
        } as f32;
        interpolate_pose(&self.from, &self.to, t).to_camera(self.aspect)
    }

    fn to_json(&self) -> Value {
        json!({
            "from_id": self.from_id,
            "to_id": self.to_id,
            "cycle_ms": self.cycle_ms,
            "aspect": self.aspect,
            "interpolation": "位置/FOV/裁剪线性，旋转最短弧球面插值；t 按三角波 0→1→0 随 cycle 往返",
            "from_pose": pose_json(&self.from),
            "to_pose": pose_json(&self.to),
        })
    }
}

fn pose_json(pose: &CameraPose) -> Value {
    let camera = pose.to_camera(1.0);
    json!({
        "position": pose.position.to_array(),
        "rotation_xyzw": pose.rotation.to_array(),
        "target": camera.target.to_array(),
        "fov_y_degrees": pose.fov_y_degrees,
        "near": pose.near,
        "far": pose.far,
        "target_distance": pose.target_distance,
    })
}

/// 执行性能基线探测并写出报告、逐帧原始数据与可选末帧 PNG。
pub fn run_bench(args: &BenchArgs) -> Result<()> {
    preflight_bench(args)?;
    ensure!(
        args.scene.is_file(),
        "场景不存在：{}",
        args.scene.display()
    );
    let mut session = new_session(args.size)?;
    let mut cache = AssetCache::new();
    let context = render::create_context()?;
    let pipeline = ScenePipeline::new(&context)?;
    let mut resources = SceneResources::new();
    let mut renderer = FrameRenderer::new();
    let metrics = MetricsContext::new(&context);

    let (open_ms, loader_calls) = scene::open_scene_timed(&mut session, &mut cache, &args.scene)
        .with_context(|| format!("打开场景 {} 失败", args.scene.display()))?;
    if let Some(sample) = args.time {
        session
            .apply(Command::ViewSetFixedTime { time: Some(sample) })
            .context("设置固定时刻失败")?;
    }
    let cache_after_open = scene::cache_json(&cache);
    let move_plan = if args.mode == BenchMode::Move {
        Some(build_move_plan(&session, args)?)
    } else {
        None
    };
    let mut ctx = BenchContext {
        context: &context,
        pipeline: &pipeline,
        renderer: &mut renderer,
        resources: &mut resources,
        cache: &mut cache,
        metrics: &metrics,
    };

    let motion_start = Instant::now();
    let camera_at = |elapsed_ms: f64| -> Option<Camera> {
        move_plan.as_ref().map(|plan| plan.camera_at(elapsed_ms))
    };

    // 首帧：打开后第一次完整渲染，记录首次可见（离屏帧就绪）时间。
    let first_camera = camera_at(0.0);
    let first_outcome = render_frame(&mut ctx, &session, first_camera, args)?;
    let first_hash = format!("{:016x}", first_outcome.frame_hash);
    let first_stats = state::render_stats_json(&first_outcome.stats);
    let first_render_ms = first_outcome.frame_ms;
    drop(first_outcome);

    // 预热：不计入统计。
    let warmup_started = Instant::now();
    let warmup_configured_ms = args.warmup_ms;
    let mut warmup_frames = 0u64;
    if warmup_configured_ms > 0 {
        loop {
            let elapsed = warmup_started.elapsed().as_secs_f64() * 1000.0;
            let camera = camera_at(elapsed);
            let outcome = render_frame(&mut ctx, &session, camera, args)?;
            warmup_frames += 1;
            if warmup_started.elapsed().as_secs_f64() * 1000.0 >= warmup_configured_ms as f64 {
                let _ = outcome.frame;
                break;
            }
        }
    }
    let warmup_actual_ms = if warmup_configured_ms > 0 {
        warmup_started.elapsed().as_secs_f64() * 1000.0
    } else {
        0.0
    };

    // 采样：直到真实墙钟达到采样时长；逐帧记录原始数据。
    let sample_started = Instant::now();
    let mut frames: Vec<Value> = Vec::new();
    let mut frame_ms_values = Vec::new();
    let mut sync_ms_values = Vec::new();
    let mut render_ms_values = Vec::new();
    let mut interval_values = Vec::new();
    let mut snapshots: Vec<Value> = Vec::new();
    let mut next_snapshot_ms = 0.0_f64;
    let mut last_frame: Option<Frame> = None;
    let mut last_stats: Option<Value> = None;
    let mut last_lighting: Option<stage::environment::FrameLighting>;
    let mut previous_t_ms: Option<f64> = None;
    let mut sample_index = 0u64;
    loop {
        let t_ms = sample_started.elapsed().as_secs_f64() * 1000.0;
        if t_ms >= next_snapshot_ms {
            snapshots.push(snapshot_json(
                t_ms,
                sample_index,
                ctx.metrics,
                ctx.context,
                ctx.resources,
            ));
            next_snapshot_ms = t_ms + args.snapshot_interval_ms as f64;
        }
        let frame_started = Instant::now();
        let motion_elapsed_ms = motion_start.elapsed().as_secs_f64() * 1000.0;
        let camera = camera_at(motion_elapsed_ms);
        let outcome = render_frame(&mut ctx, &session, camera, args)?;
        let frame_ms = outcome.frame_ms;
        let sync_ms = outcome.sync_ms;
        let render_ms = outcome.render_ms;
        let interval_ms = previous_t_ms.map(|previous| t_ms - previous);
        let camera_json = camera.map(|camera| {
            json!({
                "position": camera.position.to_array(),
                "target": camera.target.to_array(),
            })
        });
        let mut raw = json!({
            "frame": sample_index,
            "t_ms": t_ms,
            "frame_wall_ms": frame_started.elapsed().as_secs_f64() * 1000.0,
            "frame_ms": frame_ms,
            "sync_ms": sync_ms,
            "render_ms": render_ms,
            "interval_ms": interval_ms,
            "frame_hash": format!("{:016x}", outcome.frame_hash),
            "uploaded_asset_ids": outcome.sync.uploaded.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            "removed_asset_ids": outcome.sync.removed.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            "instances": outcome.stats.instances,
            "visible_instances": outcome.stats.visible_instances,
            "draw_calls": outcome.stats.draw_calls,
            "triangles": outcome.stats.triangles,
            "motion_elapsed_ms": motion_elapsed_ms,
            "camera": camera_json,
        });
        if let Some(interval) = interval_ms {
            interval_values.push(interval);
        }
        frame_ms_values.push(frame_ms);
        sync_ms_values.push(sync_ms);
        render_ms_values.push(render_ms);
        last_stats.replace(state::render_stats_json(&outcome.stats));
        last_lighting = outcome.lighting.clone();
        last_frame.replace(outcome.frame);
        let _ = &mut raw;
        frames.push(raw);
        sample_index += 1;
        previous_t_ms = Some(t_ms);
        if sample_started.elapsed().as_secs_f64() * 1000.0 >= args.sample_ms as f64 {
            break;
        }
    }
    let sample_end = Instant::now();
    let window_ms = sample_started.elapsed().as_secs_f64() * 1000.0;
    let sample_end_motion_ms = motion_start.elapsed().as_secs_f64() * 1000.0;
    snapshots.push(snapshot_json(
        window_ms,
        sample_index.saturating_sub(1),
        ctx.metrics,
        ctx.context,
        ctx.resources,
    ));
    let _ = sample_end;
    let effective_fps = if window_ms > 0.0 {
        sample_index as f64 / (window_ms / 1000.0)
    } else {
        0.0
    };

    // 同进程热缓存重开：同一 AssetCache 命中时不重新解码，用来区分进程内缓存命中加载。
    let cache_before_warm = scene::cache_json(ctx.cache);
    let mut warm_session = new_session(args.size)?;
    let (warm_open_ms, warm_loader_calls) = scene::open_scene_timed(&mut warm_session, ctx.cache, &args.scene)
        .with_context(|| format!("热缓存重开 {} 失败", args.scene.display()))?;
    let cache_after_warm = scene::cache_json(ctx.cache);

    // 末帧 PNG。
    let mut png_written = None;
    if let Some(path) = &args.png {
        let frame = last_frame.as_ref().ok_or_else(|| anyhow::anyhow!("没有可写出的采样帧"))?;
        image_io::write_atomic(path, &image_io::encode_png(frame.width, frame.height, &frame.rgba)?)?;
        png_written = Some(path.display().to_string());
    }

    // 原始逐帧数据（JSONL）。
    let raw_text = {
        let mut text = String::new();
        for record in &frames {
            text.push_str(&serde_json::to_string(record)?);
            text.push('\n');
        }
        text
    };
    image_io::write_atomic(&args.raw, raw_text.as_bytes())?;

    let environment_json = scene::environment_json(ctx.context, ctx.metrics);
    let camera_info = state::camera_json(&session);
    let lighting_info = state::lighting_json(&session, last_lighting.as_ref());
    let gpu_info = state::gpu_json(ctx.resources);

    let report = json!({
        "tool": "stage --bench",
        "version": env!("CARGO_PKG_VERSION"),
        "generated_local_time": scene::now_local_time(),
        "mode": args.mode.as_str(),
        "options": {
            "scene": args.scene.display().to_string(),
            "size": [args.size.0, args.size.1],
            "warmup_ms": args.warmup_ms,
            "sample_ms": args.sample_ms,
            "snapshot_interval_ms": args.snapshot_interval_ms,
            "sample_count": args.sample_count,
            "time": args.time.map(|sample| sample.format()),
            "move_cycle_ms": args.move_cycle_ms,
            "move_from": args.move_from,
            "move_to": args.move_to,
        },
        "environment": environment_json,
        "scene": {
            "path": args.scene.display().to_string(),
            "open_ms": open_ms,
            "loader_calls_ms": scene::loader_calls_ms(&loader_calls),
            "loader_calls": scene::loader_calls_json(&loader_calls),
            "cache_after_open": cache_after_open,
            "camera": camera_info,
            "lighting": lighting_info,
            "gpu": gpu_info,
            "last_frame_stats": last_stats,
            "first_frame_stats": first_stats,
        },
        "first_frame": {
            "definition": "打开场景后第一次完整离屏渲染（含资产同步、光照求值、快照、绘制与阻塞读回）；无窗口呈现，故为离屏首帧就绪时间而非窗口首次可见时间",
            "open_ms": open_ms,
            "render_ms": first_render_ms,
            "open_plus_render_ms": open_ms + first_render_ms,
            "frame_hash": first_hash,
        },
        "warmup": {
            "configured_ms": warmup_configured_ms,
            "actual_ms": warmup_actual_ms,
            "frames": warmup_frames,
            "counted_in_stats": false,
        },
        "sample": {
            "configured_ms": args.sample_ms,
            "window_ms": window_ms,
            "frames": sample_index,
            "effective_fps": effective_fps,
            "fps_definition": "采样窗口内完成的离屏帧数 ÷ 真实墙钟采样窗口秒数；单帧串行同步渲染，非交互帧率",
            "statistics_definition": stat::definition_json(),
            "frame_ms": stat::stats_json(&frame_ms_values),
            "sync_ms": stat::stats_json(&sync_ms_values),
            "render_ms": stat::stats_json(&render_ms_values),
            "interval_ms": stat::stats_json(&interval_values),
        },
        "move": move_plan.as_ref().map(MovePlan::to_json),
        "motion_end_elapsed_ms": sample_end_motion_ms,
        "render_stats_last": last_stats,
        "snapshots": snapshots,
        "warm_reopen": {
            "definition": "同一进程、同一 AssetCache 内再次打开同一场景：命中进程内已解码缓存，不重新解码资产",
            "open_ms": warm_open_ms,
            "loader_calls_ms": scene::loader_calls_ms(&warm_loader_calls),
            "loader_calls": scene::loader_calls_json(&warm_loader_calls),
            "cache_delta": scene::cache_delta(&cache_before_warm, &cache_after_warm),
            "cache_after": cache_after_warm,
        },
        "outputs": {
            "raw": args.raw.display().to_string(),
            "png": png_written,
        },
        "missing_metrics": {
            "gpu_pass_timings_ms": "wgpu 未启用逐 pass 时间戳查询，无法拆分 GPU 各 pass 耗时；render_ms 为提交+阻塞读回+离屏视口合成的墙钟",
            "gpu_memory_per_process_bytes": "DXGI QueryVideoMemoryInfo 为适配器级（覆盖全部使用该适配器的进程），不是本进程独占显存；本进程 wgpu 分配见 snapshots[].memory.wgpu_allocator",
            "frame_present_vsync_ms": "无头离屏探测无窗口呈现，不含 vsync/合成器等待",
            "first_visible_window_ms": "无窗口；first_frame 为离屏首帧就绪时间，窗口首次可见时间见 stage-editor 视口测量",
            "disk_cold_io_controlled": "未清空操作系统文件缓存；open_ms 为进程内 AssetCache 冷态（每次新进程），系统磁盘缓存可能已命中",
            "ui_gpu_wait_and_pixel_convert_ms": "无 UI 合成与像素格式转换；相关耗时仅 stage-editor 视口测量记录",
        },
    });
    image_io::write_atomic(&args.report, serde_json::to_string_pretty(&report)?.as_bytes())?;
    println!(
        "bench: mode={} open_ms={:.3} first_frame_ms={:.3} frames={} window_ms={:.1} fps={:.2} report={}",
        args.mode.as_str(),
        open_ms,
        first_render_ms,
        sample_index,
        window_ms,
        effective_fps,
        args.report.display()
    );
    Ok(())
}

fn new_session(size: (u32, u32)) -> Result<EditorSession> {
    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(size.0, size.1)?;
    match environment::host_local_time() {
        Ok(sample) => {
            if let Err(error) = session.set_host_time_sample(sample) {
                eprintln!("stage: 宿主时间样本无效：{error:#}");
            }
        }
        Err(error) => eprintln!("stage: 宿主时间采样失败：{error:#}"),
    }
    Ok(session)
}

fn build_move_plan(session: &EditorSession, args: &BenchArgs) -> Result<MovePlan> {
    let presets = session.camera_presets();
    if presets.is_empty() {
        bail!("--mode move 需要场景内至少两个机位预设；当前没有任何机位预设");
    }
    let default_id = session.default_camera_id();
    let active_id = session.active_camera().map(str::to_string);
    let from_id = args
        .move_from
        .clone()
        .or(active_id)
        .or_else(|| default_id.clone())
        .or_else(|| presets.first().map(|preset| preset.id.clone()))
        .ok_or_else(|| anyhow::anyhow!("无法确定运镜起始机位"))?;
    let from_preset = presets
        .iter()
        .find(|preset| preset.id == from_id)
        .ok_or_else(|| anyhow::anyhow!("运镜起始机位不存在：{from_id}"))?;
    let to_id = match &args.move_to {
        Some(id) => id.clone(),
        None => presets
            .iter()
            .find(|preset| preset.id != from_id && Some(&preset.id) == default_id.as_ref())
            .or_else(|| presets.iter().find(|preset| preset.id != from_id))
            .map(|preset| preset.id.clone())
            .ok_or_else(|| anyhow::anyhow!("运镜需要第二个机位预设：场景内只有 {from_id}，请显式指定或新增机位"))?,
    };
    ensure!(to_id != from_id, "运镜起止机位不能相同：{from_id}");
    let to_preset = presets
        .iter()
        .find(|preset| preset.id == to_id)
        .ok_or_else(|| anyhow::anyhow!("运镜结束机位不存在：{to_id}"))?;
    let aspect = session
        .output_aspect()
        .map(|output| output.ratio())
        .unwrap_or(args.size.0 as f32 / args.size.1.max(1) as f32);
    let from_camera = stage::camera::camera_from_preset(from_preset, aspect)?;
    let to_camera = stage::camera::camera_from_preset(to_preset, aspect)?;
    Ok(MovePlan {
        from_id,
        to_id,
        from: CameraPose::from_camera(&from_camera),
        to: CameraPose::from_camera(&to_camera),
        aspect,
        cycle_ms: args.move_cycle_ms,
    })
}

fn render_frame(
    ctx: &mut BenchContext<'_>,
    session: &EditorSession,
    camera: Option<Camera>,
    args: &BenchArgs,
) -> Result<FrameOutcome> {
    ctx.renderer.render(
        ctx.context,
        ctx.pipeline,
        ctx.resources,
        &FrameRequest {
            session,
            camera,
            size: args.size,
            sample_count: args.sample_count,
        },
    )
}

fn snapshot_json(
    t_ms: f64,
    frame_index: u64,
    metrics: &MetricsContext,
    context: &GpuContext,
    resources: &SceneResources,
) -> Value {
    json!({
        "t_ms": t_ms,
        "frame_index": frame_index,
        "memory": metrics.sample(context),
        "gpu": state::gpu_json(resources),
    })
}

fn preflight_bench(args: &BenchArgs) -> Result<()> {
    let mut inputs = vec![IoPath::new(
        format!("--bench {}", args.scene.display()),
        &args.scene,
    )];
    for dep in storage::declared_scene_dependencies(&args.scene) {
        inputs.push(IoPath::new(
            format!("--bench 依赖 {}", dep.display()),
            dep,
        ));
    }
    let mut outputs = vec![
        IoPath::new("--report", &args.report),
        IoPath::new("--raw", &args.raw),
    ];
    if let Some(png) = &args.png {
        outputs.push(IoPath::new("--png", png));
    }
    preflight::check_io(&inputs, &outputs)
}
