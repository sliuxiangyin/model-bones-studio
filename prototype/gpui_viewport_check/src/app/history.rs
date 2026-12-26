//! Local edit histories. Disk writes and camera navigation are not edits.
use super::{StudioPrototype, hand_editor::Notes};
use crate::annotation::AnnotationPoint;
use crate::faceit_landmarks::FaceItLandmarks;
use crate::{
    pose::{ControllerValues, PoseState},
    render::backend::sculpt::BlinkSnapshot,
};
use gpui_kit::{Context, Window};
use model_core::face::parts::PartKind;
use std::collections::{HashMap, VecDeque};

struct Timeline<T> {
    states: VecDeque<T>,
    cursor: usize,
}

impl<T> Default for Timeline<T> {
    fn default() -> Self {
        Self {
            states: VecDeque::new(),
            cursor: 0,
        }
    }
}

impl<T: PartialEq> Timeline<T> {
    fn current(&self) -> Option<&T> {
        self.states.get(self.cursor)
    }
    fn record(&mut self, next: T) {
        if self.current() == Some(&next) {
            return;
        }
        self.states.truncate(self.cursor + 1);
        self.states.push_back(next);
        if self.states.len() > 101 {
            self.states.pop_front();
        }
        self.cursor = self.states.len() - 1;
    }
    fn step(&mut self, redo: bool) -> Option<&T> {
        let target = if redo {
            self.cursor + 1
        } else {
            self.cursor.checked_sub(1)?
        };
        let result = self.states.get(target)?;
        self.cursor = target;
        Some(result)
    }
}

#[derive(PartialEq)]
struct Scene {
    pose: PoseState,
    controls: ControllerValues,
    weights: Vec<f32>,
}

// Only editable data belongs here. Visibility, selection and diagnosis are view state.
#[derive(Default, PartialEq)]
#[cfg_attr(test, derive(Clone))]
struct Annotations {
    points: Vec<AnnotationPoint>,
    body_detected: bool,
    face_draft: Option<FaceItLandmarks>,
    hand_notes: Notes,
    detection_labels: [String; 4],
    part_pending: HashMap<(String, usize), PartKind>,
}

// A protected partial hand can skip the automatic merge, leaving its progress label behind.
fn stable_labels(labels: &[String; 4]) -> [&str; 4] {
    labels.each_ref().map(|s| match s.as_str() {
        "识别中…" => "",
        label => label,
    })
}

/// 权重涂抹的逐步历史。
///
/// 与 `Timeline` 的「整份状态快照」不同，这里存的是每笔的增量
/// `(顶点, 涂抹前, 涂抹后)`：撤销写回「涂抹前」，重做写回「涂抹后」。
/// 全模型两万多个顶点只在被刷到时才占内存，100 步历史也不会撑爆。
#[derive(Default)]
struct WeightHistory {
    undo: Vec<Vec<model_core::skinning::brush::WeightChange>>,
    redo: Vec<Vec<model_core::skinning::brush::WeightChange>>,
}

impl WeightHistory {
    const CAP: usize = 100;

    fn record(&mut self, step: Vec<model_core::skinning::brush::WeightChange>) {
        if step.is_empty() {
            return;
        }
        self.redo.clear();
        self.undo.push(step);
        if self.undo.len() > Self::CAP {
            self.undo.remove(0);
        }
    }

    /// 取出下一步要恢复的增量。`redo=false` 撤销，`true` 重做。
    fn step(&mut self, redo: bool) -> Option<Vec<model_core::skinning::brush::WeightChange>> {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let step = from.pop()?;
        to.push(step.clone());
        Some(step)
    }
}

#[derive(Default)]
pub(super) struct EditHistory {
    scene: Timeline<Scene>,
    annotations: Timeline<Annotations>,
    blink: Timeline<BlinkSnapshot>,
    weights: WeightHistory,
    update_sliders: bool,
}

impl EditHistory {
    pub(super) fn clear_weights(&mut self) {
        self.weights = WeightHistory::default();
    }

    pub(super) fn clear_annotations(&mut self) {
        self.annotations = Timeline::default();
    }

    /// 记录一次完整涂抹（按下→抬起合并后的一步）。
    pub(super) fn record_weights(
        &mut self,
        changes: Vec<model_core::skinning::brush::WeightChange>,
    ) {
        self.weights.record(changes);
    }

    pub(super) fn weight_counts(&self) -> (usize, usize) {
        (self.weights.undo.len(), self.weights.redo.len())
    }

