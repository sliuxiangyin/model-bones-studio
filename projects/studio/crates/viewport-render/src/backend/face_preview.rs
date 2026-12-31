//! A preview depends on face annotations, independently of UI and body revisions.
#[cfg(test)]
mod tests {
    use super::super::{build_annotation_instances, tests::sample_point};
    use super::*;
    use glam::{Mat4, Vec3};

    fn state() -> AnnotationOverlayState {
        AnnotationOverlayState {
            loaded: true,
            visible: true,
            show_face: true,
            points: vec![
                sample_point(AnnotationSet::Face, 0, "chin_bottom", Vec3::ZERO),
                sample_point(AnnotationSet::Body, 0, "pelvis", Vec3::ZERO),
            ],
            ..Default::default()
        }
    }

    fn poses() -> Vec<PreviewPose> {
        ["neutral", "jawOpen", "mouthClose"]
            .map(|name| PreviewPose {
                label: name.into(),
                lines: vec![[Vec3::ZERO, Vec3::X * 0.2]],
            })
            .into()
    }

    #[test]
    fn cycle_and_hide_preserve_draft() {
        let mut s = state();
        let before = s.points.clone();
        let count =
            |s: &AnnotationOverlayState| build_annotation_instances(s, Mat4::IDENTITY).len();
        let base = count(&s);
        assert!(!s.publish_face_preview(vec![before[0].clone()], vec![]));
        s.step_preview(-1);
        assert!(s.publish_face_preview(vec![before[0].clone()], poses()));
        assert_eq!(count(&s), base + 2);
        let cached = s.face_preview.clone().unwrap();
        for (step, label) in [
            (-1, "mouthClose"),
            (1, "neutral"),
            (1, "jawOpen"),
            (0, "neutral"),
        ] {
            s.step_preview(step);
            assert_eq!(s.preview_pose().unwrap().label, label);
            assert!(Arc::ptr_eq(&cached, s.face_preview.as_ref().unwrap()));
        }
        s.clear_face_preview();
        assert_eq!(count(&s), base);
        assert_eq!(s.points, before);
    }

    #[test]
    fn only_face_changes_invalidate_pending_and_active_poses() {
        let mut s = state();
        let inputs = vec![s.points[0].clone()];
        s.points[1].position = Vec3::X;
        s.touch();
        assert!(s.publish_face_preview(inputs.clone(), poses()));
        s.step_preview(1);
        s.points[1].position = Vec3::Y;
        s.touch();
        assert_eq!(s.preview_count(), 3);
        s.points[0].position = Vec3::Z;
        s.touch();
        assert_eq!(s.preview_count(), 0);
        assert_eq!(s.preview_index, 0);
        assert!(!s.publish_face_preview(inputs, poses()));
    }

    #[test]
    fn active_control_tracks_selection_and_effective_controls() {
        use model_core::face::control_rig::{ControlRig, Controls};
        let mut s = state();
        let inputs = vec![s.points[0].clone()];
        assert!(s.publish_face_preview(inputs, poses()));
        assert_eq!(s.active_control_name(), None, "neutral pose has no driver");
        s.preview_index = 1;
        assert_eq!(s.active_control_name().as_deref(), Some("jawOpen"));
        let rig = ControlRig::embedded().unwrap();
        let controls = s.effective_controls().unwrap();
        assert!((rig.amount(&controls, "jawOpen").unwrap() - 1.).abs() < 1e-6);

        s.control_selected = Some("mouthSmileLeft".into());
        assert_eq!(s.active_control_name().as_deref(), Some("mouthSmileLeft"));
        assert!(s.effective_controls().is_some());

        s.control_selected = Some("not-a-driver".into());
        assert_eq!(
            s.active_control_name().as_deref(),
            Some("jawOpen"),
            "invalid selection falls back to the pose label"
        );

        s.preview_index = 0;
        assert_eq!(s.active_control_name(), None);
        s.control_selected = Some("mouthSmileLeft".into());
        assert_eq!(s.active_control_name().as_deref(), Some("mouthSmileLeft"));

        s.preview_controls = Some(Controls::default());
        let applied = s.effective_controls().unwrap();
        assert_eq!(
            rig.amount(&applied, "jawOpen").unwrap(),
            0.,
            "pending edits win over the pose snapshot"
        );
    }

