//! Geometry, palette and label layout for the post-FXAA view gizmo.
//!
//! Split out of `gizmo_overlay.rs` so the render layer only owns GPU state
//! and text brushing. Layout follows the old `src/ui/gizmo.rs` widget, with a
//! translucent backing disc and larger axis labels.

use bytemuck::{Pod, Zeroable};

use crate::config::{HEIGHT, WIDTH};
use crate::gizmo::{
    GIZMO_BOX_REF_PX, GIZMO_CENTER_PX, ViewGizmoAxis, ViewGizmoState, view_gizmo_axes,
};

const DISC_RADIUS_REF: f32 = 58.0;
const DISC_FILL: u32 = 0x1b1f27;
const DISC_FILL_ALPHA: f32 = 0.55;
const DISC_BORDER_ALPHA: f32 = 0.12;
const AXIS_WIDTH_REF: f32 = 2.4;
const AXIS_HOVER_WIDTH_REF: f32 = 3.6;
const DOT_POSITIVE_REF: f32 = 5.2;
const DOT_NEGATIVE_REF: f32 = 3.8;
const LABEL_GAP_REF: f32 = 17.0;
const LABEL_FONT_REF: f32 = 30.0;
pub(super) const MAX_INSTANCES: usize = 32;
const AA_PAD_PX: f32 = 1.5;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct GizmoInstance {
    rect: [f32; 4],
    color: [f32; 4],
    geom: [f32; 4],
    params: [f32; 4],
}

pub(super) struct PendingLabel {
    pub(super) text: &'static str,
    pub(super) center: [f32; 2],
    pub(super) color: [f32; 4],
    pub(super) font_px: f32,
    pub(super) bold: bool,
}

/// Screen-space frame shared by the disc, axes and labels.
struct GizmoFrame {
    center: (f32, f32),
    center_logical: (f32, f32),
    box_origin: (f32, f32),
    box_side: f32,
    unit: f32,
    to_virtual: f32,
    scale: f32,
    swizzle_rb: bool,
}

impl GizmoFrame {
    fn new(panel_scale: f32, view_width: f32, view_height: f32, swizzle_rb: bool) -> Self {
        let scale = panel_scale.clamp(0.01, 100.0);
        let unit = (view_height.max(1.0) / HEIGHT as f32).max(1e-4);
        let to_virtual = unit / scale;
        let box_origin = (view_width - GIZMO_BOX_REF_PX * unit, 0.0);
        let box_side = GIZMO_BOX_REF_PX * scale;
        let center_logical = (
            box_side - (WIDTH as f32 - GIZMO_CENTER_PX.0) * scale,
            GIZMO_CENTER_PX.1 * scale,
        );
        let center = (
            box_origin.0 + center_logical.0 * to_virtual,
            box_origin.1 + center_logical.1 * to_virtual,
        );
        Self {
            center,
            center_logical,
            box_origin,
            box_side,
            unit,
            to_virtual,
            scale,
            swizzle_rb,
        }
    }

    fn axis_end(&self, axis: &ViewGizmoAxis) -> (f32, f32) {
        (
            self.center.0 + axis.screen_x * self.unit,
            self.center.1 + axis.screen_y * self.unit,
        )
    }
}

pub(super) fn build_geometry(
    yaw: f32,
    pitch: f32,
    state: ViewGizmoState,
    view_width: f32,
    view_height: f32,
    swizzle_rb: bool,
) -> (Vec<GizmoInstance>, Vec<PendingLabel>) {
    let axes = view_gizmo_axes(yaw, pitch);
    let frame = GizmoFrame::new(state.panel_scale, view_width, view_height, swizzle_rb);
    let mut instances = Vec::with_capacity(MAX_INSTANCES);
    push_disc(&mut instances, &frame);
    let mut ordered: Vec<(usize, ViewGizmoAxis)> = axes.iter().copied().enumerate().collect();
    ordered.sort_by(|(_, a), (_, b)| a.depth.total_cmp(&b.depth));
    push_axis_lines(&mut instances, &frame, &ordered, state.hover);
    push_axis_dots(&mut instances, &frame, &ordered, state.hover);
    let labels = build_labels(&axes, &frame, state.hover);
    (instances, labels)
}

