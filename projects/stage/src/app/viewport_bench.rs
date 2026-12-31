//! stage-editor 真实视口专项测量：真实窗口事件循环下连续运镜的逐帧耗时与读回/转换拆分。
//!
//! 运镜由定时器按真实经过时间派发 `ViewOrbit`，不是脚本定步；本测量只对现有视口渲染调用
//! 追加最小分段计时，不改变渲染算法。缺失指标单列，不把离屏吞吐当作交互帧率。

use std::{
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use gpui_kit::*;
use stage::{
    camera::{Camera, CameraPose},
    editor::Command,
    render::RenderStats,
};

use super::{
    editor::StageEditor,
    gpu::RenderTiming,
    viewport_bench_report::{build_report, process_memory},
};

/// 视口专项测量的命令行选项。
#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub report: PathBuf,
    pub warmup_ms: u64,
    pub sample_ms: u64,
    pub yaw_rate_dps: f32,
    pub pitch_rate_dps: f32,
    pub timer_wait_ms: u64,
    pub expect_viewport_px: Option<(u32, u32)>,
}

/// 测量阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    WaitingForLayout,
    Warmup,
    Sampling,
    Finished,
}

/// 一帧采样记录（仅采样阶段保存；预热帧只计数）。
#[derive(Debug, Clone)]
pub(super) struct FrameSample {
    pub index: u64,
    pub start_since_sample_ms: f64,
    pub end_since_sample_ms: f64,
    pub interval_ms: Option<f64>,
    pub since_launch_ms: f64,
    pub render_total_ms: f64,
    pub asset_sync_ms: f64,
    pub lighting_ms: f64,
    pub snapshot_ms: f64,
    pub viewport_render_ms: f64,
    pub cpu_convert_ms: f64,
    pub frame_total_ms: f64,
    pub camera_position: [f32; 3],
    pub camera_target: [f32; 3],
    pub viewport_px: [u32; 2],
    pub warnings: usize,
}

static LAUNCH_STARTED: OnceLock<Instant> = OnceLock::new();
static BENCH_FAILURE: Mutex<Option<String>> = Mutex::new(None);

/// 记录进程启动入口时刻（run_from_args 开头调用），用于首次可见时间。
pub fn mark_launch_start() {
    let _ = LAUNCH_STARTED.set(Instant::now());
}

/// 自进程入口到当前的毫秒数；未标记时为 None。
pub fn launch_elapsed_ms() -> Option<f64> {
    LAUNCH_STARTED
        .get()
        .map(|started| started.elapsed().as_secs_f64() * 1000.0)
}

/// 取出并清空测量失败信息（退出事件循环后由入口转成非零退出码）。
pub fn take_failure() -> Option<String> {
    BENCH_FAILURE.lock().ok().and_then(|mut guard| guard.take())
}

fn set_failure(message: String) {
    if let Ok(mut guard) = BENCH_FAILURE.lock() {
        *guard = Some(message);
    }
}

/// 视口测量状态（挂在 StageEditor 上，测量结束即写入报告并退出）。
pub struct ViewportBenchState {
    pub(super) options: BenchOptions,
    pub(super) window_logical: (f32, f32),
    pub(super) created_at: Instant,
    pub(super) gpu_unavailable: bool,
    pub(super) phase: Phase,
    pub(super) first_frame_ready_at: Option<Instant>,
    pub(super) first_frame_since_launch_ms: Option<f64>,
    pub(super) first_frame_since_window_ms: Option<f64>,
    pub(super) warmup_started: Option<Instant>,
    pub(super) warmup_frames: u64,
    pub(super) sample_started: Option<Instant>,
    pub(super) samples: Vec<FrameSample>,
    pub(super) previous_frame_started: Option<Instant>,
    pub(super) previous_tick: Option<Instant>,
    pub(super) start_pose: Option<CameraPose>,
    pub(super) end_pose: Option<CameraPose>,
    pub(super) memory_start: serde_json::Value,
    pub(super) memory_end: serde_json::Value,
    pub(super) warnings: Vec<String>,
    pub(super) errors: Vec<String>,
    pub(super) error_count: u64,
    pub(super) finished_at: Option<Instant>,
    pub(super) finished: bool,
    pub(super) last_stats: Option<RenderStats>,
    tick_scheduled: bool,
}

impl ViewportBenchState {
    pub(super) fn new(
        options: BenchOptions,
        window_logical: (f32, f32),
        created_at: Instant,
        gpu_unavailable: bool,
    ) -> Self {
        Self {
            options,
            window_logical,
            created_at,
            gpu_unavailable,
            phase: Phase::WaitingForLayout,
            first_frame_ready_at: None,
            first_frame_since_launch_ms: None,
            first_frame_since_window_ms: None,
            warmup_started: None,
            warmup_frames: 0,
            sample_started: None,
            samples: Vec::new(),
            previous_frame_started: None,
            previous_tick: None,
            start_pose: None,
            end_pose: None,
            memory_start: serde_json::Value::Null,
            memory_end: serde_json::Value::Null,
            warnings: Vec::new(),
            errors: Vec::new(),
            error_count: 0,
            finished_at: None,
            finished: false,
            last_stats: None,
            tick_scheduled: false,
        }
    }

