//! CPU-assembled overlay instances for the pose-mode controllers.
//!
//! The controller layout comes from \`model_core::pose::layout_controllers\`
//! (shared with UI hit testing). Shapes are emitted as capsule segments / dots
//! in the existing overlay instance format, so they reuse the same shader,
//! alpha blending and depth-occlusion path as the skeleton overlay. Controller
//! instances pin depth to -1 (always drawn on top) because controllers must
//! stay clickable even when a limb sits in front of them.

use super::*;
use crate::pose::{
    ControllerForm, ControllerGroup, ControllerSide, GIZMO_ARROW_INNER, GIZMO_ARROW_OUTER,
    GIZMO_RING_RADIUS, PoseOverlayState, PoseState, RigBind, layout_controllers,
};

/// Hard cap for one frame's controller instances (well above the ~700 the
/// full body + face sets with gizmo emit).
pub(crate) const CONTROLLER_INSTANCE_CAPACITY: usize = 1536;

const RING_SEGMENTS: usize = 40;
const ELLIPSE_SEGMENTS: usize = 56;
const ARC_SEGMENTS: usize = 22;
const EYE_SEGMENTS: usize = 28;
const TAU: f32 = std::f32::consts::TAU;

const SELECTED_COLOR: [f32; 4] = [1.0, 0.72, 0.36, 1.0];

fn base_color(side: ControllerSide) -> [f32; 4] {
    match side {
        ControllerSide::Center => [1.0, 0.745, 0.216, 0.95],
        ControllerSide::Left => [0.255, 0.804, 1.0, 0.95],
        ControllerSide::Right => [1.0, 0.412, 0.608, 0.95],
    }
}

fn lighten(color: [f32; 4], amount: f32) -> [f32; 4] {
    [
        color[0] + (1.0 - color[0]) * amount,
        color[1] + (1.0 - color[1]) * amount,
        color[2] + (1.0 - color[2]) * amount,
        color[3],
    ]
}

fn px_to_ndc(point: [f32; 2]) -> [f32; 2] {
    [
        point[0] / WIDTH as f32 * 2.0 - 1.0,
        1.0 - point[1] / HEIGHT as f32 * 2.0,
    ]
}

fn push_line(
    out: &mut Vec<OverlayInstance>,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: [f32; 4],
) {
    if out.len() >= CONTROLLER_INSTANCE_CAPACITY {
        return;
    }
    let p0 = px_to_ndc(a);
    let p1 = px_to_ndc(b);
    out.push(OverlayInstance {
        p0,
        p1,
        color,
        occluded_color: color,
        // Depth -1: always in front of the scene depth buffer.
        meta: [-1.0, width, 0.0, 0.0],
    });
}

fn push_dot(out: &mut Vec<OverlayInstance>, at: [f32; 2], radius: f32, color: [f32; 4]) {
    if out.len() >= CONTROLLER_INSTANCE_CAPACITY {
        return;
    }
    let p = px_to_ndc(at);
    out.push(OverlayInstance {
        p0: p,
        p1: p,
        color,
        occluded_color: color,
        meta: [-1.0, radius, 1.0, 0.0],
    });
}

/// Emit a closed ellipse (ring) in reference-pixel space. \`rx\` is already in
/// vertical reference pixels (the shader's radius convention applies the
/// horizontal aspect correction to the stroke width, the polyline samples the
/// horizontal radius divided by the panel aspect).
fn push_ellipse(
    out: &mut Vec<OverlayInstance>,
    center: [f32; 2],
    rx: f32,
    ry: f32,
    aspect: f32,
    segments: usize,
    width: f32,
    color: [f32; 4],
) {
    let rxp = rx / aspect;
    let mut previous = [center[0] + rxp, center[1]];
    for index in 1..=segments {
        let angle = index as f32 / segments as f32 * TAU;
        let point = [center[0] + rxp * angle.cos(), center[1] + ry * angle.sin()];
        push_line(out, previous, point, width, color);
        previous = point;
    }
}

fn r_to_px(center: [f32; 2], xr: f32, yr: f32, aspect: f32) -> [f32; 2] {
    [center[0] + xr / aspect, center[1] + yr]
}

fn push_arc(
    out: &mut Vec<OverlayInstance>,
    center: [f32; 2],
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    aspect: f32,
    width: f32,
    color: [f32; 4],
) {
    let mut previous: Option<[f32; 2]> = None;
    for index in 0..=ARC_SEGMENTS {
        let t = index as f32 / ARC_SEGMENTS as f32;
        let degrees = start_deg + (end_deg - start_deg) * t;
        let angle = degrees.to_radians();
        let point = r_to_px(center, radius * angle.cos(), radius * angle.sin(), aspect);
        if let Some(last) = previous {
            push_line(out, last, point, width, color);
        }
        previous = Some(point);
    }
    // End handles: small dots make the arc look and feel draggable.
    for degrees in [start_deg, end_deg] {
        let angle = degrees.to_radians();
        let point = r_to_px(center, radius * angle.cos(), radius * angle.sin(), aspect);
        push_dot(out, point, width * 1.35, color);
    }
}

