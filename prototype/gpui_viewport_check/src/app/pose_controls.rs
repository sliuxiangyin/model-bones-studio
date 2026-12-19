//! Blender-style pose-mode controller interaction: selection, direct drag,
//! R/G/S modal transforms with axis lock / numeric input, gizmo drags, face
//! sliders and the view presets. Every edit is written into the shared
//! \`PoseState\` (and the face \`ControllerValues\`) so GPU skinning, probes and
//! GLB export keep reading the same pose state as before.

use std::time::Instant;

use glam::{Mat3, Vec3};
use gpui_kit::*;

use crate::{
    app::{AppMode, StudioPrototype, controls::ViewportModifiers},
    config::{HEIGHT, JOINT_COUNT},
    pose::{
        ControllerDef, ControllerGroup, ControllerKind, ControllerSide, ControllerValues, GizmoHit,
        PoseState, FACE_VIEW_ZOOM, apply_face_controllers, apply_finger_controllers,
        camera_basis_sha, camera_screen_rotation_axis_sha, compute_joint_matrices,
        controller_anchor, controller_by_id, face_scale_px, finger_length_px, finger_slot,
        focus_controller_group, hit_test_controllers, hit_test_gizmo, ik_end_position,
        layout_controllers, solve_two_bone_ik,
    },
    render::compute_view_projection_aspect,
};

/// Pointer travel (reference px) before a press on a controller turns into a
/// drag; below this a press-release is a plain selection click.
const DRAG_THRESHOLD_PX: f32 = 4.0;

/// Full-body / face / hand camera presets bound to keys \`1\` / \`2\` / \`3\`.
const POSE_BODY_ZOOM: f32 = 0.70;
const POSE_BODY_PITCH: f32 = 0.12;
const POSE_FACE_ZOOM: f32 = 3.8;
/// Hand close-up: palm-side, slightly below-front so the finger fan spreads
/// vertically on screen while the curl plane stays visible.
const POSE_HAND_ZOOM: f32 = 5.8;
const POSE_HAND_PITCH: f32 = -0.95;

/// cot(22.5°) — perspective_rh(45°).
const COT_HALF_FOV: f32 = 2.414_213_6;

/// Camera preset chosen by 1 / 2 / 3 or the view buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PoseView {
    Body,
    Face,
    /// Hand close-up; true = character left (+X), false = right.
    Hand(bool),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PoseModalKind {
    Rotate,
    Move,
    Scale,
}

impl PoseModalKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            PoseModalKind::Rotate => "旋转",
            PoseModalKind::Move => "移动",
            PoseModalKind::Scale => "缩放",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PoseAxis {
    X,
    Y,
    Z,
}

impl PoseAxis {
    pub(crate) fn index(self) -> usize {
        match self {
            PoseAxis::X => 0,
            PoseAxis::Y => 1,
            PoseAxis::Z => 2,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            PoseAxis::X => "X",
            PoseAxis::Y => "Y",
            PoseAxis::Z => "Z",
        }
    }
}

/// One in-flight controller transform (modal R/G/S, gizmo drag or direct drag).
pub(crate) struct PoseModal {
    pub(crate) kind: PoseModalKind,
    pub(crate) id: &'static str,
    /// Start pointer in reference pixels.
    pub(crate) start_mouse: [f32; 2],
    pub(crate) start_pose: PoseState,
    pub(crate) start_values: ControllerValues,
    pub(crate) axis: Option<PoseAxis>,
    /// Started by pressing on the controller / gizmo: released pointer confirms.
    pub(crate) press_driven: bool,
    /// Rotate around the pivot by pointer angle (gizmo ring) instead of dx.
    pub(crate) ring_drag: bool,
    pub(crate) pivot: [f32; 2],
    pub(crate) num_buf: String,
    pub(crate) active: bool,
    pub(crate) label: String,
    pub(crate) start_translation: Vec3,
    pub(crate) start_ik_target: Option<Vec3>,
    pub(crate) start_scale: f32,
}

fn wrap_degrees(degrees: f32) -> f32 {
    let mut value = degrees % 360.0;
    if value > 180.0 {
        value -= 360.0;
    } else if value <= -180.0 {
        value += 360.0;
    }
    if value == -0.0 { 0.0 } else { value }
}

fn format_angles(angles: [f32; 3]) -> String {
    if angles.iter().all(|value| value.abs() < 0.05) {
        return "0.0°".to_string();
    }
    format!("X{:+.0} Y{:+.0} Z{:+.0}", angles[0], angles[1], angles[2])
}

fn format_brow(value: f32) -> String {
    let degrees = value * 25.0;
    if degrees.abs() < 0.5 {
        "0°".to_string()
    } else if degrees > 0.0 {
        format!("上抬 +{degrees:.0}°")
    } else {
        format!("下压 {degrees:.0}°")
    }
}

fn format_gaze(gaze: [f32; 2]) -> String {
    let pitch_scale: f32 = if gaze[1] >= 0.0 { 25.0 } else { 20.0 };
    format!("{:+.0}° / {:+.0}°", gaze[0] * 30.0, gaze[1] * pitch_scale)
}

/// World units per reference pixel (x, y) at \`point_sha\` for the current
/// camera. Mirrors \`compute_view_projection_aspect\` so drags track the cursor.
fn world_per_px(center: Vec3, radius: f32, camera: crate::render::CameraState, aspect: f32, point_sha: Vec3) -> (f32, f32) {
    let direction = Vec3::new(
        camera.yaw.sin() * camera.pitch.cos(),
        camera.pitch.sin(),
        camera.yaw.cos() * camera.pitch.cos(),
    );
    let distance = radius * 3.2 / camera.zoom.max(0.05);
    let world_up = if direction.dot(Vec3::Y).abs() > 0.98 { Vec3::Z } else { Vec3::Y };
    let right = world_up.cross(direction).normalize_or_zero();
    let up = direction.cross(right).normalize_or_zero();
    let target = center
        + right * (camera.pan_x * distance * 0.828_427_1)
        + up * (camera.pan_y * distance * 0.828_427_1);
    let eye = target + direction * distance;
    let point_scene = Vec3::new(point_sha.x, point_sha.z, -point_sha.y);
    let depth = (point_scene - eye).dot(-direction).max(0.05);
    let per_px_y = depth / ((HEIGHT as f32 * 0.5) * COT_HALF_FOV);
    let per_px_x = per_px_y * aspect;
    (per_px_x, per_px_y)
}

