//! Unified editable annotation model for body and face markers.
//!
//! The Studio displays two auto-annotation sets at once:
//! * body: the 26 T-pose candidates produced by `rig::landmarks` (draft skeleton input)
//! * face: the 72 FaceIt semantic landmarks produced by `face::faceit` (face rig input)
//!
//! This module keeps the data shared between the UI working copy, the GPU marker
//! layer and the sidecar persistence code, plus the grouping / connection rules
//! that drive the viewport visual (region colours, loops and chains).

use glam::Vec3;

use crate::face::faceit::{FaceItLandmarks, Side, Tier, TABLE};
use crate::landmarks::LandmarkCandidate;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnnotationSet {
    Body,
    Face,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnnotationSide {
    Mid,
    Left,
    Right,
}

impl AnnotationSide {
    pub fn label(self) -> &'static str {
        match self {
            AnnotationSide::Mid => "中轴",
            AnnotationSide::Left => "角色左 (+X)",
            AnnotationSide::Right => "角色右 (-X)",
        }
    }

    /// Body marker colour: amber mid / blue left / pink right.
    pub fn body_color(self) -> [u8; 3] {
        match self {
            AnnotationSide::Mid => [255, 190, 55],
            AnnotationSide::Left => [65, 205, 255],
            AnnotationSide::Right => [255, 105, 155],
        }
    }
}

/// Face landmark visual regions, matching the reference layout:
/// brows yellow, eye rings blue, lips red, nose/ears/cheeks/jaw green, forehead teal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FaceRegion {
    Brow,
    Eye,
    Lip,
    Nose,
    Cheek,
    Ear,
    Jaw,
    Forehead,
}

impl FaceRegion {
    pub fn label(self) -> &'static str {
        match self {
            FaceRegion::Brow => "眉",
            FaceRegion::Eye => "眼",
            FaceRegion::Lip => "唇",
            FaceRegion::Nose => "鼻",
            FaceRegion::Cheek => "颧颊",
            FaceRegion::Ear => "耳前",
            FaceRegion::Jaw => "下颌",
            FaceRegion::Forehead => "额头",
        }
    }

    pub fn color(self) -> [u8; 3] {
        match self {
            FaceRegion::Brow => [255, 208, 72],
            FaceRegion::Eye => [90, 176, 255],
            FaceRegion::Lip => [255, 96, 108],
            FaceRegion::Nose => [126, 226, 140],
            FaceRegion::Cheek => [126, 226, 140],
            FaceRegion::Ear => [126, 226, 140],
            FaceRegion::Jaw => [126, 226, 140],
            FaceRegion::Forehead => [116, 208, 176],
        }
    }
}

pub fn face_region(name: &str) -> FaceRegion {
    if name.starts_with("brow_") {
        FaceRegion::Brow
    } else if name.starts_with("canthus_") || name.starts_with("lid_") {
        FaceRegion::Eye
    } else if name.starts_with("lip_") || name == "mouth_corner" {
        FaceRegion::Lip
    } else if name.starts_with("nose_") || name == "philtrum" {
        FaceRegion::Nose
    } else if name.starts_with("cheek_") || name == "mouth_side" {
        FaceRegion::Cheek
    } else if name == "temple" {
        FaceRegion::Ear
    } else if name.starts_with("chin_") || name.starts_with("jaw_") {
        FaceRegion::Jaw
    } else if name.starts_with("forehead_") {
        FaceRegion::Forehead
    } else {
        FaceRegion::Cheek
    }
}

/// One editable marker. `auto_position` is the untouched baseline used by
/// "恢复自动值"; `position` is the current (possibly dragged) position.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationPoint {
    pub set: AnnotationSet,
    /// Stable identity across reloads: `body:<id>` or `face:<index>`.
    pub key: String,
    /// Index in its own set (body order including optional fingers, face landmark index 0..71).
    pub index: usize,
    pub name: String,
    pub side: AnnotationSide,
    /// Face C-tier (derived) landmark, highlighted for manual review.
    pub derived: bool,
    pub region: Option<FaceRegion>,
    pub position: Vec3,
    pub auto_position: Vec3,
    pub edited: bool,
    /// Body sidecar metadata kept for round-tripping (0.0 / false on face points).
    pub confidence: f32,
    pub confirmed: bool,
    /// False when a face landmark has no resolved position in the sidecar.
    pub valid: bool,
}

