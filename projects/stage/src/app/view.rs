//! 根视图：三栏布局、焦点初始化和键盘快捷键分发。

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use super::{
    camera_actions::LeftTab,
    editor::{LEFT_W, StageEditor},
    panel_cameras::{cameras_panel, left_tab_bar},
    panel_inspector::inspector_panel,
    panel_lighting::lighting_panel,
    panel_status::status_bar,
    panel_toolbar::toolbar,
    panel_tree::tree_panel,
    panel_viewport::viewport_panel,
    widgets::TEXT_ROW,
};

impl Render for StageEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_initialized {
            self.focus.focus(window, cx);
            self.focus_initialized = true;
        }
        self.advance_script(window, cx);
        self.advance_realtime_transition(cx);
        self.ensure_host_clock_tick(cx);
        self.ensure_frame(window);
        self.sync_fields(window, cx);
        self.sync_camera_fields(window, cx);
        let background = cx.theme().colors.background;
        let foreground = cx.theme().colors.foreground;
        let bar = toolbar(self, cx);
        let tab_bar = left_tab_bar(self, cx);
        let left_body = if self.left_tab == LeftTab::Scene {
            let tree = tree_panel(self, cx);
            let lighting = lighting_panel(self, cx);
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(tree)
                .child(lighting)
                .into_any_element()
        } else {
            cameras_panel(self, cx)
        };
        let viewport = viewport_panel(self, cx);
        let inspector = inspector_panel(self, cx);
        let status = status_bar(self, cx);
        self.after_layout(window, cx);
        self.ensure_viewport_bench_tick(cx);
        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .text_size(px(TEXT_ROW))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if any_field_focused(this, window, cx) {
                    return;
                }
                let Some(name) = shortcut_name(event) else {
                    return;
                };
                this.handle_key(&name, cx);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(LEFT_W))
                            .flex_shrink_0()
                            .min_h_0()
                            .child(tab_bar)
                            .child(left_body),
                    )
                    .child(viewport)
                    .child(inspector),
            )
            .child(status)
    }
}

/// 输入框聚焦时不抢快捷键（文字编辑优先）。
fn any_field_focused(editor: &StageEditor, window: &Window, cx: &App) -> bool {
    let transform_focused = editor
        .fields
        .iter()
        .any(|input| input.read(cx).focus_handle(cx).is_focused(window));
    if transform_focused {
        return true;
    }
    editor
        .camera_inputs
        .all()
        .into_iter()
        .any(|input| input.read(cx).focus_handle(cx).is_focused(window))
}

/// 把 GPUI 按键事件映射成界面快捷键名；未登记的键返回 None。
fn shortcut_name(event: &KeyDownEvent) -> Option<String> {
    let key = event.keystroke.key.as_str();
    let mods = &event.keystroke.modifiers;
    let ctrl = mods.control || mods.platform;
    if key == "escape" && !ctrl && !mods.alt {
        return Some("escape".into());
    }
    if ctrl && !mods.alt && key == "z" {
        return Some(if mods.shift {
            "ctrl+shift+z".into()
        } else {
            "ctrl+z".into()
        });
    }
    if ctrl && !mods.alt && key == "y" {
        return Some("ctrl+y".into());
    }
    if !ctrl && !mods.alt && (key == "delete" || key == "f") {
        return Some(key.to_string());
    }
    None
}
