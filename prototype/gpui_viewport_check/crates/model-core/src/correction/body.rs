use super::{Fit, Mesh};
use crate::annotation::{
    AnnotationPoint as Point, AnnotationSet, FINGER_CHAINS, body_connections, is_finger_marker,
};
use glam::Vec3;

fn intersections(mesh: &Mesh, p: Vec3, d: Vec3, limit: f32) -> Vec<(f32, f32)> {
    let mut hits = Vec::new();
    mesh.line(p, d, limit, |s, n| hits.push((s, n)));
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    hits.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-5 && a.1.signum() == b.1.signum());
    hits
}

// Only pair the two walls surrounding this point. A second close wall on
// either side may be clothing, a neighbouring finger or an open shell.
fn chord(mesh: &Mesh, p: Vec3, d: Vec3, limit: f32) -> Option<(f32, f32)> {
    let hits = intersections(mesh, p, d, limit);
    let mut result = None;
    for (i, pair) in hits.windows(2).enumerate() {
        let [(a, na), (b, nb)] = [pair[0], pair[1]];
        let width = b - a;
        if !(limit * 0.08..=limit).contains(&width) || a > width * 0.1 || b < -width * 0.1 {
            continue;
        }
        if na >= -0.12 || nb <= 0.12 || result.is_some() {
            return None;
        }
        if (i > 0 && hits[i - 1].1 < 0.) || hits.get(i + 2).is_some_and(|h| h.1 > 0.) {
            return None;
        }
        result = Some(((a + b) * 0.5, width));
    }
    result
}

fn section(mesh: &Mesh, p: Vec3, d: Vec3, axis: Vec3, limit: f32, torso: bool) -> Option<f32> {
    let mut offsets = Vec::new();
    let (center, width) = chord(mesh, p, d, limit)?;
    let span = if torso { 2 } else { 0 };
    for x in -span..=span {
        for z in -1..=1 {
            let q = p
                + Vec3::X * (x as f32 * limit * (0.029 / 0.46))
                + axis * (z as f32 * limit * 0.048);
            if x == 0 && z == 0 {
                offsets.push(center);
            } else if let Some((mid, _)) = chord(mesh, q, d, limit) {
                offsets.push(mid);
            }
        }
    }
    if offsets.len() < if torso { 6 } else { 2 } {
        return None;
    }
    offsets.sort_by(f32::total_cmp);
    // SHA faces -Y. Bias the trunk toward the posterior quartile of
    // section centres so local anterior bulges don't pull the spine forward.
    let index = if torso {
        offsets.len() * 3 / 4
    } else {
        offsets.len() / 2
    };
    let mid = offsets[index];
    ((mid - center).abs() < (limit * 0.14).min(width * 0.35)).then_some(mid)
}

fn position(points: &[Point], name: &str) -> Option<Vec3> {
    points
        .iter()
        .find(|q| {
            q.set == AnnotationSet::Body && q.valid && q.name == name && q.position.is_finite()
        })
        .map(|q| q.position)
}

fn local_axis(point: &Point, points: &[Point], finger: bool) -> Option<Vec3> {
    let id = point.name.as_str();
    let lookup = |name: &str| position(points, name);
    let (prev, next) = if finger {
        let chain = FINGER_CHAINS
            .iter()
            .find(|chain| chain[1..].contains(&id))?;
        let i = chain.iter().position(|&name| name == id)?;
        (
            lookup(chain[i - 1]),
            chain.get(i + 1).and_then(|name| lookup(name)),
        )
    } else {
        let prev = body_connections()
            .iter()
            .find(|&&(a, b)| b == id && a != "pelvis" && a != "neck")
            .and_then(|&(a, _)| lookup(a));
        let next = body_connections()
            .iter()
            .find(|&&(a, b)| a == id && !b.starts_with("toe_"))
            .and_then(|&(_, b)| lookup(b));
        (prev, next)
    };
    (next.unwrap_or(point.position) - prev.unwrap_or(point.position)).try_normalize()
}

fn limb(mesh: &Mesh, p: Vec3, axis: Vec3, limit: f32) -> Option<Vec3> {
    let depth = (Vec3::Y - axis * axis.y).try_normalize().unwrap_or(Vec3::Z);
    let lateral = axis.cross(depth).try_normalize()?;
    let mut q = p;
    for _ in 0..5 {
        let before = q;
        for d in [depth, lateral] {
            q += d * section(mesh, q, d, axis, limit, false)?;
        }
        if q.distance(p) > limit * 0.5 {
            return None;
        }
        if q.distance(before) < limit * 0.002 {
            return Some(q);
        }
    }
    None
}

