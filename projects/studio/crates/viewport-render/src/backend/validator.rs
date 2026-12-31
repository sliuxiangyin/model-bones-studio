//! Read-only skin stress tests. No binding or cache writes.
mod contact;
mod diagnosis;
mod gpu;
mod poses;
#[cfg(test)]
mod repair;
#[cfg(test)]
mod tests;
use super::{GpuRenderer, JointsUniform, RUNTIME_JOINT_CAPACITY};
use anyhow::{Result, ensure};
use glam::Vec3;
use model_core::pose::{PoseState, RigBind, compute_joint_matrices};
use std::sync::{Arc, Mutex};
#[derive(Default)]
struct State {
    epoch: u64,
    pending: bool,
    running: bool,
    changed: bool,
    report: Option<Report>,
    preview: Option<usize>,
}
#[derive(Clone, Default)]
pub(crate) struct Validator(Arc<Mutex<State>>);
impl Validator {
    pub(crate) fn clear(&self) {
        let mut s = self.0.lock().unwrap();
        *s = State {
            epoch: s.epoch + 1,
            changed: true,
            ..Default::default()
        };
    }
    pub(crate) fn changed(&self) -> bool {
        std::mem::take(&mut self.0.lock().unwrap().changed)
    }
    pub(crate) fn start(&self) {
        let mut s = self.0.lock().unwrap();
        if !s.running {
            s.pending = true;
            s.running = true;
            s.report = None;
            s.preview = None;
        }
    }
    pub(crate) fn select(&self, id: Option<usize>) {
        self.0.lock().unwrap().preview = id;
    }
    pub(crate) fn status(&self) -> (bool, Vec<String>, usize, Option<usize>) {
        let s = self.0.lock().unwrap();
        let r = s.report.as_ref();
        (
            s.running,
            r.map(|r| r.lines.clone()).unwrap_or_default(),
            r.map_or(0, |r| r.poses.len()),
            s.preview,
        )
    }
    pub(crate) fn preview(&self) -> Option<PoseState> {
        let s = self.0.lock().unwrap();
        s.report.as_ref()?.poses.get(s.preview?).cloned()
    }
    fn finish(&self, id: u64, result: Result<Report>) {
        let mut s = self.0.lock().unwrap();
        if s.epoch == id {
            s.running = false;
            s.changed = true;
            s.report = Some(result.unwrap_or_else(|e| Report {
                lines: vec![format!("检测失败 · {e}")],
                poses: vec![],
            }));
        }
    }
    pub(crate) fn process(&self, r: &GpuRenderer) {
        let id = {
            let mut s = self.0.lock().unwrap();
            if !std::mem::take(&mut s.pending) {
                return;
            }
            s.epoch
        };
        let mesh = match Mesh::snapshot(r) {
            Ok(m) => m,
            Err(e) => return self.finish(id, Err(e)),
        };
        let job = Job {
            garments: contact::Scan::new(r, &mesh),
            mesh,
            bind: RigBind::build(&r.skeleton),
            device: r.device.clone(),
            queue: r.queue.clone(),
        };
        let own = self.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("skin-validator".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run()))
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("求解中断")));
                own.finish(id, report);
            })
        {
            self.finish(id, Err(e.into()));
        }
    }
}
use std::ops::Range;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Point {
    p: Vec3,
    start: u32,
}
#[derive(Clone, Copy, Default, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Peak {
    value: [f32; 4],
    pose: [u32; 4],
}
struct Mesh {
    v: Vec<Point>,
    w: Vec<[u32; 2]>,
    tri: Vec<[u32; 3]>,
    parts: Vec<(String, Range<usize>, usize)>,
    skipped: usize,
}
impl Mesh {
    fn snapshot(r: &GpuRenderer) -> Result<Self> {
        let mut m = Self {
            v: vec![],
            w: vec![],
            tri: vec![],
            parts: vec![],
            skipped: 0,
        };
        let mut base = 0;
        for part in &r.parts {
            let first = m.v.len();
            let start = m.tri.len();
            let mut bound = false;
            for j in 0..part.vertex_count {
                let i = part.vertex_start + j;
                let (pos, slots) = r.full_skin.diagnostic[i];
                let (p, slots, full) = if part.is_body {
                    let s = r.body_slots[base + j];
                    (
                        r.body_mesh.positions[base + j],
                        s,
                        r.full_skin.row(base + j, s),
                    )
                } else {
                    (
                        model_core::face_bones::glb_point_to_sha(pos.into()),
                        slots,
                        r.full_skin
                            .rows
                            .get(&(r.body_slots.len() + i))
                            .map(Vec::as_slice),
                    )
                };
                ensure!(p.is_finite(), "顶点坐标无效");
                m.v.push(Point {
                    p,
                    start: u32::try_from(m.w.len())?,
                });
                let mut push = |joint: usize, weight: f32| -> Result<()> {
                    ensure!(weight.is_finite() && weight >= 0., "无效权重");
                    if weight > 0. {
                        ensure!(
                            joint < r.rig_bind.bone_count() && joint < RUNTIME_JOINT_CAPACITY,
                            "关节越界"
                        );
                        m.w.push([joint as u32, weight.to_bits()]);
                        bound = true;
                    }
                    Ok(())
                };
                if let Some(row) = full {
                    for &(k, w) in row {
                        push(k, w)?
                    }
                } else {
                    for (k, w) in slots.0.into_iter().zip(slots.1) {
                        push(k as usize, w)?
                    }
                }
            }
            if part.is_body {
                base += part.vertex_count;
            }
            if !bound {
                m.skipped += part.index_count / 3;
                continue;
            }
            for face in
                r.all_indices[part.index_start..part.index_start + part.index_count].chunks_exact(3)
            {
                ensure!(
                    face.iter().all(|&i| (part.vertex_start
                        ..part.vertex_start + part.vertex_count)
                        .contains(&(i as usize))),
                    "跨部件三角面"
                );
                let t = [face[0], face[1], face[2]]
                    .map(|i| (first + (i as usize - part.vertex_start)) as u32);
                let [a, b, c] = t.map(|i| m.v[i as usize].p);
                if (b - a).cross(c - a).length_squared() > 1e-20
                    && a.distance(b).min(a.distance(c)).min(b.distance(c)) > 1e-6
                {
                    m.tri.push(t)
                } else {
                    m.skipped += 1;
                }
            }
            m.parts.push((part.node.clone(), start..m.tri.len(), first));
        }
        ensure!(!m.tri.is_empty(), "没有可检测的已绑定三角面");
        m.v.push(Point {
            p: Vec3::ZERO,
            start: u32::try_from(m.w.len())?,
        });
        Ok(m)
    }
    fn row(&self, i: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.w[self.v[i].start as usize..self.v[i + 1].start as usize]
            .iter()
            .map(|&[k, w]| (k as usize, f32::from_bits(w)))
    }
    fn cpu(&self, palettes: &[JointsUniform]) -> Vec<Peak> {
        let mut peaks = vec![Peak::default(); self.tri.len()];
        let mut moved = vec![Vec3::ZERO; self.v.len() - 1];
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8);
        for (n, pal) in palettes.iter().enumerate() {
            parallel(&mut moved, workers, |i, v| {
                *v = pal.position(self.v[i].p, self.row(i))
            });
            parallel(&mut peaks, workers, |i, peak| {
                let ids = self.tri[i].map(|j| j as usize);
                let rest = ids.map(|j| self.v[j].p);
                let posed = ids.map(|j| moved[j]);
                let scores = scores(rest, posed);
                for (k, value) in scores.into_iter().enumerate() {
                    if value > peak.value[k] {
                        peak.value[k] = value;
                        peak.pose[k] = n as u32;
                    }
                }
            });
        }
        peaks
    }
}
fn parallel<T: Send>(data: &mut [T], workers: usize, f: impl Fn(usize, &mut T) + Sync) {
    let size = data.len().div_ceil(workers).max(4096);
    let f = &f;
    std::thread::scope(|s| {
        for (j, batch) in data.chunks_mut(size).enumerate() {
            s.spawn(move || {
                for (i, v) in batch.iter_mut().enumerate() {
                    f(j * size + i, v)
                }
            });
        }
    });
}
fn measures([a, b, c]: [Vec3; 3]) -> [f32; 4] {
    [
        a.distance(b),
        b.distance(c),
        c.distance(a),
        (b - a).cross(c - a).length(),
    ]
}
fn scores(rest: [Vec3; 3], posed: [Vec3; 3]) -> [f32; 4] {
    let a = measures(rest);
    let b = measures(posed);
    let [x, y, z, s] = std::array::from_fn(|i| b[i] / a[i]);
    [
        x.max(y).max(z),
        1. / x.min(y).min(z).max(1e-6),
        s,
        1. / s.max(1e-6),
    ]
}

