//! In-viewport pose drawer: view presets, skeleton overlay toggle, controller
//! list, reset and probe buttons.
//!
//! Layout and interaction mirror `annotation_window`: the panel hugs the
//! viewport's right edge below the top bar while expanded, and collapses to a
//! rail icon below the view-axis gizmo (`rail_top`). The native child viewport
//! releases the same rectangle through `drawer_rect`.
use super::annotation_window::{COLLAPSED_WIDTH, PANEL_WIDTH, RAIL_HEIGHT, rail_top};
use crate::{app::{AppMode, StudioPrototype}, ui::palette};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Placement, Sizable,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
    },
    *,
};

pub(super) fn drawer_rect(
    app: &StudioPrototype,
) -> Option<crate::app::native_viewport::OverlayCutout> {
    if app.app_mode != AppMode::Pose || app.sculpt_camera.is_some() {
        return None;
    }
    let (_, _, w, h) = app.image_rect?;
    if w <= 0. || h <= 0. {
        return None;
    }
    let (y, width, height) = if app.pose_panel_expanded {
        (0.0, PANEL_WIDTH, h)
    } else {
        let y = rail_top(h);
        (y, COLLAPSED_WIDTH, RAIL_HEIGHT)
    };
    Some(crate::app::native_viewport::OverlayCutout {
        x: (w - width).max(0.0),
        y,
        width: width.min(w),
        height: height.min(h - y),
    })
}

pub(super) fn drawer(app: &StudioPrototype, cx: &mut Context<StudioPrototype>) -> Option<AnyElement> {
    let rect = drawer_rect(app)?;
    let panel = div()
        .id("pose-drawer")
        .absolute()
        .right_0()
        .top(px(rect.y))
        .w(px(rect.width))
        .h(px(rect.height))
        .text_color(palette::fg())
        .text_size(px(palette::text::ROW))
        .line_height(relative(1.5))
        .border_color(cx.theme().border)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation());
    if !app.pose_panel_expanded {
        return Some(
            panel
                .border_1()
                .rounded_lg()
                .bg(palette::topbar())
                .items_center()
                .child(rail_button(rect.height, cx))
                .into_any_element(),
        );
    }
    let panel = panel.bg(palette::panel()).border_l_1().shadow(vec![
        BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.)),
    ]);
    Some(
        panel
            .child(drawer_header(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(super::panels::pose_panel(app, cx)),
            )
            .into_any_element(),
    )
}

fn rail_button(height: f32, cx: &Context<StudioPrototype>) -> Button {
    let row = (height - 8.).max(20.);
    Button::new("expand-pose-panel")
        .ghost()
        .size(px(22.))
        .h(px(row))
        .p_0()
        .rounded_md()
        .text_color(palette::muted())
        .icon(Icon::new(IconName::Bone).with_size(px(13.)))
        .accessibility_label("姿态")
        .tooltip("姿态")
        .tooltip_placement(Placement::Right)
        .on_click(cx.listener(|this, _, _, cx| {
            this.pose_panel_expanded = true;
            cx.notify();
        }))
}

fn drawer_header(cx: &Context<StudioPrototype>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(12.))
        .pt(px(12.))
        .pb(px(8.))
        .flex_shrink_0()
        .gap_2()
        .child(super::widgets::panel_title("姿态"))
        .child(div().flex_1())
        .child(
            Button::new("close-pose-drawer")
                .ghost()
                .rounded(px(5.))
                .text_size(px(palette::text::ROW))
                .text_color(palette::muted())
                .px(px(6.))
                .py(px(2.))
                .h(px(23.5))
                .label("×")
                .tooltip("收起姿态面板")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pose_panel_expanded = false;
                    cx.notify();
                })),
        )
        .into_any_element()
}
