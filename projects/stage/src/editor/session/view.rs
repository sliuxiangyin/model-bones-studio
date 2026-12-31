//! 观察命令：选择、镜头设置、环绕、取景与裁剪范围刷新。观察命令不记历史。

use anyhow::{Result, ensure};
use glam::{Quat, Vec3};

use crate::{
    camera::{CameraMode, default_view_direction, frame_bounds},
    scene::{Aabb, InstanceId},
};

use super::{CommandEffect, EditorSession, UNCHANGED};

impl EditorSession {
    /// 选中：实例必须存在，重复 ID 只保留一次。
    pub(super) fn select(&mut self, ids: Vec<InstanceId>) -> Result<CommandEffect> {
        for id in &ids {
            ensure!(
                self.scene.instance(id).is_some(),
                "实例 {} 不存在，无法选中",
                id.as_str()
            );
        }
        let mut selection: Vec<InstanceId> = Vec::new();
        for id in ids {
            if !selection.contains(&id) {
                selection.push(id);
            }
        }
        self.selection = selection;
        Ok(UNCHANGED)
    }

    pub(super) fn clear_selection(&mut self) -> Result<CommandEffect> {
        self.selection.clear();
        Ok(UNCHANGED)
    }

    pub(super) fn set_camera(&mut self, position: Vec3, target: Vec3) -> Result<CommandEffect> {
        self.ensure_movable("调整镜头位置")?;
        self.cancel_transition_at_current();
        let mut camera = self.camera;
        camera.position = position;
        camera.target = target;
        camera.validate()?;
        self.camera = camera;
        if self.explicit_clip {
            self.camera.validate()?;
        } else {
            self.refresh_depth();
        }
        if self.observe_mode == CameraMode::Target {
            self.refresh_target_observation();
        }
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    pub(super) fn orbit(&mut self, yaw_degrees: f32, pitch_degrees: f32) -> Result<CommandEffect> {
        ensure!(
            yaw_degrees.is_finite() && pitch_degrees.is_finite(),
            "环绕角度含非有限值"
        );
        self.ensure_movable("环绕镜头")?;
        self.cancel_transition_at_current();
        let offset = self.camera.position - self.camera.target;
        let mut rotated = Quat::from_axis_angle(Vec3::Y, yaw_degrees.to_radians()) * offset;
        let axis = rotated.cross(Vec3::Y);
        if axis.length() > 1e-6 {
            rotated = Quat::from_axis_angle(axis.normalize(), pitch_degrees.to_radians()) * rotated;
        }
        let mut camera = self.camera;
        camera.position = camera.target + rotated;
        camera.validate()?;
        self.camera = camera;
        if self.explicit_clip {
            self.camera.validate()?;
        } else {
            self.refresh_depth();
        }
        if self.observe_mode == CameraMode::Target {
            self.refresh_target_observation();
        }
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    /// 按当前场景包围盒重新取景。
    pub(super) fn view_frame(&mut self) -> Result<CommandEffect> {
        self.ensure_movable("取景")?;
        self.cancel_transition_at_current();
        let bounds = self.scene.bounds();
        self.camera = frame_bounds(
            &bounds,
            self.camera.aspect,
            self.camera.fov_y_degrees,
            default_view_direction(),
        );
        self.explicit_clip = false;
        self.camera.validate()?;
        if self.observe_mode == CameraMode::Target {
            self.refresh_target_observation();
        }
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    /// 镜头或场景变化后重算裁剪范围。
    pub(super) fn refresh_depth(&mut self) {
        let bounds = self.scene.bounds();
        let (near, far) = depth_range(self.camera.position, &bounds);
        self.camera.near = near;
        self.camera.far = far;
    }
}

/// 相机到包围盒八个角点的最近与最远距离，留出余量。
pub(super) fn depth_range(position: Vec3, bounds: &Aabb) -> (f32, f32) {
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
