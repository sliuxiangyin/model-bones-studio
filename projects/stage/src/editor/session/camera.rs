//! P5 机位会话逻辑：作者机位增删改与默认机位、运行时观察模式、过渡与目标丢失。
//!
//! 作者配置写入 author.cameras/default_camera 并记历史；运行时临时镜头仅改 camera 与观察
//! 状态，不写作者配置。过渡以累计时间采样：位置/FOV 线性、旋转四元数最短弧，零时长直接切换。

use anyhow::{Result, anyhow, ensure};
use glam::{Quat, Vec3};
use serde_json::Value;

use crate::{
    camera::{
        Camera, CameraConfig, CameraMode, CameraPose, CameraPreset, append_camera_entry,
        default_camera_json, interpolate_pose, interpret_cameras, remove_camera_entry,
        replace_camera_entry, validate_camera_preset,
    },
    scene::InstanceId,
};

use super::{CommandEffect, EditorSession, UNCHANGED};

/// 未显式指定时，机位切换默认过渡时长（秒）。
pub const DEFAULT_TRANSITION_SECS: f32 = 0.5;

/// 进行中的机位过渡：保存起止姿态与累计时间，保证不同帧率下同一时刻结果一致。
#[derive(Debug, Clone)]
pub(super) struct CameraTransition {
    pub target_id: String,
    pub from: CameraPose,
    pub to: CameraPose,
    pub to_camera: Camera,
    pub elapsed_secs: f64,
    pub duration_secs: f64,
}

fn changed() -> CommandEffect {
    CommandEffect {
        model_changed: true,
        history_pushed: false,
    }
}

impl EditorSession {
    // ---- 查询与访问器 ----

    pub fn camera_config(&self) -> Result<CameraConfig> {
        interpret_cameras(&self.author.cameras, &self.author.default_camera)
    }

    pub fn camera_presets(&self) -> Vec<CameraPreset> {
        self.camera_config()
            .map(|config| config.presets)
            .unwrap_or_default()
    }

    pub fn default_camera_id(&self) -> Option<String> {
        match &self.author.default_camera {
            Value::String(name) => Some(name.clone()),
            _ => None,
        }
    }

    pub fn active_camera(&self) -> Option<&str> {
        self.active_camera.as_deref()
    }

    pub fn observe_mode(&self) -> CameraMode {
        self.observe_mode
    }

    pub fn target_object(&self) -> Option<&str> {
        self.target_object.as_deref()
    }

    pub fn camera_warning(&self) -> Option<&str> {
        self.camera_warning.as_deref()
    }

    pub fn output_aspect(&self) -> Option<crate::camera::OutputAspect> {
        self.camera_output_aspect
    }

    pub fn viewport_size(&self) -> (u32, u32) {
        self.viewport_size
    }

    /// 当前输出画幅在视口内的实际像素矩形；None 时铺满整个视口。
    pub fn render_rect(&self) -> crate::camera::PixelRect {
        let (width, height) = self.viewport_size;
        match self.camera_output_aspect {
            Some(aspect) => crate::camera::PixelRect::fit_aspect(width, height, aspect),
            None => crate::camera::PixelRect::full(width, height),
        }
    }

    pub fn has_transition(&self) -> bool {
        self.transition.is_some()
    }

    pub fn transition_progress(&self) -> Option<f32> {
        let transition = self.transition.as_ref()?;
        if transition.duration_secs <= 0.0 {
            Some(1.0)
        } else {
            Some((transition.elapsed_secs / transition.duration_secs).clamp(0.0, 1.0) as f32)
        }
    }

    pub fn transition_target(&self) -> Option<&str> {
        self.transition
            .as_ref()
            .map(|transition| transition.target_id.as_str())
    }

    /// 由当前实际视角捕获一个机位预设，供界面“新建/更新”使用。
    pub fn capture_camera_preset(
        &self,
        id: String,
        aspect: crate::camera::OutputAspect,
        transition_secs: f32,
        target_object: Option<String>,
    ) -> CameraPreset {
        CameraPreset {
            id,
            position: self.camera.position.to_array(),
            target: self.camera.target.to_array(),
            rotation: Some(self.camera.orientation().to_array()),
            fov_y: self.camera.fov_y_degrees,
            near: Some(self.camera.near),
            far: Some(self.camera.far),
            aspect: Some(aspect),
            mode: self.observe_mode,
            target_object,
            transition_secs: Some(transition_secs),
        }
    }

