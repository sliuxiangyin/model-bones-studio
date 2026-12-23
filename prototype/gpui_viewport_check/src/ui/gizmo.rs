//! GPUI-drawn view-axis gizmo for the viewport's top-right corner.
//!
//! The wgpu viewport is a native child HWND that normally paints above GPUI.
//! `NativeViewport::set_overlay_cutouts` carves the gizmo's top-right box out
//! of that HWND (see `viewport_overlay_cutouts`), so GPUI paints this widget
//! inside the hole with real font rendering and pointer hover feedback while
//! the projection still comes from `render::gizmo` so picture and hit-test
//! agree.

use gpui_kit::*;

use crate::{
    app::{StudioPrototype, native_viewport::OverlayCutout},
    render::{self, gizmo::ViewGizmoAxis, view_gizmo_axes},
    ui::palette,
};

/// Backing disc radius, reference pixels.
const DISC_RADIUS_REF: f32 = 58.0;
/// Stroke width of a resting / hovered axis, reference pixels.
const AXIS_WIDTH_REF: f32 = 2.4;
const AXIS_HOVER_WIDTH_REF: f32 = 3.6;
/// Dot radius of a positive / negative axis end, reference pixels.
const DOT_POSITIVE_REF: f32 = 5.2;
const DOT_NEGATIVE_REF: f32 = 3.8;
/// Gap between an axis end and its label centre, reference pixels.
const LABEL_GAP_REF: f32 = 15.0;
/// Label font size, reference pixels.
const LABEL_FONT_REF: f32 = 13.0;
/// Never shrink labels below this many logical pixels.
const LABEL_MIN_FONT_PX: f32 = 9.0;

/// Logical-pixel cutouts the native child viewport must release to GPUI:
/// the top-left mode-menu hole while it is open, plus the top-right gizmo box
/// whenever the gizmo is drawn (it is hidden during sculpt mode).
pub(crate) fn viewport_overlay_cutouts(app: &StudioPrototype, modal: bool) -> Vec<OverlayCutout> {
    // 原生子窗口高于 GPUI 图层。模态期间让整个视口交回 GPUI 绘制与命中。
    if modal && let Some((_, _, width, height)) = app.image_rect {
        return vec![OverlayCutout { x: 0., y: 0., width, height }];
    }
    let mut cutouts = Vec::new();
    for (open, rect) in [(app.mode_menu_open, &app.mode_menu_rect), (app.light_menu_open, &app.light_menu_rect)] {
        if !open { continue; }
        let menu_rect = rect.lock().ok().and_then(|guard| *guard);
        if let (Some((menu_x, menu_y, menu_w, menu_h)), Some((panel_x, panel_y, _, _))) =
            (menu_rect, app.image_rect)
        {
            let x = (menu_x - panel_x - 6.0).max(0.0);
            let width = menu_x + menu_w + 6.0 - panel_x - x;
            if width <= 0.0 { continue; }
            cutouts.push(OverlayCutout {
                // Cutout coords are relative to the native child window (the
                // viewport panel), while the menu is positioned in window space.
                x,
                y: (menu_y - panel_y - 4.0).max(0.0),
                width,
                height: menu_h + 8.0,
            });
        }
    }
    if app.sculpt_camera.is_none() {
        if let Some((_, _, panel_w, panel_h)) = app.image_rect {
            if panel_w > 0.0 && panel_h > 0.0 {
                let (x, y, width, height) = render::gizmo_panel_rect(panel_w, panel_h);
                cutouts.push(OverlayCutout { x, y, width, height });
            }
        }
    }
    cutouts.extend(super::annotation_window::drawer_rect(app));
    cutouts.extend(super::pose_window::drawer_rect(app));
    cutouts.extend(super::weight_window::drawer_rect(app));
    cutouts.extend(super::partition::drawer_rect(app));
    // 收起状态的权重工具按钮也占用原生子窗口的一小块矩形。
    cutouts.extend(super::weight_window::rail_cutout(app));
    cutouts.extend(super::model_picker::picker_rect(app));
    cutouts
}

