use gpui_kit::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, *};

use crate::app::{AppMode, DragMode, StudioPrototype};

/// Modifier bits shared by GPUI events and the native child window.
#[derive(Clone, Copy, Default)]
pub(crate) struct ViewportModifiers {
    pub(crate) shift: bool,
    pub(crate) control: bool,
    pub(crate) alt: bool,
}

impl StudioPrototype {
    /// Start (or continue) a viewport drag. Alt+drag rotates the selected bone,
    /// Shift+drag pans, plain drag orbits unless views are fixed.
    pub(crate) fn viewport_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.viewport_mouse_down_at(
            event.position,
            ViewportModifiers {
                shift: event.modifiers.shift,
                control: event.modifiers.control,
                alt: event.modifiers.alt,
            },
            cx,
        );
    }

    pub(crate) fn viewport_mouse_down_at(
        &mut self,
        position: Point<Pixels>,
        modifiers: ViewportModifiers,
        cx: &mut Context<Self>,
    ) {
        self.pending_pick = None;
        if self.sculpt_camera.is_some() {
            self.sculpt_pointer(position, Some((modifiers.control, modifiers.shift)), false);
            cx.notify();
            return;
        }
        // The viewport gizmo is drawn by GPUI in a hole carved out of the
        // native child window, but its hit-test still uses the shared math on
        // image pixels. A hit switches the view and consumes the press — no
        // orbit drag, no bone/component pick underneath the widget.
        if !modifiers.alt && !modifiers.shift && !modifiers.control {
            if let Some((yaw, pitch)) = self.gizmo_view_at(position) {
                self.set_view(yaw, pitch);
                self.drag_origin = None;
                self.gizmo_hover = self.gizmo_axis_at(position);
                cx.notify();
                return;
            }
        }
        if self.gizmo_hover.take().is_some() {
            cx.notify();
        }
        if self.partition.is_some() {
            self.drag_origin = None;
            if !self.partition_pointer(position, "down", modifiers.control, modifiers.shift, true) {
                self.drag_origin = if modifiers.shift {
                    Some((position, DragMode::Pan))
                } else if !self.fixed_views {
                    Some((position, DragMode::Orbit))
                } else {
                    None
                };
            }
            cx.notify();
            return;
        }
        if self.annotation_expanded
            && !modifiers.alt
            && self.part_menu_open.as_ref().is_some_and(|(_, m)| *m > 0)
        {
            self.pick_face_region(position, cx);
            return;
        }
        if self.annotation_pointer_down(position, cx) {
            self.drag_origin = None;
            cx.notify();
            return;
        }
        // 面板打开时独占 Ctrl + 左键，普通左键继续选骨和旋转。
        if !modifiers.alt
            && !modifiers.shift
            && modifiers.control
            && self.weight_brush_pointer_down(position, cx)
        {
            self.drag_origin = None;
            cx.notify();
            return;
        }
        // Inspect the rendered surface without changing the selected bone or pose.
        if modifiers.control
            && !modifiers.shift
            && !modifiers.alt
            && self.inspector_tab == super::InspectorTab::Bone
            && self.app_mode != AppMode::Annotate
            && self.pose_modal.is_none()
            && self.model_open_rx.is_none()
            && !self.annotation_busy()
            && let Some((x, y)) = self.image_pixel(position)
        {
            self.drag_origin = None;
            self.vertex_query = None;
            if let Ok(mut request) = self.pick_request.lock() {
                let sequence = request.ask_vertex((x as u32, y as u32));
                self.pending_pick = Some(super::PendingPick {
                    sequence,
                    inspect: true,
                });
            }
            cx.notify();
            return;
        }
        // Pose-mode controllers: gizmo drag, controller select/direct drag.
        // Consumed presses never start an orbit.
        if self.app_mode == AppMode::Pose && self.pose_pointer_down(position, modifiers) {
            self.drag_origin = None;
            cx.notify();
            return;
        }
        let mode = if !self.annotation_adjust_active && modifiers.alt && self.selected().is_some() {
            // Alt+drag rotates the selected bone around a bind-local
            // axis: plain Alt = +X, +Shift = +Y, +Ctrl = +Z.
            let axis = if modifiers.control {
                2
            } else if modifiers.shift {
                1
            } else {
                0
            };
            Some(DragMode::BoneRotate { axis })
        } else if modifiers.shift {
            Some(DragMode::Pan)
        } else if !self.fixed_views {
            Some(DragMode::Orbit)
        } else {
            None
        };
        self.drag_origin = mode.map(|mode| (position, mode));
        cx.notify();
    }

    /// Apply an active drag, or refresh the lightweight hover preview.
    pub(crate) fn viewport_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let m = event.modifiers;
        self.viewport_mouse_move_at(
            event.position,
            m.control && !m.alt && !m.shift,
            event.pressed_button == Some(MouseButton::Left),
            cx,
        );
    }

    pub(crate) fn viewport_mouse_move_at(
        &mut self,
        position: Point<Pixels>,
        ready: bool,
        left: bool,
        cx: &mut Context<Self>,
    ) {
        if self.sculpt_camera.is_some() {
            self.sculpt_pointer(position, None, false);
            return;
        }
        if self.partition.is_some() {
            let used = self.partition_pointer(position, "move", false, false, left);
            cx.notify();
            if used {
                return;
            }
        }
        if self.annotation_pointer_move(position, cx) {
            return;
        }
        // 涂抹进行中：续刷并跳过环绕/平移；悬停时只更新笔刷圆圈。
        if self.weight_brush_pointer_move(position, ready, left) {
            cx.notify();
            return;
        }
        // Pose-mode modal transforms and controller hover previews.
        if self.app_mode == AppMode::Pose {
            let consumed = self.pose_pointer_move(position);
            if self.pose_modal.is_some() {
                if consumed {
                    cx.notify();
                }
                return;
            }
            if consumed {
                cx.notify();
            }
        }
        if self.drag_origin.is_none() {
            let hovered = self.gizmo_axis_at(position);
            if self.gizmo_hover != hovered {
                self.gizmo_hover = hovered;
                cx.notify();
            }
        }
        if let Some((last, mode)) = self.drag_origin {
            let dx = position.x.as_f32() - last.x.as_f32();
            let dy = position.y.as_f32() - last.y.as_f32();
            match mode {
                DragMode::BoneRotate { axis } => {
                    if let Some(index) = self.selected() {
                        if let Ok(mut pose) = self.pose.lock() {
                            // Horizontal drag is the main driver; a
                            // small vertical component allows fine
                            // adjustment.
                            pose.add_axis_delta(index, axis, dx * 0.4 + dy * 0.2);
                        }
                    }
                }
                DragMode::Orbit if !self.fixed_views => self.orbit(dx, dy),
                DragMode::Pan => self.pan(dx, dy),
                _ => {}
            }
            self.drag_origin = Some((position, mode));
            cx.notify();
        }
    }

    /// A press-release without movement is a click: select bone and part.
    pub(crate) fn viewport_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        self.viewport_mouse_up_at(event.position, cx);
    }

    pub(crate) fn viewport_mouse_up_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.sculpt_camera.is_some() {
            self.sculpt_pointer(position, None, true);
            cx.notify();
            return;
        }
        if self.partition_pointer(position, "up", false, false, false) {
            cx.notify();
            return;
        }
        if self.annotation_pointer_up() {
            self.drag_origin = None;
            cx.notify();
            return;
        }
        // 抬起结束一笔：把合并后的增量写入撤销历史（一次连续涂抹 = 一步）。
        if self.weight_brush_pointer_up() {
            self.drag_origin = None;
            cx.notify();
            return;
        }
        // Releasing a direct controller press confirms it (a press without
        // movement is a plain selection and changes nothing).
        if self.app_mode == AppMode::Pose && self.pose_pointer_up() {
            self.drag_origin = None;
            cx.notify();
            return;
        }
        if let Some((start, _mode)) = self.drag_origin.take() {
            let moved =
                (position.x - start.x).abs().as_f32() + (position.y - start.y).abs().as_f32();
            if moved < 5.0 {
                // Plain click selects both: the nearest bone (for pose/rotate)
                // is pure client-side math, but the component under the cursor
                // must come from a frame at least as new as this click. Ask the
                // renderer for that pixel and resolve the selection when the
                // frame arrives; clicking empty space still clears both.
                // Pose mode selects controllers instead of the hidden bones.
                // Pose mode selects controllers instead of the hidden bones
                // and does not pick mesh parts underneath the controllers.
                if !self.annotation_adjust_active && self.app_mode != AppMode::Pose {
                    let picked_bone = self.pick_bone(position);
                    self.set_selected(picked_bone);
                    self.request_pick(position);
                }
            }
        }
        let hovered = self.gizmo_axis_at(position);
        if self.gizmo_hover != hovered {
            self.gizmo_hover = hovered;
        }
        cx.notify();
    }

    /// Right-button press in the viewport: cancels an active pose modal or
    /// clears the selected controller (Blender's RMB cancel/deselect).
    pub(crate) fn viewport_right_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.viewport_right_mouse_down_at(event.position, cx);
    }

    pub(crate) fn viewport_right_mouse_down_at(
        &mut self,
        _position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.sculpt_camera.is_some() {
            return;
        }
        if self.annotation_adjust_active && self.annotation_state().control_drag.is_some() {
            self.cancel_annotation_drag();
            cx.notify();
            return;
        }
        // 涂抹进行中：右键先取消这一笔（回滚到按下时的权重），不再处理控制器选择。
        if self.partition_pointer(Point::default(), "cancel", false, false, false) {
            cx.notify();
            return;
        }
        if self.weight_brush_cancel() {
            cx.notify();
            return;
        }
        if self.pose_right_click() {
            cx.notify();
        }
    }

    /// Index (in `view_gizmo_axes` order) of the view-gizmo axis under a
    /// window-space point, if the pointer is within the gizmo hit radius.
    pub(crate) fn gizmo_axis_at(&self, position: Point<Pixels>) -> Option<usize> {
        let (x, y) = self.image_pixel(position)?;
        let (yaw, pitch) = self
            .camera
            .lock()
            .ok()
            .map(|camera| (camera.yaw, camera.pitch))?;
        let aspect = self
            .viewport_aspect
            .lock()
            .map(|guard| *guard)
            .unwrap_or(1.0);
        // The gizmo is anchored in reference space of width WIDTH * aspect,
        // while image_pixel x is 0..WIDTH.
        crate::render::view_gizmo_axis_hit_aspect(x * aspect, y, yaw, pitch, aspect)
    }

    /// Fixed view (yaw, pitch) of the view-gizmo axis under a window-space point.
    pub(crate) fn gizmo_view_at(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let (x, y) = self.image_pixel(position)?;
        let (yaw, pitch) = self
            .camera
            .lock()
            .ok()
            .map(|camera| (camera.yaw, camera.pitch))?;
        let aspect = self
            .viewport_aspect
            .lock()
            .map(|guard| *guard)
            .unwrap_or(1.0);
        crate::render::view_gizmo_hit_aspect(x * aspect, y, yaw, pitch, aspect)
    }

    /// Wheel zoom, in both pixel and line scroll deltas.
    pub(crate) fn viewport_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.viewport_scroll_at(
            event.position,
            Self::wheel_delta(event),
            event.modifiers.shift,
            cx,
        );
    }

    pub(crate) fn wheel_delta(event: &ScrollEvent) -> f32 {
        match event.delta {
            ScrollDelta::Pixels(delta) => delta.y.as_f32(),
            ScrollDelta::Lines(delta) => delta.y * 32.0,
        }
    }

    pub(crate) fn viewport_scroll_at(
        &mut self,
        position: Point<Pixels>,
        delta_y: f32,
        _shift: bool,
        cx: &mut Context<Self>,
    ) {
        if crate::ui::partition::modal(self)
            || self
                .partition
                .as_mut()
                .is_some_and(|w| w.partition_wheel(delta_y))
        {
            cx.notify();
            return;
        }
        if self.annotation_scroll_drag(delta_y) {
            cx.notify();
            return;
        }
        // Zoom about the point under the cursor instead of the screen center.
        let cursor = self.image_pixel(position);
        self.zoom(delta_y, cursor);
        if self.app_mode == AppMode::Pose {
            self.reconcile_pose_group();
        }
        cx.notify();
    }
}
