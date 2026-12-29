//! 标注页只提交自己负责的标记和部件。
use super::{AnnotationSet, Context, StudioPrototype};
use crate::annotation::AnnotationPoint;
use model_core::arp::attachments::{Editor, Mode, Plan};

pub(super) fn merge_page(dst: &mut Vec<AnnotationPoint>, src: &[AnnotationPoint], face: bool) {
    let belongs = |p: &AnnotationPoint| (p.set == AnnotationSet::Face) == face;
    dst.retain(|p| !belongs(p));
    let at = if face { dst.len() } else { 0 };
    dst.splice(at..at, src.iter().filter(|p| belongs(p)).cloned());
}

impl StudioPrototype {
    pub(crate) fn switch_binding_tab(&mut self, face: bool) {
        if self.binding_face_tab == face || self.annotation_busy() || self.hand_editor_active() {
            return;
        }
        self.cancel_annotation_drag();
        self.stop_annotation_flash();
        self.part_menu_open = None;
        self.close_binding_prompt = false;
        self.annotation_note.clear();
        if let Ok(mut state) = self.annotation_overlay.lock() {
            if self.binding_face_tab {
                self.binding_eyes[2] = state.show_face;
            } else {
                self.binding_eyes[0] = state.show_body;
                self.binding_eyes[1] = state.show_fingers;
            }
            state.show_body = !face && self.binding_eyes[0];
            state.show_fingers = !face && self.binding_eyes[1];
            state.show_face = face && self.binding_eyes[2];
            state.selected = None;
            state.hover = None;
            state.touch();
        }
        self.binding_face_tab = face;
    }

    pub(crate) fn init_body_editor(&self) {
        let Some(rig) = self.shared_rig.get() else {
            return;
        };
        let mut cache = self.body_attachments.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|e| e.path != rig.model_path || e.plan.signature != rig.part_signature)
        {
            *cache = Some(Editor::load(
                &rig.model_path,
                &rig.part_signature,
                &rig.part_classifications,
            ));
        }
    }

    pub(super) fn pending_attachments(&self) -> Option<Plan> {
        let cache = self.body_attachments.borrow();
        let ed = cache.as_ref()?;
        (ed.plan != ed.confirmed
            && self
                .shared_rig
                .get()
                .is_some_and(|r| r.model_path == ed.path && r.part_signature == ed.plan.signature))
        .then(|| ed.plan.clone())
    }
    pub(super) fn validate_attachments(&self, plan: &Plan) -> anyhow::Result<()> {
        let rig = self
            .shared_rig
            .get()
            .ok_or_else(|| anyhow::anyhow!("身体尚未加载"))?;
        plan.validate(&rig.part_signature, &rig.part_classifications)?;
        for mode in plan.selected.values() {
            if let Mode::Rigid(name) = mode {
                anyhow::ensure!(
                    rig.skeleton
                        .bones
                        .iter()
                        .any(|b| b.deform && b.name == *name),
                    "请为固定部件选择有效的跟随骨骼"
                );
            }
        }
        plan.save(&rig.model_path, true)
    }
    pub(crate) fn binding_dirty(&self, face: bool) -> bool {
        let [body, facial, left, right] = self
            .annotation_overlay
            .lock()
            .map(|s| self.changed_groups(&s.points))
            .unwrap_or_default();
        if face {
            facial || !self.part_pending.is_empty()
        } else {
            body || left || right || self.hand_notes.dirty || self.pending_attachments().is_some()
        }
    }
    pub(super) fn finish_page(&mut self, face: bool, saved: bool) -> bool {
        if face {
            self.discard_part_draft();
            self.face_draft = None;
            self.detection_labels[1].clear();
        } else {
            if self.pending_attachments().is_some()
                && let Some(ed) = self.body_attachments.borrow_mut().as_mut()
            {
                if saved {
                    ed.confirmed = ed.plan.clone();
                    ed.note = "身体部件绑定已应用".into();
                } else {
                    if let Err(err) = ed.confirmed.save(&ed.path, true) {
                        self.annotation_note = format!("无法恢复身体部件草稿：{err:#}");
                        return false;
                    }
                    ed.plan = ed.confirmed.clone();
                    ed.note = "已恢复原绑定".into();
                }
                ed.menu = None;
            }
            self.detection_labels[2..].fill(String::new());
            self.load_annotation_metadata();
        }
        self.annotation_drag = None;
        self.annotation_flash = None;
        self.correction.clear_report();
        if let Ok(mut state) = self.annotation_overlay.lock() {
            if let Some(base) = &mut self.annotation_saved {
                if saved {
                    merge_page(base, &state.points, face);
                } else {
                    merge_page(&mut state.points, base, face);
                }
            }
            if face {
                state.face_available = state.points.iter().any(|p| p.set == AnnotationSet::Face);
            }
            state.hover = None;
            state.selected = None;
            state.flash = None;
            state.touch();
        }
        self.history.clear_annotations();
        self.record_annotations();
        self.refresh_diagnostics();
        true
    }
    pub(crate) fn discard_binding_tabs(&mut self, cx: &mut Context<Self>) {
        if self.annotation_busy() {
            return;
        }
        self.cancel_annotation_drag();
        self.close_binding_prompt = false;
        if self.finish_page(false, false) && self.finish_page(true, false) {
            self.annotation_expanded = false;
            self.annotation_note.clear();
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{AnnotationSet, merge_page};
    #[test]
    fn save_and_discard_preserve_other_page_even_when_points_are_added() {
        let mut face =
            crate::annotation::face_annotation_points(&crate::faceit_landmarks::map(&[]))[0]
                .clone();
        let mut body = face.clone();
        body.set = AnnotationSet::Body;
        let mut base = vec![body.clone()];
        body.position = glam::Vec3::Y;
        let mut draft = vec![body.clone(), face.clone()];
        merge_page(&mut base, &draft, false);
        assert_eq!(base, vec![body.clone()]);
        merge_page(&mut base, &draft, true);
        face.position = glam::Vec3::Z;
        draft[1] = face.clone();
        draft[0].position = glam::Vec3::X;
        merge_page(&mut draft, &base, false);
        assert_eq!(draft, vec![body, face]);
        merge_page(&mut draft, &[], true);
        assert_eq!(draft.len(), 1);
    }
}
