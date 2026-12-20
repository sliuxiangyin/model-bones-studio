//! Structural warnings are advisory: never mirror or straighten a posed character.
use super::*;
use crate::annotation::DiagnosticLevel::{self, Error, Review};
use crate::annotation::{FINGER_CHAINS, body_connections, face_connections};
use std::collections::HashMap;

impl Geometry {
    pub fn structural_warnings(&self, points: &[AnnotationPoint]) -> Vec<(usize, &'static str)> {
        self.structural_diagnostics(points)
            .into_iter()
            .map(|(i, _, s)| (i, s))
            .collect()
    }
    pub fn structural_diagnostics(
        &self,
        points: &[AnnotationPoint],
    ) -> Vec<(usize, DiagnosticLevel, &'static str)> {
        let mut body = HashMap::new();
        let mut face = HashMap::new();
        for (i, p) in points
            .iter()
            .enumerate()
            .filter(|(_, p)| p.valid && p.position.is_finite())
        {
            match p.set {
                AnnotationSet::Body => {
                    body.insert(p.name.as_str(), (i, p.position));
                }
                AnnotationSet::Face => {
                    face.insert(p.index, (i, p.position));
                }
            }
        }
        let mut out = Vec::new();
        let fingers = FINGER_CHAINS
            .iter()
            .flat_map(|c| c.windows(2).map(|w| (w[0], w[1])));
        for (a, b) in body_connections().iter().copied().chain(fingers) {
            let (Some(&(_, x)), Some(&(i, y))) = (body.get(a), body.get(b)) else {
                continue;
            };
            let len = x.distance(y);
            if len < 0.001 * self.scale {
                out.push((i, Error, "相邻关节重合"));
            }
            if let (Some(a), Some(b)) = (a.strip_suffix("_l"), b.strip_suffix("_l"))
                && let (Some(&(_, u)), Some(&(j, v))) = (
                    body.get(format!("{a}_r").as_str()),
                    body.get(format!("{b}_r").as_str()),
                )
            {
                let other = u.distance(v);
                if len.max(other) > 1.5 * len.min(other) && (len - other).abs() > 0.015 * self.scale
                {
                    out.extend([
                        (i, Review, "左右骨段长度差异过大"),
                        (j, Review, "左右骨段长度差异过大"),
                    ]);
                }
            }
        }
        for w in ["pelvis", "spine_01", "spine_02", "chest", "neck", "head"].windows(3) {
            if let (Some(&(_, a)), Some(&(i, b)), Some(&(_, c))) =
                (body.get(w[0]), body.get(w[1]), body.get(w[2]))
            {
                if b.z <= a.z || c.z <= b.z {
                    out.push((i, Error, "中轴点高度顺序异常"));
                } else if (b - a).normalize_or_zero().dot((c - b).normalize_or_zero()) < 0.55 {
                    out.push((i, Review, "中轴弯折过大"));
                }
            }
        }
        for (a, b) in face_connections() {
            if let (Some(&(_, x)), Some(&(i, y))) =
                (face.get(&(a as usize)), face.get(&(b as usize)))
                && x.distance(y) < 0.0001 * self.scale
            {
                out.push((i, Error, "相邻地标重合"));
            }
        }
        out
    }
}
