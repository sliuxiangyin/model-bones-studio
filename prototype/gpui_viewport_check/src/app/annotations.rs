//! Edit-mode body + face annotation adjustment: state sync, marker picking,
//! dragging (body plane + wheel depth, face skin snapping), reset/discard and
//! the save → full-chain regenerate job.

use std::sync::mpsc;

use glam::{Mat4, Vec3, Vec4};
use gpui_kit::*;

use crate::annotation::AnnotationSet;
use crate::app::{AppMode, StudioPrototype};
use crate::config::{HEIGHT, WIDTH};
use crate::render::{
    AnnotationOverlayState, FaceSnapMesh, compute_view_projection_aspect, project_to_screen_size,
};

pub(crate) enum AnnotationJobEvent {
    Progress(String),
    Done(Result<String, String>),
}

/// In-flight marker drag. The plane passes through the marker position at drag
/// start and is perpendicular to the camera forward axis; wheel scrolling for
/// body markers moves that plane along the axis (depth).
pub(crate) struct AnnotationDrag {
    pub(crate) key: String,
    pub(crate) set: AnnotationSet,
    pub(crate) plane_point: Vec3,
    pub(crate) axis: Vec3,
    pub(crate) start_position: Vec3,
    pub(crate) start_edited: bool,
}

fn unproject(inverse: Mat4, x_ndc: f32, y_ndc: f32, z_ndc: f32) -> Vec3 {
    let point = inverse * Vec4::new(x_ndc, y_ndc, z_ndc, 1.0);
    point.truncate() / point.w
}

/// Nearest ray hit on the head-shell triangle mesh (scene space).
fn raycast_shell(mesh: &FaceSnapMesh, origin: Vec3, direction: Vec3) -> Option<Vec3> {
    let mut best: Option<(f32, Vec3)> = None;
    for tri in &mesh.triangles {
        let (Some(&a), Some(&b), Some(&c)) = (
            mesh.positions.get(tri[0] as usize),
            mesh.positions.get(tri[1] as usize),
            mesh.positions.get(tri[2] as usize),
        ) else {
            continue;
        };
        let edge1 = b - a;
        let edge2 = c - a;
        let pvec = direction.cross(edge2);
        let det = edge1.dot(pvec);
        if det.abs() < 1e-9 {
            continue;
        }
        let inv = 1.0 / det;
        let tvec = origin - a;
        let u = tvec.dot(pvec) * inv;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let qvec = tvec.cross(edge1);
        let v = direction.dot(qvec) * inv;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let t = edge2.dot(qvec) * inv;
        if t > 1e-4 && best.as_ref().is_none_or(|(best_t, _)| t < *best_t) {
            best = Some((t, origin + direction * t));
        }
    }
    best.map(|(_, hit)| hit)
}

impl StudioPrototype {
    pub(crate) fn annotation_state(&self) -> AnnotationOverlayState {
        self.annotation_overlay
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub(crate) fn annotation_busy(&self) -> bool {
        self.annotation_job_rx.is_some()
    }

    /// Called once per render before the panels: publishes edit/pose marker
    /// visibility, initializes the saved baseline and cancels a stale drag.
    pub(crate) fn sync_annotation_state(&mut self) {
        let visible = self.annotation_adjust_active && self.app_mode == AppMode::Edit && self.sculpt_camera.is_none();
        let mut cancel_drag = false;
        {
            let Ok(mut state) = self.annotation_overlay.lock() else { return };
            if state.loaded && self.annotation_saved.is_none() {
                self.annotation_saved = Some(state.points.clone());
            }
            let mut changed = false;
            if state.visible != visible {
                state.visible = visible;
                changed = true;
            }
            if !visible {
                if state.hover.take().is_some() {
                    changed = true;
                }
                if self.annotation_drag.is_some() {
                    cancel_drag = true;
                }
            }
            if changed {
                state.touch();
            }
        }
        if cancel_drag {
            self.cancel_annotation_drag();
        }
    }

    pub(crate) fn cancel_annotation_drag(&mut self) {
        let Some(drag) = self.annotation_drag.take() else { return };
        if let Ok(mut state) = self.annotation_overlay.lock() {
            if let Some(point) = state.find_mut(&drag.key) {
                point.position = drag.start_position;
                point.edited = drag.start_edited;
            }
            state.touch();
        }
    }

    /// Count changed markers per set relative to the saved baseline.
    pub(crate) fn annotation_changed_counts(&self) -> (usize, usize) {
        let Some(saved) = &self.annotation_saved else { return (0, 0) };
        let Ok(state) = self.annotation_overlay.lock() else { return (0, 0) };
        let (mut body, mut face) = (0, 0);
        for point in &state.points {
            let Some(base) = saved.iter().find(|candidate| candidate.key == point.key) else { continue };
            if (point.position - base.position).length_squared() > 1e-12 || point.edited != base.edited {
                match point.set {
                    AnnotationSet::Body => body += 1,
                    AnnotationSet::Face => face += 1,
                }
            }
        }
        (body, face)
    }

    pub(crate) fn annotation_dirty(&self) -> bool {
        let (body, face) = self.annotation_changed_counts();
        body > 0 || face > 0
    }

    pub(crate) fn begin_adjustment(&mut self) {
        self.annotation_adjust_active = true;
        self.annotation_note.clear();
        self.drag_origin = None;
        self.pending_pick = None;
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.show_body = true;
            state.show_face = true;
            state.touch();
        }
        self.sync_annotation_state();
        self.record_annotations();
    }

