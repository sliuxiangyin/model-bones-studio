//! 三角形最近点查询（供 Data Transfer POLYINTERP_NEAREST 使用）：
//! 最近面与体素骨热共用 Blender 四边形翻转判定。

use anyhow::{Result, ensure};
use glam::Vec3;

#[derive(Clone, Debug)]
pub struct TriIndex {
    pub verts: [u32; 3],
    pub face: usize,
}

/// 按面顺序生成 corner triangle 及所属面索引。
pub fn triangulate_faces(faces: &[Vec<u32>]) -> Vec<TriIndex> {
    let mut out = Vec::new();
    for (face, f) in faces.iter().enumerate() {
        match f.len() {
            0..=2 => {}
            3 => out.push(TriIndex { verts: [f[0], f[1], f[2]], face }),
            4 => {
                out.push(TriIndex { verts: [f[0], f[1], f[2]], face });
                out.push(TriIndex { verts: [f[0], f[2], f[3]], face });
            }
            _ => {
                for i in 1..f.len() - 1 {
                    out.push(TriIndex { verts: [f[0], f[i], f[i + 1]], face });
                }
            }
        }
    }
    out
}

struct Node {
    lo: Vec3,
    hi: Vec3,
    kind: Kind,
}

enum Kind {
    Leaf(Vec<usize>),
    Branch(Box<Node>, Box<Node>),
}

fn dist2_box(p: Vec3, lo: Vec3, hi: Vec3) -> f32 {
    let c = p.clamp(lo, hi);
    (p - c).length_squared()
}

fn node_bounds(ids: &[usize], tri_bounds: &[(Vec3, Vec3)]) -> (Vec3, Vec3) {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for &i in ids {
        lo = lo.min(tri_bounds[i].0);
        hi = hi.max(tri_bounds[i].1);
    }
    (lo, hi)
}

fn build_node(
    mut ids: Vec<usize>,
    tri_bounds: &[(Vec3, Vec3)],
    centroids: &[Vec3],
) -> Node {
    let (lo, hi) = node_bounds(&ids, tri_bounds);
    if ids.len() <= 4 {
        return Node { lo, hi, kind: Kind::Leaf(ids) };
    }
    let axis = (0..3)
        .max_by(|&a, &b| {
            let sa = (0..ids.len())
                .map(|k| centroids[ids[k]][a])
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(mn, mx), x| (mn.min(x), mx.max(x)));
            let sb = (0..ids.len())
                .map(|k| centroids[ids[k]][b])
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(mn, mx), x| (mn.min(x), mx.max(x)));
            (sa.1 - sa.0).total_cmp(&(sb.1 - sb.0))
        })
        .unwrap_or(0);
    ids.sort_by(|&a, &b| centroids[a][axis].total_cmp(&centroids[b][axis]).then(a.cmp(&b)));
    let mid = ids.len() / 2;
    let right = ids.split_off(mid);
    let left_node = build_node(ids, tri_bounds, centroids);
    let right_node = build_node(right, tri_bounds, centroids);
    Node { lo, hi, kind: Kind::Branch(Box::new(left_node), Box::new(right_node)) }
}

pub struct TriNearest {
    tris: Vec<TriIndex>,
    root: Option<Node>,
}

fn tri_bounds(verts: &[Vec3], tri: &[u32; 3]) -> (Vec3, Vec3) {
    let a = verts[tri[0] as usize];
    let b = verts[tri[1] as usize];
    let c = verts[tri[2] as usize];
    (a.min(b).min(c), a.max(b).max(c))
}

impl TriNearest {
    pub fn new(vertices: &[Vec3], faces: &[Vec<u32>]) -> Result<Self> {
        let mut tris = triangulate_faces(faces);
        let mut offset = 0;
        for face in faces {
            if face.len() == 4 {
                let [a, b] = super::poly_mesh::quad_triangles(vertices, face);
                tris[offset].verts = a;
                tris[offset + 1].verts = b;
            }
            offset += face.len().saturating_sub(2);
        }
        ensure!(tris.is_empty() || vertices.iter().all(|p| p.is_finite()), "最近面查询坐标无效");
        ensure!(
            faces.iter().flatten().all(|&i| (i as usize) < vertices.len()),
            "最近面查询面顶点越界"
        );
        let root = if tris.is_empty() {
            None
        } else {
            let bounds: Vec<(Vec3, Vec3)> =
                tris.iter().map(|t| tri_bounds(vertices, &t.verts)).collect();
            let centroids: Vec<Vec3> = bounds
                .iter()
                .map(|(lo, hi)| (*lo + *hi) * 0.5)
                .collect();
            let ids: Vec<usize> = (0..tris.len()).collect();
            Some(build_node(ids, &bounds, &centroids))
        };
        Ok(Self { tris, root })
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn face_of(&self, tri: usize) -> Option<usize> {
        self.tris.get(tri).map(|t| t.face)
    }

    /// 返回最近三角形索引、最近点与距离平方（与 Blender BVH 最近三角形语义一致）。
    pub fn nearest(&self, vertices: &[Vec3], p: Vec3) -> Option<(usize, Vec3, f32)> {
        let mut best: Option<(usize, Vec3, f32)> = None;
        if let Some(root) = &self.root {
            self.query(root, vertices, p, &mut best);
        }
        best
    }

    fn query(
        &self,
        node: &Node,
        vertices: &[Vec3],
        p: Vec3,
        best: &mut Option<(usize, Vec3, f32)>,
    ) {
        if let Some((_, _, bd)) = *best {
            if dist2_box(p, node.lo, node.hi) > bd {
                return;
            }
        }
        match &node.kind {
            Kind::Leaf(ids) => {
                for &ti in ids {
                    let tri = &self.tris[ti].verts;
                    let co = Vec3::from_array(super::poly_interp::closest_on_tri_to_point(
                        p.to_array(),
                        vertices[tri[0] as usize].to_array(),
                        vertices[tri[1] as usize].to_array(),
                        vertices[tri[2] as usize].to_array(),
                    ));
                    let d = (co - p).length_squared();
                    let better = match *best {
                        None => true,
                        Some((bi, _, bd)) => d < bd || (d == bd && ti < bi),
                    };
                    if better {
                        *best = Some((ti, co, d));
                    }
                }
            }
            Kind::Branch(a, b) => {
                let da = dist2_box(p, a.lo, a.hi);
                let db = dist2_box(p, b.lo, b.hi);
                if da <= db {
                    self.query(a, vertices, p, best);
                    self.query(b, vertices, p, best);
                } else {
                    self.query(b, vertices, p, best);
                    self.query(a, vertices, p, best);
                }
            }
        }
    }
}