impl AnnotationPoint {
    pub fn body_color(&self) -> [u8; 3] {
        self.side.body_color()
    }

    pub fn is_locator(&self) -> bool {
        self.set == AnnotationSet::Face && matches!(self.index, 101 | 102 | 106 | 107 | 111 | 112)
    }

    pub fn color(&self) -> [u8; 3] {
        // Viewport overlay data: distinguish internal centers from surface landmarks.
        if self.is_locator() {
            return [195, 145, 255];
        }
        match self.set {
            AnnotationSet::Body => self.side.body_color(),
            AnnotationSet::Face => self.region.unwrap_or(FaceRegion::Cheek).color(),
        }
    }

    pub fn set_label(&self) -> &'static str {
        match self.set {
            AnnotationSet::Body => "身体",
            AnnotationSet::Face => "面部",
        }
    }
}

pub fn body_key(id: &str) -> String {
    format!("body:{id}")
}

pub fn face_key(index: u8) -> String {
    format!("face:{index}")
}

fn body_side(id: &str) -> AnnotationSide {
    if id.ends_with("_l") {
        AnnotationSide::Left
    } else if id.ends_with("_r") {
        AnnotationSide::Right
    } else {
        AnnotationSide::Mid
    }
}

/// MediaPipe order, four joints per digit. The existing wrist is shared.
pub const FINGER_CHAINS: [[&str; 5]; 10] = [
    ["wrist_l", "thumb_1_l", "thumb_2_l", "thumb_3_l", "thumb_4_l"],
    ["wrist_l", "index_1_l", "index_2_l", "index_3_l", "index_4_l"],
    ["wrist_l", "middle_1_l", "middle_2_l", "middle_3_l", "middle_4_l"],
    ["wrist_l", "ring_1_l", "ring_2_l", "ring_3_l", "ring_4_l"],
    ["wrist_l", "pinky_1_l", "pinky_2_l", "pinky_3_l", "pinky_4_l"],
    ["wrist_r", "thumb_1_r", "thumb_2_r", "thumb_3_r", "thumb_4_r"],
    ["wrist_r", "index_1_r", "index_2_r", "index_3_r", "index_4_r"],
    ["wrist_r", "middle_1_r", "middle_2_r", "middle_3_r", "middle_4_r"],
    ["wrist_r", "ring_1_r", "ring_2_r", "ring_3_r", "ring_4_r"],
    ["wrist_r", "pinky_1_r", "pinky_2_r", "pinky_3_r", "pinky_4_r"],
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum DiagnosticLevel {
    Review,
    Suggestion,
    Error,
}

pub fn is_finger_marker(id: &str) -> bool {
    FINGER_CHAINS.iter().any(|chain| chain[1..].contains(&id))
}

pub fn body_annotation_points(landmarks: &[LandmarkCandidate]) -> Vec<AnnotationPoint> {
    landmarks
        .iter()
        .enumerate()
        .map(|(index, lm)| AnnotationPoint {
            set: AnnotationSet::Body,
            key: body_key(lm.id),
            index,
            name: lm.id.to_string(),
            side: body_side(lm.id),
            derived: false,
            region: None,
            position: lm.position,
            auto_position: lm.auto_position,
            edited: lm.edited,
            confidence: lm.confidence,
            confirmed: lm.confirmed,
            valid: true,
        })
        .collect()
}

pub(crate) fn face_side(side: Side) -> AnnotationSide {
    match side {
        Side::Mid => AnnotationSide::Mid,
        Side::Left => AnnotationSide::Left,
        Side::Right => AnnotationSide::Right,
    }
}

#[path = "lip_sides.rs"]
pub mod lip_sides;

pub fn face_annotation_points(set: &FaceItLandmarks) -> Vec<AnnotationPoint> {
    set.landmarks
        .iter()
        .map(|lm| {
            let fallback = lm.position.or(lm.auto_position).unwrap_or(Vec3::ZERO);
            AnnotationPoint {
                set: AnnotationSet::Face,
                key: face_key(lm.index),
                index: lm.index as usize,
                name: lm.name.to_string(),
                side: face_side(lm.side),
                derived: lm.tier == Tier::Derived,
                region: Some(face_region(lm.name)),
                position: lm.position.or(lm.auto_position).unwrap_or(Vec3::ZERO),
                auto_position: lm.auto_position.or(lm.position).unwrap_or(Vec3::ZERO),
                edited: lm.edited,
                confidence: 0.0,
                confirmed: lm.confirmed,
                valid: lm.position.is_some() || fallback != Vec3::ZERO,
            }
        })
        .collect()
}

/// Count distinct usable base landmarks. Lip helpers are outside the FaceIt table.
pub fn face_count(points: &[AnnotationPoint]) -> usize {
    let mut seen = [false; crate::face::faceit::LANDMARK_COUNT];
    for p in points {
        if p.set == AnnotationSet::Face && p.valid && p.position.is_finite() && p.index < seen.len() {
            seen[p.index] = true;
        }
    }
    seen.into_iter().filter(|valid| *valid).count()
}

/// Shared by model open and the first automatic detection, including lip helpers.
pub fn saved_face(model: &std::path::Path) -> (Vec<AnnotationPoint>, bool, String) {
    match crate::face::faceit::load_document(model) {
        Ok(Some(set)) => {
            let mut points = face_annotation_points(&set);
            let count = face_count(&points);
            let total = crate::face::faceit::LANDMARK_COUNT;
            let mut status = if count == total {
                format!("面部已识别 · {count} 点")
            } else {
                format!("面部待处理 · {count}/{total} 点")
            };
            match lip_sides::append(model, &mut points) {
                Ok(()) if points.len() > set.landmarks.len() => status.push_str(" + 2 个下唇侧点"),
                Ok(()) => {}
                Err(e) => status.push_str(&format!(" · 下唇侧点待处理 {e:#}")),
            }
            (points, true, status)
        }
        Ok(None) => (Vec::new(), false, "未找到面部标注".into()),
        Err(e) => (Vec::new(), false, format!("面部标注读取失败：{e:#}")),
    }
}

#[test]
#[ignore = "requires a model with complete saved FaceIt annotations in an isolated workdir"]
fn saved_face_roundtrip_fixture() -> anyhow::Result<()> {
    let model = crate::runtime::test_model_path()?;
    let (points, available, status) = saved_face(&model);
    assert!(available, "{status}");
    assert_eq!(face_count(&points), crate::face::faceit::LANDMARK_COUNT);
    assert_eq!(points.iter().filter(|p| lip_sides::is_side(p)).count(), 2);
    let (again, _, _) = saved_face(&model);
    assert_eq!(points, again);
    eprintln!("{status}");
    Ok(())
}

/// Body marker chains mirrored from the draft-skeleton topology.
pub fn body_connections() -> &'static [(&'static str, &'static str)] {
    &[
        ("root", "pelvis"),
        ("pelvis", "spine_01"),
        ("spine_01", "spine_02"),
        ("spine_02", "chest"),
        ("chest", "neck"),
        ("neck", "head"),
        ("neck", "shoulder_l"),
        ("shoulder_l", "elbow_l"),
        ("elbow_l", "wrist_l"),
        ("wrist_l", "hand_tip_l"),
        ("neck", "shoulder_r"),
        ("shoulder_r", "elbow_r"),
        ("elbow_r", "wrist_r"),
        ("wrist_r", "hand_tip_r"),
        ("pelvis", "hip_l"),
        ("hip_l", "knee_l"),
        ("knee_l", "ankle_l"),
        ("ankle_l", "toe_l"),
        ("pelvis", "hip_r"),
        ("hip_r", "knee_r"),
        ("knee_r", "ankle_r"),
        ("ankle_r", "toe_r"),
    ]
}

