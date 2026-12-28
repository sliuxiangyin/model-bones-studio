use super::{AnnotationOverlayState, AnnotationSet, StudioPrototype, Vec3};
use crate::annotation::{AnnotationPoint, AnnotationSide, body_key, face_key, lip_sides};

pub(super) fn selected(state: &AnnotationOverlayState) -> Option<&AnnotationPoint> {
    if state.preview_controls.is_some() || state.control_drag.is_some() {
        return None;
    }
    state
        .find(state.selected.as_deref()?)
        .filter(|p| state.visible_for(p))
}

// Keep the initial gap between the cursor and the selected point, even when selected in a list.
pub(super) fn target(start: (f32, f32), origin: (f32, f32), cursor: (f32, f32)) -> (f32, f32) {
    (
        start.0 + 2. * (cursor.0 - origin.0) / super::WIDTH as f32,
        start.1 - 2. * (cursor.1 - origin.1) / super::HEIGHT as f32,
    )
}

fn opposite(key: &str) -> Option<String> {
    for (suffix, other) in [("_l", "_r"), ("_r", "_l")] {
        if let Some(base) = key.strip_suffix(suffix) {
            return Some(body_key(&format!("{base}{other}")));
        }
    }
    None
}

fn face_partner(index: usize) -> Option<String> {
    crate::faceit_landmarks::mirror_pairs()
        .into_iter()
        .find_map(|(l, r)| {
            let other = if index == l {
                r
            } else if index == r {
                l
            } else {
                return None;
            };
            Some(face_key(other as u8))
        })
}

pub(super) fn partner(
    state: &AnnotationOverlayState,
    p: &AnnotationPoint,
    enabled: bool,
) -> Option<AnnotationPoint> {
    if !enabled || p.side == AnnotationSide::Mid {
        return None;
    }
    let other = match p.set {
        AnnotationSet::Body => state.find(&opposite(&p.name)?)?,
        AnnotationSet::Face if p.is_locator() => state.find(&face_key(match p.index {
            101 => 111,
            111 => 101,
            _ => return None,
        }))?,
        AnnotationSet::Face if lip_sides::is_side(p) => state
            .points
            .iter()
            .find(|q| lip_sides::is_side(q) && q.side != p.side)?,
        AnnotationSet::Face => state.find(&face_partner(p.index)?)?,
    };
    (other.valid && other.side != p.side && other.side != AnnotationSide::Mid)
        .then(|| other.clone())
}

fn place(p: &mut AnnotationPoint, position: Vec3) {
    p.position = position;
    p.edited = (position - p.auto_position).length_squared() > 1e-10;
    p.confirmed = false;
}

fn apply(
    state: &mut AnnotationOverlayState,
    key: &str,
    other: Option<&str>,
    position: Vec3,
) -> bool {
    if !position.is_finite() || other.is_some_and(|k| state.find(k).is_none()) {
        return false;
    }
    let Some(p) = state.find_mut(key) else {
        return false;
    };
    if p.position == position {
        return false;
    }
    place(p, position);
    if let Some(q) = other.and_then(|k| state.find_mut(k)) {
        place(q, Vec3::new(-position.x, position.y, position.z));
    }
    state.touch();
    true
}

impl StudioPrototype {
    pub(crate) fn release_annotation_key(&mut self, key: &str) {
        if key.eq_ignore_ascii_case("g") {
            self.commit_annotation_move();
        }
    }

    pub(super) fn move_annotation(&mut self, position: Vec3) {
        let Some(drag) = &self.annotation_drag else {
            return;
        };
        let key = drag.key.clone();
        let other = drag.partner.as_ref().map(|p| p.key.clone());
        if self
            .annotation_overlay
            .lock()
            .is_ok_and(|mut s| apply(&mut s, &key, other.as_deref(), position))
        {
            self.recheck_marker(&key);
            if let Some(k) = other {
                self.recheck_marker(&k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keyboard_move_keeps_offset_without_mouse_button() {
        let start = (0.25, -0.5);
        assert_eq!(target(start, (100., 20.), (100., 20.)), start);
        let moved = target(start, (100., 20.), (110., 25.));
        assert!(moved.0 > start.0 && moved.1 < start.1);
        assert_eq!(moved, target(start, (1., 1.), (11., 6.)));
    }
    #[test]
    fn eye_locator_mirror_respects_toggle() {
        let mut state = AnnotationOverlayState::default();
        for (index, side) in [(101, AnnotationSide::Left), (111, AnnotationSide::Right)] {
            state.locators.push(AnnotationPoint {
                set: AnnotationSet::Face, key: face_key(index as u8), index,
                name: "eye_pivot".into(), side, derived: false, region: None,
                position: Vec3::ZERO, auto_position: Vec3::ZERO, edited: false,
                confidence: 0., confirmed: false, valid: true,
            });
        }
        let left = &state.locators[0];
        assert!(partner(&state, left, false).is_none());
        let right = partner(&state, left, true).unwrap();
        assert!(apply(&mut state, "face:101", Some(&right.key), Vec3::ONE));
        assert_eq!(state.locators[1].position, Vec3::new(-1., 1., 1.));
        assert!(state.points.is_empty());
    }

    #[test]
    fn pairs_both_directions() {
        assert_eq!(face_partner(7), Some(face_key(8)));
        assert_eq!(face_partner(8), Some(face_key(7)));
        assert_eq!(face_partner(0), None);
        assert_eq!(opposite("index_1_r"), Some(body_key("index_1_l")));
        assert_eq!(opposite("head"), None);
    }
    #[test]
    fn reflects_only_on_change() {
        let mut s = AnnotationOverlayState::default();
        for (index, side) in [(7, AnnotationSide::Right), (8, AnnotationSide::Left)] {
            s.points.push(AnnotationPoint {
                key: face_key(index),
                index: index as usize,
                set: AnnotationSet::Face,
                side,
                name: "mouth_corner".into(),
                derived: false,
                region: None,
                position: Vec3::ZERO,
                auto_position: Vec3::ZERO,
                edited: false,
                confidence: 1.,
                confirmed: true,
                valid: true,
            });
        }
        assert!(partner(&s, &s.points[0], false).is_none());
        let q = partner(&s, &s.points[0], true).unwrap();
        assert!(!apply(&mut s, &face_key(7), Some(&q.key), Vec3::ZERO));
        assert!(s.points.iter().all(|p| p.confirmed));
        assert!(apply(
            &mut s,
            &face_key(7),
            Some(&q.key),
            Vec3::new(-1., 2., 3.)
        ));
        assert_eq!(s.points[1].position, Vec3::new(1., 2., 3.));
        assert!(s.points.iter().all(|p| p.edited && !p.confirmed));
    }
}
