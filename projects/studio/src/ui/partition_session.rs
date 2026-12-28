//! Shared keyboard routing, scene visibility and explicit draft confirmation.
use super::*;
use crate::render::service::SharedRig;

pub(crate) fn key_up(s: &mut StudioPrototype, ev: &KeyUpEvent) {
    release_key(s, &ev.keystroke.key);
}
pub(crate) fn release_key(s: &mut StudioPrototype, key: &str) {
    if let Some(w) = s.partition.as_mut() {
        match key.to_ascii_lowercase().as_str() {
            "s" => {
                w.gesture.held = false;
                w.trace_input("gpui-s-up");
            }
            key @ ("g" | "r") if w.gesture.transform == Some(key == "r") => {
                w.gesture.transform = None
            }
            _ => {}
        }
    }
}
pub(crate) fn key_down(s: &mut StudioPrototype, ev: &KeyDownEvent, cx: &mut Cx) {
    let k = &ev.keystroke;
    press_key(
        s,
        &k.key,
        ev.is_held,
        k.modifiers.control,
        k.modifiers.shift,
        k.modifiers.alt,
        cx,
    );
}
pub(crate) fn press_key(
    s: &mut StudioPrototype,
    key: &str,
    held: bool,
    control: bool,
    shift: bool,
    alt: bool,
    cx: &mut Cx,
) {
    if s.model_open_rx.is_some()
        || s.partition
            .as_ref()
            .is_none_or(|w| w.prompt != 0 || w.recognizing.is_some())
    {
        return;
    }

    if let Some(w) = s.partition.as_mut() {
        if held && matches!(key, "s" | "r" | "g" | "x") || w.last.is_some() && key != "escape" {
            return;
        }
        if control && key == "z" && w.controls.edit.is_none() {
            w.undo(shift);
        } else if !control && !alt {
            w.ring_key(key);
        }
        cx.notify();
    }
}
impl Workspace {
    pub(crate) fn for_edit(path: &Path, rig: Option<&SharedRig>) -> Result<Self> {
        let mut w = Self::create(path, true, rig.is_none())?
            .ok_or_else(|| anyhow::anyhow!("无法建立分区草稿"))?;
        if let Some(rig) = rig {
            let (body, bits) = rig.partition_source.as_ref();
            anyhow::ensure!(body.len() == w.e.parts.len(), "对象已变化，请重新打开模型");
            if !w.e.record.body.contains(&true) {
                w.e.record.body.clone_from(body);
                w.select_body();
                let mut labels = bits.iter();
                for (i, &owner) in w.e.owner.iter().enumerate() {
                    if body[owner] {
                        let bit = labels
                            .next()
                            .ok_or_else(|| anyhow::anyhow!("分区数据长度不匹配"))?;
                        w.e.record.labels[i] = BodyRegion::ROWS
                            .iter()
                            .position(|(r, _)| r.bit() == *bit)
                            .map_or(0, |x| x as u8 + 1);
                    }
                }
                anyhow::ensure!(labels.next().is_none(), "分区顶点映射不一致");
                w.e.note = "已载入当前自动分区，可直接校正".into();
            }
            anyhow::ensure!(
                &w.e.record.body == body,
                "草稿与当前身体归属不同，请先检查模型记录"
            );
            w.center = Vec3::new(rig.center.x, -rig.center.z, rig.center.y);
            w.span = (rig.radius * 2.).max(0.001);
        }
        Ok(w)
    }
    pub(crate) fn import_visibility(
        &mut self,
        hidden: &std::collections::HashSet<String>,
        regions: u32,
    ) {
        for (i, p) in self.e.parts.iter().enumerate() {
            self.visible[i] = !hidden.contains(&p.node);
        }
        self.hidden_regions = regions;
    }
    pub(crate) fn filename(&self) -> String {
        self.e
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    pub(crate) fn binding_error(&mut self, text: &str) {
        self.e.note = text.to_owned();
        self.prompt = 0;
    }
    pub(super) fn region_hidden(&self, i: usize) -> bool {
        let label = self.e.record.labels[i];
        self.e.selected(i)
            && label > 0
            && self.hidden_regions & BodyRegion::ROWS[label as usize - 1].0.bit() != 0
    }
}
pub(super) fn region_eye(w: &Workspace, id: u8, cx: &Cx) -> AnyElement {
    let bit = BodyRegion::ROWS[id as usize - 1].0.bit();
    let toggle = move |s: &mut StudioPrototype, solo: bool, cx: &mut Cx| {
        s.region_eye(bit, solo);
        cx.notify();
    };
    crate::ui::widgets::eye_button("draft-region", &id.to_string(), w.hidden_regions & bit != 0)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| toggle(s, e.modifiers.shift, cx)),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |s, _, _, cx| toggle(s, true, cx)),
        )
        .into_any_element()
}

