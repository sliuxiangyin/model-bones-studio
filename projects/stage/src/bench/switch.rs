//! 场景往返切换探测（--switch-loop）：A↔B 多轮、存活对象与资源核对、损坏场景保留验证。

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use stage::{
    asset::{AssetCache, AssetData},
    cli::SwitchLoopArgs,
    editor::{Command, EditorSession, Mode},
    image_io, persist,
    preflight::{self, IoPath},
    render::{self, GpuContext, ScenePipeline, SceneResources},
    storage,
};

use super::{
    frame::{FrameOutcome, FrameRenderer, FrameRequest},
    metrics::MetricsContext,
    scene, state,
    switch_report::{
        compact_state, cycle_summary, planned_shots, preserved_flags, summarize, verify_summary,
        write_shots,
    },
};

struct StepContext<'a> {
    context: &'a GpuContext,
    pipeline: &'a ScenePipeline,
    renderer: &'a mut FrameRenderer,
    resources: &'a mut SceneResources,
    cache: &'a mut AssetCache,
    metrics: &'a MetricsContext,
}

/// 执行场景往返切换探测并写出报告与可选截图。
pub fn run_switch_loop(args: &SwitchLoopArgs) -> Result<()> {
    let shot_paths = planned_shots(args);
    preflight_switch(args, &shot_paths)?;
    ensure!(args.scene_a.is_file(), "场景 A 不存在：{}", args.scene_a.display());
    ensure!(args.scene_b.is_file(), "场景 B 不存在：{}", args.scene_b.display());

    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(args.size.0, args.size.1)?;
    match stage::environment::host_local_time() {
        Ok(sample) => {
            if let Err(error) = session.set_host_time_sample(sample) {
                eprintln!("stage: 宿主时间样本无效：{error:#}");
            }
        }
        Err(error) => eprintln!("stage: 宿主时间采样失败：{error:#}"),
    }
    let mut cache = AssetCache::new();
    let context = render::create_context()?;
    let pipeline = ScenePipeline::new(&context)?;
    let mut resources = SceneResources::new();
    let mut renderer = FrameRenderer::new();
    let metrics = MetricsContext::new(&context);
    let environment = scene::environment_json(&context, &metrics);
    let mut ctx = StepContext {
        context: &context,
        pipeline: &pipeline,
        renderer: &mut renderer,
        resources: &mut resources,
        cache: &mut cache,
        metrics: &metrics,
    };

    let run = execute_rounds(&mut ctx, &mut session, args, &shot_paths)?;
    let shots = write_shots(args, &shot_paths, &run.shot_bytes)?;
    let summary = summarize(&run, args);
    let report = json!({
        "tool": "stage --switch-loop",
        "version": env!("CARGO_PKG_VERSION"),
        "generated_local_time": scene::now_local_time(),
        "scene_a": args.scene_a.display().to_string(),
        "scene_b": args.scene_b.display().to_string(),
        "rounds": args.rounds,
        "size": [args.size.0, args.size.1],
        "options": {
            "time": args.time.map(|sample| sample.format()),
            "sample_count": args.sample_count,
            "shots_dir": args.shots_dir.as_ref().map(|dir| dir.display().to_string()),
            "corrupt": args.corrupt.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
        },
        "environment": environment,
        "initial_a": run.records[0],
        "cycles": run.cycles,
        "steps": run.records,
        "corrupt_attempts": run.corrupt,
        "shots_written": shots,
        "summary": summary,
    });
    image_io::write_atomic(&args.report, serde_json::to_string_pretty(&report)?.as_bytes())?;
    println!(
        "switch-loop: rounds={} steps={} corrupt_attempts={} stale_clean={} a_repeatable={} report={}",
        args.rounds,
        run.records.len(),
        run.corrupt.len(),
        summary["stale_resources_clean_all_steps"],
        summary["a_objects_repeatable_all_rounds"],
        args.report.display()
    );
    verify_summary(&summary)?;
    Ok(())
}

pub(super) struct RunOutput {
    pub(super) records: Vec<Value>,
    pub(super) cycles: Vec<Value>,
    pub(super) corrupt: Vec<Value>,
    shot_bytes: Vec<Option<Vec<u8>>>,
}

