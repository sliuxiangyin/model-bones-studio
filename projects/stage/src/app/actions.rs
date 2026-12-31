//! 界面动作：命令分发、数值提交、复制与指针/键盘交互。

use std::time::Duration;

use gpui_kit::*;
use stage::editor::{
    CameraRouteAction, CameraRouteReport, Command, Mode, TransformDelta, TransformKind,
    TransformSpace,
};
use stage::scene::InstanceId;

use super::{
    editor::{StageEditor, UiDrag},
    editor_fields::resolve_field_change,
    gizmo::{self, Vec2},
    script::{space_name, tool_name},
};

impl StageEditor {
    /// 经 `EditorSession::apply` 执行一条命令，并把结果或错误写进状态栏。
    pub fn apply_command(&mut self, command: Command, _cx: &mut Context<Self>) -> bool {
        let name = command.name();
        let is_switch = matches!(&command, Command::ViewSwitchCamera { .. });
        match self.session.apply(command) {
            Ok(effect) => {
                let rejected = rejected_switch_message(is_switch, self.session.last_camera_route());
                self.last_result = command_result_text(
                    name,
                    rejected,
                    self.session.history().undo_len(),
                    self.session.history().redo_len(),
                );
                self.last_error = false;
                if effect.model_changed || effect.history_pushed {
                    self.rev += 1;
                    self.fields_dirty = true;
                }
                true
            }
            Err(error) => {
                self.last_result = format!("{name}：失败：{error:#}");
                self.last_error = true;
                false
            }
        }
    }

    /// 当前作者配置是否开启自动昼夜（环境未解释时为 false）。
    pub fn daylight_enabled(&self) -> bool {
        self.session.lighting_config().daylight_enabled()
    }

    /// 采样一次宿主本地时间并注入会话；仅当样本变化时递增重绘版本。
    /// 采样失败只记录错误文本，不影响镜头过渡与手动光照。
    pub fn sample_host_clock(&mut self) -> bool {
        match stage::environment::host_local_time() {
            Ok(sample) => match self.session.set_host_time_sample(sample) {
                Ok(changed) => {
                    self.host_clock_error = None;
                    if changed {
                        self.rev += 1;
                    }
                    changed
                }
                Err(error) => {
                    self.host_clock_error = Some(format!("{error:#}"));
                    false
                }
            },
            Err(error) => {
                let message = format!("{error:#}");
                let newly_failed = self.host_clock_error.as_deref() != Some(message.as_str());
                self.host_clock_error = Some(message);
                if newly_failed && self.session.effective_time_sample().is_none() {
                    self.rev += 1;
                }
                false
            }
        }
    }

