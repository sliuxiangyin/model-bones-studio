//! 面部部件绑定；选择器列出全部来源，未分配对象不另建分组。
use super::palette;
use crate::app::{StudioPrototype, parts::PartEntry};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
    },
    *,
};
use model_core::face::parts::PartKind::{self, *};

use model_core::loader::MeshLayout;
#[path = "face_locators.rs"]
pub(super) mod face_locators;

type Target = (PartKind, &'static str);
const GROUPS: [(PartKind, &str, &[Target]); 8] = [
    (Body, "面部主体", &[(Body, "主体")]),
    (Eyeball, "眼球", &[(EyeLeft, "左眼"), (EyeRight, "右眼")]),
    (
        TeethUpper,
        "牙齿、牙床",
        &[(TeethUpper, "上牙"), (TeethLower, "下牙")],
    ),
    (
        EyeOtherLeft,
        "眼球附属部件",
        &[(EyeOtherLeft, "左眼附件"), (EyeOtherRight, "右眼附件")],
    ),
    (Lash, "睫毛", &[(Lash, "睫毛")]),
    (FacialHair, "面部毛发", &[(FacialHair, "眉毛、胡须")]),
    (Rigid, "刚性附件", &[(Rigid, "不参与变形")]),
    (Tongue, "舌头", &[(Tongue, "舌头")]),
];

/// One group row per object, even for a mesh spanning both eyes.
fn group_members<'a>(entries: &'a [PartEntry], targets: &[Target]) -> Vec<&'a PartEntry> {
    entries
        .iter()
        .filter(|e| targets.iter().any(|(target, _)| e.matches(*target)))
        .collect()
}

