//! 实时舞台界面状态：GPU 引擎、动作/导播/灯光命令、演示脚本、子窗口同步与实时报告。

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use glam::Vec3;
use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};
use stage::{
    character::{
        CharacterAsset, CharacterSummary, LoadOptions, Performance, PerformanceCommand,
        PerformanceFrame,
    },
    image_io::write_atomic,
    render::{self, GpuContext},
    show::{
        DirectedCamera, Director, GpuCharacter, SHADOW_MAP_SIZE, SHOW_MSAA_SAMPLES, ShotSize,
        ShowFrameParams, ShowRenderStats, ShowRenderer, StageLighting, TrackingMode,
    },
};

use super::{
    LiveConfig,
    native::{self, ChildViewport, ViewportEvent},
};

/// 视口面板在窗口逻辑像素里的矩形（由界面测量回调写入）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewportRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 可调节的灯光参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightParam {
    KeyIntensity,
    KeyAngle,
    KeyAzimuth,
    KeyElevation,
    FillIntensity,
    FillAzimuth,
    Ambient,
    Background,
}

impl LightParam {
    pub fn apply(self, lighting: &mut StageLighting, direction: f32) {
        match self {
            LightParam::KeyIntensity => {
                lighting.key_intensity =
                    round2((lighting.key_intensity + direction * 0.2).clamp(0.0, 4.0));
            }
            LightParam::KeyAngle => {
                lighting.key_angle_deg =
                    ((lighting.key_angle_deg + direction * 4.0).clamp(8.0, 80.0) * 10.0).round()
                        / 10.0;
            }
            LightParam::KeyAzimuth => {
                lighting.key_azimuth_deg =
                    ((lighting.key_azimuth_deg + direction * 10.0).clamp(-180.0, 180.0) * 10.0)
                        .round()
                        / 10.0;
            }
            LightParam::KeyElevation => {
                lighting.key_elevation_deg =
                    ((lighting.key_elevation_deg + direction * 5.0).clamp(6.0, 82.0) * 10.0)
                        .round()
                        / 10.0;
            }
            LightParam::FillIntensity => {
                lighting.fill_intensity =
                    round2((lighting.fill_intensity + direction * 0.1).clamp(0.0, 3.0));
            }
            LightParam::FillAzimuth => {
                lighting.fill_azimuth_deg =
                    ((lighting.fill_azimuth_deg + direction * 15.0).clamp(-180.0, 180.0) * 10.0)
                        .round()
                        / 10.0;
            }
            LightParam::Ambient => {
                lighting.ambient_intensity =
                    round2((lighting.ambient_intensity + direction * 0.03).clamp(0.0, 1.0));
            }
            LightParam::Background => {
                lighting.background_intensity =
                    round2((lighting.background_intensity + direction * 0.15).clamp(0.2, 2.5));
            }
        }
        lighting.sanitize();
    }
}

