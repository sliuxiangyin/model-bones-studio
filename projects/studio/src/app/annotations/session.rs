//! Save/cancel start a fresh draft. Only a mode change, model switch or close exits.
use super::{AnnotationOverlayState, AppMode, StudioPrototype};
use crate::annotation::AnnotationPoint;

#[derive(Clone, Copy)]
pub(super) enum Completion {
    Saved,
    Discarded,
    Exit,
}

fn reset_overlay(
    state: &mut AnnotationOverlayState,
    baseline: &mut Option<Vec<AnnotationPoint>>,
    action: Completion,
) {
    match action {
        Completion::Discarded => {
            if let Some(saved) = baseline.as_ref() {
                state.points.clone_from(saved);
            }
        }
        Completion::Saved => *baseline = state.loaded.then(|| state.points.clone()),
        Completion::Exit => state.visible = false,
    }
    state.warnings.clear();
    state.hover = None;
    state.selected = None;
    state.flash = None;
    state.touch();
}

impl StudioPrototype {
    pub(super) fn load_annotation_metadata(&mut self) {
        self.body_detected = false;
        self.hand_notes = Default::default();
        if let Some(model) = self.current_model() {
            let sources = crate::loader::body_landmark_sources(&model);
            self.detection_labels[0] = if sources.values().any(|v| v == "mediapipe_pose") {
                "已识别".into()
            } else if sources.values().any(|v| v == "manual") {
                "已标注".into()
            } else {
                String::new()
            };
            match crate::app::hand_editor::Notes::read(
                &model,
                &self.annotation_state().body_signature,
            ) {
                Ok(notes) => self.hand_notes = notes,
                Err(e) => self.status = format!("手部待补草稿未加载：{e}"),
            }
        }
    }

    pub(super) fn complete_annotations(&mut self, action: Completion) {
        self.close_hand_editor();
        self.discard_part_draft();
        self.hand_notes = Default::default();
        self.face_draft = None;
        self.detection_labels = Default::default();
        self.annotation_drag = None;
        self.annotation_suspended = false;
        self.history.clear_annotations();
        if matches!(action, Completion::Saved) { self.vertex_query = None; }
        self.correction.clear_report();
        self.annotation_note.clear();
        self.annotation_flash = None;
        if let Ok(mut state) = self.annotation_overlay.lock() {
            reset_overlay(&mut state, &mut self.annotation_saved, action);
        }
        if matches!(action, Completion::Exit) {
            self.annotation_adjust_active = false;
            self.app_mode = AppMode::Edit;
            self.annotation_expanded = false;
            self.preview_open = false;
            self.preview_mesh_pending = None;
            self.correction.open = false;
        } else {
            // Preserve the drawer, selected page, visibility filters and camera.
            self.load_annotation_metadata();
            self.record_annotations();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_then_cancel_uses_new_baseline_and_preserves_filters() {
        let mut state = AnnotationOverlayState {
            loaded: true,
            visible: true,
            show_body: false,
            show_fingers: true,
            show_face: false,
            points: crate::annotation::face_annotation_points(&crate::faceit_landmarks::map(&[])),
            ..Default::default()
        };
        let mut saved = Some(state.points.clone());
        state.points[0].position = glam::Vec3::X;
        reset_overlay(&mut state, &mut saved, Completion::Saved);
        assert!(state.visible);
        state.points[0].position = glam::Vec3::Y;
        state.selected = Some(state.points[0].key.clone());
        state.warnings.push((
            state.points[0].key.clone(),
            crate::annotation::DiagnosticLevel::Review,
        ));
        reset_overlay(&mut state, &mut saved, Completion::Discarded);
        assert_eq!(state.points[0].position, glam::Vec3::X);
        assert!(state.visible && state.show_fingers && !state.show_face && !state.show_body);
        assert!(state.selected.is_none() && state.warnings.is_empty());
        reset_overlay(&mut state, &mut saved, Completion::Exit);
        assert!(!state.visible);
    }
}
