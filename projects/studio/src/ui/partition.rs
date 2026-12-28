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
    past: Vec<Record>,
    future: Vec<Record>,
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
            past: vec![],
            future: vec![],
            last: None,
            pending_click: false,
            pan_origin: None,
            stroke: None,
            warning: false,
            recognizing: None,
        }))
    }
    fn history(&mut self, r: Record) {
        self.past.push(r);
        if self.past.len() > 100 {
            self.past.remove(0);
        }
        self.future.clear();
        self.warning = false;
    }
    fn mark(&mut self) {
        self.history(self.e.record.clone());
    }
    fn undo(&mut self, redo: bool) {
        let (from, to) = if redo {
            (&mut self.future, &mut self.past)
        } else {
            (&mut self.past, &mut self.future)
        };
        if let Some(r) = from.pop() {
            if self.e.record.body != r.body {
                self.ring = None;
                self.controls = Default::default();
            }
            self.cache = Default::default();
            to.push(std::mem::replace(&mut self.e.record, r));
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
    fn select_body(&mut self) {
        self.cache = Default::default();
        self.controls = Default::default();
        let (a, b) = self.e.bounds();
        self.e.record.symmetry = (a.x + b.x) * 0.5;
        self.ring = None;
        self.e.note = "选择区域后开启笔刷，按住 S 左键拖动可设围栏".into();
    }
    fn pull_ring(&mut self, xy: [f32; 2]) {
        let Some((anchor, hit)) = self.gesture.start else {
            return;
        };
        if self.gesture.resizing {
            if !self.gesture.dragging {
                self.gesture.previous = self.ring.clone();
                self.gesture.previous_state = (
                    self.controls.selected,
                    self.controls.attached,
                    self.controls.on_body,
                );
                self.gesture.dragging = true;
                self.controls.animation = Default::default();
            }
            if let Some(old) = &self.gesture.previous {
                // Scale from pointer displacement, independent of ring position or projection.
                let [dx, dy] = [xy[0] - anchor[0], xy[1] - anchor[1]];
                let axis = *self
                    .gesture
                    .resize_axis
                    .get_or_insert(usize::from(dy.abs() > dx.abs()));
                let scale = ([dx, dy][axis] * 5.).exp2().clamp(0.05, 20.);
                if let Some(r) = &mut self.ring {
                    r.radii = old.radii.map(|v| v * scale);
                }
                self.controls.overlay_only = true;
                self.dirty = true;
            }
            return;
        }
        let radius = if self.gpu.is_none() {
            let z = self
                .project(hit.map_or(self.center, |i| self.e.points[i]))
                .z;
            self.main
                .unproject(anchor, z)
                .distance(self.main.unproject(xy, z))
                .max(self.span * 0.0001)
        } else {
            (xy[0] - anchor[0])
                .hypot(xy[1] - anchor[1])
                .max(2. / SIZE as f32)
                * self.span
                / (1.8 * self.zoom)
        };
        if !self.gesture.dragging {
            self.gesture.previous = self.ring.take();
            self.gesture.previous_state = (
                self.controls.selected,
                self.controls.attached,
                self.controls.on_body,
            );
            self.controls = Default::default();
            self.gesture.dragging = true;
            let center = hit.map(|i| self.e.points[i]).unwrap_or_else(|| {
                if self.gpu.is_none() {
                    return self.main.unproject(anchor, self.project(self.center).z);
                }
                self.center
                    + self.rotation_for_drag(anchor[0] - self.pan[0], anchor[1] - self.pan[1])
            });
            self.init_ring(center);
            self.controls.on_body = hit.is_some();
            self.controls.seed = hit;
            self.controls.display = self.ring.clone().map(|mut r| {
                r.radii = [0.; 2];
                r
            });
            self.e.note = if hit.is_some() {
                "松开左键贴合身体 · Esc 取消"
            } else {
                "松开左键保留悬空环 · Esc 取消"
            }
            .into();
        }
        if let Some(r) = &mut self.ring {
            r.radii = [radius; 2];
        }
        self.controls.cursor = xy;
        self.controls.overlay_only = true;
        self.dirty = true;
    }
    #[cfg(test)]
    fn place(&mut self, i: usize) {
        self.init_ring(self.e.points[i]);
        self.controls.on_body = true;
        self.controls.pending = Some(i);
    }
    fn init_ring(&mut self, p: Vec3) {
        // New fences always start on the model XY plane, independent of selection and view.
        let r = self.span * 0.085;
        self.controls.overlay_only = true;
        self.ring = Some(Ring {
            center: p.to_array(),
            normal: [0., 0., -1.],
            radii: [r, r],
            label: self.label,
        });
        self.controls.selected = true;
    }
    fn begin_stroke(&mut self, xy: [f32; 2]) {
        if !self.current_view() {
            return;
        }
        if self.hidden_regions & BodyRegion::ROWS[self.label as usize - 1].0.bit() != 0 {
            self.e.note = "请先显示目标区域再涂抹".into();
            return;
        }
        let Some(i) = self.brush_seed(xy) else {
            return;
        };
        self.controls.selected = false;
        self.gesture.last_left = None;
        self.masks(i);
        // Clip individual vertices so a stroke may start on either side.
        self.stroke = Some(self.e.record.clone());
        self.paint(xy);
        self.dirty = true;
    }
    fn zoom_at(&mut self, next: f32, cursor: [f32; 2]) {
        self.pan = zoom_pan(self.pan, cursor, next / self.zoom);
        self.zoom = next;
        self.dirty = true;
    }
    fn down(&mut self, xy: [f32; 2], ctrl: bool, shift: bool) {
        self.controls.cursor = xy;
        if self.flash.take().is_some() {
            self.controls.overlay_only = true;
        }
        if self.controls.edit.is_some() {
            if self.last.is_some() {
                return;
            }
            self.pending_click = false;
            self.blur_angle();
        }
        if !shift
            && self.ring.is_some()
            && let Some(rotate) = self.gesture.transform
        {
            self.controls.selected = true;
            self.begin_edit(rotate, false);
            self.last = Some(xy);
            self.pending_click = true;
            return;
        }
        self.last = Some(xy);
        self.pan_origin = shift.then_some(self.pan);
        self.pending_click = !shift;
        if shift {
            return;
        }
        if self.gesture.held {
            self.gesture.resizing = self.ring.is_some();
            self.gesture.resize_axis = None;
            let hit = if self.gesture.resizing {
                self.controls.selected = true;
                self.controls.pending = None;
                self.e.note = "缩放主环 · 横拖向右放大，竖拖向上放大，反向缩小".into();
                None
            } else {
                self.hit(xy).filter(|&i| self.e.selected(i))
            };
            self.gesture.start = Some((xy, hit));
        } else if !self.brushing && self.select_outline(xy) {
            self.pending_click = false;
            self.last = None;
        } else if self.brushing && !ctrl {
            self.pending_click = false;
            self.begin_stroke(xy);
            if self.stroke.is_none() {
                self.last = None;
            }
        } else if ctrl {
            self.pending_click = false;
        }
    }
    fn click_surface(&mut self, xy: [f32; 2]) {
        if self.select_outline(xy) {
            return;
        }
        self.controls.selected = false;
        if let Some(i) = self.hit(xy) {
            {
                let id = self.e.record.labels[i];
                if self.e.selected(i) && id > 0 {
                    self.reveal(id)
                } else {
                    self.highlight = false;

                    self.active = Some(self.e.owner[i]);
                    self.e.note = self.e.parts[self.e.owner[i]].node.clone();
                }
            }
        }
        self.dirty = true;
    }
    fn pan_to(&mut self, xy: [f32; 2]) {
        if let Some(last) = self.last.replace(xy) {
            self.pan = std::array::from_fn(|i| (self.pan[i] + (xy[i] - last[i])).clamp(-12., 12.));
        }
    }
    fn finish(&mut self, cancel: bool) {
        self.last = None;
        if let Some(origin) = self.pan_origin.take() {
            if cancel {
                self.pan = origin;
            }
            self.dirty |= self.pan != origin;
            return;
        }
        let click = std::mem::take(&mut self.pending_click);
        if self.controls.edit.is_some() {
            self.end_edit(cancel || click);
            return;
        }
        if self.gesture.start.take().is_some() {
            if self.gesture.dragging {
                if cancel {
                    self.controls.pending = None;
                    self.controls.display = None;
                    self.ring = self.gesture.previous.take();
                    (
                        self.controls.selected,
                        self.controls.attached,
                        self.controls.on_body,
                    ) = self.gesture.previous_state;
                    self.controls.animation = Default::default();
                    self.e.note = "已取消围栏调整".into();
                } else if self.gesture.resizing {
                    self.e.note = "已保留圆环尺寸 · 自动贴合可重新匹配身体".into();
                } else {
                    self.fit();
                }
            }
            self.gesture.previous = None;
            self.gesture.dragging = false;
            self.gesture.resizing = false;
        }
        if let Some(old) = self.stroke.take() {
            if cancel {
                self.cache.invalidate();
                self.e.record = old;
            } else if self.e.record.labels != old.labels {
                self.history(old);
                self.e.note = "已涂抹当前区域".into();
            } else {
                self.e.note = if self.ring.is_some() {
                    "未改变分区 · 可涂侧未命中新顶点"
                } else {
                    "未改变分区 · 笔刷内没有新的可见身体顶点"
                }
                .into();
                return;
            }
        } else if cancel {
            self.controls.selected = false;
        }
        self.dirty = true;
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
mod camera_tests {
    use super::{StudioPrototype, zoom_pan};
    #[test]
    #[ignore = "requires isolated workdir and WGPU"]
    fn thigh_fence() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/characters/nren-12_preview.glb");
        let mut w = super::Workspace::open(&path, true).unwrap().unwrap();
        w.visible.fill(false);
        w.visible[1] = true;
        w.e.record.body.clone_from(&w.visible);
        w.select_body();
        w.e.record.labels.fill(0);
        w.e.suggest();
        w.label = 10;
        w.mirror = true;
        w.brushing = true;
        w.redraw().unwrap();
        let mut shin: Vec<_> = (0..w.e.points.len())
            .filter(|&i| {
                w.e.selected(i) && w.e.record.labels[i] == 11 && {
                    let q = w.project(w.e.points[i]);
                    w.pixel(q).is_some_and(|k| (w.depth[k] - q.z).abs() < 0.001)
                }
            })
            .collect();
        shin.sort_by(|&a, &b| w.e.points[a].z.total_cmp(&w.e.points[b].z));
        let i = shin[shin.len() / 2];
        let p = w.e.points[i];
        let xy = w.project(p).truncate().to_array();
        let old = w.e.record.labels.clone();
        let blank = [-0.75, 0.];
        assert!(w.hit(blank).is_none());
        w.gesture.held = true;
        w.down(blank, false, false);
        w.leave_hover();
        assert!(w.drag_at([-0.7, 0.], 915., true));
        w.redraw().unwrap();
        let small = w.controls.display.as_ref().unwrap().radii[0];
        w.pull_ring([-0.5, 0.]);
        w.redraw().unwrap();
        assert!(w.controls.display.as_ref().unwrap().radii[0] > small);
        w.finish(false);
        w.gesture.held = false;
        assert!(!w.controls.attached && w.ring.is_some());
        assert_eq!(w.controls.display.as_ref().unwrap().normal, [0., 0., -1.]);
        w.gesture.held = true;
        w.down([-0.5, 0.], false, false);
        assert!(w.gesture.resizing);
        w.pull_ring([-0.4, 0.]);
        w.redraw().unwrap();
        let large = w.controls.display.as_ref().unwrap().radii[0];
        w.pull_ring([-0.65, 0.]);
        w.redraw().unwrap();
        let reduced = w.controls.display.as_ref().unwrap().radii[0];
        assert!(large > reduced && reduced > small);
        w.finish(false);
        w.gesture.held = false;
        assert_eq!(w.ring.as_ref().unwrap().radii, [reduced; 2]);
        w.masks(i);
        assert!(w.gesture.mask.iter().all(|&ok| ok));
        w.controls.cursor = blank;
        w.controls.selected = false;
        w.ring_key("g");
        assert!(w.controls.edit.is_none());
        w.down(blank, false, false);
        w.leave_hover();
        assert!(w.drag_at(xy, 915., true));
        w.redraw().unwrap();
        assert!(w.motion.base);
        w.verify_motion_reply();
        for step in 0..180 {
            let t = step as f32 * 0.1;
            let target = [xy[0] + 0.012 * t.sin(), xy[1] + 0.05 * t.cos()];
            w.drag_at(blank, 915., true);
            w.drag_at(target, 915., true);
            w.motion_frame();
            assert_eq!(w.controls.cursor, target);
            assert!(w.motion.latest.is_none() && !w.dirty);
        }
        eprintln!("{}", w.motion.stats());
        w.release_drag(xy, 915., true);
        assert!(!w.motion.base);
        w.ring_key("r");
        assert!(w.controls.edit.is_none());
        let old_normal = w.ring.as_ref().unwrap().normal;
        w.down(blank, false, false);
        w.drag_at([blank[0], 0.2], 915., true);
        w.motion_frame();
        assert_ne!(old_normal, w.ring.as_ref().unwrap().normal);
        w.ring_key("escape");
        assert_eq!(old_normal, w.ring.as_ref().unwrap().normal);
        w.gesture.transform = None;
        for key in ["", "-"] {
            w.begin_edit(true, true);
            if !key.is_empty() {
                w.ring_key(key);
            }
            w.ring_key("enter");
            assert!(w.controls.edit.is_some());
            w.down(blank, false, true);
            assert!(w.controls.edit.is_none() && w.pan_origin.is_some());
            w.finish(true);
        }
        assert!(w.controls.attached);
        let center = w.ring.as_ref().unwrap().center;
        let original = w.ring.as_ref().unwrap().radii;
        w.redraw().unwrap();
        let c = w
            .project(glam::Vec3::from_array(
                w.controls.display.as_ref().unwrap().center,
            ))
            .truncate();
        w.ring_key("s");
        w.down(c.to_array(), false, false);
        assert!(w.gesture.resizing);
        w.pull_ring([c.x - 0.2, c.y]);
        assert!(w.ring.as_ref().unwrap().radii[0] < original[0]);
        w.pull_ring([c.x + 0.2, c.y]);
        w.finish(false);
        assert!(w.ring.as_ref().unwrap().radii[0] > original[0]);
        assert_eq!(w.ring.as_ref().unwrap().center, center);
        w.down(xy, false, true);
        w.dirty = false;
        w.leave_hover();
        assert!(w.drag_at([xy[0] + 0.1, xy[1] - 0.3], 915., true));
        w.pan_to([xy[0] + 0.2, xy[1] - 0.1]);
        assert!(!w.dirty && (w.pan[0] - 0.2).abs() < 1e-5 && (w.pan[1] + 0.1).abs() < 1e-5);
        w.finish(true);
        assert_eq!(w.pan, [0.; 2]);
        let before = w.ring.clone().unwrap();
        w.controls.selected = false;
        w.brushing = true;
        w.down(blank, false, false);
        assert!(w.gesture.resizing && w.stroke.is_none());
        w.pull_ring([-0.65, 0.]);
        let larger = w.ring.as_ref().unwrap().radii[0];
        assert!(larger > before.radii[0]);
        w.pull_ring([-0.55, 0.]);
        assert!(w.ring.as_ref().unwrap().radii[0] > larger);
        w.pull_ring([-0.85, 0.]);
        assert!(w.ring.as_ref().unwrap().radii[0] < before.radii[0]);
        w.finish(true);
        assert_eq!(w.ring.as_ref().unwrap().radii, before.radii);
        assert_eq!(w.ring.as_ref().unwrap().center, center);
        assert!(w.controls.attached);
        super::drag_ui::replay(&mut w);
        let mid = w.project(glam::Vec3::from_array(center));
        w.down([mid.x, mid.y - 0.2], false, false);
        w.pull_ring([mid.x, mid.y]);
        let crossing = w.ring.as_ref().unwrap().radii[0];
        w.pull_ring([mid.x, mid.y + 0.1]);
        w.finish(false);
        assert!(w.ring.as_ref().unwrap().radii[0] > crossing);
        assert_eq!(w.ring.as_ref().unwrap().center, center);
        assert_eq!(w.ring.as_ref().unwrap().normal, before.normal);
        w.gesture.held = false;
        assert!(w.controls.attached);
        assert_eq!(w.e.record.labels, old);
        w.ring_key("x");
        assert!(w.ring.is_none());
        w.down(xy, false, false);
        w.finish(false);
        assert_eq!(w.e.record.labels[i], 10);
        w.undo(false);
        assert_eq!(w.e.record.labels, old);
        w.redraw().unwrap();
        w.place(i);
        w.fit();
        let z = w.ring.as_ref().unwrap().center[2];
        w.down(xy, false, false);
        assert!(w.stroke.is_some());
        w.finish(false);
        let mut changes = [0; 2];
        for (j, (&before, &after)) in old.iter().zip(&w.e.record.labels).enumerate() {
            if before != after {
                assert!(w.e.points[j].z >= z);
                match after {
                    10 => changes[0] += 1,
                    13 => changes[1] += 1,
                    _ => panic!("unexpected label"),
                }
            }
        }
        eprintln!("THIGH {changes:?}");
        w.undo(false);
        w.redraw().unwrap();
        w.resize_grid(1280);
        w.redraw().unwrap();
        let right = (0..old.len())
            .filter(|&j| {
                old[j] == 14 && w.e.points[j].z >= z && {
                    let q = w.project(w.e.points[j]);
                    w.pixel(q).is_some_and(|k| (w.depth[k] - q.z).abs() < 0.001)
                }
            })
            .min_by_key(|&j| (w.e.points[j].z - z).to_bits())
            .unwrap();
        let hit = w.project(w.e.points[right]).truncate().to_array();
        w.down(hit, false, false);
        assert!(w.stroke.is_some() && w.gesture.mask[right]);
        w.finish(false);
        assert_eq!(w.e.record.labels[right], 13);
        for (j, &id) in w.e.record.labels.iter().enumerate() {
            if id != old[j] {
                assert!(w.e.points[j].z >= z);
                assert_eq!(
                    id,
                    if w.e.points[j].x > w.e.record.symmetry {
                        10
                    } else {
                        13
                    }
                );
            }
        }
        w.undo(false);
        assert_eq!(old, w.e.record.labels);
        w.resize_grid(super::SIZE);
        w.redraw().unwrap();
        let waist = (0..old.len())
            .filter(|&j| {
                old[j] == 2 && w.e.selected(j) && {
                    let q = w.project(w.e.points[j]);
                    w.pixel(q).is_some_and(|k| (w.depth[k] - q.z).abs() < 0.001)
                }
            })
            .min_by_key(|&j| {
                w.project(w.e.points[j])
                    .truncate()
                    .distance_squared(glam::Vec2::new(0., 0.18))
                    .to_bits()
            })
            .unwrap();
        let t = std::time::Instant::now();
        let mut widths = Vec::new();
        for &j in [i, waist].iter().cycle().take(30) {
            w.place(j);
            w.redraw().unwrap();
            widths.push(w.ring.as_ref().unwrap().radii[0]);
        }
        eprintln!(
            "DRAG {:.2} ms/frame radii {:?}",
            t.elapsed().as_secs_f32() * 1000. / 30.,
            &widths[..2]
        );
        assert!(widths[1] > widths[0]);
        w.fit();
        assert!(!w.ring.as_ref().unwrap().lateral(w.e.record.symmetry));
        let r = w.ring.as_mut().unwrap();
        r.normal = (glam::Quat::from_rotation_y(15f32.to_radians()) * -glam::Vec3::Z).to_array();
        w.fit();
        eprintln!("WAIST {}", w.e.note);
        assert!(w.e.note.contains("已贴合"));
        w.masks(i);
        let r = w.ring.as_ref().unwrap();
        assert!(!r.lateral(w.e.record.symmetry));
        let mut keep = None;
        for (j, &p) in w.e.points.iter().enumerate() {
            let positive =
                (p - glam::Vec3::from_array(r.center)).dot(glam::Vec3::from_array(r.normal)) >= 0.;
            let k = positive == w.gesture.mask[j];
            assert_eq!(*keep.get_or_insert(k), k);
        }
        assert!(changes.iter().all(|&n| n > 0));
    }
    #[test]
    #[ignore = "requires isolated workdir and WGPU"]
    fn brush_trace() {
        use std::{
            hash::{Hash, Hasher},
            time::Instant,
        };
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/characters/nren-12_preview.glb");
        let mut w = super::Workspace::open(&path, true).unwrap().unwrap();
        let body = 1; // nren fixture, body primitive
        w.visible.fill(false);
        w.visible[body] = true;
        w.e.record.body.clone_from(&w.visible);
        w.select_body();
        w.label = 2;
        w.brushing = true;
        w.e.record.labels.fill(0);
        w.redraw().unwrap();
        let pos = |i: i32, j: i32| {
            [
                ((i * 4 + j) as f32 * 0.19).sin() * 0.065,
                0.2 - i as f32 * 0.008,
            ]
        };
        w.legacy_visibility(true);
        w.begin_stroke([0., 0.2]);
        for i in 0..40 {
            for j in 0..4 {
                w.paint(pos(i, j));
            }
        }
        let legacy = w.e.record.labels.clone();
        assert_eq!(legacy.iter().filter(|&&id| id == 2).count(), 3521);
        w.finish(true);
        w.legacy_visibility(false);
        w.redraw().unwrap();
        let t = Instant::now();
        w.begin_stroke([0., 0.2]);
        assert!(w.stroke.is_some());
        let down = t.elapsed();
        let mut paint = 0.;
        let mut draw = 0.;
        for i in 0..40 {
            let t = Instant::now();
            for j in 0..4 {
                w.paint(pos(i, j));
            }
            paint += t.elapsed().as_secs_f64();
            let t = Instant::now();
            w.redraw().unwrap();
            draw += t.elapsed().as_secs_f64();
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        w.e.record.labels.hash(&mut h);
        eprintln!(
            "TRACE vertices={} down={down:?} paint_ms={} draw_ms={} labels={} hash={}",
            w.e.points.len(),
            paint * 25.,
            draw * 25.,
            w.counts()[2],
            h.finish()
        );
        let painted = w.e.record.labels.clone();
        assert!(legacy.iter().zip(&painted).all(|(&a, &b)| a == 0 || a == b));
        assert_eq!(w.counts()[2], painted.iter().filter(|&&id| id == 2).count());
        w.finish(false);
        w.redraw().unwrap();
        w.undo(false);
        assert!(w.e.record.labels.iter().all(|&x| x == 0));
        w.undo(true);
        assert_eq!(painted, w.e.record.labels);
        w.redraw().unwrap();
        w.reveal(2);
        w.controls.overlay_only = true;
        let base = w.overlay_base().unwrap();
        let mut flashed = base.clone();
        w.flash_pixels(&mut flashed);
        assert!(flashed != base);
        assert!(base == w.overlay_base().unwrap());
        let mut pair = Vec::new();
        let stride = super::SIZE as usize * 4;
        for (a, b) in flashed.chunks_exact(stride).zip(base.chunks_exact(stride)) {
            pair.extend_from_slice(a);
            pair.extend_from_slice(b);
        }
        for pixel in pair.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        image::save_buffer(
            model_core::project::workdir()
                .unwrap()
                .join("region-flash.png"),
            &pair,
            super::SIZE * 2,
            super::SIZE,
            image::ColorType::Rgba8,
        )
        .unwrap();
        w.brushing = true;
        w.down([0., 0.26], false, false);
        assert!(w.flash.is_none() && w.label == 2 && w.stroke.is_some());
        w.finish(true);
        assert_eq!(painted, w.e.record.labels);
        w.resize_grid(1280);
        assert!(!w.current_view());
        w.redraw().unwrap();
        assert_eq!(w.depth.len(), 1280 * 1280);
        w.controls.overlay_only = true;
        let mut hd = w.overlay_base().unwrap();
        assert!(hd.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        for pixel in hd.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        image::save_buffer(
            model_core::project::workdir()
                .unwrap()
                .join("partition-hd.png"),
            &hd,
            1280,
            1280,
            image::ColorType::Rgba8,
        )
        .unwrap();
        w.mirror = false;
        w.label = 3;
        let y = 640usize;
        let x = w.depth[y * 1280..(y + 1) * 1280]
            .iter()
            .position(|&z| z > 0.)
            .unwrap();
        let outside = [(x as f32 - 1.5) / 640. - 1., -0.5 / 640.];
        assert!(w.hit(outside).is_none());
        w.begin_stroke(outside);
        assert!(w.stroke.is_some() && w.e.record.labels.contains(&3));
        w.redraw().unwrap();
        w.finish(true);
        assert_eq!(painted, w.e.record.labels);
        w.zoom_at(2., [0., 0.]);
        assert!(!w.current_view());
        w.redraw().unwrap();
        assert!(w.current_view());
    }
    #[test]
    fn partition_camera_matches_edit_controls() {
        let next = StudioPrototype::view_zoom(1., 32.);
        let cursor = [0.36, -0.22];
        let pan = [-0.1, 0.2];
        let offset = zoom_pan(pan, cursor, next);
        for i in 0..2 {
            assert!(((cursor[i] - pan[i]) * next + offset[i] - cursor[i]).abs() < 1e-6);
        }
        assert_eq!(StudioPrototype::view_zoom(1., -1000.), 0.45);
        assert_eq!(StudioPrototype::view_zoom(15., 32.), 15.);
        let (yaw, pitch) = StudioPrototype::orbit_angles(0., 0., 10., 200.);
        assert!(yaw < 0.);
        assert_eq!(pitch, 1.2);
    }
}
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

fn viewport(w: &Workspace, edge: f32, cx: &Cx) -> AnyElement {
    let rect = Rc::new(Cell::new(Bounds::default()));
    let layout = rect.clone();
    let down = rect.clone();
    let scroll = rect.clone();
    let release = rect.clone();
    let outside = rect.clone();
    let owner = cx.weak_entity();
    let mut view = div().relative().size(px(edge)).overflow_hidden();
    if let Some(image) = &w.image {
        // Translate the composited model and fences until release, then refresh depth once.
        let origin = w.pan_origin.unwrap_or(w.pan);
        view = view.child(
            img(ImageSource::Render(image.clone()))
                .absolute()
                .left(px((w.pan[0] - origin[0]) * edge * 0.5))
                .top(px((origin[1] - w.pan[1]) * edge * 0.5))
                .size_full()
                .object_fit(ObjectFit::Fill),
        );
    }
    if w.controls.display.is_some() || w.controls.overlay_only {
        view = view.child(w.motion_layer(edge));
    }
    if w.brushing && w.gesture.hover && w.controls.edit.is_none() && !w.gesture.dragging {
        let [x, y] = w.controls.cursor;
        let radius = w.brush * edge / SIZE as f32;
        view = view.cursor_crosshair().child(
            div()
                .absolute()
                .left(px((x + 1.) * edge * 0.5 - radius))
                .top(px((1. - y) * edge * 0.5 - radius))
                .size(px(2. * radius))
                .rounded_full()
                .border_2()
                .border_color(palette::fg()),
        );
    }
    view.id("partition-viewport")
        .on_hover(cx.listener(|s, inside: &bool, _, cx| {
            if !*inside && let Some(w) = s.partition.as_mut() {
                w.leave_hover();
                cx.notify();
            }
        }))
        .child(
            canvas(
                move |b, _, _| layout.set(b),
                move |b, _, window, _| drag_ui::listen(owner, b, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, ev: &MouseDownEvent, window, cx| {
                let focused = s.focus.is_focused(window);
                s.focus.focus(window, cx);
                if let Some(w) = s.partition.as_mut() {
                    w.down(
                        coordinates(down.get(), ev.position),
                        ev.modifiers.control,
                        ev.modifiers.shift,
                    );
                    w.trace_input(&format!(
                        "left-down focus_before={focused} shift={} ctrl={}",
                        ev.modifiers.shift, ev.modifiers.control
                    ));
                    cx.notify();
                }
            }),
        )
        .on_scroll(cx.listener(move |s, ev: &ScrollEvent, _, cx| {
            if let Some(w) = s.partition.as_mut() {
                if w.stroke.is_some() {
                    w.finish(false);
                }
                let delta = StudioPrototype::wheel_delta(ev);
                if w.controls.edit.is_some() {
                    w.wheel_angle(delta)
                } else {
                    let next = StudioPrototype::view_zoom(w.zoom, delta);
                    w.zoom_at(next, coordinates(scroll.get(), ev.position));
                }
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_mouse_move(cx.listener(move |s, ev: &MouseMoveEvent, _, cx| {
            let Some(w) = s.partition.as_mut() else {
                return;
            };
            if w.pan_origin.is_some() || w.gesture.start.is_some() || w.controls.edit.is_some() {
                return;
            }
            w.controls.cursor = coordinates(rect.get(), ev.position);
            if w.brushing {
                w.gesture.hover = true;
                cx.notify();
            }
            let Some(old) = w.last else {
                if ev.pressed_button == Some(MouseButton::Left) {
                    w.trace_input("move-left");
                }
                return;
            };
            if ev.pressed_button != Some(MouseButton::Left) {
                w.trace_input("end:move-without-left");
                w.finish(false);
                return;
            }
            let xy = w.controls.cursor;
            let dx = xy[0] - old[0];
            let dy = xy[1] - old[1];
            let px_dx = dx * f32::from(rect.get().size.width) * 0.5;
            let px_dy = -dy * f32::from(rect.get().size.height) * 0.5;
            if w.pending_click && px_dx.hypot(px_dy) < 3. {
                w.trace_input("move-left");
                return;
            }
            w.pending_click = false;
            w.last = Some(xy);
            if w.stroke.is_some() {
                let steps = (dx.hypot(dy) * SIZE as f32 / w.brush).ceil().clamp(1., 32.) as usize;
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    w.paint([old[0] + t * dx, old[1] + t * dy]);
                }
            } else {
                // The preview rotates the mesh, whereas the main viewport orbits the camera.
                let (yaw, pitch) = StudioPrototype::orbit_angles(-w.yaw, w.pitch, px_dx, px_dy);
                w.yaw = -yaw;
                w.pitch = pitch;
            }
            if w.stroke.is_none() {
                w.dirty = true;
            }
            cx.notify();
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |s, ev: &MouseUpEvent, _, cx| {
                if let Some(w) = s.partition.as_mut() {
                    let b = release.get();
                    w.release_drag(coordinates(b, ev.position), f32::from(b.size.width), true);
                    cx.notify();
                }
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |s, ev: &MouseUpEvent, _, cx| {
                if let Some(w) = s.partition.as_mut()
                    && w.last.is_some()
                {
                    let b = outside.get();
                    w.release_drag(coordinates(b, ev.position), f32::from(b.size.width), false);
                    cx.notify();
                }
            }),
        )
        .on_mouse_down_out(cx.listener(|s, ev: &MouseDownEvent, _, cx| {
            if ev.button != MouseButton::Right {
                return;
            }
            if let Some(w) = s.partition.as_mut()
                && w.last.is_some()
            {
                w.trace_input("end:right-click-outside");
                w.finish(true);
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|s, _, _, cx| {
                if let Some(w) = s.partition.as_mut() {
                    w.trace_input("end:right-click");
                    w.finish(true);
                    cx.notify();
                }
            }),
        )
        .into_any_element()
}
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

pub fn panel(s: &mut StudioPrototype, window: &mut Window, cx: &mut Cx) -> AnyElement {
    if s.model_open_rx.is_some() {
        return session::message("正在校验分区并重新计算绑定…");
    }
    if s.partition.as_ref().unwrap().prompt != 0 {
        return session::prompt(s, cx);
    }
    let drawer = drawer_rect(s);
    s.sync_partition_view(window);
    let edge = s.image_rect.map_or(256., |(_, _, width, height)| {
        (width - 252.).min(height - 44.).max(64.)
    });
    let w = s.partition.as_mut().unwrap();
    if let Some(count) = w.recognizing {
        // Do not mount any editing controls, keyboard handlers or viewport listeners while busy.
        let mut layer = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(palette::bg());
        if let Some(image) = &w.image {
            layer = layer.child(
                img(ImageSource::Render(image.clone()))
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .opacity(0.3),
            );
        }
        return layer
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(palette::border())
                    .bg(palette::panel())
                    .p_4()
                    .text_color(palette::fg())
                    .text_size(px(13.))
                    .child("正在自动识别身体分区…")
                    .child(
                        div()
                            .text_color(palette::muted())
                            .text_size(px(12.))
                            .child(format!("正在处理 {count} 个身体顶点，请稍候")),
                    ),
            )
            .into_any_element();
    }
    if let Some(ticket) = w.flash
        && !w.flash_scheduled
    {
        w.flash_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |s, cx| {
                if let Some(w) = s.partition.as_mut()
                    && w.flash == Some(ticket)
                {
                    w.flash = None;
                    w.controls.overlay_only = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    if w.gpu.is_some() {
        if w.pan_origin.is_none()
            && w.stroke.is_none()
            && w.controls.edit.is_none()
            && w.gesture.start.is_none()
        {
            let orbit = w.last.is_some() && !w.pending_click;
            let side = super::partition_gpu::resolution(edge, window.scale_factor(), orbit);
            w.resize_grid(side);
        }
        if w.motion.base && w.last.is_some() && w.controls.edit.is_some() {
            w.motion_frame();
            if w.controls.overlay_only {
                window.request_animation_frame();
            }
        } else if w.pan_origin.is_none() && (w.dirty || w.controls.overlay_only) {
            if w.dirty && !w.gesture.dragging && w.controls.edit.is_none() {
                w.controls.overlay_only = false;
            }
            w.dirty = false;
            match w.redraw() {
                Ok(img) => {
                    if w.controls.overlay_only {
                        window.request_animation_frame();
                    }
                    if let Some(old) = w.image.replace(img) {
                        let _ = window.drop_image(old);
                    }
                }
                Err(e) => w.e.note = e.to_string(),
            }
        }
    }
    let counts = w.counts();
    let side = |id: &'static str| {
        div()
            .id(id)
            .w(px(248.))
            .flex_shrink_0()
            .h_full()
            .bg(palette::panel())
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
    };
    let mut right = div()
        .id("partition-settings")
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(
            row()
                .child(session::action(cx, "自动识别", 1))
                .child(button(cx, "撤销", false, |w| w.undo(false)))
                .child(button(cx, "恢复", false, |w| w.undo(true))),
        )
        .child(w.angle_control(cx))
        .child(button(cx, "删除围栏", false, |w| w.ring_key("x")))
        .child(row().child(button(cx, "左右镜像", w.mirror, |w| w.mirror ^= true)))
        .child(
            row()
                .child("对称面")
                .child(button(cx, "X−", false, |w| {
                    w.mark();
                    w.e.record.symmetry -= w.span * 0.002;
                }))
                .child(button(cx, "X+", false, |w| {
                    w.mark();
                    w.e.record.symmetry += w.span * 0.002;
                }))
                .child(format!("{:.3}", w.e.record.symmetry)),
        );
    right = right
        .child("按住键 + 左拖 · G 移动 · S 新建或缩放 · R 倾斜 · X 移除")
        .child(button(
            cx,
            if w.brushing {
                "笔刷 · 已开启"
            } else {
                "笔刷"
            },
            w.brushing,
            |w| {
                w.finish(false);
                w.brushing ^= true;
            },
        ));
    if w.brushing {
        right = right
            .child(
                row()
                    .child(button(cx, "缩小", false, |w| {
                        w.brush = (w.brush - 4.).max(2.)
                    }))
                    .child(format!("{} px", w.brush))
                    .child(button(cx, "扩大", false, |w| {
                        w.brush = (w.brush + 4.).min(100.)
                    })),
            )
            .child({
                let name = |id: u8| BodyRegion::ROWS[id as usize - 1].1;
                let other = mirror_label(w.label);
                if w.mirror && other != w.label {
                    format!(
                        "左键涂抹 · {} / {}",
                        name(w.label.min(other)),
                        name(w.label.max(other))
                    )
                } else {
                    format!("左键涂抹 · {}", name(w.label))
                }
            });
    }
    right = right.child(format!(
        "身体区域    {} / 15",
        counts[1..].iter().filter(|&&n| n > 0).count()
    ));
    let mut regions = div()
        .id("partition-regions")
        .flex()
        .flex_col()
        .gap_2()
        .min_h(px(144.))
        .flex_1()
        .overflow_y_scroll()
        .track_scroll(&w.regions);
    for (j, (_, name)) in BodyRegion::ROWS.iter().enumerate() {
        let id = (j + 1) as u8;
        regions = regions.child(row().child(session::region_eye(w, id, cx)).child(button(
            cx,
            format!("{name}    {}", counts[j + 1]),
            paired(id, w.label, w.mirror),
            move |w| w.reveal(id),
        )));
    }
    right = right.child(regions);
    if w.gpu.is_some() {
        right = right.child(button(cx, "将点选对象指定为身体", false, |w| {
            if let Some(i) = w.active {
                w.mark();
                let node = w.e.parts[i].source_node;
                let next = !w.e.record.body[i];
                for (j, p) in w.e.parts.iter().enumerate() {
                    if p.source_node == node {
                        w.e.record.body[j] = next;
                    }
                }
                w.select_body();
            }
        }));
    }
    let right = side("partition-tools")
        .child(
            row()
                .child(div().flex_1().child("身体分区"))
                .child(session::action(cx, "关闭", 2)),
        )
        .child(right)
        .child(format!("未分区 {}", counts[0]))
        .child(w.e.note.clone())
        .child(session::action(cx, "确认并重新计算绑定", 3))
        .child(session::action(cx, "放弃修改", 2));
    if let Some(rect) = drawer {
        return div()
            .absolute()
            .right_0()
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .occlude()
            .overflow_hidden()
            .text_color(palette::fg())
            .text_size(px(12.))
            .child(right)
            .into_any_element();
    }
    if w.gpu.is_none() {
        return div().into_any_element();
    }
    let middle = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(viewport(w, edge, cx))
        .child(
            row()
                .child(button(cx, "−", false, |w| {
                    w.zoom_at(StudioPrototype::view_zoom(w.zoom, -50.), [0.; 2])
                }))
                .child(button(cx, "适配", false, |w| {
                    w.zoom = 1.;
                    w.pan = [0.; 2];
                }))
                .child(button(cx, "+", false, |w| {
                    w.zoom_at(StudioPrototype::view_zoom(w.zoom, 62.5), [0.; 2])
                }))
                .child(if w.brushing {
                    "左键涂抹 · Ctrl 旋转 · Shift 平移"
                } else {
                    "左键旋转 · Shift 平移 · 滚轮缩放"
                }),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(palette::bg())
        .text_color(palette::fg())
        .text_size(px(12.))
        .child(div().flex().flex_1().min_h_0().child(middle).child(right))
        .into_any_element()
}
