//! 轴对齐包围盒：用于取景、资源统计与遮挡核对。

use glam::{Mat4, Vec3};

/// 轴对齐包围盒。空盒的 min 大于 max，聚合时不参与。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn empty() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y || self.min.z > self.max.z
    }

    pub fn from_point(point: Vec3) -> Self {
        Self {
            min: point,
            max: point,
        }
    }

    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Self {
        let mut bounds = Self::empty();
        for point in points {
            bounds.include_point(point);
        }
        bounds
    }

    pub fn include_point(&mut self, point: Vec3) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }

    pub fn union(&self, other: &Self) -> Self {
        if other.is_empty() {
            return *self;
        }
        if self.is_empty() {
            return *other;
        }
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// 八个角点，顺序固定。
    pub fn corners(&self) -> [Vec3; 8] {
        let (min, max) = (self.min, self.max);
        [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(min.x, max.y, max.z),
            Vec3::new(max.x, max.y, max.z),
        ]
    }

    /// 变换后的包围盒：按变换后的八角点重新求轴对齐外包。
    pub fn transformed(&self, matrix: &Mat4) -> Self {
        if self.is_empty() {
            return Self::empty();
        }
        Self::from_points(
            self.corners()
                .into_iter()
                .map(|corner| (matrix * corner.extend(1.0)).truncate()),
        )
    }

    pub fn center(&self) -> Vec3 {
        if self.is_empty() {
            Vec3::ZERO
        } else {
            (self.min + self.max) * 0.5
        }
    }

    pub fn size(&self) -> Vec3 {
        if self.is_empty() {
            Vec3::ZERO
        } else {
            self.max - self.min
        }
    }

    /// 半对角线长度，取景距离的基准。
    pub fn radius(&self) -> f32 {
        self.size().length() * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_bounds_stay_empty() {
        let empty = Aabb::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.union(&empty), empty);
        assert_eq!(empty.transformed(&Mat4::IDENTITY), empty);
        assert_eq!(empty.radius(), 0.0);
    }

    #[test]
    fn union_and_center_work() {
        let a = Aabb::from_points([Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)]);
        let b = Aabb::from_point(Vec3::new(-1.0, 0.0, 0.0));
        let union = a.union(&b);
        assert_eq!(union.min, Vec3::new(-1.0, 0.0, 0.0));
        assert_eq!(union.max, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(union.center(), Vec3::new(0.0, 1.0, 1.5));
    }

    #[test]
    fn transformed_bounds_use_all_eight_corners() {
        let unit = Aabb {
            min: Vec3::splat(-0.5),
            max: Vec3::splat(0.5),
        };
        let rotated = unit.transformed(&Mat4::from_rotation_y(std::f32::consts::FRAC_PI_4));
        let expected = 0.5 * std::f32::consts::SQRT_2;
        assert!((rotated.max.x - expected).abs() < 1e-5);
        assert!((rotated.max.z - expected).abs() < 1e-5);
        assert!((rotated.max.y - 0.5).abs() < 1e-6);
    }
}