pub(super) fn part_groups(
    this: &StudioPrototype,
    cx: &Context<StudioPrototype>,
) -> Vec<AnyElement> {
    let entries = this.part_entries();
    let shapes = this.shapes_owner().and_then(|id| {
        let rig = this.shared_rig.get()?;
        let owner = &rig.components.get(id as usize)?.name;
        let count = this.morph_names.lock().ok()?.len();
        (count > 0).then(|| (owner.clone(), count))
    });
    let settings = this.face_options();
    let mut panels: Vec<AnyElement> = GROUPS
        .iter()
        .map(|&(group, label, targets)| {
            let open = this.part_groups_open.contains(&group);
            let members = group_members(&entries, targets);
            let count = members.iter().filter(|e| e.confirmed).count()
                + settings
                    .regions
                    .iter()
                    .filter(|r| targets.iter().any(|(k, _)| k.label() == r.kind))
                    .count();
            let pending = members.iter().any(|e| !e.confirmed);
            let mut rows = Vec::new();
            if open {
                let layout = match group {
                    Eyeball => Some(settings.eyes),
                    TeethUpper => Some(settings.teeth),
                    _ => None,
                };
                if let Some(layout) = layout {
                    let mut row = div().flex().items_center().gap_1();
                    for (mode, text) in [
                        (MeshLayout::Auto, "自动识别"),
                        (MeshLayout::Combined, "合并网格"),
                        (MeshLayout::Separate, "独立网格"),
                    ] {
                        row = row.child(
                            option(
                                format!("layout:{group:?}:{mode:?}"),
                                text,
                                layout == mode,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    let mut o = app.face_options();
                                    if group == Eyeball {
                                        o.eyes = mode
                                    } else {
                                        o.teeth = mode
                                    }
                                    app.set_face_options(o, cx)
                                },
                            )),
                        );
                    }
                    rows.push(row.into_any_element());
                }
                let combined = layout == Some(MeshLayout::Combined);
                let mut shown = std::collections::HashSet::new();
                for &(target, name) in targets {
                    for &entry in members.iter().filter(|e| e.matches(target)) {
                        let paired =
                            targets.len() == 2 && targets.iter().all(|(t, _)| entry.matches(*t));
                        if paired && target == targets[1].0 {
                            continue;
                        }
                        let morphs = shapes
                            .as_ref()
                            .filter(|(node, _)| target == Body && node == &entry.name)
                            .map(|(_, n)| *n);
                        let mut actions = Vec::new();
                        for &(slot, _) in targets {
                            if !combined && entry.matches(slot) && shown.insert(slot) {
                                actions.push(picker_button(
                                    slot,
                                    this.part_picker_open(slot),
                                    false,
                                    paired,
                                    cx,
                                ));
                            }
                        }
                        let slot = if !paired {
                            (target, name)
                        } else if group == Eyeball {
                            (Eyeball, "双眼")
                        } else {
                            (Teeth, "牙齿")
                        };
                        rows.push(object_row(slot, entry, morphs, actions, cx));
                    }
                }
                if combined && group == TeethUpper {
                    rows.push(
                        div()
                            .text_size(px(palette::text::DETAIL))
                            .text_color(palette::muted())
                            .child("先指定合并网格，再分别指定上下牙区域")
                            .into_any_element(),
                    );
                }
                for (i, r) in settings.regions.iter().enumerate() {
                    if !targets.iter().any(|(k, _)| k.label() == r.kind) {
                        continue;
                    }
                    let name = entries
                        .iter()
                        .find(|e| e.node_id == r.node)
                        .map(|e| e.name.as_str())
                        .unwrap_or("未知");
                    let label = targets.iter().find(|(k, _)| k.label() == r.kind).unwrap().1;
                    rows.push(
                        chip(cx)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("{label} · {name}")),
                            )
                            .child(
                                div()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_size(px(palette::text::COUNT))
                                    .text_color(palette::muted())
                                    .child(format!("{} 点", r.vertices.len())),
                            )
                            .child(
                                Button::new(format!("unassign:{i}"))
                                    .ghost()
                                    .xsmall()
                                    .text_size(px(palette::text::DETAIL))
                                    .label("×")
                                    .tooltip("清除此局部指定")
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        let mut o = app.face_options();
                                        if i < o.regions.len() {
                                            o.regions.remove(i);
                                            app.set_face_options(o, cx);
                                        }
                                    })),
                            )
                            .into_any_element(),
                    );
                }
                let slots: &[Target] = if combined {
                    if group == Eyeball {
                        &[(Eyeball, "双眼"), (EyeLeft, "左眼"), (EyeRight, "右眼")]
                    } else {
                        &[
                            (Teeth, "上下牙"),
                            (TeethUpper, "上牙"),
                            (TeethLower, "下牙"),
                        ]
                    }
                } else {
                    targets
                };
                for &(target, name) in slots {
                    let picking = this.part_picker_open(target);
                    if !shown.contains(&target) {
                        rows.push(
                            chip(cx)
                                .text_color(palette::muted())
                                .child(div().flex_1().child(if combined {
                                    if matches!(target, Teeth | Eyeball) {
                                        format!("指定{name}网格")
                                    } else {
                                        format!("指定{name}区域")
                                    }
                                } else {
                                    format!("{name} · 未找到")
                                }))
                                .child(picker_button(target, picking, true, false, cx))
                                .into_any_element(),
                        );
                    }
                    if picking {
                        let active = this.part_menu_open.as_ref().map_or(0, |(_, m)| *m);
                        let mut modes = div().flex().gap_1().flex_wrap();
                        for (mode, label) in
                            [(1, "拾取对象"), (2, "连通区域"), (3, "三角面"), (4, "顶点")]
                        {
                            if combined && mode == 1 && !matches!(target, Teeth | Eyeball) {
                                continue;
                            }
                            if mode > 1 && matches!(target, Body | Eyeball | Teeth) {
                                continue;
                            }
                            modes = modes.child(
                                option(
                                    format!("pick:{target:?}:{mode}"),
                                    label,
                                    mode == active,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        app.part_menu_open = Some((
                                            target.label().into(),
                                            if active == mode { 0 } else { mode },
                                        ));
                                        cx.notify();
                                    },
                                )),
                            );
                        }
                        if combined
                            && matches!(target, TeethUpper | TeethLower)
                            && members.len() == 1
                            && members[0].kind == Teeth
                        {
                            let node = members[0].node_id;
                            let other = if target == TeethUpper {
                                TeethLower
                            } else {
                                TeethUpper
                            };
                            if settings
                                .regions
                                .iter()
                                .any(|r| r.node == node && r.kind == other.label())
                            {
                                modes = modes.child(
                                    Button::new(format!("rest:{target:?}"))
                                        .xsmall()
                                        .text_size(px(palette::text::DETAIL))
                                        .label(format!("剩余指定为{name}"))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.remaining_teeth(node, target, cx)
                                        })),
                                );
                            }
                        }
                        rows.push(modes.into_any_element());
                        if active > 0 {
                            rows.push(
                                div()
                                    .text_size(px(palette::text::DETAIL))
                                    .text_color(palette::muted())
                                    .child("请在静止模型上单击，重复点按钮可取消")
                                    .into_any_element(),
                            );
                        }
                        if !combined || matches!(target, Teeth | Eyeball) {
                            rows.extend(entries.iter().map(|e| choice_row(target, e, cx)));
                        }
                    }
                }
            }
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .child(group_header((group, label), open, count, pending, cx))
                .children(open.then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_1()
                        .pt_1()
                        .pb_1()
                        .children(rows)
                }))
                .into_any_element()
        })
        .collect();
    panels.insert(
        0,
        Button::new("face-detect-again")
            .ghost()
            .xsmall()
            .text_size(px(palette::text::DETAIL))
            .label("保存时重新识别未指定部件")
            .tooltip("保留人工指定和局部顶点组")
            .on_click(cx.listener(|app, _, _, cx| app.refresh_face_parts(cx)))
            .into_any_element(),
    );
    let mut choices = div().flex().gap_1();
    for (auto, text) in [(false, "跟随面部皮肤"), (true, "独立自动绑定")] {
        choices = choices.child(
            option(
                format!("attachment:{auto}"),
                text,
                settings.auto_weights == auto,
                cx,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                let mut o = app.face_options();
                o.auto_weights = auto;
                app.set_face_options(o, cx)
            })),
        );
    }
    panels.push(
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .pt_2()
            .child(super::widgets::panel_heading("附件绑定方式"))
            .child(choices)
            .child(
                div()
                    .text_size(px(palette::text::DETAIL))
                    .line_height(px(palette::text::DETAIL * 1.4))
                    .text_color(palette::muted())
                    .child(if settings.auto_weights {
                        "AUTO · 睫毛和面部毛发独立计算权重"
                    } else {
                        "TRANSFER · 睫毛和面部毛发沿用附近皮肤权重"
                    }),
            )
            .into_any_element(),
    );
    panels
}
fn option(id: String, text: &'static str, selected: bool, cx: &Context<StudioPrototype>) -> Button {
    let b = Button::new(id)
        .xsmall()
        .text_size(px(palette::text::DETAIL))
        .label(text);
    if selected {
        b.bg(cx.theme().accent)
            .text_color(cx.theme().accent_foreground)
    } else {
        b.ghost()
    }
}
fn group_header(
    (group, label): Target,
    open: bool,
    count: usize,
    pending: bool,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();
    let summary = if pending {
        "待确认".to_owned()
    } else if count == 0 {
        "未找到".to_owned()
    } else {
        format!("{count} 项")
    };
    div()
        .id(SharedString::from(format!("part-group:{group:?}")))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .min_h(px(34.))
        .border_1()
        .border_color(theme.border)
        .rounded_lg()
        .bg(theme.secondary)
        .hover(|s| s.bg(theme.list_hover))
        .cursor_pointer()
        .child(
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .with_size(px(12.))
            .text_color(palette::muted()),
        )
        .child(super::widgets::panel_heading(label).flex_1())
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(palette::text::COUNT))
                .font_family(theme.mono_font_family.clone())
                .text_color(if pending {
                    palette::warning()
                } else {
                    palette::muted()
                })
                .child(summary),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_part_group(group, cx)))
        .into_any_element()
}

