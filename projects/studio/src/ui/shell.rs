use gpui_kit::component::{h_resizable, resizable_panel};
use gpui_kit::*;

use crate::{
    app::StudioPrototype,
    config::{
        RIGHT_PANEL_MAX_WIDTH, RIGHT_PANEL_MIN_WIDTH, RIGHT_PANEL_WIDTH, VIEWPORT_MIN_WIDTH,
    },
    ui::{compass, inspector, palette, panels, widgets},
};

impl Render for StudioPrototype {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::WindowExt as _;
        if !window.has_active_dialog(cx) && let Some(message) = self.project_alert.take() {
            let startup = message.strip_prefix("Model/WGPU initialization failed: ");
            let detail = startup.unwrap_or(&message);
            let (title, detail) = if let Some(text) = detail.strip_prefix("模型内容已变化。") {
                ("模型内容已变化", text)
            } else if let Some(text) = detail.strip_prefix("自动识别进行中：") {
                ("自动识别进行中，暂时无法进入标注模式", text)
            } else if let Some(text) = detail.strip_prefix("工作目录不可用，") {
                ("工作目录不可用", text)
            } else {
                ("工程操作失败", detail)
            };
            let mut message = detail.replace(r"\\?\UNC\", r"\\").replace(r"\\?\", "");
            if startup.is_some() { message.push_str("\n处理后请重新启动 Studio。"); }
            let view = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                window.open_alert_dialog(cx, move |alert, _, _| {
                    let view = view.clone();
                    alert.title(title).description(message.clone()).ok_text("知道了")
                        .on_close(move |_, _, cx| {
                            let _ = view.update(cx, |_, cx| cx.notify());
                        })
                });
            });
        }
        // BlendShape sliders are created once the render thread publishes the
        // sidecar's shape names. No-op on subsequent frames.
        self.sync_morph_sliders(cx);
        if self.pose_panel_expanded && self.app_mode == crate::app::AppMode::Pose {
            self.sync_ik_sliders(window, cx);
        }
        // A 归零 clicked in the shape editor needs a window to move the thumb.
        self.apply_pending_morph_reset(window, cx);
        #[cfg(windows)]
        self.apply_picker_fallback(window, cx);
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
        let model_name = self.partition.as_ref().map(|w|w.filename()).unwrap_or_else(||self.model_name.clone());
        if !window.is_window_active() {
            self.bottom.cancel_drag();
        }
        let preview = if self.native_viewport.is_active() {
            self.bottom.preview_cutout(
                self.image_rect,
                window.bounds().size.height.as_f32()
                    - crate::config::STATUS_BAR_HEIGHT
                    - self.bottom.height(window),
            )
        } else {
            None
        };
        if preview.is_none() {
            self.sync_image_rect(window, cx);
        }
        // Carve the mode-menu and drawer holes out of the native child surface
        // so the GPUI overlays paint in them. image_rect must be up to date
        // first: the cutouts are derived from the viewport size.
        let mut overlay_cutouts = crate::ui::gizmo::viewport_overlay_cutouts(self, super::partition::modal(self) || window.has_active_dialog(cx));
        overlay_cutouts.extend(preview.filter(|clip| clip.height > 0.));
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
            .unwrap_or_else(|| {
                if self.model_path.is_none() && self.model_open_rx.is_none() {
                    "未打开模型".into()
                } else {
                    "等待首帧".into()
                }
            });
        let fixed_views = self.fixed_views;
        let app_mode = self.app_mode;
        let shading_mode = self.shading_mode.lock().map(|guard| *guard).unwrap_or_default();
        let light_menu_open = self.light_menu_open;
        let pose_panel_lines = self.pose_panel_lines();
        // Fixed-view axis buttons live in the right-hand inspector card,
        // keeping the viewport free of GPUI overlays.
        let view_controls = compass::view_controls_panel(cx);
        // Workspace = viewport + right inspector. The left column is gone:
        // the old scene panel is covered by the topbar model picker and the
        // inspector object tree, while the pose view/controllers panel lives
        // in the in-viewport drawer below the view gizmo.
        let modal=super::partition::modal(self);
        let mut drawer=self.partition.is_some().then(||super::partition::panel(self,window,cx));
        let layer=if modal {drawer.take()}else{None};
        let (viewport,right_column)={
            let tab_card = inspector::object_bone_tab_card(self, cx);
            let right = inspector::inspector_panel(self, tab_card, view_controls, rig_panel_lines,
                skin_panel_lines, pose_panel_lines, cx);
            (panels::viewport_panel(self, image, native_active, drawer,cx), right)
        };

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
            .on_modifiers_changed(cx.listener(|this, event: &gpui_kit::ModifiersChangedEvent, _, cx| {
                if this.partition.is_some() {return;}
                let m = event.modifiers;
                this.brush_modifier(m.control && !m.alt && !m.shift);
                cx.notify();
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
                this.release_annotation_key(&event.keystroke.key);
                super::partition::session::key_up(this, event);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                // Text typed into the shape filter must not also drive the
                // view/pose shortcuts ("R" would reset the pose mid-search).
                if this.model_picker_open
                    || this.bone_search.read(cx).focus_handle(cx).is_focused(window)
                    || this.morph_search.read(cx).focus_handle(cx).is_focused(window)
                    || this.expr_search.read(cx).focus_handle(cx).is_focused(window)
                    || this.shape_search.read(cx).focus_handle(cx).is_focused(window)
                {
                    return;
                }
                if this.partition.is_some() {
                    super::partition::session::key_down(this,event,cx);
                    cx.stop_propagation();
                    return;
                }
                let mods = &event.keystroke.modifiers;
                if this.mode_key(&event.keystroke.key, mods.shift || mods.control || mods.alt || mods.platform, event.is_held) {
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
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
                if this.annotation_key(&event.keystroke.key, mods.shift || mods.control || mods.alt || mods.platform, event.is_held) {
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
                self.regions.colored,
                self.annotation_symmetry,
                native_active,
                mode_menu_open,
                shading_mode,
                light_menu_open,
                self.light_menu_rect.clone(),
                &model_name,
                self.mode_menu_rect.clone(),
            ).into_any_element())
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
                                    .size_range(px(VIEWPORT_MIN_WIDTH)..Pixels::MAX)
                                    .child(viewport),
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
            .on_mouse_move(cx.listener(|s,e,w,cx| s.bottom.moving(e,w,cx)))
            .on_mouse_up(MouseButton::Left,cx.listener(|s,e,w,cx|s.bottom.release(e,w,cx)))
            .on_mouse_up_out(MouseButton::Left,cx.listener(|s,e,w,cx|s.bottom.release(e,w,cx)))
            .children(self.bottom.open.then(||super::bottom::panel(&self.bottom,window,cx)))
            .child(panels::status_bar(self, render_status, status, cx))
            .children(layer.map(|e|div().absolute().inset_0().occlude().child(e))).into_any_element()
    }
}
