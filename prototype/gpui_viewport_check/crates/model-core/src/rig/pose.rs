//! Pose state, joint-matrix evaluation, CPU skinning, and SHA semantic probes.
//!
//! Split into `state` (math), `body_probes` (P1) and `finger` (P2-7).
//! Public items are re-exported so existing `crate::pose::X` paths keep working.

mod body_probes;
mod controllers;
mod finger;
mod state;

pub use body_probes::*;
pub use controllers::*;
pub use finger::{debug_stretch, finger_pose, FingerPoseKind};
pub use state::*;

use glam::Vec3;

use crate::skinning::{BodyMesh, SkinWeights};

/// Run all probes against the draft rig and weights on the CPU.
/// Returns (outcomes, structure report, full text report).
pub fn run_probes(
    bind: &RigBind,
    mesh: &BodyMesh,
    weights: &SkinWeights,
) -> (Vec<ProbeOutcome>, crate::skeleton::StructureReport, String) {
    let palette_to_bone = palette_to_bone_indices(bind, weights);
    let mut outcomes = Vec::new();
    let mut checks = Vec::new();
    for probe in probes() {
        let Some(bone_index) = bind.bone_index(probe.bone) else {
            checks.push(crate::skeleton::StructureCheck {
                label: probe.name,
                passed: false,
                detail: format!("bone {} missing from rig", probe.bone),
                errors: Vec::new(),
            });
            continue;
        };
        let mut pose = PoseState::rest(bind.bone_count());
        pose.set_axis_rotation(bone_index, probe.axis, probe.degrees);
        let joints = compute_joint_matrices(bind, &pose);
        let skinned = cpu_skin(mesh, weights, &joints, &palette_to_bone);

        // Region is selected on bind positions, displacement measured posed − bind,
        // matching the Blender probe script.
        let region=ProbeRegion::new(probe.region, bind);
        let indices: Vec<usize> = mesh
            .positions
            .iter()
            .enumerate()
            .filter(|(_, point)| region.contains(**point))
            .map(|(index, _)| index)
            .collect();
        let (passed, detail, mean_delta, mean_displacement, max_displacement) = if indices.is_empty() {
            (false, "unavailable: region matched no vertices".to_string(), Vec3::ZERO, 0.0, 0.0)
        } else {
            let deltas: Vec<Vec3> = indices
                .iter()
                .map(|&index| skinned[index] - mesh.positions[index])
                .collect();
            let mean_delta =
                deltas.iter().sum::<Vec3>() * (1.0 / deltas.len() as f32);
            let mean_displacement =
                deltas.iter().map(|delta| delta.length()).sum::<f32>() / deltas.len() as f32;
            let max_displacement = deltas
                .iter()
                .map(|delta| delta.length())
                .fold(0.0_f32, f32::max);
            let scale = body_probes::probe_height(bind) / 6.0;
            let (passed, detail) = match &probe.expectation {
                Expectation::DeltaAxis { axis, sign, min_magnitude } => {
                    let threshold = *min_magnitude * scale;
                    let component = mean_delta[*axis];
                    let signed = component * *sign;
                    (
                        signed >= threshold,
                        format!(
                            "mean Δ{} {:+.4} (expect {} ≥ {:+.4}; scale {:.3})",
                            ['x', 'y', 'z'][*axis.min(&2)], component,
                            if *sign > 0.0 { '+' } else { '-' }, threshold, scale
                        ),
                    )
                }
                Expectation::Moved { min_mean_displacement } => {
                    let threshold = *min_mean_displacement * scale;
                    (
                        mean_displacement >= threshold,
                        format!("mean displacement {mean_displacement:.4} ≥ {threshold:.4} (scale {scale:.3})"),
                    )
                }
            };
            (passed, detail, mean_delta, mean_displacement, max_displacement)
        };
        checks.push(crate::skeleton::StructureCheck {
            label: probe.name,
            passed,
            detail: format!(
                "{} verts; {detail}",
                indices.len()
            ),
            errors: Vec::new(),
        });
        outcomes.push(ProbeOutcome {
            name: probe.name.to_string(),
            bone: probe.bone.to_string(),
            vertices: indices.len(),
            mean_displacement,
            max_displacement,
            mean_delta,
            passed,
        });
    }

    // Left/right mirror symmetry checks for the paired probes.
    let mirror_pairs = [
        ("mirror: arm raise Z", "left_arm_raise", "right_arm_raise", 2usize),
        ("mirror: elbow flex Y", "left_elbow_flex", "right_elbow_flex", 1),
        ("mirror: knee flex Y", "left_knee_flex", "right_knee_flex", 1),
    ];
    for (label, left_name, right_name, axis) in mirror_pairs {
        let left = outcomes.iter().find(|outcome| outcome.name == left_name);
        let right = outcomes.iter().find(|outcome| outcome.name == right_name);
        let (passed, detail) = match (left, right) {
            (Some(left), Some(right)) if left.vertices > 0 && right.vertices > 0 => {
                let left_magnitude = left.mean_delta[axis].abs();
                let right_magnitude = right.mean_delta[axis].abs();
                let relative = (left_magnitude - right_magnitude).abs()
                    / left_magnitude.max(right_magnitude).max(1e-6);
                (
                    relative < 0.25,
                    format!(
                        "|L| {left_magnitude:.4} vs |R| {right_magnitude:.4}, rel diff {relative:.3} < 0.25"
                    ),
                )
            }
            _ => (false, "unavailable: missing or empty probe region".to_string()),
        };
        checks.push(crate::skeleton::StructureCheck {
            label: label,
            passed,
            detail,
            errors: Vec::new(),
        });
    }

    let mut report = String::new();
    report.push_str("=== P1-3/P1-4 pose probes (CPU LBS, SHA space) ===\n");
    report.push_str("probe                bone            verts   mean      max     Δx       Δy       Δz      result\n");
    for outcome in &outcomes {
        report.push_str(&format!(
            "{:<20} {:<14} {:>6} {:>8.4} {:>8.4} {:>8.4} {:>8.4} {:>8.4}  {}\n",
            outcome.name,
            outcome.bone,
            outcome.vertices,
            outcome.mean_displacement,
            outcome.max_displacement,
            outcome.mean_delta.x,
            outcome.mean_delta.y,
            outcome.mean_delta.z,
            if outcome.vertices==0 { "N/A" } else if outcome.passed { "pass" } else { "FAIL" }
        ));
    }
    // Compare with skinned rest to exclude inverse-bind roundoff from drift.
    use crate::config::BoneName;
    let rest = PoseState::rest(bind.bone_count());
    let neutral = cpu_skin(mesh, weights, &compute_joint_matrices(bind, &rest), &palette_to_bone);
    for (label, bone, side, angle) in [
        ("left hip isolation", BoneName::ThighL, 1.0, -90.0),
        ("right hip isolation", BoneName::ThighR, -1.0, -90.0),
        ("left knee isolation", BoneName::ShinL, 1.0, 28.0),
        ("right knee isolation", BoneName::ShinR, -1.0, 28.0),
    ] {
        let mut count = 0;
        let mut drift = 0.0_f32;
        let mut motion = 0.0_f32;
        if let (Some(i), Some(l), Some(r)) = (bind.bone_index(bone.as_str()),
            bind.bone_index(BoneName::ThighL.as_str()), bind.bone_index(BoneName::ThighR.as_str())) {
            let center = (bind.bone_head(l) + bind.bone_head(r)) * 0.5;
            let len = bind.bone_head(l).distance(bind.bone_tail(l));
            let mut pose = rest.clone();
            pose.set_axis_rotation(i, 0, angle);
            let posed = cpu_skin(mesh, weights, &compute_joint_matrices(bind, &pose), &palette_to_bone);
            for (v, p) in mesh.positions.iter().enumerate() {
                if p.z > center.z + 0.1 * len { continue; }
                let dx = side * (p.x - center.x);
                let delta = posed[v].distance(neutral[v]);
                if dx < -0.065 * len {
                    count += 1;
                    drift = drift.max(delta);
                } else if dx > 0.065 * len {
                    motion = motion.max(delta);
                }
            }
        }
        let passed = count > 0 && drift < 1e-5 && motion > 1e-3;
        let detail = format!("{count} opposite verts, max drift {drift:.8}, active max {motion:.5}");
        report.push_str(&format!("{label}: {detail} {}\n", if passed { "pass" } else { "FAIL" }));
        checks.push(crate::skeleton::StructureCheck { label, passed, detail, errors: Vec::new() });
    }

    // P2-7 手指探针：握拳 / 点指 / 对掌 + 掌心刚性。
    let (finger_checks, finger_lines) = finger::run_finger_probes(bind, mesh, weights);
    checks.extend(finger_checks);
    for line in &finger_lines {
        report.push_str(line);
        report.push('\n');
    }

    let structure = crate::skeleton::StructureReport { checks };
    (outcomes, structure, report)
}
