//! UI 步进脚本执行：动作分发、ready/go 握手、逐步日志与 `steps.json`。
//!
//! 真实事件动词（`focus` / `blur` / `type` / `keyevent` / `click` / `drag-real`）
//! 派发 GPUI 平台事件，走命中测试与事件派发链路。平台事件的回调会回头更新本视图，
//! 因此这些步骤必须在本视图没有被更新的时机执行：每一步都经 `Window::defer`
//! 排到当前效果循环末尾，再在视图更新之外派发事件。
//!
//! 其余动词直接调用界面处理函数，作为既有取证步骤的回归基线。
//! 每一步的结果写进 `steps.json`，出现未预期失败时进程以非零退出码结束。

use std::{io::Write as _, path::Path, time::Duration};

use gpui_kit::*;
use stage::editor::{ScriptLine, ScriptStep, StepOutcome, run_script_with_host, state_summary};
use stage::persist::FileHost;

use super::{
    editor::{PendingStep, StageEditor, StepRecord},
    gizmo,
    script::{RunState, UiVerb},
};

/// 这一步是否需要派发真实平台事件（必须在视图更新之外执行）。
fn is_real_event(action: &UiVerb) -> bool {
    matches!(
        action,
        UiVerb::Focus { .. }
            | UiVerb::Blur
            | UiVerb::KeyEvent(_)
            | UiVerb::Click(_)
            | UiVerb::Scroll { .. }
            | UiVerb::DragReal { .. }
            | UiVerb::MouseUp { .. }
            | UiVerb::Type { .. }
            | UiVerb::Typecam { .. }
    )
}

