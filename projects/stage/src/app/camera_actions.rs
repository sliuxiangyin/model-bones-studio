//! 界面机位动作：表单输入、新建/更新/删除/默认机位、观察模式、画幅、过渡与实时推进。
//!
//! 作者机位编辑一律经 `EditorSession::apply` 进入模型与权限检查；运行模式下的临时
//! 镜头观察只发观察命令，不写作者配置，也不改默认机位。

use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use stage::{
    camera::{CameraMode, CameraPreset, OutputAspect},
    editor::Command,
    scene::InstanceId,
};

use super::{editor::StageEditor, editor_fields::fmt_num};

/// 左栏页签：场景（层级 + 灯光环境）与机位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftTab {
    #[default]
    Scene,
    Cameras,
}

/// 机位表单的五个输入框：ID、目标引用、垂直 FOV、近裁面、远裁面。
pub struct CameraInputs {
    pub id: Entity<InputState>,
    pub target: Entity<InputState>,
    pub fov: Entity<InputState>,
    pub near: Entity<InputState>,
    pub far: Entity<InputState>,
}

impl CameraInputs {
    pub fn build(window: &mut Window, cx: &mut Context<StageEditor>) -> Self {
        let id = cx.new(|cx| InputState::new(window, cx).placeholder("cam-1"));
        let target = cx.new(|cx| InputState::new(window, cx).placeholder("目标对象 ID"));
        let fov = cx.new(|cx| InputState::new(window, cx).placeholder("50"));
        let near = cx.new(|cx| InputState::new(window, cx).placeholder("自动"));
        let far = cx.new(|cx| InputState::new(window, cx).placeholder("自动"));
        Self {
            id,
            target,
            fov,
            near,
            far,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Entity<InputState>> {
        match key {
            "id" => Some(&self.id),
            "target" => Some(&self.target),
            "fov" => Some(&self.fov),
            "near" => Some(&self.near),
            "far" => Some(&self.far),
            _ => None,
        }
    }

    /// 供快捷键屏蔽判断：任一机位输入框聚焦都不抢键。
    pub fn all(&self) -> [&Entity<InputState>; 5] {
        [&self.id, &self.target, &self.fov, &self.near, &self.far]
    }
}

struct CameraForm {
    id: String,
    target: String,
    fov: Option<f32>,
    near: Option<f32>,
    far: Option<f32>,
}

impl StageEditor {
    pub fn open_left_tab(&mut self, tab: LeftTab, cx: &mut Context<Self>) {
        self.left_tab = tab;
        self.last_result = format!(
            "左栏：{}",
            match tab {
                LeftTab::Scene => "场景",
                LeftTab::Cameras => "机位",
            }
        );
        self.last_error = false;
        cx.notify();
    }

    pub fn camera_input_entity(&self, key: &str) -> Option<&Entity<InputState>> {
        self.camera_inputs.get(key)
    }

    fn camera_input_text(&self, key: &str, cx: &App) -> String {
        self.camera_inputs
            .get(key)
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default()
    }

    fn fail_camera(&mut self, action: &str, message: String, cx: &mut Context<Self>) {
        self.last_result = format!("{action}：失败：{message}");
        self.last_error = true;
        cx.notify();
    }

    /// 把预设字段回填进表单（下一步渲染时执行，写 InputState 需要窗口）。
    pub fn load_camera_into_inputs(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(preset) = self
            .session
            .camera_presets()
            .into_iter()
            .find(|preset| preset.id == id)
        else {
            self.fail_camera("载入机位", format!("机位 {id} 不存在"), cx);
            return;
        };
        self.last_result = format!("机位表单：载入 {id}");
        self.last_error = false;
        self.pending_camera_load = Some(preset);
        cx.notify();
    }

    /// 渲染时把待载入机位写进输入框；没有待载入项时什么都不改，避免覆盖用户键入。
    pub fn sync_camera_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preset) = self.pending_camera_load.take() else {
            return;
        };
        let texts = [
            preset.id.clone(),
            preset.target_object.clone().unwrap_or_default(),
            fmt_num(preset.fov_y),
            preset.near.map(fmt_num).unwrap_or_default(),
            preset.far.map(fmt_num).unwrap_or_default(),
        ];
        let inputs = [
            &self.camera_inputs.id,
            &self.camera_inputs.target,
            &self.camera_inputs.fov,
            &self.camera_inputs.near,
            &self.camera_inputs.far,
        ];
        for (input, text) in inputs.into_iter().zip(texts) {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    fn parse_optional_number(label: &str, text: &str) -> Result<Option<f32>, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        trimmed
            .parse::<f32>()
            .map(Some)
            .map_err(|_| format!("{label} 不是有效数值：{trimmed:?}"))
    }

    fn read_camera_form(&self, cx: &App) -> Result<CameraForm, String> {
        let id = self.camera_input_text("id", cx);
        if id.is_empty() {
            return Err("机位 ID 不能为空".into());
        }
        let target = self.camera_input_text("target", cx);
        let fov = Self::parse_optional_number("FOV", &self.camera_input_text("fov", cx))?;
        let near = Self::parse_optional_number("近裁面", &self.camera_input_text("near", cx))?;
        let far = Self::parse_optional_number("远裁面", &self.camera_input_text("far", cx))?;
        if near.is_some() != far.is_some() {
            return Err("近裁面与远裁面必须同时填写".into());
        }
        Ok(CameraForm {
            id,
            target,
            fov,
            near,
            far,
        })
    }

    /// 由当前实际视角 + 表单覆盖值生成机位预设；校验由命令入口统一给出错误类别。
    fn prepare_camera_preset(&self, update: bool, cx: &App) -> Result<CameraPreset, String> {
        let form = self.read_camera_form(cx)?;
        let existing = self
            .session
            .camera_presets()
            .into_iter()
            .find(|preset| preset.id == form.id);
        if update && existing.is_none() {
            return Err(format!("机位 {} 不存在，无法更新", form.id));
        }
        let mode = self.session.observe_mode();
        let target_object = if form.target.is_empty() {
            if mode == CameraMode::Target {
                self.session
                    .target_object()
                    .map(str::to_string)
                    .or_else(|| {
                        self.session
                            .selection()
                            .first()
                            .map(|id| id.as_str().to_string())
                    })
            } else {
                None
            }
        } else {
            Some(form.target.clone())
        };
        if mode == CameraMode::Target {
            let Some(target) = target_object.as_deref() else {
                return Err("目标观察模式需要目标对象：请填写目标 ID 或选中对象".into());
            };
            let instance =
                InstanceId::new(target).map_err(|error| format!("目标对象 ID 无效：{error:#}"))?;
            if self.session.scene().instance(&instance).is_none() {
                return Err(format!("目标对象 {target} 不存在，无法保存目标观察机位"));
            }
        }
        let aspect = self
            .session
            .output_aspect()
            .or_else(|| existing.as_ref().and_then(|preset| preset.aspect))
            .unwrap_or(OutputAspect::Landscape16x9);
        let mut preset = self.session.capture_camera_preset(
            form.id.clone(),
            aspect,
            self.camera_transition_secs,
            target_object,
        );
        if let Some(fov) = form.fov {
            preset.fov_y = fov;
        }
        if let (Some(near), Some(far)) = (form.near, form.far) {
            preset.near = Some(near);
            preset.far = Some(far);
        }
        Ok(preset)
    }

    pub fn create_camera_from_inputs(&mut self, cx: &mut Context<Self>) {
        let preset = match self.prepare_camera_preset(false, cx) {
            Ok(preset) => preset,
            Err(message) => {
                self.fail_camera("新建机位", message, cx);
                return;
            }
        };
        let mode = preset.mode;
        let target = preset.target_object.clone();
        if self.apply_command(Command::AddCamera { preset }, cx) && mode == CameraMode::Target {
            // 新建的目标观察机位立即按目标刷新观察，保证运行时姿态与预设一致。
            let _ = self.apply_command(
                Command::ViewSetObserveMode {
                    mode,
                    target_object: target,
                },
                cx,
            );
        }
    }

    pub fn update_camera_from_inputs(&mut self, cx: &mut Context<Self>) {
        let preset = match self.prepare_camera_preset(true, cx) {
            Ok(preset) => preset,
            Err(message) => {
                self.fail_camera("更新机位", message, cx);
                return;
            }
        };
        let _ = self.apply_command(Command::SetCamera { preset }, cx);
    }

    pub fn delete_camera_from_inputs(&mut self, cx: &mut Context<Self>) {
        let id = self.camera_input_text("id", cx);
        if id.is_empty() {
            self.fail_camera("删除机位", "机位 ID 不能为空".into(), cx);
            return;
        }
        let _ = self.apply_command(Command::RemoveCamera { id }, cx);
    }

    pub fn set_default_camera_from_inputs(&mut self, cx: &mut Context<Self>) {
        let id = self.camera_input_text("id", cx);
        if id.is_empty() {
            self.fail_camera("设置默认机位", "机位 ID 不能为空".into(), cx);
            return;
        }
        let _ = self.apply_command(Command::SetDefaultCamera { id: Some(id) }, cx);
    }

    pub fn clear_default_camera(&mut self, cx: &mut Context<Self>) {
        let _ = self.apply_command(Command::SetDefaultCamera { id: None }, cx);
    }

    pub fn switch_camera_from_row(&mut self, id: &str, cx: &mut Context<Self>) {
        let _ = self.apply_command(
            Command::ViewSwitchCamera {
                id: id.to_string(),
                transition_secs: Some(self.camera_transition_secs),
            },
            cx,
        );
    }

    pub fn set_camera_transition(&mut self, secs: f32, cx: &mut Context<Self>) {
        self.camera_transition_secs = secs;
        self.last_result = format!("机位过渡：{secs}s");
        self.last_error = false;
        cx.notify();
    }

    pub fn set_camera_observe_mode(&mut self, mode: CameraMode, cx: &mut Context<Self>) {
        let target_text = self.camera_input_text("target", cx);
        let target_object = if mode == CameraMode::Target && !target_text.is_empty() {
            Some(target_text)
        } else {
            None
        };
        let _ = self.apply_command(
            Command::ViewSetObserveMode {
                mode,
                target_object,
            },
            cx,
        );
    }

    pub fn set_camera_output_aspect(
        &mut self,
        aspect: Option<OutputAspect>,
        cx: &mut Context<Self>,
    ) {
        let _ = self.apply_command(Command::ViewSetOutputAspect { aspect }, cx);
    }

    pub fn camera_fly(&mut self, forward: f32, right: f32, up: f32, cx: &mut Context<Self>) {
        let _ = self.apply_command(Command::ViewFly { forward, right, up }, cx);
    }

    pub fn camera_look(&mut self, yaw_degrees: f32, pitch_degrees: f32, cx: &mut Context<Self>) {
        let _ = self.apply_command(
            Command::ViewLook {
                yaw_degrees,
                pitch_degrees,
            },
            cx,
        );
    }

    pub fn camera_orbit(&mut self, yaw_degrees: f32, pitch_degrees: f32, cx: &mut Context<Self>) {
        let _ = self.apply_command(
            Command::ViewOrbit {
                yaw_degrees,
                pitch_degrees,
            },
            cx,
        );
    }

    /// 无界面脚本时按真实经过时间推进机位过渡，并定时唤醒重绘直到过渡完成。
    /// 界面脚本存在时由 `camera-tick` 确定性推进，避免等待 go 时漂移。
    pub fn advance_realtime_transition(&mut self, cx: &mut Context<Self>) {
        if self.script.is_some() || !self.session.has_transition() {
            self.transition_last_tick = None;
            return;
        }
        let now = Instant::now();
        let dt = self
            .transition_last_tick
            .map(|last| now.duration_since(last).as_secs_f32())
            .unwrap_or(0.0);
        self.transition_last_tick = Some(now);
        if dt > 0.0 {
            match self
                .session
                .apply(Command::ViewAdvanceTransition { delta_secs: dt })
            {
                Ok(effect) => {
                    if effect.model_changed {
                        self.rev += 1;
                    }
                }
                Err(error) => {
                    self.last_result = format!("推进机位过渡：失败：{error:#}");
                    self.last_error = true;
                }
            }
        }
        if self.session.has_transition() && !self.transition_tick_scheduled {
            self.transition_tick_scheduled = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.transition_tick_scheduled = false;
                    cx.notify();
                });
            })
            .detach();
        }
        if !self.session.has_transition() {
            self.transition_last_tick = None;
        }
    }
}
