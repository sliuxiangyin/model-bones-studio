//! Face-preview panel state. The panel owns its own four tabs and two search
//! fields, separate from the inspector's morph filter.
use crate::app::StudioPrototype;
use crate::render::AnnotationOverlayState;
use anyhow::{Context, Result, ensure};
use model_core::face::control_rig::{ControlRig, Controls};

/// Preview channel names (neutral first) from the mesh runtime when available,
/// otherwise from the embedded `.face` timeline for the active action set.
pub(crate) fn preview_channel_names(state: &AnnotationOverlayState) -> Vec<String> {
    if let Some(names) = state.preview_names() {
        return names.to_vec();
    }
    state
        .expression_set
        .channel_names()
        .unwrap_or_else(|_| vec!["neutral".to_owned()])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FacePanelTab {
    #[default]
    Rig,
    Expr,
    Ctrl,
    Shape,
}

impl FacePanelTab {
    pub(crate) const ALL: [Self; 2] = [Self::Shape, Self::Rig];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Rig => "骨架",
            Self::Expr => "表情",
            Self::Ctrl => "控制器",
            Self::Shape => "形态键",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExprCategory {
    #[default]
    All,
    Eyes,
    Brow,
    Mouth,
    Jaw,
    Cheek,
    Nose,
    Tongue,
}

impl ExprCategory {
    pub(crate) const ALL: [Self; 8] = [
        Self::All,
        Self::Eyes,
        Self::Brow,
        Self::Mouth,
        Self::Jaw,
        Self::Cheek,
        Self::Nose,
        Self::Tongue,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Eyes => "眼睛",
            Self::Brow => "眉毛",
            Self::Mouth => "嘴部",
            Self::Jaw => "下颌",
            Self::Cheek => "脸颊",
            Self::Nose => "鼻部",
            Self::Tongue => "舌部",
        }
    }

    /// Same grouping order as the FaceIt-UI mock (`exprCategory`).
    pub(crate) fn matches(self, name: &str) -> bool {
        match self {
            Self::All => true,
            Self::Eyes => ["eyeLook", "eyeBlink", "eyeSquint", "eyeWide", "eyes"]
                .iter()
                .any(|prefix| name.starts_with(prefix)),
            Self::Brow => name.contains("brow"),
            Self::Jaw => name.contains("jaw") || name.contains("chin"),
            Self::Mouth => ["mouth", "lip", "pucker", "funneler", "dimpler"]
                .iter()
                .any(|part| name.contains(part)),
            Self::Cheek => name.contains("cheek"),
            Self::Nose => name.contains("nose"),
            Self::Tongue => name.starts_with("tongue"),
        }
    }
}

/// Display filter for the controller tab (mock's 控制器分组 chips).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CtrlGroup {
    #[default]
    All,
    Brow,
    Nose,
    Mouth,
    Jaw,
}

impl CtrlGroup {
    pub(crate) const ALL: [Self; 5] = [Self::All, Self::Brow, Self::Nose, Self::Mouth, Self::Jaw];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Brow => "眉眼",
            Self::Nose => "鼻部",
            Self::Mouth => "嘴部",
            Self::Jaw => "下颌",
        }
    }

    pub(crate) fn matches(self, name: &str) -> bool {
        match self {
            Self::All => true,
            Self::Brow => [
                "eyeLook",
                "eyeBlink",
                "eyeSquint",
                "eyeWide",
                "eyes",
                "brow",
            ]
            .iter()
            .any(|part| name.contains(part)),
            Self::Nose => name.contains("nose"),
            Self::Mouth => [
                "mouth", "lip", "pucker", "funnel", "dimpler", "cheek", "tongue",
            ]
            .iter()
            .any(|part| name.contains(part)),
            Self::Jaw => name.contains("jaw") || name.contains("chin"),
        }
    }
}

impl StudioPrototype {
    /// Show the face-preview drawer without disturbing the working annotations.
    pub(crate) fn open_face_panel(&mut self, tab: FacePanelTab) {
        self.annotation_expanded = true;
        self.correction.open = false;
        self.preview_open = true;
        self.preview_tab = tab;
        if matches!(tab, FacePanelTab::Shape) {
            // If the renderer is still loading, sync_annotation_state retries after it is ready.
            self.shape_restore_pending = true;
            self.restore_saved_shapes_on_open();
        }
    }

    /// Collapse the drawer and retain the selected tab for the next visit.
    pub(crate) fn close_face_panel(&mut self) {
        self.preview_mesh_pending = None;
        self.annotation_expanded = false;
        self.preview_open = false;
        self.correction.open = false;
    }