fn execute_rounds(
    ctx: &mut StepContext<'_>,
    session: &mut EditorSession,
    args: &SwitchLoopArgs,
    shot_paths: &[PathBuf],
) -> Result<RunOutput> {
    let mut records = Vec::new();
    let mut cycles = Vec::new();
    let mut corrupt = Vec::new();
    let mut shot_bytes = Vec::new();

    let (a_initial, png) = run_step(ctx, session, args, "A0", "A", &args.scene_a)?;
    let a_initial_fingerprint = a_initial["snapshot_fingerprint"].clone();
    let a_initial_objects = a_initial["objects"].clone();
    let a_initial_camera = a_initial["camera"].clone();
    let a_initial_hash = a_initial["frame_hash"].clone();
    records.push(a_initial);
    shot_bytes.push(png);

    let mut previous_b: Option<Value> = None;
    for round in 1..=args.rounds {
        let b_label = format!("B{round}");
        let (b_step, png) = run_step(ctx, session, args, &b_label, "B", &args.scene_b)?;
        shot_bytes.push(png);
        if round == 1 {
            run_corrupt(ctx, session, args, "after_b_round_1", &mut corrupt)?;
        }
        let a_label = format!("A{round}");
        let (a_step, png) = run_step(ctx, session, args, &a_label, "A", &args.scene_a)?;
        shot_bytes.push(png);
        let summary = cycle_summary(
            round,
            &a_step,
            &b_step,
            &a_initial_fingerprint,
            &a_initial_objects,
            &a_initial_camera,
            &a_initial_hash,
            previous_b.as_ref(),
        );
        cycles.push(summary);
        previous_b = Some(b_step["snapshot_fingerprint"].clone());
        records.push(b_step);
        records.push(a_step);
    }

    run_corrupt(ctx, session, args, "final_a", &mut corrupt)?;
    debug_assert_eq!(records.len(), 1 + args.rounds as usize * 2);
    debug_assert_eq!(shot_paths.len(), records.len());
    Ok(RunOutput {
        records,
        cycles,
        corrupt,
        shot_bytes,
    })
}

fn run_corrupt(
    ctx: &mut StepContext<'_>,
    session: &mut EditorSession,
    args: &SwitchLoopArgs,
    phase: &str,
    out: &mut Vec<Value>,
) -> Result<()> {
    for path in &args.corrupt {
        out.push(corrupt_attempt(ctx, session, args, path, phase)?);
    }
    Ok(())
}

fn run_step(
    ctx: &mut StepContext<'_>,
    session: &mut EditorSession,
    args: &SwitchLoopArgs,
    step: &str,
    scene_label: &str,
    path: &Path,
) -> Result<(Value, Option<Vec<u8>>)> {
    let (open_ms, loader_calls) = scene::open_scene_timed(session, ctx.cache, path)
        .with_context(|| format!("打开场景 {} 失败", path.display()))?;
    if let Some(sample) = args.time {
        session
            .apply(Command::ViewSetFixedTime { time: Some(sample) })
            .context("设置固定时刻失败")?;
    }
    let outcome = render_now(ctx, session, args)?;
    let png = if args.shots_dir.is_some() {
        Some(image_io::encode_png(
            outcome.frame.width,
            outcome.frame.height,
            &outcome.frame.rgba,
        )?)
    } else {
        None
    };
    let state = state::scene_state_json(
        session,
        ctx.cache,
        ctx.resources,
        outcome.lighting.as_ref(),
    )?;
    let memory = ctx.metrics.sample(ctx.context);
    let mut record = build_step_record(
        step,
        scene_label,
        path,
        open_ms,
        &loader_calls,
        &outcome,
        &state,
        &memory,
        scene::cache_json(ctx.cache),
    )?;
    if let Some(dir) = &args.shots_dir
        && let Some(object) = record.as_object_mut()
    {
        object.insert(
            "shot".into(),
            json!(dir.join(shot_filename(step)).display().to_string()),
        );
    }
    Ok((record, png))
}

#[allow(clippy::too_many_arguments)]
fn build_step_record(
    step: &str,
    scene_label: &str,
    path: &Path,
    open_ms: f64,
    loader_calls: &[(String, f64)],
    outcome: &FrameOutcome,
    state: &Value,
    memory: &Value,
    cache: Value,
) -> Result<Value> {
    let mut map = Map::new();
    map.insert("step".into(), json!(step));
    map.insert("scene".into(), json!(scene_label));
    map.insert("path".into(), json!(path.display().to_string()));
    map.insert("open_ms".into(), json!(open_ms));
    map.insert("loader_calls_ms".into(), json!(scene::loader_calls_ms(loader_calls)));
    map.insert("loader_calls".into(), scene::loader_calls_json(loader_calls));
    map.insert("frame_ms".into(), json!(outcome.frame_ms));
    map.insert("sync_ms".into(), json!(outcome.sync_ms));
    map.insert("render_ms".into(), json!(outcome.render_ms));
    map.insert(
        "sync".into(),
        json!({
            "removed_asset_ids": outcome.sync.removed.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            "uploaded_asset_ids": outcome.sync.uploaded.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            "failed": outcome.sync.failed.iter().map(|(id, error)| json!({"id": id.as_str(), "error": error})).collect::<Vec<_>>(),
        }),
    );
    map.insert("warnings".into(), json!(outcome.warnings));
    map.insert("time_source".into(), json!(outcome.time_source));
    map.insert("frame_hash".into(), json!(format!("{:016x}", outcome.frame_hash)));
    map.insert("frame_size".into(), json!([outcome.frame.width, outcome.frame.height]));
    map.insert("render".into(), state::render_stats_json(&outcome.stats));
    map.insert("cache_after".into(), cache);
    map.insert("memory".into(), memory.clone());
    for key in [
        "document_path",
        "object_count",
        "visible_count",
        "snapshot_fingerprint",
        "bounds",
        "asset_ref_counts",
        "objects",
        "asset_refs",
        "camera",
        "lighting",
        "gpu",
        "stale",
    ] {
        if let Some(value) = state.get(key) {
            map.insert(key.to_string(), value.clone());
        }
    }
    Ok(Value::Object(map))
}

