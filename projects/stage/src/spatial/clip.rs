//! 凸多面体裁剪：用一组半空间平面把三角形裁成多边形，判断是否还有交叠。
//!
//! 平面约定 `normal · p + offset >= 0` 为内侧。AABB 与相机近裁锥都用同一套裁剪，
//! 避免粗筛阶段误判。

use glam::Vec3;

/// 半空间平面：内侧满足 `normal · p + offset >= 0`。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Plane {
    pub normal: Vec3,
    pub offset: f32,
}

impl Plane {
    pub fn new(normal: Vec3, point_on_plane: Vec3) -> Self {
        Self {
            normal,
            offset: -normal.dot(point_on_plane),
        }
    }

    pub fn distance(&self, point: Vec3) -> f32 {
        self.normal.dot(point) + self.offset
    }
}

const EPSILON: f32 = 1e-6;

/// 把三角形依次用半空间裁剪，返回交集多边形的顶点；接触边界也算相交。
pub(crate) fn clip_triangle_halfspaces(a: Vec3, b: Vec3, c: Vec3, planes: &[Plane]) -> Vec<Vec3> {
    let mut polygon = vec![a, b, c];
    for plane in planes {
        if polygon.is_empty() {
            return polygon;
        }
        let mut next: Vec<Vec3> = Vec::with_capacity(polygon.len() + 1);
        for index in 0..polygon.len() {
            let current = polygon[index];
            let following = polygon[(index + 1) % polygon.len()];
            let dc = plane.distance(current);
            let dn = plane.distance(following);
            if dc >= -EPSILON {
                next.push(current);
            }
            let crosses = (dc > EPSILON && dn < -EPSILON) || (dc < -EPSILON && dn > EPSILON);
            if crosses {
                let t = (dc / (dc - dn)).clamp(0.0, 1.0);
                next.push(current.lerp(following, t));
            }
        }
        polygon = next;
    }
    polygon
}

/// 三角形与半空间交集是否非空；接触边界也算相交，宁可在粗筛阶段保守。
pub(crate) fn triangle_intersects_halfspaces(a: Vec3, b: Vec3, c: Vec3, planes: &[Plane]) -> bool {
    !clip_triangle_halfspaces(a, b, c, planes).is_empty()
}

/// 三角形与半空间交集中的真实点：取裁剪后交集多边形的顶点平均，
/// 该点位于凸交集内（不是原始三角形重心）。
pub(crate) fn intersection_point(a: Vec3, b: Vec3, c: Vec3, planes: &[Plane]) -> Option<Vec3> {
    let polygon = clip_triangle_halfspaces(a, b, c, planes);
    if polygon.is_empty() {
        return None;
    }
    let sum = polygon
        .iter()
        .fold(Vec3::ZERO, |accumulator, point| accumulator + *point);
    let point = sum / polygon.len() as f32;
    point.is_finite().then_some(point)
}

/// 轴对齐包围盒的六个内侧平面。
pub(crate) fn aabb_planes(min: Vec3, max: Vec3) -> [Plane; 6] {
    [
        Plane {
            normal: Vec3::X,
            offset: -min.x,
        },
        Plane {
            normal: Vec3::NEG_X,
            offset: max.x,
        },
        Plane {
            normal: Vec3::Y,
            offset: -min.y,
        },
        Plane {
            normal: Vec3::NEG_Y,
            offset: max.y,
        },
        Plane {
            normal: Vec3::Z,
            offset: -min.z,
        },
        Plane {
            normal: Vec3::NEG_Z,
            offset: max.z,
        },
    ]
}

/// 三角形与 AABB 是否相交（精确裁剪，不只是包围盒重叠）。
pub(crate) fn triangle_intersects_aabb(a: Vec3, b: Vec3, c: Vec3, min: Vec3, max: Vec3) -> bool {
    triangle_intersects_halfspaces(a, b, c, &aabb_planes(min, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_triangle_overlaps_box_only_when_inside_or_touching() {
        let a = Vec3::new(0.0, 0.0, 0.0);
        let b = Vec3::new(1.0, 0.0, 0.0);
        let c = Vec3::new(0.0, 1.0, 0.0);
        assert!(triangle_intersects_aabb(
            a,
            b,
            c,
            Vec3::new(0.2, 0.2, -1.0),
            Vec3::new(0.4, 0.4, 1.0)
        ));
        assert!(triangle_intersects_aabb(
            a,
            b,
            c,
            Vec3::new(-1.0, -1.0, -0.1),
            Vec3::new(2.0, 2.0, 0.1)
        ));
        assert!(!triangle_intersects_aabb(
            a,
            b,
            c,
            Vec3::new(2.0, 2.0, -1.0),
            Vec3::new(3.0, 3.0, 1.0)
        ));
        // 斜三角形包围盒覆盖对角空区，但实际三角形不经过该盒。
        let big = Vec3::new(0.75, 0.25, -0.1);
        assert!(!triangle_intersects_aabb(
            a,
            b,
            c,
            big - Vec3::splat(0.02),
            big + Vec3::splat(0.02)
        ));
    }
}