impl StageEditor {
    /// 每帧检查脚本状态：Ready 时把下一步排进窗口延迟队列，其余状态等待定时器或外部 .go。
    pub fn advance_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(script) = &self.script else {
            return;
        };
        if script.state != RunState::Ready {
            return;
        }
        if script.next >= script.actions.len() {
            if let Some(script) = &mut self.script {
                script.state = RunState::Done;
            }
            self.write_steps_json();
            return;
        }
        let index = script.next;
        let action = script.actions[index].clone();
        if let Some(script) = &mut self.script {
            script.state = RunState::Running(index);
        }
        let entity = cx.entity();
        window.defer(cx, move |window, cx| {
            run_script_step(&entity, index, action, window, cx);
        });
    }

    /// 非真实事件动词：直接调用界面处理函数。
    fn execute_action(
        &mut self,
        action: &UiVerb,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match action {
            UiVerb::Drag { x0, y0, x1, y1 } => {
                let scale = self.scale;
                let origin = (self.layout.x, self.layout.y);
                let start = (origin.0 + x0, origin.1 + y0);
                let end = (origin.0 + x1, origin.1 + y1);
                self.pointer_down(start.0, start.1, scale, cx);
                for step in 1..=8 {
                    let t = step as f32 / 8.0;
                    let wx = start.0 + (end.0 - start.0) * t;
                    let wy = start.1 + (end.1 - start.1) * t;
                    self.pointer_move(wx, wy, scale, cx);
                }
                self.pointer_up(end.0, end.1, scale, cx);
                self.after_event()
            }
            UiVerb::Key(name) => {
                self.handle_key(name, cx);
                self.after_event()
            }
            UiVerb::Field { index, value } => {
                let Some(input) = self.fields.get(index.saturating_sub(1)).cloned() else {
                    let message = format!("数值输入框 {index} 不存在");
                    self.last_result = message.clone();
                    self.last_error = true;
                    cx.notify();
                    return Err(message);
                };
                input.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
                self.commit_fields(cx);
                self.after_event()
            }
            UiVerb::Tool(kind) => {
                self.set_tool(*kind, cx);
                Ok(())
            }
            UiVerb::Space(space) => {
                self.set_space(*space, cx);
                Ok(())
            }
            UiVerb::Minimize => {
                window.minimize_window();
                self.last_result = "窗口已最小化".to_string();
                self.last_error = false;
                cx.notify();
                Ok(())
            }
            UiVerb::Restore => {
                window.activate_window();
                self.rev += 1;
                self.rendered = None;
                self.layout_signature = None;
                self.last_result = "窗口已恢复".to_string();
                self.last_error = false;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.rev += 1;
                        this.rendered = None;
                        this.layout_signature = None;
                        cx.notify();
                    });
                })
                .detach();
                Ok(())
            }
            UiVerb::Resize { w, h } => {
                window.resize(size(px(*w), px(*h)));
                self.last_result = format!("窗口调整为 {}x{}（逻辑像素）", w, h);
                self.last_error = false;
                cx.notify();
                Ok(())
            }
            UiVerb::Stage(line) => {
                let (ok, detail) = self.run_stage_line(line.clone());
                self.last_result = if ok {
                    format!("成功：{detail}")
                } else {
                    format!("失败：{detail}")
                };
                self.last_error = !ok;
                self.rev += 1;
                self.fields_dirty = true;
                cx.notify();
                if ok { Ok(()) } else { Err(detail) }
            }
            UiVerb::Path(value) => {
                let value = value.clone();
                self.save_path_input.update(cx, |state, cx| {
                    state.set_value(value.clone(), window, cx);
                });
                self.last_result = format!("首次保存路径：{value}");
                self.last_error = false;
                cx.notify();
                Ok(())
            }
            other => Err(format!("动词 {} 不在界面处理函数路径里", other.label())),
        }
    }

    /// 事件派发后按状态栏判定这一步是否失败。
    fn after_event(&self) -> Result<(), String> {
        if self.last_error {
            Err(self.last_result.clone())
        } else {
            Ok(())
        }
    }

    /// 执行编辑层脚本行；`pick` 的视口局部逻辑坐标经 `ViewportLayout` 换成视口像素。
    fn run_stage_line(&mut self, mut line: ScriptLine) -> (bool, String) {
        let viewport = self.viewport_pixels();
        if let ScriptStep::Pick { x, y } = line.step {
            let wx = self.layout.x + x;
            let wy = self.layout.y + y;
            match self.layout.to_viewport(wx, wy, self.scale) {
                Some((vx, vy)) => line.step = ScriptStep::Pick { x: vx, y: vy },
                None => return (false, format!("pick ({x},{y}) 落在视口外")),
            }
        }
        let is_note = matches!(line.step, ScriptStep::Note(_));
        let StageEditor { session, cache, .. } = self;
        let mut loader = |path: &Path| cache.load(path);
        let mut host = FileHost;
        let outcomes = run_script_with_host(session, &[line], &mut loader, viewport, &mut host);
        let outcome = outcomes.into_iter().next().unwrap_or_else(|| StepOutcome {
            line: 0,
            source: String::new(),
            ok: false,
            detail: "脚本未产生结果".into(),
        });
        if is_note && outcome.ok {
            println!("note: {}", outcome.detail);
        }
        (outcome.ok, outcome.detail)
    }

    /// 视口像素尺寸：优先取已渲染帧尺寸，未渲染时按布局与缩放取整。
    fn viewport_pixels(&self) -> (u32, u32) {
        if self.viewport_px.0 > 0 && self.viewport_px.1 > 0 {
            return self.viewport_px;
        }
        let (w, h) = self.layout.pixel_size(self.scale);
        (w.round().max(1.0) as u32, h.round().max(1.0) as u32)
    }

    /// 步骤日志：动作、是否达到预期、结果文本与编辑层状态摘要。
    fn log_step(
        &mut self,
        index: usize,
        action: &UiVerb,
        ok: bool,
        expected_fail: bool,
        detail: &str,
    ) {
        let state = state_summary(&self.session);
        let mut line = format!(
            "step {:02}: action={} ok={} expected_fail={} detail={detail} | {state}",
            index + 1,
            action.label(),
            ok,
            expected_fail,
        );
        if let Some((handles, _)) = self.current_handles() {
            let viewport = self.viewport_logical();
            let render_rect = self.render_rect_logical();
            let axes: Vec<String> = handles
                .iter()
                .filter(|handle| handle.visible)
                .map(|handle| {
                    // 同时记原始线段与裁剪后可见段，便于核对叠加层没有画出输出内框。
                    let visible = match gizmo::clip_segment_to_rect(
                        handle.origin,
                        handle.end,
                        render_rect,
                        0.0,
                    ) {
                        Some((start, end)) => format!(
                            "({:.1},{:.1})->({:.1},{:.1})",
                            start.x, start.y, end.x, end.y
                        ),
                        None => "视口外".to_string(),
                    };
                    format!(
                        "{} ({:.1},{:.1})->({:.1},{:.1}) 可见={}",
                        ["X", "Y", "Z"][handle.index],
                        handle.origin.x,
                        handle.origin.y,
                        handle.end.x,
                        handle.end.y,
                        visible
                    )
                })
                .collect();
            if !axes.is_empty() {
                line.push_str(&format!(
                    " | gizmo 视口=({:.1},{:.1}) 内框=({:.1},{:.1},{:.1},{:.1}) {}",
                    viewport.0,
                    viewport.1,
                    render_rect.0,
                    render_rect.1,
                    render_rect.2,
                    render_rect.3,
                    axes.join(" ")
                ));
            }
        }
        println!("{line}");
        self.step_log.push(StepRecord {
            step: index + 1,
            action: action.label(),
            ok,
            expected_fail,
            detail: detail.to_string(),
            state,
        });
    }

    /// 把已执行步骤写成 `steps.json`，供包装脚本核对截图与断言是否一一对应。
    fn write_steps_json(&mut self) {
        let Some(dir) = self.script.as_ref().map(|script| script.dir.clone()) else {
            return;
        };
        let mut out = String::from("[\n");
        for (position, record) in self.step_log.iter().enumerate() {
            if position > 0 {
                out.push_str(",\n");
            }
            out.push_str(&format!(
                "  {{\"step\":{},\"action\":\"{}\",\"ok\":{},\"expected_fail\":{},\"detail\":\"{}\",\"state\":\"{}\"}}",
                record.step,
                json_escape(&record.action),
                record.ok,
                record.expected_fail,
                json_escape(&record.detail),
                json_escape(&record.state),
            ));
        }
        out.push_str("\n]\n");
        let path = dir.join("steps.json");
        if let Err(error) = std::fs::write(&path, out) {
            eprintln!("stage-editor: 写入 {} 失败：{error}", path.display());
            self.script_failed = true;
        }
    }

    /// 脚本出现未预期失败时以非零退出码结束，保证包装脚本能读到失败。
    fn finish_script(&mut self) {
        if !self.script_failed {
            return;
        }
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        eprintln!("stage-editor: 界面脚本存在未预期的失败，详见证据目录的 steps.json");
        std::process::exit(1);
    }

    /// 帧绘制后落账本步结果，再写 step-XX.ready，进入等待 go 状态。
    fn script_after_paint(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending_step.take() {
            // 成功步骤的结果文本取绘制后的状态栏：真实事件的效果可能晚于派发才落地。
            let detail = if pending.ok && !pending.expected_fail {
                self.last_result.clone()
            } else {
                pending.detail.clone()
            };
            self.log_step(
                pending.index,
                &pending.action,
                pending.ok,
                pending.expected_fail,
                &detail,
            );
        }
        let Some(dir) = self.script.as_ref().map(|script| script.dir.clone()) else {
            return;
        };
        let path = dir.join(format!("step-{:02}.ready", index + 1));
        match std::fs::write(&path, format!("step {:02}", index + 1)) {
            Ok(()) => {
                if let Some(script) = &mut self.script {
                    script.state = RunState::WaitGo(index);
                }
            }
            Err(error) => {
                self.last_result = format!("写入 {} 失败：{error}", path.display());
                self.last_error = true;
                self.script_failed = true;
                if let Some(script) = &mut self.script {
                    script.state = RunState::Done;
                }
            }
        }
        cx.notify();
    }

    /// 等一帧画完后写 ready，再轮询 {step}.go；出现后放行下一步。
    ///
    /// 用窗口上下文推进下一步：窗口最小化时不一定会再绘制，不能只依赖
    /// `render` 里的 `advance_script`，否则 `minimize` 后的 `restore` 永远排不上。
    fn spawn_script_timer(&self, index: usize, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            if this
                .update(cx, |this, cx| this.script_after_paint(index, cx))
                .is_err()
            {
                return;
            }
            loop {
                let go_name = format!("step-{:02}.go", index + 1);
                let exists = this.update(cx, |this, _cx| match &this.script {
                    Some(script) => script.dir.join(&go_name).exists(),
                    None => true,
                });
                match exists {
                    Ok(true) => break,
                    Ok(false) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                    }
                    Err(_) => return,
                }
            }
            let _ = cx.update(|window, cx| {
                this.update(cx, |this, cx| {
                    if let Some(script) = &mut this.script {
                        script.next = index + 1;
                        script.state = RunState::Ready;
                    }
                    this.advance_script(window, cx);
                    cx.notify();
                })
                .ok();
            });
        })
        .detach();
    }
}

