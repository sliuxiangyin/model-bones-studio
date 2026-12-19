use gpui_kit::component::{h_resizable, resizable_panel};
use gpui_kit::*;

use crate::{
    app::{AppMode, StudioPrototype},
    config::{
        LEFT_PANEL_MAX_WIDTH, LEFT_PANEL_MIN_WIDTH, LEFT_PANEL_WIDTH, RIGHT_PANEL_MAX_WIDTH,
        RIGHT_PANEL_MIN_WIDTH, RIGHT_PANEL_WIDTH, VIEWPORT_MIN_WIDTH,
    },
    ui::{compass, inspector, palette, panels, widgets},
};

impl Render for StudioPrototype {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // BlendShape sliders are created once the render thread publishes the
        // sidecar's shape names. No-op on subsequent frames.
        self.sync_morph_sliders(cx);
        // A 归零 clicked in the shape editor needs a window to move the thumb.
        self.apply_pending_morph_reset(window, cx);
        // Publish the pose-mode controller overlay state to the render thread.
        self.sync_pose_overlay();
        self.sync_annotation_state();
        self.sync_edit_history(window, cx);
        // Key events only reach handlers on a focused element in GPUI.
        if !self.focus_initialized {
            self.focus.focus(window, cx);
            self.focus_initialized = true;
        }
        if let Some(previous) = self.previous_frame.take() {
            let _ = window.drop_image(previous);
        }
        let mode_menu_open = self.mode_menu_open;
        let model_name = self.model_name.clone();
        self.sync_image_rect(window, cx);
        // Carve the mode-menu and view-gizmo holes out of the native child
        // surface so the GPUI overlays paint in them. image_rect must be up to
        // date first: the gizmo box is derived from the viewport size.
        let overlay_cutouts = crate::ui::gizmo::viewport_overlay_cutouts(self);
        self.native_viewport.set_overlay_cutouts(overlay_cutouts);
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
        let app_mode = self.app_mode;
        let shading_mode = self.shading_mode.lock().map(|guard| *guard).unwrap_or_default();
        let light_menu_open = self.light_menu_open;
        let image_rect = self.image_rect;
        let pose_panel_lines = self.pose_panel_lines();
        // Fixed-view axis buttons live in the right-hand inspector card,
        // keeping the viewport free of GPUI overlays.
        let view_controls = compass::view_controls_panel(cx);
        // Left scene / pose panel and right inspector, wrapped as resizable
        // columns. The side panels keep their width when the window resizes
        // and are capped by size ranges; the viewport (middle, unsized) takes
        // the remainder and is the only panel a divider drag trades space
        // with, since the opposite side panel is fixed.
        let left_column = if app_mode == AppMode::Pose {
            panels::pose_panel(self, cx)
        } else {
            panels::scene_panel(self, cx)
        };
        // 姿态模式右面板只显示「视角 + 姿态 + 探针状态」，不渲染「对象｜骨骼」Tab 卡片。
        let tab_card = if app_mode == AppMode::Pose {
            div().into_any_element()
        } else {
            inspector::object_bone_tab_card(self, cx)
        };
        let right_column = inspector::inspector_panel(
            self,
            tab_card,
            view_controls,
            rig_panel_lines,
            skin_panel_lines,
            pose_panel_lines,
            app_mode == AppMode::Pose,
            cx,
        );

        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(palette::bg())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                let mut changed = false;
                if this.mode_menu_open {
                    this.mode_menu_open = false;
                    changed = true;
                }
                if this.light_menu_open {
                    this.light_menu_open = false;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                // Text typed into the shape filter must not also drive the
                // view/pose shortcuts ("R" would reset the pose mid-search).
                if this.morph_search.read(cx).focus_handle(cx).is_focused(window) {
                    return;
                }
                let mods = &event.keystroke.modifiers;
                if this.history_key(&event.keystroke.key, mods.control, mods.shift, mods.alt, event.is_held) {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if this.sculpt_camera.is_some() {
                    this.sculpt_key(&event.keystroke.key, event.keystroke.modifiers.control, event.is_held);
                    cx.notify();
                    return;
                }
                if this.annotation_key(&event.keystroke.key) {
                    cx.notify();
                    return;
                }
                // Pose-layer keys first (R/G/S, axis locks, numeric input,
                // 1/2 view presets); fixed-view shortcuts get the rest.
                if !this.handle_pose_key(event) {
                    this.handle_view_key(event);
                }
                cx.notify();
            }))
            .text_color(palette::fg())
            .text_size(px(14.))
            .child(panels::top_bar())
            .child(panels::topbar(
                cx,
                app_mode,
                fixed_views,
                native_active,
                mode_menu_open,
                shading_mode,
                light_menu_open,
                image_rect,
                &model_name,
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        h_resizable("workspace-columns")
                            .with_state(&self.panels_state)
                            .child(
                                resizable_panel()
                                    .size(px(LEFT_PANEL_WIDTH))
                                    .size_range(px(LEFT_PANEL_MIN_WIDTH)..px(LEFT_PANEL_MAX_WIDTH))
                                    .fixed()
                                    .child(left_column),
                            )
                            .child(
                                resizable_panel()
                                    .size_range(px(VIEWPORT_MIN_WIDTH)..Pixels::MAX)
                                    .child(panels::viewport_panel(self, image, native_active, cx)),
                            )
                            .child(
                                resizable_panel()
                                    .size(px(RIGHT_PANEL_WIDTH))
                                    .size_range(px(RIGHT_PANEL_MIN_WIDTH)..px(RIGHT_PANEL_MAX_WIDTH))
                                    .fixed()
                                    .child(right_column),
                            ),
                    ),
            )
            .child(panels::status_bar(self, render_status, status))
    }
}
