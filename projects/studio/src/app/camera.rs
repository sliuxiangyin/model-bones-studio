use super::*;

impl StudioPrototype {
    pub(crate) fn orbit_angles(yaw: f32, pitch: f32, dx: f32, dy: f32) -> (f32, f32) {
        (yaw - dx * 0.012, (pitch + dy * 0.012).clamp(-1.2, 1.2))
    }

    pub(crate) fn view_zoom(zoom: f32, delta_y: f32) -> f32 {
        (zoom * (1.0 + delta_y * 0.004)).clamp(0.45, Self::VIEW_MAX_ZOOM)
    }

    pub(crate) fn orbit(&mut self, dx: f32, dy: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            // Screen-space drag: dragging left (dx < 0) must turn the model left,
            // so yaw moves opposite to the pointer delta.
            camera.orthographic = false;
            (camera.yaw, camera.pitch) = Self::orbit_angles(camera.yaw, camera.pitch, dx, dy);
        }
    }

    const VIEW_MAX_ZOOM: f32 = 15.0;
    const VIEW_PAN_LIMIT: f32 = 6.0;

    pub(crate) fn pan(&mut self, dx: f32, dy: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            // Use the displayed panel width, not the framebuffer width, so the
            // drag-to-pan feel follows the stretched image on a wide window.
            let (_, _, shown_w, shown_h) =
                self.image_rect
                    .unwrap_or((0.0, 0.0, WIDTH as f32, HEIGHT as f32));
            let bound = if self.sculpt_camera.is_some() {
                2.0
            } else {
                Self::VIEW_PAN_LIMIT
            };
            camera.pan_x = (camera.pan_x - dx / shown_w.max(1.0) * 0.8284271).clamp(-bound, bound);
            camera.pan_y = (camera.pan_y + dy / shown_h.max(1.0) * 0.8284271).clamp(-bound, bound);
        }
    }

    /// Wheel zoom. With a cursor position (640×640 image pixels) the world
    /// point under the cursor stays put; without one it zooms about the
    /// current view target (screen center).
    pub(crate) fn zoom(&mut self, delta_y: f32, cursor: Option<(f32, f32)>) {
        if let Ok(mut camera) = self.camera.lock() {
            // Raise the zoom-in ceiling so the face / local detail can be inspected up close.
            let previous = camera.zoom;
            let sculpt = self.sculpt_camera.is_some();
            let bound = if sculpt { 16.0 } else { Self::VIEW_PAN_LIMIT };
            camera.zoom = if sculpt {
                (previous * (1.0 + delta_y * 0.001)).clamp(0.45, 40.0)
            } else {
                Self::view_zoom(previous, delta_y)
            };
            let Some((px, py)) = cursor else { return };
            // Camera distance is proportional to 1/zoom, so d/d' = zoom'/zoom.
            let ratio = camera.zoom / previous;
            if (ratio - 1.0).abs() < f32::EPSILON {
                return;
            }
            // Same NDC convention as camera::project_to_screen.
            let ndc_x = (px / WIDTH as f32) * 2.0 - 1.0;
            let ndc_y = 1.0 - (py / HEIGHT as f32) * 2.0;
            // Pan is measured in view-plane widths (camera.rs scales it by
            // 2·tan(fov/2)·distance), so the target moves toward the cursor by
            // its NDC offset times the distance the zoom took away.
            let aspect = self
                .viewport_aspect
                .lock()
                .map(|guard| *guard)
                .unwrap_or(1.0);
            camera.pan_x =
                (camera.pan_x * ratio + ndc_x * aspect * (ratio - 1.0) * 0.5).clamp(-bound, bound);
            camera.pan_y =
                (camera.pan_y * ratio + ndc_y * (ratio - 1.0) * 0.5).clamp(-bound, bound);
        }
    }

    pub(crate) fn set_view(&mut self, yaw: f32, pitch: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            camera.set_axis_view(yaw, pitch);
        }
    }

    pub(crate) fn toggle_fixed_views(&mut self) {
        self.fixed_views = !self.fixed_views;
        if self.fixed_views {
            if let Ok(mut camera) = self.camera.lock() {
                let yaw = (camera.yaw / std::f32::consts::FRAC_PI_2).round()
                    * std::f32::consts::FRAC_PI_2;
                camera.set_axis_view(yaw, 0.0);
            }
            self.drag_origin = None;
        }
    }

    /// Switch the viewport lighting preset and persist the choice so the next
    /// launch restores it. The render thread picks up the shared value on its
    /// next frame via its dirty check.
    pub(crate) fn set_shading_mode(&mut self, mode: ShadingMode) {
        if let Ok(mut guard) = self.shading_mode.lock() {
            *guard = mode;
        }
        if let Err(error) = crate::project::set_shading_mode(mode.as_u32()) {
            self.project_alert = Some(format!("光照预设保存失败。{error:#}"));
        }
        self.light_menu_open = false;
    }

    pub(crate) fn handle_view_key(&mut self, event: &gpui_kit::KeyDownEvent) {
        let key = event.keystroke.key.to_ascii_lowercase();
        self.handle_view_key_named(&key, event.is_held, event.keystroke.modifiers.modified());
    }

    /// Fixed-view number shortcuts, decoupled from GPUI events so the native
    /// child window can reuse them while it has keyboard focus.
    pub(crate) fn handle_view_key_named(&mut self, key: &str, is_held: bool, modified: bool) {
        if !self.fixed_views || is_held || modified {
            return;
        }
        match key.to_ascii_lowercase().as_str() {
            "numpad8" | "kp_8" | "kp8" | "8" => self.set_view(0.0, 0.0),
            "numpad2" | "kp_2" | "kp2" | "2" => self.set_view(std::f32::consts::PI, 0.0),
            "numpad4" | "kp_4" | "kp4" | "4" => self.set_view(std::f32::consts::FRAC_PI_2, 0.0),
            "numpad6" | "kp_6" | "kp6" | "6" => self.set_view(-std::f32::consts::FRAC_PI_2, 0.0),
            "numpad7" | "kp_7" | "kp7" | "7" => self.set_view(0.0, std::f32::consts::FRAC_PI_2),
            "numpad9" | "kp_9" | "kp9" | "9" => self.set_view(0.0, -std::f32::consts::FRAC_PI_2),
            _ => {}
        }
    }
    /// Keep the viewport rect and projection aspect in sync with the window
    /// layout. The whole panel is the image area: the square framebuffer is
    /// stretched to fill it, so wide windows no longer leave side letterboxes.
    pub(crate) fn sync_image_rect(&mut self, window: &Window, cx: &App) {
        let window_size = window.bounds().size;
        let right_w = self.right_panel_width(cx);
        let area_w = (window_size.width - px(right_w)).max(px(1.)).as_f32();
        let area_h = (window_size.height
            - px(TOP_BAR_HEIGHT)
            - px(VIEWPORT_TOOLBAR_HEIGHT)
            - px(STATUS_BAR_HEIGHT)
            - px(self.bottom.height(window)))
        .max(px(1.))
        .as_f32();
        let x0 = 0.0;
        let y0 = TOP_BAR_HEIGHT + VIEWPORT_TOOLBAR_HEIGHT;
        let rect = (x0, y0, area_w, area_h);
        if let Ok(mut guard) = self.viewport_aspect.lock() {
            *guard = (area_w / area_h).max(0.05);
        }
        self.image_rect = Some(rect);
        if let Err(error) = self.native_viewport.sync(window, Some(rect)) {
            self.status = format!("Viewport surface: {error}");
        }
        self.sync_view_gizmo_state();
    }

    /// Publish the corner gizmo's visibility, hovered axis and logical scale
    /// to the render thread, and keep the native child-window cursor in sync.
    pub(super) fn sync_view_gizmo_state(&mut self) {
        let visible = self.sculpt_camera.is_none() && self.image_rect.is_some();
        let panel_scale = self
            .image_rect
            .map(|(_, _, _, height)| height / HEIGHT as f32)
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .unwrap_or(1.0);
        let hover = if visible { self.gizmo_hover } else { None };
        let state = ViewGizmoState {
            visible,
            hover,
            panel_scale,
        };
        if let Ok(mut guard) = self.view_gizmo_state.lock() {
            *guard = state;
        }
        native_viewport::set_gizmo_cursor(visible && hover.is_some());
    }
    /// Live right inspector width from the resizable split state, in logical
    /// pixels. Falls back to the layout default until the first layout pass
    /// has measured the panels (the default is the panel's initial size, so
    /// the first frame matches the initial layout).
    pub(crate) fn right_panel_width(&self, cx: &App) -> f32 {
        let state = self.panels_state.read(cx);
        let sizes = state.sizes();
        if sizes.len() == 2 && state.container_size() > px(0.) {
            let right = sizes[1].as_f32();
            if right > 0.0 {
                return right;
            }
        }
        RIGHT_PANEL_WIDTH
    }
}