    /// 无界面脚本、自动开启且未固定时，按单调 1 秒间隔刷新宿主本地时间。
    /// 与镜头过渡的 Instant 计时各自独立；脚本模式由显式 host-time / camera-tick 驱动。
    pub fn ensure_host_clock_tick(&mut self, cx: &mut Context<Self>) {
        if self.script.is_some()
            || !self.daylight_enabled()
            || self.session.fixed_time_sample().is_some()
            || self.host_clock_tick_scheduled
        {
            return;
        }
        self.host_clock_tick_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                this.host_clock_tick_scheduled = false;
                if this.script.is_none()
                    && this.daylight_enabled()
                    && this.session.fixed_time_sample().is_none()
                {
                    this.sample_host_clock();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 保存当前场景文档：已有文档原地保存；无文档的新场景从界面首次保存路径写盘。
    /// 所有权限与校验都在命令与存储入口内，失败不写盘。
    pub fn save_scene(&mut self, cx: &mut Context<Self>) {
        let explicit;
        let result = if self.session.document_path().is_some() {
            stage::persist::save_scene_file(&mut self.session, None, None)
        } else {
            let text = self.save_path_input.read(cx).value().trim().to_string();
            if text.is_empty() {
                self.last_result = "保存场景：失败：首次保存路径不能为空".to_string();
                self.last_error = true;
                cx.notify();
                return;
            }
            explicit = std::path::PathBuf::from(text);
            stage::persist::save_scene_file(&mut self.session, Some(&explicit), None)
        };
        match result {
            Ok(report) => {
                self.last_result = format!("保存：{}", stage::persist::format_save_report(&report));
                self.last_error = false;
            }
            Err(error) => {
                self.last_result = format!("保存场景：失败：{error:#}");
                self.last_error = true;
            }
        }
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.session.set_mode(mode);
        self.sample_host_clock();
        self.ui_drag = None;
        self.pointer_down = None;
        self.orbit = None;
        self.last_result = format!("已切换到{}", mode.label());
        self.last_error = false;
        self.rev += 1;
        self.fields_dirty = true;
        cx.notify();
    }

    pub fn set_tool(&mut self, kind: TransformKind, cx: &mut Context<Self>) {
        self.tool = kind;
        self.last_result = format!("工具：{}", tool_name(kind));
        self.last_error = false;
        cx.notify();
    }

    pub fn set_space(&mut self, space: TransformSpace, cx: &mut Context<Self>) {
        self.space = space;
        self.last_result = format!("变换空间：{}", space_name(space));
        self.last_error = false;
        cx.notify();
    }

    /// 数值输入回车或失焦：只把被改过的分量提交成 `SetTransform`。
    ///
    /// 没有任何分量真正改动时直接返回，不产生命令、历史与状态栏变化。
    pub fn commit_fields(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.fields_owner.clone() else {
            return;
        };
        if self.session.selection().first() != Some(&owner) {
            self.fields_dirty = true;
            return;
        }
        let Some(current) = self
            .session
            .scene()
            .instance(&owner)
            .map(|instance| instance.transform)
        else {
            return;
        };
        let texts = match self.field_texts(cx) {
            Ok(texts) => texts,
            Err(message) => {
                self.last_result = format!("数值输入无效：{message}");
                self.last_error = true;
                cx.notify();
                return;
            }
        };
        let transform = match resolve_field_change(&current, &texts, &self.fields_synced) {
            Ok(Some(transform)) => transform,
            Ok(None) => return,
            Err(message) => {
                self.last_result = format!("数值输入无效：{message}");
                self.last_error = true;
                self.fields_dirty = true;
                cx.notify();
                return;
            }
        };
        if self.apply_command(
            Command::SetTransform {
                id: owner,
                transform,
            },
            cx,
        ) {
            self.fields_dirty = true;
            cx.notify();
        }
    }

    /// 复制选中对象：新 ID 从 `<id>-copy` 起，已占用时递增后缀。
    pub fn duplicate_selected(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.selected_id() else {
            return;
        };
        let base = format!("{}-copy", source.as_str());
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        loop {
            let Ok(id) = InstanceId::new(candidate.clone()) else {
                break;
            };
            if self.session.scene().instance(&id).is_none() {
                if self.apply_command(
                    Command::Duplicate {
                        source,
                        id: id.clone(),
                    },
                    cx,
                ) {
                    self.last_result = format!(
                        "复制：新实例 {}（历史 撤销{}）",
                        candidate,
                        self.session.history().undo_len()
                    );
                }
                break;
            }
            candidate = format!("{base}-{suffix}");
            suffix += 1;
        }
        cx.notify();
    }

    /// 键盘动作：界面快捷键与 ui-script `key` 共用。
    pub fn handle_key(&mut self, name: &str, cx: &mut Context<Self>) {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "escape" => self.cancel_interaction(cx),
            "ctrl+z" | "cmd+z" => {
                self.apply_command(Command::Undo, cx);
            }
            "ctrl+y" | "cmd+y" | "ctrl+shift+z" | "cmd+shift+z" => {
                self.apply_command(Command::Redo, cx);
            }
            "delete" => {
                if let Some(id) = self.selected_id() {
                    self.apply_command(Command::Delete { id }, cx);
                }
            }
            "f" => {
                self.apply_command(Command::ViewFrame, cx);
            }
            other => {
                self.last_result = format!("未识别的按键：{other}");
                self.last_error = true;
            }
        }
        cx.notify();
    }

    /// Esc 或右键：取消进行中的变换拖动与环绕。
    pub fn cancel_interaction(&mut self, cx: &mut Context<Self>) {
        self.ui_drag = None;
        self.pointer_down = None;
        self.orbit = None;
        if self.session.drag().is_some() {
            self.apply_command(Command::CancelTransform, cx);
        }
        cx.notify();
    }

    /// 窗口逻辑坐标 → 视口像素与视口局部逻辑坐标；统一走 `ViewportLayout::to_viewport`。
    pub fn viewport_point(
        &self,
        window_x: f32,
        window_y: f32,
        scale: f32,
    ) -> Option<((f32, f32), (f32, f32))> {
        let (vx, vy) = self.layout.to_viewport(window_x, window_y, scale)?;
        Some(((vx, vy), (vx / scale, vy / scale)))
    }

    /// 拖动中指针可能离开视口：视口内走 `to_viewport`，视口外按面板偏移相减继续。
    fn local_point(&self, window_x: f32, window_y: f32, scale: f32) -> (f32, f32) {
        match self.layout.to_viewport(window_x, window_y, scale) {
            Some((vx, vy)) => (vx / scale, vy / scale),
            None => (window_x - self.layout.x, window_y - self.layout.y),
        }
    }

    /// 视口按下：先试轴手柄（走 `BeginTransform`），否则真实拾取选中或空白取消。
    pub fn pointer_down(
        &mut self,
        window_x: f32,
        window_y: f32,
        scale: f32,
        cx: &mut Context<Self>,
    ) {
        self.pointer_down = None;
        self.orbit = None;
        self.ui_drag = None;
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            self.scale
        };
        let Some(((vx, vy), local)) = self.viewport_point(window_x, window_y, scale) else {
            return;
        };
        let (pw, ph) = (self.viewport_px.0 as f32, self.viewport_px.1 as f32);
        if pw <= 0.0 || ph <= 0.0 {
            return;
        }
        if let Some((handles, handle_len)) = self.current_handles()
            && let Some(axis) = gizmo::hit_axis_in_rect(
                &handles,
                Vec2::new(local.0, local.1),
                8.0,
                self.render_rect_logical(),
            )
        {
            let handle = handles[axis];
            let Some(id) = self.selected_id() else {
                return;
            };
            let ok = self.apply_command(
                Command::BeginTransform {
                    id,
                    kind: self.tool,
                    space: self.space,
                },
                cx,
            );
            if ok {
                self.ui_drag = Some(UiDrag {
                    axis,
                    start: local,
                    handle_origin: handle.origin,
                    handle_end: handle.end,
                    delta_axis: handle.delta_axis,
                    handle_len,
                    kind: self.tool,
                });
            } else if self.session.mode() == Mode::Run {
                // 运行模式拒绝变换，但镜头环绕仍可用。
                self.pointer_down = Some(local);
            }
            cx.notify();
            return;
        }
        self.select_from_pick(vx, vy, pw, ph, cx);
        self.pointer_down = Some(local);
        cx.notify();
    }