    /// 记录一帧渲染：首帧就绪时刻、预热计数或采样明细。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_frame(
        &mut self,
        started: Instant,
        ended: Instant,
        timing: RenderTiming,
        cpu_convert_ms: f64,
        warnings: &[String],
        camera: &Camera,
        viewport_px: (u32, u32),
        stats: RenderStats,
    ) {
        if self.finished || self.phase == Phase::Finished {
            return;
        }
        if self.first_frame_ready_at.is_none() {
            self.first_frame_ready_at = Some(ended);
            self.first_frame_since_launch_ms = launch_elapsed_ms();
            self.first_frame_since_window_ms = Some(
                ended.duration_since(self.created_at).as_secs_f64() * 1000.0,
            );
        }
        for warning in warnings {
            if self.warnings.len() < 20 && !self.warnings.iter().any(|existing| existing == warning)
            {
                self.warnings.push(warning.clone());
            }
        }
        self.last_stats = Some(stats);
        let since_launch_ms = launch_elapsed_ms().unwrap_or(-1.0);
        match self.phase {
            Phase::Warmup => self.warmup_frames += 1,
            Phase::Sampling => {
                let Some(sample_started) = self.sample_started else {
                    return;
                };
                let start_ms = started.duration_since(sample_started).as_secs_f64() * 1000.0;
                let end_ms = ended.duration_since(sample_started).as_secs_f64() * 1000.0;
                let interval_ms = self
                    .previous_frame_started
                    .map(|previous| started.duration_since(previous).as_secs_f64() * 1000.0);
                self.previous_frame_started = Some(started);
                let index = self.samples.len() as u64;
                self.samples.push(FrameSample {
                    index,
                    start_since_sample_ms: start_ms,
                    end_since_sample_ms: end_ms,
                    interval_ms,
                    since_launch_ms,
                    render_total_ms: timing.total_ms,
                    asset_sync_ms: timing.asset_sync_ms,
                    lighting_ms: timing.lighting_ms,
                    snapshot_ms: timing.snapshot_ms,
                    viewport_render_ms: timing.viewport_render_ms,
                    cpu_convert_ms,
                    frame_total_ms: timing.total_ms + cpu_convert_ms,
                    camera_position: camera.position.to_array(),
                    camera_target: camera.target.to_array(),
                    viewport_px: [viewport_px.0, viewport_px.1],
                    warnings: warnings.len(),
                });
            }
            Phase::WaitingForLayout | Phase::Finished => {}
        }
    }

    /// 记录一次错误（保留前 8 条不同消息，同时累计总次数）。
    pub(super) fn record_error(&mut self, message: String) {
        self.error_count += 1;
        if self.errors.len() < 8 && !self.errors.iter().any(|existing| existing == &message) {
            self.errors.push(message);
        }
    }

    /// 失败摘要：错误与空样本。
    pub(super) fn problem_summary(&self) -> Option<String> {
        let mut parts = self.errors.clone();
        let listed = self.errors.len() as u64;
        if self.error_count > listed {
            parts.push(format!("另有 {} 次重复错误", self.error_count - listed));
        }
        if self.samples.is_empty() {
            parts.push("采样阶段没有完成任何帧".to_string());
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("；"))
        }
    }
}

impl StageEditor {
    /// 在每帧渲染后推进视口测量：布局就绪 → 预热 → 采样 → 写报告退出。
    pub fn ensure_viewport_bench_tick(&mut self, cx: &mut Context<Self>) {
        let Some(bench) = self.bench.as_ref() else {
            return;
        };
        if bench.finished || bench.tick_scheduled {
            return;
        }
        match bench.phase {
            Phase::WaitingForLayout => {
                if bench.gpu_unavailable || self.gpu.is_none() {
                    self.finish_viewport_bench(
                        cx,
                        Some("GPU 渲染初始化失败，无法进行真实视口测量".into()),
                    );
                    return;
                }
                if !self.json_printed
                    || self.frame.is_none()
                    || self.viewport_px.0 == 0
                    || self.viewport_px.1 == 0
                    || bench.first_frame_ready_at.is_none()
                {
                    if bench.created_at.elapsed().as_secs_f64() >= 60.0 {
                        self.finish_viewport_bench(
                            cx,
                            Some("等待视口布局与首帧超时（60 秒）".into()),
                        );
                    }
                    return;
                }
                let now = Instant::now();
                let viewport_px = self.viewport_px;
                let bench = self.bench.as_mut().expect("bench 存在");
                if let Some(expected) = bench.options.expect_viewport_px
                    && viewport_px != expected
                {
                    bench.record_error(format!(
                        "实际视口像素 {}x{} 与参考 {}x{} 不一致",
                        viewport_px.0, viewport_px.1, expected.0, expected.1
                    ));
                }
                bench.phase = Phase::Warmup;
                bench.warmup_started = Some(now);
                bench.previous_tick = Some(now);
                bench.memory_start = process_memory();
                self.schedule_bench_tick(cx);
            }
            Phase::Warmup | Phase::Sampling => self.schedule_bench_tick(cx),
            Phase::Finished => {}
        }
    }

