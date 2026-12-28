use super::*;

fn arc_point(center: [f32; 2], radius: f32, degrees: f32, aspect: f32) -> [f32; 2] {
    let angle = degrees.to_radians();
    [
        center[0] + (radius * angle.cos()) / aspect,
        center[1] + radius * angle.sin(),
    ]
}

/// Distance from \`point\` (reference px) to an arc segment, in screen px.
fn distance_to_arc(
    center: [f32; 2],
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    point: [f32; 2],
    aspect: f32,
) -> f32 {
    let xr = (point[0] - center[0]) * aspect;
    let yr = point[1] - center[1];
    let mut angle = yr.atan2(xr).to_degrees();
    if angle < 0.0 {
        angle += 360.0;
    }
    let (start, end) = (start_deg.min(end_deg), start_deg.max(end_deg));
    if angle >= start && angle <= end {
        (xr.hypot(yr) - radius).abs()
    } else {
        let p0 = arc_point(center, radius, start, aspect);
        let p1 = arc_point(center, radius, end, aspect);
        let d0 = ((point[0] - p0[0]) * aspect).hypot(point[1] - p0[1]);
        let d1 = ((point[0] - p1[0]) * aspect).hypot(point[1] - p1[1]);
        d0.min(d1)
    }
}

fn point_segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let len_sq = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len_sq > 1e-6 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    (p[0] - closest[0]).hypot(p[1] - closest[1])
}

/// Normalised hit score for one form; \`<= 1.0\` means the point is on it
/// (smaller wins when several controllers overlap).
fn hit_score(form: &ControllerForm, point: [f32; 2], aspect: f32) -> f32 {
    let c = form.center();
    let xr = (point[0] - c[0]) * aspect;
    let yr = point[1] - c[1];
    match *form {
        ControllerForm::Ring {
            rx, ry, thickness, ..
        }
        | ControllerForm::Ellipse {
            rx, ry, thickness, ..
        } => {
            let radius = ry.max(1.0);
            let band = thickness + HIT_PAD_PX;
            let rx = rx.max(1.0);
            // Elliptical distance from the ellipse boundary: scale to a circle.
            let scaled = ((xr / rx).powi(2) + (yr / ry).powi(2)).sqrt();
            let radial = (scaled * radius - radius).abs(); // ≈ px distance to boundary
            if radial <= band {
                radial / band
            } else if scaled * radius < radius {
                // Inside the ring: grab-able disc, weaker than a direct hit.
                1.0 + (radius - scaled * radius) / radius.max(1.0) * 2.0
            } else {
                f32::INFINITY
            }
        }
        ControllerForm::Box {
            half_w,
            half_h,
            thickness,
            ..
        } => {
            let pad = thickness + HIT_PAD_PX;
            let dx = (xr.abs() - half_w).max(0.0);
            let dy = (yr.abs() - half_h).max(0.0);
            let outside = dx.hypot(dy);
            if outside <= pad {
                outside / pad
            } else {
                f32::INFINITY
            }
        }
        ControllerForm::Arc {
            radius,
            start_deg,
            end_deg,
            thickness,
            ..
        } => {
            let band = thickness + HIT_PAD_PX;
            let d = distance_to_arc(c, radius, start_deg, end_deg, point, aspect);
            if d <= band { d / band } else { f32::INFINITY }
        }
        ControllerForm::Gaze {
            radius, thickness, ..
        } => {
            let band = thickness + HIT_PAD_PX;
            let r = xr.hypot(yr);
            if r <= radius + band {
                r / (radius + band)
            } else {
                f32::INFINITY
            }
        }
        ControllerForm::Finger { points, thickness } => {
            let band = thickness + HIT_PAD_PX;
            let p = [point[0] * aspect, point[1]];
            let mut best = f32::INFINITY;
            for index in 1..4 {
                let a = [points[index - 1][0] * aspect, points[index - 1][1]];
                let b = [points[index][0] * aspect, points[index][1]];
                best = best.min(point_segment_distance(p, a, b));
            }
            if best <= band {
                best / band
            } else {
                f32::INFINITY
            }
        }
    }
}

/// Topmost controller under a reference-pixel point, if any.
pub fn hit_test_controllers(
    layouts: &[ControllerLayout],
    point: [f32; 2],
    aspect: f32,
) -> Option<&'static str> {
    let aspect = aspect.max(0.05);
    let mut best: Option<(&'static str, f32)> = None;
    for layout in layouts {
        let score = hit_score(&layout.form, point, aspect);
        if !score.is_finite() || score > 3.0 {
            continue;
        }
        if best.map_or(true, |(_, current)| score < current) {
            best = Some((layout.id, score));
        }
    }
    best.map(|(id, _)| id)
}

/// Gizmo part under a reference-pixel point for the selected controller.
pub fn hit_test_gizmo(
    layouts: &[ControllerLayout],
    selected: &str,
    point: [f32; 2],
    aspect: f32,
) -> Option<GizmoHit> {
    let layout = layouts.iter().find(|layout| layout.id == selected)?;
    let def = layout.def;
    let c = layout.form.center();
    let xr = (point[0] - c[0]) * aspect.max(0.05);
    let yr = point[1] - c[1];
    let r = xr.hypot(yr);
    if def.can_rotate && (r - GIZMO_RING_RADIUS).abs() <= GIZMO_HIT_PAD {
        return Some(GizmoHit::Rotate);
    }
    if def.can_move {
        if def.group == ControllerGroup::Body
            && yr.abs() <= GIZMO_HIT_PAD
            && xr >= GIZMO_ARROW_INNER - GIZMO_HIT_PAD
            && xr <= GIZMO_ARROW_OUTER + GIZMO_HIT_PAD
        {
            return Some(GizmoHit::MoveRight);
        }
        if xr.abs() <= GIZMO_HIT_PAD
            && yr <= -(GIZMO_ARROW_INNER - GIZMO_HIT_PAD)
            && yr >= -(GIZMO_ARROW_OUTER + GIZMO_HIT_PAD)
        {
            return Some(GizmoHit::MoveUp);
        }
    }
    None
}