pub(super) fn message(text: &'static str) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(palette::bg())
        .text_color(palette::fg())
        .child(text)
        .into_any_element()
}

pub(super) fn action(cx: &Cx, text: &'static str, kind: u8) -> AnyElement {
    div()
        .id(text)
        .rounded_md()
        .px_2()
        .py_1()
        .cursor_pointer()
        .bg(if kind == 3 || kind == 6 {
            palette::accent()
        } else {
            palette::control()
        })
        .child(text)
        .on_click(cx.listener(move |s, _, window, cx| {
            let Some(w) = s.partition.as_mut() else {
                return;
            };
            if w.recognizing.is_some() || s.model_open_rx.is_some() {
                return;
            }
            w.finish(false);
            match kind {
                4 => {
                    w.prompt = 0;
                    start_recognition(s, cx);
                }
                5 => {
                    if let Some(old) = w.image.take() {
                        let _ = window.drop_image(old);
                    }
                    s.close_partition();
                }
                6 => {
                    let path = w.e.path.clone();
                    let record = w.e.record.clone();
                    w.prompt = 0;
                    s.request_binding(path, Some(record), cx);
                }
                3 => {
                    let counts = w.counts();
                    if !w.e.record.body.contains(&true) || counts[0] > 0 {
                        w.e.note = "请完成全部身体顶点的分区".into();
                    } else {
                        w.warning = counts[1..].contains(&0);
                        w.prompt = 3;
                    }
                }
                2 if !w.edits.can_undo() => {
                    if let Some(old) = w.image.take() {
                        let _ = window.drop_image(old);
                    }
                    s.close_partition();
                }
                _ => w.prompt = kind,
            }
            cx.notify();
        }))
        .into_any_element()
}

pub(super) fn prompt(s: &StudioPrototype, cx: &Cx) -> AnyElement {
    let w = s.partition.as_ref().unwrap();
    let (text, label, next) = match w.prompt {
        1 => (
            "重新识别将替换当前身体分区。可撤销，确认重算前不会覆盖正式数据。",
            "重新识别",
            4,
        ),
        2 => (
            "身体分区存在未确认的修改。放弃后将恢复原有绑定。",
            "放弃修改",
            5,
        ),
        _ => (
            "将重新计算绑定，保留已保存的人工标注。骨架与手绘权重可能改变，提交前将备份原分区和当前权重。",
            "确认重算",
            6,
        ),
    };
    let mut card = div()
        .w(px(448.))
        .bg(palette::panel())
        .rounded_lg()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .child(text);
    if w.prompt == 3 && w.warning {
        card = card.child("部分区域为空，请确认模型确实缺少对应部位。");
    }
    let mut actions = row()
        .child(action(cx, "继续编辑", 0))
        .child(action(cx, label, next));
    if w.prompt == 2 {
        actions = actions.child(action(cx, "确认并重新计算绑定", 3));
    }
    div()
        .size_full()
        .bg(palette::bg())
        .text_color(palette::fg())
        .flex()
        .items_center()
        .justify_center()
        .child(card.child(actions))
        .into_any_element()
}
