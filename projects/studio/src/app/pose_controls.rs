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
    config::{HEIGHT, RUNTIME_JOINT_CAPACITY},
    pose::{
        ControllerDef, ControllerGroup, ControllerKind, ControllerSide, ControllerValues, GizmoHit,
        PoseState, FACE_VIEW_ZOOM, apply_face_controllers, apply_finger_controllers,
        camera_basis_sha, camera_screen_rotation_axis_sha, compute_joint_matrices,
        controller_by_id, face_scale_px, finger_length_px, finger_slot,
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
    let depth = if camera.orthographic {
        distance
    } else {
        (point_scene - eye).dot(-direction).max(0.05)
    };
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
                .unwrap_or_else(|_| PoseState::rest(RUNTIME_JOINT_CAPACITY));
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
                PoseView::Face => (0.0, 0.0, POSE_FACE_ZOOM, anchor_scene("head.x", 0.42)),
                PoseView::Hand(left) => {
                    self.pose_hand_side = left;
                    let bone = if left { "hand.l" } else { "hand.r" };
                    (0.0, POSE_HAND_PITCH, POSE_HAND_ZOOM, anchor_scene(bone, 0.55))
                }
            };
            if let Ok(mut camera) = self.camera.lock() {
                camera.orthographic = false;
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

    pub(crate) fn selected_fk(&self) -> Option<bool> {
        let id = self.pose_selected?;
        controller_by_id(id)?.ik_chain?;
        Some(self.pose.lock().ok()?.arp_fk_active(id))
    }

    pub(crate) fn switch_selected_fk(&mut self, fk: bool) {
        self.set_selected_fk_influence(if fk { 1.0 } else { 0.0 });
    }

    pub(crate) fn selected_fk_influence(&self) -> Option<f32> {
        self.pose.lock().ok()?.arp_fk_influence(self.pose_selected?)
    }

    pub(crate) fn set_selected_fk_influence(&mut self, influence: f32) {
        let Some(id) = self.pose_selected else { return };
        self.cancel_pose_modal();
        let Some(rig) = self.shared_rig.get() else { return };
        let Ok(mut pose) = self.pose.lock() else { return };
        let ok = pose.set_arp_fk_influence(&rig.bind, id, influence);
        drop(pose);
        if !ok { self.flash_pose("当前骨架缺少切换所需的肢体骨骼"); }
        self.sync_pose_overlay();
    }

    pub(crate) fn match_selected_limb(&mut self, to_fk: bool) {
        let Some(id) = self.pose_selected else { return };
        self.cancel_pose_modal();
        let Some(rig) = self.shared_rig.get() else { return };
        let Ok(mut pose) = self.pose.lock() else { return };
        let matched = if to_fk {
            pose.match_arp_fk(&rig.bind, id)
        } else {
            pose.match_arp_ik(&rig.bind, id)
        };
        drop(pose);
        if !matched { self.flash_pose("无法匹配当前肢体，已保留原姿态"); }
        self.sync_pose_overlay();
    }

    pub(crate) fn set_selected_fk_angles(&mut self, degrees: [f32; 3]) {
        let Some(id) = self.pose_selected else { return };
        let Some(rig) = self.shared_rig.get() else { return };
        let Ok(mut pose) = self.pose.lock() else { return };
        let Some(mut angles) = pose.arp_fk_angles(id) else { return };
        angles[self.fk_segment] = Vec3::from_array(degrees.map(f32::to_radians));
        pose.change_arp_fk_angles(&rig.bind, id, angles);
        drop(pose);
        self.sync_pose_overlay();
    }

    pub(crate) fn selected_fk_length(&self) -> Option<f32> {
        let id = self.pose_selected?;
        let pose = self.pose.lock().ok()?;
        if !pose.arp_fk_active(id) {
            return None;
        }
        pose.arp_fk_length(id)
    }

    pub(crate) fn selected_fk_toes(&self) -> Option<[f32; 3]> {
        let id = self.pose_selected?;
        let pose = self.pose.lock().ok()?;
        if !pose.arp_fk_active(id) {
            return None;
        }
        Some(pose.arp_fk_toes(id)?.to_array().map(f32::to_degrees))
    }

    pub(crate) fn set_selected_fk_length(&mut self, length: f32) {
        self.edit_selected_fk(|pose, bind, id| pose.change_arp_fk_length(bind, id, length));
    }

    pub(crate) fn set_selected_fk_toes(&mut self, degrees: [f32; 3]) {
        let local = Vec3::from_array(degrees.map(f32::to_radians));
        self.edit_selected_fk(|pose, bind, id| pose.change_arp_fk_toes(bind, id, local));
    }

    fn edit_selected_fk(
        &mut self,
        edit: impl FnOnce(&mut PoseState, &crate::pose::RigBind, &str) -> bool,
    ) {
        let Some(id) = self.pose_selected else { return };
        let Some(rig) = self.shared_rig.get() else { return };
        let Ok(mut pose) = self.pose.lock() else { return };
        let applied = edit(&mut pose, &rig.bind, id);
        drop(pose);
        if !applied {
            self.flash_pose("当前骨架无法应用 FK 控制");
        }
        self.sync_pose_overlay();
    }

    pub(crate) fn selected_ik_channels(&self) -> Option<[f32; 3]> {
        let id = self.pose_selected?;
        let chain = controller_by_id(id)?.ik_chain?;
        let rig = self.shared_rig.get()?;
        let [Some(_), Some(_), Some(end)] = chain.map(|name| rig.bind.bone_index(name)) else { return None };
        let pose = self.pose.lock().ok()?;
        if pose.arp_fk_influence(id)? == 1.0 { return None; }
        let (length, influence) = pose.arp_stretch(end)?;
        Some([length, influence, pose.arp_ik_twist(id)?])
    }

    pub(crate) fn selected_foot_channels(&self) -> Option<[f32; 5]> {
        if self.selected_fk_influence()? == 1.0 { return None; }
        let rig = self.shared_rig.get()?;
        let pose = self.pose.lock().ok()?;
        let cursor = pose.arp_foot_cursor(&rig.bind, self.pose_selected?)?;
        let toe = pose.arp_toe_rotation(&rig.bind, self.pose_selected?)?;
        Some([cursor.x, cursor.z, toe.x.to_degrees(), toe.y.to_degrees(), toe.z.to_degrees()])
    }

    pub(crate) fn set_selected_toe_rotation(&mut self, angles: [f32; 3]) {
        let local = Vec3::from_array(angles.map(f32::to_radians));
        self.edit_selected_ik(|pose, bind, id| pose.change_arp_toe_rotation(bind, id, local));
    }

    pub(crate) fn set_selected_foot_cursor(&mut self, [roll, bank]: [f32; 2]) {
        self.edit_selected_ik(|pose, bind, id| pose.change_arp_foot_cursor(bind, id, Vec3::new(roll, 0.0, bank)));
    }

    pub(crate) fn set_selected_ik_twist(&mut self, angle: f32) {
        self.edit_selected_ik(|pose, bind, id| {
            pose.change_arp_ik_twist(bind, id, angle);
            true
        });
    }

    pub(crate) fn set_selected_ik_stretch(&mut self, length: f32, influence: f32) {
        self.edit_selected_ik(|pose, bind, id| {
            let Some(chain) = controller_by_id(id).and_then(|def| def.ik_chain) else { return false };
            pose.change_arp_stretch(bind, chain, length, influence);
            true
        });
    }

    fn edit_selected_ik(&mut self, edit: impl FnOnce(&mut PoseState, &crate::pose::RigBind, &str) -> bool) {
        let Some(id) = self.pose_selected else { return };
        let Some(rig) = self.shared_rig.get() else { return };
        let Ok(mut pose) = self.pose.lock() else { return };
        let applied = pose.edit_arp_ik(&rig.bind, id, |next| edit(next, &rig.bind, id));
        drop(pose);
        if !applied { self.flash_pose("当前骨架无法应用 IK 控制"); }
        self.sync_pose_overlay();
    }

    /// One-line value of a controller for the left list ("42%", "X+12° …").
    pub(crate) fn pose_controller_value(&self, def: &ControllerDef) -> String {
        let shared = self.shared_rig.clone();
        let Some(rig) = shared.get() else { return String::new() };
        let Ok(pose) = self.pose.lock() else { return String::new() };
        match def.group {
            ControllerGroup::Body => {
                if let Some(chain) = def.ik_chain {
                    if pose.arp_fk_active(def.id) { return "FK".into(); }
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
                        let scale = rig.bind.bone_index("root.x").map(|index| pose.scale(index)).unwrap_or(1.0);
                        if (scale - 1.0).abs() > 1e-3 {
                            return format!("×{scale:.2}");
                        }
                    }
                    let bone = if def.id == "root" { "root.x" } else { "spine_01.x" };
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

mod pointer;

mod keyboard;