/// The corner gizmo element, or `None` when the gizmo is hidden (sculpt mode,
/// no layout rect yet, or the camera lock is unavailable).
pub(crate) fn view_gizmo_overlay(app: &StudioPrototype) -> Option<AnyElement> {
    if app.sculpt_camera.is_some() {
        return None;
    }
    let (_, _, panel_w, panel_h) = app.image_rect?;
    if panel_w <= 0.0 || panel_h <= 0.0 {
        return None;
    }
    let camera = *app.camera.lock().ok()?;
    let scale = render::gizmo_panel_scale(panel_h);
    let (x0, _, box_w, box_h) = render::gizmo_panel_rect(panel_w, panel_h);
    let (center_panel_x, center_panel_y) = render::gizmo_panel_center(panel_w, panel_h);
    // The box is anchored at the panel's top-right, so its origin in panel
    // coordinates is (panel_w - box_w, 0) == (x0, 0).
    let _ = x0;
    let center = (center_panel_x - (panel_w - box_w), center_panel_y);
    let axes = view_gizmo_axes(camera.yaw, camera.pitch);
    let hovered = app.gizmo_hover;

    let mut container = div()
        .id("view-gizmo")
        .absolute()
        .top_0()
        .right_0()
        .w(px(box_w))
        .h(px(box_h))
        .bg(palette::viewport_clear());
    if hovered.is_some() {
        container = container.cursor_pointer();
    }

    let disc_r = DISC_RADIUS_REF * scale;
    let disc_fill: Hsla = rgb(0x1b1f27).into();
    let disc = div()
        .absolute()
        .left(px(center.0 - disc_r))
        .top(px(center.1 - disc_r))
        .w(px(disc_r * 2.0))
        .h(px(disc_r * 2.0))
        .rounded(px(disc_r))
        .bg(disc_fill)
        .border_1()
        .border_color(hsla(0.0, 0.0, 1.0, 0.08));

    let canvas_center = center;
    let canvas = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let origin = bounds.origin;
            let center_px = point(
                origin.x + px(canvas_center.0),
                origin.y + px(canvas_center.1),
            );
            let mut ordered: Vec<(usize, ViewGizmoAxis)> = axes
                .iter()
                .copied()
                .enumerate()
                .collect();
            ordered.sort_by(|(_, a), (_, b)| a.depth.total_cmp(&b.depth));

            // Pass 1: axis lines, back to front.
            for &(index, axis) in &ordered {
                let is_hovered = hovered == Some(index);
                let end = point(
                    origin.x + px(canvas_center.0 + axis.screen_x * scale),
                    origin.y + px(canvas_center.1 + axis.screen_y * scale),
                );
                let base: Hsla = rgb(axis.color).into();
                let color = if is_hovered { lighten(base, 0.22) } else { base };
                let width = ((if is_hovered { AXIS_HOVER_WIDTH_REF } else { AXIS_WIDTH_REF }) * scale)
                    .max(1.0);
                let mut builder = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(
                    StrokeOptions {
                        line_width: width,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..StrokeOptions::default()
                    },
                ));
                builder.move_to(center_px);
                builder.line_to(end);
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            }

            // Pass 2: axis end dots (and a soft halo on the hovered end).
            for &(index, axis) in &ordered {
                let is_hovered = hovered == Some(index);
                let end = point(
                    origin.x + px(canvas_center.0 + axis.screen_x * scale),
                    origin.y + px(canvas_center.1 + axis.screen_y * scale),
                );
                let base: Hsla = rgb(axis.color).into();
                let color = if is_hovered { lighten(base, 0.22) } else { base };
                let radius_ref = if axis.positive { DOT_POSITIVE_REF } else { DOT_NEGATIVE_REF }
                    + if is_hovered { 1.0 } else { 0.0 };
                let radius = (radius_ref * scale).max(2.0);
                let paint_circle = |window: &mut Window, radius: f32, color: Hsla| {
                    let bounds = Bounds::new(
                        point(end.x - px(radius), end.y - px(radius)),
                        size(px(radius * 2.0), px(radius * 2.0)),
                    );
                    window.paint_quad(fill(bounds, color).corner_radii(Corners::all(px(radius))));
                };
                if is_hovered {
                    paint_circle(window, radius + 4.0 * scale.max(0.6), Hsla { a: 0.2, ..base });
                }
                paint_circle(window, radius, color);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    let font_px = (LABEL_FONT_REF * scale).max(LABEL_MIN_FONT_PX);
    let label_height = font_px * 1.45;
    let margin = 2.0;
    let labels = axes.iter().enumerate().map(|(index, axis)| {
        let chars = axis.label.chars().count().max(1) as f32;
        let label_width = font_px * if chars > 1.0 { 2.35 } else { 1.25 };
        let magnitude = axis.screen_x.hypot(axis.screen_y).max(1e-3);
        let dx = axis.screen_x / magnitude;
        let dy = axis.screen_y / magnitude;
        let raw_x = center.0 + axis.screen_x * scale + dx * LABEL_GAP_REF * scale;
        let raw_y = center.1 + axis.screen_y * scale + dy * LABEL_GAP_REF * scale;
        let min_x = label_width * 0.5 + margin;
        let max_x = (box_w - label_width * 0.5 - margin).max(min_x);
        let min_y = label_height * 0.5 + margin;
        let max_y = (box_h - label_height * 0.5 - margin).max(min_y);
        let label_x = raw_x.clamp(min_x, max_x);
        let label_y = raw_y.clamp(min_y, max_y);
        let base: Hsla = rgb(axis.color).into();
        let is_hovered = hovered == Some(index);
        let color = if is_hovered {
            lighten(base, 0.32)
        } else if axis.positive {
            lighten(base, 0.16)
        } else {
            Hsla { a: 0.82, ..base }
        };
        let weight = if axis.positive { FontWeight::BOLD } else { FontWeight::MEDIUM };
        div()
            .absolute()
            .left(px(label_x - label_width * 0.5))
            .top(px(label_y - label_height * 0.5))
            .w(px(label_width))
            .h(px(label_height))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(font_px))
            .line_height(px(label_height))
            .font_weight(weight)
            .text_color(color)
            .whitespace_nowrap()
            .child(axis.label)
            .into_any_element()
    });

    Some(container.child(disc).child(canvas).children(labels).into_any_element())
}

/// Lighten an Hsla colour toward white by `amount` (0..=1).
fn lighten(color: Hsla, amount: f32) -> Hsla {
    Hsla {
        l: (color.l + (1.0 - color.l) * amount).min(1.0),
        ..color
    }
}
