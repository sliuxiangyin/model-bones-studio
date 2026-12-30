//! Detection results remain in the session until the user saves.
use super::{StudioPrototype, correction::Scope};
use crate::annotation::{
    AnnotationPoint, AnnotationSet, AnnotationSide, FINGER_CHAINS, body_key, face_annotation_points,
};
use crate::faceit_landmarks::FaceItLandmarks;
use crate::loader::DetectedBodyPoint;
use glam::Vec3;

pub(crate) enum Preview {
    Body(
        Vec<DetectedBodyPoint>,
        Vec<String>,
        model_core::arp::body_source::BodyPreparation,
    ),
    Face { set: FaceItLandmarks, missing_only: bool },
    Hand(bool, [Vec3; 21]),
    Miss(usize, String),
}

fn merge_body(points: &mut [AnnotationPoint], detected: &[DetectedBodyPoint]) {
    for result in detected {
        if let Some(p) = points.iter_mut().find(|p| {
            p.set == AnnotationSet::Body && p.name == result.id && !p.edited && !p.confirmed
        }) {
            p.position = result.position;
            p.auto_position = result.position;
            p.confirmed = false;
            p.confidence = result.confidence.clamp(0., 1.);
            p.valid = true;
        }
    }
}

fn merge_hand(target: &mut Vec<AnnotationPoint>, left: bool, points: [Vec3; 21], manual: bool) {
    let side = if left {
        AnnotationSide::Left
    } else {
        AnnotationSide::Right
    };
    let first = if left { 0 } else { 5 };
    for (i, &position) in points[1..].iter().enumerate() {
        let name = FINGER_CHAINS[first + i / 4][1 + i % 4];
        let key = body_key(name);
        if let Some(p) = target.iter_mut().find(|p| p.key == key) {
            if !manual && (p.edited || p.confirmed) {
                continue;
            }
            p.position = position;
            if !manual {
                p.auto_position = position;
            }
            p.edited = manual;
            p.confirmed = false;
            p.valid = true;
            continue;
        }
        target.push(AnnotationPoint {
            set: AnnotationSet::Body,
            key,
            index: target
                .iter()
                .filter(|p| p.set == AnnotationSet::Body)
                .count(),
            name: name.into(),
            side,
            derived: false,
            region: None,
            position,
            auto_position: position,
            edited: manual,
            confidence: 1.,
            confirmed: false,
            valid: true,
        });
    }
}

pub(super) fn has_hand(points: &[AnnotationPoint], left: bool) -> bool {
    let start = if left { 0 } else { 5 };
    FINGER_CHAINS[start..start + 5]
        .iter()
        .flat_map(|c| &c[1..])
        .all(|id| {
            points.iter().any(|p| {
                p.set == AnnotationSet::Body && p.name == *id && p.valid && p.position.is_finite()
            })
        })
}

// UI order: body, face, left fingers, right fingers. Both hands save as body data.
fn changed_groups(points: &[AnnotationPoint], saved: &[AnnotationPoint]) -> [bool; 4] {
    let mut changed = [false; 4];
    for (current, other) in [(points, saved), (saved, points)] {
        mark_changes(current, other, &mut changed);
    }
    changed
}

fn mark_changes(points: &[AnnotationPoint], saved: &[AnnotationPoint], changed: &mut [bool; 4]) {
    for (i, p) in points.iter().enumerate() {
        if saved.get(i) == Some(p) || saved.contains(p) {
            continue;
        }
        let group = if p.set == AnnotationSet::Face {
            1
        } else if let Some(chain) = FINGER_CHAINS
            .iter()
            .position(|c| c[1..].contains(&p.name.as_str()))
        {
            if chain < 5 { 2 } else { 3 }
        } else {
            0
        };
        changed[group] = true;
    }
}

fn merge_face(points: &mut Vec<AnnotationPoint>, incoming: Vec<AnnotationPoint>, missing_only: bool) {
    for p in incoming {
        if let Some(old) = points.iter_mut().find(|old| old.key == p.key && old.set == AnnotationSet::Face) {
            let keep = old.edited || old.confirmed || (missing_only && old.valid && old.position.is_finite());
            if !keep && p.valid && p.position.is_finite() {
                *old = p;
            }
        } else {
            points.push(p);
        }
    }
}

impl StudioPrototype {
    pub(super) fn changed_groups(&self, points: &[AnnotationPoint]) -> [bool; 4] {
        self.annotation_saved
            .as_deref()
            .map_or([false; 4], |saved| changed_groups(points, saved))
    }

