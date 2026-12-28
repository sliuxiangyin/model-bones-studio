//! Edit-mode partition brush, fence and draft state. Rendering uses the viewport GPU.
#[path = "partition_main.rs"]
mod main_view;
#[path = "partition_session.rs"]
pub(crate) mod session;
use super::{
    palette,
    partition_gpu::{Preview, SIZE},
};
use crate::app::StudioPrototype;
use anyhow::Result;
use glam::{Quat, Vec3};
use gpui_kit::*;
pub(crate) use main_view::{drawer_rect, modal};
use model_core::loader::{
    BodyRegion,
    partition::{Editor, Record, Ring, mirror_label},
};
use std::{cell::Cell, path::Path, rc::Rc, sync::Arc};
type Cx<'a> = Context<'a, StudioPrototype>;
const N: usize = SIZE as usize;
// Viewport data palette only. Mirrored parts share a color.
const COLORS: [[u8; 3]; 10] = [
    [178, 185, 195],
    [255, 202, 64],
    [67, 181, 251],
    [170, 96, 247],
    [255, 101, 100],
    [35, 221, 186],
    [255, 151, 45],
    [170, 222, 68],
    [110, 124, 255],
    [255, 119, 186],
];
fn color(id: u8) -> [f32; 3] {
    let k = match id {
        7..=9 | 10..=12 => id - 3,
        13..=15 => id - 6,
        _ => id,
    };
    COLORS[k as usize].map(|c| c as f32 / 255.)
}
#[derive(Default)]
struct Gesture {
    transform: Option<bool>,
    held: bool,
    start: Option<([f32; 2], Option<usize>)>,
    previous_state: (bool, bool, bool),
    dragging: bool,
    resizing: bool,
    resize_axis: Option<usize>,
    previous: Option<Ring>,
    mask: Vec<bool>,
    last_left: Option<bool>,
    hover: bool,
}
#[path = "partition_paint.rs"]
mod paint_ui;
#[path = "partition_ring.rs"]
mod ring_ui;
fn paired(id: u8, label: u8, mirror: bool) -> bool {
    id == label || (mirror && id == mirror_label(label))
}
fn region_color(id: u8, label: u8, highlight: bool, mirror: bool) -> [f32; 3] {
    let base = color(id);
    if highlight && paired(id, label, mirror) {
        base.map(|v| v * 0.42 + 0.58)
    } else {
        base
    }
}
#[path = "partition_drag.rs"]
mod drag_ui;
#[path = "partition_motion.rs"]
mod motion_ui;
#[path = "partition_trace.rs"]
mod trace_ui;
pub(crate) struct Workspace {
    motion: motion_ui::Motion,
    trace: trace_ui::Trace,
    controls: ring_ui::Controls,
    cache: paint_ui::PaintCache,
    e: Editor,
    gpu: Option<Preview>,
    main: main_view::MainView,
    pub(crate) previous_colors: bool,
    image: Option<Arc<RenderImage>>,
    depth: Vec<f32>,
    dirty: bool,
    visible: Vec<bool>,

    active: Option<usize>,
    highlight: bool,
    flash: Option<std::time::Instant>,
    flash_scheduled: bool,

    prompt: u8,
    hidden_regions: u32,