    /// Select an expression by its real preset name from the current set.
    /// The preview pose order is neutral first, then the `.face` timeline.
    pub(crate) fn select_face_expression(&mut self, label: &str) {
        self.face_player = None;
        let result = (|| -> Result<()> {
            let mut state = self
                .annotation_overlay
                .lock()
                .map_err(|_| anyhow::anyhow!("预览不可用"))?;
            let file = state.expression_set.file()?;
            let index = file
                .timeline()
                .position(|(_, name, _)| name == label)
                .with_context(|| format!("当前动作集没有表情 {label}"))?;
            let target = index + 1;
            ensure!(
                target < state.preview_count(),
                "请先生成包含该动作集的面部骨架"
            );
            state.control_drag = None;
            state.custom_slider = None;
            state.preview_controls = None;
            state.control_selected = None;
            state.control_hover = None;
            state.preview_index = target;
            state.show_face = true;
            state.touch();
            Ok(())
        })();
        self.annotation_note = result.err().map(|e| format!("{e:#}")).unwrap_or_default();
    }

    /// Toggle the preview face-bone wireframe without touching the skeleton.
    pub(crate) fn toggle_face_bones(&mut self) {
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.show_face_bones = !state.show_face_bones;
            state.touch();
        }
    }

    /// Pick one channel of the active combo as the controller that the panel
    /// axes and viewport handle act on.
    pub(crate) fn select_face_channel(&mut self, name: &str) {
        if let Ok(mut state) = self.annotation_overlay.lock()
            && state.preview_controls.is_some()
        {
            state.control_selected = Some(name.to_owned());
            state.control_hover = None;
            state.touch();
        }
    }

    /// Reset all editable controls and select the neutral pose.
    pub(crate) fn reset_face_controls(&mut self) {
        self.face_player = None;
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.set_shape_mix(Default::default(), None);
            state.control_drag = None;
            state.custom_slider = None;
            state.preview_controls = None;
            state.control_selected = None;
            state.control_hover = None;
            state.preview_index = 0;
            state.show_face = true;
            state.touch();
        }
        self.annotation_note.clear();
    }

    pub(crate) fn set_face_shape_weight(&mut self, name: &str, value: f32) {
        if self.annotation_busy() { return; }
        if let Ok(mut state) = self.annotation_overlay.lock() && !state.saved_shape_sets.is_empty() {
            self.face_player = None;
            state.adjust_shape(name, value);
            return;
        }
        self.face_player = None;
        let result = (|| -> Result<()> {
            let mut state = self
                .annotation_overlay
                .lock()
                .map_err(|_| anyhow::anyhow!("预览不可用"))?;
            ensure!(state.face_preview.is_some(), "请先生成面部骨架");
            let rig = ControlRig::embedded()?;
            let names = preview_channel_names(&state);
            let mut c = match state.preview_controls.clone() {
                Some(c) => c,
                None => {
                    let mut c = Controls::for_set(state.expression_set, &names);
                    if let Some(pose) = state.preview_pose()
                        && pose.label != "neutral"
                    {
                        rig.set(&mut c, &pose.label, 1.)?;
                    }
                    c
                }
            };
            rig.set(&mut c, name, value)?;
            state.preview_controls = Some(c);
            state.custom_slider = None;
            state.control_drag = None;
            state.show_face = true;
            state.touch();
            Ok(())
        })();
        self.annotation_note = result
            .err()
            .map(|e| format!("形态键调整失败 · {e:#}"))
            .unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::ExprCategory;

    #[test]
    fn expression_categories_follow_the_mock() {
        assert!(ExprCategory::All.matches("anything"));
        assert!(ExprCategory::Eyes.matches("eyeBlinkLeft"));
        assert!(ExprCategory::Eyes.matches("eyesLookUp"));
        assert!(ExprCategory::Brow.matches("browInnerUp"));
        assert!(ExprCategory::Jaw.matches("jawOpen"));
        assert!(ExprCategory::Jaw.matches("chinRaiser"));
        assert!(ExprCategory::Mouth.matches("mouthSmileLeft"));
        assert!(ExprCategory::Mouth.matches("lipPressor"));
        assert!(ExprCategory::Cheek.matches("cheekPuffL"));
        assert!(ExprCategory::Nose.matches("noseSneerLeft"));
        assert!(ExprCategory::Tongue.matches("tongueOut"));
        assert!(!ExprCategory::Mouth.matches("jawOpen"));
    }

    #[test]
    fn controller_groups_follow_the_mock() {
        use super::CtrlGroup;
        assert!(CtrlGroup::All.matches("jawOpen"));
        assert!(CtrlGroup::Brow.matches("eyeBlinkLeft"));
        assert!(CtrlGroup::Brow.matches("browInnerUp"));
        assert!(CtrlGroup::Nose.matches("noseSneerLeft"));
        assert!(CtrlGroup::Mouth.matches("mouthPucker"));
        assert!(CtrlGroup::Mouth.matches("cheekPuff"));
        assert!(CtrlGroup::Jaw.matches("jawOpen"));
        assert!(!CtrlGroup::Jaw.matches("mouthPucker"));
    }
}
