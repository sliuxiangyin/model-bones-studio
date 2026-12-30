use glam::Vec3;

pub(crate) struct Mesh {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
}

struct Node {
    min: Vec3,
    max: Vec3,
    start: usize,
    end: usize,
    next: usize,
}

pub(super) struct Triangle {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    pub normal: Vec3,
}

impl Triangle {
    fn new(vertices: &[Vec3], ids: &[u32]) -> Option<Self> {
        let a = *vertices.get(ids[0] as usize)?;
        let b = *vertices.get(ids[1] as usize)?;
        let c = *vertices.get(ids[2] as usize)?;
        let normal = (a - b).cross(b - c).try_normalize()?;
        Some(Self { a, b, c, normal })
    }

    fn edges(&self) -> [(Vec3, Vec3); 3] {
        [(self.a, self.b), (self.b, self.c), (self.c, self.a)]
    }

    fn contains(&self, p: Vec3) -> bool {
        self.edges().iter().all(|&(a, b)| {
            let edge = b - a;
            edge.cross(p - a).dot(self.normal) >= -1e-7 * edge.length()
        })
    }

    pub fn closest(&self, p: Vec3) -> Vec3 {
        let projected = p - self.normal * self.normal.dot(p - self.a);
        if self.contains(projected) {
            return projected;
        }
        let mut best = self.a;
        for (a, b) in self.edges() {
            let edge = b - a;
            let q = a + edge * ((p - a).dot(edge) / edge.length_squared()).clamp(0., 1.);
            if q.distance_squared(p) < best.distance_squared(p) {
                best = q;
            }
        }
        best
    }
}

/// Blender BLI_bvhtree_ray_cast DFS culls leaves with fast_ray_nearest_hit:
/// an axis with |ray_dot_axis| < FLT_EPSILON uses idot = FLT_MAX, so a leaf
/// whose epsilon-padded bbox ends exactly at the ray origin on that axis
/// degenerates to t2 = 0 and is skipped before the triangle callback runs.
struct LeafCull {
    idot: [f32; 3],
    index: [usize; 6],
    r: f32,
}

impl LeafCull {
    fn new(d: Vec3, r: f32) -> Self {
        let dir = [d.x, d.y, d.z];
        let mut idot = [0.; 3];
        let mut index = [0usize; 6];
        for (i, &dot) in dir.iter().enumerate() {
            idot[i] = if dot.abs() < f32::EPSILON {
                f32::MAX
            } else {
                dot.recip()
            };
            index[2 * i] = usize::from(idot[i] < 0.);
            index[2 * i + 1] = 1 - index[2 * i];
            index[2 * i] += 2 * i;
            index[2 * i + 1] += 2 * i;
        }
        Self { idot, index, r }
    }

    fn culled(&self, a: Vec3, b: Vec3, c: Vec3, p: Vec3) -> bool {
        let eps = Vec3::splat(f32::EPSILON);
        let min = a.min(b).min(c) - eps;
        let max = a.max(b).max(c) + eps;
        let bv = [min.x, max.x, min.y, max.y, min.z, max.z];
        let (i, idot) = (&self.index, &self.idot);
        let t1x = (bv[i[0]] - p.x) * idot[0];
        let t2x = (bv[i[1]] - p.x) * idot[0];
        let t1y = (bv[i[2]] - p.y) * idot[1];
        let t2y = (bv[i[3]] - p.y) * idot[1];
        let t1z = (bv[i[4]] - p.z) * idot[2];
        let t2z = (bv[i[5]] - p.z) * idot[2];
        let separated = t1x > t2y || t2x < t1y || t1x > t2z || t2x < t1z || t1y > t2z || t2y < t1z;
        let behind = t2x < 0. || t2y < 0. || t2z < 0.;
        let beyond = t1x > self.r || t1y > self.r || t1z > self.r;
        if separated || behind || beyond {
            return true;
        }
        !(t1x.max(t1y).max(t1z) < self.r)
    }
}

impl Mesh {
    pub fn new((vertices, ids): (&[Vec3], &[u32])) -> Self {
        let triangles: Vec<_> = ids
            .chunks_exact(3)
            .filter_map(|t| Triangle::new(vertices, t))
            .collect();
        let mut mesh = Self {
            triangles,
            nodes: Vec::new(),
        };
        if !mesh.triangles.is_empty() {
            mesh.build(0, mesh.triangles.len());
        }
        mesh
    }

    // Preorder BVH: next skips an entire subtree without a query-time stack.
    fn build(&mut self, start: usize, end: usize) {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        let slice = &mut self.triangles[start..end];
        for t in slice.iter() {
            min = min.min(t.a).min(t.b).min(t.c);
            max = max.max(t.a).max(t.b).max(t.c);
        }
        let i = self.nodes.len();
        self.nodes.push(Node {
            min,
            max,
            start,
            end,
            next: 0,
        });
        if slice.len() > 8 {
            let axis = (max - min).max_position();
            let center = |t: &Triangle| t.a[axis] + t.b[axis] + t.c[axis];
            let mid = (start + end) / 2;
            slice.select_nth_unstable_by(mid - start, |a, b| center(a).total_cmp(&center(b)));
            self.build(start, mid);
            self.build(mid, end);
        }
        self.nodes[i].next = self.nodes.len();
    }

    fn visit(&self, intersects: impl Fn(&Node) -> bool, mut visit: impl FnMut(&Triangle)) {
        let mut i = 0;
        while let Some(n) = self.nodes.get(i) {
            if !intersects(n) {
                i = n.next;
                continue;
            }
            i += 1;
            if i == n.next {
                for t in &self.triangles[n.start..n.end] {
                    visit(t);
                }
            }
        }
    }