    /// 指针拾取并选择命中对象；未命中则取消选择。
    fn select_from_pick(&mut self, vx: f32, vy: f32, pw: f32, ph: f32, cx: &mut Context<Self>) {
        match self.session.pick(vx, vy, pw, ph) {
            Ok(Some(hit)) => {
                let _ = self.apply_command(
                    Command::Select {
                        ids: vec![hit.instance],
                    },
                    cx,
                );
            }
            Ok(None) => {
                let _ = self.apply_command(Command::ClearSelection, cx);
            }
            Err(error) => {
                self.last_result = format!("拾取失败：{error:#}");
                self.last_error = true;
            }
        }
    }

    /// 视口移动：拖动中发 `PreviewTransform`，否则超过阈值后环绕镜头。
    pub fn pointer_move(
        &mut self,
        window_x: f32,
        window_y: f32,
        scale: f32,
        cx: &mut Context<Self>,
    ) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            self.scale
        };
        let local = self.local_point(window_x, window_y, scale);
        if let Some(drag) = self.ui_drag {
            let delta = gizmo::drag_delta(
                drag.start,
                local,
                drag.handle_origin,
                drag.handle_end,
                drag.delta_axis,
                drag.handle_len,
                drag.kind,
                drag.axis,
            );
            if self.apply_command(Command::PreviewTransform { delta }, cx) {
                self.last_result = format!("预览变换：{}", describe_delta(&delta));
            }
            cx.notify();
            return;
        }
        let Some(start) = self.pointer_down else {
            return;
        };
        if let Some(last) = self.orbit {
            let dx = local.0 - last.0;
            let dy = local.1 - last.1;
            self.orbit = Some(local);
            if dx != 0.0 || dy != 0.0 {
                let yaw = -dx * 0.3;
                let pitch = -dy * 0.3;
                if self.apply_command(
                    Command::ViewOrbit {
                        yaw_degrees: yaw,
                        pitch_degrees: pitch,
                    },
                    cx,
                ) {
                    self.last_result = format!("环绕镜头：yaw {yaw:.1}° pitch {pitch:.1}°");
                }
                cx.notify();
            }
            return;
        }
        let moved = ((local.0 - start.0).powi(2) + (local.1 - start.1).powi(2)).sqrt();
        if moved >= 4.0 {
            self.orbit = Some(local);
            cx.notify();
        }
    }

    /// 视口松开：变换拖动提交（整次拖动记一条历史），否则结束环绕。
    pub fn pointer_up(
        &mut self,
        _window_x: f32,
        _window_y: f32,
        _scale: f32,
        cx: &mut Context<Self>,
    ) {
        if self.ui_drag.take().is_some() {
            self.apply_command(Command::CommitTransform, cx);
            cx.notify();
            return;
        }
        if self.pointer_down.take().is_some() {
            self.orbit = None;
            cx.notify();
        }
    }

    /// 视口右键：取消进行中的变换，否则结束环绕。
    pub fn pointer_right_down(&mut self, cx: &mut Context<Self>) {
        self.pointer_down = None;
        self.orbit = None;
        if self.ui_drag.take().is_some() || self.session.drag().is_some() {
            self.apply_command(Command::CancelTransform, cx);
        }
        cx.notify();
    }
}

