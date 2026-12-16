use std::f32::consts::{FRAC_PI_2, PI};

use gpui_kit::{MouseDownEvent, *};

use crate::{app::StudioPrototype, config::TOP_BAR_HEIGHT};

/// One clickable end of the navigation compass. Directions are expressed in
/// SHA character space (right-handed, +Z up, -Y forward), then projected with
/// the exact same camera basis used by the WGPU renderer so the widget and the
/// mesh never disagree about what "front" means.
#[derive(Clone, Copy)]
pub(crate) struct GizmoAxis {
    label: &'static str,
    color: u32,
    yaw: f32,
    pitch: f32,
    screen_x: f32,
    screen_y: f32,
    depth: f32,
    positive: bool,
}

pub(crate) fn gizmo_axes(yaw: f32, pitch: f32) -> [GizmoAxis; 6] {
    // The direction/basis/colour math lives in the renderer's shared gizmo
    // module so the right-hand compass and the viewport overlay can never
    // drift apart. Only the pixel radius differs (SVG viewBox vs 1280 frame).
    const SVG_RADIUS: f32 = 27.0;
    crate::render::view_gizmo_axes(yaw, pitch).map(|axis| GizmoAxis {
        label: axis.label,
        color: axis.color,
        yaw: axis.view_yaw,
        pitch: axis.view_pitch,
        screen_x: axis.screen_x / crate::render::gizmo::GIZMO_RADIUS_PX * SVG_RADIUS,
        screen_y: axis.screen_y / crate::render::gizmo::GIZMO_RADIUS_PX * SVG_RADIUS,
        depth: axis.depth,
        positive: axis.positive,
    })
}

// GPUI paints SVG as a monochrome alpha mask tinted by `text_color`, so every
// colour needs its own layer. Shapes below are opaque black and get tinted.
fn gizmo_background_svg(inner: bool) -> String {
    let radius = if inner { 30 } else { 31 };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 80 80\" width=\"80\" height=\"80\"><circle cx=\"40\" cy=\"40\" r=\"{radius}\" fill=\"#000000\"/></svg>"
    )
}

fn gizmo_axis_svg(axis: &GizmoAxis) -> String {
    let opacity = 1.0;
    let x = TOP_BAR_HEIGHT + axis.screen_x;
    let y = TOP_BAR_HEIGHT + axis.screen_y;
    let mut svg = String::with_capacity(600);
    svg.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 80 80\" width=\"80\" height=\"80\">");
    svg.push_str(&format!(
        "<line x1=\"40\" y1=\"40\" x2=\"{x:.1}\" y2=\"{y:.1}\" stroke=\"#000000\" stroke-width=\"2.4\" stroke-linecap=\"round\" opacity=\"{opacity}\"/>"
    ));
    if axis.positive {
        svg.push_str(&format!(
            "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"6\" fill=\"#000000\" opacity=\"{opacity}\"/>"
        ));
        if !axis.label.is_empty() {
            let lx = TOP_BAR_HEIGHT + axis.screen_x * 1.35 - 3.0;
            let ly = TOP_BAR_HEIGHT + axis.screen_y * 1.35 + 3.0;
            svg.push_str(&format!(
                "<text x=\"{lx:.1}\" y=\"{ly:.1}\" fill=\"#000000\" font-family=\"sans-serif\" font-size=\"9\" font-weight=\"bold\" opacity=\"{opacity}\">{}</text>",
                axis.label
            ));
        }
    } else {
        svg.push_str(&format!(
            "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3.6\" fill=\"none\" stroke=\"#000000\" stroke-width=\"2\" opacity=\"{opacity}\"/>"
        ));
    }
    svg.push_str("</svg>");
    svg
}