fn chip(cx: &Context<StudioPrototype>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(26.))
        .pl_4()
        .pr_2()
        .rounded_md()
        .text_size(px(palette::text::ROW))
        .text_color(palette::fg())
        .hover(|s| s.bg(cx.theme().list_hover))
}

fn picker_button(
    target: PartKind,
    open: bool,
    missing: bool,
    paired: bool,
    cx: &Context<StudioPrototype>,
) -> Button {
    let (glyph, hint) = if open {
        ("−", "收起")
    } else if missing {
        ("+", "选择")
    } else if matches!(
        target,
        Body | Lash | Rigid | FacialHair | EyeOtherLeft | EyeOtherRight
    ) {
        ("+", "添加")
    } else {
        ("↔", "更换")
    };
    let glyph = if paired && !open {
        match target {
            EyeLeft => "左",
            EyeRight => "右",
            TeethUpper => "上",
            TeethLower => "下",
            _ => glyph,
        }
    } else {
        glyph
    };
    Button::new(format!("choose:{target:?}"))
        .ghost()
        .xsmall()
        .text_size(px(palette::text::DETAIL))
        .size(px(18.))
        .label(glyph)
        .tooltip(format!(
            "{hint}{}",
            match target {
                EyeLeft => "左眼",
                EyeRight => "右眼",
                TeethUpper => "上牙",
                TeethLower => "下牙",
                Body => "主体",
                EyeOtherLeft => "左眼附件",
                EyeOtherRight => "右眼附件",
                Eyeball => "双眼",
                Teeth => "上下牙",
                FacialHair => "面部毛发",
                Lash => "睫毛",
                Rigid => "刚性附件",
                _ => "舌头",
            }
        ))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_part_picker(target, cx)))
}

