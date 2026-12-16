//! Pose state, joint-matrix evaluation, CPU skinning, and SHA semantic probes.
//!
//! Split into `state` (math), `body_probes` (P1) and `finger` (P2-7).
//! Public items are re-exported so existing `crate::pose::X` paths keep working.

mod body_probes;
mod finger;
mod state;

pub use body_probes::*;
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
        let indices: Vec<usize> = mesh
            .positions
            .iter()
            .enumerate()
            .filter(|(_, point)| (probe.region)(**point))
            .map(|(index, _)| index)
            .collect();
        let (passed, detail, mean_delta, mean_displacement, max_displacement) = if indices.is_empty() {
            (false, "region matched no vertices".to_string(), Vec3::ZERO, 0.0, 0.0)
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
            let (passed, detail) = match &probe.expectation {
                Expectation::DeltaAxis { axis, sign, min_magnitude } => {
                    let component = mean_delta[*axis];
                    let signed = component * *sign;
                    (
                        signed >= *min_magnitude,
                        format!(
                            "mean Δ{} {:+.4} (expect {} ≥ {:+.4})",
                            ['x', 'y', 'z'][*axis.min(&2)],
                            component,
                            if *sign > 0.0 { '+' } else { '-' },
                            min_magnitude
                        ),
                    )
                }
                Expectation::Moved { min_mean_displacement } => (
                    mean_displacement >= *min_mean_displacement,
                    format!(
                        "mean displacement {mean_displacement:.4} ≥ {min_mean_displacement:.4}"
                    ),
                ),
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
            (Some(left), Some(right)) => {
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
            _ => (false, "probe outcomes missing".to_string()),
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
            if outcome.passed { "pass" } else { "FAIL" }
        ));
    }
    report.push_str("=== note: direction/symmetry assertions only; deformation quality stays a deferred warning ===\n");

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