fn push_box(
    out: &mut Vec<OverlayInstance>,
    center: [f32; 2],
    half_w: f32,
    half_h: f32,
    aspect: f32,
    width: f32,
    color: [f32; 4],
    selected: bool,
) {
    let hw = half_w / aspect;
    let tl = [center[0] - hw, center[1] - half_h];
    let tr = [center[0] + hw, center[1] - half_h];
    let br = [center[0] + hw, center[1] + half_h];
    let bl = [center[0] - hw, center[1] + half_h];
    push_line(out, tl, tr, width, color);
    push_line(out, tr, br, width, color);
    push_line(out, br, bl, width, color);
    push_line(out, bl, tl, width, color);
    if selected {
        for corner in [tl, tr, br, bl] {
            push_dot(out, corner, width * 1.5, color);
        }
    }
}

fn push_gaze(
    out: &mut Vec<OverlayInstance>,
    center: [f32; 2],
    radius: f32,
    dot_offset: [f32; 2],
    aspect: f32,
    width: f32,
    color: [f32; 4],
    selected: bool,
) {
    push_ellipse(
        out,
        center,
        radius,
        radius,
        aspect,
        EYE_SEGMENTS,
        width,
        color,
    );
    let cross = [color[0], color[1], color[2], color[3] * 0.55];
    let reach = radius * 0.42;
    push_line(
        out,
        r_to_px(center, -reach, 0.0, aspect),
        r_to_px(center, reach, 0.0, aspect),
        width * 0.75,
        cross,
    );
    push_line(
        out,
        r_to_px(center, 0.0, -reach, aspect),
        r_to_px(center, 0.0, reach, aspect),
        width * 0.75,
        cross,
    );
    let dot = r_to_px(center, dot_offset[0], dot_offset[1], aspect);
    let dot_color = if selected {
        SELECTED_COLOR
    } else {
        lighten(color, 0.35)
    };
    push_dot(out, dot, width * 1.9, dot_color);
    // Gaze anchor ring at the eye centre keeps the resting position readable.
    push_dot(out, center, width * 0.85, dot_color);
}

fn push_gizmo(
    out: &mut Vec<OverlayInstance>,
    center: [f32; 2],
    def: &crate::pose::ControllerDef,
    aspect: f32,
) {
    let soft = [1.0, 0.72, 0.36, 0.55];
    if def.can_rotate {
        push_ellipse(
            out,
            center,
            GIZMO_RING_RADIUS,
            GIZMO_RING_RADIUS,
            aspect,
            RING_SEGMENTS,
            1.4,
            soft,
        );
    }
    if def.can_move {
        let red = [0.95, 0.38, 0.38, 0.9];
        let green = [0.45, 0.82, 0.40, 0.9];
        if def.group == ControllerGroup::Body {
            let start = r_to_px(center, GIZMO_ARROW_INNER, 0.0, aspect);
            let tip = r_to_px(center, GIZMO_ARROW_OUTER, 0.0, aspect);
            push_line(out, start, tip, 2.2, red);
            push_line(
                out,
                tip,
                r_to_px(center, GIZMO_ARROW_OUTER - 13.0, -7.0, aspect),
                2.2,
                red,
            );
            push_line(
                out,
                tip,
                r_to_px(center, GIZMO_ARROW_OUTER - 13.0, 7.0, aspect),
                2.2,
                red,
            );
        }
        // Vertical (screen up) arrow: body move, face slider, gaze pitch.
        let start = r_to_px(center, 0.0, -GIZMO_ARROW_INNER, aspect);
        let tip = r_to_px(center, 0.0, -GIZMO_ARROW_OUTER, aspect);
        push_line(out, start, tip, 2.2, green);
        push_line(
            out,
            tip,
            r_to_px(center, -7.0, -GIZMO_ARROW_OUTER + 13.0, aspect),
            2.2,
            green,
        );
        push_line(
            out,
            tip,
            r_to_px(center, 7.0, -GIZMO_ARROW_OUTER + 13.0, aspect),
            2.2,
            green,
        );
    }
}

