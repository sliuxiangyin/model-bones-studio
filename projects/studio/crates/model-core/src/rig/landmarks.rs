//! Low-confidence SHA V1 T-pose landmark proposals for the first real-model pass.
//!
//! The inputs and outputs use the Studio's character-local, Z-up coordinate frame.
//! This is a bootstrap proposal generator: normalized T-pose proportions place the
//! joints, while body-mesh slices estimate the depth. Every result still needs review.

use glam::Vec3;

#[derive(Clone, Debug)]
pub struct LandmarkCandidate {
    pub id: &'static str,
    /// Current position (auto proposal, or a manually adjusted value restored
    /// from the body-landmarks sidecar).
    pub position: Vec3,
    /// Untouched auto-annotation baseline used by "restore auto value".
    pub auto_position: Vec3,
    /// True once a user edited this marker and saved it back.
    pub edited: bool,
    pub confidence: f32,
    pub confirmed: bool,
}

pub fn propose_t_pose_landmarks(body_points: &[Vec3]) -> Vec<LandmarkCandidate> {
    if body_points.is_empty() {
        return Vec::new();
    }

    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut depths = Vec::with_capacity(body_points.len());
    for point in body_points {
        min = min.min(*point);
        max = max.max(*point);
        depths.push(point.y);
    }
    depths.sort_by(f32::total_cmp);

    let height = (max.z - min.z).max(1e-5);
    let width = (max.x - min.x).max(1e-5);
    let center_x = (min.x + max.x) * 0.5;
    let center_y = median(&depths);
    let front_y = min.y + (max.y - min.y) * 0.32;

    let mut result = Vec::with_capacity(26);

    // root is a ground control point between the feet, not a surface
    // landmark: it must not be depth-sampled from a foot slice (which would
    // drag it toward the toes). It sits on the body median depth plane at
    // ground height and is verified separately per the annotation flow doc.
    let root = Vec3::new(center_x, center_y, min.z + height * 0.015);
    result.push(LandmarkCandidate {
        id: "root",
        position: root,
        auto_position: root,
        edited: false,
        confidence: 0.45,
        confirmed: false,
    });

    let mut add = |id: &'static str, x: f32, height_ratio: f32, front: bool| {
        let z = min.z + height * height_ratio;
        let (y, support) = if front {
            (front_y, 0)
        } else {
            sample_depth(body_points, x, z, width, height, center_y)
        };
        let confidence = match support {
            0..=3 => 0.25,
            4..=19 => 0.35,
            _ => 0.45,
        };
        let position = Vec3::new(x, y, z);
        result.push(LandmarkCandidate {
            id,
            position,
            auto_position: position,
            edited: false,
            confidence,
            confirmed: false,
        });
    };

    // Centerline points use local cross-section medians. Heights are normalized
    // T-pose starting estimates, not fixed absolute measurements.
    for (id, ratio) in [
        ("pelvis", 0.55),
        ("spine_01", 0.62),
        ("spine_02", 0.70),
        ("chest", 0.78),
        ("neck", 0.83),
        ("head", 0.86),
    ] {
        add(id, center_x, ratio, false);
    }

    // The first model is close to a T-pose. Ratios provide initial lateral
    // anchors; the user is expected to correct individual points in Studio.
    for (side, sign) in [("l", 1.0_f32), ("r", -1.0_f32)] {
        for (id, lateral, height_ratio) in [
            ("shoulder", 0.10, 0.805),
            ("elbow", 0.25, 0.798),
            ("wrist", 0.40, 0.79),
            ("hand_tip", 0.50, 0.79),
            ("hip", 0.056, 0.55),
            ("knee", 0.076, 0.33),
            ("ankle", 0.10, 0.13),
            ("toe", 0.10, 0.045),
        ] {
            let full_id = match (id, side) {
                ("shoulder", "l") => "shoulder_l",
                ("shoulder", _) => "shoulder_r",
                ("elbow", "l") => "elbow_l",
                ("elbow", _) => "elbow_r",
                ("wrist", "l") => "wrist_l",
                ("wrist", _) => "wrist_r",
                ("hand_tip", "l") => "hand_tip_l",
                ("hand_tip", _) => "hand_tip_r",
                ("hip", "l") => "hip_l",
                ("hip", _) => "hip_r",
                ("knee", "l") => "knee_l",
                ("knee", _) => "knee_r",
                ("ankle", "l") => "ankle_l",
                ("ankle", _) => "ankle_r",
                ("toe", "l") => "toe_l",
                _ => "toe_r",
            };
            let x = center_x + sign * width * lateral;
            add(full_id, x, height_ratio, id == "toe");
        }
    }

    // Face anchors are deliberately low-confidence. They help the user identify
    // the region but do not imply that facial expression controls are supported.
    add("jaw", center_x, 0.85, true);
    for (id, sign) in [("eye_l", 1.0_f32), ("eye_r", -1.0_f32)] {
        add(id, center_x + sign * width * 0.036, 0.917, true);
    }

    result
}

fn sample_depth(points: &[Vec3], x: f32, z: f32, width: f32, height: f32, fallback_y: f32) -> (f32, usize) {
    let mut half_x = width * 0.012;
    let mut half_z = height * 0.012;
    for _ in 0..4 {
        let mut values = points
            .iter()
            .filter(|point| (point.x - x).abs() <= half_x && (point.z - z).abs() <= half_z)
            .map(|point| point.y)
            .collect::<Vec<_>>();
        if values.len() >= 4 {
            values.sort_by(f32::total_cmp);
            // A vertical slice through the body hits the front and back
            // surface clusters in unequal proportions, so the median jumps
            // onto whichever cluster dominates. The joint center is the
            // middle of the slice extent instead: trim one extreme at each
            // end when there is enough support, then take the midrange.
            let trim = if values.len() >= 8 { 1 } else { 0 };
            let low = values[trim];
            let high = values[values.len() - 1 - trim];
            return ((low + high) * 0.5, values.len());
        }
        half_x *= 1.8;
        half_z *= 1.8;
    }
    (fallback_y, 0)
}

fn median(sorted_values: &[f32]) -> f32 {
    let middle = sorted_values.len() / 2;
    if sorted_values.len() % 2 == 0 {
        (sorted_values[middle - 1] + sorted_values[middle]) * 0.5
    } else {
        sorted_values[middle]
    }
}
