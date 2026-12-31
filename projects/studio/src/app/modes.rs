//! Shared mode transitions for the toolbar, GPUI and native viewport.
use super::{AppMode, StudioPrototype};

impl AppMode {
    pub(crate) const ALL: [Self; 3] = [Self::Edit, Self::Pose, Self::Annotate];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Edit => "编辑模式",
            Self::Pose => "姿态模式",
            Self::Annotate => "标注模式",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Edit => Self::Pose,
            Self::Pose => Self::Annotate,
            Self::Annotate => Self::Edit,
        }
    }
}

fn plain_tab(key: &str, modified: bool) -> bool {
    !modified && (key == "\t" || key.eq_ignore_ascii_case("tab"))
}

impl StudioPrototype {
    pub(crate) fn mode_key(&mut self, key: &str, modified: bool, held: bool) -> bool {
        if !plain_tab(key, modified) || self.model_picker_open {
            return false;
        }
        if !held {
            self.enter_app_mode(self.app_mode.next());
        }
        true
    }

    pub(crate) fn enter_app_mode(&mut self, mode: AppMode) {
        if self.partition.is_some() {
            self.status = "请先关闭身体分区工具，确认或放弃草稿".into();
            self.mode_menu_open=false;
            return;
        }
        self.mode_menu_open = false;
        self.light_menu_open = false;
        if self.app_mode == mode {
            if mode == AppMode::Annotate {
                // Entering annotation mode starts collapsed on the rail; panels
                // open from the rail icons.
                self.annotation_expanded = false;
                self.preview_open = false;
                self.preview_mesh_pending = None;
                self.correction.open = false;
            }
            if mode == AppMode::Pose {
                self.pose_panel_expanded = false;
                self.evaluate_neutral_pose();
            }
            return;
        }
        if self.sculpt_camera.is_some() || self.bake_confirm || self.bake_rx.is_some() {
            self.status = "请先结束雕刻或烘焙，再切换模式".into();
            return;
        }
        if self.model_open_rx.is_some() || self.model_picker_open || self.dialog_pending() {
            return;
        }
        if mode == AppMode::Annotate && (self.auto_detect_rx.is_some() || self.bottom.running) {
            let stage = self
                .auto_detect_progress
                .as_deref()
                .unwrap_or("正在准备识别");
            self.status =
                format!("自动识别进行中：{stage}。请等待右下角进度结束，再切换到标注模式。");
            self.project_alert
                .get_or_insert_with(|| self.status.clone());
            return;
        }
        if self.annotation_adjust_active {
            if self.annotation_busy() {
                return;
            }
            self.cancel_annotation_drag();
            if self.annotation_dirty() || self.hand_editor_active() {
                self.annotation_adjust_active = false;
                self.annotation_suspended = true;
                self.annotation_expanded = false;
            } else {
                self.finish_adjustment();
            }
        }
        self.cancel_pose_modal();
        // 离开编辑模式时收起权重涂抹：面板、圆圈与进行中的一笔都不该跨模式残留。
        if self.app_mode != mode && self.weight_brush.open {
            self.weight_brush.open = false;
            self.end_weight_drag();
        }
        self.app_mode = mode;
        self.pose_selected = None;
        self.pose_hover = None;
        self.pose_modal = None;
        self.pose_msg = None;
        self.drag_origin = None;
        self.pending_pick = None;
        self.set_selected(None);
        if mode == AppMode::Annotate {
            if std::mem::take(&mut self.annotation_suspended) {
                self.annotation_adjust_active = true;
            } else {
                self.begin_adjustment();
            }
            self.annotation_expanded = false;
            // Do not restore a previously open face-preview panel on mode entry.
            self.preview_open = false;
            self.preview_mesh_pending = None;
            self.correction.open = false;
        }
        if mode == AppMode::Pose {
            self.pose_panel_expanded = false;
            self.evaluate_neutral_pose();
        }
    }

    fn evaluate_neutral_pose(&mut self) {
        let Some(rig) = self.shared_rig.get() else { return };
        let Ok(mut pose) = self.pose.lock() else { return };
        if *pose == crate::pose::PoseState::rest(pose.angles.len()) {
            pose.reset_arp_controls(&rig.bind);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AppMode, plain_tab};
    #[test]
    fn mode_menu_and_tab_cycle_agree() {
        let mut mode = AppMode::Edit;
        for expected in AppMode::ALL {
            assert_eq!(mode, expected);
            mode = mode.next();
        }
        assert_eq!(mode, AppMode::Edit);
        assert!(plain_tab("tab", false) && plain_tab("\t", false));
        assert!(!plain_tab("tab", true) && !plain_tab("t", false));
    }
}