    #[test]
    fn hiding_face_bones_drops_the_preview_wireframe_only() {
        let mut s = state();
        let count =
            |s: &AnnotationOverlayState| build_annotation_instances(s, Mat4::IDENTITY).len();
        let base = count(&s);
        let inputs = vec![s.points[0].clone()];
        assert!(s.publish_face_preview(inputs, poses()));
        s.preview_index = 1;
        let visible = count(&s);
        assert_eq!(visible, base + 2, "bone line and joint dot");
        s.show_face_bones = false;
        assert_eq!(count(&s), base);
        s.show_face_bones = true;
        assert_eq!(count(&s), visible);
    }
}
use super::{AnnotationOverlayState, AnnotationPoint, AnnotationSet};
use model_core::face::jaw_package::PreviewPose;
use model_core::face::morph::MorphRuntime;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct PreviewMesh(pub(crate) Arc<MorphRuntime>);
impl PartialEq for PreviewMesh {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, PartialEq)]
pub struct FacePreview {
    inputs: Vec<AnnotationPoint>,
    poses: Vec<PreviewPose>,
}

fn face(rows: &[AnnotationPoint]) -> impl Iterator<Item = &AnnotationPoint> {
    rows.iter().filter(|p| p.set == AnnotationSet::Face)
}

impl FacePreview {
    pub(super) fn matches(&self, rows: &[AnnotationPoint]) -> bool {
        face(rows).eq(&self.inputs)
    }
}

impl AnnotationOverlayState {
    /// Driver or slider currently chosen for viewport editing. An explicit
    /// selection wins; otherwise the selected pose's own driver is active.
    pub fn active_control_name(&self) -> Option<String> {
        let names = self
            .preview_names()
            .map(|names| names.to_vec())
            .or_else(|| self.expression_set.channel_names().ok())?;
        if let Some(selected) = self.control_selected.as_deref()
            && selected != "neutral"
            && names.iter().any(|name| name == selected)
        {
            return Some(selected.to_owned());
        }
        let pose = self.preview_pose()?.label.as_str();
        (pose != "neutral").then(|| pose.to_owned())
    }

    /// Control snapshot backing the visible pose: pending combo edits first,
    /// otherwise a fresh snapshot with the selected pose at full strength.
    pub fn effective_controls(&self) -> Option<model_core::face::control_rig::Controls> {
        use model_core::face::control_rig::{ControlRig, Controls};
        if let Some(controls) = &self.preview_controls {
            return Some(controls.clone());
        }
        let names = self
            .preview_names()
            .map(|names| names.to_vec())
            .or_else(|| self.expression_set.channel_names().ok())?;
        if names.len() < 2 {
            return None;
        }
        let mut controls = Controls::for_set(self.expression_set, &names);
        let pose = self.preview_pose()?.label.as_str();
        if pose != "neutral" {
            ControlRig::embedded()
                .ok()?
                .set(&mut controls, pose, 1.)
                .ok()?;
        }
        Some(controls)
    }

    /// Active axis comes last so it draws on top and wins exact distance ties.
    pub fn control_axes(&self) -> Vec<(String, model_core::face::control_rig::ControlHandle)> {
        let mut axes = Vec::new();
        let Some(layout) = self
            .control_layout
            .as_ref()
            .filter(|_| self.visible && self.show_face)
        else {
            return axes;
        };
        let active = self.active_control_name();
        if let (Some(c), Some(names)) = (&self.preview_controls, self.preview_names()) {
            for name in names.iter().skip(1) {
                if active.as_ref() != Some(name)
                    && let Some(h) = layout.axis_handle(c, name)
                {
                    axes.push((name.clone(), h));
                }
            }
        }
        if let Some(name) = active
            && let Some(c) = self.effective_controls()
            && let Some(h) = layout.axis_handle(&c, &name)
        {
            axes.push((name, h));
        }
        axes.retain(|(n, _)| layout.collection_visible(n, &self.rig_config));
        if let Some(c) = &self.preview_controls {
            if !self.rig_config.hidden.contains("Special") {
                axes.extend(layout.gaze_axes(c));
            }
            if !self.rig_config.hidden.contains("Sliders") {
                for (i, s) in self.rig_config.sliders.iter().enumerate() {
                    if let Some(h) = layout.slider_handle(c, i, s) {
                        axes.push((format!("@s{i}"), h));
                    }
                }
            }
        }
        axes
    }
    pub fn active_handle(&self) -> Option<model_core::face::control_rig::ControlHandle> {
        if !self.visible || !self.show_face {
            return None;
        }
        let name = self.active_control_name()?;
        let controls = self.effective_controls()?;
        self.control_layout.as_ref()?.handle(&controls, &name)
    }
    pub fn preview_pose(&self) -> Option<&PreviewPose> {
        self.face_preview.as_ref()?.poses.get(self.preview_index)
    }

