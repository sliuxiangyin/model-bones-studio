//! Blender reference-rig comparison and report formatting.

use std::path::Path;

use glam::Vec3;

use crate::config::BoneName;
use crate::landmarks::LandmarkCandidate;

use super::checks::StructureReport;
use super::types::{DraftSkeleton, RigStatus};

#[derive(serde::Deserialize)]
struct ReferenceRig {
    bones: Vec<ReferenceBone>,
}

#[derive(serde::Deserialize)]
struct ReferenceBone {
    name: String,
    #[serde(default)]
    parent: Option<String>,
    use_deform: bool,
    head: [f32; 3],
    tail: [f32; 3],
    #[serde(default)]
    local_axes: Option<[[f32; 3]; 3]>,
}

pub struct BoneDeviation {
    pub name: String,
    pub head_distance: f32,
    pub tail_distance: f32,
    pub axis_deviation_deg: Option<f32>,
    pub deform_match: bool,
    pub parent_match: bool,
}

pub struct ComparisonReport {
    pub matched: usize,
    pub reference_count: usize,
    pub missing_in_skeleton: Vec<String>,
    pub per_bone: Vec<BoneDeviation>,
}

impl ComparisonReport {
    fn extremes(
        &self,
        value: impl Fn(&BoneDeviation) -> Option<f32>,
    ) -> (f32, f32, String) {
        let mut sum = 0.0_f32;
        let mut count = 0_usize;
        let mut max = 0.0_f32;
        let mut max_name = String::new();
        for bone in &self.per_bone {
            if let Some(metric) = value(bone) {
                sum += metric;
                count += 1;
                if metric > max {
                    max = metric;
                    max_name = bone.name.clone();
                }
            }
        }
        if count == 0 {
            return (0.0, 0.0, String::new());
        }
        (sum / count as f32, max, max_name)
    }

    pub fn head_extremes(&self) -> (f32, f32, String) {
        self.extremes(|bone| Some(bone.head_distance))
    }

    pub fn tail_extremes(&self) -> (f32, f32, String) {
        self.extremes(|bone| Some(bone.tail_distance))
    }

    pub fn axis_extremes(&self) -> (f32, f32, String) {
        self.extremes(|bone| bone.axis_deviation_deg)
    }

    pub fn structure_mismatches(&self) -> Vec<String> {
        self.per_bone
            .iter()
            .filter(|bone| !bone.deform_match || !bone.parent_match)
            .map(|bone| {
                format!(
                    "{}: deform {} parent {}",
                    bone.name, bone.deform_match, bone.parent_match
                )
            })
            .collect()
    }
}

/// Compare the draft rig with the Blender SHA Skeleton 1.0 reference dump.
/// Position and axis deviations are expected — the draft consumes the
/// landmark candidates, not the hand-estimated reference joints — and are
/// recorded here so the gap stays visible instead of being silently buried.
pub fn compare_with_reference(skeleton: &DraftSkeleton, path: &Path) -> Result<ComparisonReport, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read reference rig {}: {error}", path.display()))?;
    let rig: ReferenceRig = serde_json::from_str(&text)
        .map_err(|error| format!("invalid reference rig JSON: {error}"))?;
    let mut missing_in_skeleton = rig
        .bones
        .iter()
        .filter(|bone| skeleton.bone(&bone.name).is_none())
        .map(|bone| bone.name.clone())
        .collect::<Vec<_>>();
    missing_in_skeleton.sort();
    let mut per_bone = Vec::with_capacity(rig.bones.len());
    for reference in &rig.bones {
        let Some(bone) = skeleton.bone(&reference.name) else { continue };
        let reference_head = Vec3::from_array(reference.head);
        let reference_tail = Vec3::from_array(reference.tail);
        let axis_deviation_deg = reference.local_axes.map(|axes| {
            let reference_axes = [
                Vec3::from_array(axes[0]),
                Vec3::from_array(axes[1]),
                Vec3::from_array(axes[2]),
            ];
            let draft_axes = [bone.axes.col(0), bone.axes.col(1), bone.axes.col(2)];
            (0..3)
                .map(|index| {
                    let dot = reference_axes[index]
                        .dot(draft_axes[index])
                        .clamp(-1.0, 1.0);
                    dot.acos().to_degrees()
                })
                .fold(0.0_f32, f32::max)
        });
        per_bone.push(BoneDeviation {
            name: reference.name.clone(),
            head_distance: (bone.head - reference_head).length(),
            tail_distance: (bone.tail - reference_tail).length(),
            axis_deviation_deg,
            deform_match: bone.deform == reference.use_deform,
            parent_match: bone.parent.as_deref() == reference.parent.as_deref(),
        });
    }
    Ok(ComparisonReport {
        matched: per_bone.len(),
        reference_count: rig.bones.len(),
        missing_in_skeleton,
        per_bone,
    })
}