fn object_row(
    (target, name): Target,
    entry: &PartEntry,
    morphs: Option<usize>,
    actions: Vec<Button>,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();
    let node_id = entry.node_id;
    let remove = entry.confirmed;
    let group = SharedString::from(format!("part:{target:?}:{node_id}"));
    let hint = if remove {
        if entry.manual {
            "解除人工指定"
        } else {
            "解除绑定"
        }
    } else {
        "确认绑定"
    };
    chip(cx)
        .id(SharedString::from(format!("focus:{target:?}:{node_id}")))
        .cursor_pointer()
        .on_click(cx.listener({
            let name = entry.name.clone();
            move |app, _, _, cx| {
                let id = app
                    .shared_rig
                    .get()
                    .and_then(|r| r.components.iter().position(|c| c.name == name));
                app.set_selected_part(id.map(|v| v as u32));
                cx.notify();
            }
        }))
        .group(group.clone())
        .children(
            (matches!(
                target,
                Eyeball
                    | EyeLeft
                    | EyeRight
                    | EyeOtherLeft
                    | EyeOtherRight
                    | TeethUpper
                    | TeethLower
            ) && entry.name != name)
                .then(|| {
                    div()
                        .flex_shrink_0()
                        .text_color(palette::muted())
                        .child(name)
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(if remove {
                    palette::fg()
                } else {
                    palette::warning()
                })
                .child(entry.name.clone()),
        )
        .children(morphs.map(|n| {
            div()
                .flex_shrink_0()
                .text_size(px(palette::text::COUNT))
                .font_family(theme.mono_font_family.clone())
                .text_color(palette::muted())
                .child(format!("{n}形"))
        }))
        .children((entry.shared && target.is_eye()).then(|| {
            div()
                .text_size(px(palette::text::COUNT))
                .text_color(palette::muted())
                .child("分区")
        }))
        .children(actions)
        .child({
            div()
                .flex_shrink_0()
                .opacity(if remove { 0. } else { 1. })
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(
                    Button::new(group)
                        .ghost()
                        .xsmall()
                        .text_size(px(palette::text::DETAIL))
                        .label(if remove { "×" } else { "确认" })
                        .tooltip(hint)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_part(target, node_id, remove, cx)
                        })),
                )
        })
        .into_any_element()
}

fn choice_row(target: PartKind, entry: &PartEntry, cx: &Context<StudioPrototype>) -> AnyElement {
    let node_id = entry.node_id;
    let selected = entry.matches(target) && entry.confirmed;
    chip(cx)
        .id(SharedString::from(format!("source:{target:?}:{node_id}")))
        .bg(cx.theme().popover)
        .cursor_pointer()
        .text_color(if selected {
            palette::accent()
        } else {
            palette::muted()
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(entry.name.clone()),
        )
        .child(if selected { "已选" } else { "指定" })
        .on_click(cx.listener(move |this, _, _, cx| {
            if selected {
                this.toggle_part_picker(target, cx);
            } else {
                this.edit_part(target, node_id, false, cx);
            }
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Body, GROUPS, group_members};
    use crate::app::parts::object_entries;

    #[test]
    #[ignore = "requires nren-12_preview.glb"]
    fn nren_body_panel_is_one_object() -> anyhow::Result<()> {
        let model = crate::runtime::resource("workspace/characters/nren-12_preview.glb")?;
        let loaded = crate::loader::load_glb(&model)?;
        let nodes: Vec<_> = loaded.parts.iter().map(|p| p.source_node).collect();
        let entries = object_entries(&loaded.classifications, &nodes, &Default::default());
        let targets = GROUPS
            .iter()
            .find(|(group, _, _)| *group == Body)
            .unwrap()
            .2;
        let rows = group_members(&entries, targets);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].confirmed);
        let parts: Vec<_> = loaded.parts.iter().filter(|p| p.is_body).collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].source_node, parts[1].source_node);
        assert_eq!([parts[0].primitive, parts[1].primitive], [0, 1]);
        assert_eq!(
            parts.iter().map(|p| p.vertex_count).sum::<usize>(),
            loaded.body_mesh.positions.len()
        );
        assert_eq!(
            parts.iter().map(|p| p.index_count).sum::<usize>(),
            loaded.body_mesh.triangles.len() * 3
        );
        println!(
            "{}: {} row, node {}, primitives [0,1], {} vertices, {} triangles",
            rows[0].name,
            rows.len(),
            parts[0].source_node,
            loaded.body_mesh.positions.len(),
            loaded.body_mesh.triangles.len()
        );
        Ok(())
    }
}
