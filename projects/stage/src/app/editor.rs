//! 界面状态：会话、GPU 帧、布局矩形、变换字段与脚本运行器。

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use glam::{Mat4, Quat, Vec3};
use gpui_kit::component::input::InputState;
use gpui_kit::*;
use stage::{
    asset::AssetCache,
    camera::CameraPreset,
    editor::{EditorSession, Mode, TransformKind, TransformSpace},
    scene::{Instance, InstanceId},
    spatial::ViewportLayout,
};

use super::{
    camera_actions::{CameraInputs, LeftTab},
    editor_fields::{build_fields, build_save_path_input},
    gizmo::{self, AxisHandle, Vec2},
    gpu::{GpuState, frame_to_render_image},
    script::{RunState, ScriptRunner, UiVerb},
    startup::{self, Startup},
    viewport_bench::ViewportBenchState,
};

pub const LEFT_W: f32 = 240.0;
pub const RIGHT_W: f32 = 280.0;
pub const TOP_H: f32 = 40.0;
pub const BOTTOM_H: f32 = 24.0;

/// 窗口本地逻辑像素矩形（用于 JSON 布局输出）。
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn from_bounds(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            w: bounds.size.width.as_f32(),
            h: bounds.size.height.as_f32(),
        }
    }

    pub fn json(&self) -> String {
        format!(
            "{{\"x\":{:.2},\"y\":{:.2},\"w\":{:.2},\"h\":{:.2}}}",
            self.x, self.y, self.w, self.h
        )
    }
}

/// 一步界面脚本的结果，退出前写成证据目录里的 `steps.json`。
#[derive(Debug, Clone)]
pub struct StepRecord {
    pub step: usize,
    pub action: String,
    /// 这一步是否达到预期（`ExpectFail` 的步骤失败才算通过）。
    pub ok: bool,
    pub expected_fail: bool,
    pub detail: String,
    /// 执行后的编辑层状态摘要，用来和同一步的截图对应。
    pub state: String,
}

/// 已派发、等待本步绘制完成后再落账的步骤结果。
///
/// 真实事件的回调（例如失焦提交）可能晚于派发时刻才生效，因此状态摘要与结果文本
/// 都在本步绘制完成、写 `step-XX.ready` 之前再取一次，保证 `steps.json` 与同一步的
/// 截图描述的是同一个时刻。
#[derive(Debug, Clone)]
pub struct PendingStep {
    pub index: usize,
    pub action: UiVerb,
    pub ok: bool,
    pub expected_fail: bool,
    pub detail: String,
}

/// 一次拖动轴手柄时的固定换算数据（初值由 `BeginTransform` 记在会话里）。
#[derive(Debug, Clone, Copy)]
pub struct UiDrag {
    pub axis: usize,
    pub start: (f32, f32),
    pub handle_origin: Vec2,
    pub handle_end: Vec2,
    pub delta_axis: Vec3,
    pub handle_len: f32,
    pub kind: TransformKind,
}

