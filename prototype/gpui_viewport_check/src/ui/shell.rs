use gpui_kit::*;

use crate::{
    app::StudioPrototype,
    ui::{compass, inspector, panels, widgets},
};

impl Render for StudioPrototype {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // BlendShape sliders are created once the render thread publishes the
        // sidecar's shape names. No-op on subsequent frames.
        self.sync_morph_sliders(cx);
        // Key events only reach handlers on a focused element in GPUI.
        if !self.focus_initialized {
            self.focus.focus(window, cx);
            self.focus_initialized = true;
        }
        if let Some(previous) = self.previous_frame.take() {
            let _ = window.drop_image(previous);
        }
        self.sync_image_rect(window);
        let native_active = self.native_viewport.is_active();
        // The child HWND covers the viewport rectangle; drawing the readback
        // image underneath would only waste an upload and risk z-fighting.
        let image = if native_active { None } else { self.frame.clone() };
        let rig_panel_lines = widgets::summary_lines(&self.rig_summary, cx);
        let skin_panel_lines = widgets::summary_lines(&self.skin_summary, cx);
        let status = self.status.clone();
        let render_status = self
            .last_render_ms
            .map(|ms| if native_active {
                format!("GPU render → swapchain: {ms:.2} ms")
            } else {
                format!("GPU render + readback: {ms:.2} ms")
            })
            .unwrap_or_else(|| "Waiting for first GPU frame".to_string());
        let fixed_views = self.fixed_views;
        let (camera_yaw, camera_pitch) = self
            .camera
            .lock()
            .map(|camera| (camera.yaw, camera.pitch))
            .unwrap_or((0.0, 0.0));
        let pose_panel_lines = self.pose_panel_lines();
        // View controls (compass + axis buttons) are built for the right-hand
        // inspector card, keeping the viewport free of GPUI overlays.
        let view_controls = compass::view_controls_panel(camera_yaw, camera_pitch, fixed_views, cx);

        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x1f2127))
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, _, cx| {
                this.handle_view_key(event);
                this.handle_pose_key(event);
                cx.notify();
            }))
            .text_color(rgb(0xe4e7ef))
            .child(panels::top_bar())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(panels::scene_panel(cx))
                    .child(panels::viewport_panel(
                        image,
                        fixed_views,
                        native_active,
                        cx,
                    ))
                    .child(inspector::inspector_panel(
                        inspector::scene_collection_card(self, cx),
                        view_controls,
                        rig_panel_lines,
                        skin_panel_lines,
                        pose_panel_lines,
                        inspector::morph_card(self, cx),
                        cx,
                    )),
            )
            .child(panels::status_bar(render_status, status))
    }
}
