//! Correction is a single draft edit. Diagnosis never changes the marker baseline.
mod report;
use super::{AppMode, StudioPrototype};
use crate::annotation::DiagnosticLevel;
use crate::annotation::{AnnotationPoint, AnnotationSet, is_finger_marker};
use crate::render::{AnnotationFlash, annotation_flash_pulse};
use glam::Vec3;
use std::time::Instant;
use gpui_kit::Context;
use model_core::correction::{Fit, Geometry};

pub(crate) struct CorrectionState {
    pub(crate) open: bool,
    pub(crate) body: bool,
    pub(crate) face: bool,
    pub(crate) fingers: bool,
    pub(crate) preserve: bool,
    pub(crate) assist: bool,
    pub(crate) issues: Vec<(String, String, DiagnosticLevel)>,
    findings: report::Findings,
    pub(crate) summary: String,
}
impl Default for CorrectionState {
    fn default() -> Self {
        Self {
            open: false,
            body: true,
            face: true,
            fingers: true,
            preserve: true,
            assist: true,
            issues: Vec::new(),
            findings: Default::default(),
            summary: String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    All,
    Body,
    Face,
    Hand(bool),
    Local(usize),
}

impl CorrectionState {
    pub(super) fn clear_report(&mut self) {
        self.issues.clear();
        self.findings.clear();
        self.summary.clear();
    }
}

impl StudioPrototype {
    pub(crate) fn refresh_diagnostics(&mut self) {
        self.recheck(Scope::All);
    }

    pub(super) fn recheck_marker(&mut self, key: &str) {
        let index = self
            .annotation_overlay
            .lock()
            .ok()
            .and_then(|s| s.points.iter().position(|p| p.key == key));
        if let Some(i) = index {
            self.recheck(Scope::Local(i));
        }
    }

    fn recheck(&mut self, scope: Scope) {
        if !self.annotation_adjust_active {
            return;
        }
        if !self.part_pending.is_empty() {
            self.invalidate_correction();
            return;
        }
        self.update_diagnostics(scope, false, true);
    }

    pub(crate) fn toggle_confirmation(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.annotation_adjust_active
            || self.annotation_busy()
            || self.annotation_drag.is_some()
            || self.hand_editor_active()
            || !self.part_pending.is_empty()
        {
            return;
        }
        self.record_annotations();
        self.recheck_marker(key);
        let confirmed = {
            let Ok(mut state) = self.annotation_overlay.lock() else {
                return;
            };
            let error = state
                .warnings
                .iter()
                .any(|(k, level)| k == key && *level == DiagnosticLevel::Error);
            let Some(p) = state.find_mut(key) else { return };
            if !p.confirmed && error {
                self.annotation_note = "请先修复红色错误".into();
                cx.notify();
                return;
            }
            if !p.valid || !p.position.is_finite() {
                return;
            }
            p.confirmed = !p.confirmed;
            let confirmed = p.confirmed;
            state.touch();
            confirmed
        };
        self.recheck_marker(key);
        self.record_annotations();
        self.annotation_note = if confirmed {
            "已确认并保护该点 · 移动后需重新确认"
        } else {
            "已取消确认并复检"
        }
        .into();
        cx.notify();
    }

    pub(crate) fn invalidate_correction(&mut self) {
        self.correction.clear_report();
        if let Ok(mut state) = self.annotation_overlay.lock()
            && !state.warnings.is_empty()
        {
            state.warnings.clear();
            state.touch();
        }
    }
    pub(crate) fn run_correction(&mut self, apply: bool, cx: &mut Context<Self>) {
        if self.app_mode != AppMode::Annotate
            || !self.annotation_adjust_active
            || self.annotation_busy()
            || self.annotation_drag.is_some()
            || self.hand_editor_active()
            || self.bake_rx.is_some()
            || self.bake_confirm
        {
            return;
        }
        if apply {
            self.record_annotations();
        }
        self.correct_scope(Scope::All, apply);
        if apply {
            self.record_annotations();
        }
        cx.notify();
    }

    pub(super) fn correct_scope(&mut self, scope: Scope, apply: bool) {
        self.update_diagnostics(scope, apply, false);
    }
    fn update_diagnostics(&mut self, scope: Scope, apply: bool, quiet: bool) {
        let Some(rig) = self.shared_rig.get() else {
            return;
        };
        let mut snapshot = self.annotation_state();
        if !snapshot.loaded || rig.loading_shapes || !self.part_pending.is_empty() {
            self.annotation_note = "请等待模型就绪，并先保存部件绑定更改".into();
            return;
        }
        let n = self.correction.evaluate(
            rig.correction_geometry(),
            &mut snapshot.points,
            scope,
            apply,
        );
        let Ok(mut state) = self.annotation_overlay.lock() else {
            return;
        };
        if state.revision != snapshot.revision || state.body_signature != snapshot.body_signature {
            self.correction.clear_report();
            self.annotation_note = "模型已更新，请重新检测".into();
            return;
        }
        if n != 0 {
            state.points = snapshot.points;
        }
        state.warnings = self
            .correction
            .issues
            .iter()
            .map(|v| (v.0.clone(), v.2))
            .collect();
        state.touch();
        if quiet {
            return;
        }
        if scope == Scope::All {
            self.annotation_note = if n > 0 {
                "已更新草稿 · 可撤销，请保存标注"
            } else {
                "未更改标注"
            }
            .into();
        } else if n > 0 || !state.warnings.is_empty() {
            self.annotation_note
                .push_str(&format!(" · 校正 {n}，待核对 {}", state.warnings.len()));
        }
    }

    pub(super) fn assisted_position(&self, key: &str, pos: Vec3) -> Option<Vec3> {
        let rig = self.shared_rig.get()?;
        let state = self.annotation_state();
        let mut p = state.find(key)?.clone();
        if !self.correction.enabled(&p, Scope::All) || !self.part_pending.is_empty() {
            return None;
        }
        p.position = pos;
        match rig.correction_geometry().fit(&p, &state.points) {
            Fit::Candidate(q) if q.is_finite() => Some(q),
            _ => None,
        }
    }

    pub(crate) fn select_issue(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.annotation_busy() {
            return;
        }
        let mut located = false;
        if let Ok(mut state) = self.annotation_overlay.lock() {
            let Some(p) = state.find(key) else { return };
            if !p.valid {
                self.annotation_note = "该点缺失，请重新识别或补点".into();
            } else {
                match p.set {
                    AnnotationSet::Face => state.show_face = true,
                    AnnotationSet::Body if is_finger_marker(&p.name) => state.show_fingers = true,
                    _ => state.show_body = true,
                }
                state.selected = Some(key.into());
                state.hover = None;
                state.touch();
                located = true;
            }
        }
        if located {
            // Camera, marker data and confirmation state stay untouched: the
            // flash only makes the already selected marker easy to find.
            // Clicking the same row again restarts the two seconds.
            self.annotation_flash = Some((key.to_string(), Instant::now()));
            self.tick_annotation_flash();
        }
        cx.notify();
    }

    /// Stop the locator flash, e.g. when another marker is picked or the
    /// session resets. The selection highlight itself is left alone.
    pub(crate) fn stop_annotation_flash(&mut self) {
        self.annotation_flash = None;
        if let Ok(mut state) = self.annotation_overlay.lock()
            && state.flash.is_some()
        {
            state.flash = None;
            state.touch();
        }
    }

    /// Advance the locator flash by one UI tick; true when the overlay changed.
    /// The pulse is written without `touch()` on purpose: a diagnosis running
    /// at the same time compares revisions and would report a false change.
    pub(crate) fn tick_annotation_flash(&mut self) -> bool {
        let Some((key, started)) = self
            .annotation_flash
            .as_ref()
            .map(|(key, started)| (key.clone(), *started))
        else {
            return false;
        };
        let pulse = annotation_flash_pulse(started.elapsed());
        let Ok(mut state) = self.annotation_overlay.lock() else {
            return false;
        };
        // A marker that vanished (re-detection, session reset) cannot flash.
        let missing = pulse.is_some() && state.find(&key).is_none();
        let next = if missing {
            None
        } else {
            pulse.map(|pulse| AnnotationFlash::new(key, pulse))
        };
        let changed = state.flash != next;
        if changed {
            state.flash = next;
        }
        let finished = pulse.is_none() || missing;
        drop(state);
        if finished {
            self.annotation_flash = None;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::{body_annotation_points, face_annotation_points};
    use crate::loader;

    #[test]
    fn diagnose_is_read_only_and_manual_override_is_explicit() {
        let v = [
            Vec3::new(-1., 0., 0.),
            Vec3::new(1., 0., 0.),
            Vec3::new(0., 0., 2.),
        ];
        let geo = Geometry::new((&[], &[]), (&v, &[0, 1, 2]));
        let mut points = face_annotation_points(&crate::faceit_landmarks::map(&[]));
        points.retain(|p| p.name == "nose_tip");
        assert_eq!(points.len(), 1);
        let start = Vec3::new(0., -0.003, 1.);
        points[0].valid = true;
        points[0].position = start;
        points[0].auto_position = start;
        let mut settings = CorrectionState::default();
        let original = points.clone();
        assert_eq!(settings.evaluate(&geo, &mut points, Scope::All, false), 0);
        assert_eq!(points, original);
        assert_eq!(settings.issues.len(), 1);
        assert_eq!(settings.issues[0].2, DiagnosticLevel::Suggestion);
        points[0].confirmed = true;
        assert_eq!(settings.evaluate(&geo, &mut points, Scope::All, true), 0);
        assert!(settings.issues.is_empty());
        assert_eq!(points[0].position, start);
        points[0].confirmed = false;
        points[0].edited = true;
        assert_eq!(settings.evaluate(&geo, &mut points, Scope::All, true), 0);
        settings.preserve = false;
        assert_eq!(settings.evaluate(&geo, &mut points, Scope::Face, true), 0);
        assert_eq!(settings.evaluate(&geo, &mut points, Scope::All, true), 1);
        assert!(points[0].position.y.abs() < 1e-6);
        assert!(points[0].edited);
        assert_eq!(points[0].auto_position, start);
        assert_eq!(settings.evaluate(&geo, &mut points, Scope::All, true), 0);
    }

    #[test]
    fn hand_reports_merge_local_refresh_and_confirmation() {
        use crate::annotation::{AnnotationSide, body_key};
        let geo = Geometry::new((&[], &[]), (&[], &[]));
        let mut state = CorrectionState::default();
        let mut points: Vec<_> = ["pinky_1_l", "pinky_2_l", "pinky_1_r"]
            .into_iter()
            .enumerate()
            .map(|(i, id)| AnnotationPoint {
                set: AnnotationSet::Body,
                key: body_key(id),
                index: i,
                name: id.into(),
                side: if i < 2 {
                    AnnotationSide::Left
                } else {
                    AnnotationSide::Right
                },
                position: Vec3::Z * i as f32,
                auto_position: Vec3::ZERO,
                valid: true,
                confirmed: false,
                edited: false,
                confidence: 1.,
                region: None,
                derived: false,
            })
            .collect();
        state.evaluate(&geo, &mut points, Scope::Hand(true), false);
        assert_eq!(state.issues.len(), 2);
        state.evaluate(&geo, &mut points, Scope::Hand(false), false);
        assert_eq!(state.issues.len(), 3);
        assert!(state.issues.iter().all(|v| v.2 == DiagnosticLevel::Review));
        points[0].confirmed = true;
        state.evaluate(&geo, &mut points, Scope::Local(0), false);
        assert_eq!(state.issues.len(), 2);
        assert!(state.issues.iter().any(|v| v.0 == points[2].key));
        points[1].position = points[0].position;
        points[1].confirmed = true;
        state.evaluate(&geo, &mut points, Scope::Local(0), false);
        assert!(
            state
                .issues
                .iter()
                .any(|v| v.0 == points[1].key && v.2 == DiagnosticLevel::Error)
        );
        points[1].position = Vec3::Z;
        points[0].confirmed = false;
        state.evaluate(&geo, &mut points, Scope::Local(0), false);
        assert!(state.issues.iter().any(|v| v.0 == points[0].key));
        assert!(!state.issues.iter().any(|v| v.0 == points[1].key));
    }

    #[test]
    #[ignore = "requires local character meshes and landmark sidecars"]
    fn correction_real_meshes() -> anyhow::Result<()> {
        for name in ["nren-12_preview.glb", "role-1_export.glb"] {
            let path = std::path::Path::new("../../workspace/characters").join(name);
            let model = loader::load_glb(&path)?;
            let body = &model.body_mesh;
            let skin = (&body.positions[..], body.triangles.as_flattened());
            let shell = loader::welded_head_shell(&model);
            let geo = Geometry::character(
                skin,
                shell
                    .as_ref()
                    .map(|s| (&s.mesh.positions[..], s.mesh.triangles.as_flattened()))
                    .unwrap_or(skin),
            );
            let mut points = body_annotation_points(&model.landmarks);
            points.extend(face_annotation_points(
                &crate::faceit_landmarks::load_document(&path)?.unwrap(),
            ));
            let mut settings = CorrectionState::default();
            let original = points.clone();
            settings.evaluate(&geo, &mut points, Scope::All, false);
            assert_eq!(points, original);
            println!("{name} 当前标注 {}", settings.summary);
            for (_, issue, _) in &settings.issues {
                println!("检查: {issue}");
            }
            let mut used = vec![false; model.weights.palette.len()];
            for w in model
                .weights
                .per_vertex
                .iter()
                .flatten()
                .filter(|w| w.weight > 0.0001)
            {
                used[w.bone as usize] = true;
            }
            for side in ["_l", "_r"] {
                let count = model
                    .weights
                    .palette
                    .iter()
                    .zip(&used)
                    .filter(|(name, active)| {
                        **active
                            && name.ends_with(side)
                            && crate::config::BoneName::parse(name).is_some_and(|b| b.is_finger())
                    })
                    .count();
                println!("指骨 {side}: {count}/15");
            }
            settings.evaluate(&geo, &mut points, Scope::All, true);
            println!("{name} {}", settings.summary);
            for (a, b) in original.iter().zip(&points) {
                if a.edited || a.confirmed {
                    assert_eq!(a, b);
                }
                if a != b {
                    assert!(b.position.is_finite());
                    assert_eq!(b.position, b.auto_position);
                }
                if matches!(
                    a.name.as_str(),
                    "chest" | "spine_01" | "spine_02" | "pelvis"
                ) {
                    println!(
                        "{}: {:.4} -> {:.4} {:?}",
                        a.name,
                        a.position.y,
                        b.position.y,
                        geo.fit(a, &original)
                    );
                }
            }
            assert!(
                !settings
                    .issues
                    .iter()
                    .any(|(key, _, _)| key.starts_with("body:hand_tip_")
                        && super::super::detection_draft::has_hand(&points, key.ends_with("_l")))
            );
            for (group, label) in [
                (AnnotationSet::Body, "身体及手"),
                (AnnotationSet::Face, "面部"),
            ] {
                let count = points
                    .iter()
                    .zip(&original)
                    .filter(|(p, q)| p.set == group && p != q)
                    .count();
                println!("{label}: {count}");
            }
            for id in ["pelvis", "spine_01", "spine_02", "chest"] {
                let p = points.iter().find(|p| p.name == id).unwrap();
                assert!(
                    matches!(geo.fit(p,&points), Fit::Candidate(q) if q.distance(p.position) <= geo.tolerance(p)),
                    "{name} {id}"
                );
            }
            // A previously corrected model need not move on the next run.
            for p in points.iter().filter(|p| p.confirmed) {
                assert!(original.contains(p));
            }
        }
        Ok(())
    }
}
