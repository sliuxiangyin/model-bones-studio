use gpui_kit::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, *};

use crate::app::{DragMode, StudioPrototype};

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
        // The viewport gizmo is drawn by WGPU (it lives inside the native
        // child window), so its hit-test uses the shared math on image pixels.
        // A hit switches the view and consumes the press — no orbit drag, no
        // bone/component pick underneath the widget.
        if !modifiers.alt && !modifiers.shift && !modifiers.control {
            let gizmo_view = self.image_pixel(position).and_then(|(x, y)| {
                let (yaw, pitch) = self.camera.lock().ok().map(|camera| (camera.yaw, camera.pitch))?;
                crate::render::view_gizmo_hit(x, y, yaw, pitch)
            });
            if let Some((yaw, pitch)) = gizmo_view {
                self.set_view(yaw, pitch);
                self.drag_origin = None;
                cx.notify();
                return;
            }
        }
        let mode = if modifiers.alt && self.selected().is_some() {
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
        self.viewport_mouse_move_at(event.position, cx);
    }

    pub(crate) fn viewport_mouse_move_at(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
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

    pub(crate) fn viewport_mouse_up_at(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some((start, _mode)) = self.drag_origin.take() {
            let moved = (position.x - start.x).abs().as_f32()
                + (position.y - start.y).abs().as_f32();
            if moved < 5.0 {
                // Plain click selects both: the nearest bone (for pose/rotate)
                // is pure client-side math, but the component under the cursor
                // must come from a frame at least as new as this click. Ask the
                // renderer for that pixel and resolve the selection when the
                // frame arrives; clicking empty space still clears both.
                let picked_bone = self.pick_bone(position);
                self.set_selected(picked_bone);
                self.request_pick(position);
            }
        }
        cx.notify();
    }

    /// Wheel zoom, in both pixel and line scroll deltas.
    pub(crate) fn viewport_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta_y = match event.delta {
            ScrollDelta::Pixels(delta) => delta.y.as_f32(),
            ScrollDelta::Lines(delta) => delta.y * 32.0,
        };
        self.viewport_scroll_at(event.position, delta_y, cx);
    }

    pub(crate) fn viewport_scroll_at(
        &mut self,
        position: Point<Pixels>,
        delta_y: f32,
        cx: &mut Context<Self>,
    ) {
        // Zoom about the point under the cursor instead of the screen center.
        let cursor = self.image_pixel(position);
        self.zoom(delta_y, cursor);
        cx.notify();
    }
}