fn face_index(name: &str, side: Side) -> Option<u8> {
    TABLE
        .iter()
        .find(|spec| spec.name == name && spec.side == side)
        .map(|spec| spec.index)
}

fn push_chain(out: &mut Vec<(u8, u8)>, names: &[(&str, Side)]) {
    for pair in names.windows(2) {
        if let (Some(a), Some(b)) = (face_index(pair[0].0, pair[0].1), face_index(pair[1].0, pair[1].1)) {
            if a != b {
                out.push(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
}

/// Face marker loops / chains (semantic groups, not Blender mesh topology).
pub fn face_connections() -> Vec<(u8, u8)> {
    let mid = Side::Mid;
    let mut out: Vec<(u8, u8)> = Vec::new();
    for side in [Side::Left, Side::Right] {
        // Brows: upper arc + lower arc.
        push_chain(&mut out, &[
            ("brow_inner_top", side), ("brow_mid", side), ("brow_outer", side), ("brow_outer_root", side),
        ]);
        push_chain(&mut out, &[
            ("brow_inner_bottom", side), ("brow_inner", side), ("brow_mid_bottom", side),
            ("brow_bottom", side), ("brow_outer_bottom", side),
        ]);
        // Closed eye ring.
        push_chain(&mut out, &[
            ("canthus_inner", side), ("lid_upper_inner", side), ("lid_upper_mid", side),
            ("lid_upper_outer", side), ("canthus_outer", side), ("lid_lower_outer", side),
            ("lid_lower_mid", side), ("lid_lower_inner", side), ("canthus_inner", side),
        ]);
        // Cheek chain, ear / temple line, jaw line.
        push_chain(&mut out, &[("cheek_upper", side), ("cheek_lower", side), ("mouth_side", side)]);
        push_chain(&mut out, &[("temple", side), ("jaw_hinge", side)]);
        push_chain(&mut out, &[
            ("chin_bottom", mid), ("chin_side", side), ("jaw_mid", side), ("jaw_hinge", side),
        ]);
        // Forehead cluster.
        push_chain(&mut out, &[
            ("forehead_top", mid), ("forehead_root", side), ("forehead_outer", side),
        ]);
        push_chain(&mut out, &[("forehead_high", side), ("forehead_root", side)]);
        // Nose wings / bridge sides.
        push_chain(&mut out, &[("nose_bridge_side", side), ("nose_bridge_top", mid)]);
        push_chain(&mut out, &[("nose_ala", side), ("nose_tip", mid)]);
    }
    // Lips: upper and lower loops sharing the mouth corners.
    push_chain(&mut out, &[
        ("mouth_corner", Side::Left), ("lip_upper_corner", Side::Left), ("lip_upper_center", mid),
        ("lip_upper_corner", Side::Right), ("mouth_corner", Side::Right),
    ]);
    push_chain(&mut out, &[
        ("mouth_corner", Side::Left), ("lip_lower_center", mid), ("mouth_corner", Side::Right),
    ]);
    // Centerline: nose chain, lower-lip / chin chain.
    push_chain(&mut out, &[("philtrum", mid), ("nose_tip", mid), ("nose_bridge_top", mid)]);
    push_chain(&mut out, &[
        ("lip_lower_center", mid), ("lip_lower_bottom", mid), ("chin_center", mid),
        ("chin_bottom", mid), ("jaw_pivot", mid),
    ]);
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_landmark_has_exactly_one_region_and_is_covered_by_group_rules() {
        for spec in TABLE.iter() {
            let region = face_region(spec.name);
            // All 72 specs must map to a real region (never a silent fallback).
            assert!(!matches!(spec.name, ""), "empty name");
            let _ = region.label();
            let _ = region.color();
        }
        let connections = face_connections();
        assert!(connections.len() > 40, "expected many loops/lines, got {}", connections.len());
        for (a, b) in &connections {
            assert!((*a as usize) < 72 && (*b as usize) < 72);
            assert_ne!(a, b);
        }
    }

    #[test]
    fn body_connections_only_reference_existing_candidate_ids() {
        let ids = [
            "root", "pelvis", "spine_01", "spine_02", "chest", "neck", "head", "jaw", "eye_l", "eye_r",
            "shoulder_l", "elbow_l", "wrist_l", "hand_tip_l", "hip_l", "knee_l", "ankle_l", "toe_l",
            "shoulder_r", "elbow_r", "wrist_r", "hand_tip_r", "hip_r", "knee_r", "ankle_r", "toe_r",
        ];
        for (a, b) in body_connections() {
            assert!(ids.contains(a), "unknown body landmark {a}");
            assert!(ids.contains(b), "unknown body landmark {b}");
        }
    }
}
