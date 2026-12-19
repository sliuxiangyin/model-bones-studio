//! Local edit histories. Disk writes and camera navigation are not edits.
use super::StudioPrototype;
use crate::{
    pose::{ControllerValues, PoseState},
    render::backend::sculpt::BlinkSnapshot,
};
use glam::Vec3;
use gpui_kit::{Context, Window};
use std::collections::VecDeque;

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

#[derive(Default)]
pub(super) struct EditHistory {
    scene: Timeline<Scene>,
    annotations: Timeline<Vec<(Vec3, bool)>>,
    blink: Timeline<BlinkSnapshot>,
    update_sliders: bool,
}

impl EditHistory {
    pub(super) fn clear_annotations(&mut self) {
        self.annotations = Timeline::default();
    }
}

impl StudioPrototype {
    pub(super) fn record_annotations(&mut self) {
        if self.annotation_drag.is_some() {
            return;
        }
        if let Ok(state) = self.annotation_overlay.lock()
            && state.loaded
        {
            let points = state.points.iter().map(|p| (p.position, p.edited));
            if self
                .history
                .annotations
                .current()
                .is_none_or(|prev| points.clone().ne(prev.iter().copied()))
            {
                self.history.annotations.record(points.collect());
            }
        }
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
        if !control || alt || !key.eq_ignore_ascii_case("z") {
            return false;
        }
        if held || self.annotation_busy() || self.bake_rx.is_some() || self.annotation_confirm_close
        {
            return true;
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
            if self.annotation_drag.is_some() {
                self.cancel_annotation_drag();
                return true;
            }
            self.record_annotations();
            if let Ok(mut state) = self.annotation_overlay.lock()
                && let Some(points) = self.history.annotations.step(shift)
            {
                for (p, &values) in state.points.iter_mut().zip(points) {
                    (p.position, p.edited) = values;
                }
                state.touch();
                self.annotation_note = if shift { "已重做" } else { "已撤销" }.into();
            }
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
