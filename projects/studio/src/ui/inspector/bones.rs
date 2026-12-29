use super::*;

/// One row of the "骨骼列表" tree. Left click selects the bone (highlight +
/// weight heat); the eye toggles its skeleton overlay visibility. Control
/// bones are marked and skip the heat overlay (the renderer guards them too).
pub(super) fn bone_row_element(
    this: &StudioPrototype,
    row: &BoneRow,
    collapsed: bool,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();
    let index = row.index;
    let name = row.name.clone();
    let deform = row.deform;
    let hidden = row.hidden;
    let selected = this.selected() == Some(index);
    let weak = cx.entity().downgrade();
    let hidden_bones = this.hidden_bones.clone();
    // Group id lets the eye button fade in only while this row is hovered or
    // selected; opacity (not visibility) keeps layout width stable.
    let group = SharedString::from(format!("bone-row:{index}"));

    // Selection highlight uses the semantic accent surface; the name dims when
    // the bone's overlay is hidden.
    let dot_color = if deform {
        palette::accent()
    } else {
        palette::muted()
    };
    let icon_color = if hidden {
        palette::muted()
    } else {
        palette::fg()
    };
    let eye = Icon::new(if hidden {
        gpui_kit::assets::IconName::EyeClosed
    } else {
        gpui_kit::assets::IconName::Eye
    })
    .with_size(px(13.))
    .text_color(icon_color);

    // Disclosure slot: branches use the exact same chevron icons as the object
    // tree (ChevronRight collapsed / ChevronDown open), leaves a matching blank
    // spacer so every name starts at the same column within a given depth.
    let chevron = if row.has_children {
        let toggle_bone = name.clone();
        div()
            .w(px(11.))
            .flex_shrink_0()
            .cursor_pointer()
            .child(tree_chevron(!collapsed, theme.tab_foreground))
            .id(SharedString::from(format!("bone-toggle:{index}")))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.bone_collapsed.remove(&toggle_bone) {
                    this.bone_collapsed.insert(toggle_bone.clone());
                }
                cx.notify();
            }))
            .into_any_element()
    } else {
        tree_chevron_blank()
    };

    div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(22.))
        .flex_shrink_0()
        .pl(px(4.0 + BONE_TREE_INDENT * row.depth as f32))
        .pr_1()
        .rounded_md()
        .bg(if selected {
            theme.accent.alpha(0.22)
        } else {
            theme.transparent
        })
        .hover(|style| style.bg(theme.list_hover))
        .group(group.clone())
        .child(chevron)
        .child(
            div()
                .w(px(6.))
                .h(px(6.))
                .flex_shrink_0()
                .rounded_full()
                .bg(dot_color),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .text_size(px(palette::text::DETAIL))
                .text_color(if hidden {
                    theme.muted_foreground
                } else {
                    theme.foreground
                })
                .child(name.clone())
                .id(SharedString::from(format!("bone-row:{index}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_selected(Some(index));
                    cx.notify();
                })),
        )
        .children((!deform).then(|| {
            div()
                .flex_shrink_0()
                .text_size(px(9.))
                .text_color(theme.muted_foreground)
                .child("控制")
        }))
        .child(
            div()
                .flex_shrink_0()
                .opacity(if selected { 1.0 } else { 0.0 })
                .group_hover(group, |style| style.opacity(1.0))
                .child(
                    Button::new(format!("bone-visibility:{name}"))
                        .icon(eye)
                        .ghost()
                        .xsmall()
                        .size(px(18.))
                        .accessibility_label(format!(
                            "{} {}",
                            if hidden { "显示" } else { "隐藏" },
                            name
                        ))
                        .on_click(move |_, _, app| {
                            if let Ok(mut set) = hidden_bones.lock() {
                                if !set.remove(&name) {
                                    set.insert(name.clone());
                                }
                            }
                            let _ = weak.update(app, |_, cx| cx.notify());
                        }),
                ),
        )
        .into_any_element()
}

/// 「骨骼」Tab 内容：当前角色冻结骨架的可搜索、可滚动树。除了选中（高亮 +
/// 权重热力图）与逐骨显隐叠加层之外只读。`all_rows` 由 Tab 卡片统一构建，
/// 保证 Tab 上的「骨数·控制数」与列表行数始终一致。
pub(super) fn bone_tab_panel(
    this: &StudioPrototype,
    all_rows: &[BoneRow],
    cx: &Context<StudioPrototype>,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let query = this.bone_query.trim().to_lowercase();
    let searching = !query.is_empty();
    // name -> row, for walking a row's ancestor chain when deciding whether a
    // collapsed parent hides it. A bone whose name is in `bone_collapsed` is
    // itself still shown (with ▸); only its descendants are culled.
    let by_name: std::collections::HashMap<&str, &BoneRow> = all_rows
        .iter()
        .map(|row| (row.name.as_str(), row))
        .collect();
    let hidden_by_collapse = |row: &BoneRow| -> bool {
        let mut cursor = row.parent.as_deref();
        while let Some(parent) = cursor {
            if this.bone_collapsed.contains(parent) {
                return true;
            }
            cursor = by_name.get(parent).and_then(|p| p.parent.as_deref());
        }
        false
    };
    // Search flattens the tree: ignore folding entirely and list every name
    // match, so a bone hidden inside a collapsed branch is still findable.
    let matched: Vec<&BoneRow> = all_rows
        .iter()
        .filter(|row| {
            if searching {
                row.name.to_lowercase().contains(&query)
            } else {
                !hidden_by_collapse(row)
            }
        })
        .collect();

    let note = skin::panel(this, cx);
    let search = div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(26.))
        .flex_shrink_0()
        .child(
            div().flex_1().min_w_0().child(
                Input::new(&this.bone_search)
                    .xsmall()
                    .appearance(false)
                    .cleanable(true)
                    .prefix(
                        Icon::new(gpui_kit::assets::IconName::Search)
                            .with_size(px(12.))
                            .text_color(theme.muted_foreground),
                    ),
            ),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(palette::text::COUNT))
                .font_family(theme.mono_font_family.clone())
                .text_color(theme.muted_foreground)
                .child(format!("{}/{}", matched.len(), all_rows.len())),
        )
        .into_any_element();

    let rows: Vec<AnyElement> = if matched.is_empty() {
        vec![inspector_note(
            cx,
            if searching {
                    "无匹配骨骼"
                } else if this.model_path.is_none() && this.model_open_rx.is_none() {
                    "打开模型后查看骨架"
                } else {
                "骨架数据加载中"
            },
            true,
        )]
    } else {
        matched
            .iter()
            .map(|row| {
                let collapsed =
                    !searching && row.has_children && this.bone_collapsed.contains(&row.name);
                bone_row_element(this, row, collapsed, cx)
            })
            .collect()
    };
    let scroll = this.bone_scroll.clone();
    let list = div()
        .id("bone-list")
        .flex()
        .flex_col()
        .gap_0p5()
        .max_h(px(240.))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .children(rows)
        .vertical_scrollbar(&scroll)
        .occlude()
        .into_any_element();

    // Legend: deform vs control dot meaning, kept neutral text with data dots.
    let legend = div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(palette::text::COUNT))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(theme.accent))
                .child(div().text_color(theme.muted_foreground).child("变形")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .w(px(6.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(theme.muted_foreground),
                )
                .child(div().text_color(theme.muted_foreground).child("控制")),
        )
        .into_any_element();

    vec![note, search, list, legend]
}
