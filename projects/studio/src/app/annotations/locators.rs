//! Derived viewport markers. Persist overrides only through the existing part draft.
use super::{AnnotationOverlayState, AnnotationSet, StudioPrototype, Vec3};
use model_core::{
    annotation::{AnnotationPoint, AnnotationSide, face_key},
    loader::FaceOptions,
};

fn derive(
    points: &[AnnotationPoint],
    centers: [Option<Vec3>; 4],
    options: &FaceOptions,
) -> Vec<AnnotationPoint> {
    use AnnotationSide::*;
    let joint = |id| {
        points
            .iter()
            .find(|p| {
                p.set == AnnotationSet::Face
                    && p.name == "jaw_hinge"
                    && p.index == id
                    && p.valid
                    && p.position.is_finite()
            })
            .map(|p| p.position)
    };
    let jaw = joint(24).zip(joint(25)).map(|(l, r)| (l + r) * 0.5);
    let [left, right, upper, lower] = centers;
    let eyes = options.manual_eyes;
    [
        (102, "jaw_axis", Mid, jaw, options.jaw_pivot),
        (101, "eye_pivot_l", Left, left, eyes.map(|p| p[0])),
        (111, "eye_pivot_r", Right, right, eyes.map(|p| p[1])),
        (106, "upper_locator", Mid, upper, options.upper_locator),
        (107, "lower_locator", Mid, lower, options.lower_locator),
    ]
    .into_iter()
    .filter_map(|(index, name, side, auto, manual)| {
        let position = manual.map(Vec3::from).or(auto).filter(|v| v.is_finite())?;
        Some(AnnotationPoint {
            set: AnnotationSet::Face,
            key: face_key(index as u8),
            index,
            name: name.into(),
            side,
            derived: false,
            region: None,
            position,
            auto_position: auto.unwrap_or(position),
            edited: manual.is_some(),
            confidence: 0.,
            confirmed: false,
            valid: true,
        })
    })
    .collect()
}

fn commit(state: &AnnotationOverlayState, key: &str, options: &mut FaceOptions) -> bool {
    let Some(p) = state
        .locators
        .iter()
        .find(|p| p.key == key && p.position.is_finite())
    else {
        return false;
    };
    let value = Some(p.position.to_array());
    match p.index {
        102 => options.jaw_pivot = value,
        106 => options.upper_locator = value,
        107 => options.lower_locator = value,
        112 => options.neck_anchor = value,
        101 | 111 => {
            let eye = |i| {
                state
                    .locators
                    .iter()
                    .find(|p| p.index == i && p.position.is_finite())
                    .map(|p| p.position.to_array())
            };
            let Some((l, r)) = eye(101).zip(eye(111)) else {
                return false;
            };
            options.manual_eyes = Some([l, r]);
        }
        _ => return false,
    }
    true
}

impl StudioPrototype {
    pub(super) fn sync_locators(&self) {
        let rig = self.shared_rig.get();
        let options = self.face_options();
        let Ok(mut state) = self.annotation_overlay.lock() else {
            return;
        };
        if self
            .annotation_drag
            .as_ref()
            .is_some_and(|d| state.locators.iter().any(|p| p.key == d.key))
        {
            return;
        }
        let next = match rig {
            Some(r)
                if state.loaded
                    && state
                        .points
                        .iter()
                        .any(|p| p.set == AnnotationSet::Face && p.valid) =>
            {
                let mut markers =
                    derive(&state.points, r.face_locators.automatic_centers, &options);
                if options.jaw_enhanced
                    && let Some((start, auto)) = r
                        .preview_geometry
                        .as_ref()
                        .and_then(|g| g.neck_marker(&state.points))
                {
                    markers.push(AnnotationPoint {
                        set: AnnotationSet::Face,
                        key: face_key(112),
                        index: 112,
                        name: if start == 0 {
                            "neck_anchor_chin"
                        } else {
                            "neck_anchor"
                        }
                        .into(),
                        side: model_core::annotation::AnnotationSide::Mid,
                        derived: false,
                        region: None,
                        position: options.neck_anchor.map(Vec3::from).unwrap_or(auto),
                        auto_position: auto,
                        edited: options.neck_anchor.is_some(),
                        confidence: 0.,
                        confirmed: false,
                        valid: true,
                    });
                }
                markers
            }
            _ => Vec::new(),
        };
        if state.locators != next {
            state.locators = next;
            state.touch();
        }
    }
    pub(super) fn commit_locator(&mut self, key: &str, start: Vec3) -> bool {
        let mut options = self.face_options();
        let Ok(mut state) = self.annotation_overlay.lock() else {
            return false;
        };
        let Some(p) = state.locators.iter().find(|p| p.key == key) else {
            return false;
        };
        if p.position == start {
            return true;
        }
        if !commit(&state, key, &mut options) {
            self.annotation_note = "需要左右眼中心都有效才能调整眼球定位".into();
            return true;
        }
        state.clear_face_preview();
        drop(state);
        self.part_pending.options = Some(options);
        self.record_annotations();
        self.annotation_note = "特殊标注已调整，保存标注后重新生成形态键".into();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locator_draft_roundtrip() {
        let mut s = AnnotationOverlayState::default();
        let mut o = FaceOptions::default();
        let centers = [Some(Vec3::X), Some(-Vec3::X), Some(Vec3::Z), Some(Vec3::Y)];
        let sample = derive(&[], centers, &o)[0].clone();
        for (index, position) in [(24, Vec3::X), (25, -Vec3::X)] {
            s.points.push(AnnotationPoint {
                index,
                position,
                key: face_key(index as u8),
                name: "jaw_hinge".into(),
                ..sample.clone()
            });
        }
        s.locators = derive(&s.points, centers, &o);
        assert_eq!(s.locators.len(), 5);
        s.locators.push(AnnotationPoint {
            key: face_key(112),
            index: 112,
            name: "neck_anchor".into(),
            position: Vec3::new(0., -0.04, 1.4),
            ..sample.clone()
        });
        assert!(s.find("face:112").unwrap().is_locator());
        o.jaw_enhanced = true;
        assert!(commit(&s, "face:112", &mut o));
        assert_eq!(s.find("face:102").unwrap().position, Vec3::ZERO);
        for i in [102, 101, 106, 107, 111] {
            let key = face_key(i);
            s.find_mut(&key).unwrap().position = Vec3::splat(i as f32);
            assert!(commit(&s, &key, &mut o));
        }
        let mut saved: FaceOptions =
            serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        assert!(saved.jaw_enhanced);
        assert_eq!(saved.neck_anchor, Some([0., -0.04, 1.4]));
        s.points[0].position += Vec3::Z;
        for p in derive(&s.points, centers, &saved) {
            assert_eq!(p.position, Vec3::splat(p.index as f32));
        }
        saved.jaw_pivot = None;
        assert_eq!(
            derive(&s.points, centers, &saved)[0].position,
            Vec3::Z * 0.5
        );
        assert_eq!(s.points.len(), 2);
        assert!(derive(&[], [None; 4], &FaceOptions::default()).is_empty());
    }
}