fn round2(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

fn round(value: f32, digits: i32) -> f64 {
    let factor = 10f64.powi(digits);
    (f64::from(value) * factor).round() / factor
}

/// 实时渲染引擎：角色、动作、导播、灯光与舞台渲染器。
pub struct Engine {
    pub context: GpuContext,
    pub asset: CharacterAsset,
    pub summary: CharacterSummary,
    pub performance: Performance,
    pub director: Director,
    pub lighting: StageLighting,
    pub renderer: ShowRenderer,
    pub character: GpuCharacter,
}

impl Engine {
    pub fn new(config: &LiveConfig, aspect: f32) -> Result<Self> {
        let path = config
            .character_path
            .clone()
            .unwrap_or_else(CharacterAsset::default_path);
        let load_options = LoadOptions {
            target_height_m: config.target_height_m,
            idle_clip: config.idle_clip.clone(),
            walk_clip: config.walk_clip.clone(),
            walk_speed_override_mps: config.walk_speed_override_mps,
            ..Default::default()
        };
        let asset = CharacterAsset::load_with_options(&path, &load_options)
            .with_context(|| format!("加载角色失败：{}", path.display()))?;
        let summary = asset.summary();
        let performance = Performance::new(&asset).context("初始化角色动作状态机失败")?;
        let context = render::create_context().context("创建舞台 GPU 设备失败")?;
        let renderer = ShowRenderer::new(&context).context("创建舞台渲染器失败")?;
        let character = renderer.upload_character(&asset).context("上传角色失败")?;
        let mut director = Director::new();
        director.set_aspect(aspect);
        Ok(Self {
            context,
            asset,
            summary,
            performance,
            director,
            lighting: StageLighting::default(),
            renderer,
            character,
        })
    }

    pub fn advance(&mut self, dt: f32) -> (DirectedCamera, PerformanceFrame) {
        let frame = self.performance.update(&self.asset, dt);
        let camera = self.director.update(dt, &frame.anchors, &frame.state);
        (camera, frame)
    }

    pub fn draw_surface(
        &mut self,
        texture: wgpu::SurfaceTexture,
        camera: &DirectedCamera,
        frame: &PerformanceFrame,
    ) -> Result<ShowRenderStats> {
        let rig = self
            .lighting
            .solve(frame.anchors.root, frame.state.heading_yaw);
        let params = ShowFrameParams {
            camera,
            lighting: &rig,
            character: &self.character,
            palette: &frame.palette,
            anchors: &frame.anchors,
        };
        self.renderer.render_surface(texture, &params)
    }

    pub fn reset_character(&mut self) {
        self.performance.reset(&self.asset);
        self.performance.place(Vec3::ZERO, 0.0);
    }
}

/// 演示脚本动作。
#[derive(Debug, Clone)]
enum DemoAction {
    Command(PerformanceCommand),
    Shot(ShotSize),
    Tracking(TrackingMode),
    Lighting(Box<StageLighting>),
    ResetCharacter,
}

#[derive(Debug, Clone)]
struct DemoStep {
    at: f32,
    action: DemoAction,
}

pub struct DemoRunner {
    steps: Vec<DemoStep>,
    next: usize,
    elapsed: f32,
    duration: f32,
    finished: bool,
}

impl DemoRunner {
    fn default_demo() -> Self {
        let base = StageLighting::default();
        let mut steps = Vec::new();
        let mut add = |at: f32, action: DemoAction| steps.push(DemoStep { at, action });
        add(0.0, DemoAction::ResetCharacter);
        add(0.0, DemoAction::Shot(ShotSize::Full));
        add(0.0, DemoAction::Tracking(TrackingMode::Follow));
        add(0.0, DemoAction::Lighting(Box::new(base.clone())));
        add(0.0, DemoAction::Command(PerformanceCommand::Idle));
        add(0.8, DemoAction::Command(PerformanceCommand::Walk));
        add(2.0, DemoAction::Shot(ShotSize::CloseUp));
        add(2.5, DemoAction::Shot(ShotSize::Wide));
        add(3.6, DemoAction::Shot(ShotSize::Medium));
        add(4.6, DemoAction::Tracking(TrackingMode::Orbit));
        add(4.8, DemoAction::Shot(ShotSize::Full));
        add(8.2, DemoAction::Command(PerformanceCommand::Stop));
        add(9.2, DemoAction::Command(PerformanceCommand::Turn));
        add(10.6, DemoAction::Shot(ShotSize::Medium));
        add(10.6, DemoAction::Tracking(TrackingMode::Follow));
        add(10.6, DemoAction::Command(PerformanceCommand::Wave));
        add(13.6, DemoAction::Command(PerformanceCommand::Idle));
        add(13.6, DemoAction::Shot(ShotSize::Full));
        let mut dim = base.clone();
        dim.key_intensity = 0.8;
        add(14.4, DemoAction::Lighting(Box::new(dim)));
        let mut side = base.clone();
        side.key_azimuth_deg = -68.0;
        side.key_intensity = 2.2;
        add(15.4, DemoAction::Lighting(Box::new(side)));
        let mut warm = base.clone();
        warm.fill_color = [1.0, 0.62, 0.32];
        warm.fill_intensity = 1.3;
        warm.fill_azimuth_deg = 52.0;
        add(16.4, DemoAction::Lighting(Box::new(warm)));
        add(17.4, DemoAction::Lighting(Box::new(base.clone())));
        add(18.0, DemoAction::Command(PerformanceCommand::Walk));
        add(18.0, DemoAction::Tracking(TrackingMode::Orbit));
        add(18.0, DemoAction::Shot(ShotSize::Wide));
        add(22.0, DemoAction::Command(PerformanceCommand::Stop));
        add(22.8, DemoAction::ResetCharacter);
        add(22.8, DemoAction::Shot(ShotSize::Full));
        add(22.8, DemoAction::Tracking(TrackingMode::Follow));
        add(22.8, DemoAction::Command(PerformanceCommand::Idle));
        add(22.8, DemoAction::Lighting(Box::new(base)));
        Self {
            steps,
            next: 0,
            elapsed: 0.0,
            duration: 22.8,
            finished: false,
        }
    }

    fn advance(&mut self, dt: f32) -> Vec<DemoAction> {
        self.elapsed += dt;
        let mut due = Vec::new();
        while self.next < self.steps.len() && self.steps[self.next].at <= self.elapsed {
            due.push(self.steps[self.next].action.clone());
            self.next += 1;
        }
        if self.next >= self.steps.len() {
            self.finished = true;
        }
        due
    }
}

/// 工具栏/状态区显示的最新快照。
#[derive(Debug, Clone)]
pub struct ViewStatus {
    pub activity: &'static str,
    pub activity_label: &'static str,
    pub shot: &'static str,
    pub tracking: &'static str,
    pub distance: f32,
    pub azimuth: f32,
    pub pitch: f32,
    pub root_x: f32,
    pub root_z: f32,
    pub heading_deg: f32,
    pub wave_amount: f32,
    pub walk_weight: f32,
}

impl Default for ViewStatus {
    fn default() -> Self {
        Self {
            activity: "idle",
            activity_label: "待机",
            shot: "full",
            tracking: "follow",
            distance: 3.4,
            azimuth: 22.0,
            pitch: 5.0,
            root_x: 0.0,
            root_z: 0.0,
            heading_deg: 0.0,
            wave_amount: 0.0,
            walk_weight: 0.0,
        }
    }
}

enum TickOutcome {
    Rendered {
        stats: ShowRenderStats,
        status: ViewStatus,
        dt: f32,
    },
    Skipped,
    Error(String),
}

pub struct ShowApp {
    pub engine: Option<Engine>,
    pub init_error: Option<String>,
    pub viewport_error: Option<String>,
    pub child: Option<ChildViewport>,
    pub viewport_rect: Rc<RefCell<Option<ViewportRect>>>,
    pub viewport_px: (u32, u32),
    pub scale: f32,
    pub surface_format: String,
    pub focus: FocusHandle,
    pub focus_initialized: bool,
    pub status: ViewStatus,
    pub orbit_paused: bool,
    pub demo: Option<DemoRunner>,
    pub demo_finished: bool,
    pub demo_taken_over: bool,
    pub tick_started: bool,
    pub started: Instant,
    pub last_tick: Instant,
    pub run_elapsed: f32,
    pub presented_frames: u64,
    pub skipped_frames: u64,
    pub fps: f32,
    pub last_total_ms: f64,
    pub timings: Vec<(f64, f64, f64, f64)>,
    pub samples: Vec<Value>,
    pub last_sample_at: f32,
    pub event_count: u64,
    pub evidence_dir: Option<PathBuf>,
    pub auto_exit: Option<f32>,
    pub last_report_at: f32,
    pub closed: bool,
    pub gpu_name: String,
    pub gpu_backend: String,
    pub gpu_driver: String,
    pub character_line: String,
}

impl ShowApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, config: LiveConfig) -> Self {
        let focus = cx.focus_handle();
        let aspect = config.width as f32 / config.height as f32;
        let (engine, mut init_error) = match Engine::new(&config, aspect) {
            Ok(engine) => (Some(engine), None),
            Err(error) => (None, Some(format!("{error:#}"))),
        };
        let (gpu_name, gpu_backend, gpu_driver, character_line) = match &engine {
            Some(engine) => {
                let backend = &engine.renderer.backend;
                let summary = &engine.summary;
                let line = format!(
                    "{} · 身高 {:.2}m · {} 关节 · {} 三角形 · 待机 {} / 行走 {}",
                    summary.name,
                    summary.height_world,
                    summary.joints,
                    summary.triangles,
                    summary.idle_clip.clone().unwrap_or_else(|| "无".into()),
                    summary.walk_clip
                );
                (
                    backend.name.clone(),
                    format!("{} · {}", backend.backend, backend.device_type),
                    backend.driver.clone(),
                    line,
                )
            }
            None => (
                "未初始化".into(),
                String::new(),
                String::new(),
                "未加载角色".into(),
            ),
        };
        let mut child = None;
        let mut viewport_error = None;
        if engine.is_some() {
            let parent = <gpui_kit::Window as HasWindowHandle>::window_handle(window)
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
                    _ => None,
                });
            match parent {
                Some(parent_hwnd) => match ChildViewport::create(parent_hwnd) {
                    Ok(viewport) => child = Some(viewport),
                    Err(error) => viewport_error = Some(format!("创建原生视口子窗口失败：{error}")),
                },
                None => viewport_error = Some("无法取得 GPUI 父窗口的 Win32 句柄".into()),
            }
        }
        if init_error.is_none() && viewport_error.is_some() {
            init_error = viewport_error.clone();
        }
        let demo = if config.demo && engine.is_some() {
            Some(DemoRunner::default_demo())
        } else {
            None
        };
        let now = Instant::now();
        let mut app = Self {
            engine,
            init_error,
            viewport_error,
            child,
            viewport_rect: Rc::new(RefCell::new(None)),
            viewport_px: (config.width, config.height),
            scale: 1.0,
            surface_format: String::new(),
            focus,
            focus_initialized: false,
            status: ViewStatus::default(),
            orbit_paused: false,
            demo,
            demo_finished: false,
            demo_taken_over: false,
            tick_started: false,
            started: now,
            last_tick: now,
            run_elapsed: 0.0,
            presented_frames: 0,
            skipped_frames: 0,
            fps: 0.0,
            last_total_ms: 0.0,
            timings: Vec::new(),
            samples: Vec::new(),
            last_sample_at: -1.0,
            event_count: 0,
            evidence_dir: config.evidence_dir.clone(),
            auto_exit: config.auto_exit,
            last_report_at: 0.0,
            closed: false,
            gpu_name,
            gpu_backend,
            gpu_driver,
            character_line,
        };
        app.ensure_tick(cx);
        app
    }

    /// 启动 16ms 定时循环，直到窗口关闭。
    fn ensure_tick(&mut self, cx: &mut Context<Self>) {
        if self.tick_started {
            return;
        }
        self.tick_started = true;
        cx.spawn(async move |this, cx| {
            loop {
                // 8ms 唤醒：与 GPUI 帧调度合并后实际约 60fps（16ms 唤醒会被合并成约 30fps）。
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.closed {
                            return;
                        }
                        this.tick(cx);
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn current_shot(&self) -> ShotSize {
        self.engine
            .as_ref()
            .map(|engine| engine.director.shot())
            .unwrap_or(ShotSize::Full)
    }

    pub fn current_tracking(&self) -> TrackingMode {
        self.engine
            .as_ref()
            .map(|engine| engine.director.tracking())
            .unwrap_or(TrackingMode::Follow)
    }

    pub fn orbit_speed(&self) -> f32 {
        self.engine
            .as_ref()
            .map(|engine| engine.director.orbit_speed())
            .unwrap_or(16.0)
    }

    pub fn current_lighting(&self) -> StageLighting {
        self.engine
            .as_ref()
            .map(|engine| engine.lighting.clone())
            .unwrap_or_default()
    }

    pub fn take_over(&mut self) {
        if self.demo.is_some() && !self.demo_finished {
            self.demo = None;
            self.demo_taken_over = true;
        }
    }

    pub fn demo_label(&self) -> String {
        if self.demo_taken_over {
            return "已手动接管".into();
        }
        match &self.demo {
            Some(demo) if demo.finished => "演示完成".into(),
            Some(demo) => format!(
                "演示中 {:.1}/{:.1}s",
                demo.elapsed.min(demo.duration),
                demo.duration
            ),
            None => "手动".into(),
        }
    }

    fn apply_demo_action(&mut self, action: DemoAction) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        match action {
            DemoAction::Command(command) => engine.performance.command(command),
            DemoAction::Shot(shot) => engine.director.set_shot(shot),
            DemoAction::Tracking(tracking) => {
                engine.director.set_tracking(tracking);
                if tracking == TrackingMode::Orbit {
                    self.orbit_paused = false;
                    engine.director.set_orbit_paused(false);
                }
            }
            DemoAction::Lighting(lighting) => engine.lighting = *lighting,
            DemoAction::ResetCharacter => {
                engine.reset_character();
                engine.director.reset_view_offsets();
            }
        }
    }

    pub fn command_action(&mut self, command: PerformanceCommand) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.performance.command(command);
        }
    }

    pub fn choose_shot(&mut self, shot: ShotSize) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.director.set_shot(shot);
        }
    }

    pub fn choose_tracking(&mut self, tracking: TrackingMode) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.director.set_tracking(tracking);
            if tracking == TrackingMode::Orbit {
                self.orbit_paused = false;
                engine.director.set_orbit_paused(false);
            }
        }
    }

    pub fn step_orbit_speed(&mut self, delta: f32) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            let speed = (engine.director.orbit_speed() + delta * 2.0).clamp(0.0, 60.0);
            engine.director.set_orbit_speed(speed);
        }
    }

    pub fn toggle_orbit_pause(&mut self) {
        self.take_over();
        self.orbit_paused = !self.orbit_paused;
        if let Some(engine) = self.engine.as_mut() {
            engine.director.set_orbit_paused(self.orbit_paused);
        }
    }

    pub fn reset_view(&mut self) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.director.reset_view_offsets();
        }
    }

    pub fn reset_character(&mut self) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.reset_character();
            engine.director.reset_view_offsets();
            engine.performance.command(PerformanceCommand::Idle);
        }
    }

    pub fn adjust_lighting(&mut self, param: LightParam, direction: f32) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            param.apply(&mut engine.lighting, direction);
        }
    }

    pub fn toggle_key_light(&mut self) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.lighting.key_enabled = !engine.lighting.key_enabled;
        }
    }

    pub fn toggle_fill_light(&mut self) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.lighting.fill_enabled = !engine.lighting.fill_enabled;
        }
    }

    pub fn reset_lighting(&mut self) {
        self.take_over();
        if let Some(engine) = self.engine.as_mut() {
            engine.lighting = StageLighting::default();
        }
    }

    pub fn handle_key(&mut self, name: &str) {
        match name {
            "1" => self.choose_shot(ShotSize::CloseUp),
            "2" => self.choose_shot(ShotSize::Medium),
            "3" => self.choose_shot(ShotSize::Full),
            "4" => self.choose_shot(ShotSize::Wide),
            "q" => self.choose_tracking(TrackingMode::Follow),
            "w" => self.choose_tracking(TrackingMode::Orbit),
            "i" => self.command_action(PerformanceCommand::Idle),
            "g" => self.command_action(PerformanceCommand::Walk),
            "s" => self.command_action(PerformanceCommand::Stop),
            "t" => self.command_action(PerformanceCommand::Turn),
            "h" => self.command_action(PerformanceCommand::Wave),
            "r" => self.reset_character(),
            _ => {}
        }
    }

    fn process_native_events(&mut self) {
        let events = native::take_events();
        for event in events {
            self.event_count += 1;
            match event {
                ViewportEvent::Drag { dx, dy } => {
                    self.take_over();
                    if let Some(engine) = self.engine.as_mut() {
                        engine.director.nudge_azimuth(-dx * 0.22);
                        engine.director.nudge_pitch(dy * 0.14);
                    }
                }
                ViewportEvent::Wheel { delta } => {
                    self.take_over();
                    if let Some(engine) = self.engine.as_mut() {
                        engine.director.nudge_zoom((-delta * 0.08).exp());
                    }
                }
                ViewportEvent::Key { vk } => {
                    if let Some(name) = key_name(vk) {
                        self.handle_key(name);
                    }
                }
            }
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if let Some(limit) = self.auto_exit {
            if self.started.elapsed().as_secs_f32() >= limit {
                self.write_live_report(true);
                self.closed = true;
                cx.quit();
                return;
            }
        }
        self.process_native_events();

        let now = Instant::now();
        let raw_dt = (now - self.last_tick).as_secs_f32();
        self.last_tick = now;
        let dt = raw_dt.clamp(0.0, 0.1);
        self.run_elapsed += dt;

        // 演示脚本：先推进并收集到期动作，再应用到引擎。
        let due = match self.demo.as_mut() {
            Some(demo) => {
                let due = demo.advance(dt);
                self.demo_finished = demo.finished;
                due
            }
            None => Vec::new(),
        };
        for action in due {
            self.apply_demo_action(action);
        }

        let rect = *self.viewport_rect.borrow();
        let Some(rect) = rect else {
            return;
        };
        if rect.w < 2.0 || rect.h < 2.0 {
            return;
        }
        let scale = self.scale.max(0.01);
        let x = (rect.x * scale).round() as i32;
        let y = (rect.y * scale).round() as i32;
        let width = (rect.w * scale).round().max(1.0) as u32;
        let height = (rect.h * scale).round().max(1.0) as u32;
        self.viewport_px = (width, height);

        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let Some(child) = self.child.as_mut() else {
            return;
        };
        if let Err(error) = child.sync(x, y, width, height, &engine.context) {
            self.viewport_error = Some(error);
            self.child = None;
            return;
        }
        if let Some(format) = child.format_name() {
            self.surface_format = format;
        }
        engine
            .director
            .set_aspect(width as f32 / height.max(1) as f32);

        let outcome = {
            let (camera, frame) = engine.advance(dt);
            match child.acquire() {
                Ok(Some(texture)) => match engine.draw_surface(texture, &camera, &frame) {
                    Ok(stats) => TickOutcome::Rendered {
                        stats,
                        status: snapshot_status(&camera, &frame),
                        dt,
                    },
                    Err(error) => TickOutcome::Error(format!("呈现失败：{error:#}")),
                },
                Ok(None) => TickOutcome::Skipped,
                Err(error) => TickOutcome::Error(format!("获取交换链失败：{error}")),
            }
        };
        match outcome {
            TickOutcome::Rendered { stats, status, dt } => {
                self.presented_frames += 1;
                self.status = status;
                self.last_total_ms = stats.total_ms;
                if dt > 1e-5 {
                    let instant = 1.0 / dt;
                    self.fps = if self.fps <= 0.0 {
                        instant
                    } else {
                        self.fps * 0.9 + instant * 0.1
                    };
                }
                self.timings.push((
                    stats.encode_submit_ms,
                    stats.gpu_wait_ms,
                    stats.total_ms,
                    dt as f64 * 1000.0,
                ));
                if self.run_elapsed - self.last_sample_at >= 0.25 {
                    self.last_sample_at = self.run_elapsed;
                    self.samples.push(json!({
                        "t": round(self.run_elapsed, 2),
                        "activity": self.status.activity,
                        "shot": self.status.shot,
                        "tracking": self.status.tracking,
                        "distance_m": round(self.status.distance, 3),
                        "azimuth_deg": round(self.status.azimuth, 2),
                        "pitch_deg": round(self.status.pitch, 2),
                        "root": [round(self.status.root_x, 3), round(self.status.root_z, 3)],
                        "wave_amount": round(self.status.wave_amount, 3),
                        "fps": round(self.fps, 1),
                        "frame_total_ms": round(stats.total_ms as f32, 3),
                    }));
                }
                if self.run_elapsed - self.last_report_at >= 0.5 {
                    self.last_report_at = self.run_elapsed;
                    self.write_live_report(false);
                }
            }
            TickOutcome::Skipped => {
                self.skipped_frames += 1;
            }
            TickOutcome::Error(error) => {
                self.viewport_error = Some(error);
                self.child = None;
            }
        }
    }

    /// 写出实时窗口报告（呈现帧数、帧耗时统计、每秒采样与当前状态）。
    fn write_live_report(&self, complete: bool) {
        let Some(dir) = &self.evidence_dir else {
            return;
        };
        let Some(engine) = &self.engine else {
            return;
        };
        let mut encode: Vec<f64> = self.timings.iter().map(|entry| entry.0).collect();
        let mut wait: Vec<f64> = self.timings.iter().map(|entry| entry.1).collect();
        let mut total: Vec<f64> = self.timings.iter().map(|entry| entry.2).collect();
        let mut interval: Vec<f64> = self.timings.iter().map(|entry| entry.3).collect();
        encode.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        wait.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        total.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        interval.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let summarize = |values: &[f64]| -> Value {
            if values.is_empty() {
                return json!({"count": 0});
            }
            let pick = |fraction: f64| -> f64 {
                let index = ((values.len() - 1) as f64 * fraction).round() as usize;
                values[index]
            };
            json!({
                "count": values.len(),
                "min_ms": values[0],
                "median_ms": pick(0.5),
                "p95_ms": pick(0.95),
                "max_ms": values[values.len() - 1],
                "mean_ms": values.iter().sum::<f64>() / values.len() as f64,
            })
        };
        let elapsed = self.started.elapsed().as_secs_f32().max(0.001);
        let backend = &engine.renderer.backend;
        let report = json!({
            "schema": "stage-show-live-v1",
            "complete": complete,
            "device": {
                "name": backend.name,
                "backend": backend.backend,
                "device_type": backend.device_type,
                "driver": backend.driver,
                "software": backend.software,
            },
            "renderer": {
                "shadow_map_size": SHADOW_MAP_SIZE,
                "msaa_samples": SHOW_MSAA_SAMPLES,
                "swapchain_format": self.surface_format,
                "present_mode": "AutoVsync",
                "surface_host": "Win32 WS_CHILD 子窗口 + wgpu Surface",
                "direct_present": true,
                "cpu_readback_per_frame": false,
                "capture_readback_note": "交互路径不读回整帧；仅 --capture 取证模式读回单帧写 PNG",
            },
            "character": engine.summary.to_json(),
            "gpu_character": engine.character.stats.to_json(),
            "viewport": {
                "pixel_width": self.viewport_px.0,
                "pixel_height": self.viewport_px.1,
                "scale_factor": self.scale,
            },
            "run": {
                "elapsed_s": round(elapsed, 2),
                "presented_frames": self.presented_frames,
                "skipped_frames": self.skipped_frames,
                "average_fps": round(self.presented_frames as f32 / elapsed, 1),
                "fps_smoothed": round(self.fps, 1),
                "native_events": self.event_count,
                "demo": self.demo_label(),
                "auto_exit_s": self.auto_exit,
            },
            "frame_timing_ms": {
                "encode_submit": summarize(&encode),
                "gpu_wait": summarize(&wait),
                "total": summarize(&total),
                "interval": summarize(&interval),
            },
            "status": {
                "activity": self.status.activity,
                "activity_label": self.status.activity_label,
                "shot": self.status.shot,
                "tracking": self.status.tracking,
                "distance_m": round(self.status.distance, 3),
                "azimuth_deg": round(self.status.azimuth, 2),
                "pitch_deg": round(self.status.pitch, 2),
                "root": [round(self.status.root_x, 3), round(self.status.root_z, 3)],
                "heading_deg": round(self.status.heading_deg, 2),
                "wave_amount": round(self.status.wave_amount, 3),
                "walk_weight": round(self.status.walk_weight, 3),
                "orbit_paused": self.orbit_paused,
                "orbit_speed_deg_s": round(engine.director.orbit_speed(), 1),
                "lighting": {
                    "key_enabled": engine.lighting.key_enabled,
                    "key_intensity": engine.lighting.key_intensity,
                    "key_angle_deg": engine.lighting.key_angle_deg,
                    "key_azimuth_deg": engine.lighting.key_azimuth_deg,
                    "key_elevation_deg": engine.lighting.key_elevation_deg,
                    "fill_enabled": engine.lighting.fill_enabled,
                    "fill_intensity": engine.lighting.fill_intensity,
                    "fill_azimuth_deg": engine.lighting.fill_azimuth_deg,
                    "ambient_intensity": engine.lighting.ambient_intensity,
                    "background_intensity": engine.lighting.background_intensity,
                },
                "viewport_error": self.viewport_error,
            },
            "samples": self.samples,
        });
        let _ = std::fs::create_dir_all(dir);
        if let Ok(bytes) = serde_json::to_vec_pretty(&report) {
            let _ = write_atomic(&dir.join("live-report.json"), &bytes);
        }
    }
}

fn snapshot_status(camera: &DirectedCamera, frame: &PerformanceFrame) -> ViewStatus {
    let state = &frame.state;
    ViewStatus {
        activity: state.activity.code(),
        activity_label: state.activity.label_zh(),
        shot: camera.shot.code(),
        tracking: camera.tracking.code(),
        distance: camera.distance,
        azimuth: camera.azimuth_deg,
        pitch: camera.pitch_deg,
        root_x: state.position.x,
        root_z: state.position.z,
        heading_deg: state.heading_yaw.to_degrees(),
        wave_amount: state.wave_amount,
        walk_weight: state.walk_weight,
    }
}

fn key_name(vk: u32) -> Option<&'static str> {
    match vk {
        0x31 => Some("1"),
        0x32 => Some("2"),
        0x33 => Some("3"),
        0x34 => Some("4"),
        0x51 => Some("q"),
        0x57 => Some("w"),
        0x49 => Some("i"),
        0x47 => Some("g"),
        0x53 => Some("s"),
        0x54 => Some("t"),
        0x48 => Some("h"),
        0x52 => Some("r"),
        _ => None,
    }
}