/// True when `id` belongs to the on-screen controller set for `group` and the
/// focused hand side (hand controllers only show for one hand at a time).
fn pose_controller_visible(id: &str, group: ControllerGroup, side: Option<ControllerSide>) -> bool {
    let Some(def) = controller_by_id(id) else { return false };
    if def.group != group {
        return false;
    }
    if group == ControllerGroup::Hand {
        let Some((hand, _)) = finger_slot(def) else { return false };
        let focus_left = !matches!(side, Some(ControllerSide::Right));
        return (hand == 0) == focus_left;
    }
    true
}

/// Scene-space camera basis (right, up, toward camera) for a yaw/pitch pair,
/// matching `compute_view_projection_aspect`.
fn camera_frame(yaw: f32, pitch: f32) -> (Vec3, Vec3, Vec3) {
    let direction = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let world_up = if direction.dot(Vec3::Y).abs() > 0.98 { Vec3::Z } else { Vec3::Y };
    let right = world_up.cross(direction).normalize_or_zero();
    let up = direction.cross(right).normalize_or_zero();
    (right, up, direction)
}

/// Normalise key names coming from GPUI (\`escape\`, \`enter\`, \`period\`, …) and
/// from the native child window (raw characters) to one spelling.
pub(crate) fn normalize_pose_key(key: &str) -> String {
    match key.to_ascii_lowercase().as_str() {
        "escape" | "esc" => "\u{1b}".to_string(),
        "enter" | "return" => "\n".to_string(),
        "backspace" => "\u{8}".to_string(),
        "period" | "numpaddecimal" => ".".to_string(),
        "minus" => "-".to_string(),
        other => other.to_string(),
    }
}

impl StudioPrototype {
    pub(crate) fn image_pixels(&self, position: Point<Pixels>) -> Option<[f32; 2]> {
        let (x, y) = self.image_pixel(position)?;
        Some([x, y])
    }

    /// Controller set under the current camera: body when zoomed out, face or
    /// the hand whose palm is closest to the view centre in close-up.
    pub(crate) fn pose_focus(&self) -> (ControllerGroup, Option<ControllerSide>) {
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { return (ControllerGroup::Body, None) };
        let Ok(camera) = self.camera.lock().map(|camera| *camera) else {
            return (ControllerGroup::Body, None);
        };
        if camera.zoom < FACE_VIEW_ZOOM {
            return (ControllerGroup::Body, None);
        }
        let Ok(pose) = self.pose.lock() else { return (ControllerGroup::Body, None) };
        let aspect = self.viewport_aspect.lock().map(|guard| *guard).unwrap_or(1.0);
        let view_projection = compute_view_projection_aspect(camera, rig.center, rig.radius, aspect);
        focus_controller_group(&rig.bind, &pose, view_projection, aspect, camera.zoom)
    }

    pub(crate) fn pose_group(&self) -> ControllerGroup {
        self.pose_focus().0
    }

