//! 相机姿态与最短弧插值：位置/FOV 线性、旋转四元数走最短弧。

use glam::{Quat, Vec3};

use super::Camera;

/// 相机一帧的姿态：位置、朝向、垂直 FOV、裁剪范围与用于轨道/目标的锚点距离。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub position: Vec3,
    /// 世界空间朝向（相机局部 -Z 向前、+Y 向上）。
    pub rotation: Quat,
    pub fov_y_degrees: f32,
    pub near: f32,
    pub far: f32,
    /// position 到 target 锚点的距离；只影响视图矩阵，不改变朝向。
    pub target_distance: f32,
}

impl CameraPose {
    pub fn from_camera(camera: &Camera) -> Self {
        Self {
            position: camera.position,
            rotation: camera.orientation(),
            fov_y_degrees: camera.fov_y_degrees,
            near: camera.near,
            far: camera.far,
            target_distance: (camera.target - camera.position).length().max(1e-4),
        }
    }

    /// 应用当前输出宽高比得到可投影的 Camera。
    pub fn to_camera(&self, aspect: f32) -> Camera {
        let forward = self.rotation * Vec3::NEG_Z;
        let up = self.rotation * Vec3::Y;
        let distance = if self.target_distance.is_finite() && self.target_distance > 1e-5 {
            self.target_distance
        } else {
            1.0
        };
        Camera {
            position: self.position,
            target: self.position + forward * distance,
            up,
            fov_y_degrees: self.fov_y_degrees,
            aspect,
            near: self.near,
            far: self.far,
        }
    }
}

/// 单位四元数最短弧球面插值：先统一半球，避免旋转绕远路。
pub fn slerp_shortest(from: Quat, to: Quat, t: f32) -> Quat {
    let mut a = from.normalize();
    let b = to.normalize();
    let mut dot = a.dot(b);
    if dot < 0.0 {
        a = Quat::from_xyzw(-a.x, -a.y, -a.z, -a.w);
        dot = -dot;
    }
    let t = t.clamp(0.0, 1.0);
    if dot > 0.9995 {
        let mut result = a * (1.0 - t) + b * t;
        let length = result.length();
        if length > 1e-8 {
            result /= length;
            return result;
        }
    }
    let dot = dot.clamp(-1.0, 1.0);
    let theta = dot.acos();
    let sin_theta = theta.sin();
    if sin_theta.abs() < 1e-7 {
        return a;
    }
    let wa = ((1.0 - t) * theta).sin() / sin_theta;
    let wb = (t * theta).sin() / sin_theta;
    let result = a * wa + b * wb;
    let length = result.length();
    if length > 1e-8 { result / length } else { a }
}

/// 按归一化进度 t（0..=1）插值位置、朝向、FOV、裁剪范围与目标锚点距离。
pub fn interpolate_pose(from: &CameraPose, to: &CameraPose, t: f32) -> CameraPose {
    let t = t.clamp(0.0, 1.0);
    CameraPose {
        position: from.position.lerp(to.position, t),
        rotation: slerp_shortest(from.rotation, to.rotation, t),
        fov_y_degrees: from.fov_y_degrees + (to.fov_y_degrees - from.fov_y_degrees) * t,
        near: from.near + (to.near - from.near) * t,
        far: from.far + (to.far - from.far) * t,
        target_distance: from.target_distance + (to.target_distance - from.target_distance) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(yaw_degrees: f32, x: f32, fov: f32) -> CameraPose {
        CameraPose {
            position: Vec3::new(x, 1.0, 4.0),
            rotation: Quat::from_rotation_y(yaw_degrees.to_radians()),
            fov_y_degrees: fov,
            near: 0.1,
            far: 100.0,
            target_distance: 5.0,
        }
    }

    #[test]
    fn endpoints_and_midpoint_interpolate() {
        let a = pose(0.0, 0.0, 40.0);
        let b = pose(90.0, 2.0, 80.0);
        let start = interpolate_pose(&a, &b, 0.0);
        let end = interpolate_pose(&a, &b, 1.0);
        assert_eq!(start.position, a.position);
        assert!((start.rotation.dot(a.rotation).abs() - 1.0).abs() < 1e-6);
        assert_eq!(end.position, b.position);
        assert!((end.rotation.dot(b.rotation).abs() - 1.0).abs() < 1e-6);
        let mid = interpolate_pose(&a, &b, 0.5);
        assert!((mid.position.x - 1.0).abs() < 1e-6);
        assert!((mid.fov_y_degrees - 60.0).abs() < 1e-6);
        let expected_mid = Quat::from_rotation_y(45.0_f32.to_radians());
        assert!(mid.rotation.angle_between(expected_mid) < 1e-4);
    }

    #[test]
    fn crossing_180_uses_shortest_arc() {
        let a = pose(170.0, 0.0, 50.0);
        let b = pose(-170.0, 0.0, 50.0);
        let mid = interpolate_pose(&a, &b, 0.5);
        let expected = Quat::from_rotation_y(180.0_f32.to_radians());
        let angle = mid.rotation.angle_between(expected).to_degrees();
        assert!(angle < 1e-3, "跨 ±180° 中点应到 180°，实际偏差 {angle}°");
        // 0.25 处只需走 20° 最短弧的四分之一 = 5°（绝对值），不是 85°。
        let quarter = interpolate_pose(&a, &b, 0.25);
        let expected_q = Quat::from_rotation_y(175.0_f32.to_radians());
        let error = quarter.rotation.angle_between(expected_q).to_degrees();
        assert!(error < 1e-3, "最短弧 25% 应在 175°，实际偏差 {error}°");
    }

    #[test]
    fn to_camera_roundtrips_orientation() {
        let p = pose(35.0, 1.0, 50.0);
        let camera = p.to_camera(16.0 / 9.0);
        camera.validate().unwrap();
        let back = CameraPose::from_camera(&camera);
        assert!(back.position.distance(p.position) < 1e-6);
        assert!(back.rotation.angle_between(p.rotation).to_degrees() < 1e-3);
    }
}
