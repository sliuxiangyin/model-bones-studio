//! Exact closest triangle within a bounded neighborhood of the fitted body.
use anyhow::{Result, ensure};
use glam::Vec3;

type Face = [usize; 3];

pub(super) struct Surface<'a> {
    points: &'a [Vec3],
    faces: Vec<Face>,
    root: Node,
}

struct Node {
    min: Vec3,
    max: Vec3,
    children: Option<Box<[Node; 2]>>,
}

struct Hit {
    distance_sq: f32,
    sample: Option<(Face, [f32; 3])>,
}

impl<'a> Surface<'a> {
    pub(super) fn new(points: &'a [Vec3], faces: &[Face]) -> Result<Self> {
        let mut faces: Vec<_> = faces
            .iter()
            .copied()
            .filter(|&[a, b, c]| {
                let area = (points[b] - points[a])
                    .cross(points[c] - points[a])
                    .length_squared();
                area.is_finite() && area > 0.
            })
            .collect();
        ensure!(
            !faces.is_empty(),
            "fitted SMPL-X surface has no valid triangles"
        );
        let root = Node::build(points, &mut faces);
        Ok(Self {
            points,
            faces,
            root,
        })
    }

    pub(super) fn nearest(&self, p: Vec3, radius: f32) -> Option<(Face, [f32; 3])> {
        let mut hit = Hit {
            distance_sq: radius * radius,
            sample: None,
        };
        self.root.visit(self.points, &self.faces, p, &mut hit);
        hit.sample
    }
}

impl Node {
    fn build(points: &[Vec3], faces: &mut [Face]) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for &i in faces.iter().flatten() {
            min = min.min(points[i]);
            max = max.max(points[i]);
        }
        let children = if faces.len() > 8 {
            let axis = (max - min).max_position();
            let center = |&[a, b, c]: &Face| points[a][axis] + points[b][axis] + points[c][axis];
            let mid = faces.len() / 2;
            faces.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)));
            let (left, right) = faces.split_at_mut(mid);
            Some(Box::new([
                Self::build(points, left),
                Self::build(points, right),
            ]))
        } else {
            None
        };
        Self { min, max, children }
    }

    fn bound(&self, p: Vec3) -> f32 {
        p.distance_squared(p.clamp(self.min, self.max))
    }

    fn visit(&self, points: &[Vec3], faces: &[Face], p: Vec3, hit: &mut Hit) {
        if self.bound(p) > hit.distance_sq {
            return;
        }
        if let Some(children) = &self.children {
            let (left, right) = faces.split_at(faces.len() / 2);
            let halves = [left, right];
            let first = usize::from(children[1].bound(p) < children[0].bound(p));
            for i in [first, 1 - first] {
                children[i].visit(points, halves[i], p, hit);
            }
            return;
        }
        for &face in faces {
            let [a, b, c] = face.map(|i| points[i]);
            let bary = closest(p, a, b, c);
            let q = a * bary.x + b * bary.y + c * bary.z;
            let d = p.distance_squared(q);
            if d <= hit.distance_sq {
                hit.distance_sq = d;
                hit.sample = Some((face, bary.to_array()));
            }
        }
    }
}

// Barycentrics of the orthogonal projection when inside, otherwise of the
// nearest clamped edge point (including vertices).
fn closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let n = ab.cross(ac);
    let v = (p - a).cross(ac).dot(n) / n.length_squared();
    let w = ab.cross(p - a).dot(n) / n.length_squared();
    let u = 1. - v - w;
    if u >= 0. && v >= 0. && w >= 0. {
        return Vec3::new(u, v, w);
    }
    let mut distance = f32::INFINITY;
    let mut bary = Vec3::ZERO;
    for (start, end, x, y) in [
        (a, b, Vec3::X, Vec3::Y),
        (b, c, Vec3::Y, Vec3::Z),
        (c, a, Vec3::Z, Vec3::X),
    ] {
        let edge = end - start;
        let t = ((p - start).dot(edge) / edge.length_squared()).clamp(0., 1.);
        let d = p.distance_squared(start + edge * t);
        if d < distance {
            distance = d;
            bary = x.lerp(y, t);
        }
    }
    bary
}
