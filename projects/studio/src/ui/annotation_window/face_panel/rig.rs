//! 骨架 tab: generate/regenerate the face rig preview and show real binding
//! diagnostics. Actions that were not migrated stay disabled on purpose.
use super::*;
use crate::app::{StudioPrototype, parts::PartEntry};
use crate::ui::palette;
use gpui_kit::prelude::FluentBuilder;
use model_core::face::{control_rig::ControlRig, parts::PartKind};

pub(super) fn pane(app: &StudioPrototype, cx: &Cx) -> Div {
    let state = app.annotation_state();
    let busy = app.annotation_busy();
    let has_skeleton = state.face_preview.is_some();
    let set = state.expression_set;
    let bones = ControlRig::embedded().map_or(0, |rig| rig.bones.len());

    let skeleton = section("面部骨架", Some("仅显示变形骨".into()))
        .child(hstack(vec![
            accent_if(
                !(busy || has_skeleton),
                btn("rig-generate", "生成面部骨架")
                    .tooltip("按当前面部标注生成面骨和表情姿态")
                    .disabled(busy || has_skeleton)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.request_face_preview(false, None);
                        cx.notify();
                    })),
            )
            .into_any_element(),
            btn("rig-regenerate", "重新生成")
                .tooltip("重新计算当前动作集的面部骨架预览")
                .disabled(busy || !has_skeleton)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_face_preview(false, Some(set));
                    cx.notify();
                }))
                .into_any_element(),
        ]))
        .child(hstack(vec![
            btn("rig-show-bones", "显示骨骼")
                .tooltip("切换视口面部骨架线框显示")
                .when(has_skeleton && state.show_face_bones, |b| {
                    b.bg(palette::toggle_on())
                        .border_color(palette::toggle_on_border())
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_face_bones();
                    cx.notify();
                }))
                .into_any_element(),
            btn("rig-bone-groups", "骨骼分类")
                .disabled(true)
                .tooltip("骨骼分类显示尚未迁移")
                .into_any_element(),
        ]));

    let structure = section("骨架结构", Some(format!("{bones} 骨")))
        .child(note(
            cx,
            format!("FaceIt Control Rig 1.7 · {bones} 骨（含 12 根动态滑块骨）· 52 个驱动"),
            true,
        ))
        .child(note(
            cx,
            "当前为经典模板拟合结果；不修改身体 60 骨契约。",
            true,
        ));

    let binding = section("面部部件绑定", None)
        .child(note(cx, "生成形态键时自动计算面部骨架和蒙皮权重。", true))
        .child(
            btn("rig-shapes", "选择表情集")
                .disabled(app.annotation_busy())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_face_panel(FacePanelTab::Shape);
                    cx.notify();
                })),
        );

    let entries = app.part_entries();
    let parts = section("部件状态", Some("8 类".into()))
        .child(part_line(
            "主体头部",
            part_status(app, &entries, &[PartKind::Body]),
        ))
        .child(part_line(
            "左右眼球",
            part_status(app, &entries, &[PartKind::EyeLeft, PartKind::EyeRight]),
        ))
        .child(part_line(
            "上牙 / 下牙",
            part_status(app, &entries, &[PartKind::TeethUpper, PartKind::TeethLower]),
        ))
        .child(part_line(
            "舌头",
            part_status(app, &entries, &[PartKind::Tongue]),
        ))
        .child(part_line(
            "眼球附属部件",
            part_status(
                app,
                &entries,
                &[PartKind::EyeOtherLeft, PartKind::EyeOtherRight],
            ),
        ))
        .child(part_line(
            "睫毛",
            part_status(app, &entries, &[PartKind::Lash]),
        ))
        .child(part_line(
            "面部毛发",
            part_status(app, &entries, &[PartKind::FacialHair]),
        ))
        .child(part_line(
            "刚性附件",
            part_status(app, &entries, &[PartKind::Rigid]),
        ));

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(skeleton)
        .child(structure)
        .child(binding)
        .child(parts)
}

fn matches_targets(entry: &PartEntry, targets: &[PartKind]) -> bool {
    targets.iter().any(|target| entry.matches(*target))
}

fn part_status(
    app: &StudioPrototype,
    entries: &[PartEntry],
    targets: &[PartKind],
) -> (&'static str, Hsla) {
    let matched: Vec<&PartEntry> = entries
        .iter()
        .filter(|entry| matches_targets(entry, targets))
        .collect();
    if matched.is_empty() {
        return ("未指定", palette::muted());
    }
    let pending = app.part_pending.keys().any(|(node, _)| {
        entries
            .iter()
            .any(|entry| matches_targets(entry, targets) && &entry.name == node)
    });
    if pending {
        ("待保存", palette::warning())
    } else if matched.iter().all(|entry| entry.confirmed) {
        ("已指定", palette::success())
    } else {
        ("待确认", palette::warning())
    }
}

fn part_line(label: &'static str, (status, color): (&'static str, Hsla)) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(palette::text::DETAIL))
        .text_color(palette::fg())
        .child(label)
        .child(div().flex_1())
        .child(
            div()
                .text_size(px(palette::text::DETAIL))
                .text_color(color)
                .child(status),
        )
        .into_any_element()
}