    /// 返回下一步要恢复的增量；调用方按 `redo` 决定写回涂抹前还是涂抹后。
    pub(super) fn step_weights(
        &mut self,
        redo: bool,
    ) -> Option<Vec<model_core::skinning::brush::WeightChange>> {
        self.weights.step(redo)
    }
}

impl StudioPrototype {
    pub(super) fn record_annotations(&mut self) {
        // poll_auto_detect temporarily takes the receiver while merging previews.
        if self.annotation_drag.is_some()
            || self.annotation_busy()
            || self.auto_detect_progress.is_some()
        {
            return;
        }
        let Ok(state) = self.annotation_overlay.lock() else {
            return;
        };
        if !state.loaded {
            return;
        }
        let labels = stable_labels(&self.detection_labels);
        let history = &mut self.history.annotations;
        // The render loop calls this too: compare by reference before allocating.
        if let Some(prev) = history.current()
            && prev.body_detected == self.body_detected
            && prev.detection_labels == labels
            && prev.hand_notes == self.hand_notes
            && prev.part_pending == self.part_pending
            && prev.points == state.points
            && prev.face_draft == self.face_draft
        {
            return;
        }
        history.record(Annotations {
            points: state.points.clone(),
            body_detected: self.body_detected,
            face_draft: self.face_draft.clone(),
            hand_notes: self.hand_notes.clone(),
            detection_labels: labels.map(str::to_owned),
            part_pending: self.part_pending.clone(),
        });
    }

    fn step_annotations(&mut self, redo: bool) {
        self.record_annotations();
        let Ok(mut state) = self.annotation_overlay.lock() else {
            return;
        };
        if !state.loaded {
            return;
        }
        let Some(draft) = self.history.annotations.step(redo) else {
            return;
        };
        state.points.clone_from(&draft.points);
        state.selected = None;
        state.hover = None;
        if self.part_pending != draft.part_pending {
            state.clear_face_preview();
        } else {
            state.touch();
        }
        drop(state);
        self.body_detected = draft.body_detected;
        self.face_draft.clone_from(&draft.face_draft);
        self.hand_notes.clone_from(&draft.hand_notes);
        self.detection_labels.clone_from(&draft.detection_labels);
        self.part_pending.clone_from(&draft.part_pending);
        self.part_menu_open = None;
        self.refresh_diagnostics();
        self.annotation_note = if redo { "已重做" } else { "已撤销" }.into();
    }

    fn record_scene(&mut self) {
        if self.pose_modal.is_some() || self.drag_origin.is_some() {
            return;
        }
        let Ok(pose) = self.pose.lock() else { return };
        let Ok(weights) = self.morph_weights.lock() else {
            return;
        };
        let history = &mut self.history.scene;
        if let Some(prev) = history.current() {
            if prev.weights.len() != weights.len() {
                *history = Timeline::default();
            } else if prev.pose == *pose
                && prev.controls == self.pose_values
                && prev.weights == *weights
            {
                return;
            }
        }
        history.record(Scene {
            pose: pose.clone(),
            controls: self.pose_values,
            weights: weights.clone(),
        });
    }