// An exterior MCP may be recovered only when the next joint independently
// predicts the central half of one unambiguous skin layer on all three rays.
fn exterior_mcp(
    mesh: &Mesh,
    p: Vec3,
    next: Vec3,
    depth: Vec3,
    axis: Vec3,
    limit: f32,
) -> Option<f32> {
    let predicted = (next - p).dot(depth);
    let mut centers = [0.; 3];
    for (mid, step) in centers.iter_mut().zip([-1., 0., 1.]) {
        let origin = p + axis * (step * limit * 0.048);
        let hits = intersections(mesh, origin, depth, limit);
        let &[(a, na), (b, nb)] = hits.as_slice() else {
            return None;
        };
        let width = b - a;
        *mid = (a + b) * 0.5;
        if na >= -0.12
            || nb <= 0.12
            || !(limit * 0.08..=limit).contains(&width)
            || a * b <= 0.
            || mid.abs() >= width
            || (*mid - predicted).abs() >= width * 0.25
        {
            return None;
        }
    }
    centers.sort_by(f32::total_cmp);
    Some(centers[1])
}

// MCPs share a palm, not four separate cylinders. Keep both in-plane
// coordinates and measure only the thickness of the local skin envelope.
fn finger_root(mesh: &Mesh, point: &Point, points: &[Point], limit: f32) -> Option<Vec3> {
    let hand = FINGER_CHAINS
        .chunks_exact(5)
        .find(|h| h.iter().any(|c| c[1] == point.name))?;
    let i = hand.iter().position(|c| c[1] == point.name)?;
    let p = point.position;
    let wrist = position(points, hand[0][0])?;
    let root = |j: usize| {
        if i == j {
            Some(p)
        } else {
            position(points, hand[j][1])
        }
    };
    let row = [root(1)?, root(2)?, root(3)?, root(4)?];
    let across = (row[3] - row[0]).try_normalize()?;
    let forward = (row.iter().sum::<Vec3>() * 0.25 - wrist).try_normalize()?;
    if forward.cross(across).length() < 0.5 {
        return None;
    }
    let normal = forward.cross(across).try_normalize()?;
    let along = across.cross(normal);
    let next = position(points, hand[i][2])?;
    let outgoing = (next - p).try_normalize()?;
    let mut clearance = p.distance(next);
    for pair in row.windows(2) {
        let gap = (pair[1] - pair[0]).dot(across);
        if gap < limit * 0.08 {
            return None;
        }
        if pair.contains(&p) {
            clearance = clearance.min(gap);
        }
    }
    let (depth, axis) = if i == 0 {
        // The thenar eminence branches off the palm. Use a section normal
        // perpendicular to the thumb itself, not the wrist-to-index line.
        if (p - row[0]).dot(along) >= 0. || (p - wrist).dot(across) >= 0. {
            return None;
        }
        clearance = clearance.min(p.distance(row[0]));
        (
            (normal - outgoing * normal.dot(outgoing)).try_normalize()?,
            outgoing,
        )
    } else {
        if (p - wrist).dot(along) <= 0. || outgoing.dot(along) <= 0. {
            return None;
        }
        (normal, along)
    };
    if let Some(mid) = section(mesh, p, depth, axis, limit, false) {
        return (mid.abs() < clearance * 0.5).then_some(p + depth * mid);
    }
    if i == 0 {
        return None;
    }
    let mid = exterior_mcp(mesh, p, next, depth, axis, limit)?;
    (mid.abs() < clearance.min(limit * 0.5)).then_some(p + depth * mid)
}

pub(super) fn fit(mesh: &Mesh, point: &Point, points: &[Point], scale: f32) -> Fit {
    let id = point.name.as_str();
    let p = point.position;
    let torso = matches!(id, "pelvis" | "spine_01" | "spine_02" | "chest");
    let candidate = if torso || matches!(id, "neck" | "head") {
        let limit = scale * if torso { 0.46 } else { 0.32 };
        section(mesh, p, Vec3::Y, Vec3::Z, limit, torso).map(|dy| p + Vec3::Y * dy)
    } else if id.starts_with("shoulder_") || id.starts_with("hip_") {
        // The transverse chord at the limb root can span the entire torso.
        // Keep the detected joint separation; only fit sagittal depth here.
        section(mesh, p, Vec3::Y, Vec3::Z, 0.38 * scale, false).map(|dy| p + Vec3::Y * dy)
    } else if FINGER_CHAINS.iter().any(|c| c[1] == id) {
        finger_root(mesh, point, points, scale * 0.04)
    } else {
        let finger = is_finger_marker(id);
        if !finger && (id == "root" || !body_connections().iter().any(|&(_, b)| b == id)) {
            return Fit::Skip;
        }
        let limit = match id.rsplit_once('_').map_or(id, |(base, _)| base) {
            _ if finger => 0.04,
            "wrist" | "hand_tip" => 0.145,
            "elbow" | "ankle" | "toe" => 0.19,
            _ => 0.32,
        };
        let Some(axis) = local_axis(point, points, finger) else {
            return Fit::Uncertain("缺少可靠的相邻关节轴");
        };
        limb(mesh, p, axis, limit * scale)
    };
    candidate.map_or(Fit::Uncertain("截面缺失、多层或厚度异常"), Fit::Candidate)
}