/// 执行一步脚本。真实事件在视图更新之外派发；其余动词在一次视图更新里完成。
fn run_script_step(
    entity: &Entity<StageEditor>,
    index: usize,
    action: UiVerb,
    window: &mut Window,
    cx: &mut App,
) {
    if matches!(action, UiVerb::Quit) {
        entity.update(cx, |this, _| {
            println!(
                "step {:02}: action=quit | {}",
                index + 1,
                state_summary(&this.session)
            );
            this.write_steps_json();
            this.finish_script();
        });
        cx.quit();
        return;
    }
    let expected_fail = matches!(action, UiVerb::ExpectFail(_));
    let inner = match &action {
        UiVerb::ExpectFail(inner) => (**inner).clone(),
        other => other.clone(),
    };
    let real_event = is_real_event(&inner);
    entity.update(cx, |this, _| {
        this.last_error = false;
        if real_event {
            // 真实事件本身不改状态栏：先写上事件名，派发后的效果再覆盖它。
            this.last_result = format!("界面事件：{}", inner.label());
        }
    });
    let outcome = if is_real_event(&inner) {
        dispatch_real_event(entity, &inner, window, cx).and_then(|()| entity.read(cx).after_event())
    } else {
        entity.update(cx, |this, cx| this.execute_action(&inner, window, cx))
    };
    entity.update(cx, |this, cx| {
        let (ok, detail) = match (outcome, expected_fail) {
            (Ok(()), false) => (true, this.last_result.clone()),
            (Ok(()), true) => (false, format!("本应失败却成功：{}", this.last_result)),
            (Err(message), true) => (true, format!("已按预期失败：{message}")),
            (Err(message), false) => (false, message),
        };
        if !ok {
            this.script_failed = true;
        }
        this.pending_step = Some(PendingStep {
            index,
            action: action.clone(),
            ok,
            expected_fail,
            detail,
        });
        if let Some(script) = &mut this.script {
            script.state = RunState::WaitPaint(index);
        }
        this.spawn_script_timer(index, window, cx);
        cx.notify();
    });
}