/// Build every controller overlay instance for the current pose/camera.
/// Empty when the pose overlay is inactive.
pub(crate) fn build_controller_instances(
    bind: &RigBind,
    pose: &PoseState,
    view_projection: Mat4,
    aspect: f32,
    overlay: &PoseOverlayState,
) -> Vec<OverlayInstance> {
    let mut out: Vec<OverlayInstance> = Vec::with_capacity(320);
    if !overlay.active {
        return out;
    }
    let aspect = aspect.max(0.05);
    let layouts = layout_controllers(
        bind,
        pose,
        view_projection,
        aspect,
        overlay.group,
        &overlay.values,
    );
    for layout in &layouts {
        let selected = overlay.selected == Some(layout.id);
        let hovered = overlay.hovered == Some(layout.id);
        let base = base_color(layout.def.side);
        let color = if selected {
            SELECTED_COLOR
        } else if hovered {
            lighten(base, 0.28)
        } else {
            base
        };
        let factor = if selected {
            1.55
        } else if hovered {
            1.2
        } else {
            1.0
        };
        match layout.form {
            ControllerForm::Ring {
                center,
                rx,
                ry,
                thickness,
            } => {
                if selected {
                    let glow = [color[0], color[1], color[2], 0.22];
                    push_ellipse(
                        &mut out,
                        center,
                        rx,
                        ry,
                        aspect,
                        RING_SEGMENTS,
                        thickness * 2.6,
                        glow,
                    );
                }
                push_ellipse(
                    &mut out,
                    center,
                    rx,
                    ry,
                    aspect,
                    RING_SEGMENTS,
                    thickness * factor,
                    color,
                );
                // Centre pivot dot, like Blender's joint markers.
                push_dot(&mut out, center, (thickness * factor).max(2.2), color);
            }
            ControllerForm::Ellipse {
                center,
                rx,
                ry,
                thickness,
            } => {
                if selected {
                    let glow = [color[0], color[1], color[2], 0.22];
                    push_ellipse(
                        &mut out,
                        center,
                        rx,
                        ry,
                        aspect,
                        ELLIPSE_SEGMENTS,
                        thickness * 2.6,
                        glow,
                    );
                }
                push_ellipse(
                    &mut out,
                    center,
                    rx,
                    ry,
                    aspect,
                    ELLIPSE_SEGMENTS,
                    thickness * factor,
                    color,
                );
                push_dot(&mut out, center, thickness * factor, color);
            }
            ControllerForm::Box {
                center,
                half_w,
                half_h,
                thickness,
            } => {
                if selected {
                    let glow = [color[0], color[1], color[2], 0.22];
                    push_box(
                        &mut out,
                        center,
                        half_w + 2.5,
                        half_h + 2.5,
                        aspect,
                        thickness * 2.2,
                        glow,
                        false,
                    );
                }
                push_box(
                    &mut out,
                    center,
                    half_w,
                    half_h,
                    aspect,
                    thickness * factor,
                    color,
                    selected,
                );
            }
            ControllerForm::Arc {
                center,
                radius,
                start_deg,
                end_deg,
                thickness,
            } => {
                if selected {
                    let glow = [color[0], color[1], color[2], 0.22];
                    push_arc(
                        &mut out,
                        center,
                        radius,
                        start_deg,
                        end_deg,
                        aspect,
                        thickness * 2.4,
                        glow,
                    );
                }
                push_arc(
                    &mut out,
                    center,
                    radius,
                    start_deg,
                    end_deg,
                    aspect,
                    thickness * factor,
                    color,
                );
            }
            ControllerForm::Gaze {
                center,
                radius,
                dot_offset,
                thickness,
            } => {
                push_gaze(
                    &mut out,
                    center,
                    radius,
                    dot_offset,
                    aspect,
                    thickness * factor,
                    color,
                    selected,
                );
            }
            ControllerForm::Finger { points, thickness } => {
                if selected {
                    let glow = [color[0], color[1], color[2], 0.22];
                    for index in 1..4 {
                        push_line(
                            &mut out,
                            points[index - 1],
                            points[index],
                            thickness * 2.4,
                            glow,
                        );
                    }
                }
                for index in 1..4 {
                    push_line(
                        &mut out,
                        points[index - 1],
                        points[index],
                        thickness * factor,
                        color,
                    );
                }
                for (index, point) in points.iter().enumerate() {
                    let radius = if index == 3 {
                        thickness * 1.5 * factor
                    } else {
                        thickness * 1.15 * factor
                    };
                    push_dot(&mut out, *point, radius, color);
                }
            }
        }
    }
    if let Some(selected) = overlay.selected {
        if let Some(layout) = layouts.iter().find(|layout| layout.id == selected) {
            push_gizmo(&mut out, layout.form.center(), layout.def, aspect);
        }
    }
    out.truncate(CONTROLLER_INSTANCE_CAPACITY);
    out
}

impl GpuRenderer {
    /// Rebuild the controller overlay instance buffer when the pose, camera,
    /// aspect or overlay state changed. Called from \`render_interactive\` before
    /// the overlay pass is recorded.
    pub(crate) fn sync_controller_overlay(
        &mut self,
        pose: &PoseState,
        camera: CameraState,
        view_projection: Mat4,
    ) {
        let overlay = self.pose_overlay.clone();
        let key = ControllerOverlayKey {
            pose: pose.clone(),
            camera,
            aspect: self.aspect,
            overlay: overlay.clone(),
        };
        if self.cached_controller_overlay.as_ref() == Some(&key) {
            return;
        }
        let instances = build_controller_instances(
            &self.rig_bind,
            pose,
            view_projection,
            self.aspect,
            &overlay,
        );
        let count = instances.len().min(CONTROLLER_INSTANCE_CAPACITY);
        if count > 0 {
            self.queue.write_buffer(
                &self.controller_buffer,
                0,
                bytemuck::cast_slice(&instances[..count]),
            );
        }
        self.controller_count = count as u32;
        self.cached_controller_overlay = Some(key);
    }
}