    regions: ScrollHandle,
    center: Vec3,
    span: f32,
    zoom: f32,
    yaw: f32,
    pitch: f32,
    pan: [f32; 2],
    mirror: bool,
    brushing: bool,
    gesture: Gesture,
    label: u8,
    brush: f32,
    ring: Option<Ring>,
    edits: history::History<Record>,
    last: Option<[f32; 2]>,
    pending_click: bool,
    pan_origin: Option<[f32; 2]>,
    stroke: Option<Record>,
    warning: bool,
    recognizing: Option<usize>,
}
impl Workspace {
    #[cfg(test)]
    pub fn open(path: &Path, force: bool) -> Result<Option<Self>> {
        Self::create(path, force, true)
    }
    fn create(path: &Path, force: bool, fallback: bool) -> Result<Option<Self>> {
        let Some(mut e) = Editor::open(path, force)? else {
            return Ok(None);
        };
        let (lo, hi) = e.bounds();
        let center = (lo + hi) * 0.5;
        let span = (hi - lo).max_element().max(0.001);
        if !e.record.body.contains(&true) {
            e.record.symmetry = center.x;
        }
        let visible = vec![true; e.parts.len()];
        Ok(Some(Self {
            motion: motion_ui::Motion::new(&e)?,
            trace: trace_ui::Trace::open(),
            controls: Default::default(),
            cache: Default::default(),
            gpu: if fallback {
                Some(pollster::block_on(Preview::new())?)
            } else {
                None
            },
            main: Default::default(),
            previous_colors: false,
            e,
            image: None,
            depth: vec![0.; N * N],
            dirty: true,
            visible,

            active: None,
            highlight: false,
            flash: None,
            flash_scheduled: false,

            prompt: 0,
            hidden_regions: 0,

            regions: ScrollHandle::new(),
            center,
            span,
            zoom: 1.,
            yaw: 0.,
            pitch: 0.,
            pan: [0.; 2],
            mirror: true,
            brushing: false,
            gesture: Gesture::default(),
            label: 1,
            brush: 16.,
            ring: None,
            edits: history::History::new(),
            last: None,
            pending_click: false,
            pan_origin: None,
            stroke: None,
            warning: false,
            recognizing: None,
        }))
    }
    fn history(&mut self, r: Record) {
        self.edits.push(r);
        self.warning = false;
    }
    fn mark(&mut self) {
        self.history(self.e.record.clone());
    }
    fn undo(&mut self, redo: bool) {
        if let Some(old) = self.edits.step(&mut self.e.record, redo) {
            if old.body != self.e.record.body {
                self.ring = None;
                self.controls = Default::default();
            }
            self.cache = Default::default();
            self.warning = false;
            self.dirty = true;
        }
    }
    fn rotation(&self) -> Quat {
        Quat::from_rotation_x(self.pitch) * Quat::from_rotation_z(self.yaw)
    }
    fn project(&self, p: Vec3) -> Vec3 {
        if self.gpu.is_none() {
            return self.main.project(p);
        }
        let q = self.rotation() * (p - self.center) / self.span;
        Vec3::new(
            q.x * 1.8 * self.zoom + self.pan[0],
            q.z * 1.8 * self.zoom + self.pan[1],
            0.5 + q.y * 0.35,
        )
    }
    fn pixel(&self, p: Vec3) -> Option<usize> {
        let [n, h] = self.grid_size();
        let x = ((p.x + 1.) * 0.5 * n as f32).floor() as i32;
        let y = ((1. - p.y) * 0.5 * h as f32).floor() as i32;
        ((0..n).contains(&x) && (0..h).contains(&y)).then(|| (y * n + x) as usize)
    }
    fn hit(&self, xy: [f32; 2]) -> Option<usize> {
        let mut p = Vec3::new(xy[0], xy[1], 0.);
        let d = self.depth[self.pixel(p)?];
        if d <= 0. {
            return None;
        }
        if self.gpu.is_none() {
            if !self.current_view() {
                return None;
            }
            return self
                .cache
                .nearest(
                    self.main.unproject(xy, d),
                    self.span,
                    &self.e,
                    &self.visible,
                )
                .filter(|&i| !self.region_hidden(i));
        }
        p.x = (p.x - self.pan[0]) / (1.8 * self.zoom);
        p.y = (p.y - self.pan[1]) / (1.8 * self.zoom);
        let pos = self.center
            + self.rotation().inverse() * Vec3::new(p.x, (d - 0.5) / 0.35, p.y) * self.span;
        if self.cache.ready() {
            return self
                .cache
                .nearest(pos, self.span, &self.e, &self.visible)
                .filter(|&i| !self.region_hidden(i));
        }
        (0..self.e.points.len())
            .filter(|&i| self.visible[self.e.owner[i]])
            .min_by_key(|&i| self.e.points[i].distance_squared(pos).to_bits())
            .filter(|&i| self.e.points[i].distance(pos) < self.span * 0.05)
    }
    fn redraw(&mut self) -> Result<Arc<RenderImage>> {
        if self.last.is_some() && self.controls.edit.is_some() && self.current_view() {
            self.controls.overlay_only = true;
            let pixels = self.overlay_base().expect("active cached viewport");
            if self.highlight {
                self.motion.related = (0..self.e.parts.len()).map(|i| self.related(i)).collect();
            }
            self.motion.base = true;
            self.motion_frame();
            let image = image::RgbaImage::from_raw(
                self.gpu.as_ref().unwrap().side,
                self.gpu.as_ref().unwrap().side,
                pixels,
            )
            .unwrap();
            return Ok(Arc::new(RenderImage::new(vec![image::Frame::new(image)])));
        }
        if let Some(i) = self.controls.pending.take() {
            self.preview_section(i);
        }
        let mut pixels = if let Some(frame) = self.overlay_base().or_else(|| self.preview()) {
            frame
        } else {
            let vertices: Vec<_> = self
                .e
                .points
                .iter()
                .enumerate()
                .map(|(i, &p)| {
                    let q = self.project(p);
                    let [r, g, b] = if self.e.selected(i) {
                        let id = self.e.record.labels[i];
                        color(id)
                    } else if self.active == Some(self.e.owner[i]) {
                        [0.2, 0.8, 1.]
                    } else {
                        [0.38, 0.42, 0.49]
                    };
                    [q.x, q.y, q.z, r, g, b]
                })
                .collect();
            let mut indices = Vec::new();
            for (p, &on) in self.e.parts.iter().zip(&self.visible) {
                if on {
                    let faces = &self.e.indices[p.index_start..p.index_start + p.index_count];
                    if self.hidden_regions == 0 {
                        indices.extend_from_slice(faces);
                    } else {
                        for tri in faces.chunks_exact(3) {
                            if tri.iter().all(|&i| !self.region_hidden(i as usize)) {
                                indices.extend_from_slice(tri);
                            }
                        }
                    }
                }
            }
            let mut pixels = vec![0u8; self.depth.len() * 4];
            if indices.is_empty() {
                self.depth.fill(0.);
            } else {
                self.gpu.as_mut().unwrap().draw(
                    &vertices,
                    &indices,
                    &mut pixels,
                    &mut self.depth,
                )?;
            }
            self.cache_frame(&vertices, &pixels);
            pixels
        };
        if self.flash.is_some() && self.stroke.is_none() {
            self.flash_pixels(&mut pixels);
        }
        self.controls.overlay_only = self.controls.pending.is_some();
        self.render_rings(&mut []);
        self.trace_input("frame");
        let image = image::RgbaImage::from_raw(
            self.gpu.as_ref().unwrap().side,
            self.gpu.as_ref().unwrap().side,
            pixels,
        )
        .unwrap();
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
    }
    fn related(&self, i: usize) -> bool {
        if let Some(&cached) = self.motion.related.get(i) {
            return cached;
        }
        let p = &self.e.parts[i];
        self.e.record.body[i]
            && self.e.record.labels[p.vertex_start..p.vertex_start + p.vertex_count]
                .iter()
                .any(|&id| paired(id, self.label, self.mirror))
    }
    fn reveal(&mut self, id: u8) {
        self.controls.selected = false;
        self.label = id;
        self.highlight = true;
        self.flash = Some(std::time::Instant::now());
        self.flash_scheduled = false;
        self.active = None;
        self.regions.scroll_to_item(id as usize - 1);
        if let Some(i) = (0..self.e.parts.len()).find(|&i| self.related(i)) {
            self.e.note = format!(
                "{} · {}",
                BodyRegion::ROWS[id as usize - 1].1,
                self.e.parts[i].node
            );
        } else {
            self.e.note = "该区域还没有对应的身体网格".into()
        }
    }
    fn counts(&self) -> [usize; 16] {
        if !self.dirty
            && let Some(c) = self.cache.counts()
        {
            return c;
        }
        let mut counts = [0; 16];
        for (i, &label) in self.e.record.labels.iter().enumerate() {
            if self.e.selected(i) {
                counts[label as usize] += 1;
            }
        }
        counts
    }
}
fn row() -> Div {
    div().flex().items_center().gap_1().flex_shrink_0()
}
fn button(
    cx: &Cx,
    text: impl Into<String>,
    on: bool,
    f: impl Fn(&mut Workspace) + 'static,
) -> AnyElement {
    let text = text.into();
    div()
        .id(SharedString::from(text.clone()))
        .rounded_md()
        .px_2()
        .py_1()
        .cursor_pointer()
        .whitespace_nowrap()
        .bg(if on {
            palette::accent()
        } else {
            palette::control()
        })
        .text_color(if on {
            palette::accent_fg()
        } else {
            palette::fg()
        })
        .hover(|s| s.bg(palette::toggle_on_border()))
        .child(text)
        .on_click(cx.listener(move |s, _, _, cx| {
            if let Some(w) = s.partition.as_mut() {
                if w.controls.edit.is_some() {
                    if w.last.is_some() {
                        return;
                    }
                    w.blur_angle();
                }
                f(w);
                w.dirty = true;
                cx.notify();
            }
        }))
        .into_any_element()
}
#[cfg(test)]
mod camera_tests;
fn zoom_pan(pan: [f32; 2], cursor: [f32; 2], ratio: f32) -> [f32; 2] {
    std::array::from_fn(|i| (cursor[i] + (pan[i] - cursor[i]) * ratio).clamp(-12., 12.))
}

