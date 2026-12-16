//! Shared view-axis gizmo math.
//!
//! The same six axis endpoints drive both the WGPU overlay drawn into the
//! viewport corner and the click hit-test in the app shell, so the picture and
//! the clickable targets can never disagree about which way is "front".
//! Directions use the identical camera basis as `camera.rs` (SHA space is
//! converted to GLB scene space before the basis is applied).

use std::f32::consts::{FRAC_PI_2, PI};

use glam::Vec3;

use crate::config::{WIDTH, WORLD_UP_SWITCH_DOT};

/// Reference-space (1280×1280) distance from the viewport corner to an axis end.
pub const GIZMO_RADIUS_PX: f32 = 52.0;
/// Reference-space centre of the gizmo, measured from the viewport top-right.
/// The widget lives in the upper-right corner so the character (centred in the
/// viewport) never overlaps it.
pub const GIZMO_CENTER_PX: (f32, f32) = (WIDTH as f32 - 78.0, 78.0);
/// Hit radius around each axis end, in reference pixels.
pub const GIZMO_HIT_RADIUS_PX: f32 = 24.0;
/// One backing disc + six axes × (line + dot) + the axis labels below.
/// Label strokes: X=2, −X=3, Y=3, −Y=4, Z=3, −Z=4 → 19.
pub const GIZMO_LABEL_SEGMENT_COUNT: usize = 19;
pub const GIZMO_INSTANCE_COUNT: usize = 1 + 6 * 2 + GIZMO_LABEL_SEGMENT_COUNT;

/// A single stroke of a vector glyph in a local 0..1 box (y down), drawn as a
/// wgpu overlay line. The tiny font keeps axis labels in the same GPU pass as
/// the gizmo itself — no font atlas, no glyph rasteriser, no extra draw call.
pub type GlyphSegment = [[f32; 2]; 2];

const GLYPH_X: &[GlyphSegment] = &[
    [[0.0, 0.0], [1.0, 1.0]],
    [[1.0, 0.0], [0.0, 1.0]],
];
const GLYPH_Y: &[GlyphSegment] = &[
    [[0.0, 0.0], [0.5, 0.5]],
    [[1.0, 0.0], [0.5, 0.5]],
    [[0.5, 0.5], [0.5, 1.0]],
];
const GLYPH_Z: &[GlyphSegment] = &[
    [[0.0, 0.0], [1.0, 0.0]],
    [[1.0, 0.0], [0.0, 1.0]],
    [[0.0, 1.0], [1.0, 1.0]],
];
const GLYPH_MINUS: &[GlyphSegment] = &[
    [[0.0, 0.5], [1.0, 0.5]],
];

fn glyph_for(ch: char) -> &'static [GlyphSegment] {
    match ch {
        'X' => GLYPH_X,
        'Y' => GLYPH_Y,
        'Z' => GLYPH_Z,
        '-' | '\u{2212}' => GLYPH_MINUS,
        _ => &[],
    }
}

/// Number of overlay line strokes an axis label needs.
pub fn label_segment_count(label: &str) -> usize {
    label.chars().map(|ch| glyph_for(ch).len()).sum()
}

/// Append the label's glyph strokes, mapped from the unit glyph box into a
/// `w`×`h` box centred at `(cx, cy)`, in reference pixels (y down).
pub fn push_label_segments(
    label: &str,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    out: &mut Vec<GlyphSegment>,
) {
    let glyphs: Vec<&[GlyphSegment]> = label.chars().map(glyph_for).collect();
    let count = glyphs.len();
    if count == 0 {
        return;
    }
    let advance = w * 0.7;
    let total_width = advance * (count as f32 - 1.0) + w;
    let left = cx - total_width * 0.5;
    let top = cy - h * 0.5;
    for (index, glyph) in glyphs.iter().enumerate() {
        let gx = left + advance * index as f32;
        for segment in *glyph {
            out.push([
                [gx + segment[0][0] * w, top + segment[0][1] * h],
                [gx + segment[1][0] * w, top + segment[1][1] * h],
            ]);
        }
    }
}

/// One clickable end of the view gizmo. Colours are viewport data-overlay
/// colours (the same palette the inspector compass uses), so literal RGB is
/// intentional here and not a UI theme token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewGizmoAxis {
    pub label: &'static str,
    pub color: u32,
    pub view_yaw: f32,
    pub view_pitch: f32,
    /// Screen-space offset from the gizmo centre, reference pixels, y down.
    pub screen_x: f32,
    pub screen_y: f32,
    /// Camera-space depth, used only to sort back axes behind front axes.
    pub depth: f32,
    pub positive: bool,
}