/// 仅当机位切换目标被拒时取拒绝理由；正常切换与受阻切镜仍是成功执行。
fn rejected_switch_message<'a>(
    is_switch: bool,
    route: Option<&'a CameraRouteReport>,
) -> Option<&'a str> {
    if !is_switch {
        return None;
    }
    route
        .filter(|route| route.action == CameraRouteAction::Rejected)
        .map(|route| route.message.as_str())
}

/// 底栏结果：被拒的目标机位不得显示为成功，其余命令保持原成功与历史文案。
fn command_result_text(
    name: &str,
    rejected_message: Option<&str>,
    undo_len: usize,
    redo_len: usize,
) -> String {
    match rejected_message {
        Some(message) => format!("{name}：被拒绝：{message}"),
        None => format!("{name}：成功（历史 撤销{undo_len} / 重做{redo_len}）"),
    }
}

fn describe_delta(delta: &TransformDelta) -> String {
    match delta {
        TransformDelta::Translate(v) => format!("平移 ({:.3}, {:.3}, {:.3})", v.x, v.y, v.z),
        TransformDelta::Rotate { axis, degrees } => {
            format!(
                "旋转 轴({:.2},{:.2},{:.2}) {:.1}°",
                axis.x, axis.y, axis.z, degrees
            )
        }
        TransformDelta::Scale(v) => format!("缩放 ({:.3}, {:.3}, {:.3})", v.x, v.y, v.z),
    }
}

// 这里不能用 `use super::*`：父模块的 `use gpui_kit::*` 会把 gpui_macros::test 带进来。
#[cfg(test)]
mod tests {
    use stage::editor::{CameraRouteAction, CameraRouteReport, CameraRouteStatus};

    use super::{command_result_text, rejected_switch_message};

    fn route(action: CameraRouteAction, message: &str) -> CameraRouteReport {
        let status = match action {
            CameraRouteAction::Rejected => CameraRouteStatus::InvalidEndpoint,
            CameraRouteAction::BlockedCut => CameraRouteStatus::BlockedCut,
            _ => CameraRouteStatus::Clear,
        };
        CameraRouteReport {
            target_id: "bad".to_string(),
            status,
            action,
            path_checked: action != CameraRouteAction::Rejected,
            intervals: 0,
            duration_secs: 0.5,
            witness: None,
            message: message.to_string(),
        }
    }

    #[test]
    fn rejected_switch_message_applies_only_to_rejected_switch_route() {
        let rejected = route(
            CameraRouteAction::Rejected,
            "目标机位 bad 无效，保留最后可用机位",
        );
        assert_eq!(
            rejected_switch_message(true, Some(&rejected)),
            Some("目标机位 bad 无效，保留最后可用机位")
        );
        assert_eq!(rejected_switch_message(false, Some(&rejected)), None);
        let blocked = route(CameraRouteAction::BlockedCut, "路径受阻，已切镜");
        assert_eq!(rejected_switch_message(true, Some(&blocked)), None);
        let direct = route(CameraRouteAction::DirectCut, "端点净空，直接切换");
        assert_eq!(rejected_switch_message(true, Some(&direct)), None);
        assert_eq!(rejected_switch_message(true, None), None);
    }

    #[test]
    fn rejected_switch_text_has_no_success_and_normal_keeps_history() {
        let rejected = command_result_text(
            "切换机位",
            Some("目标机位 bad 无效，保留最后可用机位"),
            0,
            0,
        );
        assert_eq!(
            rejected,
            "切换机位：被拒绝：目标机位 bad 无效，保留最后可用机位"
        );
        assert!(!rejected.contains("成功"));
        assert_eq!(
            command_result_text("切换机位", None, 0, 0),
            "切换机位：成功（历史 撤销0 / 重做0）"
        );
        assert_eq!(
            command_result_text("贴合支撑", None, 1, 0),
            "贴合支撑：成功（历史 撤销1 / 重做0）"
        );
    }
}