    // ---- 作者机位编辑（Edit，记历史） ----

    pub(super) fn add_camera(&mut self, preset: CameraPreset) -> Result<CommandEffect> {
        validate_camera_preset(&preset)?;
        let config = self.camera_config()?;
        ensure!(
            config.get(&preset.id).is_none(),
            "机位 ID 重复：{}",
            preset.id
        );
        let before = self.scene.clone();
        let mut cameras = self.author.cameras.clone();
        append_camera_entry(&mut cameras, &preset)?;
        interpret_cameras(&cameras, &self.author.default_camera)?;
        self.author.cameras = cameras;
        let effect = self.commit("新增机位", before);
        // 新机位成为活动机位：立即把当前实际视角/镜头参数切到新预设，
        // 避免表单覆盖的 FOV 或裁剪范围与活动机位不一致。
        self.switch_camera(preset.id.clone(), Some(0.0))?;
        Ok(effect)
    }

    pub(super) fn update_camera(&mut self, preset: CameraPreset) -> Result<CommandEffect> {
        validate_camera_preset(&preset)?;
        let config = self.camera_config()?;
        ensure!(
            config.get(&preset.id).is_some(),
            "机位 {} 不存在，无法更新",
            preset.id
        );
        let before = self.scene.clone();
        let mut cameras = self.author.cameras.clone();
        replace_camera_entry(&mut cameras, &preset)?;
        interpret_cameras(&cameras, &self.author.default_camera)?;
        self.author.cameras = cameras;
        let active = self.active_camera.as_deref() == Some(preset.id.as_str());
        if active {
            self.observe_mode = preset.mode;
            self.target_object = preset.target_object.clone();
            if self.observe_mode != CameraMode::Target {
                self.camera_warning = None;
            }
        }
        let effect = self.commit("更新机位", before);
        if active && self.transition.is_none() {
            // 更新的是当前活动机位：立即把新姿态/镜头参数应用到观看相机，避免界面停留旧值。
            self.switch_camera(preset.id.clone(), Some(0.0))?;
        }
        Ok(effect)
    }

    pub(super) fn remove_camera(&mut self, id: String) -> Result<CommandEffect> {
        let config = self.camera_config()?;
        ensure!(config.get(&id).is_some(), "机位 {id} 不存在，无法删除");
        let before = self.scene.clone();
        let mut cameras = self.author.cameras.clone();
        remove_camera_entry(&mut cameras, &id)?;
        let mut default_camera = self.author.default_camera.clone();
        if default_camera.as_str() == Some(id.as_str()) {
            default_camera = Value::Null;
        }
        interpret_cameras(&cameras, &default_camera)?;
        self.author.cameras = cameras;
        self.author.default_camera = default_camera;
        if self.active_camera.as_deref() == Some(id.as_str()) {
            self.active_camera = None;
            if self.observe_mode == CameraMode::Fixed {
                self.observe_mode = CameraMode::Free;
            }
        }
        if self
            .transition
            .as_ref()
            .is_some_and(|transition| transition.target_id == id)
        {
            self.transition = None;
        }
        Ok(self.commit("删除机位", before))
    }

    pub(super) fn set_default_camera(&mut self, id: Option<String>) -> Result<CommandEffect> {
        let config = self.camera_config()?;
        let normalized = match id {
            Some(id) => {
                ensure!(
                    !id.trim().is_empty(),
                    "默认机位 default_camera 不能为空字符串"
                );
                ensure!(
                    config.get(&id).is_some(),
                    "默认机位 default_camera 引用了不存在的机位：{id}"
                );
                Some(id)
            }
            None => None,
        };
        let before = self.scene.clone();
        self.author.default_camera = default_camera_json(normalized.as_deref());
        interpret_cameras(&self.author.cameras, &self.author.default_camera)?;
        Ok(self.commit("设置默认机位", before))
    }

    // ---- 运行时观察（View，不记历史、不写作者配置） ----

