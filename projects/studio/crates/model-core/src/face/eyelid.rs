//! Ordered eyelid seams on the welded shell, in SHA space.
use super::*;
use crate::{
    face::{PartKind, morph::MorphRuntime},
    loader::{LoadedCharacter, Vertex},
};
use crate::{face_bones::ShellMesh, face_shell::boundary_loops};
pub fn kind(name: &str) -> Option<(&str, f32)> {
    let (stem, sign) = if let Some(k) = name.strip_suffix("Left") {
        (k, 1.)
    } else {
        (name.strip_suffix("Right")?, -1.)
    };
    matches!(
        stem,
        "eyeBlink" | "eyeLookDown" | "eyeSquint" | "cheekSquint"
    )
    .then_some((stem, sign))
}
impl Solution {
    pub fn valid(&self) -> bool {
        self.penetration == 0
            && self.delta.iter().all(|v| v.is_finite())
            && if self.partial {
                self.gaps[1] > 0.001
            } else {
                self.gaps.iter().all(|&v| v < 0.001)
            }
    }
}
impl Rim {
    pub fn ratio(stem: &str) -> i32 {
        match stem {
            "eyeBlink" => 80,
            "eyeLookDown" => 95,
            _ => 20,
        }
    }
    pub fn affected(&self, p: &Project, i: usize) -> bool {
        let width = p.positions[self.anchors[0]].distance(p.positions[self.anchors[1]]);
        self.arcs(&p.positions).is_ok_and(|a| {
            p.original.shapes[i]
                .deltas
                .iter()
                .filter(|v| v.delta[2] > width * 0.005 && a[1].contains(&(v.vertex as usize)))
                .take(2)
                .count()
                == 2
        })
    }
    pub fn calibrate(&self, p: &Project, i: usize, ratio: i32, bend: &[f32]) -> Result<Solution> {
        let (stem, _) =
            kind(&p.merged.shapes[i].name).ok_or_else(|| anyhow::anyhow!("非眼睑动作"))?;
        ensure!(
            self.anchors.iter().all(|id| self.ids.contains(id))
                && (3..=21).contains(&bend.len())
                && (5..=95).contains(&ratio)
                && bend.iter().all(|v| v.abs() <= 0.301),
            "眼睑参数与网格不匹配"
        );
        let raw = p.raw(i);
        let mut sol = self.solve(p, &raw, bend.len(), ratio as f32 / 100., bend)?;
        if stem == "eyeBlink" {
            if sol.valid() {
                rotation::refine(self, p, &mut sol);
            }
            return Ok(sol);
        }
        // Infer local travel from the two raw rims, not from an expression-wide percentage.
        let pos = &p.positions;
        let width = sol.width;
        let arcs = self.arcs(pos)?;
        let mut travel = vec![0.; sol.pairs.len()];
        for (j, &[a, b]) in sol.pairs.iter().enumerate().skip(1).take(bend.len()) {
            let gap = pos[a].z - pos[b].z;
            travel[j] = ((raw[b].z - raw[a].z) / gap.max(width * 0.025)).clamp(0., 1.);
        }
        let measured = travel.clone();
        let n = travel.len() - 1;
        for j in 1..n {
            travel[j] = (0.5 * measured[j]
                + 0.25 * (measured[j.saturating_sub(1).max(1)] + measured[(j + 1).min(n - 1)]))
            .min(0.97);
        }
        // A matched pair moves towards one shared line. Preserve the source muscle field
        // by diffusing only the correction, over a bounded topological neighbourhood.
        let mut depth = vec![usize::MAX; pos.len()];
        let mut band = self.ids.clone();
        for &v in &band {
            depth[v] = 0;
        }
        let mut start = 0;
        for k in 1..=7 {
            let end = band.len();
            for t in start..end {
                for &v in &p.edges[band[t]] {
                    if depth[v] == usize::MAX {
                        depth[v] = k;
                        band.push(v);
                    }
                }
            }
            start = end;
        }
        let mut rates = vec![0.; pos.len()];
        for (side, arc) in arcs.iter().enumerate() {
            for (j, pair) in sol.pairs.windows(2).enumerate() {
                let a = arc.iter().position(|&v| v == pair[0][side]).unwrap();
                let b = arc.iter().position(|&v| v == pair[1][side]).unwrap();
                let len = |x: usize| {
                    arc[a..=x]
                        .windows(2)
                        .map(|w| pos[w[0]].distance(pos[w[1]]))
                        .sum::<f32>()
                };
                let total = len(b).max(1e-9);
                for t in a..=b {
                    let f = len(t) / total;
                    rates[arc[t]] = travel[j] + (travel[j + 1] - travel[j]) * f;
                }
            }
        }
        let (_, mut constrain) =
            contact::contact_guard(p, &arcs, &band, &depth, width, &mut vec![1.; pos.len()]);
        let mut frames = vec![];
        sol.penetration = 0;
        sol.gaps = [0.; 3];
        for step in 1..=4 {
            let w = step as f32 * 0.25;
            let mut shift = vec![Vec3::ZERO; pos.len()];
            for &v in &self.ids {
                let mut q = pos[v] + sol.delta[v] * (w * rates[v]);
                q.y = q.y.min(self.front(q) - width * 0.005);
                shift[v] = q - pos[v] - raw[v] * w;
            }
            for _ in 0..24 {
                for &v in &band {
                    if depth[v] == 0 {
                        continue;
                    }
                    let row = &p.edges[v];
                    shift[v] =
                        row.iter().map(|&id| shift[id]).sum::<Vec3>() * (0.96 / row.len() as f32);
                }
            }
            let mut frame: Vec<_> = raw.iter().map(|v| *v * w).collect();
            for &v in &band {
                frame[v] += shift[v];
                if depth[v] <= 3 {
                    let q = pos[v] + frame[v];
                    frame[v].y -= (q.y - self.front(q) + width * 0.002).max(0.);
                }
            }
            constrain(&mut frame);
            for (j, &[a, b]) in sol.pairs.iter().enumerate().skip(1).take(n - 1) {
                let gap = (pos[a] + frame[a]).z - (pos[b] + frame[b]).z;
                ensure!(gap > 0., "半闭眼睑交叉");
                if step == 4 {
                    let zone = j * 3 / (n + 1);
                    sol.gaps[zone] = sol.gaps[zone].max(gap / width);
                }
            }
            for arc in &arcs {
                for edge in arc.windows(2) {
                    let [a, b] = [edge[0], edge[1]].map(|v| pos[v] + frame[v]);
                    for k in 0..=4 {
                        let q = a.lerp(b, k as f32 * 0.25);
                        if q.y > self.front(q) + width * 0.0001 {
                            sol.penetration += 1;
                        }
                    }
                }
            }
            frames.push(frame);
        }
        sol.delta = frames.pop().unwrap();
        sol.stages.clear();
        sol.partial = true;
        for &v in &band {
            for (k, frame) in frames.iter().enumerate() {
                let d = frame[v] - sol.delta[v] * ((k + 1) as f32 * 0.25);
                if d.length_squared() > 1e-16 {
                    sol.stages.entry(v).or_default()[k] = d.to_array();
                }
            }
        }
        Ok(sol)
    }
}
pub struct Lashes {
    pub start: usize,
    pub rest: Vec<Vertex>,
    anchors: Vec<Option<Attachment>>,
}
#[derive(Clone)]
struct Attachment {
    links: Vec<(usize, f32)>,
    hinge: rotation::Hinge,
    center: Vec3,
    closing: [usize; 2],
    upper: bool,
    width: f32,
}
// Weld UV splits for classification only. A lash card must never switch lids at its tips.
fn lash_groups(rest: &[Vertex], indices: &[u32], start: usize) -> Vec<Vec<usize>> {
    let mut edges = vec![Vec::new(); rest.len()];
    let mut welded = std::collections::HashMap::new();
    for (i, v) in rest.iter().enumerate() {
        let j = *welded.entry(v.position.map(f32::to_bits)).or_insert(i);
        edges[i].push(j);
        edges[j].push(i);
    }
    for tri in indices.chunks_exact(3) {
        for k in 0..3 {
            let i = tri[k] as usize - start;
            let j = tri[(k + 1) % 3] as usize - start;
            edges[i].push(j);
            edges[j].push(i);
        }
    }
    let mut seen = vec![false; rest.len()];
    let mut groups = Vec::new();
    for i in 0..rest.len() {
        if seen[i] {
            continue;
        }
        let mut group = vec![];
        let mut stack = vec![i];
        while let Some(j) = stack.pop() {
            if std::mem::replace(&mut seen[j], true) {
                continue;
            }
            group.push(j);
            stack.extend(edges[j].iter().copied());
        }
        groups.push(group);
    }
    groups
}
impl Lashes {
    pub fn bind(l: &LoadedCharacter, p: &Project) -> Vec<Self> {
        let mut result = vec![];
        let Some(shell) = crate::loader::welded_head_shell(l) else {
            return result;
        };
        let mut candidates = Vec::new();
        for b in &l.lid_bands {
            let Some(rim) = Rim::find(&shell.mesh, &b.arc, vec![]) else {
                continue;
            };
            let width = b.inner.distance(b.outer);
            if width > 1e-6
                && let Ok(arcs) = rim.arcs(&p.positions)
            {
                for (side, arc) in arcs.into_iter().enumerate() {
                    candidates.push((
                        arc,
                        width,
                        rotation::Hinge {
                            center: b.eye_center,
                            axis: (b.outer - b.inner).normalize_or_zero(),
                        },
                        [rim.anchors[2], rim.anchors[3]],
                        side == 0,
                    ));
                }
            }
        }
        for part in &l.parts {
            if !l.classifications.iter().any(|c| {
                c.kind == PartKind::Lash && c.node == part.node && c.primitive == part.primitive
            }) {
                continue;
            }
            let rest =
                l.vertices[part.vertex_start..part.vertex_start + part.vertex_count].to_vec();
            let mut anchors = vec![None; rest.len()];
            let point = |k: usize| {
                let [x, z, ny] = rest[k].position;
                Vec3::new(x, -ny, z)
            };
            let indices = &l.indices[part.index_start..part.index_start + part.index_count];
            for group in lash_groups(&rest, indices, part.vertex_start) {
                let Some((score, arc, width, hinge, closing, upper)) = candidates
                    .iter()
                    .map(|(arc, width, hinge, closing, upper)| {
                        let cost = group
                            .iter()
                            .map(|&k| {
                                arc.iter()
                                    .map(|&i| point(k).distance_squared(p.positions[i]))
                                    .fold(f32::INFINITY, f32::min)
                            })
                            .sum::<f32>()
                            / group.len() as f32;
                        (cost, arc, *width, *hinge, *closing, *upper)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                else {
                    continue;
                };
                if score > (0.55 * width).powi(2) {
                    continue;
                }
                // Continuous displacement across the strip. Extend the corner motion out to the wing.
                let lo = p.positions[arc[0]]
                    .x
                    .min(p.positions[*arc.last().unwrap()].x);
                let hi = p.positions[arc[0]]
                    .x
                    .max(p.positions[*arc.last().unwrap()].x);
                let center = group.iter().map(|&k| point(k).x).sum::<f32>() / group.len() as f32;
                let span = group
                    .iter()
                    .map(|&k| (point(k).x - center).abs())
                    .fold(0., f32::max);
                // Per-column strip centroid in the neutral pose. Extend the
                // last supported column rigidly out to the decorative wing.
                let mut columns = [(Vec3::ZERO, 0.0f32); 33];
                for (j, (pos, sum)) in columns.iter_mut().enumerate() {
                    let x = lo + (hi - lo) * j as f32 / 32.;
                    for &v in &group {
                        let q = point(v);
                        let delta = (q.x - x) / (width * 0.055);
                        let w = (-0.5 * delta * delta).exp();
                        *pos += w * q;
                        *sum += w;
                    }
                    if *sum > 1e-8 {
                        *pos /= *sum;
                    } else {
                        *pos = point(group[0]);
                    }
                }
                for k in group {
                    let x = if span < width * 0.12 {
                        center
                    } else {
                        point(k).x
                    }
                    .clamp(lo, hi);
                    let mut links = Vec::new();
                    let mut sum = 0.;
                    for &i in arc {
                        let w = (-0.5 * ((p.positions[i].x - x) / (width * 0.075)).powi(2)).exp();
                        if w > 1e-6 {
                            sum += w;
                            links.push((i, w));
                        }
                    }
                    for (_, w) in &mut links {
                        *w /= sum;
                    }
                    let col = ((x - lo) / (hi - lo).max(width * 1e-5) * 32.).clamp(0., 32.);
                    let j = (col as usize).min(31);
                    let center = columns[j].0.lerp(columns[j + 1].0, col - j as f32);
                    anchors[k] = Some(Attachment {
                        links,
                        hinge,
                        center,
                        closing,
                        upper,
                        width,
                    });
                }
            }
            result.push(Self {
                start: part.vertex_start,
                rest,
                anchors,
            });
        }
        result
    }
    pub fn shift(&self, k: usize, d: &[Vec3], p: &[Vec3], blink: bool) -> Vec3 {
        let Some(a) = &self.anchors[k] else {
            return Vec3::ZERO;
        };
        debug_assert_eq!(p.len(), d.len());
        let shift: Vec3 = a.links.iter().map(|&(i, w)| d[i] * w).sum();
        if !blink
            || !a.hinge.axis.is_normalized()
            || !a.hinge.center.is_finite()
            || shift == Vec3::ZERO
        {
            return shift;
        }
        let root: Vec3 = a.links.iter().map(|&(i, w)| p[i] * w).sum();
        let angle = a.hinge.angle(root, root + shift) * 0.9;
        let [x, z, ny] = self.rest[k].position;
        let arm = Vec3::new(x, -ny, z) - root;
        let turn = glam::Quat::from_axis_angle(a.hinge.axis, angle);
        let [u, l] = a.closing;
        let gap = p[u] - p[l];
        let closed = (gap.dot(d[l] - d[u]) / gap.length_squared().max(1e-12)).clamp(0., 1.);
        let mut moved = shift + (turn * arm - arm);
        let center = turn * (a.center - root);
        // Let the strip roll onto the seam. Correct only the vertical
        // offset, keeping the fan and the depth of its attachment intact.
        let target = if a.upper { 0.012 } else { -0.025 } * a.width;
        moved.z += (target - center.z) * closed * if a.upper { 0.82 } else { 0.66 };
        moved
    }
    pub fn extend(runtime: &mut MorphRuntime, p: &Project, parts: &[Self]) {
        if parts.is_empty() {
            return;
        }
        let mut add = std::collections::BTreeMap::<usize, Vec<[f32; 4]>>::new();
        for slot in 0..p.merged.shapes.len() {
            let d = p.edit(slot).delta;
            let blink = matches!(
                p.merged.shapes[slot].name.as_str(),
                "eyeBlinkLeft" | "eyeBlinkRight"
            );
            let stages = p.blink_stages.get(&slot);
            let mut mid = Vec::new();
            if let Some(rows) = stages {
                for j in 0..3 {
                    let t = (j + 1) as f32 * 0.25;
                    let mut f: Vec<_> = d.iter().map(|v| *v * t).collect();
                    for (&i, row) in rows {
                        f[i] += Vec3::from(row[j]);
                    }
                    mid.push((t, f));
                }
            }
            for part in parts {
                for k in 0..part.rest.len() {
                    let i = part.start + k;
                    if runtime.entries[runtime.offsets[i] as usize..runtime.offsets[i + 1] as usize]
                        .iter()
                        .any(|e| e[3] as usize % 64 == slot)
                    {
                        continue;
                    }
                    let mut push = |v: Vec3, id: usize| {
                        if v.length_squared() > 1e-16 {
                            add.entry(i).or_default().push([v.x, v.y, v.z, id as f32]);
                        }
                    };
                    let v = part.shift(k, &d, &p.positions, blink);
                    push(v, slot);
                    for (j, (t, f)) in mid.iter().enumerate() {
                        push(
                            part.shift(k, f, &p.positions, blink) - v * *t,
                            slot + 64 * (j + 1),
                        );
                    }
                }
            }
        }
        let old = std::mem::take(&mut runtime.entries);
        let mut prev = 0;
        for (i, end) in runtime.offsets.iter_mut().skip(1).enumerate() {
            let next = *end as usize;
            runtime.entries.extend_from_slice(&old[prev..next]);
            if let Some(row) = add.get(&i) {
                if next == prev {
                    runtime.touched_vertices += 1;
                }
                runtime.max_entries_per_vertex = runtime
                    .max_entries_per_vertex
                    .max((next - prev + row.len()) as u32);
                runtime.entries.extend_from_slice(row);
            }
            prev = next;
            *end = runtime.entries.len() as u32;
        }
    }
}
#[derive(Clone)]
pub struct Rim {
    pub ids: Vec<usize>,
    pub anchors: [usize; 4],
    pub eye: Vec<[Vec3; 3]>,
}
#[path = "lid_contact.rs"]
pub mod contact;
#[path = "blink_rotation.rs"]
mod rotation;
pub struct Solution {
    pub partial: bool,
    pub anchors: [usize; 4],
    pub stages: contact::Stages,
    pub delta: Vec<Vec3>,
    pub pairs: Vec<[usize; 2]>,
    pub targets: Vec<Vec3>,
    pub gaps: [f32; 3],
    pub penetration: usize,
    pub width: f32,
}
impl Rim {
    pub fn find(shell: &ShellMesh, arc: &[Vec3], eye: Vec<[Vec3; 3]>) -> Option<Self> {
        let p = &shell.positions;
        let ring = boundary_loops(shell).into_iter().find(|r| {
            arc.len() >= 3 && arc.iter().all(|a| r.iter().any(|&i| p[i as usize] == *a))
        })?;
        let ids: Vec<_> = ring.into_iter().map(|i| i as usize).collect();
        let extreme = |f: fn(Vec3) -> f32| {
            *ids.iter()
                .max_by(|&&a, &&b| f(p[a]).total_cmp(&f(p[b])))
                .unwrap()
        };
        let anchors = [
            extreme(|a| -a.x.abs()),
            extreme(|a| a.x.abs()),
            extreme(|a| a.z),
            extreme(|a| -a.z),
        ];
        Some(Self { ids, anchors, eye })
    }
    pub fn arcs(&self, p: &[Vec3]) -> Result<[Vec<usize>; 2]> {
        let [inner, outer, u, l] = self.anchors;
        ensure!(
            p[inner].x.abs() < p[outer].x.abs() && p[u].z > p[l].z,
            "请按内、外、上、下顺序标点"
        );
        let mut ids = self.ids.clone();
        let start = ids.iter().position(|&i| i == inner).unwrap();
        ids.rotate_left(start);
        let k = ids.iter().position(|&i| i == outer).unwrap();
        ids.push(inner);
        let mut a = ids[..=k].to_vec();
        let mut b = ids[k..].to_vec();
        b.reverse();
        if !a.contains(&u) {
            std::mem::swap(&mut a, &mut b);
        }
        ensure!(
            a.len() >= 4
                && b.len() >= 4
                && a[1..a.len() - 1].contains(&u)
                && b[1..b.len() - 1].contains(&l),
            "上下标记须分居两条睑缘"
        );
        Ok([a, b])
    }
    // Intersect the actual eyeball triangles along the front axis.
    fn front(&self, q: Vec3) -> f32 {
        let mut y = f32::INFINITY;
        for &[a, b, c] in &self.eye {
            let v = b - a;
            let w = c - a;
            let d = q - a;
            let det = v.x * w.z - v.z * w.x;
            if det.abs() < 1e-12 {
                continue;
            }
            let s = (d.x * w.z - d.z * w.x) / det;
            let t = (d.z * v.x - d.x * v.z) / det;
            if s >= 0. && t >= 0. && s + t <= 1. {
                y = y.min(a.y + s * v.y + t * w.y);
            }
        }
        y
    }
    pub fn solve(
        &self,
        project: &Project,
        initial: &[Vec3],
        count: usize,
        ratio: f32,
        bend: &[f32],
    ) -> Result<Solution> {
        let p = &project.positions;
        let arcs = self.arcs(p)?;
        let [inner, outer, u, l] = self.anchors;
        let width = p[inner].distance(p[outer]);
        ensure!(
            width > 1e-6
                && count % 2 == 1
                && count >= 3
                && bend.len() == count
                && !self.eye.is_empty(),
            "缺少眼球或标记数据"
        );
        let half = count.div_ceil(2);
        let mut knots = [vec![], vec![]];
        let mut lengths = [vec![], vec![]];
        for side in 0..2 {
            let arc = &arcs[side];
            let m = arc.iter().position(|&i| i == [u, l][side]).unwrap();
            let end = arc.len() - 1;
            ensure!(
                m >= half && end - m >= half,
                "该段顶点不足，请减少配对或调整中点"
            );
            let len = &mut lengths[side];
            len.push(0.);
            for w in arc.windows(2) {
                len.push(len.last().unwrap() + p[w[0]].distance(p[w[1]]));
            }
            for (a, b) in [(0, m), (m, end)] {
                let mut last = a;
                knots[side].push(a);
                for j in 1..half {
                    let goal = len[a] + (len[b] - len[a]) * j as f32 / half as f32;
                    last = (last + 1..=b - (half - j))
                        .min_by(|&i, &k| (len[i] - goal).abs().total_cmp(&(len[k] - goal).abs()))
                        .unwrap();
                    knots[side].push(last);
                }
            }
            knots[side].push(end);
        }
        let mut pairs = vec![];
        let mut targets = vec![];
        for j in 0..count + 2 {
            let pair = [arcs[0][knots[0][j]], arcs[1][knots[1][j]]];
            let [a, b] = pair.map(|i| p[i]);
            let mut q = a;
            if j > 0 && j <= count {
                ensure!(a.z > b.z, "配对交叉，请重标眼角");
                q = a.lerp(b, (ratio + bend[j - 1]).clamp(0.05, 0.98));
                q.y = q.y.min(self.front(q) - width * 0.006);
            }
            pairs.push(pair);
            targets.push(q);
        }
        ensure!(
            targets.windows(2).all(|w| w[1].x.abs() > w[0].x.abs()),
            "闭合线发生回折，请减少配对或重标"
        );
        for j in 1..pairs.len() - 2 {
            let [a, b] = pairs[j].map(|i| p[i]);
            let [c, d] = pairs[j + 1].map(|i| p[i]);
            let cross =
                |a: Vec3, b: Vec3, c: Vec3| (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x);
            ensure!(
                cross(a, b, c) * cross(a, b, d) >= 0. || cross(c, d, a) * cross(c, d, b) >= 0.,
                "配对线交叉，请重新标记"
            );
        }
        // Both polylines use exactly the same breakpoints even with unequal edge counts.
        let mut fixed = vec![false; p.len()];
        let mut correction = vec![Vec3::ZERO; p.len()];
        let mut gaps = [0f32; 3];
        for side in 0..2 {
            let len = &lengths[side];
            for (j, w) in knots[side].windows(2).enumerate() {
                let (a, b) = (w[0], w[1]);
                for k in a..=b {
                    let i = arcs[side][k];
                    let t = (len[k] - len[a]) / (len[b] - len[a]).max(1e-9);
                    let q = targets[j].lerp(targets[j + 1], t);
                    fixed[i] = true;
                    correction[i] = q - p[i];
                }
            }
        }
        // Extend the motion into a local topological band. Hold the exterior fixed.
        let mut depth = vec![usize::MAX; p.len()];
        let mut band = self.ids.clone();
        for &i in &band {
            depth[i] = 0;
        }
        let mut start = 0;
        for d in 1..=24 {
            let end = band.len();
            for k in start..end {
                for &i in &project.edges[band[k]] {
                    if depth[i] == usize::MAX && p[i].x * p[inner].x > 0. {
                        depth[i] = d;
                        band.push(i);
                    }
                }
            }
            start = end;
        }
        // Replace the old blink in a physical neighbourhood, independent of tessellation.
        let mut falloff = vec![0.; p.len()];
        for &i in &band {
            let dist = self
                .ids
                .iter()
                .map(|&j| p[i].distance(p[j]))
                .fold(f32::INFINITY, f32::min)
                / width;
            let t = ((0.9 - dist) / 0.38)
                .clamp(0., 1.)
                .min(((24 - depth[i]) as f32 / 5.).min(1.));
            falloff[i] = t * t * (3. - 2. * t);
            if !fixed[i] {
                correction[i] = initial[i] * (1. - falloff[i]);
            }
        }
        band.retain(|&i| falloff[i] > 0.);
        for _ in 0..96 {
            for &i in &band {
                if fixed[i] {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                let mut total = 0.;
                for &n in &project.edges[i] {
                    let w = 1. / p[i].distance(p[n]).max(width * 0.005);
                    sum += if depth[n] == usize::MAX {
                        initial[n] * w
                    } else {
                        correction[n] * w
                    };
                    total += w;
                }
                let screened = sum / total.max(1e-6) * 0.989;
                correction[i] = initial[i].lerp(screened, falloff[i]);
            }
        }
        let mut delta = initial.to_vec();
        for &i in &band {
            delta[i] = correction[i];
            if !fixed[i] && depth[i] <= 6 {
                let q = p[i] + delta[i];
                delta[i].y -= (q.y - self.front(q) + width * 0.002).max(0.);
            }
        }
        // Relax sharp folds on the inner rows while pinning the contact polyline.
        for _ in 0..8 {
            let prev = delta.clone();
            for &i in &band {
                if fixed[i] || depth[i] > 4 {
                    continue;
                }
                let row = &project.edges[i];
                let avg = row.iter().map(|&j| p[j] + prev[j]).sum::<Vec3>() / row.len() as f32;
                let influence =
                    (prev[i].length() / (width * 0.08)).min(1.) * (5 - depth[i]) as f32 * 0.105;
                let mut q = (p[i] + prev[i]).lerp(avg, influence);
                q.y = q.y.min(self.front(q) - width * 0.002);
                delta[i] = q - p[i];
            }
        }
        let stages = contact::stages(
            project, &arcs, &band, &depth, &pairs, &targets, &mut delta, width,
        );
        let mut penetration = 0;
        for side in 0..2 {
            let pos = |i: usize| p[i] + delta[i];
            for (j, w) in knots[side].windows(2).enumerate() {
                let other = &arcs[1 - side][knots[1 - side][j]..=knots[1 - side][j + 1]];
                for edge in arcs[side][w[0]..=w[1]].windows(2) {
                    for k in 0..=4 {
                        let q = pos(edge[0]).lerp(pos(edge[1]), k as f32 / 4.);
                        let gap = other
                            .windows(2)
                            .map(|v| {
                                let a = pos(v[0]);
                                let d = pos(v[1]) - a;
                                q.distance(
                                    a + d
                                        * ((q - a).dot(d) / d.length_squared().max(1e-15))
                                            .clamp(0., 1.),
                                )
                            })
                            .fold(f32::INFINITY, f32::min);
                        let zone = j * 3 / (count + 1);
                        gaps[zone] = gaps[zone].max(gap / width);
                        if q.y > self.front(q) + width * 0.0001 {
                            penetration += 1;
                        }
                    }
                }
            }
        }
        ensure!(delta.iter().all(|v| v.is_finite()), "闭合数据异常");
        Ok(Solution {
            partial: false,
            anchors: self.anchors,
            stages,
            delta,
            pairs,
            targets,
            gaps,
            penetration,
            width,
        })
    }
}
