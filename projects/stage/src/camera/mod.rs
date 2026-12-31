//! 相机：视图与投影求值，以及按包围盒的基本取景。

use anyhow::{Result, ensure};
use glam::{Mat3, Mat4, Quat, Vec3};

use crate::scene::Aabb;

mod output;
mod pose;
mod preset;

pub use output::PixelRect;
pub use pose::{CameraPose, interpolate_pose, slerp_shortest};
pub use preset::{
    CameraConfig, CameraMode, CameraPreset, OutputAspect, append_camera_entry, cameras_json,
    default_camera_json, interpret_cameras, legacy_camera_json, preset_to_json,
    remove_camera_entry, replace_camera_entry, validate_camera_preset,
};

/// 透视相机。视图朝局部 -Z，垂直 FOV 用度保存，数学调用处转弧度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub position: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y_degrees: f32,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
}

impl Camera {
    pub fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.position, self.target, self.up)
    }

    /// 右手透视投影，深度范围 0..1，与 wgpu 一致。
    pub fn projection(&self) -> Mat4 {
        Mat4::perspective_rh(
            self.fov_y_degrees.to_radians(),
            self.aspect,
            self.near,
            self.far,
        )
    }

    pub fn view_projection(&self) -> Mat4 {
        self.projection() * self.view()
    }

    /// 当前相机世界朝向：局部 -Z 向前、+Y 向上，与 `view()` 正交基一致。
    pub fn orientation(&self) -> Quat {
        let forward = (self.target - self.position).normalize_or_zero();
        let right = forward.cross(self.up).normalize_or_zero();
        let up = right.cross(forward);
        if right.length_squared() <= 1e-12 || up.length_squared() <= 1e-12 {
            return Quat::IDENTITY;
        }
        let basis = Mat3::from_cols(right, up, -forward);
        Quat::from_mat3(&basis).normalize()
    }

    /// 相机在世界空间中的前向、右向与上方向。
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let rotation = self.orientation();
        (
            rotation * Vec3::NEG_Z,
            rotation * Vec3::X,
            rotation * Vec3::Y,
        )
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.position.is_finite() && self.target.is_finite() && self.up.is_finite(),
            "相机位置、目标或上方向含非有限值"
        );
        ensure!(
            self.fov_y_degrees.is_finite()
                && self.fov_y_degrees > 0.0
                && self.fov_y_degrees < 180.0,
            "垂直 FOV 必须在 0 到 180 度之间，收到 {}",
            self.fov_y_degrees
        );
        ensure!(
            self.aspect.is_finite() && self.aspect > 0.0,
            "宽高比必须大于 0，收到 {}",
            self.aspect
        );
        ensure!(
            self.near.is_finite()
                && self.far.is_finite()
                && self.near > 0.0
                && self.far > self.near,
            "近远裁剪面必须满足 0 < near < far，收到 {} 与 {}",
            self.near,
            self.far
        );
        let forward = self.target - self.position;
        ensure!(forward.length() > 1e-6, "相机位置与目标不能重合");
        ensure!(self.up.length() > 1e-6, "相机上方向不能为零向量");
        ensure!(
            forward.normalize().cross(self.up).length() > 1e-6,
            "相机上方向不能与视线平行"
        );
        Ok(())
    }
}

/// 由机位预设构造 Camera：有 rotation 时以 rotation 为准，否则按 target 与默认上方向推导。
/// 缺失 near/far 的旧条目使用 0.01/1000 的初值，由会话按场景自动裁剪范围覆盖。
pub fn camera_from_preset(preset: &CameraPreset, aspect: f32) -> Result<Camera> {
    ensure!(
        aspect.is_finite() && aspect > 0.0,
        "宽高比必须大于 0，收到 {aspect}"
    );
    let position = Vec3::from_array(preset.position);
    let target_point = Vec3::from_array(preset.target);
    let near = preset.near.unwrap_or(0.01);
    let far = preset.far.unwrap_or(1000.0);
    let (target, up) = if let Some(raw) = preset.rotation_quat() {
        let forward = raw * Vec3::NEG_Z;
        let up = raw * Vec3::Y;
        let distance = (target_point - position).length().max(1e-4);
        (position + forward * distance, up)
    } else {
        let direction = (target_point - position).normalize_or_zero();
        let up = if direction.y.abs() > 0.999 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        (target_point, up)
    };
    let camera = Camera {
        position,
        target,
        up,
        fov_y_degrees: preset.fov_y,
        aspect,
        near,
        far,
    };
    camera.validate()?;
    Ok(camera)
}

/// 取景方向默认值：从斜上方看向场景。
pub fn default_view_direction() -> Vec3 {
    Vec3::new(-0.55, -0.45, -0.7).normalize()
}