    pub(crate) fn finish_adjustment(&mut self) {
        self.annotation_drag = None;
        self.annotation_adjust_active = false;
        self.annotation_confirm_close = false;
        self.annotation_expanded = false;
        self.history.clear_annotations();
        self.annotation_note.clear();
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.visible = false;
            state.hover = None;
            state.selected = None;
            state.touch();
        }
    }

    pub(crate) fn request_annotation_close(&mut self) -> bool {
        if self.annotation_busy() { return false; }
        self.cancel_annotation_drag();
        if self.annotation_dirty() {
            self.annotation_expanded = true;
            self.annotation_confirm_close = true;
            return false;
        }
        self.finish_adjustment();
        true
    }

    pub(crate) fn annotation_toggle_visible_set(&mut self, set: AnnotationSet) {
        if let Ok(mut state) = self.annotation_overlay.lock() {
            match set {
                AnnotationSet::Body => state.show_body = !state.show_body,
                AnnotationSet::Face => state.show_face = !state.show_face,
            }
            state.hover = None;
            state.touch();
        }
    }

    pub(crate) fn annotation_reset_selected(&mut self, cx: &mut Context<Self>) {
        if self.annotation_busy() {
            return;
        }
        let Some(key) = self.annotation_state().selected else { return };
        if let Ok(mut state) = self.annotation_overlay.lock() {
            if let Some(point) = state.find_mut(&key) {
                point.position = point.auto_position;
                point.edited = false;
            }
            state.touch();
        }
        cx.notify();
    }

    pub(crate) fn annotation_reset_all(&mut self, cx: &mut Context<Self>) {
        if self.annotation_busy() {
            return;
        }
        if let Ok(mut state) = self.annotation_overlay.lock() {
            for point in &mut state.points {
                point.position = point.auto_position;
                point.edited = false;
            }
            state.touch();
        }
        self.annotation_note = "已把全部标记恢复到自动标注值（尚未保存）".into();
        cx.notify();
    }

    pub(crate) fn annotation_discard(&mut self, cx: &mut Context<Self>) {
        if self.annotation_busy() {
            self.annotation_note = "正在保存并重算，无法放弃".into();
            cx.notify();
            return;
        }
        if let Some(saved) = &self.annotation_saved
            && let Ok(mut state) = self.annotation_overlay.lock() {
            state.points.clone_from(saved);
        }
        self.finish_adjustment();
        cx.notify();
    }

    pub(crate) fn annotation_key(&mut self, key: &str) -> bool {
        if !self.annotation_adjust_active || self.app_mode != AppMode::Edit {
            return false;
        }
        let key = key.to_ascii_lowercase();
        if key == "escape" || key == "esc" || key == "\u{1b}" {
            if self.annotation_drag.is_some() {
                self.cancel_annotation_drag();
                self.annotation_note = "已取消当前拖动".into();
                return true;
            }
            if let Ok(mut state) = self.annotation_overlay.lock() {
                if state.selected.take().is_some() | state.hover.take().is_some() {
                    state.touch();
                }
            }
            return true;
        }
        false
    }

    fn annotation_view_projection(&self) -> Option<Mat4> {
        let rig = self.shared_rig.get()?;
        let camera = *self.camera.lock().ok()?;
        let aspect = self.viewport_aspect.lock().map(|guard| *guard).unwrap_or(1.0);
        Some(compute_view_projection_aspect(camera, rig.center, rig.radius, aspect))
    }

    fn annotation_pick(&self, position: Point<Pixels>, state: &AnnotationOverlayState) -> Option<String> {
        let (x0, y0, panel_w, panel_h) = self.image_rect?;
        let _ = self.image_pixel(position)?;
        let view_projection = self.annotation_view_projection()?;
        let click_x = position.x.as_f32();
        let click_y = position.y.as_f32();
        let mut best: Option<(f32, String)> = None;
        for point in &state.points {
            if !state.visible_for(point) {
                continue;
            }
            let scene = Vec3::new(point.position.x, point.position.z, -point.position.y);
            let Some((sx, sy, _)) = project_to_screen_size(scene, view_projection, WIDTH, HEIGHT) else {
                continue;
            };
            let px = x0 + sx as f32 / WIDTH as f32 * panel_w;
            let py = y0 + sy as f32 / HEIGHT as f32 * panel_h;
            let distance = ((px - click_x).powi(2) + (py - click_y).powi(2)).sqrt();
            let limit = if point.set == AnnotationSet::Face { 15.0 } else { 18.0 };
            if distance > limit {
                continue;
            }
            // Slight face bias: face dots are small and often sit inside a body ring.
            let score = distance - if point.set == AnnotationSet::Face { 3.0 } else { 0.0 };
            if best.as_ref().is_none_or(|(best_score, _)| score < *best_score) {
                best = Some((score, point.key.clone()));
            }
        }
        best.map(|(_, key)| key)
    }

    /// Pointer-down in the viewport while annotation adjustment is active.
    /// Returns true when a marker grabbed the press (caller must not orbit).
    pub(crate) fn annotation_pointer_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.annotation_adjust_active
            || self.app_mode != AppMode::Edit
            || self.sculpt_camera.is_some()
        {
            return false;
        }
        if self.annotation_busy() || self.annotation_confirm_close {
            return true;
        }
        let state = self.annotation_state();
        let Some(key) = self.annotation_pick(position, &state) else {
            if state.selected.is_some() {
                if let Ok(mut guard) = self.annotation_overlay.lock() {
                    guard.selected = None;
                    guard.touch();
                }
                cx.notify();
            }
            return false;
        };
        let Some(point) = state.find(&key).cloned() else { return false };
        self.record_annotations();
        let Ok(camera) = self.camera.lock().map(|camera| *camera) else { return true };
        let axis = Vec3::new(
            camera.yaw.sin() * camera.pitch.cos(),
            camera.pitch.sin(),
            camera.yaw.cos() * camera.pitch.cos(),
        )
        .normalize_or_zero();
        let plane_point = Vec3::new(point.position.x, point.position.z, -point.position.y);
        if let Ok(mut guard) = self.annotation_overlay.lock() {
            guard.selected = Some(key.clone());
            guard.hover = Some(key.clone());
            guard.touch();
        }
        self.annotation_drag = Some(AnnotationDrag {
            key,
            set: point.set,
            plane_point,
            axis,
            start_position: point.position,
            start_edited: point.edited,
        });
        self.annotation_note = if point.set == AnnotationSet::Body {
            "拖动微调位置，滚轮沿视线调深度；Esc 取消当前拖动".into()
        } else {
            "拖动微调，自动吸附皮肤表面；Esc 取消当前拖动".into()
        };
        cx.notify();
        true
    }

    /// Pointer move: drag the grabbed marker, otherwise refresh hover.
    /// Returns true while a drag is active so the caller skips camera orbit.
    pub(crate) fn annotation_pointer_move(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.annotation_adjust_active || self.app_mode != AppMode::Edit {
            return false;
        }
        if self.annotation_busy() {
            return true;
        }
        if self.annotation_drag.is_some() {
            let Some((px, py)) = self.image_pixel(position) else { return true };
            let Some(view_projection) = self.annotation_view_projection() else { return true };
            let ndc_x = px / WIDTH as f32 * 2.0 - 1.0;
            let ndc_y = 1.0 - py / HEIGHT as f32 * 2.0;
            let inverse = view_projection.inverse();
            let near = unproject(inverse, ndc_x, ndc_y, 0.0);
            let far = unproject(inverse, ndc_x, ndc_y, 1.0);
            let direction = (far - near).normalize_or_zero();
            let snap = self.shared_rig.get().and_then(|rig| rig.face_snap.clone());
            let overlay = self.annotation_overlay.clone();
            let Some(drag) = self.annotation_drag.as_ref() else { return true };
            let denom = direction.dot(drag.axis);
            let scene_position = if denom.abs() > 1e-5 {
                near + direction * ((drag.plane_point - near).dot(drag.axis) / denom)
            } else {
                drag.plane_point
            };
            let mut new_position = Vec3::new(scene_position.x, -scene_position.z, scene_position.y);
            if drag.set == AnnotationSet::Face {
                let Some(hit) = snap.as_deref().and_then(|mesh| raycast_shell(mesh, near, direction)) else {
                    return true; // Keep the last surface hit outside the silhouette.
                };
                new_position = Vec3::new(hit.x, -hit.z, hit.y);
            }
            let key = drag.key.clone();
            if let Ok(mut state) = overlay.lock() {
                if let Some(point) = state.find_mut(&key) {
                    let edited = (new_position - point.auto_position).length_squared() > 1e-10;
                    if point.position != new_position || point.edited != edited {
                        point.position = new_position;
                        point.edited = edited;
                        state.touch();
                    }
                }
            }
            cx.notify();
            return true;
        }
        let state = self.annotation_state();
        let hovered = self.annotation_pick(position, &state);
        if state.hover != hovered {
            if let Ok(mut guard) = self.annotation_overlay.lock() {
                guard.hover = hovered;
                guard.touch();
            }
            cx.notify();
        }
        false
    }

    pub(crate) fn annotation_pointer_up(&mut self) -> bool {
        if self.annotation_drag.take().is_none() { return false; }
        self.record_annotations();
        true
    }

    /// Wheel while dragging a body marker: move it along the camera axis.
    /// Face markers snap to the skin, so wheel is consumed without zooming.
    pub(crate) fn annotation_scroll_drag(&mut self, delta_y: f32) -> bool {
        if !self.annotation_adjust_active || self.annotation_drag.is_none() {
            return false;
        }
        let Some(drag) = self.annotation_drag.as_ref() else { return false };
        if drag.set != AnnotationSet::Body {
            return true;
        }
        let radius = self.shared_rig.get().map(|rig| rig.radius).unwrap_or(1.0);
        let step = delta_y * radius * 0.0008;
        let axis = drag.axis;
        let key = drag.key.clone();
        if let Some(drag) = self.annotation_drag.as_mut() {
            drag.plane_point += axis * step;
        }
        let overlay = self.annotation_overlay.clone();
        if let Ok(mut state) = overlay.lock() {
            if let Some(point) = state.find_mut(&key) {
                // Scene delta -> SHA delta: sha = (x, -z, y).
                point.position += Vec3::new(axis.x * step, -axis.z * step, axis.y * step);
                let edited = (point.position - point.auto_position).length_squared() > 1e-10;
                point.edited = edited;
                state.touch();
            }
        }
        true
    }

    pub(crate) fn annotation_save(&mut self, cx: &mut Context<Self>) {
        if self.annotation_busy() {
            return;
        }
        if !self.annotation_adjust_active {
            return;
        }
        let state = self.annotation_state();
        let (body_changed, face_changed) = self.annotation_changed_counts();
        if body_changed == 0 && face_changed == 0 {
            self.annotation_note = "没有需要保存的更改".into();
            cx.notify();
            return;
        }
        let model = match crate::runtime::model_path() {
            Ok(path) => path,
            Err(error) => {
                self.annotation_note = format!("无法定位模型：{error:#}");
                cx.notify();
                return;
            }
        };
        let points = state.points.clone();
        let body_signature = state.body_signature.clone();
        let live = self.shared_rig.get().and_then(|rig| rig.sculpt.clone());
        let command_tx = self.render_command_tx.clone();
        let (tx, rx) = mpsc::channel();
        self.annotation_confirm_close = false;
        self.annotation_job_rx = Some(rx);
        self.annotation_note = "保存并重算中…".into();
        self.annotation_drag = None;
        std::thread::spawn(move || {
            let result = crate::regen::save_and_rebuild(
                &model,
                &points,
                &body_signature,
                body_changed > 0,
                face_changed > 0,
                live,
                &command_tx,
                |message| {
                    let _ = tx.send(AnnotationJobEvent::Progress(message));
                },
            );
            let event = match result {
                Ok(message) => AnnotationJobEvent::Done(Ok(message)),
                Err(error) => AnnotationJobEvent::Done(Err(format!("保存/重算失败：{error:#}（已回滚）"))),
            };
            let _ = tx.send(event);
        });
        cx.notify();
    }

    pub(crate) fn poll_annotation_job(&mut self) -> bool {
        let Some(rx) = self.annotation_job_rx.take() else { return false };
        let mut done: Option<Result<String, String>> = None;
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(AnnotationJobEvent::Progress(message)) => {
                    self.annotation_note = message;
                    changed = true;
                }
                Ok(AnnotationJobEvent::Done(result)) => {
                    done = Some(result);
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    done = Some(Err("重算线程异常终止，已保留备份".into()));
                    break;
                }
            }
        }
        match done {
            Some(result) => {
                changed = true;
                match result {
                    Ok(message) => {
                        if let Ok(state) = self.annotation_overlay.lock() {
                            self.annotation_saved = Some(state.points.clone());
                        }
                        self.finish_adjustment();
                        self.annotation_note = message;
                    }
                    Err(message) => self.annotation_note = message,
                }
            }
            None => self.annotation_job_rx = Some(rx),
        }
        changed
    }
}
