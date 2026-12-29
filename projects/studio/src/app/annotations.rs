//! Edit-mode body + face annotation adjustment: state sync, marker picking,
//! dragging (body plane + wheel depth, face skin snapping), reset/discard and
//! the save → full-chain regenerate job.

mod face_preview;
mod face_panel;
mod control_editor;
mod playback;
pub(crate) use face_panel::{CtrlGroup, ExprCategory, FacePanelTab, preview_channel_names};
pub(crate) use playback::FacePlayer;
pub(crate) use control_editor::{ClipAction,DragKind,RigEdit};
mod session;
mod binding_tabs;
mod movement;
mod locators;
use session::Completion;
use std::sync::mpsc;

use glam::{Mat4, Vec3, Vec4};
use gpui_kit::*;

use crate::annotation::AnnotationSet;
use crate::app::{AppMode, StudioPrototype};
use crate::config::{HEIGHT, WIDTH};
use crate::render::{
    AnnotationOverlayState, FaceSnapMesh, compute_view_projection_aspect, project_to_screen_size,
};

pub(crate) use control_editor::TrackJob;
pub(crate) enum AnnotationJobEvent {
    TrackDone(String),
    FacePreview(face_preview::PreviewResult),
    Progress(String),
    Done(bool, Result<String, String>),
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
    start_confirmed: bool,
    manual_depth: bool,
    cursor_origin: Option<(f32, f32)>,
    partner: Option<crate::annotation::AnnotationPoint>,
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
            || self.model_open_rx.is_some()
            || self.auto_detect_rx.is_some()
    }

    /// Called once per render before the panels: publishes edit/pose marker
    /// visibility, initializes the saved baseline and cancels a stale drag.
    pub(crate) fn sync_annotation_state(&mut self) {
        let visible = self.annotation_adjust_active
            && self.app_mode == AppMode::Annotate
            && self.sculpt_camera.is_none();
        let mut cancel_drag = false;
        {
            let Ok(mut state) = self.annotation_overlay.lock() else {
                return;
            };
            if std::mem::take(&mut state.shape_restore_pending) {
                self.shape_restore_pending = true;
            }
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
        if visible { self.sync_locators(); }
        if self.shape_restore_pending && self.annotation_saved.is_some() && !self.annotation_busy() {
            self.restore_saved_shapes_on_open();
        }
    }

    pub(crate) fn cancel_annotation_drag(&mut self) {
        self.finish_control_drag(true);
        let Some(drag) = self.annotation_drag.take() else {
            return;
        };
        if let Ok(mut state) = self.annotation_overlay.lock() {
            if let Some(point) = state.find_mut(&drag.key) {
                point.position = drag.start_position;
                point.edited = drag.start_edited;
                point.confirmed = drag.start_confirmed;
            }
            if let Some(saved) = &drag.partner && let Some(p) = state.find_mut(&saved.key) {
                *p = saved.clone();
            }
            state.touch();
        }
        self.recheck_marker(&drag.key);
        if let Some(p) = &drag.partner {
            self.recheck_marker(&p.key);
        }
    }

    pub(crate) fn annotation_dirty(&self) -> bool {
        self.binding_dirty(false) || self.binding_dirty(true)
    }

    pub(crate) fn begin_adjustment(&mut self) {
        self.load_annotation_metadata();
        self.annotation_adjust_active = true;
        self.annotation_note.clear();
        let baseline = self.annotation_state();
        self.annotation_saved = baseline.loaded.then_some(baseline.points);
        self.drag_origin = None;
        self.pending_pick = None;
        self.close_binding_prompt = false;
        self.binding_eyes = [true; 3];
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.show_body = !self.binding_face_tab;
            state.show_fingers = !self.binding_face_tab;
            state.show_face = self.binding_face_tab;
            state.touch();
        }
        self.sync_annotation_state();
        self.record_annotations();
    }

    pub(crate) fn finish_adjustment(&mut self) {
        self.complete_annotations(Completion::Exit);
    }

    pub(crate) fn annotation_session_open(&self) -> bool {
        self.annotation_adjust_active || self.annotation_suspended
    }

    // Only replacing the model or closing the host ends a session implicitly.
    // Return to the normal editor rather than opening a second confirmation view.
    pub(crate) fn request_annotation_close(&mut self) -> bool {
        if self.annotation_busy() {
            return false;
        }
        self.cancel_annotation_drag();
        let hand = self.hand_editor_active() && !self.hand_editor.marks.is_empty();
        if hand || self.annotation_dirty() {
            self.enter_app_mode(AppMode::Annotate);
            self.annotation_expanded = true;
            self.status = "标注尚未保存，请在面板底部选择保存或取消".into();
            if hand {
                self.hand_editor.note = "请先接受、暂存或退出特写".into();
            }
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

    pub(crate) fn annotation_discard(&mut self, cx: &mut Context<Self>) {
        if self.annotation_busy() {
            self.annotation_note = "任务进行中，暂时无法放弃".into();
            cx.notify();
            return;
        }
        self.cancel_annotation_drag();
        if self.finish_page(self.binding_face_tab, false) {
            self.annotation_note = "已取消当前页的修改".into();
        }
        cx.notify();
    }

    pub(crate) fn annotation_key(&mut self, key: &str, modified: bool, repeat: bool) -> bool {
        if !self.annotation_adjust_active || self.app_mode != AppMode::Annotate {
            return false;
        }
        let key = key.to_ascii_lowercase();
        if key == "g" && !modified {
            if !repeat && !self.hand_editor_active() && !self.annotation_busy() {
                self.begin_annotation_move();
            }
            return true;
        }
        if key == "escape" || key == "esc" || key == "\u{1b}" {
            if self.close_hand_editor() {
                return true;
            }
            if self
                .annotation_overlay
                .lock()
                .is_ok_and(|state| state.control_drag.is_some())
            {
                self.finish_control_drag(true);
                self.annotation_note = "已取消控制器拖动并恢复原控制组合".into();
                return true;
            }
            if self.annotation_drag.is_some() {
                self.cancel_annotation_drag();
                self.annotation_note = "已取消当前拖动".into();
                return true;
            }
            if let Ok(mut state) = self.annotation_overlay.lock() {
                let hover_changed = state.control_hover.take().is_some();
                if state.selected.take().is_some() | state.hover.take().is_some() | hover_changed {
                    state.touch();
                }
            }
            self.stop_annotation_flash();
            return true;
        }
        false
    }

    fn annotation_view_projection(&self) -> Option<Mat4> {
        let rig = self.shared_rig.get()?;
        let camera = *self.camera.lock().ok()?;
        let aspect = self
            .viewport_aspect
            .lock()
            .map(|guard| *guard)
            .unwrap_or(1.0);
        Some(compute_view_projection_aspect(
            camera, rig.center, rig.radius, aspect,
        ))
    }

    fn annotation_pick(
        &self,
        position: Point<Pixels>,
        state: &AnnotationOverlayState,
    ) -> Option<String> {
        let (x0, y0, panel_w, panel_h) = self.image_rect?;
        let _ = self.image_pixel(position)?;
        let view_projection = self.annotation_view_projection()?;
        let click_x = position.x.as_f32();
        let click_y = position.y.as_f32();
        let mut best: Option<(f32, String)> = None;
        for point in state.locators.iter().chain(&state.points) {
            if !state.visible_for(point) {
                continue;
            }
            let scene = Vec3::new(point.position.x, point.position.z, -point.position.y);
            let Some((sx, sy, _)) = project_to_screen_size(scene, view_projection, WIDTH, HEIGHT)
            else {
                continue;
            };
            let px = x0 + sx as f32 / WIDTH as f32 * panel_w;
            let py = y0 + sy as f32 / HEIGHT as f32 * panel_h;
            let distance = ((px - click_x).powi(2) + (py - click_y).powi(2)).sqrt();
            let limit = if point.set == AnnotationSet::Face {
                15.0
            } else {
                18.0
            };
            if distance > limit {
                continue;
            }
            // Slight face bias: face dots are small and often sit inside a body ring.
            let score = distance
                - if point.set == AnnotationSet::Face {
                    3.0
                } else {
                    0.0
                };
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| score < *best_score)
            {
                best = Some((score, point.key.clone()));
            }
        }
        best.map(|(_, key)| key)
    }

    /// Pointer-down in the viewport while annotation adjustment is active.
    /// Returns true when a marker grabbed the press (caller must not orbit).
    pub(crate) fn annotation_pointer_down(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.annotation_adjust_active
            || self.app_mode != AppMode::Annotate
            || self.sculpt_camera.is_some()
        {
            return false;
        }
        if self.annotation_busy() || self.hand_editor_active() || self.annotation_drag.is_some() {
            return true;
        }
        self.annotation_cursor = self.image_pixel(position);
        if self.control_pointer(position,true).is_some(){cx.notify();return true;}
        let state = self.annotation_state();
        if state.preview_controls.is_some(){return false;}
        let Some(key) = self.annotation_pick(position, &state) else {
            if state.selected.is_some() {
                if let Ok(mut guard) = self.annotation_overlay.lock() {
                    guard.selected = None;
                    guard.touch();
                }
                self.stop_annotation_flash();
                cx.notify();
            }
            return false;
        };
        if let Ok(mut guard) = self.annotation_overlay.lock() {
            guard.selected = Some(key.clone());
            guard.hover = Some(key);
            guard.touch();
        }
        self.stop_annotation_flash();
        self.annotation_note = "已选中标注点，按住 G 移动鼠标，松开 G 确认".into();
        cx.notify();
        true
    }

    fn begin_annotation_move(&mut self) {
        if self.annotation_drag.is_some() || self.drag_origin.is_some() { return; }
        let state = self.annotation_state();
        let Some(point) = movement::selected(&state) else { return };
        let key = point.key.clone();
        let Ok(camera) = self.camera.lock().map(|camera| *camera) else { return };
        self.record_annotations();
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
        // Grabbing a marker in the viewport ends any list-driven flash.
        self.stop_annotation_flash();
        self.annotation_drag = Some(AnnotationDrag {
            cursor_origin: self.annotation_cursor,
            partner: movement::partner(&state, point, self.annotation_symmetry),
            key,
            set: point.set,
            plane_point,
            axis,
            start_position: point.position,
            start_edited: point.edited,
            start_confirmed: point.confirmed,
            manual_depth: point.set == AnnotationSet::Face && (point.name == "jaw_pivot" || point.is_locator()),
        });
        self.annotation_note = if !self.correction.assist
            || (point.set == AnnotationSet::Face
                && (!self.correction.face || (point.name == "jaw_pivot" || point.is_locator())))
        {
            "自由拖动 · 滚轮调整深度，Esc 取消".into()
        } else if point.set == AnnotationSet::Body {
            "拖动微调位置，滚轮沿视线调深度；Esc 取消当前拖动".into()
        } else {
            "拖动微调，自动吸附皮肤表面；Esc 取消当前拖动".into()
        };
    }

    /// Pointer move: drag the grabbed marker, otherwise refresh hover.
    /// Returns true while a drag is active so the caller skips camera orbit.
    pub(crate) fn annotation_pointer_move(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.annotation_adjust_active || self.app_mode != AppMode::Annotate {
            return false;
        }
        if self.annotation_busy() {
            return true;
        }
        self.annotation_cursor = self.image_pixel(position);
        if self.control_pointer(position,false).is_some(){cx.notify();return true;}
        if self.annotation_drag.is_some() {
            let Some(cursor) = self.annotation_cursor else { return true };
            let Some(view_projection) = self.annotation_view_projection() else { return true };
            let Some(drag) = self.annotation_drag.as_mut() else { return true };
            let Some(origin) = drag.cursor_origin else {
                drag.cursor_origin = Some(cursor);
                return true;
            };
            let start = drag.start_position;
            let clip = view_projection * Vec3::new(start.x, start.z, -start.y).extend(1.0);
            if clip.w.abs() < 1e-6 { return true; }
            let (ndc_x, ndc_y) = movement::target((clip.x / clip.w, clip.y / clip.w), origin, cursor);
            let inverse = view_projection.inverse();
            let near = unproject(inverse, ndc_x, ndc_y, 0.0);
            let far = unproject(inverse, ndc_x, ndc_y, 1.0);
            let direction = (far - near).normalize_or_zero();
            let snap = self.shared_rig.get().and_then(|rig| rig.face_snap.clone());
            let Some(drag) = self.annotation_drag.as_ref() else {
                return true;
            };
            let denom = direction.dot(drag.axis);
            let scene_position = if denom.abs() > 1e-5 {
                near + direction * ((drag.plane_point - near).dot(drag.axis) / denom)
            } else {
                drag.plane_point
            };
            let mut new_position = Vec3::new(scene_position.x, -scene_position.z, scene_position.y);
            if self.correction.assist && !drag.manual_depth {
                if drag.set == AnnotationSet::Face && self.correction.face {
                    if let Some(mesh) = snap.as_deref() {
                        let Some(hit) = raycast_shell(mesh, near, direction) else {
                            return true;
                        };
                        new_position = Vec3::new(hit.x, -hit.z, hit.y);
                    } else if let Some(q) = self.assisted_position(&drag.key, new_position) {
                        new_position = q;
                    } else {
                        return true;
                    }
                } else if drag.set == AnnotationSet::Body
                    && let Some(q) = self.assisted_position(&drag.key, new_position)
                {
                    new_position = q;
                }
            }
            self.move_annotation(new_position);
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
        self.annotation_drag.is_some() || self.finish_control_drag(false)
    }

    fn commit_annotation_move(&mut self) {
        let Some(drag) = self.annotation_drag.take() else { return };
        if self.commit_locator(&drag.key, drag.start_position) { return; }
        self.recheck_marker(&drag.key);
        if let Some(p) = &drag.partner {
            self.recheck_marker(&p.key);
        }
        self.record_annotations();
        self.annotation_note = "已选中标注点，按住 G 移动鼠标".into();
    }

    /// Wheel while dragging a body marker: move it along the camera axis.
    /// Face markers snap to the skin, so wheel is consumed without zooming.
    pub(crate) fn annotation_scroll_drag(&mut self, delta_y: f32) -> bool {
        if !self.annotation_adjust_active || self.annotation_drag.is_none() {
            return false;
        }
        let Some(drag) = self.annotation_drag.as_ref() else {
            return false;
        };
        if drag.set != AnnotationSet::Body
            && !drag.manual_depth
            && self.correction.assist
            && self.correction.face
        {
            return true;
        }
        let radius = self.shared_rig.get().map(|rig| rig.radius).unwrap_or(1.0);
        let step = delta_y * radius * 0.0008;
        let axis = drag.axis;
        let key = drag.key.clone();
        if let Some(drag) = self.annotation_drag.as_mut() {
            if !drag.manual_depth
                && let Ok(state) = self.annotation_overlay.lock()
                && let Some(p) = state.find(&key)
            {
                drag.plane_point = Vec3::new(p.position.x, p.position.z, -p.position.y);
            }
            drag.manual_depth = true;
            drag.plane_point += axis * step;
        }
        let current = self.annotation_overlay.lock().ok().and_then(|s| s.current_position(&key));
        if let Some(p) = current {
            self.move_annotation(p + Vec3::new(axis.x, -axis.z, axis.y) * step);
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
        let [body, face_changed, left, right] = self.changed_groups(&state.points);
        let face = self.binding_face_tab || self.preview_open;
        let body_changed = !face && (body || left || right);
        let face_changed = face && face_changed;
        let parts = face.then(|| self.part_save_plan()).flatten();
        let attachments = (!face).then(|| self.pending_attachments()).flatten();
        if let Some(plan) = &attachments && let Err(error) = self.validate_attachments(plan) {
            self.annotation_note = format!("{error:#}"); cx.notify(); return;
        }
        if face && parts.is_none() && !self.part_pending.is_empty() {
            self.annotation_note = "绑定尚未就绪，请稍后再保存".into();
            cx.notify();
            return;
        }
        if !body_changed && !face_changed && parts.is_none() && attachments.is_none() && (face || !self.hand_notes.dirty) {
            self.annotation_note = "没有需要保存的更改".into();
            cx.notify();
            return;
        }
        let model = match self.current_model() {
            Some(path) => path,
            None => {
                self.annotation_note = "无法定位模型".into();
                cx.notify();
                return;
            }
        };
        let original = state.points.clone();
        let mut points = self.annotation_saved.clone().unwrap_or_default();
        binding_tabs::merge_page(&mut points, &original, face);
        let draft = crate::regen::Draft {
            face_page: face,
            attachments,
            body_detected: !face && self.body_detected,
            face: if face { self.face_draft.clone() } else { None },
            notes: if face { Default::default() } else { self.hand_notes.clone() },
            parts,
            baseline: self.annotation_saved.clone().unwrap_or_default(),
        };
        let body_signature = state.body_signature.clone();
        let live = self.shared_rig.get().and_then(|rig| rig.sculpt.clone());
        let command_tx = self.render_command_tx.clone();
        let (tx, rx) = mpsc::channel();
        self.annotation_job_rx = Some(rx);
        self.annotation_note = "正在保存标注…".into();
        self.annotation_drag = None;
        let overlay = self.annotation_overlay.clone();
        std::thread::spawn(move || {
            let result = crate::regen::save_and_rebuild(
                &model,
                &points,
                &body_signature,
                body_changed,
                face_changed,
                draft,
                live,
                &command_tx,
                |message| {
                    let _ = tx.send(AnnotationJobEvent::Progress(message));
                },
            );
            let event = match result {
                Ok(message) => {
                    if face && let Ok(mut state) = overlay.lock() {
                        state.points = original;
                        state.touch();
                    }
                    AnnotationJobEvent::Done(face, Ok(message))
                },
                Err(error) => {
                    let draft_status = if let Ok(mut state) = overlay.lock() {
                        state.points = original;
                        state.touch();
                        "草稿已保留"
                    } else {
                        "标注状态锁异常，无法还原内存草稿"
                    };
                    AnnotationJobEvent::Done(face, Err(format!(
                        "保存失败：{error:#}，{draft_status}"
                    )))
                }
            };
            let _ = tx.send(event);
        });
        cx.notify();
    }

    pub(crate) fn poll_annotation_job(&mut self) -> bool {
        let Some(rx) = self.annotation_job_rx.take() else {
            return false;
        };
        let mut done: Option<Result<String, String>> = None;
        let mut face = false;
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(AnnotationJobEvent::TrackDone(message)) => {
                    self.track_job = None;
                    self.annotation_note = message;
                    return true;
                }
                Ok(AnnotationJobEvent::FacePreview(result)) => {
                    // A finished worker can still be queued when the user clicks cancel.
                    let Some(result) = accept_preview(&mut self.shape_cancel, result) else {
                        self.annotation_note = "已取消生成，原形态键和标注保持不变。".into();
                        return true;
                    };
                    self.annotation_note = result.publish(self);
                    if self.preview_mesh_pending.take().is_some_and(|model| {
                        self.preview_open && self.annotation_adjust_active
                            && self.current_model().as_ref() == Some(&model)
                    }) {
                        let state = self.annotation_state();
                        if state.face_preview.is_some() && state.preview_mesh.is_none() {
                            self.frame_face_controls();
                            self.request_face_preview(true, None);
                        }
                    }
                    return true;
                }
                Ok(AnnotationJobEvent::Progress(message)) => {
                    if self.shape_cancel.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                        continue;
                    }
                    self.annotation_note = message;
                    changed = true;
                }
                Ok(AnnotationJobEvent::Done(saved_face, result)) => {
                    face = saved_face;
                    done = Some(result);
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.shape_cancel.take().is_some() {
                        self.annotation_note = "生成线程异常退出，未替换原形态键。".into();
                        return true;
                    }
                    if self.track_job.take().is_some() {
                        self.annotation_note = "烘焙线程异常退出，请检查轨道文件".into();
                        return true;
                    }
                    done = Some(Err(
                        "后台线程异常终止，保存和回滚状态未确认，请核对文件".into()
                    ));
                    break;
                }
            }
        }
        match done {
            Some(result) => {
                changed = true;
                match result {
                    Ok(message) => {
                        self.finish_page(face, true);
                        if face {
                            self.annotation_note = message.clone();
                            self.status = message;
                            return true;
                        }
                        let mut results = self.annotation_statuses();
                        let state = self.annotation_state();
                        for side in 0..2 {
                            if self.hand_complete(&state.points, side) {
                                let count = state.weighted_fingers[side];
                                results[side + 2] = if state.finger_issues[side].is_empty() {
                                    format!("有效指骨 {count}/15")
                                } else {
                                    format!("绑定异常 {count}/15，请查看指骨绑定检查")
                                };
                            }
                        }
                        let message =
                            format!("{message} · 左手 {} · 右手 {}", results[2], results[3]);
                        self.status = message.clone();
                        self.annotation_note = message;
                    }
                    Err(message) => {
                        self.project_alert = Some(message.clone());
                        self.refresh_diagnostics();
                        self.status = message.clone();
                        self.annotation_note = message;
                    }
                }
            }
            None => self.annotation_job_rx = Some(rx),
        }
        changed
    }
}

fn accept_preview<T>(
    cancel: &mut Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    result: T,
) -> Option<T> {
    let stopped = cancel.take().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed));
    (!stopped).then_some(result)
}
