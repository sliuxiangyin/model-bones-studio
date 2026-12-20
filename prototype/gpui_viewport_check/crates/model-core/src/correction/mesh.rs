use glam::Vec3;

pub(super) struct Mesh {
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
        let normal = (b - a).cross(c - a).try_normalize()?;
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

    pub fn nearby(&self, p: Vec3, r: f32, visit: impl FnMut(&Triangle)) {
        self.visit(
            |n| p.clamp(n.min, n.max).distance_squared(p) <= r * r,
            visit,
        );
    }

    pub fn line(&self, p: Vec3, d: Vec3, r: f32, mut hit: impl FnMut(f32, f32)) {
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
        self.visit(intersects, |t| {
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
