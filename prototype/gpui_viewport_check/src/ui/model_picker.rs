//! In-viewport file picker for opening another GLB.
//!
//! The Win32 common dialog hard-crashes this machine, so the picker is
//! drawn by GPUI: a path field plus the .glb files of that directory. The
//! panel sits inside the viewport, so the native child window has to release
//! the same rectangle (see `picker_rect` and the overlay cutouts).

use crate::{app::StudioPrototype, ui::palette};
use gpui_kit::{
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        scroll::ScrollableElement,
    },
    *,
};

/// Rectangle the picker occupies inside the viewport panel.
pub(super) fn picker_rect(
    app: &StudioPrototype,
) -> Option<crate::app::native_viewport::OverlayCutout> {
    if !app.model_picker_open {
        return None;
    }
    let (_, _, w, h) = app.image_rect?;
    if w <= 0. || h <= 0. {
        return None;
    }
    let width = 460.0_f32.min((w - 32.).max(240.));
    let height = 360.0_f32.min((h - 32.).max(200.));
    Some(crate::app::native_viewport::OverlayCutout {
        x: 16.,
        y: 16.,
        width,
        height,
    })
}

pub(super) fn picker(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> Option<AnyElement> {
    let rect = picker_rect(app)?;
    let dir_label = app.model_picker_dir.to_string_lossy().into_owned();
    let error = app.model_picker_error.clone();
    let files = app.model_picker_files.clone();
    let rows: Vec<AnyElement> = files
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let picked = path.clone();
            div()
                .id(("model-picker-file", index))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(8.))
                .rounded(px(5.))
                .text_size(px(12.))
                .line_height(relative(1.4))
                .text_color(palette::fg())
                .cursor_pointer()
                .hover(|style| style.bg(palette::hover()))
                .child(
                    Icon::new(gpui_kit::assets::IconName::File)
                        .with_size(px(12.))
                        .text_color(palette::muted()),
                )
                .child(div().flex_1().min_w_0().truncate().child(name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_model_path(picked.clone(), cx);
                }))
                .into_any_element()
        })
        .collect();

    let panel = div()
        .id("model-picker")
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.width))
        .h(px(rect.height))
        .bg(palette::panel())
        .border_1()
        .border_color(palette::border())
        .rounded(px(8.))
        .shadow(vec![
            BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.)),
        ])
        .text_color(palette::fg())
        .text_size(px(13.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(10.))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation());

    Some(
        panel
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child("打开 GLB 模型")
                    .child(
                        Button::new("close-model-picker")
                            .small()
                            .ghost()
                            .label("关闭")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_model_picker(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&app.model_picker_input).xsmall()),
                    )
                    .child(
                        Button::new("model-picker-open")
                            .small()
                            .label("打开")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.apply_model_picker_text(cx);
                            })),
                    )
                    .child(
                        Button::new("model-picker-refresh")
                            .small()
                            .ghost()
                            .label("刷新")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scan_model_dir();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(palette::muted())
                    .truncate()
                    .child(dir_label),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(if rows.is_empty() {
                        div()
                            .text_size(px(12.))
                            .text_color(palette::muted())
                            .child("没有 .glb 文件")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(rows)
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(if error.is_empty() {
                        palette::muted()
                    } else {
                        rgb(0xff6b6b).into()
                    })
                    .child(if error.is_empty() {
                        format!("当前模型：{}", app.model_name)
                    } else {
                        error
                    }),
            )
            .into_any_element(),
    )
}