    pub fn preview_identity(&self) -> Option<std::sync::Weak<MorphRuntime>> {
        Some(Arc::downgrade(&self.preview_mesh.as_ref()?.0))
    }
    pub fn preview_runtime(&self) -> Option<&MorphRuntime> {
        Some(self.preview_mesh.as_ref()?.0.as_ref())
    }
    pub fn preview_names(&self) -> Option<&[String]> {
        Some(&self.preview_mesh.as_ref()?.0.names)
    }

    pub fn preview_count(&self) -> usize {
        self.face_preview.as_ref().map_or(0, |p| p.poses.len())
    }

    /// Zero selects neutral. Nonzero offsets cycle through the cached poses.
    pub fn step_preview(&mut self, step: i32) {
        if self.control_drag.take().is_some() {
            self.custom_slider = None;
        }
        if let Some(preview) = &self.face_preview {
            self.shape_weights.clear();
            self.mixed_preview = None;
            if step == 0 {
                self.preview_controls = None;
            }
            self.preview_index = if step == 0 {
                0
            } else {
                (self.preview_index as i64 + i64::from(step)).rem_euclid(preview.poses.len() as i64)
                    as usize
            };
            self.show_face = true;
            self.touch();
        }
    }

    pub fn publish_face_preview(
        &mut self,
        inputs: Vec<AnnotationPoint>,
        poses: Vec<PreviewPose>,
    ) -> bool {
        let preview = FacePreview { inputs, poses };
        if !self.loaded || preview.poses.is_empty() || !preview.matches(&self.points) {
            return false;
        }
        self.preview_index = 0;
        self.rig_config = Default::default();
        self.control_layout = None;
        self.control_drag = None;
        self.control_selected = None;
        self.control_hover = None;
        self.saved_shape_sets.clear();
        self.shape_weights.clear();
        self.mixed_preview = None;
        self.preview_mesh = None;
        self.preview_controls = None;
        self.face_preview = Some(Arc::new(preview));
        self.show_face = true;
        self.touch();
        true
    }

    pub fn publish_preview_mesh(
        &mut self,
        inputs: &[AnnotationPoint],
        runtime: MorphRuntime,
    ) -> bool {
        let Some(p) = &self.face_preview else {
            return false;
        };
        if !self.loaded
            || p.inputs != inputs
            || !p.matches(&self.points)
            || !runtime.names.iter().eq(p.poses.iter().map(|p| &p.label))
        {
            return false;
        }
        self.preview_mesh = Some(PreviewMesh(Arc::new(runtime)));
        self.show_face = true;
        self.touch();
        true
    }

    pub fn set_shape_mix(
        &mut self,
        weights: std::collections::BTreeMap<String, f32>,
        mixed: Option<MorphRuntime>,
    ) {
        self.shape_weights = weights;
        self.mixed_preview = mixed.map(|r| PreviewMesh(Arc::new(r)));
        self.touch();
    }

    pub fn adjust_shape(&mut self, name: &str, value: f32) -> bool {
        if self.saved_shape_sets.is_empty()
            || !value.is_finite()
            || name == "neutral"
            || !self
                .preview_names()
                .is_some_and(|names| names.iter().any(|n| n == name))
        {
            return false;
        }
        if value <= 0. {
            self.shape_weights.remove(name);
        } else {
            self.shape_weights.insert(name.to_owned(), value.min(1.));
        }
        self.preview_index = 0;
        self.preview_controls = None;
        self.control_drag = None;
        self.custom_slider = None;
        self.show_face = true;
        self.touch();
        true
    }

    pub fn clear_face_preview(&mut self) {
        self.rig_config = Default::default();
        self.control_layout = None;
        self.control_drag = None;
        self.control_selected = None;
        self.control_hover = None;
        self.saved_shape_sets.clear();
        self.shape_weights.clear();
        self.mixed_preview = None;
        self.preview_mesh = None;
        self.preview_controls = None;
        self.preview_index = 0;
        self.face_preview = None;
        self.touch();
    }
}