fn push_disc(out: &mut Vec<GizmoInstance>, frame: &GizmoFrame) {
    let disc_radius = DISC_RADIUS_REF * frame.unit;
    push_circle(
        out,
        frame.center,
        disc_radius,
        rgba(hex_rgb(DISC_FILL), DISC_FILL_ALPHA, frame.swizzle_rb),
    );
    let border = frame.to_virtual;
    if border > 0.0 {
        push_ring(
            out,
            frame.center,
            (disc_radius - border * 0.5).max(0.0),
            border * 0.5,
            rgba([1.0, 1.0, 1.0], DISC_BORDER_ALPHA, frame.swizzle_rb),
        );
    }
}

fn push_axis_lines(
    out: &mut Vec<GizmoInstance>,
    frame: &GizmoFrame,
    ordered: &[(usize, ViewGizmoAxis)],
    hover: Option<usize>,
) {
    for &(index, axis) in ordered {
        let hovered = hover == Some(index);
        let base = hex_rgb(axis.color);
        let color = if hovered { lighten(base, 0.22) } else { base };
        let width_ref = if hovered {
            AXIS_HOVER_WIDTH_REF
        } else {
            AXIS_WIDTH_REF
        };
        let width = (width_ref * frame.unit).max(frame.to_virtual);
        push_segment(
            out,
            frame.center,
            frame.axis_end(&axis),
            width * 0.5,
            rgba(color, 1.0, frame.swizzle_rb),
        );
    }
}

fn push_axis_dots(
    out: &mut Vec<GizmoInstance>,
    frame: &GizmoFrame,
    ordered: &[(usize, ViewGizmoAxis)],
    hover: Option<usize>,
) {
    for &(index, axis) in ordered {
        let hovered = hover == Some(index);
        let base = hex_rgb(axis.color);
        let color = if hovered { lighten(base, 0.22) } else { base };
        let end = frame.axis_end(&axis);
        let radius_ref = if axis.positive {
            DOT_POSITIVE_REF
        } else {
            DOT_NEGATIVE_REF
        } + if hovered { 1.0 } else { 0.0 };
        let radius = (radius_ref * frame.unit).max(2.0 * frame.to_virtual);
        if hovered {
            let halo = radius + 4.0 * frame.scale.max(0.6) * frame.to_virtual;
            push_circle(out, end, halo, rgba(base, 0.2, frame.swizzle_rb));
        }
        push_circle(out, end, radius, rgba(color, 1.0, frame.swizzle_rb));
    }
}

fn build_labels(
    axes: &[ViewGizmoAxis],
    frame: &GizmoFrame,
    hover: Option<usize>,
) -> Vec<PendingLabel> {
    let font_logical = (LABEL_FONT_REF * frame.scale).max(9.0);
    let font_px = font_logical * frame.to_virtual;
    let label_height = font_logical * 1.45;
    let margin = 2.0;
    let mut labels = Vec::with_capacity(axes.len());
    for (index, axis) in axes.iter().enumerate() {
        let hovered = hover == Some(index);
        let base = hex_rgb(axis.color);
        let color = if hovered {
            rgba(lighten(base, 0.32), 1.0, frame.swizzle_rb)
        } else if axis.positive {
            rgba(lighten(base, 0.16), 1.0, frame.swizzle_rb)
        } else {
            rgba(base, 0.82, frame.swizzle_rb)
        };
        let chars = axis.label.chars().count().max(1) as f32;
        let label_width = font_logical * if chars > 1.0 { 2.35 } else { 1.25 };
        let magnitude = axis.screen_x.hypot(axis.screen_y).max(1e-3);
        let dx = axis.screen_x / magnitude;
        let dy = axis.screen_y / magnitude;
        let raw_x =
            frame.center_logical.0 + axis.screen_x * frame.scale + dx * LABEL_GAP_REF * frame.scale;
        let raw_y =
            frame.center_logical.1 + axis.screen_y * frame.scale + dy * LABEL_GAP_REF * frame.scale;
        let min_x = label_width * 0.5 + margin;
        let max_x = (frame.box_side - label_width * 0.5 - margin).max(min_x);
        let min_y = label_height * 0.5 + margin;
        let max_y = (frame.box_side - label_height * 0.5 - margin).max(min_y);
        let label_x = raw_x.clamp(min_x, max_x);
        let label_y = raw_y.clamp(min_y, max_y);
        labels.push(PendingLabel {
            text: axis.label,
            center: [
                frame.box_origin.0 + label_x * frame.to_virtual,
                frame.box_origin.1 + label_y * frame.to_virtual,
            ],
            color,
            font_px,
            bold: axis.positive,
        });
    }
    labels
}

