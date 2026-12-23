//! Cache geometry by marker key. Rebuild cheap cross-chain checks after each edit.
use super::*;
use crate::annotation::{DiagnosticLevel as Level, body_connections};
use std::collections::HashMap;

pub(super) type Findings = HashMap<String, Option<(Level, &'static str)>>;

fn group(p: &AnnotationPoint) -> Scope {
    if p.set == AnnotationSet::Face {
        Scope::Face
    } else if is_finger_marker(&p.name) {
        Scope::Hand(p.name.ends_with("_l"))
    } else {
        Scope::Body
    }
}

// A moved MCP can change the entire palm frame, not just the next phalanx.
fn related(p: &AnnotationPoint, moved: &AnnotationPoint) -> bool {
    if p.key == moved.key {
        return true;
    }
    if p.set != moved.set {
        return false;
    }
    if p.set == AnnotationSet::Face {
        return p.region == moved.region;
    }
    if let Scope::Hand(left) = group(p) {
        return group(moved) == Scope::Hand(left)
            || moved.name == if left { "wrist_l" } else { "wrist_r" };
    }
    body_connections()
        .iter()
        .any(|&(a, b)| (p.name == a && moved.name == b) || (p.name == b && moved.name == a))
}

impl CorrectionState {
    pub(super) fn enabled(&self, p: &AnnotationPoint, scope: Scope) -> bool {
        let g = group(p);
        let active = match g {
            Scope::Face => self.face,
            Scope::Hand(_) => self.fingers,
            _ => self.body,
        };
        active && (matches!(scope, Scope::All | Scope::Local(_)) || scope == g)
    }

    fn classify(
        &self,
        geo: &Geometry,
        p: &AnnotationPoint,
        points: &[AnnotationPoint],
        scope: Scope,
    ) -> (Option<(Level, &'static str)>, Option<Vec3>) {
        if !p.valid || !p.position.is_finite() {
            return (Some((Level::Error, "缺失或无效")), None);
        }
        if p.confirmed {
            return (None, None);
        }
        match geo.fit(p, points) {
            Fit::Skip => (None, None),
            Fit::Uncertain(why) => (Some((Level::Review, why)), None),
            Fit::Candidate(q) if !q.is_finite() => (Some((Level::Error, "无有效交点")), None),
            Fit::Candidate(q) if q.distance(p.position) <= geo.tolerance(p) => (None, None),
            Fit::Candidate(_)
                if p.edited
                    && (self.preserve || !matches!(scope, Scope::All | Scope::Local(_))) =>
            {
                (Some((Level::Review, "已保留手动位置")), None)
            }
            Fit::Candidate(q) => (
                Some((
                    Level::Suggestion,
                    if p.set == AnnotationSet::Face {
                        "偏离皮肤"
                    } else {
                        "偏离中心"
                    },
                )),
                Some(q),
            ),
        }
    }

    pub(super) fn evaluate(
        &mut self,
        geo: &Geometry,
        points: &mut [AnnotationPoint],
        scope: Scope,
        apply: bool,
    ) -> usize {
        let hands = [true, false].map(|left| super::super::detection_draft::has_hand(points, left));
        let hidden = |p: &AnnotationPoint| {
            matches!(p.name.as_str(), "hand_tip_l" | "hand_tip_r")
                && hands[usize::from(p.name.ends_with("_r"))]
        };
        if scope == Scope::All {
            self.findings.clear();
        }
        let mut changes = Vec::new();
        let mut affected = Vec::new();
        for (i, p) in points.iter().enumerate() {
            if hidden(p) || !self.enabled(p, Scope::All) {
                self.findings.remove(&p.key);
                continue;
            }
            let relevant = match scope {
                Scope::Local(idx) => points.get(idx).is_some_and(|m| related(p, m)),
                Scope::Body if matches!(group(p), Scope::Hand(_)) => {
                    self.findings.contains_key(&p.key)
                }
                _ => self.enabled(p, scope),
            };
            if !relevant {
                continue;
            }
            if matches!(
                p.name.as_str(),
                "root" | "jaw" | "eye_l" | "eye_r" | "jaw_pivot"
            ) && p.valid
                && p.position.is_finite()
            {
                continue;
            }
            let (finding, candidate) = self.classify(geo, p, points, scope);
            self.findings.insert(p.key.clone(), finding);
            affected.push(i);
            if apply
                && self.enabled(p, scope)
                && let Some(q) = candidate
            {
                changes.push((i, q));
            }
        }
        // Fit from a single immutable snapshot, then diagnose the resulting draft.
        for &(i, q) in &changes {
            let p = &mut points[i];
            p.position = q;
            if !p.edited {
                p.auto_position = q;
            }
        }
        if !changes.is_empty() {
            for i in affected {
                let p = &points[i];
                let finding = self.classify(geo, p, points, scope).0;
                self.findings.insert(p.key.clone(), finding);
            }
        }
        self.rebuild(geo, points, changes.len());
        changes.len()
    }

    fn rebuild(&mut self, geo: &Geometry, points: &[AnnotationPoint], changed: usize) {
        let mut current = self.findings.clone();
        for (i, level, why) in geo.structural_diagnostics(points) {
            let p = &points[i];
            if p.confirmed && level != Level::Error {
                continue;
            }
            if let Some(entry) = current.get_mut(&p.key)
                && entry.is_none_or(|(old, _)| old < level)
            {
                *entry = Some((level, why));
            }
        }
        self.issues.clear();
        let mut counts = [0usize; 3];
        for p in points {
            if let Some(&Some((level, reason))) = current.get(&p.key) {
                let id = if p.set == AnnotationSet::Face {
                    format!("{} · {}", p.index, p.name)
                } else {
                    p.name.clone()
                };
                self.issues
                    .push((p.key.clone(), format!("{id} · {reason}"), level));
                counts[level as usize] += 1;
            }
        }
        self.issues.sort_by_key(|v| std::cmp::Reverse(v.2));
        let [review, suggestions, errors] = counts;
        self.summary = if current.is_empty() {
            "所选分组没有可检查的点".into()
        } else {
            format!(
                "标注几何已查 {} · 校正 {changed} · 错误 {errors} · 建议 {suggestions} · 待核对 {review}",
                current.len()
            )
        };
    }
}
