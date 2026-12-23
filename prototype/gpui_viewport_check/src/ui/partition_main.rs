//! Edit-mode partition tools share the scene renderer, camera and visibility.
use super::*;
use crate::{
    app::native_viewport::OverlayCutout,
    render::{
        CameraState, RenderCommand,
        service::{PartitionDepth, PartitionLine},
    },
};
use glam::{Mat4, Vec2};
use std::{sync::mpsc, time::Instant};

#[derive(Default)]
pub(super) struct MainView {
    projection: Mat4,
    inverse: Mat4,
    pub(super) ready: bool,
    size: [u32; 2],
    screen: Vec2,
    camera: Option<(CameraState, f32)>,
    requested: Option<mpsc::Receiver<PartitionDepth>>,
    refreshed: Option<Instant>,
    labels: Vec<u8>,
    lines: Vec<PartitionLine>,
    flash: Option<Instant>,
    click: Option<[f32; 2]>,
}
impl MainView {
    pub(super) fn project(&self, p: Vec3) -> Vec3 {
        self.projection.project_point3(Vec3::new(p.x, p.z, -p.y))
    }
    pub(super) fn unproject(&self, xy: [f32; 2], z: f32) -> Vec3 {
        let p = self.inverse.project_point3(Vec3::new(xy[0], xy[1], z));
        Vec3::new(p.x, -p.z, p.y)
    }
}
pub(crate) fn modal(s: &StudioPrototype) -> bool {
    s.partition.as_ref().is_some_and(|w| {
        w.gpu.is_some() || w.prompt != 0 || w.recognizing.is_some() || s.model_open_rx.is_some()
    })
}
pub(crate) fn drawer_rect(s: &StudioPrototype) -> Option<OverlayCutout> {
    if s.partition.as_ref()?.gpu.is_some() {
        return None;
    }
    let (_, _, w, h) = s.image_rect?;
    let y = crate::render::gizmo_panel_rect(w, h).3.min(h * 0.25);
    Some(OverlayCutout {
        x: (w - 248.).max(0.),
        y,
        width: w.min(248.),
        height: h - y,
    })
}
impl Workspace {
    pub(super) fn grid_size(&self) -> [i32; 2] {
        self.gpu
            .as_ref()
            .map_or(self.main.size.map(|x| x as i32), |g| [g.side as i32; 2])
    }
    pub(super) fn screen_scale(&self) -> Vec2 {
        if self.gpu.is_some() {
            Vec2::splat(SIZE as f32)
        } else {
            self.main.screen
        }
    }
    fn lines(&self) -> Vec<PartitionLine> {
        let mut lines = Vec::new();
        let mut ellipse = |width, color, point: &dyn Fn(f32, f32) -> Vec2| {
            let mut a = point(1., 0.);
            for i in 1..=96 {
                let (s, c) = (i as f32 * std::f32::consts::TAU / 96.).sin_cos();
                let b = point(c, s);
                if a.is_finite() && b.is_finite() {
                    lines.push(PartitionLine {
                        a: a.to_array(),
                        b: b.to_array(),
                        color,
                        width,
                    });
                }
                a = b;
            }
        };
        // Viewport annotations use fixed cyan/gold to distinguish mirrored and selected rings.
        let anim = &self.controls.animation;
        for (ring, ghost) in [
            (anim.ghost.as_ref(), true),
            (self.controls.display.as_ref(), false),
        ] {
            let Some(r) = ring else { continue };
            if ghost && anim.opacity <= 0. {
                continue;
            }
            let (u, v, _) = r.axes();
            let center = Vec3::from_array(r.center);
            let at = |c: f32, s: f32| {
                self.project(center + u * (r.radii[0] * c) + v * (r.radii[1] * s))
                    .truncate()
            };
            if ghost {
                ellipse(2., [0.2, 0.82, 1., anim.opacity * 0.7], &at);
            } else if self.controls.selected {
                ellipse(6., [1., 0.84, 0.12, 0.32], &at);
                ellipse(3., [1., 0.9, 0.15, 1.], &at);
            } else {
                ellipse(3., [0.3, 0.8, 1., 1.], &at);
            }
        }
        if self.brushing
            && self.gesture.hover
            && self.controls.edit.is_none()
            && self.gesture.start.is_none()
        {
            ellipse(1.4, [1., 1., 1., 0.95], &|c, s| {
                Vec2::from_array(self.controls.cursor)
                    + Vec2::new(c, s) * 2. * self.brush / self.main.screen
            });
        }
        lines
    }
    fn patch(&mut self) -> (usize, Vec<u32>) {
        let labels = &self.e.record.labels;
        let old = &self.main.labels;
        let (start, end) = if old.len() != labels.len() {
            (0, labels.len())
        } else {
            if old == labels {
                return (0, Vec::new());
            }
            let start = old.iter().zip(labels).position(|(a, b)| a != b).unwrap();
            let end = old.iter().zip(labels).rposition(|(a, b)| a != b).unwrap() + 1;
            (start, end)
        };
        let words = (start..end)
            .map(|i| {
                if self.e.selected(i) {
                    1 | (label_bit(labels[i]) << 1)
                } else {
                    0
                }
            })
            .collect();
        self.main.labels.clone_from(labels);
        (start, words)
    }
    pub(crate) fn partition_wheel(&mut self, delta: f32) -> bool {
        if self.controls.edit.is_some() {
            self.wheel_angle(delta);
            true
        } else {
            self.last.is_some()
        }
    }
    fn brush_move(&mut self, xy: [f32; 2]) {
        let Some(old) = self.last.replace(xy) else {
            return;
        };
        let delta = Vec2::from_array(xy) - Vec2::from_array(old);
        let steps = ((delta * self.main.screen).length() / self.brush)
            .ceil()
            .clamp(1., 64.) as usize;
        for i in 1..=steps {
            self.paint((Vec2::from_array(old) + delta * (i as f32 / steps as f32)).to_array());
        }
    }
}
fn label_bit(id: u8) -> u32 {
    if id == 0 {
        0
    } else {
        BodyRegion::ROWS[id as usize - 1].0.bit()
    }
}
impl StudioPrototype {
    pub(crate) fn close_partition(&mut self) {
        if let Some(w) = self.partition.take()
            && w.gpu.is_none()
        {
            self.drag_origin = None;
            self.regions.colored = w.previous_colors;
            let _ = self.render_command_tx.send(RenderCommand::PartitionView {
                patch: None,
                lines: vec![],
                depth: None,
            });
            self.flash_region(0);
        }
    }
    pub(super) fn sync_partition_view(&mut self, window: &mut Window) {
        let Some((_, _, width, height)) = self.image_rect else {
            return;
        };
        let Some(w) = self.partition.as_mut().filter(|w| w.gpu.is_none()) else {
            return;
        };
        let (Ok(camera), Ok(aspect), Ok(hidden)) = (
            self.camera.lock(),
            self.viewport_aspect.lock(),
            self.hidden_parts.lock(),
        ) else {
            return;
        };
        let (camera, aspect, hidden) = (*camera, *aspect, hidden.clone());
        let changed = w.main.camera != Some((camera, aspect))
            || w.hidden_regions != self.regions.hidden
            || w.e
                .parts
                .iter()
                .enumerate()
                .any(|(i, p)| w.visible[i] == hidden.contains(&p.node));
        w.main.screen = Vec2::new(width, height).max(Vec2::ONE);
        if changed {
            w.import_visibility(&hidden, self.regions.hidden);
            w.main.camera = Some((camera, aspect));
            let center = Vec3::new(w.center.x, w.center.z, -w.center.y);
            w.main.projection = crate::render::camera::compute_view_projection_aspect(
                camera,
                center,
                w.span * 0.5,
                aspect,
            );
            w.main.inverse = w.main.projection.inverse();
            w.main.ready = false;
            w.main.requested = None;
            w.main.refreshed = Some(Instant::now());
        }
        if let Some(rx) = &w.main.requested {
            match rx.try_recv() {
                Ok(frame) => {
                    w.main.requested = None;
                    if frame.camera == camera
                        && (frame.aspect - aspect).abs() < 0.0001
                        && frame.hidden == hidden
                    {
                        w.main.projection = frame.projection;
                        w.main.inverse = frame.projection.inverse();
                        w.main.size = frame.size;
                        w.depth = frame.values;
                        w.main.ready = true;
                        w.rebuild_projection();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    w.main.requested = None;
                    w.e.note = "主视口拾取暂不可用".into();
                }
                _ => {}
            }
        }
        if w.main.ready && !w.current_view() {
            w.rebuild_projection();
        }
        let mut depth = None;
        if !w.main.ready {
            if w.main.requested.is_none()
                && self.drag_origin.is_none()
                && w.main
                    .refreshed
                    .is_none_or(|t| t.elapsed().as_millis() >= 35)
            {
                let (tx, rx) = mpsc::channel();
                depth = Some(tx);
                w.main.requested = Some(rx);
            }
            window.request_animation_frame();
        }
        if w.main.flash != w.flash {
            w.main.flash = w.flash;
            let flash = if w.flash.is_some() {
                label_bit(w.label)
                    | if w.mirror {
                        label_bit(mirror_label(w.label))
                    } else {
                        0
                    }
            } else {
                0
            };
            let _ = self.render_command_tx.send(RenderCommand::Regions {
                hidden: self.regions.hidden,
                flash: flash & !self.regions.hidden,
                colored: self.regions.colored,
            });
        }
        if w.last.is_some() && w.controls.edit.is_some() {
            w.motion.base = true;
            w.motion_frame();
        } else {
            w.controls.overlay_only = false;
            w.render_rings(&mut []);
        }
        if w.controls.overlay_only {
            window.request_animation_frame();
        }
        let patch = w.patch();
        let lines = w.lines();
        w.dirty = false;
        // Hidden-region boundaries can move when labels are replaced or undone.
        if w.hidden_regions != 0 && !patch.1.is_empty() && depth.is_none() {
            w.main.ready = false;
            w.main.requested = None;
            window.request_animation_frame();
        }
        if !patch.1.is_empty() || lines != w.main.lines || depth.is_some() {
            w.main.lines.clone_from(&lines);
            let _ = self.render_command_tx.send(RenderCommand::PartitionView {
                patch: Some(patch),
                lines,
                depth,
            });
        }
    }
    pub(crate) fn partition_pointer(
        &mut self,
        p: Point<Pixels>,
        phase: &str,
        ctrl: bool,
        shift: bool,
        left: bool,
    ) -> bool {
        if self.partition.is_none() {
            return false;
        }
        if modal(self) {
            return true;
        }
        let Some((x, y, width, height)) = self.image_rect else {
            return true;
        };
        let local = Vec2::new(f32::from(p.x) - x, f32::from(p.y) - y);
        let xy = [2. * local.x / width - 1., 1. - 2. * local.y / height];
        let inside = xy.iter().all(|v| v.abs() <= 1.)
            && !drawer_rect(self).is_some_and(|r| local.x >= r.x && local.y >= r.y);
        let w = self.partition.as_mut().unwrap();
        if phase == "cancel" {
            w.finish(true);
            w.main.click = None;
            self.drag_origin = None;
            return true;
        }
        if phase == "down" {
            w.blur_angle();
            w.main.click = None;
            if !inside {
                return true;
            }
            if self.regions.hidden != w.hidden_regions
                || self.hidden_parts.lock().is_ok_and(|hidden| {
                    w.e.parts
                        .iter()
                        .enumerate()
                        .any(|(i, p)| w.visible[i] == hidden.contains(&p.node))
                })
            {
                return true;
            }
            if !shift && (w.gesture.held || w.gesture.transform.is_some() || w.brushing && !ctrl) {
                if w.current_view()
                    && self
                        .camera
                        .lock()
                        .is_ok_and(|c| w.main.camera.is_some_and(|(cam, _)| cam == *c))
                {
                    w.down(xy, ctrl, false);
                } else {
                    w.e.note = "视角更新中，请稍后起笔".into();
                }
                return true;
            }
            if !shift && !ctrl {
                w.main.click = Some(xy);
            }
            return false;
        }
        if phase == "up" {
            if w.stroke.is_some() {
                w.brush_move(xy);
            }
            if w.last.is_some() {
                w.release_drag(xy, height, inside);
            } else if w.main.click.take().is_some() && inside && w.current_view() {
                w.click_surface(xy);
            }
            self.drag_origin = None;
            return true;
        }
        if w.main.click.is_some_and(|start| {
            ((Vec2::from_array(start) - Vec2::from_array(xy)) * w.main.screen).length() > 6.
        }) {
            w.main.click = None;
        }
        w.gesture.hover = inside;
        w.controls.cursor = xy;
        if w.last.is_some() {
            if left && w.stroke.is_some() {
                w.brush_move(xy);
            } else {
                w.drag_at(xy, height, left);
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{CameraState, MainView, Vec3};
    #[test]
    fn shared_projection_preserves_sha_points() {
        for orthographic in [false, true] {
            for aspect in [0.7, 1.6] {
                let camera = CameraState {
                    orthographic,
                    yaw: 0.41,
                    pitch: -0.32,
                    pan_x: 0.08,
                    pan_y: -0.12,
                    zoom: 1.8,
                };
                let projection = crate::render::camera::compute_view_projection_aspect(
                    camera,
                    Vec3::ZERO,
                    1.,
                    aspect,
                );
                let view = MainView {
                    projection,
                    inverse: projection.inverse(),
                    ..Default::default()
                };
                let p = Vec3::new(0.11, 0.05, -0.17);
                let q = view.project(p);
                assert!(view.unproject([q.x, q.y], q.z).distance(p) < 0.0001);
            }
        }
    }
}