/// Multi-line panel summary (short lines for the inspector column).
pub fn format_summary(structure: &StructureReport, comparison: Option<&ComparisonReport>) -> Vec<String> {
    let mut lines = vec![
        "RIG · SHA Skeleton 1.2".to_string(),
        "status: draft (confirm gate deferred)".to_string(),
        format!(
            "structure: {}/{} checks pass",
            structure.passed_count(),
            structure.checks.len()
        ),
        format!(
            "{} bones · {} deform · {} control",
            BoneName::ALL.len(),
            BoneName::DEFORM.len(),
            BoneName::CONTROL.len()
        ),
    ];
    match comparison {
        Some(report) if report.matched > 0 => {
            let (head_mean, head_max, head_bone) = report.head_extremes();
            let (tail_mean, tail_max, tail_bone) = report.tail_extremes();
            let (axis_mean, axis_max, axis_bone) = report.axis_extremes();
            lines.push(format!(
                "vs Blender ref: {}/{} bones",
                report.matched, report.reference_count
            ));
            lines.push(format!("head dev mean {head_mean:.2} max {head_max:.2} ({head_bone})"));
            lines.push(format!("tail dev mean {tail_mean:.2} max {tail_max:.2} ({tail_bone})"));
            lines.push(format!("axis dev mean {axis_mean:.1}° max {axis_max:.1}° ({axis_bone})"));
        }
        _ => lines.push("Blender ref comparison unavailable".to_string()),
    }
    lines
}

/// Full console report with the per-bone deviation table.
pub fn format_full_report(
    skeleton: &DraftSkeleton,
    structure: &StructureReport,
    comparison: Option<&ComparisonReport>,
    landmarks: &[LandmarkCandidate],
) -> String {
    let status = match skeleton.status {
        RigStatus::Draft => "draft",
        RigStatus::Confirmed => "confirmed",
    };
    let mut out = String::new();
    out.push_str(&format!(
        "=== SHA Skeleton 1.2 rig ({status}), character height {:.3} ===\n",
        skeleton.character_height
    ));
    for check in &structure.checks {
        out.push_str(&format!(
            "[{}] {} — {}\n",
            if check.passed { "pass" } else { "FAIL" },
            check.label,
            check.detail
        ));
        for error in &check.errors {
            out.push_str(&format!("        {error}\n"));
        }
    }
    out.push_str("--- landmark candidates (SHA character space, unconfirmed) ---\n");
    out.push_str("       id               x        y        z    conf\n");
    for landmark in landmarks {
        out.push_str(&format!(
            "       {:<12} {:>8.3} {:>8.3} {:>8.3} {:>6.2}\n",
            landmark.id,
            landmark.position.x,
            landmark.position.y,
            landmark.position.z,
            landmark.confidence
        ));
    }
    match comparison {
        Some(report) => {
            out.push_str(&format!(
                "[ref ] Blender v1 comparison — {}/{} bones matched\n",
                report.matched, report.reference_count
            ));
            for mismatch in report.structure_mismatches() {
                out.push_str(&format!("        structure mismatch: {mismatch}\n"));
            }
            if !report.missing_in_skeleton.is_empty() {
                out.push_str(&format!(
                    "        missing in draft: {}\n",
                    report.missing_in_skeleton.join(", ")
                ));
            }
            out.push_str("       bone              head     tail     axis    deform  parent\n");
            for bone in &report.per_bone {
                let axis = match bone.axis_deviation_deg {
                    Some(degrees) => format!("{degrees:>6.1}°"),
                    None => "   n/a".to_string(),
                };
                out.push_str(&format!(
                    "       {:<16} {:>7.3} {:>7.3} {}  {:>6}   {:>6}\n",
                    bone.name,
                    bone.head_distance,
                    bone.tail_distance,
                    axis,
                    if bone.deform_match { "ok" } else { "DIFF" },
                    if bone.parent_match { "ok" } else { "DIFF" }
                ));
            }
            let (head_mean, head_max, head_bone) = report.head_extremes();
            let (tail_mean, tail_max, tail_bone) = report.tail_extremes();
            let (axis_mean, axis_max, axis_bone) = report.axis_extremes();
            out.push_str(&format!(
                "       totals: head mean {head_mean:.3} max {head_max:.3} ({head_bone}); tail mean {tail_mean:.3} max {tail_max:.3} ({tail_bone}); axis mean {axis_mean:.1}° max {axis_max:.1}° ({axis_bone})\n"
            ));
        }
        None => out.push_str("[ref ] Blender v1 comparison unavailable\n"),
    }
    out.push_str("=== note: draft rig from unconfirmed landmark candidates; not a validated bind ===\n");
    out
}