/// Compute the six axis ends for a camera at `yaw` / `pitch`.
///
/// The basis (direction / right / up) is copied verbatim from
/// `camera::compute_view_projection_aspect`; SHA (X, Y, Z) axes are expressed
/// in GLB scene space before projection, matching the mesh and the overlay.
pub fn view_gizmo_axes(yaw: f32, pitch: f32) -> [ViewGizmoAxis; 6] {
    let direction = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let world_up = if direction.dot(Vec3::Y).abs() > WORLD_UP_SWITCH_DOT { Vec3::Z } else { Vec3::Y };
    let right = world_up.cross(direction).normalize_or_zero();
    let up = direction.cross(right).normalize_or_zero();

    // SHA (X, Y, Z) -> GLB scene (X, Y-up, Z-forward): (x, z, -y).
    // Labels cover both directions; WGPU draws the positive ones in full
    // colour and the negative ones in a dimmer tone (see draw.rs).
    let specs: [(&str, u32, f32, f32, Vec3, bool); 6] = [
        ("X", 0xf07178, FRAC_PI_2, 0.0, Vec3::X, true),
        ("−X", 0xa34b52, -FRAC_PI_2, 0.0, -Vec3::X, false),
        ("Y", 0x7ecb8f, PI, 0.0, Vec3::new(0.0, 0.0, -1.0), true),
        ("−Y", 0x4f8a5c, 0.0, 0.0, Vec3::new(0.0, 0.0, 1.0), false),
        ("Z", 0x7ab4f7, 0.0, FRAC_PI_2, Vec3::Y, true),
        ("−Z", 0x4d769f, 0.0, -FRAC_PI_2, -Vec3::Y, false),
    ];
    specs.map(|(label, color, view_yaw, view_pitch, axis, positive)| ViewGizmoAxis {
        label,
        color,
        view_yaw,
        view_pitch,
        screen_x: axis.dot(right) * GIZMO_RADIUS_PX,
        screen_y: -axis.dot(up) * GIZMO_RADIUS_PX,
        depth: axis.dot(direction),
        positive,
    })
}

/// Hit-test a click given in reference 1280×1280 viewport pixels. Returns the
/// fixed view (yaw, pitch) of the axis end under the cursor, if any.
pub fn view_gizmo_hit(x: f32, y: f32, yaw: f32, pitch: f32) -> Option<(f32, f32)> {
    let (cx, cy) = GIZMO_CENTER_PX;
    let mut best: Option<(f32, (f32, f32))> = None;
    for axis in view_gizmo_axes(yaw, pitch) {
        let dx = x - (cx + axis.screen_x);
        let dy = y - (cy + axis.screen_y);
        let distance = dx * dx + dy * dy;
        if distance <= GIZMO_HIT_RADIUS_PX * GIZMO_HIT_RADIUS_PX
            && best.map_or(true, |(previous, _)| distance < previous)
        {
            best = Some((distance, (axis.view_yaw, axis.view_pitch)));
        }
    }
    best.map(|(_, view)| view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gizmo_hit_matches_the_axis_it_is_drawn_at() {
        let (yaw, pitch) = (0.3_f32, 0.2_f32);
        for axis in view_gizmo_axes(yaw, pitch) {
            let x = GIZMO_CENTER_PX.0 + axis.screen_x;
            let y = GIZMO_CENTER_PX.1 + axis.screen_y;
            assert_eq!(
                view_gizmo_hit(x, y, yaw, pitch),
                Some((axis.view_yaw, axis.view_pitch)),
                "axis {} must be clickable at its drawn end",
                axis.label,
            );
        }
        assert_eq!(view_gizmo_hit(320.0, 320.0, yaw, pitch), None);
    }

    #[test]
    fn gizmo_centre_is_in_the_top_right_corner() {
        let (cx, cy) = GIZMO_CENTER_PX;
        assert!(cx > WIDTH as f32 * 0.75, "gizmo must sit near the right edge");
        assert!(cy < WIDTH as f32 * 0.25, "gizmo must sit near the top edge");
    }

    #[test]
    fn all_six_axes_have_labels_and_the_segment_count_matches() {
        let axes = view_gizmo_axes(0.3, 0.2);
        let total: usize = axes.iter().map(|axis| label_segment_count(axis.label)).sum();
        assert_eq!(axes.iter().filter(|axis| axis.label.is_empty()).count(), 0);
        assert_eq!(total, GIZMO_LABEL_SEGMENT_COUNT);
        assert_eq!(GIZMO_INSTANCE_COUNT, 1 + 6 * 2 + total);
    }

    #[test]
    fn gizmo_axes_follow_the_camera() {
        // Camera at yaw 0 sits on scene +Z, so that axis end is nearest the
        // viewer (largest depth) while the opposite end is furthest away.
        let axes = view_gizmo_axes(0.0, 0.0);
        let front = axes.iter().find(|axis| (axis.view_yaw, axis.view_pitch) == (0.0, 0.0)).unwrap();
        let back = axes.iter().find(|axis| (axis.view_yaw, axis.view_pitch) == (PI, 0.0)).unwrap();
        assert!(front.depth > 0.9, "the near axis must point toward the camera");
        assert!(back.depth < -0.9, "the opposite axis must point away");
    }
}