    pub(crate) fn toggle_fingers(&mut self) {
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.show_fingers = !state.show_fingers;
            state.hover = None;
            state.selected = None;
            state.touch();
        }
    }
    pub(crate) fn hand_binding_pending(&self, points: &[AnnotationPoint]) -> [bool; 2] {
        let [body, _, left, right] = self.changed_groups(points);
        let both = body || !self.part_pending.is_empty();
        [both || left, both || right]
    }

    pub(crate) fn hand_complete(&self, points: &[AnnotationPoint], side: usize) -> bool {
        self.hand_notes.sides[side].is_empty() && has_hand(points, side == 0)
    }

    pub(crate) fn annotation_statuses(&self) -> [String; 4] {
        let state = self.annotation_state();
        let mut labels = self.detection_labels.clone();
        if labels[0].is_empty() {
            labels[0] = if state.loaded {
                "未识别"
            } else {
                "加载中"
            }
            .into();
        }
        if labels[1].is_empty() {
            let n = model_core::annotation::face_count(&state.points);
            let total = model_core::face::faceit::LANDMARK_COUNT;
            labels[1] = if !state.loaded {
                "加载中".into()
            } else if state.face_status.starts_with("面部标注读取失败") {
                "读取失败".into()
            } else if n == total {
                format!("{n} 点")
            } else if n > 0 || state.face_available {
                format!("待补 {n}/{total}")
            } else {
                "未识别".into()
            };
        }
        for i in 0..2 {
            if !self.hand_notes.sides[i].is_empty() {
                labels[2 + i] = format!("待补 {}/21", self.hand_notes.sides[i].len());
                continue;
            }
            if !has_hand(&state.points, i == 0) {
                if labels[2 + i].is_empty() {
                    labels[2 + i] = "未识别".into();
                }
                continue;
            }
            if labels[2 + i].is_empty() {
                labels[2 + i] = "已识别".into();
            }
        }
        for (label, changed) in labels.iter_mut().zip(self.changed_groups(&state.points)) {
            if changed
                && label != "识别中…"
                && !label.starts_with("待补")
                && !label.starts_with("待确认")
            {
                *label = "待保存".into();
            }
        }
        labels
    }

    fn finish_detection(&mut self, group: usize, scope: Scope, correct: bool, message: String) {
        self.annotation_note.clear();
        self.correct_scope(scope, correct);
        if self.annotation_note.is_empty() || self.annotation_note.starts_with(" · ") {
            let state = self.annotation_state();
            let changed = self.changed_groups(&state.points);
            let note = if changed[group] {
                message
            } else if group >= 2 && !state.finger_issues[group - 2].is_empty() {
                let side = if group == 2 { "左" } else { "右" };
                format!("{side}手标注无变化，绑定仍有异常。请定位核对相关关节")
            } else {
                format!(
                    "{}识别完成，结果无变化",
                    ["身体", "面部", "左手", "右手"][group]
                )
            };
            self.annotation_note.insert_str(0, &note);
        }
    }

    pub(crate) fn apply_hand_points(&mut self, left: bool, points: [Vec3; 21], manual: bool) {
        if !self.annotation_adjust_active || points.iter().any(|p| !p.is_finite()) {
            return;
        }
        if !manual && !self.hand_notes.sides[usize::from(!left)].is_empty() {
            self.detection_labels[if left { 2 } else { 3 }].clear();
            self.annotation_note = "已保留手工待补点；如要替换，请框选该手并确认".into();
            return;
        }
        if let Ok(mut state) = self.annotation_overlay.lock() {
            merge_hand(&mut state.points, left, points, manual);
            state.show_fingers = true;
            state.touch();
        }
        let group = if left { 2 } else { 3 };
        self.detection_labels[group].clear();
        self.finish_detection(
            group,
            Scope::Hand(left),
            !manual,
            format!(
                "{}手已更新 · 保存后重算指骨及权重",
                if left { "左" } else { "右" }
            ),
        );
        self.record_annotations();
    }
    pub(super) fn apply_preview(&mut self, result: Preview) {
        if !self.annotation_adjust_active {
            return;
        }
        match result {
            Preview::Hand(left, points) => self.apply_hand_points(left, points, false),
            Preview::Miss(i, note) => {
                self.detection_labels[i] = "待处理".into();
                self.annotation_note = note;
            }
            Preview::Body(points, weak, arp) => {
                self.body_detected = true;
                if let Ok(mut state) = self.annotation_overlay.lock() {
                    merge_body(&mut state.points, &points);
                    state.show_body = true;
                    state.touch();
                }
                self.detection_labels[0] = if weak.is_empty() {
                    "已识别".into()
                } else {
                    format!("待确认 {}", weak.len())
                };
                self.finish_detection(
                    0,
                    Scope::Body,
                    true,
                    format!(
                        "身体已识别 · ARP 变形骨 {} 根 · 保留人工点",
                        arp.deform_bones
                    ),
                );
                if !weak.is_empty() {
                    self.annotation_note
                        .push_str(&format!(" · 请核对 {}", weak.join("、")));
                }
            }
            Preview::Face { set, missing_only } => {
                if let Ok(mut state) = self.annotation_overlay.lock() {
                    // Body pivots belong to the startup backfill, never a face-only draft.
                    merge_face(&mut state.points, face_annotation_points(&set), missing_only);
                    model_core::annotation::lip_sides::estimate(&mut state.points);
                    state.show_face = true;
                    state.touch();
                }
                self.detection_labels[1].clear();
                let state = self.annotation_state();
                let complete = model_core::annotation::face_count(&state.points) == model_core::face::faceit::LANDMARK_COUNT;
                let message = if complete { "面部已识别 · 请核对并保存" } else { "面部仍有缺失点，请核对" };
                self.finish_detection(1, Scope::Face, !missing_only, message.into());
                if !missing_only || (!state.face_available && self.face_draft.is_none()) {
                    self.face_draft = self.changed_groups(&self.annotation_state().points)[1].then_some(set);
                }
            }
        }
        self.record_annotations();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_face_preserves_valid_and_manual_points_and_detects_deletions() {
        let mut source = face_annotation_points(&crate::faceit_landmarks::map(&[]));
        for point in &mut source {
            point.valid = true;
            point.position = Vec3::Y;
        }
        let mut points = source.clone();
        points.pop();
        assert_eq!(changed_groups(&points, &source), [false, true, false, false]);
        points[0].position = Vec3::X;
        points[1].valid = false;
        points[2].edited = true;
        points[2].position = Vec3::Z;
        points[3].confirmed = true;
        let mut helper = points[0].clone();
        helper.index = 72;
        helper.key = "lip-helper".into();
        points.push(helper);
        points.push(points[0].clone());
        assert_eq!(model_core::annotation::face_count(&points), 70);
        points.pop();
        merge_face(&mut points, source.clone(), true);
        assert_eq!(model_core::annotation::face_count(&points), 72);
        assert_eq!(points[0].position, Vec3::X);
        assert_eq!(points[1], source[1]);
        merge_face(&mut points, source, false);
        assert_eq!(points[0].position, Vec3::Y);
        assert_eq!(points[2].position, Vec3::Z);
        assert!(points[3].confirmed);
    }

    #[test]
    fn retry_and_restore_use_saved_groups() {
        let mut points = vec![];
        merge_hand(&mut points, true, [Vec3::X; 21], false);
        merge_hand(&mut points, false, [Vec3::Y; 21], false);
        let saved = points.clone();
        merge_hand(&mut points, true, [Vec3::X; 21], false);
        assert_eq!(changed_groups(&points, &saved), [false; 4]);
        merge_hand(&mut points, true, [Vec3::Z; 21], false);
        assert_eq!(changed_groups(&points, &saved), [false, false, true, false]);
        merge_hand(&mut points, true, [Vec3::X; 21], false);
        points[20].edited = true;
        assert_eq!(changed_groups(&points, &saved), [false, false, false, true]);
        points[20].edited = false;
        assert_eq!(changed_groups(&points, &saved), [false; 4]);
        for p in &mut points[..20] {
            p.confirmed = true;
        }
        let protected = points.clone();
        merge_hand(&mut points, true, [Vec3::Z; 21], false);
        assert_eq!(changed_groups(&points, &protected), [false; 4]);
    }

    #[test]
    fn face_and_body_changes_are_independent() {
        let mut points = face_annotation_points(&crate::faceit_landmarks::map(&[]));
        merge_hand(&mut points, true, [Vec3::X; 21], false);
        points.last_mut().unwrap().name = FINGER_CHAINS[0][0].into();
        let saved = points.clone();
        points[0].edited = !points[0].edited;
        assert_eq!(changed_groups(&points, &saved), [false, true, false, false]);
        points.last_mut().unwrap().edited = true;
        assert_eq!(changed_groups(&points, &saved), [true, true, false, false]);
    }

    #[test]
    fn retry_does_not_replace_manual_or_opposite_side() {
        let mut points = vec![];
        merge_hand(&mut points, false, [Vec3::Y; 21], false);
        merge_hand(&mut points, true, [Vec3::X; 21], false);
        points[20].edited = true;
        points[21].confirmed = true;
        merge_hand(&mut points, true, [Vec3::Z; 21], false);
        assert_eq!(points.len(), 40);
        assert!(points[..20].iter().all(|p| p.position == Vec3::Y));
        assert_eq!(points[20].position, Vec3::X);
        assert_eq!(points[21].position, Vec3::X);
        assert!(points[21].confirmed);
        assert!(points[22..].iter().all(|p| p.position == Vec3::Z));
        assert!(has_hand(&points, true) && has_hand(&points, false));
    }
}