    fn schedule_bench_tick(&mut self, cx: &mut Context<Self>) {
        let Some(bench) = self.bench.as_mut() else {
            return;
        };
        if bench.tick_scheduled || bench.finished {
            return;
        }
        bench.tick_scheduled = true;
        let wait_ms = bench.options.timer_wait_ms.max(1);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(wait_ms))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(bench) = this.bench.as_mut() {
                    bench.tick_scheduled = false;
                }
                this.step_viewport_bench(cx);
            });
        })
        .detach();
    }

    /// 定时器回调：按真实 dt 派发连续环绕，推进阶段并在采样结束后落盘退出。
    pub(super) fn step_viewport_bench(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.bench.as_ref() else {
            return;
        };
        if state.finished || !matches!(state.phase, Phase::Warmup | Phase::Sampling) {
            return;
        }
        let now = Instant::now();
        let previous = state.previous_tick.unwrap_or(now);
        let dt = now.duration_since(previous).as_secs_f64();
        let yaw = state.options.yaw_rate_dps * dt as f32;
        let pitch = state.options.pitch_rate_dps * dt as f32;
        if yaw != 0.0 || pitch != 0.0 {
            match self.session.apply(Command::ViewOrbit {
                yaw_degrees: yaw,
                pitch_degrees: pitch,
            }) {
                Ok(effect) => {
                    if effect.model_changed {
                        self.rev += 1;
                    }
                }
                Err(error) => {
                    let message = format!("连续运镜 ViewOrbit 失败（dt={dt:.4}s）：{error:#}");
                    if let Some(bench) = self.bench.as_mut() {
                        bench.record_error(message);
                    }
                    self.finish_viewport_bench(cx, None);
                    return;
                }
            }
        }
        let Some(bench) = self.bench.as_mut() else {
            return;
        };
        bench.previous_tick = Some(now);
        match bench.phase {
            Phase::Warmup => {
                let elapsed = bench
                    .warmup_started
                    .map(|started| now.duration_since(started).as_secs_f64() * 1000.0)
                    .unwrap_or(0.0);
                if elapsed >= bench.options.warmup_ms as f64 {
                    bench.phase = Phase::Sampling;
                    bench.sample_started = Some(now);
                    bench.previous_frame_started = None;
                    bench.start_pose = Some(CameraPose::from_camera(self.session.camera()));
                }
            }
            Phase::Sampling => {
                let elapsed = bench
                    .sample_started
                    .map(|started| now.duration_since(started).as_secs_f64() * 1000.0)
                    .unwrap_or(0.0);
                if elapsed >= bench.options.sample_ms as f64 {
                    self.finish_viewport_bench(cx, None);
                    return;
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn finish_viewport_bench(
        &mut self,
        cx: &mut Context<Self>,
        extra_error: Option<String>,
    ) {
        let Some(mut bench) = self.bench.take() else {
            return;
        };
        if bench.finished {
            self.bench = Some(bench);
            return;
        }
        bench.end_pose = Some(CameraPose::from_camera(self.session.camera()));
        bench.memory_end = process_memory();
        bench.finished_at = Some(Instant::now());
        bench.phase = Phase::Finished;
        if let Some(expected) = bench.options.expect_viewport_px
            && self.viewport_px != expected
        {
            let message = format!(
                "实际视口像素 {}x{} 与参考 {}x{} 不一致",
                self.viewport_px.0,
                self.viewport_px.1,
                expected.0,
                expected.1
            );
            if !bench.errors.iter().any(|existing| existing == &message) {
                bench.record_error(message);
            }
        }
        if let Some(error) = extra_error {
            bench.record_error(error);
        }
        let report = build_report(self, &bench);
        let write_result = serde_json::to_string_pretty(&report)
            .map_err(|error| format!("序列化报告失败：{error}"))
            .and_then(|text| {
                stage::image_io::write_atomic(&bench.options.report, text.as_bytes())
                    .map_err(|error| format!("写入报告失败：{error:#}"))
            });
        if let Err(error) = write_result {
            bench.record_error(error);
        }
        bench.finished = true;
        match bench.problem_summary() {
            Some(problems) => {
                set_failure(format!("viewport-bench 未通过：{problems}"));
                eprintln!("stage-editor: viewport-bench 未通过：{problems}");
                self.last_result = format!("viewport-bench 未通过：{problems}");
                self.last_error = true;
            }
            None => {
                let summary = format!(
                    "viewport-bench 完成：{} 帧，报告 {}",
                    bench.samples.len(),
                    bench.options.report.display()
                );
                println!("viewport-bench: {summary}");
                self.last_result = summary;
                self.last_error = false;
            }
        }
        self.bench = Some(bench);
        cx.quit();
    }
}