    pub(super) fn set_output_aspect(
        &mut self,
        aspect: Option<crate::camera::OutputAspect>,
    ) -> Result<CommandEffect> {
        let next_aspect = match aspect {
            Some(aspect) => aspect.ratio(),
            None => {
                if self.viewport_size.0 > 0 && self.viewport_size.1 > 0 {
                    self.viewport_size.0 as f32 / self.viewport_size.1 as f32
                } else {
                    self.camera.aspect
                }
            }
        };
        let mut camera = self.camera;
        camera.aspect = next_aspect;
        camera.validate()?;
        self.camera = camera;
        self.camera_output_aspect = aspect;
        Ok(changed())
    }

    pub(super) fn set_observe_mode(
        &mut self,
        mode: CameraMode,
        target_object: Option<String>,
    ) -> Result<CommandEffect> {
        let target = if mode == CameraMode::Target {
            let candidate = target_object
                .or_else(|| self.target_object.clone())
                .or_else(|| self.selection.first().map(|id| id.as_str().to_string()))
                .ok_or_else(|| anyhow!("目标观察模式需要目标对象：请选择对象或填写目标对象 ID"))?;
            let instance_id = InstanceId::new(candidate.clone())
                .map_err(|error| anyhow!("目标对象 ID 无效：{error}"))?;
            ensure!(
                self.scene.instance(&instance_id).is_some(),
                "目标对象 {} 不存在，无法进入目标观察",
                candidate
            );
            Some(candidate)
        } else {
            None
        };
        self.cancel_transition_at_current();
        match mode {
            CameraMode::Fixed | CameraMode::Free | CameraMode::Orbit => {
                self.observe_mode = mode;
                self.camera_warning = None;
            }
            CameraMode::Target => {
                self.observe_mode = CameraMode::Target;
                self.target_object = target;
                self.camera_warning = None;
                self.refresh_target_observation();
            }
        }
        Ok(changed())
    }

    pub(super) fn switch_camera(
        &mut self,
        id: String,
        transition_secs: Option<f32>,
    ) -> Result<CommandEffect> {
        let plan = super::avoidance::plan_switch(self, &id, transition_secs)?;
        super::avoidance::apply_switch_plan(self, plan)
    }

    /// 探测到目标机位的端点净空与连续路径；不改变相机、活动机位、画幅与过渡。
    pub(super) fn probe_camera_path(
        &mut self,
        id: String,
        transition_secs: Option<f32>,
    ) -> Result<CommandEffect> {
        let plan = super::avoidance::plan_switch(self, &id, transition_secs)?;
        self.last_camera_route = Some(plan.route);
        Ok(UNCHANGED)
    }

    pub(super) fn advance_transition(&mut self, delta_secs: f32) -> Result<CommandEffect> {
        ensure!(
            delta_secs.is_finite() && delta_secs >= 0.0,
            "过渡推进时长必须是非负有限值，收到 {delta_secs}"
        );
        let Some(mut transition) = self.transition.take() else {
            return Ok(UNCHANGED);
        };
        transition.elapsed_secs += f64::from(delta_secs);
        let progress = if transition.duration_secs <= 0.0 {
            1.0
        } else {
            (transition.elapsed_secs / transition.duration_secs).clamp(0.0, 1.0)
        };
        if progress >= 1.0 {
            self.camera = transition.to_camera;
            if self.observe_mode == CameraMode::Target {
                self.refresh_target_observation();
            }
            return Ok(changed());
        }
        let pose = interpolate_pose(&transition.from, &transition.to, progress as f32);
        let camera = pose.to_camera(self.camera.aspect);
        camera.validate()?;
        self.camera = camera;
        self.transition = Some(transition);
        Ok(changed())
    }

    pub(super) fn fly(&mut self, forward: f32, right: f32, up: f32) -> Result<CommandEffect> {
        ensure!(
            forward.is_finite() && right.is_finite() && up.is_finite(),
            "自由飞行位移含非有限值"
        );
        self.ensure_movable("自由移动镜头")?;
        self.cancel_transition_at_current();
        let (forward_axis, right_axis, up_axis) = self.camera.basis();
        let delta = forward_axis * forward + right_axis * right + up_axis * up;
        let mut camera = self.camera;
        camera.position += delta;
        camera.target += delta;
        camera.validate()?;
        self.camera = camera;
        if !self.explicit_clip {
            self.refresh_depth();
        }
        if self.observe_mode == CameraMode::Target {
            self.refresh_target_observation();
        }
        Ok(changed())
    }