    pub(crate) fn pose_view_label(&self) -> &'static str {
        match self.pose_focus() {
            (ControllerGroup::Body, _) => "全身",
            (ControllerGroup::Face, _) => "面部特写",
            (ControllerGroup::Hand, Some(ControllerSide::Right)) => "手部特写 · 右",
            (ControllerGroup::Hand, _) => "手部特写 · 左",
        }
    }

    pub(crate) fn pose_view_projection(&self) -> Option<(glam::Mat4, f32)> {
        let shared = self.shared_rig.clone();
        let rig = shared.get()?;
        let camera = *self.camera.lock().ok()?;
        let aspect = self.viewport_aspect.lock().map(|guard| *guard).unwrap_or(1.0);
        Some((compute_view_projection_aspect(camera, rig.center, rig.radius, aspect), aspect))
    }

    /// Screen layout of the controllers currently shown (for drawing in the
    /// panels and for hit testing). Empty outside pose mode.
    pub(crate) fn pose_layout(&self) -> Vec<crate::pose::ControllerLayout> {
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { return Vec::new() };
        let Ok(pose) = self.pose.lock() else { return Vec::new() };
        let Ok(camera) = self.camera.lock().map(|camera| *camera) else { return Vec::new() };
        let aspect = self.viewport_aspect.lock().map(|guard| *guard).unwrap_or(1.0);
        let view_projection = compute_view_projection_aspect(camera, rig.center, rig.radius, aspect);
        let (group, _) = focus_controller_group(&rig.bind, &pose, view_projection, aspect, camera.zoom);
        layout_controllers(&rig.bind, &pose, view_projection, aspect, group, &self.pose_values)
    }

    /// Publish the pose overlay state to the render thread. Called on every
    /// render pass so any UI change reaches the GPU on the next frame.
    pub(crate) fn sync_pose_overlay(&self) {
        let active = self.app_mode == AppMode::Pose;
        let state = crate::pose::PoseOverlayState {
            active,
            hide_skeleton: active && !self.pose_show_bones,
            group: if active { self.pose_group() } else { ControllerGroup::Body },
            selected: if active { self.pose_selected } else { None },
            hovered: if active { self.pose_hover } else { None },
            values: self.pose_values,
        };
        if let Ok(mut guard) = self.pose_overlay.lock() {
            *guard = state;
        }
    }

    /// After a wheel zoom crosses the body/face threshold, drop any selection,
    /// hover or in-flight modal that belongs to the set no longer on screen.
    pub(crate) fn reconcile_pose_group(&mut self) -> bool {
        let (group, side) = self.pose_focus();
        let visible = |id: &str| pose_controller_visible(id, group, side);
        let mut changed = false;
        if let Some(selected) = self.pose_selected {
            if !visible(selected) {
                self.select_pose_controller(None);
                changed = true;
            }
        }
        if let Some(hovered) = self.pose_hover {
            if !visible(hovered) {
                self.pose_hover = None;
                changed = true;
            }
        }
        if let Some(modal) = &self.pose_modal {
            if !visible(modal.id) {
                self.cancel_pose_modal();
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn flash_pose(&mut self, message: impl Into<String>) {
        self.pose_msg = Some((message.into(), Instant::now()));
    }

    pub(crate) fn enter_app_mode(&mut self, mode: AppMode) {
        if self.app_mode == mode {
            self.mode_menu_open = false;
            self.light_menu_open = false;
            return;
        }
        if self.annotation_adjust_active && !self.request_annotation_close() {
            self.mode_menu_open = false;
            self.light_menu_open = false;
            return;
        }
        self.cancel_pose_modal();
        self.app_mode = mode;
        self.pose_selected = None;
        self.pose_hover = None;
        self.pose_modal = None;
        self.pose_msg = None;
        self.mode_menu_open = false;
        self.light_menu_open = false;
        self.set_selected(None);
    }

    pub(crate) fn select_pose_controller(&mut self, id: Option<&'static str>) {
        if self.pose_selected == id {
            return;
        }
        self.pose_selected = id;
        if let Some(id) = id {
            if let Some(def) = controller_by_id(id) {
                let shared = self.shared_rig.clone();
                if let Some(rig) = shared.get() {
                    if let Some(index) = rig.bind.bone_index(def.bone) {
                        self.set_selected(Some(index));
                    }
                }
            }
        } else {
            self.set_selected(None);
        }
    }

    /// Switch the pose view: \`false\` = full body (key 1), \`true\` = face
    /// close-up (key 2). Also reachable by zooming the wheel to the face.
    pub(crate) fn set_pose_view(&mut self, view: PoseView) {
        if self.pose_modal.is_some() {
            self.cancel_pose_modal();
        }
        let shared = self.shared_rig.clone();
        if let Some(rig) = shared.get() {
            let pose = self
                .pose
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_else(|_| PoseState::rest(JOINT_COUNT));
            let joints = compute_joint_matrices(&rig.bind, &pose);
            let anchor_scene = |bone: &str, t: f32| -> Option<Vec3> {
                let index = rig.bind.bone_index(bone)?;
                let point = joints
                    .get(index)
                    .copied()
                    .unwrap_or(glam::Mat4::IDENTITY)
                    .transform_point3(rig.bind.bone_head(index).lerp(rig.bind.bone_tail(index), t));
                Some(Vec3::new(point.x, point.z, -point.y))
            };
            let (yaw, pitch, zoom, target) = match view {
                PoseView::Body => (0.0, POSE_BODY_PITCH, POSE_BODY_ZOOM, None),
                PoseView::Face => (0.0, 0.0, POSE_FACE_ZOOM, anchor_scene("head", 0.42)),
                PoseView::Hand(left) => {
                    self.pose_hand_side = left;
                    let bone = if left { "hand_l" } else { "hand_r" };
                    (0.0, POSE_HAND_PITCH, POSE_HAND_ZOOM, anchor_scene(bone, 0.55))
                }
            };
            if let Ok(mut camera) = self.camera.lock() {
                camera.yaw = yaw;
                camera.pitch = pitch;
                camera.zoom = zoom;
                if let Some(target) = target {
                    let distance = rig.radius * 3.2 / zoom;
                    let (right, up, _) = camera_frame(yaw, pitch);
                    let delta = target - rig.center;
                    let scale = distance * 0.828_427_1;
                    camera.pan_x = (delta.dot(right) / scale).clamp(-6.0, 6.0);
                    camera.pan_y = (delta.dot(up) / scale).clamp(-6.0, 6.0);
                } else {
                    camera.pan_x = 0.0;
                    camera.pan_y = 0.0;
                }
            }
        }
        self.reconcile_pose_group();
        self.pose_hover = None;
        self.pose_msg = None;
    }

    /// Key 3 / panel button: enter the hand close-up (character left first);
    /// pressing again while in the hand close-up flips to the other hand.
    pub(crate) fn toggle_hand_view(&mut self) {
        let (group, side) = self.pose_focus();
        let left = if group == ControllerGroup::Hand {
            !matches!(side, Some(ControllerSide::Left))
        } else {
            true
        };
        self.set_pose_view(PoseView::Hand(left));
    }

    fn begin_pose_modal_axis(
        &mut self,
        kind: PoseModalKind,
        id: &'static str,
        axis: Option<PoseAxis>,
        start_mouse: [f32; 2],
    ) -> bool {
        if !self.begin_pose_modal(kind, id, true, false, None, start_mouse) {
            return false;
        }
        if let Some(modal) = self.pose_modal.as_mut() {
            modal.axis = axis;
        }
        true
    }

    fn begin_pose_modal(
        &mut self,
        kind: PoseModalKind,
        id: &'static str,
        press_driven: bool,
        ring_drag: bool,
        pivot: Option<[f32; 2]>,
        start_mouse: [f32; 2],
    ) -> bool {
        let Some(def) = controller_by_id(id) else { return false };
        match kind {
            PoseModalKind::Rotate if !def.can_rotate => {
                self.flash_pose(format!("{} 没有旋转量", def.label));
                return false;
            }
            PoseModalKind::Move if !def.can_move => {
                self.flash_pose(format!("{} 没有位置量", def.label));
                return false;
            }
            PoseModalKind::Scale if !def.can_scale => {
                self.flash_pose("缩放仅作用于 root".to_string());
                return false;
            }
            _ => {}
        }
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { return false };
        let start_pose = self
            .pose
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| PoseState::rest(JOINT_COUNT));
        let start_translation = match def.id {
            "root" => rig.bind.bone_index("root").map(|index| start_pose.translation(index)).unwrap_or(Vec3::ZERO),
            "cog" => rig.bind.bone_index("pelvis").map(|index| start_pose.translation(index)).unwrap_or(Vec3::ZERO),
            _ => Vec3::ZERO,
        };
        let start_ik_target = def.ik_chain.and_then(|chain| ik_end_position(&rig.bind, &start_pose, chain));
        let start_scale = rig.bind.bone_index("root").map(|index| start_pose.scale(index)).unwrap_or(1.0);
        let pivot = pivot.unwrap_or(start_mouse);
        let label = match kind {
            PoseModalKind::Rotate => "旋转 0.0°".to_string(),
            PoseModalKind::Move => "移动".to_string(),
            PoseModalKind::Scale => format!("缩放 ×{start_scale:.2}"),
        };
        self.pose_modal = Some(PoseModal {
            kind,
            id,
            start_mouse,
            start_pose,
            start_values: self.pose_values,
            axis: None,
            press_driven,
            ring_drag,
            pivot,
            num_buf: String::new(),
            active: !press_driven,
            label,
            start_translation,
            start_ik_target,
            start_scale,
        });
        if self.pose_selected != Some(id) {
            self.select_pose_controller(Some(id));
        }
        true
    }

    /// Left-button press inside the viewport in pose mode. Returns \`true\` when
    /// the press was consumed by the controller layer (otherwise the caller
    /// keeps the legacy orbit / bone pick behaviour).
    pub(crate) fn pose_pointer_down(&mut self, position: Point<Pixels>, modifiers: ViewportModifiers) -> bool {
        if self.app_mode != AppMode::Pose {
            return false;
        }
        if modifiers.shift || modifiers.control || modifiers.alt {
            // Modifier drags keep the legacy behaviour (Alt+drag rotate bone,
            // Shift+drag pan, orbit).
            return false;
        }
        let Some(point) = self.image_pixels(position) else { return false };
        self.pose_cursor = Some(point);
        if self.pose_modal.is_some() {
            self.confirm_pose_modal();
            return true;
        }
        let aspect = self.viewport_aspect.lock().map(|guard| *guard).unwrap_or(1.0);
        let layouts = self.pose_layout();
        if let Some(selected) = self.pose_selected {
            if let Some(hit) = hit_test_gizmo(&layouts, selected, point, aspect) {
                let center = layouts
                    .iter()
                    .find(|layout| layout.id == selected)
                    .map(|layout| layout.form.center())
                    .unwrap_or(point);
                let started = match hit {
                    GizmoHit::Rotate => self.begin_pose_modal(PoseModalKind::Rotate, selected, true, true, Some(center), point),
                    GizmoHit::MoveRight => self.begin_pose_modal_axis(PoseModalKind::Move, selected, Some(PoseAxis::X), point),
                    GizmoHit::MoveUp => self.begin_pose_modal_axis(PoseModalKind::Move, selected, Some(PoseAxis::Z), point),
                };
                if started {
                    return true;
                }
            }
        }
        if let Some(id) = hit_test_controllers(&layouts, point, aspect) {
            if let Some(def) = controller_by_id(id) {
                // FK spine rings rotate on direct drag; root / COG / IK boxes
                // and face sliders translate / move on direct drag.
                let kind = if def.kind == ControllerKind::Ring && !def.can_move {
                    PoseModalKind::Rotate
                } else {
                    PoseModalKind::Move
                };
                self.select_pose_controller(Some(id));
                let center = layouts
                    .iter()
                    .find(|layout| layout.id == id)
                    .map(|layout| layout.form.center())
                    .unwrap_or(point);
                self.begin_pose_modal(kind, id, true, false, Some(center), point);
            }
            return true;
        }
        self.select_pose_controller(None);
        false
    }

    pub(crate) fn pose_pointer_move(&mut self, position: Point<Pixels>) -> bool {
        if self.app_mode != AppMode::Pose {
            return false;
        }
        let Some(point) = self.image_pixels(position) else {
            if self.pose_hover.take().is_some() {
                return true;
            }
            return false;
        };
        self.pose_cursor = Some(point);
        if self.pose_modal.is_some() {
            self.apply_pose_modal_at(point, true);
            return true;
        }
        let aspect = self.viewport_aspect.lock().map(|guard| *guard).unwrap_or(1.0);
        let layouts = self.pose_layout();
        let hovered = if let Some(selected) = self.pose_selected {
            if hit_test_gizmo(&layouts, selected, point, aspect).is_some() {
                Some(selected)
            } else {
                hit_test_controllers(&layouts, point, aspect)
            }
        } else {
            hit_test_controllers(&layouts, point, aspect)
        };
        if self.pose_hover != hovered {
            self.pose_hover = hovered;
            return true;
        }
        false
    }

    pub(crate) fn pose_pointer_up(&mut self) -> bool {
        if self.app_mode != AppMode::Pose {
            return false;
        }
        if let Some(modal) = self.pose_modal.as_ref() {
            if modal.press_driven {
                self.confirm_pose_modal();
                return true;
            }
        }
        false
    }

    /// Right button: cancel the active modal, otherwise clear the selection.
    pub(crate) fn pose_right_click(&mut self) -> bool {
        if self.app_mode != AppMode::Pose {
            return false;
        }
        if self.pose_modal.is_some() {
            self.cancel_pose_modal();
            return true;
        }
        if self.pose_selected.is_some() {
            self.select_pose_controller(None);
            return true;
        }
        false
    }

    pub(crate) fn confirm_pose_modal(&mut self) {
        if let Some(modal) = self.pose_modal.take() {
            if modal.active {
                self.flash_pose(format!("已确认：{}", modal.label));
            }
        }
    }

    pub(crate) fn cancel_pose_modal(&mut self) {
        if let Some(modal) = self.pose_modal.take() {
            if modal.active {
                if let Ok(mut pose) = self.pose.lock() {
                    *pose = modal.start_pose;
                }
                self.pose_values = modal.start_values;
                self.flash_pose("已取消");
            }
        }
    }

    /// Re-evaluate the active modal at \`point\` (reference px).
    fn apply_pose_modal_at(&mut self, point: [f32; 2], from_move: bool) {
        let Some(mut modal) = self.pose_modal.take() else { return };
        if modal.press_driven && !modal.active {
            if !from_move {
                self.pose_modal = Some(modal);
                return;
            }
            let dx = point[0] - modal.start_mouse[0];
            let dy = point[1] - modal.start_mouse[1];
            if (dx * dx + dy * dy).sqrt() < DRAG_THRESHOLD_PX {
                self.pose_modal = Some(modal);
                return;
            }
            modal.active = true;
        }
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { self.pose_modal = Some(modal); return };
        let Ok(camera) = self.camera.lock().map(|camera| *camera) else { self.pose_modal = Some(modal); return };
        let Some((view_projection, aspect)) = self.pose_view_projection() else { self.pose_modal = Some(modal); return };
        let Some(def) = controller_by_id(modal.id) else { self.pose_modal = Some(modal); return };
        let mut pose = modal.start_pose.clone();
        let mut values = modal.start_values;
        let dx = point[0] - modal.start_mouse[0];
        let dy = point[1] - modal.start_mouse[1];
        match (modal.kind, finger_slot(def)) {
            (PoseModalKind::Move, Some((side, finger))) => {
                let length = finger_length_px(&rig.bind, &modal.start_pose, view_projection, aspect, def.bone)
                    .unwrap_or(140.0);
                let full = (length * 0.75).max(50.0);
                let mut mx = dx;
                // The vertical gizmo arrow locks the horizontal component.
                if modal.axis == Some(PoseAxis::Z) {
                    mx = 0.0;
                }
                if finger == 0 {
                    let start_opposition = modal.start_values.thumb_opposition[side];
                    let opposition = (start_opposition + dy / full).clamp(0.0, 1.0);
                    values.thumb_opposition[side] = opposition;
                    let start_curl = modal.start_values.finger_curl[side][0];
                    if modal.axis != Some(PoseAxis::Z) {
                        // Thumb flexion: drag outward from the palm, mirrored
                        // for the right hand so both sides feel alike.
                        let direction = if side == 0 { -1.0 } else { 1.0 };
                        let curl = (start_curl + mx * aspect * direction / full).clamp(0.0, 1.0);
                        values.finger_curl[side][0] = curl;
                    }
                    modal.label = format!(
                        "{} 对掌 {:.0}% · 屈曲 {:.0}%",
                        def.label,
                        values.thumb_opposition[side] * 100.0,
                        values.finger_curl[side][0] * 100.0
                    );
                } else {
                    let start = modal.start_values.finger_curl[side][finger];
                    let curl = (start + dy / full).clamp(0.0, 1.0);
                    values.finger_curl[side][finger] = curl;
                    modal.label = format!("{} 屈曲 {:.0}%", def.label, curl * 100.0);
                }
                apply_finger_controllers(&rig.bind, &mut pose, &values);
            }
            (PoseModalKind::Rotate, _) => {
                let delta = if !modal.num_buf.is_empty() {
                    // Once a number is typed it overrides the pointer; a
                    // partial entry like "-" holds at 0 until it parses.
                    modal.num_buf.parse::<f32>().unwrap_or(0.0)
                } else if modal.ring_drag {
                    // The gizmo ring is round on screen: correct the x axis
                    // by the panel aspect before taking the pointer angle.
                    let dx0 = (modal.start_mouse[0] - modal.pivot[0]) * aspect;
                    let dx1 = (point[0] - modal.pivot[0]) * aspect;
                    let a0 = (modal.start_mouse[1] - modal.pivot[1]).atan2(dx0);
                    let a1 = (point[1] - modal.pivot[1]).atan2(dx1);
                    wrap_degrees((a1 - a0).to_degrees())
                } else {
                    dx * 0.45
                };
                if let Some(index) = rig.bind.bone_index(def.bone) {
                    match modal.axis {
                        Some(axis) => {
                            let mut angles = modal.start_pose.axis_degrees(index);
                            let slot = axis.index();
                            angles[slot] = wrap_degrees(angles[slot] + delta);
                            pose.angles[index] = angles;
                        }
                        None => {
                            let axis_sha = camera_screen_rotation_axis_sha(camera.yaw, camera.pitch);
                            if axis_sha.length_squared() > 1e-6 {
                                let delta_matrix = Mat3::from_axis_angle(axis_sha.normalize(), delta.to_radians());
                                pose.apply_world_delta(&rig.bind, index, delta_matrix);
                            }
                        }
                    }
                }
                let axis_text = match modal.axis {
                    Some(axis) => format!("轴 {}", axis.label()),
                    None => "屏幕轴".to_string(),
                };
                let input_text = if modal.num_buf.is_empty() { "" } else { " · 数字输入" };
                modal.label = format!("旋转 {:+.1}° · {axis_text}{input_text}", delta);
            }
            (PoseModalKind::Move, None) => match def.id {
                "jaw" | "lid_upper_l" | "lid_upper_r" | "brow_l" | "brow_r" => {
                    let u = face_scale_px(&rig.bind, &modal.start_pose, view_projection, aspect).unwrap_or(110.0);
                    match def.id {
                        "jaw" => {
                            values.jaw = (modal.start_values.jaw + dy / (0.95 * u)).clamp(0.0, 1.0);
                            modal.label = format!("张口 {:.0}%", values.jaw * 100.0);
                        }
                        "lid_upper_l" | "lid_upper_r" => {
                            let start = if def.id == "lid_upper_l" { modal.start_values.blink_l } else { modal.start_values.blink_r };
                            let blink = (start + dy / (0.80 * u)).clamp(0.0, 1.0);
                            if def.id == "lid_upper_l" { values.blink_l = blink; } else { values.blink_r = blink; }
                            modal.label = format!("上睑 {:.0}%", blink * 100.0);
                        }
                        _ => {
                            let start = if def.id == "brow_l" { modal.start_values.brow_l } else { modal.start_values.brow_r };
                            let brow = (start - dy / (0.75 * u)).clamp(-1.0, 1.0);
                            if def.id == "brow_l" { values.brow_l = brow; } else { values.brow_r = brow; }
                            modal.label = format!("眉 {}", format_brow(brow));
                        }
                    }
                    apply_face_controllers(&rig.bind, &mut pose, &values);
                }
                "eye_l" | "eye_r" => {
                    let u = face_scale_px(&rig.bind, &modal.start_pose, view_projection, aspect).unwrap_or(110.0);
                    let start = if def.id == "eye_l" { modal.start_values.gaze_l } else { modal.start_values.gaze_r };
                    let gaze = [
                        (start[0] + dx / (0.55 * u)).clamp(-1.0, 1.0),
                        (start[1] + dy / (0.55 * u)).clamp(-1.0, 1.0),
                    ];
                    if def.id == "eye_l" { values.gaze_l = gaze; } else { values.gaze_r = gaze; }
                    let pitch_scale: f32 = if gaze[1] >= 0.0 { 25.0 } else { 20.0 };
                    modal.label = format!("注视 偏航 {:+.0}° 俯仰 {:+.0}°", gaze[0] * 30.0, gaze[1] * pitch_scale);
                    apply_face_controllers(&rig.bind, &mut pose, &values);
                }
                _ => {
                    let (right, up, _) = camera_basis_sha(camera.yaw, camera.pitch);
                    let (mut mx, mut my) = (dx, dy);
                    match modal.axis {
                        Some(PoseAxis::X) => my = 0.0,
                        Some(_) => mx = 0.0,
                        None => {}
                    }
                    let joints = compute_joint_matrices(&rig.bind, &modal.start_pose);
                    let anchor = controller_anchor(&rig.bind, &joints, def).unwrap_or(Vec3::ZERO);
                    let (per_px_x, per_px_y) = world_per_px(rig.center, rig.radius, camera, aspect, anchor);
                    let delta_world = right * (mx * per_px_x) + up * (-my * per_px_y);
                    if let Some(chain) = def.ik_chain {
                        if let Some(target) = modal.start_ik_target {
                            let default_pole = if chain[0].starts_with("upper_arm") {
                                Vec3::new(0.0, 1.0, 0.0)
                            } else {
                                Vec3::new(0.0, -1.0, 0.0)
                            };
                            solve_two_bone_ik(&rig.bind, &mut pose, chain, target + delta_world, default_pole);
                            modal.label = format!(
                                "IK 目标 Δ({:+.2}, {:+.2}, {:+.2})",
                                delta_world.x, delta_world.y, delta_world.z
                            );
                        }
                    } else {
                        let bone = if def.id == "root" { "root" } else { "pelvis" };
                        if let Some(index) = rig.bind.bone_index(bone) {
                            pose.translations[index] = modal.start_translation + delta_world;
                            modal.label = format!("移动 Δ({mx:+.0}, {my:+.0}) px");
                        }
                    }
                }
            },
            (PoseModalKind::Scale, _) => {
                let d0 = ((modal.start_mouse[0] - modal.pivot[0]).powi(2)
                    + (modal.start_mouse[1] - modal.pivot[1]).powi(2))
                .sqrt()
                .max(8.0);
                let d1 = ((point[0] - modal.pivot[0]).powi(2) + (point[1] - modal.pivot[1]).powi(2)).sqrt();
                let factor = (d1 / d0).clamp(0.25, 4.0);
                let scale = (modal.start_scale * factor).clamp(0.3, 3.0);
                if let Some(index) = rig.bind.bone_index("root") {
                    pose.set_scale(index, scale);
                }
                modal.label = format!("缩放 ×{scale:.2}");
            }
        }
        if let Ok(mut guard) = self.pose.lock() {
            *guard = pose;
        }
        self.pose_values = values;
        self.pose_modal = Some(modal);
    }

    pub(crate) fn handle_pose_key(&mut self, event: &gpui_kit::KeyDownEvent) -> bool {
        let key = normalize_pose_key(&event.keystroke.key);
        self.handle_pose_key_named(
            &key,
            event.is_held,
            event.keystroke.modifiers.shift,
            event.keystroke.modifiers.control,
            event.keystroke.modifiers.alt,
        )
    }

    /// Keyboard entry shared by GPUI and the native child window. Returns
    /// \`true\` when the key was consumed by the pose layer (so fixed-view
    /// shortcuts are skipped).
    pub(crate) fn handle_pose_key_named(
        &mut self,
        raw_key: &str,
        is_held: bool,
        shift: bool,
        control: bool,
        alt: bool,
    ) -> bool {
        let key = normalize_pose_key(raw_key);
        if self.app_mode != AppMode::Pose {
            // Edit mode keeps the legacy reset shortcut.
            if !is_held && key == "r" && !control && !alt {
                if let Ok(mut pose) = self.pose.lock() {
                    if shift {
                        pose.reset_all();
                    } else if let Some(index) = self.selected() {
                        pose.reset_bone(index);
                    }
                }
                self.pose_values = ControllerValues::default();
                return true;
            }
            return false;
        }
        if is_held {
            return matches!(
                key.as_str(),
                "r" | "g" | "s" | "x" | "y" | "z" | "1" | "2" | "3" | "\u{1b}" | "\n" | "\u{8}" | "." | "-"
            );
        }
        if control {
            return false;
        }
        if self.pose_modal.is_some() {
            let cursor = self
                .pose_cursor
                .unwrap_or_else(|| self.pose_modal.as_ref().map(|modal| modal.start_mouse).unwrap_or([0.0, 0.0]));
            let action = {
                let modal = self.pose_modal.as_ref().expect("checked above");
                if modal.press_driven && !modal.active {
                    match key.as_str() {
                        "\u{1b}" => 1,
                        "\n" => 2,
                        _ => 0,
                    }
                } else {
                    match key.as_str() {
                        "\u{1b}" => 1,
                        "\n" => 2,
                        "x" | "y" | "z" => 3,
                        _ if modal.kind == PoseModalKind::Rotate
                            && (key == "."
                                || key == "-"
                                || key == "\u{8}"
                                || (key.len() == 1 && key.as_bytes()[0].is_ascii_digit())) =>
                        {
                            4
                        }
                        _ => 0,
                    }
                }
            };
            match action {
                1 => {
                    self.cancel_pose_modal();
                    return true;
                }
                2 => {
                    self.confirm_pose_modal();
                    return true;
                }
                3 => {
                    let axis = match key.as_str() {
                        "x" => PoseAxis::X,
                        "y" => PoseAxis::Y,
                        _ => PoseAxis::Z,
                    };
                    if let Some(modal) = self.pose_modal.as_mut() {
                        let body = controller_by_id(modal.id).map(|def| def.group == ControllerGroup::Body).unwrap_or(false);
                        if body && matches!(modal.kind, PoseModalKind::Rotate | PoseModalKind::Move) {
                            modal.axis = if modal.axis == Some(axis) { None } else { Some(axis) };
                        }
                    }
                    self.apply_pose_modal_at(cursor, false);
                    return true;
                }
                4 => {
                    if let Some(modal) = self.pose_modal.as_mut() {
                        if key == "\u{8}" {
                            modal.num_buf.pop();
                        } else if modal.num_buf.len() < 8 {
                            modal.num_buf.push_str(&key);
                        }
                    }
                    self.apply_pose_modal_at(cursor, false);
                    return true;
                }
                _ => {
                    // Swallow remaining single-character keys so fixed-view
                    // shortcuts (4/5/6/8/9) cannot move the camera mid-transform.
                    return key.chars().count() == 1;
                }
            }
        }
        if alt {
            return match key.as_str() {
                "a" => {
                    self.select_pose_controller(None);
                    true
                }
                "r" | "g" | "s" => {
                    self.reset_pose_selected(&key);
                    true
                }
                _ => false,
            };
        }
        match key.as_str() {
            "r" | "g" | "s" => {
                let Some(selected) = self.pose_selected else {
                    self.flash_pose("先用左键选中一个控制器");
                    return true;
                };
                let kind = match key.as_str() {
                    "r" => PoseModalKind::Rotate,
                    "g" => PoseModalKind::Move,
                    _ => PoseModalKind::Scale,
                };
                let layouts = self.pose_layout();
                let pivot = layouts
                    .iter()
                    .find(|layout| layout.id == selected)
                    .map(|layout| layout.form.center());
                let start_mouse = self.pose_cursor.or(pivot).unwrap_or([640.0, 640.0]);
                self.begin_pose_modal(kind, selected, false, false, pivot, start_mouse);
                true
            }
            "\u{1b}" => {
                if self.pose_selected.is_some() {
                    self.select_pose_controller(None);
                }
                true
            }
            "1" => {
                self.set_pose_view(PoseView::Body);
                true
            }
            "2" => {
                self.set_pose_view(PoseView::Face);
                true
            }
            "3" => {
                self.toggle_hand_view();
                true
            }
            _ => false,
        }
    }

    /// Clear one finger's controller values (Alt+R / Alt+G on a finger row).
    fn clear_finger_controller(&mut self, side: usize, finger: usize) {
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { return };
        let mut values = self.pose_values;
        values.finger_curl[side][finger] = 0.0;
        if finger == 0 {
            values.thumb_opposition[side] = 0.0;
        }
        self.pose_values = values;
        if let Ok(mut pose) = self.pose.lock() {
            apply_finger_controllers(&rig.bind, &mut pose, &values);
        }
    }

    /// Alt+R / Alt+G / Alt+S: clear one transform channel of the selected
    /// controller (Blender's "clear rotation / location / scale").
    fn reset_pose_selected(&mut self, key: &str) {
        let Some(id) = self.pose_selected else {
            self.flash_pose("先用左键选中一个控制器");
            return;
        };
        let Some(def) = controller_by_id(id) else { return };
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { return };
        let mut message: Option<String> = None;
        match key {
            "r" => {
                if let Some((side, finger)) = finger_slot(def) {
                    self.clear_finger_controller(side, finger);
                } else if !def.can_rotate {
                    message = Some(format!("{} 没有旋转量", def.label));
                } else if let Ok(mut pose) = self.pose.lock() {
                    // Clear rotation only: keep root translation/scale.
                    // IK controls clear the whole chain (root + mid bends the limb).
                    if let Some(chain) = def.ik_chain {
                        for bone in chain {
                            if let Some(index) = rig.bind.bone_index(bone) {
                                pose.angles[index] = [0.0; 3];
                            }
                        }
                    } else if let Some(index) = rig.bind.bone_index(def.bone) {
                        pose.angles[index] = [0.0; 3];
                    }
                }
            }
            "g" => {
                if let Some((side, finger)) = finger_slot(def) {
                    self.clear_finger_controller(side, finger);
                } else if !def.can_move {
                    message = Some(format!("{} 没有位置量", def.label));
                } else if def.group == ControllerGroup::Body {
                    if let Ok(mut pose) = self.pose.lock() {
                        if let Some(chain) = def.ik_chain {
                            for bone in chain {
                                if let Some(index) = rig.bind.bone_index(bone) {
                                    pose.reset_bone(index);
                                }
                            }
                        } else {
                            let bone = if def.id == "root" { "root" } else { "pelvis" };
                            if let Some(index) = rig.bind.bone_index(bone) {
                                pose.translations[index] = Vec3::ZERO;
                            }
                        }
                    }
                } else {
                    let mut values = self.pose_values;
                    match id {
                        "jaw" => values.jaw = 0.0,
                        "lid_upper_l" => values.blink_l = 0.0,
                        "lid_upper_r" => values.blink_r = 0.0,
                        "brow_l" => values.brow_l = 0.0,
                        "brow_r" => values.brow_r = 0.0,
                        "eye_l" => values.gaze_l = [0.0, 0.0],
                        "eye_r" => values.gaze_r = [0.0, 0.0],
                        _ => {}
                    }
                    self.pose_values = values;
                    if let Ok(mut pose) = self.pose.lock() {
                        apply_face_controllers(&rig.bind, &mut pose, &values);
                    }
                }
            }
            "s" => {
                if !def.can_scale {
                    message = Some("缩放仅作用于 root".to_string());
                } else if let Ok(mut pose) = self.pose.lock() {
                    if let Some(index) = rig.bind.bone_index("root") {
                        pose.set_scale(index, 1.0);
                    }
                }
            }
            _ => {}
        }
        if let Some(message) = message {
            self.flash_pose(message);
        }
    }

    /// One-line value of a controller for the left list ("42%", "X+12° …").
    pub(crate) fn pose_controller_value(&self, def: &ControllerDef) -> String {
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { return String::new() };
        let Ok(pose) = self.pose.lock() else { return String::new() };
        match def.group {
            ControllerGroup::Body => {
                if let Some(chain) = def.ik_chain {
                    // IK writes the upper limb bones, not the end bone, so read
                    // the mid joint (or the root joint when the mid is straight)
                    // to show the live bend in the list.
                    let angles_of = |bone: &str| rig.bind.bone_index(bone).map(|index| pose.axis_degrees(index)).unwrap_or([0.0; 3]);
                    let mid = angles_of(chain[1]);
                    let root = angles_of(chain[0]);
                    if !mid.iter().all(|value| value.abs() < 0.05) {
                        format_angles(mid)
                    } else if !root.iter().all(|value| value.abs() < 0.05) {
                        format_angles(root)
                    } else {
                        "IK".to_string()
                    }
                } else if def.id == "root" || def.id == "cog" {
                    if def.id == "root" {
                        let scale = rig.bind.bone_index("root").map(|index| pose.scale(index)).unwrap_or(1.0);
                        if (scale - 1.0).abs() > 1e-3 {
                            return format!("×{scale:.2}");
                        }
                    }
                    let bone = if def.id == "root" { "root" } else { "pelvis" };
                    let translation = rig.bind.bone_index(bone).map(|index| pose.translation(index)).unwrap_or(Vec3::ZERO);
                    if translation.length() > 1e-3 {
                        return format!("Δ({:+.1},{:+.1},{:+.1})", translation.x, translation.y, translation.z);
                    }
                    let angles = rig.bind.bone_index(def.bone).map(|index| pose.axis_degrees(index)).unwrap_or([0.0; 3]);
                    format_angles(angles)
                } else {
                    let angles = rig.bind.bone_index(def.bone).map(|index| pose.axis_degrees(index)).unwrap_or([0.0; 3]);
                    format_angles(angles)
                }
            }
            ControllerGroup::Face => {
                let values = &self.pose_values;
                match def.id {
                    "jaw" => format!("{:.0}%", values.jaw * 100.0),
                    "lid_upper_l" => format!("{:.0}%", values.blink_l * 100.0),
                    "lid_upper_r" => format!("{:.0}%", values.blink_r * 100.0),
                    "brow_l" => format_brow(values.brow_l),
                    "brow_r" => format_brow(values.brow_r),
                    "eye_l" => format_gaze(values.gaze_l),
                    "eye_r" => format_gaze(values.gaze_r),
                    _ => String::new(),
                }
            }
            ControllerGroup::Hand => {
                let Some((side, finger)) = finger_slot(def) else { return String::new() };
                let values = &self.pose_values;
                if finger == 0 {
                    format!(
                        "对{:.0}% 屈{:.0}%",
                        values.thumb_opposition[side] * 100.0,
                        values.finger_curl[side][0] * 100.0
                    )
                } else {
                    format!("屈{:.0}%", values.finger_curl[side][finger] * 100.0)
                }
            }
        }
    }

    /// Right inspector "姿态" card lines.
    pub(crate) fn pose_panel_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = vec!["姿态 · 控制器".to_string()];
        lines.push(format!("视图：{}（滚轮放大到面部/手部自动切换控制器）", self.pose_view_label()));
        if let Some(modal) = &self.pose_modal {
            if modal.active {
                lines.push(format!(
                    "{} · {}（左键/Enter 确认，右键/Esc 取消）",
                    modal.kind.label(),
                    modal.label
                ));
            }
        }
        match self.pose_selected.and_then(controller_by_id) {
            Some(def) => {
                lines.push(format!("选中控制器：{}（{}）", def.label, def.id));
                lines.push(format!("驱动骨骼：{}", def.bone));
                lines.push(format!("当前值：{}", self.pose_controller_value(def)));
                lines.push(
                    if def.group == ControllerGroup::Hand {
                        "拖拽/G：上下=屈曲（拇指=对掌），拇指左右=屈曲 · Alt+R/G 清除".to_string()
                    } else {
                        "R 旋转 · G 移动 · S 缩放(root) · Alt+R/G/S 清除".to_string()
                    },
                );
            }
            None => {
                lines.push("未选中控制器".to_string());
                lines.push("左键点击控制器或左侧列表选中".to_string());
                lines.push("R 旋转 · G 移动 · Alt+R/G/S 清除".to_string());
                lines.push("1 全身 · 2 面部特写 · 3 手部特写（再按切换左右）· 右键/Esc 取消".to_string());
            }
        }
        if let Some((message, at)) = &self.pose_msg {
            if at.elapsed().as_secs_f32() < 3.0 {
                lines.push(message.clone());
            }
        }
        lines.push(format!(
            "显示骨骼（叠加）：{}",
            if self.pose_show_bones { "开" } else { "关" }
        ));
        lines
    }
}
