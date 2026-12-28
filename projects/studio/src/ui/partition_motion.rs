//! One immutable geometry snapshot per partition workspace. No queued mouse moves.
use super::*;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
struct Job {
    epoch: u64,
    seed: usize,
    ring: Ring,
    body: Vec<bool>,
    visible: Vec<bool>,
    symmetry: f32,
    span: f32,
    locked: bool,
}
struct Reply {
    epoch: u64,
    seed: usize,
    ring: Option<Ring>,
    elapsed: Duration,
}
pub(super) struct Motion {
    tx: mpsc::SyncSender<Job>,
    rx: mpsc::Receiver<Reply>,
    epoch: u64,
    busy: bool,
    pub latest: Option<[f32; 2]>,
    pub base: bool,
    pub related: Vec<bool>,
    offset: Vec3,
    last_seed: Option<usize>,
    frames: Vec<u128>,
    jobs: Vec<u128>,
}
impl Motion {
    pub fn new(editor: &Editor) -> Result<Self> {
        let (tx, requests) = mpsc::sync_channel::<Job>(1);
        let (results, rx) = mpsc::channel();
        let mut mesh = editor.clone();
        std::thread::Builder::new()
            .name("ring-preview".into())
            .spawn(move || {
                while let Ok(j) = requests.recv() {
                    let start = Instant::now();
                    mesh.record.body = j.body;
                    mesh.record.symmetry = j.symmetry;
                    let mut r = j.ring;
                    r.center = mesh.points[j.seed].to_array();
                    let fit = (!j.locked)
                        .then(|| mesh.oriented_ring(&r, j.seed, j.span, &j.visible, false))
                        .flatten()
                        .or_else(|| {
                            if !j.locked && (r.center[0] - j.symmetry).abs() < j.span * 0.09 {
                                let h = Ring {
                                    normal: [0., 0., -1.],
                                    ..r.clone()
                                };
                                if let Some(f) = mesh
                                    .preview_ring(&h, j.seed, j.span, &j.visible)
                                    .filter(|f| !f.lateral(j.symmetry))
                                {
                                    return Some(f);
                                }
                            }
                            mesh.preview_ring(&r, j.seed, j.span, &j.visible)
                        });
                    if results
                        .send(Reply {
                            epoch: j.epoch,
                            seed: j.seed,
                            ring: fit,
                            elapsed: start.elapsed(),
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            tx,
            rx,
            epoch: 0,
            busy: false,
            latest: None,
            base: false,
            related: vec![],
            offset: Vec3::ZERO,
            last_seed: None,
            frames: vec![],
            jobs: vec![],
        })
    }
    pub fn reset(&mut self) {
        self.latest = None;
        self.base = false;
        self.related.clear();
        self.invalidate();
        self.frames.clear();
        self.jobs.clear();
    }
    pub fn invalidate(&mut self) {
        self.epoch += 1;
        self.offset = Vec3::ZERO;
        self.last_seed = None;
    }
    pub fn center(&self, p: Vec3) -> [f32; 3] {
        (p + self.offset).to_array()
    }
    pub fn stats(&mut self) -> String {
        fn p95(a: &mut [u128]) -> u128 {
            a.sort_unstable();
            a.get(a.len() * 95 / 100).copied().unwrap_or(0)
        }
        format!(
            "motion frames={} update_p95_us={} jobs={} worker_p95_us={}",
            self.frames.len(),
            p95(&mut self.frames),
            self.jobs.len(),
            p95(&mut self.jobs)
        )
    }
}
impl Workspace {
    pub(super) fn flush_motion(&mut self) {
        if let Some(xy) = self.motion.latest.take() {
            self.follow(xy)
        }
    }
    pub(super) fn motion_frame(&mut self) {
        let start = Instant::now();
        self.flush_motion();
        if let Ok(reply) = self.motion.rx.try_recv() {
            self.apply_motion_reply(reply);
        }
        self.queue_motion_preview();
        self.controls.overlay_only = self.motion.busy || self.controls.pending.is_some();
        self.dirty = false;
        self.render_rings(&mut []);
        self.motion.frames.push(start.elapsed().as_micros());
    }
    fn apply_motion_reply(&mut self, reply: Reply) {
        let m = &mut self.motion;
        {
            m.busy = false;
            if reply.epoch == m.epoch {
                m.jobs.push(reply.elapsed.as_micros());
                if let Some(i) = self.controls.seed
                    && let Some(f) = reply.ring
                    && let Some(r) = self.ring.as_mut()
                {
                    let p = self.e.points[i];
                    let old = self.e.points[reply.seed];
                    if self.e.owner[i] == self.e.owner[reply.seed]
                        && p.distance(old) < self.span * 0.035
                    {
                        m.offset = Vec3::from_array(f.center) - old;
                        r.center = m.center(p);
                        r.radii = f.radii;
                        r.normal = f.normal;
                    }
                }
            }
        }
    }
    fn queue_motion_preview(&mut self) {
        let m = &mut self.motion;
        if !m.busy
            && let Some(i) = self.controls.pending
            && let Some(r) = self.ring.as_ref()
        {
            if m.last_seed == Some(i) {
                self.controls.pending = None;
            } else if self
                .controls
                .preview_at
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(40))
            {
                self.controls.pending = None;
                self.controls.preview_at = Some(Instant::now());
                m.last_seed = Some(i);
                m.busy =
                    m.tx.try_send(Job {
                        epoch: m.epoch,
                        seed: i,
                        ring: r.clone(),
                        visible: self.visible.clone(),
                        body: self.e.record.body.clone(),
                        symmetry: self.e.record.symmetry,
                        span: self.span,
                        locked: self.controls.locked,
                    })
                    .is_ok();
            }
        }
    }
    #[cfg(test)]
    pub(super) fn verify_motion_reply(&mut self) {
        assert!(self.motion.busy);
        let reply = self.motion.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let seed = reply.seed;
        let fit = reply.ring.clone().expect("body preview");
        self.apply_motion_reply(reply);
        assert_eq!(self.ring.as_ref().unwrap().radii, fit.radii);
        let stale = Reply {
            epoch: self.motion.epoch.wrapping_sub(1),
            seed,
            ring: Some(Ring {
                radii: [999.; 2],
                ..fit.clone()
            }),
            elapsed: Duration::ZERO,
        };
        self.apply_motion_reply(stale);
        assert_eq!(self.ring.as_ref().unwrap().radii, fit.radii);
    }
}