pub struct StageEditor {
    pub session: EditorSession,
    pub cache: AssetCache,
    pub gpu: Option<GpuState>,
    pub frame: Option<Arc<RenderImage>>,
    pub previous_frame: Option<Arc<RenderImage>>,
    pub rendered: Option<(u32, u32, u64)>,
    pub rev: u64,
    pub scale: f32,
    pub layout: ViewportLayout,
    pub viewport_px: (u32, u32),
    pub viewport_rect: Rc<RefCell<Option<Rect>>>,
    pub tree_rect: Rc<RefCell<Option<Rect>>>,
    pub inspector_rect: Rc<RefCell<Option<Rect>>>,
    pub tool: TransformKind,
    pub space: TransformSpace,
    pub ui_drag: Option<UiDrag>,
    pub pointer_down: Option<(f32, f32)>,
    pub orbit: Option<(f32, f32)>,
    pub fields: Vec<Entity<InputState>>,
    /// 新建无文档场景的首次保存路径。
    pub save_path_input: Entity<InputState>,
    /// 左栏当前页签：场景或机位。
    pub left_tab: LeftTab,
    /// 机位表单输入框与待回填预设。
    pub camera_inputs: CameraInputs,
    pub pending_camera_load: Option<CameraPreset>,
    /// 界面切换机位时的过渡时长（秒）。
    pub camera_transition_secs: f32,
    /// 无脚本时的实时过渡计时与定时唤醒标记。
    pub transition_last_tick: Option<Instant>,
    pub transition_tick_scheduled: bool,
    /// 自动昼夜现实时间刷新：单调定时唤醒标记与最近一次采样错误。
    pub host_clock_tick_scheduled: bool,
    pub host_clock_error: Option<String>,
    pub fields_owner: Option<InstanceId>,
    pub fields_dirty: bool,
    /// 上一次同步进输入框的文本，用来判断哪些分量被用户改过。
    pub fields_synced: [String; 9],
    /// 控件实测矩形（窗口本地逻辑像素），按控件 ID 记录。
    pub control_rects: Rc<RefCell<BTreeMap<String, Rect>>>,
    /// 已执行步骤的结果，退出前写 `steps.json`。
    pub step_log: Vec<StepRecord>,
    /// 已派发、尚未落账的步骤结果。
    pub pending_step: Option<PendingStep>,
    /// 脚本里是否出现过未预期的失败。
    pub script_failed: bool,
    pub focus: FocusHandle,
    pub focus_initialized: bool,
    pub last_result: String,
    pub last_error: bool,
    pub script: Option<ScriptRunner>,
    pub json_printed: bool,
    pub layout_signature: Option<String>,
    pub kick_scheduled: bool,
    /// 真实视口连续运镜专项测量状态；None 表示普通界面运行。
    pub bench: Option<ViewportBenchState>,
}