pub(crate) struct Report {
    pub lines: Vec<String>,
    pub poses: Vec<PoseState>,
}
const LIMIT: [f32; 4] = [2., 2., 3., 3.];
fn summary(
    m: &Mesh,
    b: &RigBind,
    c: &poses::Cases,
    peaks: &[Peak],
    palettes: &[JointsUniform],
    backend: String,
) -> Report {
    let mut lines = vec![
        format!("{backend} · {} 姿态 · {} 面", c.list.len(), m.tri.len()),
        format!("跳过 {} 面 · 未覆盖 {} 姿态", m.skipped, c.missed.len()),
    ];
    if !c.missed.is_empty() {
        lines.push(c.missed.join("、"));
    }
    let mut hits = Vec::new();
    let poses = vec![];
    for (name, range, base) in &m.parts {
        for k in 0..4 {
            let mut count = 0;
            let mut top = None;
            let mut max = 0.;
            for i in range.clone() {
                let v = peaks[i].value[k];
                if v >= LIMIT[k] {
                    count += 1;
                    if v > max {
                        top = Some(i);
                        max = v;
                    }
                }
            }
            if let Some(i) = top {
                hits.push((max / LIMIT[k], i, k, name, *base, count));
            }
        }
    }
    hits.sort_by(|x, y| y.0.total_cmp(&x.0));
    if hits.is_empty() {
        lines.push("未发现超过阈值的边长或面积变化".into())
    }
    let mut report = Report { lines, poses };
    diagnosis::append(&mut report, m, b, c, peaks, palettes);
    let Report {
        mut lines,
        mut poses,
    } = report;
    for (_, i, k, name, base, count) in hits {
        let peak = peaks[i];
        let (action, p) = &c.list[peak.pose[k] as usize];
        let ids = m.tri[i].map(|v| v as usize);
        let pal = JointsUniform::for_pose(b, &compute_joint_matrices(b, p));
        let a = measures(ids.map(|j| m.v[j].p));
        let d = measures(ids.map(|j| pal.position(m.v[j].p, m.row(j))));
        let edge = (0..3)
            .max_by(|&i, &j| {
                let cmp = (d[i] / a[i]).total_cmp(&(d[j] / a[j]));
                if k % 2 == 0 { cmp } else { cmp.reverse() }
            })
            .unwrap();
        let (x, y) = (ids[edge], ids[(edge + 1) % 3]);
        let weight = |i| {
            m.row(i)
                .map(|(j, w)| format!("{} {:.1}%", b.names[j], 100. * w))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let kind = ["拉伸", "压缩", "面积扩大", "面积收缩"][k];
        lines.push(format!("{name} · {kind} {:.2}× · {count} 面\n{action} · 面 {:?}\n边 {}–{} {:.2} → {:.2} mm\n{}\n{}",peak.value[k],ids.map(|id|id-base),x-base,y-base,a[edge]*1000.,d[edge]*1000.,weight(x),weight(y)));
        poses.push(p.clone());
    }
    Report { lines, poses }
}
struct Job {
    garments: contact::Scan,
    mesh: Mesh,
    bind: RigBind,
    device: wgpu::Device,
    queue: wgpu::Queue,
}
impl Job {
    fn run(self) -> Result<Report> {
        let start = std::time::Instant::now();
        let cases = poses::generate(&self.bind);
        ensure!(!cases.list.is_empty(), "当前骨架没有可用的 ARP 测试动作");
        let palettes: Vec<_> = cases
            .list
            .iter()
            .map(|(_, p)| {
                JointsUniform::for_pose(&self.bind, &compute_joint_matrices(&self.bind, p))
            })
            .collect();
        let gpu = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            gpu::run(&self.device, &self.queue, &self.mesh, &palettes)
        }));
        let (peaks, mode) = match gpu {
            Ok(Ok(v)) => (v, "GPU"),
            other => {
                eprintln!(
                    "Skin Validator GPU fallback: {:?}",
                    other.err().map(|_| "panic").unwrap_or("compute error")
                );
                (self.mesh.cpu(&palettes), "CPU 回退")
            }
        };
        let mut report = summary(
            &self.mesh,
            &self.bind,
            &cases,
            &peaks,
            &palettes,
            mode.into(),
        );
        self.garments
            .append(&self.mesh, &palettes, &cases, &mut report);
        report.lines[0].push_str(&format!(" · 共 {:.2}s", start.elapsed().as_secs_f32()));
        Ok(report)
    }
}
