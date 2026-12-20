//! 自动绑定固定四组；选择器列出全部来源，未分配对象不另建分组。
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

type Target = (PartKind, &'static str);
const GROUPS: [(PartKind, &str, &[Target]); 4] = [
    (Body, "主体", &[(Body, "主体")]),
    (Eyeball, "眼球", &[(EyeLeft, "左眼"), (EyeRight, "右眼")]),
    (
        TeethUpper,
        "牙齿",
        &[(TeethUpper, "上牙"), (TeethLower, "下牙")],
    ),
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
    GROUPS
        .iter()
        .map(|&(group, label, targets)| {
            let open = this.part_groups_open.contains(&group);
            let members = group_members(&entries, targets);
            let count = members.iter().filter(|e| e.confirmed).count();
            let pending = members.iter().any(|e| !e.confirmed);
            let mut rows = Vec::new();
            if open {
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
                            if entry.matches(slot) && shown.insert(slot) {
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
                for &(target, name) in targets {
                    let picking = this.part_picker_open(target);
                    if !shown.contains(&target) {
                        rows.push(
                            chip(cx)
                                .text_color(palette::muted())
                                .child(div().flex_1().child(format!("{name} · 未找到")))
                                .child(picker_button(target, picking, true, false, cx))
                                .into_any_element(),
                        );
                    }
                    if picking {
                        rows.extend(entries.iter().map(|e| choice_row(target, e, cx)));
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
                        .gap(px(2.))
                        .px(px(4.))
                        .pt(px(4.))
                        .pb(px(2.))
                        .children(rows)
                }))
                .into_any_element()
        })
        .collect()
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
        .gap(px(8.))
        .px(px(10.))
        .min_h(px(34.))
        .border_1()
        .border_color(theme.border)
        .rounded(px(10.))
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
        .gap(px(6.))
        .h(px(26.))
        .pl(px(22.))
        .pr(px(8.))
        .rounded(px(6.))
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
    } else if target == Body {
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
        .group(group.clone())
        .children(
            (matches!(
                target,
                Eyeball | EyeLeft | EyeRight | TeethUpper | TeethLower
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
        .children((target != Teeth).then(|| {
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
        }))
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
        let model = crate::runtime::resource("assets/characters/nren-12_preview.glb")?;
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