impl StageEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, startup: Startup) -> Self {
        let bench_created = Instant::now();
        let gpu = match GpuState::new() {
            Ok(gpu) => Some(gpu),
            Err(error) => {
                eprintln!("stage-editor: 渲染初始化失败：{error:#}");
                None
            }
        };
        let mut session = EditorSession::new(startup.mode);
        let mut log = startup::apply_startup(&mut session, &startup);
        log.extend(startup.errors.iter().cloned());
        for line in &log {
            println!("startup: {line}");
        }
        let last_result = log.last().cloned().unwrap_or_else(|| "就绪".to_string());
        let last_error = log.last().is_some_and(|line| line.contains("失败"));
        // 启动时采样一次宿主本地时间；运行模式或自动开启后立即有现实时间可用。
        let host_clock_error = match stage::environment::host_local_time() {
            Ok(sample) => session
                .set_host_time_sample(sample)
                .err()
                .map(|error| format!("{error:#}")),
            Err(error) => Some(format!("{error:#}")),
        };
        let fields = build_fields(window, cx);
        let save_path_input = build_save_path_input(window, cx);
        let camera_inputs = CameraInputs::build(window, cx);
        let layout = compute_layout(window);
        let scale = window.scale_factor();
        let bench_options = startup.bench.clone();
        let gpu_unavailable = gpu.is_none();
        Self {
            session,
            cache: startup.cache,
            gpu,
            frame: None,
            previous_frame: None,
            rendered: None,
            rev: 0,
            scale,
            layout,
            viewport_px: (0, 0),
            viewport_rect: Rc::new(RefCell::new(None)),
            tree_rect: Rc::new(RefCell::new(None)),
            inspector_rect: Rc::new(RefCell::new(None)),
            tool: TransformKind::Translate,
            space: TransformSpace::World,
            ui_drag: None,
            pointer_down: None,
            orbit: None,
            fields,
            save_path_input,
            left_tab: LeftTab::Scene,
            camera_inputs,
            pending_camera_load: None,
            camera_transition_secs: 0.5,
            transition_last_tick: None,
            transition_tick_scheduled: false,
            host_clock_tick_scheduled: false,
            host_clock_error,
            fields_owner: None,
            fields_dirty: true,
            fields_synced: std::array::from_fn(|_| String::new()),
            control_rects: Rc::new(RefCell::new(BTreeMap::new())),
            step_log: Vec::new(),
            pending_step: None,
            script_failed: false,
            focus: cx.focus_handle(),
            focus_initialized: false,
            last_result,
            last_error,
            script: startup.script,
            json_printed: false,
            layout_signature: None,
            kick_scheduled: false,
            bench: bench_options.map(|options| {
                ViewportBenchState::new(options, startup.size, bench_created, gpu_unavailable)
            }),
        }
    }

    pub fn selected_id(&self) -> Option<InstanceId> {
        self.session.selection().first().cloned()
    }

    pub fn selected_instance(&self) -> Option<Instance> {
        self.selected_id()
            .and_then(|id| self.session.scene().instance(&id).cloned())
    }

    pub fn selected_locked(&self) -> bool {
        self.selected_id()
            .is_some_and(|id| self.session.scene().effective_locked(&id))
    }

    pub fn edit_mode(&self) -> bool {
        self.session.mode() == Mode::Edit
    }

    /// 选中对象且处于编辑模式且未被祖先锁定时才允许改属性。
    pub fn selected_editable(&self) -> bool {
        self.edit_mode() && self.selected_id().is_some() && !self.selected_locked()
    }

    /// 手柄所需的选中信息：世界矩阵与世界坐标原点，仅有效可见对象显示。
    pub fn selected_world(&self) -> Option<(InstanceId, Mat4, Quat)> {
        let id = self.selected_id()?;
        if !self.session.scene().effective_visible(&id) {
            return None;
        }
        let instance = self.session.scene().instance(&id)?;
        let world = self.session.scene().world_matrix(&id).ok()?;
        Some((id, world, instance.transform.rotation))
    }

    /// 当前工具/空间下的三轴手柄与手柄世界长度；投影与裁剪固定在输出画幅内框。
    pub fn current_handles(&self) -> Option<([AxisHandle; 3], f32)> {
        let (_, world, rotation) = self.selected_world()?;
        let camera = self.session.camera();
        let handle_len = gizmo::handle_world_len(camera, world);
        let rect = self.session.render_rect();
        let rect_px = (
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
        );
        let handles = gizmo::axis_handles_in_rect(
            camera, world, rotation, self.tool, self.space, rect_px, self.scale, handle_len,
        );
        Some((handles, handle_len))
    }

    /// 输出画幅内框的视口局部逻辑矩形 (x, y, w, h)，与手柄坐标同一口径。
    pub fn render_rect_logical(&self) -> (f32, f32, f32, f32) {
        let scale = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        };
        let rect = self.session.render_rect();
        (
            rect.x as f32 / scale,
            rect.y as f32 / scale,
            rect.width as f32 / scale,
            rect.height as f32 / scale,
        )
    }

    /// 视口逻辑尺寸（物理像素除以缩放），与三轴手柄坐标同一口径。
    pub fn viewport_logical(&self) -> (f32, f32) {
        let scale = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        };
        (
            self.viewport_px.0 as f32 / scale,
            self.viewport_px.1 as f32 / scale,
        )
    }

    /// 重新渲染离屏帧：窗口尺寸、缩放或模型版本变化时才真正绘制。
    pub fn ensure_frame(&mut self, window: &mut Window) {
        self.scale = window.scale_factor();
        self.layout = compute_layout(window);
        let (pw_f, ph_f) = self.layout.pixel_size(self.scale);
        let pw = pw_f.round().max(1.0) as u32;
        let ph = ph_f.round().max(1.0) as u32;
        if self.rendered == Some((pw, ph, self.rev)) {
            return;
        }
        if let Err(error) = self.session.set_viewport(pw, ph) {
            self.last_result = format!("视口尺寸更新失败：{error:#}");
            self.last_error = true;
        }
        let frame_started = Instant::now();
        let outcome = match self.gpu.as_mut() {
            Some(gpu) => Some(gpu.render(&self.session, pw, ph)),
            None => None,
        };
        match outcome {
            Some(Ok((frame, stats, warnings, timing))) => {
                if !warnings.is_empty() {
                    self.last_result = warnings.join("；");
                    self.last_error = true;
                }
                let convert_started = Instant::now();
                let image = frame_to_render_image(&frame);
                let cpu_convert_ms = convert_started.elapsed().as_secs_f64() * 1000.0;
                if let Some(bench) = self.bench.as_mut() {
                    bench.record_frame(
                        frame_started,
                        Instant::now(),
                        timing,
                        cpu_convert_ms,
                        &warnings,
                        self.session.camera(),
                        (pw, ph),
                        stats,
                    );
                }
                if let Some(previous) = self.frame.replace(image) {
                    self.previous_frame = Some(previous);
                }
                self.viewport_px = (pw, ph);
                self.rendered = Some((pw, ph, self.rev));
            }
            Some(Err(error)) => {
                let message = format!("渲染失败：{error:#}");
                if let Some(bench) = self.bench.as_mut() {
                    bench.record_error(message.clone());
                }
                self.last_result = message;
                self.last_error = true;
                self.viewport_px = (pw, ph);
                self.rendered = Some((pw, ph, self.rev));
            }
            None => {
                if let Some(bench) = self.bench.as_mut() {
                    bench.record_error("GPU 不可用，跳过渲染".into());
                }
                self.viewport_px = (pw, ph);
                self.rendered = Some((pw, ph, self.rev));
            }
        }
        if let Some(previous) = self.previous_frame.take() {
            let _ = window.drop_image(previous);
        }
    }

    /// 布局测量完成后打印一行布局 JSON，并唤醒等待中的脚本。
    pub fn after_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let viewport = *self.viewport_rect.borrow();
        let tree = *self.tree_rect.borrow();
        let inspector = *self.inspector_rect.borrow();
        if let (Some(viewport), Some(tree), Some(inspector)) = (viewport, tree, inspector)
            && layout_matches(&self.layout, &viewport)
        {
            let bounds = window.bounds();
            let scale = window.scale_factor();
            let window_rect = Rect {
                x: bounds.origin.x.as_f32() * scale,
                y: bounds.origin.y.as_f32() * scale,
                w: bounds.size.width.as_f32() * scale,
                h: bounds.size.height.as_f32() * scale,
            };
            let signature = format!(
                "{:.2}x{:.2}/{:.2}x{:.2}",
                window_rect.w, window_rect.h, viewport.w, viewport.h
            );
            if !self.json_printed || self.layout_signature.as_deref() != Some(signature.as_str()) {
                println!(
                    "{{\"window\":{},\"scale\":{:.4},\"viewport\":{},\"tree\":{},\"inspector\":{},\"viewport_px\":[{},{}]}}",
                    window_rect.json(),
                    scale,
                    viewport.json(),
                    tree.json(),
                    inspector.json(),
                    self.viewport_px.0,
                    self.viewport_px.1
                );
                self.layout_signature = Some(signature);
                if let Some(script) = &mut self.script
                    && script.state == RunState::Idle
                {
                    script.state = RunState::Ready;
                }
            }
            self.json_printed = true;
        }
        // 渲染过程中 notify 不会触发新帧，用定时器投递一次唤醒让脚本前进。
        let waiting_script = self
            .script
            .as_ref()
            .is_some_and(|script| script.state == RunState::Ready);
        if (waiting_script || !self.json_printed) && !self.kick_scheduled {
            self.kick_scheduled = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.kick_scheduled = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

/// 实测视口矩形与计算布局一致（窗口缩放后的过渡帧不打印布局）。
fn layout_matches(layout: &ViewportLayout, measured: &Rect) -> bool {
    (layout.x - measured.x).abs() <= 1.0
        && (layout.y - measured.y).abs() <= 1.0
        && (layout.width - measured.w).abs() <= 1.0
        && (layout.height - measured.h).abs() <= 1.0
}

/// 由窗口内容尺寸与固定面板尺寸推出视口布局（逻辑像素）。
pub fn compute_layout(window: &Window) -> ViewportLayout {
    let size = window.viewport_size();
    ViewportLayout::new(
        LEFT_W,
        TOP_H,
        (size.width.as_f32() - LEFT_W - RIGHT_W).max(1.0),
        (size.height.as_f32() - TOP_H - BOTTOM_H).max(1.0),
    )
}
