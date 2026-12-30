//! Read-only hypotheses on edges replayed at each face's two length extrema.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
struct Sample {
    pose: usize,
    ratio: f32,
}
fn severity(r: f32) -> f32 {
    r.max(1. / r.max(1e-6))
}

#[derive(Debug)]
struct Finding {
    edge: [usize; 2],
    joint: usize,
    sample: Sample,
    evidence: String,
}
#[derive(Default)]
struct Group {
    count: usize,
    top: Option<Finding>,
}
impl Group {
    fn add(&mut self, f: Finding) {
        self.count += 1;
        if self
            .top
            .as_ref()
            .is_none_or(|t| severity(f.sample.ratio) > severity(t.sample.ratio))
        {
            self.top = Some(f);
        }
    }
}
fn weight(m: &Mesh, i: usize, j: usize) -> f32 {
    m.row(i)
        .filter(|&(k, _)| k == j)
        .fold(0., |sum, (_, w)| sum + w)
}
// Prefer a nearly straight continuation. Account for unequal edge lengths.
fn residual(m: &Mesh, adjacent: &[usize], x: usize, y: usize, j: usize) -> Option<(usize, f32)> {
    let p = m.v[x].p;
    let a = m.v[y].p - p;
    let (z, cos) = adjacent
        .iter()
        .copied()
        .map(|z| (z, a.normalize().dot((m.v[z].p - p).normalize())))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    if cos > -0.94 {
        return None;
    }
    let l = a.length();
    let r = m.v[z].p.distance(p);
    if l.max(r) > 4. * l.min(r) {
        return None;
    }
    let expected = (weight(m, y, j) * r + weight(m, z, j) * l) / (l + r);
    Some((z, (weight(m, x, j) - expected).abs()))
}
fn distance(p: Vec3, [a, b]: [Vec3; 2]) -> f32 {
    let v = b - a;
    p.distance(a + v * ((p - a).dot(v) / v.length_squared().max(1e-12)).clamp(0., 1.))
}
fn related(parents: &[Option<usize>], a: usize, b: usize) -> bool {
    let ancestors = |x: usize| [Some(x), parents[x], parents[x].and_then(|p| parents[p])];
    ancestors(a)
        .into_iter()
        .flatten()
        .any(|i| ancestors(b).contains(&Some(i)))
}
struct Context<'a> {
    m: &'a Mesh,
    neighbors: Vec<Vec<usize>>,
    segments: Vec<[Vec3; 2]>,
    parents: &'a [Option<usize>],
}
impl Context<'_> {
    // Only report an isolated, remote influence if removing it substantially
    // reduces distortion on this edge at the very same pose.
    fn leak(
        &self,
        x: usize,
        y: usize,
        j: usize,
        pal: &JointsUniform,
        original: f32,
    ) -> Option<f32> {
        let m = self.m;
        let ring = &self.neighbors[x];
        if ring.len() < 3 || ring.iter().any(|&v| weight(m, v, j) > 0.02) {
            return None;
        }
        let (local, w) = m.row(y).max_by(|a, b| a.1.total_cmp(&b.1))?;
        if w < 0.4 || related(self.parents, local, j) || !m.row(x).any(|(k, w)| k != j && w > 0.01)
        {
            return None;
        }
        let p = m.v[x].p;
        let q = m.v[y].p;
        if distance(p, self.segments[j]) < 3. * distance(p, self.segments[local]).max(p.distance(q))
        {
            return None;
        }
        let test = pal.position(p, m.row(x).filter(|&(k, _)| k != j));
        let ratio = test.distance(pal.position(q, m.row(y))) / p.distance(q);
        (severity(ratio) - 1. <= (severity(original) - 1.) * 0.5).then_some(ratio)
    }
    fn classify(
        &self,
        edge: [usize; 2],
        sample: Sample,
        pal: &JointsUniform,
        base: usize,
        groups: &mut [Group; 3],
    ) {
        let m = self.m;
        let [a, b] = edge;
        if m.row(a).next().is_none() || m.row(b).next().is_none() {
            return;
        }
        let mut jump = None;
        let mut decay = None;
        let mut leak = None;
        for (x, y) in [(a, b), (b, a)] {
            for (j, _) in m.row(x) {
                let delta = weight(m, x, j) - weight(m, y, j);
                if delta >= 0.25 && jump.is_none_or(|(_, d)| delta > d) {
                    jump = Some((j, delta));
                }
                if delta >= 0.1
                    && let Some(r) = self.leak(x, y, j, pal, sample.ratio)
                    && leak.is_none_or(|(_, _, old)| severity(r) < severity(old))
                {
                    leak = Some((j, x, r));
                }
            }
            for (j, _) in m.row(x).chain(m.row(y)) {
                if let Some((z, d)) = residual(m, &self.neighbors[x], x, y, j)
                    && d >= 0.15
                    && decay.is_none_or(|(_, _, _, old)| d > old)
                {
                    decay = Some((j, x, z, d));
                }
            }
        }
        let finding = |joint, evidence| Finding {
            edge,
            joint,
            sample,
            evidence,
        };
        if let Some((j, d)) = jump {
            groups[0].add(finding(j, format!("相差 {:.2} 个百分点", 100. * d)));
        }
        if let Some((j, x, z, d)) = decay {
            groups[1].add(finding(
                j,
                format!(
                    "沿 {}–{}–{}，中点权重偏离线性插值 {:.1} 个百分点",
                    a + b - x - base,
                    x - base,
                    z - base,
                    d * 100.
                ),
            ));
        }
        if let Some((j, x, r)) = leak {
            groups[2].add(finding(
                j,
                format!("顶点 {} 孤立远骨影响，试除后边长为原长 {:.2}×", x - base, r),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn probe(values: [f32; 4], parent: Option<usize>, shift: f32, preserve: bool) -> [usize; 3] {
        let mut m = Mesh {
            v: vec![],
            w: vec![],
            tri: vec![],
            parts: vec![],
            skipped: 0,
        };
        for (p, w) in [Vec3::ZERO, Vec3::X, -2. * Vec3::X, Vec3::Y]
            .into_iter()
            .zip(values)
        {
            m.v.push(Point {
                p,
                start: m.w.len() as u32,
            });
            for (j, v) in [1. - w, w].into_iter().enumerate() {
                if v > 0. {
                    m.w.push([j as u32, v.to_bits()]);
                }
            }
        }
        m.v.push(Point {
            p: Vec3::ZERO,
            start: m.w.len() as u32,
        });
        let ctx = Context {
            m: &m,
            neighbors: vec![vec![1, 2, 3], vec![0, 3], vec![0, 3], vec![0, 1, 2]],
            segments: vec![[Vec3::ZERO, Vec3::X], [Vec3::Y * 10., Vec3::Y * 11.]],
            parents: &[None, parent],
        };
        let pal = JointsUniform::palette(
            &[
                glam::Mat4::IDENTITY,
                glam::Mat4::from_translation(Vec3::X * shift),
            ],
            preserve,
        );
        let moved = |i: usize| pal.position(m.v[i].p, m.row(i));
        let ratio = moved(0).distance(moved(1));
        assert!(severity(ratio) >= 2.);
        let mut groups: [Group; 3] = Default::default();
        ctx.classify([0, 1], Sample { pose: 0, ratio }, &pal, 0, &mut groups);
        groups.map(|g| g.count)
    }
    #[test]
    fn smooth_uneven_spacing() {
        assert_eq!(probe([0.4, 0.6, 0., 0.4], None, 10., true), [0, 0, 0]);
        assert_eq!(probe([0.6, 0.9, 0., 0.6], None, 10., true), [1, 0, 0]);
    }
    #[test]
    fn isolated_influence_requires_unrelated_joint_and_improvement() {
        for preserve in [false, true] {
            assert_eq!(probe([0.3, 0., 0., 0.], None, -10., preserve), [1, 1, 1]);
            assert_eq!(probe([0.3, 0., 0., 0.], Some(0), -10., preserve), [1, 1, 0]);
            assert_eq!(probe([0.3, 0., 0., 0.1], None, -10., preserve), [1, 1, 0]);
            assert_eq!(probe([0.11, 0.02, 0., 0.], None, 34., preserve), [0, 0, 0]);
        }
    }
}

pub(super) fn append(
    report: &mut Report,
    m: &Mesh,
    b: &RigBind,
    c: &poses::Cases,
    peaks: &[Peak],
    palettes: &[JointsUniform],
) {
    let mut neighbors = vec![Vec::new(); m.v.len()];
    for &t in &m.tri {
        for v in t {
            neighbors[v as usize].extend(t.into_iter().filter(|&x| x != v).map(|x| x as usize));
        }
    }
    for n in &mut neighbors {
        n.sort_unstable();
        n.dedup();
    }
    let ctx = Context {
        m,
        neighbors,
        parents: &b.parent_index,
        segments: (0..b.bone_count())
            .map(|i| [b.bone_head(i), b.bone_tail(i)])
            .collect(),
    };
    let mut totals = [0; 3];
    let mut checked = 0;
    let header = report.lines.len();
    for (part, (name, range, base)) in m.parts.iter().enumerate() {
        let mut edges = BTreeMap::<[usize; 2], Sample>::new();
        for i in range.clone() {
            let t = m.tri[i].map(|x| x as usize);
            for k in 0..2 {
                if peaks[i].value[k] < LIMIT[k] {
                    continue;
                }
                let pose = peaks[i].pose[k] as usize;
                let moved = t.map(|x| palettes[pose].position(m.v[x].p, m.row(x)));
                for u in 0..3 {
                    let v = (u + 1) % 3;
                    let (x, y) = (t[u], t[v]);
                    let ratio = moved[u].distance(moved[v]) / m.v[x].p.distance(m.v[y].p);
                    if ratio < LIMIT[0] && ratio > 1. / LIMIT[1] {
                        continue;
                    }
                    let s = edges
                        .entry([x.min(y), x.max(y)])
                        .or_insert(Sample { pose, ratio });
                    if severity(ratio) > severity(s.ratio) {
                        *s = Sample { pose, ratio };
                    }
                }
            }
        }
        let mut groups: [Group; 3] = Default::default();
        for (edge, s) in edges {
            if edge.iter().any(|&x| m.row(x).next().is_none()) {
                continue;
            }
            checked += 1;
            ctx.classify(edge, s, &palettes[s.pose], *base, &mut groups);
        }
        for (k, g) in groups.into_iter().enumerate() {
            totals[k] += g.count;
            let Some(f) = g.top else {
                continue;
            };
            let kind = ["权重突变", "衰减不连续", "骨骼串扰"][k];
            let [a, z] = f.edge;
            let j = f.joint;
            let (action, p) = &c.list[f.sample.pose];
            report.lines.push(format!("{name} · 检测网格 #{part}\n疑似{kind} · {} 条边\n{action} · 边 {}–{}\n静止 {:.2} mm · 动作后为原长 {:.2}×\n{} {:.2}% → {:.2}%\n{}",g.count,a-base,z-base,m.v[a].p.distance(m.v[z].p)*1000.,f.sample.ratio,b.names[j],weight(m,a,j)*100.,weight(m,z,j)*100.,f.evidence));
            report.poses.push(p.clone());
        }
    }
    report.lines.insert(header,format!("峰值姿态复核 {checked} 条异常边\n疑似突变 {} · 衰减不连续 {} · 串扰 {}\n突变 ≥ 25 个百分点，衰减偏差 ≥ 15 个百分点。\n串扰仅筛查孤立远骨。各类可重叠，每组展示最严重的一条边。",totals[0],totals[1],totals[2]));
}
