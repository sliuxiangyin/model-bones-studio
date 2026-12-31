use super::*;

impl StudioPrototype {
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
        if self.app_mode == AppMode::Annotate {
            return false;
        }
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
                "r" | "g"
                    | "s"
                    | "x"
                    | "y"
                    | "z"
                    | "1"
                    | "2"
                    | "3"
                    | "\u{1b}"
                    | "\n"
                    | "\u{8}"
                    | "."
                    | "-"
            );
        }
        if control {
            return false;
        }
        if self.pose_modal.is_some() {
            let cursor = self.pose_cursor.unwrap_or_else(|| {
                self.pose_modal
                    .as_ref()
                    .map(|modal| modal.start_mouse)
                    .unwrap_or([0.0, 0.0])
            });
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
                        let body = controller_by_id(modal.id)
                            .map(|def| def.group == ControllerGroup::Body)
                            .unwrap_or(false);
                        if body && matches!(modal.kind, PoseModalKind::Rotate | PoseModalKind::Move)
                        {
                            modal.axis = if modal.axis == Some(axis) {
                                None
                            } else {
                                Some(axis)
                            };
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
    pub(super) fn clear_finger_controller(&mut self, side: usize, finger: usize) {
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
    pub(super) fn reset_pose_selected(&mut self, key: &str) {
        if key == "g" && self.selected_fk_influence().is_some_and(|v| v > 0.0 && v < 1.0) {
            self.edit_selected_ik(|pose, bind, id| {
                let Some(chain) = controller_by_id(id).and_then(|def| def.ik_chain) else { return false };
                pose.reset_arp_ik(bind, chain, false);
                true
            });
            return;
        }
        if self.selected_fk() == Some(true) {
            if key == "r" {
                self.set_selected_fk_angles([0.; 3]);
            } else {
                self.flash_pose("FK 模式下请复位关节旋转");
            }
            return;
        }
        let Some(id) = self.pose_selected else {
            self.flash_pose("先用左键选中一个控制器");
            return;
        };
        let Some(def) = controller_by_id(id) else {
            return;
        };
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
                    if let Some(chain) = def.ik_chain {
                        pose.reset_arp_ik(&rig.bind, chain, true);
                    } else if matches!(def.id, "root" | "cog") {
                        pose.reset_arp_body(&rig.bind, def.id, true);
                    } else if let Some(index) = rig.bind.bone_index(def.bone) {
                        let before = pose.clone();
                        pose.angles[index] = [0.0; 3];
                        pose.update_arp_rotation(&rig.bind, &before, index);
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
                            pose.reset_arp_ik(&rig.bind, chain, false);
                        } else {
                            pose.reset_arp_body(&rig.bind, def.id, false);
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
                    pose.set_arp_root_scale(&rig.bind, 1.0);
                }
            }
            _ => {}
        }
        if let Some(message) = message {
            self.flash_pose(message);
        }
    }
}