fn shot_filename(step: &str) -> String {
    if step == "A0" {
        return "a0.png".to_string();
    }
    let kind = step
        .chars()
        .next()
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or('a');
    let round: u32 = step.get(1..).and_then(|rest| rest.parse().ok()).unwrap_or(0);
    format!("{kind}{round:02}.png")
}

fn core_state(session: &EditorSession, resources: &SceneResources) -> Result<Value> {
    let snapshot = session.snapshot()?;
    let refcounts: Map<String, Value> = snapshot
        .asset_refcounts
        .iter()
        .map(|(asset, count)| (asset.as_str().to_string(), json!(*count)))
        .collect();
    Ok(json!({
        "document_path": session.document_path().map(|path| path.display().to_string()),
        "snapshot_fingerprint": state::snapshot_fingerprint(&snapshot),
        "object_count": snapshot.instances.len(),
        "objects": state::objects_json(&snapshot),
        "asset_ref_counts": Value::Object(refcounts),
        "asset_ids": session.asset_ids().iter().map(|id| id.as_str().to_string()).collect::<Vec<_>>(),
        "camera": state::camera_json(session),
        "gpu": state::gpu_json(resources),
        "stale": state::stale_checks_json(session, resources),
    }))
}

fn corrupt_attempt(
    ctx: &mut StepContext<'_>,
    session: &mut EditorSession,
    args: &SwitchLoopArgs,
    path: &Path,
    phase: &str,
) -> Result<Value> {
    let before = core_state(session, ctx.resources)?;
    let before_render = render_now(ctx, session, args)?;
    let before_hash = format!("{:016x}", before_render.frame_hash);

    let opened = {
        let cache = &mut *ctx.cache;
        let mut loader = |asset_path: &Path| -> Result<Arc<AssetData>> { cache.load(asset_path) };
        persist::open_scene_file(session, path, &mut loader)
    };
    let (opened_ok, message) = match opened {
        Ok(summary) => (true, summary),
        Err(error) => (false, format!("{error:#}")),
    };
    let after_render = render_now(ctx, session, args);
    let (after_hash, render_after_error, render_after_ms) = match &after_render {
        Ok(outcome) => (
            Some(format!("{:016x}", outcome.frame_hash)),
            None,
            Some(outcome.frame_ms),
        ),
        Err(error) => (None, Some(format!("{error:#}")), None),
    };
    let after = core_state(session, ctx.resources)?;
    let preserved = preserved_flags(&before, &after, &before_hash, after_hash.as_deref());
    Ok(json!({
        "phase": phase,
        "path": path.display().to_string(),
        "failed_as_expected": !opened_ok,
        "unexpected_opened": opened_ok,
        "message": message,
        "before": compact_state(&before, Some(&before_hash)),
        "after": compact_state(&after, after_hash.as_deref()),
        "render_after_ms": render_after_ms,
        "render_after_error": render_after_error,
        "preserved": preserved,
    }))
}

fn render_now(
    ctx: &mut StepContext<'_>,
    session: &EditorSession,
    args: &SwitchLoopArgs,
) -> Result<FrameOutcome> {
    ctx.renderer.render(
        ctx.context,
        ctx.pipeline,
        ctx.resources,
        &FrameRequest {
            session,
            camera: None,
            size: args.size,
            sample_count: args.sample_count,
        },
    )
}

fn preflight_switch(args: &SwitchLoopArgs, shots: &[PathBuf]) -> Result<()> {
    let mut inputs = Vec::new();
    let mut push_scene = |label: &str, path: &Path| {
        inputs.push(IoPath::new(label.to_string(), path));
        for dep in storage::declared_scene_dependencies(path) {
            inputs.push(IoPath::new(format!("{label} 依赖 {}", dep.display()), dep));
        }
    };
    push_scene("--switch-loop", &args.scene_a);
    push_scene("--scene-b", &args.scene_b);
    for path in &args.corrupt {
        inputs.push(IoPath::new(format!("--corrupt {}", path.display()), path));
    }
    if let Some(dir) = &args.shots_dir
        && dir.exists()
        && !dir.is_dir()
    {
        bail!("--shots-dir 不是目录：{}", dir.display());
    }
    let mut outputs = vec![IoPath::new("--report", &args.report)];
    for (index, path) in shots.iter().enumerate() {
        outputs.push(IoPath::new(format!("--shots-dir 第 {} 张", index + 1), path));
    }
    preflight::check_io(&inputs, &outputs)
}