fn push_segment(
    out: &mut Vec<GizmoInstance>,
    a: (f32, f32),
    b: (f32, f32),
    half_width: f32,
    color: [f32; 4],
) {
    let min_x = a.0.min(b.0) - half_width - AA_PAD_PX;
    let max_x = a.0.max(b.0) + half_width + AA_PAD_PX;
    let min_y = a.1.min(b.1) - half_width - AA_PAD_PX;
    let max_y = a.1.max(b.1) + half_width + AA_PAD_PX;
    out.push(GizmoInstance {
        rect: [
            min_x,
            min_y,
            (max_x - min_x).max(1e-3),
            (max_y - min_y).max(1e-3),
        ],
        color,
        geom: [a.0, a.1, b.0, b.1],
        params: [0.0, half_width, 0.0, 0.0],
    });
}

fn push_circle(out: &mut Vec<GizmoInstance>, center: (f32, f32), radius: f32, color: [f32; 4]) {
    push_segment(out, center, center, radius, color);
}

fn push_ring(
    out: &mut Vec<GizmoInstance>,
    center: (f32, f32),
    radius: f32,
    half_thickness: f32,
    color: [f32; 4],
) {
    let outer = radius + half_thickness + AA_PAD_PX;
    out.push(GizmoInstance {
        rect: [center.0 - outer, center.1 - outer, outer * 2.0, outer * 2.0],
        color,
        geom: [center.0, center.1, radius, half_thickness],
        params: [1.0, 0.0, 0.0, 0.0],
    });
}

fn hex_rgb(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
    ]
}

fn rgba(color: [f32; 3], alpha: f32, swizzle_rb: bool) -> [f32; 4] {
    if swizzle_rb {
        [color[2], color[1], color[0], alpha]
    } else {
        [color[0], color[1], color[2], alpha]
    }
}

/// Match GPUI's `lighten`: raise HSL lightness toward white, keeping hue and
/// saturation, then convert back to RGB.
fn lighten(rgb: [f32; 3], amount: f32) -> [f32; 3] {
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    let lightness = (max + min) * 0.5;
    let next = (lightness + (1.0 - lightness) * amount).min(1.0);
    let delta = max - min;
    if delta <= 1e-6 {
        return [next; 3];
    }
    let saturation = if lightness > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let hue = if max == rgb[0] {
        ((rgb[1] - rgb[2]) / delta + if rgb[1] < rgb[2] { 6.0 } else { 0.0 }) / 6.0
    } else if max == rgb[1] {
        ((rgb[2] - rgb[0]) / delta + 2.0) / 6.0
    } else {
        ((rgb[0] - rgb[1]) / delta + 4.0) / 6.0
    };
    hsl_to_rgb(hue, saturation, next)
}

fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    if saturation <= 1e-6 {
        return [lightness; 3];
    }
    let q = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let p = 2.0 * lightness - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [
        channel(hue + 1.0 / 3.0),
        channel(hue),
        channel(hue - 1.0 / 3.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_adds_one_halo_and_keeps_six_labels() {
        let visible = ViewGizmoState {
            visible: true,
            hover: Some(0),
            panel_scale: 0.6,
        };
        let (instances, labels) =
            build_geometry(0.4, 0.2, visible, WIDTH as f32, HEIGHT as f32, false);
        assert_eq!(instances.len(), 15, "disc+border+6 lines+6 dots+1 halo");
        assert!(
            instances[0].color[3] < 1.0,
            "disc fill must stay translucent"
        );
        assert_eq!(labels.len(), 6);
        let hidden = ViewGizmoState {
            hover: None,
            ..visible
        };
        let (instances, _) = build_geometry(0.4, 0.2, hidden, WIDTH as f32, HEIGHT as f32, false);
        assert_eq!(instances.len(), 14);
    }

    #[test]
    fn lighten_raises_lightness_without_changing_hue_bucket() {
        let base = hex_rgb(0xf07178);
        let brighter = lighten(base, 0.22);
        assert!(brighter.iter().sum::<f32>() > base.iter().sum::<f32>());
        assert!(brighter[0] >= brighter[1]);
        assert!(brighter[0] >= brighter[2]);
    }
}