fn coordinates(bounds: Bounds<Pixels>, point: Point<Pixels>) -> [f32; 2] {
    let width = f32::from(bounds.size.width).max(1.);
    let height = f32::from(bounds.size.height).max(1.);
    [
        (f32::from(point.x - bounds.origin.x) / width) * 2. - 1.,
        1. - (f32::from(point.y - bounds.origin.y) / height) * 2.,
    ]
}

mod preview;
use preview::viewport;
impl Workspace {
    fn rotation_for_drag(&self, x: f32, y: f32) -> Vec3 {
        if self.gpu.is_none() {
            let z = self
                .project(
                    self.ring
                        .as_ref()
                        .map_or(self.center, |r| Vec3::from_array(r.center)),
                )
                .z;
            return self.main.unproject([x, y], z) - self.main.unproject([0., 0.], z);
        }
        self.rotation().inverse() * Vec3::new(x, 0., y) * self.span / (1.8 * self.zoom)
    }
}
fn start_recognition(s: &mut StudioPrototype, cx: &mut Cx) {
    let Some(w) = s.partition.as_mut() else {
        return;
    };
    if w.recognizing.is_some() {
        return;
    }
    let pending = w.counts().iter().sum::<usize>();
    if pending == 0 {
        w.e.note = "请先点击模型并指定身体".into();
        cx.notify();
        return;
    }
    w.finish(false);
    w.recognizing = Some(pending);
    let original = std::mem::replace(&mut w.e.record.labels, vec![0; w.e.points.len()]);
    let job = w.e.suggestion_job();
    w.e.record.labels = original;
    let task = cx
        .background_executor()
        .spawn(async move { std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) });
    cx.notify();
    cx.spawn(async move |this, cx| {
        // Keep the busy state readable even for small meshes. Computation runs concurrently.
        cx.background_executor()
            .timer(std::time::Duration::from_millis(400))
            .await;
        let result = task.await;
        let _ = this.update(cx, |s, cx| {
            let Some(w) = s.partition.as_mut() else {
                return;
            };
            if w.recognizing.take().is_none() {
                return;
            }
            match result {
                Ok(labels) if labels.len() == w.e.points.len() => {
                    w.mark();
                    w.cache.invalidate();
                    w.e.record.labels = labels;
                    w.e.note = format!("自动识别完成，已填充 {pending} 个顶点。请检查分区边界。");
                }
                _ => w.e.note = "自动识别失败，已保留原分区，可重试或手动调整。".into(),
            }
            w.dirty = true;
            cx.notify();
        });
    })
    .detach();
}

mod history;
mod panel;
pub use panel::panel;

mod interaction;