    pub(super) fn nearby(&self, p: Vec3, r: f32, visit: impl FnMut(&Triangle)) {
        self.visit(
            |n| p.clamp(n.min, n.max).distance_squared(p) <= r * r,
            visit,
        );
    }

    fn line_candidates(&self, p: Vec3, d: Vec3, r: f32, visit: impl FnMut(&Triangle)) {
        let intersects = |n: &Node| {
            let (mut lo, mut hi) = (-r, r);
            for k in 0..3 {
                let a = n.min[k] - p[k] - 1e-6;
                let b = n.max[k] - p[k] + 1e-6;
                if d[k].abs() < 1e-8 {
                    if a > 0. || b < 0. {
                        return false;
                    }
                } else {
                    let (s, t) = (a / d[k], b / d[k]);
                    lo = lo.max(s.min(t));
                    hi = hi.min(s.max(t));
                    if lo > hi {
                        return false;
                    }
                }
            }
            true
        };
        self.visit(intersects, visit);
    }

    /// Blender isect_ray_tri_watertight_v3 + meshlaplacian bvh_callback:
    /// shear onto the dominant axis and keep the exact f32 operation order,
    /// so near-zero hits at a shared start vertex agree with the original BVH.
    pub(crate) fn front_occluded(&self, p: Vec3, ray: Vec3) -> bool {
        let r = ray.length();
        if r == 0. {
            return false;
        }
        let d = ray * r.recip();
        self.watertight_hit(p, d, r, true).is_some()
    }

    /// A two-sided BVH ray needs the closest hit. Heat visibility can stop
    /// at the first front-facing blocker and retains its leaf culling rules.
    pub(crate) fn watertight_hit(&self, p: Vec3, d: Vec3, r: f32, front_only: bool) -> Option<f32> {
        let cull = LeafCull::new(d, r);
        let (dx, dy, dz) = (d.x.abs(), d.y.abs(), d.z.abs());
        let z = if dx > dy {
            if dx > dz { 0 } else { 2 }
        } else if dy > dz {
            1
        } else {
            2
        };
        let mut x = if z != 2 { z + 1 } else { 0 };
        let mut y = if x != 2 { x + 1 } else { 0 };
        if d[z] < 0. {
            std::mem::swap(&mut x, &mut y);
        }
        let inv_z = d[z].recip();
        let (sx, sy) = (d[x] * inv_z, d[y] * inv_z);
        let mut nearest = None;
        self.line_candidates(p, d, r, |t| {
            if front_only
                && (nearest.is_some() || cull.culled(t.a, t.b, t.c, p) || t.normal.dot(d) >= -1e-5)
            {
                return;
            }
            let [a, b, c] = [t.a, t.b, t.c].map(|v| {
                let v = v - p;
                [v[x] - sx * v[z], v[y] - sy * v[z], v[z]]
            });
            let u = c[0] * b[1] - c[1] * b[0];
            let v = a[0] * c[1] - a[1] * c[0];
            let w = b[0] * a[1] - b[1] * a[0];
            if (u < 0. || v < 0. || w < 0.) && (u > 0. || v > 0. || w > 0.) {
                return;
            }
            let det = u + v + w;
            if det == 0. || !det.is_finite() {
                return;
            }
            let hit = (u * a[2] + v * b[2] + w * c[2]) * inv_z;
            if (if det < 0. { -hit } else { hit }) < 0. {
                return;
            }
            let distance = hit * det.recip();
            if distance < nearest.unwrap_or(r) {
                nearest = Some(distance);
            }
        });
        nearest
    }

    pub fn line(&self, p: Vec3, d: Vec3, r: f32, mut hit: impl FnMut(f32, f32)) {
        self.line_candidates(p, d, r, |t| {
            let dot = t.normal.dot(d);
            if dot.abs() < 1e-5 {
                return;
            }
            let s = t.normal.dot(t.a - p) / dot;
            if s.abs() <= r && t.contains(p + d * s) {
                hit(s, dot);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_sided_ray_returns_closest_hit_within_range() {
        let vertices = [
            Vec3::Z * 2.0,
            Vec3::Z * 2.0 + Vec3::X,
            Vec3::Z * 2.0 + Vec3::Y,
            Vec3::Z,
            Vec3::Z + Vec3::X,
            Vec3::Z + Vec3::Y,
        ];
        let mesh = Mesh::new((&vertices, &[0, 2, 1, 3, 4, 5]));
        let p = Vec3::new(0.25, 0.25, 0.0);
        assert_eq!(mesh.watertight_hit(p, Vec3::Z, 3.0, false), Some(1.0));
        assert_eq!(mesh.watertight_hit(p, Vec3::Z, 0.5, false), None);
        assert!(!mesh.front_occluded(p, Vec3::Z * 1.5));
    }

    #[test]
    fn front_occluded_skips_leaf_at_axis_aligned_degenerate_edge() {
        // Blender meshlaplacian heat: v214 -> root.x with the ray start z exactly
        // on leaf 637's epsilon-padded AABB max z (padding rounds away) and a
        // horizontal direction; fast_ray_nearest_hit yields t2z = 0 and culls it.
        let verts = [
            Vec3::new(0.03682687, -0.39136505, 3.7880058),
            Vec3::new(0.0023907898, -0.39136502, 3.7880058),
            Vec3::new(0.0023907935, -0.38792139, 3.7604568),
        ];
        let mesh = Mesh::new((&verts, &[0, 1, 2]));
        let p = Vec3::new(0.0023908056, -0.39480481, 3.7880058);
        let ray = Vec3::new(0.00120226, 0.37859386, 0.0) * (1.0 - 2e-5);
        assert!(!mesh.front_occluded(p, ray));
        let lower = p - Vec3::new(0.0, 0.0, 1e-6);
        assert!(mesh.front_occluded(lower, ray));
    }
}