    pub(super) fn look(&mut self, yaw_degrees: f32, pitch_degrees: f32) -> Result<CommandEffect> {
        ensure!(
            yaw_degrees.is_finite() && pitch_degrees.is_finite(),
            "自由转向角度含非有限值"
        );
        self.ensure_movable("自由转向镜头")?;
        self.cancel_transition_at_current();
        let rotation = Quat::from_axis_angle(Vec3::Y, yaw_degrees.to_radians())
            * self.camera.orientation()
            * Quat::from_axis_angle(Vec3::X, pitch_degrees.to_radians());
        let rotation = rotation.normalize();
        let distance = (self.camera.target - self.camera.position)
            .length()
            .max(1e-4);
        let mut camera = self.camera;
        camera.target = camera.position + (rotation * Vec3::NEG_Z) * distance;
        camera.up = rotation * Vec3::Y;
        camera.validate()?;
        self.camera = camera;
        if self.observe_mode == CameraMode::Target {
            self.refresh_target_observation();
        }
        Ok(changed())
    }

    // ---- 内部同步 ----

    pub(super) fn ensure_movable(&self, action: &str) -> Result<()> {
        ensure!(
            self.observe_mode != CameraMode::Fixed,
            "固定机位观察模式下不能{action}；请先切换到自由、轨道或目标观察模式"
        );
        Ok(())
    }

    pub(super) fn cancel_transition_at_current(&mut self) {
        self.transition = None;
    }

    /// 编辑命令成功后同步运行时目标观察：对象移动/隐藏/删除时更新或保留最后有效姿态。
    pub(super) fn sync_camera_runtime_after_edit(&mut self) {
        if let Ok(config) = self.camera_config() {
            if let Some(active) = self.active_camera.clone()
                && config.get(&active).is_none()
            {
                self.active_camera = None;
                if self.observe_mode == CameraMode::Fixed {
                    self.observe_mode = CameraMode::Free;
                }
                if self
                    .transition
                    .as_ref()
                    .is_some_and(|transition| transition.target_id == active)
                {
                    self.transition = None;
                }
            }
        }
        if self.observe_mode == CameraMode::Target && self.transition.is_none() {
            self.refresh_target_observation();
        }
    }

    /// 目标观察：目标存在且有效可见时看向其世界原点；丢失或隐藏时保留最后有效姿态并提示。
    pub(super) fn refresh_target_observation(&mut self) {
        if self.observe_mode != CameraMode::Target {
            return;
        }
        let Some(target) = self.target_object.clone() else {
            self.camera_warning = Some("目标观察缺少目标对象引用，保留最后有效姿态".to_string());
            return;
        };
        let Ok(instance_id) = InstanceId::new(target.clone()) else {
            self.camera_warning = Some(format!("目标对象 {target} 的 ID 无效，保留最后有效姿态"));
            return;
        };
        let visible = self.scene.instance(&instance_id).is_some()
            && self.scene.effective_visible(&instance_id);
        let focus = if visible {
            self.scene
                .world_matrix(&instance_id)
                .ok()
                .map(|world| world.w_axis.truncate())
                .filter(|point| point.is_finite())
        } else {
            None
        };
        let Some(focus) = focus else {
            self.camera_warning = Some(format!("目标对象 {target} 丢失或不可见，保留最后有效姿态"));
            return;
        };
        let offset = focus - self.camera.position;
        if offset.length() <= 1e-6 {
            self.camera_warning = Some(format!(
                "目标对象 {target} 与相机位置重合，保留最后有效姿态"
            ));
            return;
        }
        let direction = offset.normalize();
        let mut up = self.camera.up;
        if direction.cross(up).length() <= 1e-6 {
            up = if direction.y.abs() > 0.999 {
                Vec3::Z
            } else {
                Vec3::Y
            };
        }
        let mut camera = self.camera;
        camera.target = focus;
        camera.up = up;
        if camera.validate().is_err() {
            self.camera_warning = Some(format!(
                "目标对象 {target} 无法形成有效视角，保留最后有效姿态"
            ));
            return;
        }
        self.camera = camera;
        self.camera_warning = None;
    }
}
