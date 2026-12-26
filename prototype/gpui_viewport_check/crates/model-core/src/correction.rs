//! Cached, read-only correction queries in SHA metres (+Z up, -Y front).
mod body;
pub(crate) mod mesh;
mod quality;
#[cfg(test)]
mod tests;

use crate::annotation::{
    AnnotationPoint, AnnotationSet, AnnotationSide, FaceRegion, face_region, is_finger_marker,
};
use crate::face::faceit::TABLE;
use glam::Vec3;
use mesh::Mesh;

#[derive(Debug, PartialEq)]
pub enum Fit {
    Skip,
    Uncertain(&'static str),
    Candidate(Vec3),
}

pub struct Geometry {
    scale: f32,
    body: Mesh,
    face: Option<Mesh>,
}

impl Geometry {
    pub fn new(body: (&[Vec3], &[u32]), face: (&[Vec3], &[u32])) -> Self {
        let shared = std::ptr::eq(body.0, face.0) && std::ptr::eq(body.1, face.1);
        Self {
            scale: 1.,
            body: Mesh::new(body),
            face: (!shared).then(|| Mesh::new(face)),
        }
    }

    /// Imported characters may use arbitrary units. Scale lengths using the full
    /// confirmed body, never the head shell, clothing, or current camera zoom.
    pub fn character(body: (&[Vec3], &[u32]), face: (&[Vec3], &[u32])) -> Self {
        let (lo, hi) = body
            .0
            .iter()
            .map(|v| v.z)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), z| {
                (lo.min(z), hi.max(z))
            });
        let mut geo = Self::new(body, face);
        if hi > lo && (hi - lo).is_finite() {
            geo.scale = (hi - lo) / 1.7;
        }
        geo
    }

    pub fn tolerance(&self, point: &AnnotationPoint) -> f32 {
        if point.set == AnnotationSet::Face || is_finger_marker(&point.name) {
            0.0005 * self.scale
        } else {
            0.002 * self.scale
        }
    }

    pub fn fit(&self, point: &AnnotationPoint, points: &[AnnotationPoint]) -> Fit {
        if !point.valid {
            return Fit::Skip;
        }
        if !point.position.is_finite() {
            return Fit::Uncertain("坐标非有限");
        }
        match point.set {
            AnnotationSet::Body => body::fit(&self.body, point, points, self.scale),
            AnnotationSet::Face => face_fit(
                self.face.as_ref().unwrap_or(&self.body),
                point,
                points,
                self.scale,
            ),
        }
    }
}

fn face_fit(mesh: &Mesh, point: &AnnotationPoint, points: &[AnnotationPoint], scale: f32) -> Fit {
    let name = point.name.as_str();
    if name == "jaw_pivot" || !TABLE.iter().any(|s| s.name == name) {
        return Fit::Skip;
    }
    let region = face_region(name);
    let sensitive = matches!(region, FaceRegion::Lip | FaceRegion::Eye);
    let radius = scale * if sensitive { 0.006 } else { 0.015 };
    let p = point.position;
    let mut best = None;
    let mut distance = radius;
    mesh.nearby(p, radius, |t| {
        let q = t.closest(p);
        let gap = p.distance(q);
        if gap < distance {
            distance = gap;
            best = Some((q, t.normal));
        }
    });
    let Some((q, n)) = best else {
        return Fit::Uncertain("附近无头部皮肤");
    };
    let side = match point.side {
        AnnotationSide::Left => 1.,
        AnnotationSide::Right => -1.,
        AnnotationSide::Mid => 0.,
    };
    let outward = match region {
        FaceRegion::Ear | FaceRegion::Cheek | FaceRegion::Jaw => {
            Vec3::new(side, -1., if name == "chin_bottom" { -1. } else { 0. }).normalize()
        }
        _ => Vec3::NEG_Y,
    };
    if q.x * side < -0.0005 * scale
        || n.dot(outward) < 0.12
        || (q - p).dot(n).abs() < distance * 0.5
    {
        return Fit::Uncertain("皮肤朝向、侧别或网格边缘不可靠");
    }
    let mut covered = false;
    mesh.line(q, outward, 0.025 * scale, |s, dot| {
        let s = s / scale;
        covered |= s > 0.0001 || (sensitive && (-0.006..-0.0001).contains(&s) && dot > 0.12);
    });
    if covered {
        return Fit::Uncertain("目标附近存在遮挡或多层皮肤");
    }
    if sensitive && ((q - p).with_y(0.).length() > 0.002 * scale || crosses_seam(point, points, q))
    {
        return Fit::Uncertain("可能跨越眼睑或唇缝");
    }
    Fit::Candidate(q)
}

fn crosses_seam(point: &AnnotationPoint, points: &[AnnotationPoint], q: Vec3) -> bool {
    let name = &point.name;
    let (opposite, sign) = if name.contains("_upper_") {
        (name.replace("_upper_", "_lower_"), 1.)
    } else if name.contains("_lower_") {
        (name.replace("_lower_", "_upper_"), -1.)
    } else {
        return false;
    };
    points.iter().any(|other| {
        if other.set != AnnotationSet::Face
            || !other.valid
            || other.side != point.side
            || other.name != opposite
        {
            return false;
        }
        let gap = sign * (point.position.z - other.position.z);
        !gap.is_finite() || gap <= 0. || sign * (q.z - other.position.z) <= 0.5 * gap
    })
}