/// 在视图更新之外派发真实平台事件。
fn dispatch_real_event(
    entity: &Entity<StageEditor>,
    action: &UiVerb,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    match action {
        UiVerb::Focus { index } => focus_field(entity, *index, window, cx),
        UiVerb::Blur => {
            let focus = entity.read(cx).focus.clone();
            focus.focus(window, cx);
            Ok(())
        }
        UiVerb::KeyEvent(keys) => dispatch_key(keys, window, cx),
        UiVerb::Click(id) => {
            let rect = entity
                .read(cx)
                .control_rects
                .borrow()
                .get(id)
                .copied()
                .ok_or_else(|| format!("没有控件 {id} 的实测矩形"))?;
            dispatch_click(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0, window, cx);
            Ok(())
        }
        UiVerb::Scroll { id, dy } => {
            let rect = entity
                .read(cx)
                .control_rects
                .borrow()
                .get(id)
                .copied()
                .ok_or_else(|| format!("没有控件 {id} 的实测矩形"))?;
            let position = point(px(rect.x + rect.w / 2.0), px(rect.y + rect.h / 2.0));
            let modifiers = window.modifiers();
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.0), px(*dy))),
                    modifiers,
                    touch_phase: TouchPhase::default(),
                    source: ScrollSource::Pointer,
                }),
                cx,
            );
            Ok(())
        }
        UiVerb::DragReal {
            x0,
            y0,
            x1,
            y1,
            hold,
        } => {
            let origin = entity.read(cx).layout;
            dispatch_drag(
                (origin.x, origin.y),
                (*x0, *y0),
                (*x1, *y1),
                *hold,
                window,
                cx,
            );
            Ok(())
        }
        UiVerb::MouseUp { x, y } => {
            let origin = entity.read(cx).layout;
            dispatch_mouse_up(origin.x + x, origin.y + y, window, cx);
            Ok(())
        }
        UiVerb::Type { index, value } => {
            focus_field(entity, *index, window, cx)?;
            let input = entity
                .read(cx)
                .fields
                .get(index.saturating_sub(1))
                .cloned()
                .ok_or_else(|| format!("数值输入框 {index} 不存在"))?;
            let current = input.read(cx).value().to_string();
            for _ in 0..current.chars().count() {
                dispatch_key("backspace", window, cx)?;
            }
            for character in value.chars() {
                let source = character.to_string();
                let mut keystroke = Keystroke::parse_with_os(&source, cx.platform_info().os)
                    .map_err(|error| format!("无法解析字符 {source:?}：{error}"))?;
                keystroke.key_char = Some(source);
                window.dispatch_keystroke(keystroke, cx);
            }
            dispatch_key("enter", window, cx)
        }
        UiVerb::Typecam { key, value } => {
            let input = entity
                .read(cx)
                .camera_input_entity(key)
                .cloned()
                .ok_or_else(|| format!("机位输入框 {key} 不存在"))?;
            input.update(cx, |state, cx| {
                let handle = state.focus_handle(cx);
                handle.focus(window, cx);
            });
            let current = input.read(cx).value().to_string();
            for _ in 0..current.chars().count() {
                dispatch_key("backspace", window, cx)?;
            }
            for character in value.chars() {
                let source = character.to_string();
                let mut keystroke = Keystroke::parse_with_os(&source, cx.platform_info().os)
                    .map_err(|error| format!("无法解析字符 {source:?}：{error}"))?;
                keystroke.key_char = Some(source);
                window.dispatch_keystroke(keystroke, cx);
            }
            Ok(())
        }
        other => Err(format!("动词 {} 不是真实事件动词", other.label())),
    }
}

