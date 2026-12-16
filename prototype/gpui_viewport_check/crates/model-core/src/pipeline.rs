//! Headless pipeline: draft rig and weights from a GLB, all structure / weight /
//! pose checks, and the report artifacts they persist. No GPU or window needed.

use std::path::Path;

use crate::face::{
    LidClipAudit, audit_lid_band, check_pending, format_lid_clip_audits, format_pending,
};
use crate::landmarks::LandmarkCandidate;
use crate::loader::load_glb;
use crate::pose::{RigBind, run_probes};
use crate::report::{ArtifactReportSink, ReportSink};
use crate::skeleton::{
    DraftSkeleton, check_structure, compare_with_reference, format_full_report, format_summary,
};
use crate::skinning::{BodyMesh, SkinWeights, check_weights, format_weights_report, weights_summary};

// --- Draft rig / skin evaluation ----------------------------------------------

/// Run the SHA structure checks and the Blender reference comparison once.
/// Returns (panel summary lines, full report, structure passed).
pub fn evaluate_draft_rig(
    skeleton: &DraftSkeleton,
    landmarks: &[LandmarkCandidate],
    reference_path: &Path,
) -> (Vec<String>, String, bool) {
    let structure = check_structure(skeleton, landmarks);
    let comparison = compare_with_reference(skeleton, reference_path).ok();
    let summary = format_summary(&structure, comparison.as_ref());
    let full = format_full_report(skeleton, &structure, comparison.as_ref(), landmarks);
    (summary, full, structure.passed())
}

pub fn evaluate_skinning(
    weights: &SkinWeights,
    body_mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
) -> (Vec<String>, String, bool) {
    let report = check_weights(weights, body_mesh, skeleton);
    let summary = weights_summary(weights, &report);
    let full = format_weights_report(weights, &report);
    (summary, full, report.passed())
}

/// Persist one report and echo where it landed. A write failure is reported
/// instead of being silently dropped.
pub fn emit_report(sink: &dyn ReportSink, report: &str, filename: &str) {
    match sink.write(report, filename) {
        Ok(path) => println!("report artifact: {}", path.display()),
        Err(error) => eprintln!("failed to write {filename}: {error}"),
    }
}

/// P2-7 手指骨骼段落：写进 rig 报告，说明 60 骨里那 30 根指骨从哪来。
///
/// 拿不到手部 sidecar 时这里必须明说"没有指骨"，不能只靠 60→30 的骨数差异
/// 让人自己发现。
pub fn hand_section(
    hands: Option<&crate::hand_bones::HandJointSet>,
    note: &str,
    rebuilt: (usize, usize),
) -> String {
    let mut out = String::new();
    out.push_str("=== P2-7 hand bones (SHA 1.2) ===\n");
    out.push_str(&format!("hand landmarks: {note}\n"));
    match hands {
        Some(set) => {
            out.push_str(&format!(
                "source: {} · {} hands · {} finger bones · {}\n",
                if set.source.is_empty() { "?" } else { set.source.as_str() },
                set.side_count(),
                set.bone_count(),
                if set.note.is_empty() { "-" } else { set.note.as_str() }
            ));
            for (side, points) in [("left", set.left.as_ref()), ("right", set.right.as_ref())] {
                match points {
                    Some(points) => {
                        let wrist = points.wrist();
                        // 打的是**建骨实际用的**背侧法线（局部 +Z 的反方向）。
                        // 旧版打的是平面法线的原始符号：右手那条与建骨用的相反，
                        // 看报告的人会以为右手铰链轴是反的。
                        let dorsal = points.dorsal_normal().unwrap_or_else(|| points.plane_normal());
                        // 拇指尖沿背侧法线的有符号距离：负数 = 在掌侧。
                        let thumb_side = (points.point(4) - wrist).dot(dorsal);
                        out.push_str(&format!(
                            "  {side:<5} 15 bones · wrist ({:+.4},{:+.4},{:+.4}) · dorsal normal ({:+.3},{:+.3},{:+.3}) · thumb tip {thumb_side:+.4} along it (palm side)\n",
                            wrist.x,
                            wrist.y,
                            wrist.z,
                            dorsal.x,
                            dorsal.y,
                            dorsal.z
                        ));
                    }
                    None => out.push_str(&format!("  {side:<5} missing (detection failed at bake time)\n")),
                }
            }
        }
        None => {
            out.push_str("  no finger bones: run --bake-hands to generate the hand sidecar\n");
        }
    }
    out.push_str(&format!(
        "finger weight partition: rebuilt {} vertices (left) + {} (right)\n",
        rebuilt.0, rebuilt.1
    ));
    out
}

