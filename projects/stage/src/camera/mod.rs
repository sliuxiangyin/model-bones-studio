//! 相机：视图与投影求值，以及按包围盒的基本取景。

use anyhow::{Result, ensure};
use glam::{Mat4, Vec3};

use crate::scene::Aabb;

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
            self.near > 0.0 && self.far > self.near,
            "近远裁剪面必须满足 0 < near < far，收到 {} 与 {}",
            self.near,
            self.far
        );
        ensure!(
            (self.target - self.position).length() > 1e-6,
            "相机位置与目标不能重合"
        );
        ensure!(self.up.length() > 1e-6, "相机上方向不能为零向量");
        Ok(())
    }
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
    fn validation_rejects_bad_parameters() {
        let mut camera = frame_bounds(&Aabb::empty(), 1.0, 45.0, default_view_direction());
        camera.fov_y_degrees = 0.0;
        assert!(camera.validate().is_err());
        let mut camera = frame_bounds(&Aabb::empty(), 1.0, 45.0, default_view_direction());
        camera.position = camera.target;
        assert!(camera.validate().is_err());
    }
}