fn focus_field(
    entity: &Entity<StageEditor>,
    index: usize,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    let input = entity
        .read(cx)
        .fields
        .get(index.saturating_sub(1))
        .cloned()
        .ok_or_else(|| format!("数值输入框 {index} 不存在"))?;
    input.update(cx, |state, cx| {
        let handle = state.focus_handle(cx);
        handle.focus(window, cx);
    });
    Ok(())
}

fn dispatch_key(keys: &str, window: &mut Window, cx: &mut App) -> Result<(), String> {
    // 界面脚本里的快捷键沿用 `handle_key` 的 `ctrl+z` 写法；GPUI 的按键解析用 `-`
    // 分隔修饰键，这里统一成 `-`，两种写法都能派发真实键盘事件。
    let source = keys.replace('+', "-");
    let keystroke = Keystroke::parse_with_os(&source, cx.platform_info().os)
        .map_err(|error| format!("无法解析按键 {keys:?}：{error}"))?;
    window.dispatch_keystroke(keystroke, cx);
    Ok(())
}

fn dispatch_click(x: f32, y: f32, window: &mut Window, cx: &mut App) {
    let position = point(px(x), px(y));
    let modifiers = window.modifiers();
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        }),
        cx,
    );
}

fn dispatch_mouse_up(x: f32, y: f32, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers: window.modifiers(),
            click_count: 1,
        }),
        cx,
    );
}

/// `hold` 为真时只按下并移动、不抬起：留给后续步骤在拖动途中取消。
fn dispatch_drag(
    origin: (f32, f32),
    from: (f32, f32),
    to: (f32, f32),
    hold: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let at = |t: f32| {
        point(
            px(origin.0 + from.0 + (to.0 - from.0) * t),
            px(origin.1 + from.1 + (to.1 - from.1) * t),
        )
    };
    let modifiers = window.modifiers();
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: at(0.0),
            pressed_button: None,
            modifiers,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at(0.0),
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    for step in 1..=8 {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at(step as f32 / 8.0),
                pressed_button: Some(MouseButton::Left),
                modifiers,
            }),
            cx,
        );
    }
    if !hold {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at(1.0),
                modifiers,
                click_count: 1,
            }),
            cx,
        );
    }
}

/// JSON 字符串转义：只处理会破坏结构的字符。
fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}