/// Headless P1-1 + P1-2 + P1-4 acceptance run: load the GLB, build the draft
/// skeleton, generate simplified weights, run all checks and pose probes,
/// and persist the report artifacts. No GPU or window is required.
pub fn run_headless_checks(model_path: &Path, reference_path: &Path) -> Result<(bool, bool, bool, bool), String> {
    let sink = ArtifactReportSink::new();
    let loaded = load_glb(model_path).map_err(|error| format!("{error:#}"))?;
    let (rig_summary, mut rig_report, rig_passed) =
        evaluate_draft_rig(&loaded.skeleton, &loaded.landmarks, reference_path);
    let hand_text = hand_section(loaded.hands.as_ref(), &loaded.hand_note, loaded.hand_rebuilt);
    rig_report.push_str(&hand_text);
    // C4: unconfirmed parts keep their existing binding, so they will not follow
    // the limbs. That used to pass silently; now it is a check with its own
    // status and its own exit-code contribution.
    let pending = check_pending(&loaded.classifications);
    let pending_text = format_pending(&pending, &loaded.classifications);
    rig_report.push_str(&pending_text);
    rig_report.push_str(&crate::face_bones::format_eye_pivots(&loaded.eye_pivots));
    // D1: 方盒窗是粗筛，先量它有没有切在权重中间，再决定要不要改窗的形状。
    let lid_audits: Vec<LidClipAudit> = match loaded.head_shell {
        Some(shell) => {
            let points = &loaded.body_mesh.positions
                [shell.body_base..(shell.body_base + shell.count).min(loaded.body_mesh.positions.len())];
            loaded
                .lid_bands
                .iter()
                .map(|band| audit_lid_band(band, points))
                .collect()
        }
        None => Vec::new(),
    };
    rig_report.push_str(&format_lid_clip_audits(&lid_audits));
    let lid_ok = lid_audits.iter().all(LidClipAudit::ok);
    println!("{rig_report}");
    emit_report(&sink, &rig_report, "p1-1-draft-rig-report.txt");
    let (skin_summary, skin_report, skin_passed) =
        evaluate_skinning(&loaded.weights, &loaded.body_mesh, &loaded.skeleton);
    println!("{skin_report}");
    emit_report(&sink, &skin_report, "p1-2-weights-report.txt");
    // P1-4: semantic pose probes on the CPU (same LBS math as the GPU path).
    let rig_bind = RigBind::build(&loaded.skeleton);
    let (_outcomes, probe_report, probe_text) = run_probes(&rig_bind, &loaded.body_mesh, &loaded.weights);
    println!("{probe_text}");
    let probe_passed = probe_report.passed();
    println!("probe checks: {}/{} pass", probe_report.passed_count(), probe_report.checks.len());
    emit_report(&sink, &probe_text, "p1-4-probe-report.txt");
    println!(
        "pending parts: {} accepted by {} · {} blocking",
        pending.accepted.len(),
        "ACCEPTED_PENDING_PARTS",
        pending.blocking.len()
    );
    println!(
        "lid band reach: {} band(s), {} not ok",
        lid_audits.len(),
        lid_audits.iter().filter(|audit| !audit.ok()).count()
    );
    let _ = (rig_summary, skin_summary);
    Ok((
        rig_passed && lid_ok,
        skin_passed,
        probe_passed,
        pending.passed(),
    ))
}
