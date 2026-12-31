//! 射线：屏幕点反投影、包围盒与三角形求交。

use anyhow::{Result, ensure};
use glam::{Vec3, Vec4};

use crate::{
    camera::Camera,
    scene::{Aabb, try_inverse},
};

/// 一条射线：起点与单位方向。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    /// 构造并归一化方向；零向量与非有限值一律拒绝。
    pub fn new(origin: Vec3, direction: Vec3) -> Result<Self> {
        ensure!(
            origin.is_finite() && direction.is_finite(),
            "射线起点或方向含非有限值"
        );
        let length = direction.length();
        ensure!(length > 1e-6, "射线方向不能为零向量");
        Ok(Self {
            origin,
            direction: direction / length,
        })
    }

    /// 从相机与归一化设备坐标（-1..1，+Y 向上）反投影出一条射线。
    ///
    /// 投影深度范围是 0..1，与 wgpu 一致：z=0 为近裁剪面，z=1 为远裁剪面。
    pub fn from_camera(camera: &Camera, ndc_x: f32, ndc_y: f32) -> Result<Self> {
        ensure!(
            ndc_x.is_finite() && ndc_y.is_finite(),
            "屏幕坐标含非有限值：({ndc_x}, {ndc_y})"
        );
        let inverse = try_inverse(camera.view_projection())
            .map_err(|error| anyhow::anyhow!("相机视图投影矩阵无法反投影：{error}"))?;
        // 起点取相机位置，方向指向该屏幕点对应的远裁剪面点：
        // 命中距离即「离相机多远」，与视口里的直觉一致。
        let far = unproject(inverse, ndc_x, ndc_y, 1.0)?;
        Self::new(camera.position, far - camera.position)
    }

    pub fn point_at(&self, distance: f32) -> Vec3 {
        self.origin + self.direction * distance
    }

    /// 与轴对齐包围盒求交，返回进入距离；起点在盒内时返回 0。
    pub fn intersect_aabb(&self, bounds: &Aabb) -> Option<f32> {
        if bounds.is_empty() {
            return None;
        }
        let mut enter = f32::NEG_INFINITY;
        let mut exit = f32::INFINITY;
        for axis in 0..3 {
            let origin = self.origin[axis];
            let direction = self.direction[axis];
            let min = bounds.min[axis];
            let max = bounds.max[axis];
            if direction.abs() < 1e-9 {
                if origin < min || origin > max {
                    return None;
                }
                continue;
            }
            let mut near = (min - origin) / direction;
            let mut far = (max - origin) / direction;
            if near > far {
                std::mem::swap(&mut near, &mut far);
            }
            enter = enter.max(near);
            exit = exit.min(far);
            if enter > exit {
                return None;
            }
        }
        if exit < 0.0 {
            return None;
        }
        Some(enter.max(0.0))
    }

    /// 与三角形求交（Möller–Trumbore），双面都算命中，返回距离。
    pub fn intersect_triangle(&self, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
        let edge1 = b - a;
        let edge2 = c - a;
        let pvec = self.direction.cross(edge2);
        let determinant = edge1.dot(pvec);
        if determinant.abs() < 1e-9 {
            return None;
        }
        let inverse = 1.0 / determinant;
        let tvec = self.origin - a;
        let u = tvec.dot(pvec) * inverse;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let qvec = tvec.cross(edge1);
        let v = self.direction.dot(qvec) * inverse;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let distance = edge2.dot(qvec) * inverse;
        (distance >= 0.0).then_some(distance)
    }
}

fn unproject(inverse: glam::Mat4, ndc_x: f32, ndc_y: f32, ndc_z: f32) -> Result<Vec3> {
    let clip = inverse * Vec4::new(ndc_x, ndc_y, ndc_z, 1.0);
    ensure!(
        clip.w.abs() > 1e-9,
        "反投影结果退化：w={}，无法得到世界坐标",
        clip.w
    );
    Ok((clip / clip.w).truncate())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::frame_bounds;

    fn unit_box() -> Aabb {
        Aabb {
            min: Vec3::splat(-0.5),
            max: Vec3::splat(0.5),
        }
    }

    #[test]
    fn rejects_zero_and_non_finite_directions() {
        assert!(Ray::new(Vec3::ZERO, Vec3::ZERO).is_err());
        assert!(Ray::new(Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 0.0)).is_err());
        let ray = Ray::new(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0)).unwrap();
        assert!((ray.direction.length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn aabb_hit_reports_entry_distance_and_misses_report_none() {
        let ray = Ray::new(Vec3::new(0.0, 0.0, -5.0), Vec3::Z).unwrap();
        let distance = ray.intersect_aabb(&unit_box()).unwrap();
        assert!((distance - 4.5).abs() < 1e-5);
        let miss = Ray::new(Vec3::new(0.0, 2.0, -5.0), Vec3::Z).unwrap();
        assert!(miss.intersect_aabb(&unit_box()).is_none());
        let inside = Ray::new(Vec3::ZERO, Vec3::Z).unwrap();
        assert_eq!(inside.intersect_aabb(&unit_box()), Some(0.0));
        assert!(ray.intersect_aabb(&Aabb::empty()).is_none());
    }

    #[test]
    fn triangle_hit_is_double_sided_and_rejects_outside_points() {
        let ray = Ray::new(Vec3::new(0.25, 0.25, -1.0), Vec3::Z).unwrap();
        let a = Vec3::new(0.0, 0.0, 0.0);
        let b = Vec3::new(1.0, 0.0, 0.0);
        let c = Vec3::new(0.0, 1.0, 0.0);
        assert!((ray.intersect_triangle(a, b, c).unwrap() - 1.0).abs() < 1e-5);
        // 背面同样命中。
        let back = Ray::new(Vec3::new(0.25, 0.25, 1.0), Vec3::NEG_Z).unwrap();
        assert!((back.intersect_triangle(a, b, c).unwrap() - 1.0).abs() < 1e-5);
        let outside = Ray::new(Vec3::new(2.0, 2.0, -1.0), Vec3::Z).unwrap();
        assert!(outside.intersect_triangle(a, b, c).is_none());
    }

    #[test]
    fn camera_unprojection_passes_through_the_picked_screen_point() {
        let camera = frame_bounds(&unit_box(), 16.0 / 9.0, 45.0, Vec3::new(0.0, 0.0, -1.0));
        let ray = Ray::from_camera(&camera, 0.0, 0.0).unwrap();
        // 屏幕中心射线必须穿过相机目标点。
        let to_target = camera.target - ray.origin;
        let along = to_target.dot(ray.direction);
        assert!((to_target - ray.direction * along).length() < 1e-4);
        assert!(ray.intersect_aabb(&unit_box()).is_some());
    }
}