/// Axis compass SVG layers, drawn back to front.
pub(crate) fn gizmo_layers(axes: &[GizmoAxis]) -> Vec<AnyElement> {
    let mut gizmo_layers: Vec<AnyElement> = vec![
        svg().data(gizmo_background_svg(false).as_bytes()).absolute().top(px(0.)).left(px(0.)).size(px(80.)).text_color(rgb(0x3a3f4b)).into_any_element(),
        svg().data(gizmo_background_svg(true).as_bytes()).absolute().top(px(0.)).left(px(0.)).size(px(80.)).text_color(rgb(0x1b1e24)).into_any_element(),
    ];
    let mut ordered_axes: Vec<&GizmoAxis> = axes.iter().collect();
    ordered_axes.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    for axis in ordered_axes {
        let markup = gizmo_axis_svg(axis);
        gizmo_layers.push(
            svg().data(markup.as_bytes())
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size(px(80.))
                .text_color(rgb(axis.color))
                .into_any_element(),
        );
    }
    gizmo_layers
}

/// Clickable axis compass hit targets.
pub(crate) fn gizmo_hits(axes: &[GizmoAxis], cx: &mut Context<StudioPrototype>) -> Vec<AnyElement> {
    let gizmo_hits: Vec<AnyElement> = axes
        .iter()
        .map(|axis| {
            let view_yaw = axis.yaw;
            let view_pitch = axis.pitch;
            div()
                .absolute()
                .left(px(TOP_BAR_HEIGHT + axis.screen_x - 9.0))
                .top(px(TOP_BAR_HEIGHT + axis.screen_y - 9.0))
                .size(px(18.))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    this.set_view(view_yaw, view_pitch);
                    cx.notify();
                }))
                .into_any_element()
        })
        .collect();
    gizmo_hits
}

/// Extra top/bottom orthogonal view buttons shown beside the compass.
pub(crate) fn extra_view_buttons(cx: &mut Context<StudioPrototype>) -> Vec<AnyElement> {
    let extra_view_buttons: Vec<AnyElement> = vec![
        view_button("+Z 顶", 0.0, FRAC_PI_2, cx),
        view_button("−Z 底", 0.0, -FRAC_PI_2, cx),
    ];
    extra_view_buttons
}

pub(crate) fn view_button(
    label: &'static str,
    yaw: f32,
    pitch: f32,
    cx: &mut Context<StudioPrototype>,
) -> AnyElement {
    div()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(0x383c46))
        .cursor_pointer()
        .child(label)
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            this.set_view(yaw, pitch);
            cx.notify();
        }))
        .into_any_element()
}

/// Full view-control cluster for the right-hand inspector card: navigation
/// compass, fixed-view toggle and orthogonal view buttons. Grouped here so the
/// direction math stays beside the buttons that emit it. Moving this out of
/// the viewport keeps the viewport free of GPUI overlays for stage C's wgpu
/// surface child window.
pub(crate) fn view_controls_panel(
    yaw: f32,
    pitch: f32,
    fixed_views: bool,
    cx: &mut Context<StudioPrototype>,
) -> AnyElement {
    let axes = gizmo_axes(yaw, pitch);
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .child(
            div()
                .relative()
                .size(px(80.))
                .children(gizmo_layers(&axes))
                .children(gizmo_hits(&axes, cx)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(if fixed_views { rgb(0x315b4b) } else { rgb(0x383c46) })
                .cursor_pointer()
                .child(if fixed_views { gpui_kit::assets::IconName::LockKeyhole } else { gpui_kit::assets::IconName::LockKeyholeOpen })
                .child(if fixed_views { "视角固定" } else { "固定视角" })
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.toggle_fixed_views();
                    cx.notify();
                })),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(view_button("+X", FRAC_PI_2, 0.0, cx))
                .child(view_button("−Y 前", 0.0, 0.0, cx))
                .child(view_button("−X", -FRAC_PI_2, 0.0, cx)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(view_button("+Y 后", PI, 0.0, cx))
                .children(extra_view_buttons(cx)),
        )
        .into_any_element()
}