/// 按包围盒取景：空包围盒按单位盒处理，保证空场景也能取景。
///
/// 视线方向是相机看向的方向，相机放在目标点沿其反方向的包围球之外。
pub fn frame_bounds(
    bounds: &Aabb,
    aspect: f32,
    fov_y_degrees: f32,
    view_direction: Vec3,
) -> Camera {
    let (center, radius) = if bounds.is_empty() {
        (Vec3::ZERO, 0.5)
    } else {
        (bounds.center(), bounds.radius().max(1e-3))
    };
    let direction = if view_direction.is_finite() && view_direction.length() > 1e-6 {
        view_direction.normalize()
    } else {
        default_view_direction()
    };
    let half_y = (fov_y_degrees.to_radians() * 0.5).clamp(1e-3, std::f32::consts::FRAC_PI_2 - 1e-3);
    let half_x = (half_y.tan() * aspect.max(1e-3)).atan();
    let limiting = half_y.min(half_x);
    let distance = radius / limiting.sin() * 1.1;
    let up = if direction.dot(Vec3::Y).abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    Camera {
        position: center - direction * distance,
        target: center,
        up,
        fov_y_degrees,
        aspect,
        near: (distance - radius).max(distance * 0.05).max(0.01),
        far: distance + radius * 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(camera: &Camera, point: Vec3) -> Vec3 {
        let clip = camera.view_projection() * point.extend(1.0);
        clip.truncate() / clip.w
    }

    #[test]
    fn framing_puts_every_corner_inside_the_view() {
        let bounds = Aabb {
            min: Vec3::new(-1.0, 0.0, -2.0),
            max: Vec3::new(3.0, 2.5, 1.0),
        };
        let camera = frame_bounds(&bounds, 16.0 / 9.0, 45.0, default_view_direction());
        camera.validate().unwrap();
        for corner in bounds.corners() {
            let ndc = project(&camera, corner);
            assert!(
                ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0,
                "角点 {corner:?} 落在视锥外：{ndc:?}"
            );
        }
    }

    #[test]
    fn empty_bounds_still_frame() {
        let camera = frame_bounds(&Aabb::empty(), 4.0 / 3.0, 50.0, default_view_direction());
        camera.validate().unwrap();
        assert!(camera.position.is_finite());
        assert!(camera.far > camera.near);
    }

    #[test]
    fn degenerate_direction_falls_back_to_default() {
        let camera = frame_bounds(&Aabb::empty(), 1.0, 45.0, Vec3::ZERO);
        camera.validate().unwrap();
        let fallback = frame_bounds(&Aabb::empty(), 1.0, 45.0, default_view_direction());
        assert_eq!(camera.position, fallback.position);
    }

    #[test]
    fn orientation_roundtrips_view_basis() {
        let camera = frame_bounds(
            &Aabb {
                min: Vec3::new(-1.0, 0.0, -1.0),
                max: Vec3::new(1.0, 2.0, 1.0),
            },
            16.0 / 9.0,
            50.0,
            Vec3::new(-0.4, -0.3, -0.8),
        );
        let pose = CameraPose::from_camera(&camera);
        let roundtrip = pose.to_camera(camera.aspect);
        let delta = roundtrip
            .view()
            .to_cols_array()
            .iter()
            .zip(camera.view().to_cols_array())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(delta <= 1e-5, "姿态往返视图矩阵最大差 {delta}");
    }

    #[test]
    fn presets_carry_rotation_clip_and_legacy_defaults() {
        let rotation = Quat::from_rotation_y(30.0_f32.to_radians());
        let preset = CameraPreset {
            id: "cam".into(),
            position: [0.0, 1.0, 4.0],
            target: [0.0, 0.0, 0.0],
            rotation: Some(rotation.to_array()),
            fov_y: 55.0,
            near: Some(0.2),
            far: Some(40.0),
            aspect: Some(OutputAspect::Portrait9x16),
            mode: CameraMode::Fixed,
            target_object: None,
            transition_secs: Some(0.0),
        };
        let camera = camera_from_preset(&preset, 9.0 / 16.0).unwrap();
        assert_eq!(camera.near, 0.2);
        assert_eq!(camera.far, 40.0);
        let angle = camera.orientation().angle_between(rotation).to_degrees();
        assert!(angle < 1e-3, "rotation 未还原：{angle}°");
        let legacy = CameraPreset {
            rotation: None,
            near: None,
            far: None,
            aspect: None,
            mode: CameraMode::Free,
            ..preset
        };
        let camera = camera_from_preset(&legacy, 16.0 / 9.0).unwrap();
        assert_eq!(camera.target, Vec3::ZERO);
        assert_eq!(camera.near, 0.01);
        assert_eq!(camera.far, 1000.0);
    }

    #[test]
    fn validation_rejects_bad_parameters() {
        let mut camera = frame_bounds(&Aabb::empty(), 1.0, 45.0, default_view_direction());
        camera.fov_y_degrees = 0.0;
        assert!(camera.validate().is_err());
        let mut camera = frame_bounds(&Aabb::empty(), 1.0, 45.0, default_view_direction());
        camera.position = camera.target;
        assert!(camera.validate().is_err());
    }
}
