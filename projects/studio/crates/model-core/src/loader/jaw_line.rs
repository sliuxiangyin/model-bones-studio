//! Studio jawOpen only. All positions and distances are in SHA space (metres).
use super::{AnnotationPoint, PreviewGeometry, Vec3, draft_points};
use crate::face::morph_bake::{MorphDelta, VertexDelta};
use anyhow::{Result, ensure};
use std::{cmp::Reverse, collections::BinaryHeap, sync::Mutex};

#[path = "lip_arc.rs"]
mod lip_arc;

type Markers = ([Vec3; 4], Option<(usize, Vec3)>);
pub(super) type MarkerCache = Mutex<Option<Markers>>;
struct Line {
    start: usize,
    a: Vec3,
    seed: usize,
    end: Vec3,
    width: f32,
    neighbors: Vec<Vec<usize>>,
    distance: Vec<f32>,
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
impl Line {
    fn find(v: &[Vec3], faces: &[[u32; 3]], lm: &[Vec3]) -> Option<Self> {
        let width = lm[24].distance(lm[25]);
        if !width.is_finite() || width < 1e-6 {
            return None;
        }
        let nearest = |p: Vec3| {
            (0..v.len()).min_by(|&i, &j| {
                v[i].distance_squared(p)
                    .total_cmp(&v[j].distance_squared(p))
            })
        };
        let mut seed = nearest(lm[1])?;
        let start = if v[seed].distance(lm[1]) > 0.06 * width {
            seed = nearest(lm[0])?;
            0
        } else {
            1
        };
        let a = lm[start];
        if v[seed].distance(a) > 0.06 * width {
            return None;
        }
        let mut neighbors = vec![Vec::new(); v.len()];
        for f in faces {
            let [i, j, k] = f.map(|i| i as usize);
            if v.get(i)?.distance(a) >= width {
                continue;
            }
            for (x, y) in [(i, j), (j, k), (k, i)] {
                if x != y && !neighbors.get(x)?.contains(&y) {
                    neighbors[x].push(y);
                    neighbors.get_mut(y)?.push(x);
                }
            }
        }
        let mut distance = vec![f32::INFINITY; v.len()];
        distance[seed] = 0.;
        // Nonnegative finite distance bits sort in numeric order.
        let mut heap = BinaryHeap::from([Reverse((0u32, seed))]);
        while let Some(Reverse((bits, i))) = heap.pop() {
            let d = f32::from_bits(bits);
            if d > distance[i] || d > width * 0.92 {
                continue;
            }
            for &j in &neighbors[i] {
                let cost = d + v[i].distance(v[j]);
                if cost < distance[j] {
                    distance[j] = cost;
                    heap.push(Reverse((cost.to_bits(), j)));
                }
            }
        }
        let pick = |h: f32| {
            v.iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let q = (*p - lm[0]) / width;
                    (q.x.abs() < 0.065
                        && (q.z + h).abs() < 0.048
                        && q.y > 0.12
                        && q.y < 0.76
                        && distance[i] < width * 0.90)
                        .then_some((i, q.y + 2. * q.x.abs() + 1.5 * (q.z + h).abs()))
                })
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(i, _)| v[i])
        };
        pick(0.16)?;
        let mut end = pick(0.26)?;
        end.x = a.x;
        Some(Self {
            start,
            a,
            seed,
            end,
            width,
            neighbors,
            distance,
        })
    }
    fn solve(&self, v: &[Vec3], end: Vec3, d: &mut [Vec3]) -> Result<()> {
        let axis = end - self.a;
        let len = axis.length();
        ensure!(
            end.is_finite()
                && len > self.width * 0.05
                && len < self.width
                && axis.z < 0.
                && axis.y > 0.,
            "颈前点应位于下巴后下方，请调整或恢复自动"
        );
        let motion = d[self.seed];
        let mut side = Vec::new();
        for (i, &p) in v.iter().enumerate() {
            let r = p - self.a;
            let u = r / len;
            let s = self.distance[i] / len;
            if s >= 1.5 {
                continue;
            }
            let t = r.dot(axis) / (len * len);
            let f = t.clamp(0., 1.);
            let h = (r - axis * f).z / len;
            let mix = smooth(t / 0.33)
                * smooth((1.16 - p.x.abs() / len) / 0.63)
                * smooth((0.42 - h) / 0.32)
                * smooth((1.25 - t) / 0.23)
                * smooth((1.5 - s) / 0.35);
            d[i].y += mix * ((1. - f) * motion.y - d[i].y);
            d[i].z += mix * ((1. - f * f) * motion.z - d[i].z);
            let w = smooth((u.x.abs() - 0.07) / 0.26)
                * smooth((1.46 - s) / 0.52)
                * smooth((0.54 - u.z) / 0.23)
                * smooth((u.y + 0.16) / 0.32);
            if w > 0. && !self.neighbors[i].is_empty() {
                let weights: Vec<_> = self.neighbors[i]
                    .iter()
                    .map(|&j| (j, 1. / p.distance(v[j]).max(0.0002)))
                    .collect();
                let sum = weights.iter().map(|x| x.1).sum::<f32>();
                side.push((i, w, weights, sum));
            }
        }
        let mut next = vec![Vec3::ZERO; side.len()];
        for _ in 0..64 {
            for (dst, (i, w, adj, sum)) in next.iter_mut().zip(&side) {
                let mean = adj.iter().map(|&(j, x)| d[j] * x).sum::<Vec3>() / *sum;
                *dst = d[*i].lerp(mean, 0.48 * w);
            }
            for (value, (i, ..)) in next.iter().zip(&side) {
                d[*i] = *value;
            }
        }
        Ok(())
    }
}
impl PreviewGeometry {
    pub fn neck_marker(&self, rows: &[AnnotationPoint]) -> Option<(usize, Vec3)> {
        let lm = draft_points(rows).ok()?;
        let key = [lm[0], lm[1], lm[24], lm[25]];
        let mut cache = self.neck_cache.lock().ok()?;
        if let Some((prev, answer)) = *cache
            && prev == key
        {
            return answer;
        }
        let answer = Line::find(&self.positions, &self.triangles, &lm).map(|l| (l.start, l.end));
        *cache = Some((key, answer));
        answer
    }
    pub(super) fn apply_jaw_line(&self, lm: &[Vec3], jaw: &mut MorphDelta) -> Result<()> {
        let v = &self.positions;
        let Some(line) = Line::find(v, &self.triangles, lm) else {
            return Ok(());
        };
        let mut d = vec![Vec3::ZERO; v.len()];
        for row in &jaw.deltas {
            d[row.vertex as usize] = Vec3::from(row.delta);
        }
        line.solve(
            v,
            self.options.neck_anchor.map(Vec3::from).unwrap_or(line.end),
            &mut d,
        )?;
        lip_arc::apply(v, &self.triangles, lm, &mut d);
        let mut center = Vec3::ZERO;
        let mut mean = Vec3::ZERO;
        jaw.deltas.clear();
        jaw.max_displacement = 0.;
        for (i, delta) in d.into_iter().enumerate() {
            ensure!(delta.is_finite(), "颏下控制线位移无效");
            if delta == Vec3::ZERO {
                continue;
            }
            center += v[i];
            mean += delta;
            jaw.max_displacement = jaw.max_displacement.max(delta.length());
            jaw.deltas.push(VertexDelta {
                vertex: i as u32,
                delta: delta.to_array(),
            });
        }
        jaw.count = jaw.deltas.len();
        let count = jaw.count.max(1) as f32;
        jaw.centroid = (center / count).to_array();
        jaw.mean_delta = (mean / count).to_array();
        Ok(())
    }
}
