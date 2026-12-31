// SPDX-License-Identifier: GPL-2.0-or-later
//! Blender 5.2.3 bmesh_decimate_collapse.cc and blenlib/intern/quadric.cc.
//! ARP HEAT_MAP uses collapse, ratio 0.2, no symmetry or vertex group.
use super::split_order::blender_mesh_edges;
use anyhow::{ensure, Result};
use glam::{DVec3, Vec3};
#[path = "decimate_heap.rs"]
mod heap;
use heap::Heap;
type Tri = [usize; 3];
#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);
impl Quadric {
    fn plane(n: DVec3, center: Vec3, weight: f64) -> Self {
        let [a, b, c] = n.to_array();
        let d = -n.dot(center.as_dvec3());
        Self(
            [
                a * a,
                b * b,
                c * c,
                a * b,
                a * c,
                b * c,
                a * d,
                b * d,
                c * d,
                d * d,
            ]
            .map(|v| v * weight),
        )
    }
    fn add(self, r: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + r.0[i]))
    }
    fn evaluate(self, p: DVec3) -> f64 {
        let [a, b, c, ab, ac, bc, ad, bd, cd, d] = self.0;
        let [x, y, z] = p.to_array();
        a * (x * x)
            + ab * 2. * (x * y)
            + ac * 2. * (x * z)
            + ad * 2. * x
            + b * (y * y)
            + bc * 2. * (y * z)
            + bd * 2. * y
            + c * (z * z)
            + cd * 2. * z
            + d
    }
    fn target(self, p: Vec3, q: Vec3) -> DVec3 {
        let [a, b, c, x, y, z, l, m, n, _] = self.0;
        let det = a * (b * c - z * z) - x * (x * c - y * z) + y * (x * z - y * b);
        if det.abs() <= 1e-8 {
            return (p.as_dvec3() + q.as_dvec3()) * 0.5;
        }
        let inv = 1. / det;
        let row = |u: f64, v: f64, w: f64| -(u * inv * l + v * inv * m + w * inv * n);
        DVec3::new(
            row(b * c - z * z, z * y - x * c, x * z - b * y),
            row(y * z - x * c, a * c - y * y, x * y - a * z),
            row(x * z - y * b, y * x - a * z, a * b - x * x),
        )
    }
}
#[derive(Default, Clone)]
struct Vertex {
    point: Vec3,
    normal: Vec3,
    q: Quadric,
    edges: Vec<usize>,
    faces: Vec<usize>,
    removed: bool,
}
struct Mesh {
    v: Vec<Vertex>,
    edges: Vec<[usize; 2]>,
    faces: Vec<Option<Tri>>,
    count: usize,
    heap: Heap,
}
impl Mesh {
    fn new(points: &[Vec3], triangles: &[[u32; 3]]) -> Result<Self> {
        let edges: Vec<_> = blender_mesh_edges(triangles)
            .into_iter()
            .map(|e| e.map(|x| x as usize))
            .collect();
        let mut mesh = Self {
            v: points
                .iter()
                .map(|&point| Vertex {
                    point,
                    ..Default::default()
                })
                .collect(),
            heap: Heap::new(edges.len()),
            edges,
            faces: vec![],
            count: triangles.len(),
        };
        for (i, &e) in mesh.edges.iter().enumerate() {
            ensure!(
                e[0] != e[1] && e.iter().all(|&k| k < points.len()),
                "Decimate invalid triangle"
            );
            for k in e {
                mesh.v[k].edges.push(i);
            }
        }
        let mut normals = Vec::new();
        for (i, t) in triangles.iter().enumerate() {
            let f = t.map(|j| j as usize);
            let [a, b, c] = f.map(|j| points[j]);
            let normal = (a - b).cross(b - c).normalize_or_zero();
            normals.push(normal);
            let q = Quadric::plane(normal.as_dvec3(), (a + b + c) * (1. / 3.), 1.);
            for (k, &j) in f.iter().enumerate() {
                let v = &mut mesh.v[j];
                v.faces.push(i);
                v.q = v.q.add(q);
                let left = (points[f[(k + 2) % 3]] - v.point).normalize_or_zero();
                let right = (points[f[(k + 1) % 3]] - v.point).normalize_or_zero();
                v.normal += normal * left.dot(right).clamp(-1., 1.).acos();
            }
            mesh.faces.push(Some(f));
        }
        for v in &mut mesh.v {
            v.normal = v.normal.normalize_or_zero();
        }
        for &[a, b] in &mesh.edges {
            if let [id] = mesh.shared(a, b).as_slice() {
                let n = (points[b] - points[a]).cross(normals[*id]).as_dvec3();
                if n.length() > f32::EPSILON as f64 {
                    let q = Quadric::plane(n.normalize(), (points[a] + points[b]) * 0.5, 100.);
                    for i in [a, b] {
                        mesh.v[i].q = mesh.v[i].q.add(q);
                    }
                }
            }
        }
        for i in 0..mesh.edges.len() {
            mesh.update(i);
        }
        Ok(mesh)
    }
    fn shared(&self, a: usize, b: usize) -> Vec<usize> {
        self.v[a]
            .faces
            .iter()
            .copied()
            .filter(|&i| self.faces[i].unwrap().contains(&b))
            .collect()
    }
    fn update(&mut self, id: usize) {
        let [a, b] = self.edges[id];
        if !(1..=2).contains(&self.shared(a, b).len()) {
            self.heap.remove(id);
            return;
        }
        let (u, v) = (&self.v[a], &self.v[b]);
        let p = u.q.add(v.q).target(u.point, v.point);
        let mut cost = ((u.q.evaluate(p) + v.q.evaluate(p)) as f32).abs();
        if cost < 1e-12 {
            cost = u.normal.dot(v.normal).abs()
                / (-u.point.distance_squared(v.point)).min(-f32::EPSILON)
                - cost;
        }
        self.heap.set(id, cost);
    }
    fn edge(&self, a: usize, b: usize) -> Option<usize> {
        self.v[a]
            .edges
            .iter()
            .copied()
            .find(|&e| self.edges[e].contains(&b))
    }
    fn invalid(&self, a: usize, b: usize, shared: &[usize], p: Vec3) -> bool {
        for k in [a, b] {
            for &id in &self.v[k].edges {
                let [i, j] = self.edges[id];
                if !(1..=2).contains(&self.shared(i, j).len()) {
                    return true;
                }
                let other = i ^ j ^ k;
                if k == a
                    && other != b
                    && self.edge(b, other).is_some()
                    && !shared
                        .iter()
                        .any(|&t| self.faces[t].unwrap().contains(&other))
                {
                    return true;
                }
            }
            for &t in &self.v[k].faces {
                if shared.contains(&t) {
                    continue;
                }
                let f = self.faces[t].unwrap();
                let i = f.iter().position(|&j| j == k).unwrap();
                let prev = self.v[f[(i + 2) % 3]].point;
                let d = prev - self.v[f[(i + 1) % 3]].point;
                let old = d.cross(prev - self.v[k].point);
                let new = d.cross(prev - p);
                if old.dot(new) <= (old.length_squared() + new.length_squared()) * 0.01 {
                    return true;
                }
            }
        }
        false
    }
    fn collapse(&mut self, id: usize) {
        let [a, b] = self.edges[id];
        let shared = self.shared(a, b);
        let q = self.v[a].q.add(self.v[b].q);
        let start = self.v[a].point;
        let end = self.v[b].point;
        let p = q.target(start, end).as_vec3();
        if self.invalid(a, b, &shared, p) {
            self.heap.set(id, f32::MAX);
            return;
        }
        let d = end - start;
        let fac = if d.abs().max_element() <= f32::EPSILON {
            0.5
        } else {
            (p - start).dot(d) / d.length_squared()
        };
        self.count -= shared.len();
        for t in shared {
            for k in self.faces[t].take().unwrap() {
                self.v[k].faces.retain(|&j| j != t);
            }
        }
        for t in std::mem::take(&mut self.v[b].faces) {
            let f = self.faces[t].as_mut().unwrap();
            for j in f {
                if *j == b {
                    *j = a;
                }
            }
            self.v[a].faces.push(t);
        }
        self.v[a].edges.retain(|&i| i != id);
        for e in std::mem::take(&mut self.v[b].edges) {
            if e == id {
                continue;
            }
            let [i, j] = self.edges[e];
            let k = i ^ j ^ b;
            if self.edge(a, k).is_some() {
                self.v[k].edges.retain(|&x| x != e);
                self.heap.remove(e);
            } else {
                self.edges[e] = [i, j].map(|v| if v == b { a } else { v });
                self.v[a].edges.push(e);
            }
        }
        self.v[b].removed = true;
        self.v[a].normal =
            (self.v[a].normal * (1. - fac) + self.v[b].normal * fac).normalize_or_zero();
        self.v[a].point = p;
        self.v[a].q = q;
        for e in self.v[a].edges.clone() {
            self.update(e);
        }
        for t in self.v[a].faces.clone() {
            let f = self.faces[t].unwrap();
            let i = f.iter().position(|&v| v == a).unwrap();
            if let Some(e) = self.edge(f[(i + 1) % 3], f[(i + 2) % 3]) {
                self.update(e);
            }
        }
    }
}
pub(super) fn reduce(points: &[Vec3], faces: &[[u32; 3]]) -> Result<(Vec<Vec3>, Vec<[u32; 3]>)> {
    let mut mesh = Mesh::new(points, faces)?;
    let target = (faces.len() as f32 * 0.2) as usize;
    while mesh.count > target {
        let Some(edge) = mesh.heap.pop() else { break };
        mesh.collapse(edge);
    }
    let mut output = Vec::new();
    let mut ids = vec![0; points.len()];
    for (i, v) in mesh.v.iter().enumerate() {
        if !v.removed {
            ids[i] = output.len() as u32;
            output.push(v.point);
        }
    }
    Ok((
        output,
        mesh.faces
            .into_iter()
            .flatten()
            .map(|f| f.map(|i| ids[i]))
            .collect(),
    ))
}
