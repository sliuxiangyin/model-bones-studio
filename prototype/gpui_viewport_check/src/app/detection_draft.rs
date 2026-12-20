//! Detection results remain in the session until the user saves.
use super::{StudioPrototype, correction::Scope};
use crate::annotation::{
    AnnotationPoint, AnnotationSet, AnnotationSide, FINGER_CHAINS, body_key, face_annotation_points,
};
use crate::faceit_landmarks::FaceItLandmarks;
use crate::loader::DetectedBodyPoint;
use glam::Vec3;

pub(crate) enum Preview {
    Body(Vec<DetectedBodyPoint>, Vec<String>),
    Face(FaceItLandmarks, Vec<DetectedBodyPoint>),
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

impl StudioPrototype {
    pub(crate) fn toggle_fingers(&mut self) {
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.show_fingers = !state.show_fingers;
            state.hover = None;
            state.selected = None;
            state.touch();
        }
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
            let n = state
                .points
                .iter()
                .filter(|p| p.valid && p.set == AnnotationSet::Face)
                .count();
            labels[1] = if n == 0 {
                "未识别".into()
            } else {
                format!("{n} 点")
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
                labels[2 + i] = match state.weighted_fingers[i] {
                    0 => "待调整".into(),
                    15 => "已识别".into(),
                    _ => "待调整".into(),
                };
            }
        }
        labels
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
        self.detection_labels[if left { 2 } else { 3 }] = "待保存".into();
        self.annotation_note = format!(
            "{}手已更新 · 保存后重算指骨及权重",
            if left { "左" } else { "右" }
        );
        self.correct_scope(Scope::Hand(left), !manual);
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
            Preview::Body(points, weak) => {
                self.body_detected = true;
                if let Ok(mut state) = self.annotation_overlay.lock() {
                    merge_body(&mut state.points, &points);
                    state.show_body = true;
                    state.touch();
                }
                self.detection_labels[0] = if weak.is_empty() {
                    "待保存".into()
                } else {
                    format!("待确认 {}", weak.len())
                };
                self.annotation_note = if weak.is_empty() {
                    "身体已识别 · 保留人工点".into()
                } else {
                    format!("请核对 {}", weak.join("、"))
                };
                self.correct_scope(Scope::Body, true);
            }
            Preview::Face(set, pivots) => {
                if let Ok(mut state) = self.annotation_overlay.lock() {
                    merge_body(&mut state.points, &pivots);
                    for p in face_annotation_points(&set) {
                        if let Some(old) = state.find_mut(&p.key) {
                            if !old.edited && !old.confirmed && p.valid {
                                *old = p;
                            }
                        } else {
                            state.points.push(p);
                        }
                    }
                    state.show_face = true;
                    state.touch();
                }
                self.face_draft = Some(set);
                self.detection_labels[1] = "待保存".into();
                self.annotation_note = "面部已识别 · 保存后重算形态键".into();
                self.correct_scope(Scope::Face, true);
            }
        }
        self.record_annotations();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
