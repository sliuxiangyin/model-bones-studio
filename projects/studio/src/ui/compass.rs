use std::f32::consts::{FRAC_PI_2, PI};

use gpui_kit::{MouseDownEvent, *};

use crate::{app::StudioPrototype, ui::palette};

/// Orthogonal view buttons for the inspector "视角" card. The compass was
/// removed earlier; the fixed-view toggle now lives in the topbar, leaving only
/// these axis shortcuts here. Directions are SHA character space, routed
/// through the same `set_view(yaw, pitch)` as the view shortcuts.
pub(crate) fn view_controls_panel(cx: &mut Context<StudioPrototype>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .children(
            AXES
                .iter()
                .map(|(label, yaw, pitch)| view_button(label, *yaw, *pitch, cx))
                .collect::<Vec<_>>(),
        )
        .into_any_element()
}

const AXES: [(&str, f32, f32); 6] = [
    ("+X", FRAC_PI_2, 0.0),
    ("−Y 前", 0.0, 0.0),
    ("−X", -FRAC_PI_2, 0.0),
    ("+Y 后", PI, 0.0),
    ("+Z 顶", 0.0, FRAC_PI_2),
    ("−Z 底", 0.0, -FRAC_PI_2),
];

fn view_button(
    label: &'static str,
    yaw: f32,
    pitch: f32,
    cx: &mut Context<StudioPrototype>,
) -> AnyElement {
    div()
        .px(px(9.))
        .py(px(4.))
        .rounded(px(6.))
        .bg(palette::control())
        .text_size(px(11.))
        .line_height(relative(1.4))
        .text_color(palette::fg())
        .whitespace_nowrap()
        .cursor_pointer()
        .child(label)
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            this.set_view(yaw, pitch);
            cx.notify();
        }))
        .into_any_element()
}