    pub(crate) fn sync_edit_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.history.update_sliders) {
            let weights = self.morph_weights.lock().unwrap().clone();
            for (slider, value) in self.morph_sliders.iter().zip(weights) {
                slider.update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
        if self.sculpt_camera.is_some() {
            if let Some(s) = self.shared_rig.get().and_then(|r| r.sculpt.clone())
                && let Ok(s) = s.lock()
                && let Some(b) = &s.blink
            {
                self.history.blink.record(b.snapshot());
            }
        } else {
            self.history.blink = Timeline::default();
            if self.annotation_adjust_active {
                self.record_annotations();
            } else {
                self.record_scene();
            }
        }
    }

    pub(crate) fn history_key(
        &mut self,
        key: &str,
        control: bool,
        shift: bool,
        alt: bool,
        held: bool,
    ) -> bool {
        if self.weight_brush.open && control && !alt && !shift && key.eq_ignore_ascii_case("s") {
            if !held {
                self.save_painted_weights();
            }
            return true;
        }
        if !control || alt || !key.eq_ignore_ascii_case("z") {
            return false;
        }
        if held || self.annotation_busy() || self.bake_rx.is_some() {
            return true;
        }
        // 权重涂抹面板打开时，撤销/重做先走本工具自己的逐步历史
        // （一次连续涂抹 = 一步）。面板收起后回到形态键/姿态/标注原有通道。
        if self.weight_brush.open {
            return self.step_weight_history(shift);
        }
        if self.sculpt_camera.is_some() {
            if let Some(s) = self.shared_rig.get().and_then(|r| r.sculpt.clone())
                && let Ok(mut s) = s.lock()
                && let Some(b) = &s.blink
            {
                self.history.blink.record(b.snapshot());
                if let Some(snapshot) = self.history.blink.step(shift) {
                    s.restore_blink(snapshot);
                }
            }
        } else if self.annotation_adjust_active {
            if self.hand_editor_active() {
                if !shift {
                    self.hand_editor.undo();
                }
                return true;
            }
            if self.annotation_drag.is_some() {
                self.cancel_annotation_drag();
                return true;
            }
            self.step_annotations(shift);
        } else if self.pose_modal.is_some() {
            self.cancel_pose_modal();
        } else if self.drag_origin.is_none() {
            self.record_scene();
            if let Some(scene) = self.history.scene.step(shift) {
                *self.pose.lock().unwrap() = scene.pose.clone();
                self.pose_values = scene.controls;
                let mut weights = self.morph_weights.lock().unwrap();
                if *weights != scene.weights {
                    weights.clone_from(&scene.weights);
                    self.history.update_sliders = true;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_op_preserves_redo_and_new_edit_forks() {
        let mut h = Timeline::default();
        h.record(0);
        h.record(1);
        h.record(1);
        assert_eq!(h.step(false), Some(&0));
        h.record(0);
        assert_eq!(h.step(true), Some(&1));
        h.step(false);
        h.record(2);
        assert_eq!(h.step(true), None);
        assert_eq!(h.step(false), Some(&0));
        assert_eq!(h.step(false), None);
    }
    #[test]
    fn partial_then_accepted_hand_are_two_steps_even_without_a_render() {
        let mut h = Timeline::default();
        let mut draft = Annotations::default();
        h.record(draft.clone());
        draft.hand_notes.sides[0].push([1., 2., 3.]);
        draft.hand_notes.dirty = true;
        h.record(draft.clone());
        draft.hand_notes.sides[0].clear();
        draft.detection_labels[2] = "待保存".into();
        h.record(draft.clone());
        let partial = h.step(false).unwrap();
        assert_eq!(partial.hand_notes.sides[0], [[1., 2., 3.]]);
        assert!(partial.hand_notes.dirty);
        assert!(!h.step(false).unwrap().hand_notes.dirty);
        assert_eq!(h.step(true).unwrap().hand_notes.sides[0].len(), 1);
        assert!(h.step(true) == Some(&draft));
    }

    #[test]
    fn metadata_and_confirmation_are_independent_edits() {
        let face = crate::faceit_landmarks::map(&[]);
        let mut draft = Annotations {
            points: crate::annotation::face_annotation_points(&face),
            ..Default::default()
        };
        let mut h = Timeline::default();
        h.record(draft.clone());
        draft.points[0].confirmed = !draft.points[0].confirmed;
        h.record(draft.clone());
        draft.body_detected = true;
        h.record(draft.clone());
        draft.face_draft = Some(face);
        h.record(draft.clone());
        draft
            .part_pending
            .insert(("mesh".into(), 0), PartKind::Body);
        h.record(draft.clone());
        draft.hand_notes.dirty = true;
        h.record(draft.clone());
        draft.detection_labels[0] = "待保存".into();
        h.record(draft.clone());
        assert!(h.step(false).unwrap().detection_labels[0].is_empty());
        assert!(!h.step(false).unwrap().hand_notes.dirty);
        assert!(h.step(false).unwrap().part_pending.is_empty());
        assert!(h.step(false).unwrap().face_draft.is_none());
        assert!(!h.step(false).unwrap().body_detected);
        assert_ne!(
            h.step(false).unwrap().points[0].confirmed,
            draft.points[0].confirmed
        );
        draft.detection_labels[2] = "识别中…".into();
        assert_eq!(
            stable_labels(&draft.detection_labels),
            ["待保存", "", "", ""]
        );
    }

    #[test]
    fn retains_one_hundred_steps() {
        let mut h = Timeline::default();
        for i in 0..120 {
            h.record(i);
        }
        for _ in 0..100 {
            h.step(false).unwrap();
        }
        assert_eq!(h.current(), Some(&19));
        assert!(h.step(false).is_none());
    }
}
