use super::*;

impl StudioPrototype {
    pub(super) fn begin_pose_modal_axis(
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

    pub(super) fn begin_pose_modal(
        &mut self,
        kind: PoseModalKind,
        id: &'static str,
        press_driven: bool,
        ring_drag: bool,
        pivot: Option<[f32; 2]>,
        start_mouse: [f32; 2],
    ) -> bool {
        let Some(def) = controller_by_id(id) else {
            return false;
        };
        if kind == PoseModalKind::Move && self.pose.lock().is_ok_and(|p| p.arp_fk_influence(id) == Some(1.0)) {
            self.flash_pose("FK 模式下请旋转关节");
            return false;
        }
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
        let Some(rig) = shared.get() else {
            return false;
        };
        let start_pose = self
            .pose
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| PoseState::rest(RUNTIME_JOINT_CAPACITY));
        let start_translation = match def.id {
            "root" => rig
                .bind
                .bone_index("root.x")
                .map(|index| start_pose.translation(index))
                .unwrap_or(Vec3::ZERO),
            _ => Vec3::ZERO,
        };
        let start_ik_target = def
            .ik_chain
            .and_then(|chain| ik_end_position(&rig.bind, &start_pose, chain));
        let start_scale = rig
            .bind
            .bone_index("root.x")
            .map(|index| start_pose.scale(index))
            .unwrap_or(1.0);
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
    pub(crate) fn pose_pointer_down(
        &mut self,
        position: Point<Pixels>,
        modifiers: ViewportModifiers,
    ) -> bool {
        if self.app_mode != AppMode::Pose {
            return false;
        }
        if modifiers.shift || modifiers.control || modifiers.alt {
            // Modifier drags keep the legacy behaviour (Alt+drag rotate bone,
            // Shift+drag pan, orbit).
            return false;
        }
        let Some(point) = self.image_pixels(position) else {
            return false;
        };
        self.pose_cursor = Some(point);
        if self.pose_modal.is_some() {
            self.confirm_pose_modal();
            return true;
        }
        let aspect = self
            .viewport_aspect
            .lock()
            .map(|guard| *guard)
            .unwrap_or(1.0);
        let layouts = self.pose_layout();
        if let Some(selected) = self.pose_selected {
            if let Some(hit) = hit_test_gizmo(&layouts, selected, point, aspect) {
                let center = layouts
                    .iter()
                    .find(|layout| layout.id == selected)
                    .map(|layout| layout.form.center())
                    .unwrap_or(point);
                let started = match hit {
                    GizmoHit::Rotate => self.begin_pose_modal(
                        PoseModalKind::Rotate,
                        selected,
                        true,
                        true,
                        Some(center),
                        point,
                    ),
                    GizmoHit::MoveRight => self.begin_pose_modal_axis(
                        PoseModalKind::Move,
                        selected,
                        Some(PoseAxis::X),
                        point,
                    ),
                    GizmoHit::MoveUp => self.begin_pose_modal_axis(
                        PoseModalKind::Move,
                        selected,
                        Some(PoseAxis::Z),
                        point,
                    ),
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
                let full_fk = self.pose.lock().is_ok_and(|pose| pose.arp_fk_influence(id) == Some(1.0));
                let kind = if full_fk || (def.kind == ControllerKind::Ring && !def.can_move) {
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
        let aspect = self
            .viewport_aspect
            .lock()
            .map(|guard| *guard)
            .unwrap_or(1.0);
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

    /// Normal release commits before CaptureLost. Only an unfinished pointer
    /// gesture needs rollback; keyboard G/R/S does not own mouse capture.
    pub(crate) fn interrupt_pose_drag(&mut self) -> bool {
        if !self.pose_modal.as_ref().is_some_and(|m| m.press_driven) {
            return false;
        }
        self.cancel_pose_modal();
        self.pose_hover = None;
        self.pose_cursor = None;
        self.drag_origin = None;
        true
    }

    pub(crate) fn pose_pointer_up(&mut self, position: Point<Pixels>) -> bool {
        if self.app_mode != AppMode::Pose {
            return false;
        }
        if let Some(modal) = self.pose_modal.as_ref() {
            if modal.press_driven {
                if let Some(point) = self.image_pixels(position) {
                    self.apply_pose_modal_at(point, true);
                }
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
    pub(super) fn apply_pose_modal_at(&mut self, point: [f32; 2], from_move: bool) {
        let Some(mut modal) = self.pose_modal.take() else {
            return;
        };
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
        let Some(rig) = shared.get() else {
            self.pose_modal = Some(modal);
            return;
        };
        let Ok(camera) = self.camera.lock().map(|camera| *camera) else {
            self.pose_modal = Some(modal);
            return;
        };
        let Some((view_projection, aspect)) = self.pose_view_projection() else {
            self.pose_modal = Some(modal);
            return;
        };
        let Some(def) = controller_by_id(modal.id) else {
            self.pose_modal = Some(modal);
            return;
        };
        let mut pose = modal.start_pose.clone();
        let mut values = modal.start_values;
        let dx = point[0] - modal.start_mouse[0];
        let dy = point[1] - modal.start_mouse[1];
        match (modal.kind, finger_slot(def)) {
            (PoseModalKind::Move, Some((side, finger))) => {
                let length = finger_length_px(
                    &rig.bind,
                    &modal.start_pose,
                    view_projection,
                    aspect,
                    def.bone,
                )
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
                if pose.arp_fk_active(def.id) {
                    if let Some(mut angles) = pose.arp_fk_angles(def.id) {
                        let segment = &mut angles[self.fk_segment];
                        if let Some(axis) = modal.axis {
                            let slot = axis.index();
                            segment[slot] = wrap_degrees(segment[slot].to_degrees() + delta).to_radians();
                        } else {
                            let rotation = Mat3::from_rotation_z(segment.z) * Mat3::from_rotation_y(segment.y)
                                * Mat3::from_rotation_x(segment.x);
                            let camera_axis = camera_screen_rotation_axis_sha(camera.yaw, camera.pitch);
                            let chain = def.ik_chain.unwrap();
                            let joint = rig.bind.bone_index(chain[self.fk_segment]).unwrap();
                            let axis = rig.bind.world_rotation(joint, &pose).transpose() * camera_axis;
                            let rotated = rotation * Mat3::from_axis_angle(axis.normalize(), delta.to_radians());
                            let (z, y, x) = rotated.to_euler(glam::EulerRot::ZYX);
                            *segment = Vec3::new(x, y, z);
                        }
                        pose.change_arp_fk_angles(&rig.bind, def.id, angles);
                    }
                } else if let Some(index) = rig.bind.bone_index(def.bone) {
                    match modal.axis {
                        axis if def.id == "cog" => {
                            let direction = if let Some(axis) = axis {
                                let root = rig.bind.world_rotation(index, &modal.start_pose);
                                [root.x_axis, -root.y_axis, -root.z_axis][axis.index()]
                            } else {
                                camera_screen_rotation_axis_sha(camera.yaw, camera.pitch)
                            };
                            if direction.length_squared() > 1e-6 {
                                pose.apply_arp_cog(&rig.bind, Vec3::ZERO, Mat3::from_axis_angle(direction.normalize(), delta.to_radians()));
                            }
                        }
                        Some(axis) if def.id == "root" => {
                            let local = Mat3::from_axis_angle(Mat3::IDENTITY.col(axis.index()), delta.to_radians());
                            pose.rotate_arp_root_local(&rig.bind, local);
                        }
                        Some(axis) if def.ik_chain.is_some() => {
                            let local = Mat3::from_axis_angle(Mat3::IDENTITY.col(axis.index()), delta.to_radians());
                            pose.rotate_arp_local(&rig.bind, index, local);
                        }
                        Some(axis) => {
                            let mut angles = modal.start_pose.axis_degrees(index);
                            let slot = axis.index();
                            angles[slot] = wrap_degrees(angles[slot] + delta);
                            pose.angles[index] = angles;
                        }
                        None => {
                            let axis_sha =
                                camera_screen_rotation_axis_sha(camera.yaw, camera.pitch);
                            if axis_sha.length_squared() > 1e-6 {
                                let delta_matrix =
                                    Mat3::from_axis_angle(axis_sha.normalize(), delta.to_radians());
                                pose.apply_world_delta(&rig.bind, index, delta_matrix);
                            }
                        }
                    }
                    if def.id != "cog" {
                        pose.update_arp_rotation(&rig.bind, &modal.start_pose, index);
                    }
                }
                let axis_text = match modal.axis {
                    Some(axis) => format!("轴 {}", axis.label()),
                    None => "屏幕轴".to_string(),
                };
                let input_text = if modal.num_buf.is_empty() {
                    ""
                } else {
                    " · 数字输入"
                };
                modal.label = format!("旋转 {:+.1}° · {axis_text}{input_text}", delta);
            }
            (PoseModalKind::Move, None) => match def.id {
                "jaw" | "lid_upper_l" | "lid_upper_r" | "brow_l" | "brow_r" => {
                    let u = face_scale_px(&rig.bind, &modal.start_pose, view_projection, aspect)
                        .unwrap_or(110.0);
                    match def.id {
                        "jaw" => {
                            values.jaw = (modal.start_values.jaw + dy / (0.95 * u)).clamp(0.0, 1.0);
                            modal.label = format!("张口 {:.0}%", values.jaw * 100.0);
                        }
                        "lid_upper_l" | "lid_upper_r" => {
                            let start = if def.id == "lid_upper_l" {
                                modal.start_values.blink_l
                            } else {
                                modal.start_values.blink_r
                            };
                            let blink = (start + dy / (0.80 * u)).clamp(0.0, 1.0);
                            if def.id == "lid_upper_l" {
                                values.blink_l = blink;
                            } else {
                                values.blink_r = blink;
                            }
                            modal.label = format!("上睑 {:.0}%", blink * 100.0);
                        }
                        _ => {
                            let start = if def.id == "brow_l" {
                                modal.start_values.brow_l
                            } else {
                                modal.start_values.brow_r
                            };
                            let brow = (start - dy / (0.75 * u)).clamp(-1.0, 1.0);
                            if def.id == "brow_l" {
                                values.brow_l = brow;
                            } else {
                                values.brow_r = brow;
                            }
                            modal.label = format!("眉 {}", format_brow(brow));
                        }
                    }
                    apply_face_controllers(&rig.bind, &mut pose, &values);
                }
                "eye_l" | "eye_r" => {
                    let u = face_scale_px(&rig.bind, &modal.start_pose, view_projection, aspect)
                        .unwrap_or(110.0);
                    let start = if def.id == "eye_l" {
                        modal.start_values.gaze_l
                    } else {
                        modal.start_values.gaze_r
                    };
                    let gaze = [
                        (start[0] + dx / (0.55 * u)).clamp(-1.0, 1.0),
                        (start[1] + dy / (0.55 * u)).clamp(-1.0, 1.0),
                    ];
                    if def.id == "eye_l" {
                        values.gaze_l = gaze;
                    } else {
                        values.gaze_r = gaze;
                    }
                    let pitch_scale: f32 = if gaze[1] >= 0.0 { 25.0 } else { 20.0 };
                    modal.label = format!(
                        "注视 偏航 {:+.0}° 俯仰 {:+.0}°",
                        gaze[0] * 30.0,
                        gaze[1] * pitch_scale
                    );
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
                    let anchor = modal.start_pose.control_anchor(&rig.bind, &joints, def).unwrap_or(Vec3::ZERO);
                    let (per_px_x, per_px_y) =
                        world_per_px(rig.center, rig.radius, camera, aspect, anchor);
                    let delta_world = right * (mx * per_px_x) + up * (-my * per_px_y);
                    if let Some(chain) = def.ik_chain {
                        if let Some(target) = modal.start_ik_target {
                            let default_pole = if chain[2].starts_with("hand.") {
                                Vec3::new(0.0, 1.0, 0.0)
                            } else {
                                Vec3::new(0.0, -1.0, 0.0)
                            };
                            pose.edit_arp_ik(&rig.bind, def.id, |next| {
                                solve_two_bone_ik(&rig.bind, next, chain, target + delta_world, default_pole);
                                true
                            });
                            modal.label = format!(
                                "IK 目标 Δ({:+.2}, {:+.2}, {:+.2})",
                                delta_world.x, delta_world.y, delta_world.z
                            );
                        }
                    } else if def.id == "cog" {
                        pose.apply_arp_cog(&rig.bind, delta_world, Mat3::IDENTITY);
                        modal.label = format!("移动 Δ({mx:+.0}, {my:+.0}) px");
                    } else {
                        if let Some(index) = rig.bind.bone_index(def.bone) {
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
                let d1 = ((point[0] - modal.pivot[0]).powi(2)
                    + (point[1] - modal.pivot[1]).powi(2))
                .sqrt();
                let factor = (d1 / d0).clamp(0.25, 4.0);
                let scale = (modal.start_scale * factor).clamp(0.3, 3.0);
                pose.set_arp_root_scale(&rig.bind, scale);
                modal.label = format!("缩放 ×{scale:.2}");
            }
        }
        if let Ok(mut guard) = self.pose.lock() {
            *guard = pose;
        }
        self.pose_values = values;
        self.pose_modal = Some(modal);
    }
}
