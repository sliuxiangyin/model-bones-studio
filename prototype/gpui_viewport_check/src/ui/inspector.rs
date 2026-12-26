mod skin;
use std::time::Instant;

use gpui_kit::StatefulInteractiveElement;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::Input,
    menu::{ContextMenuExt, PopupMenuItem},
    scroll::ScrollableElement,
};
use gpui_kit::*;

use crate::{
    app::{BoneRow, InspectorTab, SCENE_FLASH_DURATION, StudioPrototype, TreeSlot},
    config::BoneName,
    ui::{
        palette,
        widgets::{inspector_card, inspector_note, legend_row},
    },
};

/// One tree level of indentation, in px. A multiple of the 4px spacing ladder,
/// so nesting reads as a step without breaking the spacing rule (§8).
const TREE_INDENT: f32 = 16.0;

/// Bone list uses half the object tree's indent: its hierarchy reaches 9 levels
/// (hand -> finger -> segment), so 16px would eat >140px of the 260px panel and
/// truncate every name. 8px keeps the deepest legible while still reading as a
/// step. Independent of `TREE_INDENT` so the object tree is untouched.
const BONE_TREE_INDENT: f32 = 8.0;

/// Row shell shared by every tree level: fixed 24px line, tight gap, 11px text
/// (one step below `text_xs`, the same density override the old scene list
/// used), indented by level.
///
/// `flex_shrink_0` is load-bearing: the scroll area is height-capped, and a
/// default-shrink row would be squeezed instead of overflowing, so the list
/// would neither scroll nor keep its rows apart.
fn tree_row(level: f32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .flex_shrink_0()
        .pl(px(6.0 + TREE_INDENT * level))
        .pr(px(6.))
        .rounded(px(5.))
        .text_size(px(palette::text::ROW))
        .line_height(relative(1.5))
}

/// Disclosure glyph. The two icons (not a rotated one) keep the state legible
/// at 11px, where a rotated chevron reads as a smudge.
fn tree_chevron(open: bool, color: Hsla) -> AnyElement {
    Icon::new(if open {
        gpui_kit::assets::IconName::ChevronDown
    } else {
        gpui_kit::assets::IconName::ChevronRight
    })
    .with_size(px(11.))
    .text_color(color)
    .into_any_element()
}

/// Blank chevron slot for rows that cannot expand, so names stay aligned with
/// their siblings whether or not they have children.
fn tree_chevron_blank() -> AnyElement {
    div()
        .w(px(11.))
        .h(px(11.))
        .flex_shrink_0()
        .into_any_element()
}

fn tree_glyph(icon: gpui_kit::assets::IconName, color: Hsla) -> AnyElement {
    Icon::new(icon)
        .with_size(px(12.))
        .text_color(color)
        .into_any_element()
}

fn mono(theme: &gpui_kit::component::Theme) -> SharedString {
    theme.mono_font_family.clone()
}

/// 「对象」Tab 内容：一棵可折叠的 GLB 对象树。
///
/// 文件 → 节点（眼睛切换显隐）→ 形态键（仅带形态键的节点出现，行尾显示数量）
/// → 搜索框 + 全部形态键（行尾显示当前值）。滑块不进列表：右键某一形 → 编辑，
/// 才在那一行下面展开一个滑动框；拖动实时写进 `morph_weights`。
///
/// 卡片标题与对象计数已经并进顶部的 Tab 栏（见 `object_bone_tab_card`），
/// 这里只返回内容区元素。
fn object_tab_panel(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> Vec<AnyElement> {
    let slots = this.tree_slots();
    // The picked component's row fades once; `flash` is 1→0 over the duration
    // driven by the UI timer.
    let flash = this.scene_flash.map(|(part, at): (u32, Instant)| {
        let remaining = 1.0 - at.elapsed().as_secs_f32() / SCENE_FLASH_DURATION.as_secs_f32();
        (part, remaining.clamp(0.0, 1.0))
    });
    let rows: Vec<AnyElement> = slots
        .iter()
        .map(|slot| tree_row_element(this, slot, flash, cx))
        .collect();
    // Scroll the tree, not the inspector. `track_scroll` + native
    // `overflow_y_scroll` keep `scene_scroll` as the one handle the viewport
    // pick reveals rows through (gpui-component's scrollbar wrapper would key
    // its own handle and the reveal silently does nothing).
    let list = tree_list("object-tree-list", this.scene_scroll.clone(), rows);
    let note = inspector_note(cx, "右键眼部形态键可校准眼睑", true);
    vec![note, list]
}

mod regions;

fn tree_list(
    id: &'static str,
    scroll: gpui_kit::ScrollHandle,
    rows: Vec<AnyElement>,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_0p5()
        .max_h(px(300.))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .children(rows)
        .vertical_scrollbar(&scroll)
        // Keep the inspector behind the tree out of wheel hit testing.
        // Rows and the scrollbar remain above this hitbox.
        .occlude()
        .into_any_element()
}

fn sculpt_panel(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> Vec<AnyElement> {
    let Some(shared) = this.shared_rig.get().and_then(|r| r.sculpt.clone()) else {
        return vec![];
    };
    let s = shared.lock().unwrap();
    let name = this.morph_names.lock().unwrap()[s.edit.as_ref().unwrap().index].clone();
    let button = |action: &'static str, label: &'static str| {
        let weak = cx.entity().downgrade();
        let b = Button::new(format!("sculpt-{action}"))
            .label(label)
            .small()
            .on_click(move |_, window, app| {
                let _ = weak.update(app, |this, cx| {
                    this.sculpt_action(action);
                    window.focus(&this.focus, cx);
                    cx.notify();
                });
            });
        if action == "保存更新" {
            b.primary()
        } else {
            b.ghost()
        }
    };
    let row = || div().flex().items_center().gap_1().flex_shrink_0();
    let value = |text: String| div().flex_1().font_family(mono(cx.theme())).child(text);
    if let Some(b) = &s.blink {
        let prompt = [
            "点选内眼角",
            "点选外眼角",
            "点选上睑中央",
            "点选下睑中央",
            "红点配对 · 点青线选位置",
        ][b.step];
        let panel = div()
            .id("blink-panel")
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .min_h_0()
            .max_h(px(470.))
            .overflow_y_scroll()
            .occlude()
            .text_size(px(palette::text::ROW))
            .child(div().text_color(cx.theme().primary).child(format!(
                "{name} · {}",
                if b.both {
                    "双眼"
                } else if name.ends_with("Left") {
                    "左眼"
                } else {
                    "右眼"
                }
            )))
            .child(
                row()
                    .child(button("自动识别", "自动识别"))
                    .child(button("重标四点", "重标四点")),
            )
            .child(
                row()
                    .child(button(
                        "联动",
                        if b.both {
                            "左右联动 开"
                        } else {
                            "左右联动 关"
                        },
                    ))
                    .child(button(
                        "标记",
                        if b.show {
                            "隐藏标记"
                        } else {
                            "显示标记"
                        },
                    )),
            )
            .child(row().child(button(
                "睫毛",
                if b.lashes_visible {
                    "隐藏睫毛"
                } else {
                    "显示睫毛"
                },
            )))
            .child(div().child(prompt))
            .child(
                row()
                    .child(value(format!("配对 {} 组", b.count)))
                    .child(button("配对−", "−"))
                    .child(button("配对+", "+")),
            )
            .child(
                row()
                    .child(value(format!("上睑 {}%", b.ratio)))
                    .child(button("上睑−", "−"))
                    .child(button("上睑+", "+")),
            )
            .child(
                row()
                    .child(button("上点", "上一点"))
                    .child(value(format!("{}", b.selected + 1)))
                    .child(button("下点", "下一点")),
            )
            .child(
                row()
                    .child(button("抬高", "抬高"))
                    .child(button("压低", "压低"))
                    .child(button("重新计算", "重算")),
            )
            .child(
                row()
                    .child(value(format!("权重 {}%", b.preview)))
                    .child(button("预览−", "−"))
                    .child(button("预览+", "+")),
            )
            .child(
                row()
                    .child(button("睁眼", "睁眼"))
                    .child(button("半闭", "50%"))
                    .child(button("闭眼", "100%")),
            )
            .child(value(b.audit()))
            .child(div().text_color(cx.theme().warning).child(s.note.clone()))
            .child(row().child(button("取消", "取消")).child(button(
                "保存更新",
                if b.both {
                    "保存双眼"
                } else {
                    "保存当前眼"
                },
            )));
        return vec![panel.into_any_element()];
    }
    vec![button("取消", "返回").into_any_element()]
}
fn tree_row_element(
    this: &StudioPrototype,
    slot: &TreeSlot,
    flash: Option<(u32, f32)>,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();
    match slot {
        TreeSlot::Root { open, count } => {
            let open = *open;
            let count = *count;
            tree_row(0.)
                .cursor_pointer()
                .hover(|this| this.bg(theme.list_hover))
                .child(tree_chevron(open, theme.tab_foreground))
                .child(tree_glyph(
                    gpui_kit::assets::IconName::File,
                    theme.muted_foreground,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(
                            this.model_path
                                .as_deref()
                                .and_then(|path| path.file_name())
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "GLB".to_owned()),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(palette::text::COUNT))
                        .font_family(mono(theme))
                        .text_color(theme.muted_foreground)
                        .child(format!("{count} 对象")),
                )
                .id("tree-root")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tree_root_open = !this.tree_root_open;
                    cx.notify();
                }))
                .into_any_element()
        }
        TreeSlot::Object {
            id,
            name,
            hidden,
            open,
            shapes,
        } => {
            let (id, open, hidden, shapes) = (*id, *open, *hidden, *shapes);
            let has_shapes = shapes > 0;
            let intensity = flash
                .filter(|(part, _)| *part == id)
                .map(|(_, remaining)| remaining)
                .unwrap_or(0.0);
            tree_row(1.)
                .hover(|this| this.bg(theme.list_hover))
                .bg(theme.primary.alpha(intensity * 0.38))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .child(if has_shapes {
                            tree_chevron(open, theme.tab_foreground)
                        } else {
                            tree_chevron_blank()
                        })
                        .child(tree_glyph(
                            gpui_kit::assets::IconName::Component,
                            theme.muted_foreground,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(if hidden {
                                    theme.muted_foreground
                                } else {
                                    theme.foreground
                                })
                                .child(name.clone()),
                        )
                        .children(has_shapes.then(|| {
                            div()
                                .flex_shrink_0()
                                .text_size(px(palette::text::COUNT))
                                .font_family(mono(theme))
                                .text_color(theme.muted_foreground)
                                .child(format!("{shapes} 形"))
                        }))
                        .id(SharedString::from(format!("tree-object:{id}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !has_shapes {
                                return;
                            }
                            if !this.tree_expanded.remove(&id) {
                                this.tree_expanded.insert(id);
                            }
                            cx.notify();
                        })),
                )
                .child(crate::ui::widgets::object_eye("object",name,hidden,cx))
                .into_any_element()
        }
        TreeSlot::Shapes { open, count } => {
            let open = *open;
            let count = *count;
            tree_row(2.)
                .cursor_pointer()
                .hover(|this| this.bg(theme.list_hover))
                .child(tree_chevron(open, theme.tab_foreground))
                .child(tree_glyph(
                    gpui_kit::assets::IconName::Blend,
                    theme.muted_foreground,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.foreground)
                        .child("形态键"),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(palette::text::COUNT))
                        .font_family(mono(theme))
                        .text_color(theme.muted_foreground)
                        .child(format!("{count}")),
                )
                .id("tree-shapes")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.shapes_open = !this.shapes_open;
                    // A collapsed list forgets its filter: the next expand
                    // shows every shape again.
                    if !this.shapes_open {
                        this.morph_query.clear();
                        this.morph_search
                            .update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    cx.notify();
                }))
                .into_any_element()
        }
        TreeSlot::Search { matched, total } => {
            let counter = format!("{matched}/{total}");
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(px(28.))
                .flex_shrink_0()
                .pl(px(4.0 + TREE_INDENT * 3.0))
                .pr_1()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&this.morph_search)
                            .xsmall()
                            // Borderless so the field reads as part of the
                            // tree, not as a nested control.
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
                        .font_family(mono(theme))
                        .text_color(theme.muted_foreground)
                        .child(counter),
                )
                .into_any_element()
        }
        TreeSlot::Shape {
            index,
            name,
            value,
            editing,
        } => {
            let (index, editing, value) = (*index, *editing, *value);
            let active = value.abs() > f32::EPSILON;
            let value_color = if active {
                palette::accent()
            } else {
                palette::muted()
            };
            let eligible = this.shared_rig.get().is_some_and(|r| {
                r.sculpt
                    .as_ref()
                    .is_some_and(|s| s.lock().unwrap().eligible(index))
            });
            let weak_menu = cx.entity().downgrade();
            let weak_zero = cx.entity().downgrade();
            let mut row = tree_row(3.).hover(|this| this.bg(theme.list_hover));
            if editing {
                row = row.bg(theme.list_active);
            }
            row.id(SharedString::from(format!("morph-row:{index}")))
                .cursor_pointer()
                .child(tree_chevron_blank())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono(theme))
                        .text_size(px(palette::text::DETAIL))
                        .text_color(palette::fg())
                        .child(name.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(34.))
                        .text_right()
                        .text_size(px(palette::text::DETAIL))
                        .font_family(mono(theme))
                        .text_color(value_color)
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .child(format!("{value:.2}")),
                )
                // Left click is the shortcut for the menu's 编辑: the only way
                // a slider appears is still an explicit edit request.
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.morph_edit == Some(index) {
                        this.morph_edit = None;
                    } else {
                        this.open_morph_editor(index);
                    }
                    cx.notify();
                }))
                .context_menu(move |menu, _, _| {
                    let sculpt = weak_menu.clone();
                    let edit = weak_menu.clone();
                    let zero = weak_zero.clone();
                    let menu = menu.item(
                        PopupMenuItem::new("编辑")
                            .icon(Icon::new(gpui_kit::assets::IconName::SlidersHorizontal))
                            .on_click(move |_, _, app| {
                                let _ = edit.update(app, |this, cx| {
                                    this.open_morph_editor(index);
                                    cx.notify();
                                });
                            }),
                    );
                    let menu = if eligible {
                        menu.item(PopupMenuItem::new("眼睑闭合校准").on_click(
                            move |_, window, app| {
                                let _ = sculpt.update(app, |this, cx| {
                                    this.start_sculpt(index);
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                });
                            },
                        ))
                    } else {
                        menu
                    };
                    menu.separator().item(
                        PopupMenuItem::new("归零")
                            .icon(Icon::new(gpui_kit::assets::IconName::RotateCcw))
                            .on_click(move |_, _, app| {
                                // `set_value` needs a window, so the reset is
                                // applied on the next render pass.
                                let _ = zero.update(app, |this, cx| {
                                    this.morph_reset = Some(index);
                                    cx.notify();
                                });
                            }),
                    )
                })
                .into_any_element()
        }
        TreeSlot::Editor { index, name } => shape_editor_panel(this, *index, name, cx),
        TreeSlot::Empty => div()
            .pl(px(4.0 + TREE_INDENT * 4.0))
            .h(px(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .text_size(px(palette::text::DETAIL))
            .text_color(theme.muted_foreground)
            .child("无匹配形态键")
            .into_any_element(),
    }
}

/// The editor a right-click opens: name, live value, slider, reset. Indented
/// under its own row and one level deeper than the shape rows, so it reads as
/// belonging to that shape while staying inside the scroll region.
fn shape_editor_panel(
    this: &StudioPrototype,
    index: usize,
    name: &str,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();
    let value = this.morph_weight(index);
    let Some(slider) = this.morph_sliders.get(index).cloned() else {
        return div().into_any_element();
    };
    let close = cx.entity().downgrade();
    let zero = cx.entity().downgrade();
    div()
        .ml(px(TREE_INDENT * 3.0))
        .mr(px(2.))
        .p_2()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_1()
        .rounded_md()
        .bg(theme.muted)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(palette::text::COUNT))
                        .font_family(mono(theme))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(name.to_string()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(palette::text::COUNT))
                        .font_family(mono(theme))
                        .text_color(theme.primary)
                        .child(format!("{value:.2}")),
                )
                .child(
                    Button::new(SharedString::from(format!("morph-close:{index}")))
                        .icon(
                            Icon::new(gpui_kit::assets::IconName::Close)
                                .with_size(px(10.))
                                .text_color(theme.muted_foreground),
                        )
                        .ghost()
                        .xsmall()
                        .accessibility_label("关闭形态键编辑")
                        .on_click(move |_, _, app| {
                            let _ = close.update(app, |this, cx| {
                                this.morph_edit = None;
                                cx.notify();
                            });
                        }),
                ),
        )
        .child(gpui_kit::component::slider::Slider::new(&slider))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    div()
                        .text_size(px(palette::text::COUNT))
                        .line_height(relative(1.2))
                        .text_color(theme.muted_foreground)
                        .child("拖动实时预览"),
                )
                .child(
                    Button::new(SharedString::from(format!("morph-zero:{index}")))
                        .label("归零")
                        .ghost()
                        .xsmall()
                        .on_click(move |_, _, app| {
                            let _ = zero.update(app, |this, cx| {
                                this.morph_reset = Some(index);
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
}

/// One row of the "骨骼列表" tree. Left click selects the bone (highlight +
/// weight heat); the eye toggles its skeleton overlay visibility. Control
/// bones are marked and skip the heat overlay (the renderer guards them too).
fn bone_row_element(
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
fn bone_tab_panel(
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

/// 合并后的「对象 / 骨骼」Tab 卡片（设计稿 `右面板-对象骨骼Tab-设计稿.html`）。
///
/// 原「对象」与「骨骼列表」两张卡片合成一张：顶部胶囊（Pill）Tab 承担标题与
/// 计数（对象数；骨数·控制数），内容区只渲染当前 Tab。两个列表各自保留原来的
/// 滚动句柄（`scene_scroll` / `bone_scroll`），切换 Tab 不重置滚动位置。
pub(crate) fn object_bone_tab_card(
    this: &StudioPrototype,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();
    let all_rows = this.bone_rows();
    let control_count = all_rows.iter().filter(|row| !row.deform).count();
    let active = this.inspector_tab;
    let tabs = [
        (
            InspectorTab::Object,
            "对象",
            format!("{}", this.object_count()),
        ),
        (
            InspectorTab::Bone,
            "骨骼",
            format!("{}·{}控", all_rows.len(), control_count),
        ),
        (
            InspectorTab::Region,
            "区域",
            this.available_regions().count_ones().to_string(),
        ),
    ];

    // 胶囊 Tab：选中项 = 描边 + 深底（card2 #22252c）+ 前景色加粗；未选中透明。
    let mut bar = div().flex().items_center().gap_1();
    for (tab, label, count) in tabs {
        let selected = tab == active;
        let mut button = div()
            .id(match tab {
                InspectorTab::Object => "inspector-tab:object",
                InspectorTab::Bone => "inspector-tab:bone",
                InspectorTab::Region => "inspector-tab:region",
            })
            .flex()
            .items_center()
            .whitespace_nowrap()
            .gap_1()
            .h(px(26.))
            .px_1()
            .rounded_full()
            .border_1()
            .border_color(if selected {
                palette::border()
            } else {
                theme.transparent
            })
            .bg(if selected {
                palette::topbar()
            } else {
                theme.transparent
            })
            .text_size(px(palette::text::ROW))
            .line_height(relative(1.4))
            .cursor_pointer()
            .child(
                div()
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if selected {
                        palette::fg()
                    } else {
                        palette::muted()
                    })
                    .child(label),
            )
            .child(
                div()
                    .px(px(6.))
                    .rounded_full()
                    .bg(palette::muted().alpha(0.15))
                    .text_size(px(palette::text::COUNT))
                    .line_height(relative(1.4))
                    .font_family(mono(theme))
                    .text_color(palette::muted())
                    .child(count),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.sculpt_camera.is_none() && this.inspector_tab != tab {
                    this.inspector_tab = tab;
                    cx.notify();
                }
            }));
        if !selected {
            button = button.hover(|style| style.bg(palette::hover()));
        }
        bar = bar.child(button);
    }

    let body = if this.sculpt_camera.is_some() {
        sculpt_panel(this, cx)
    } else {
        match active {
            InspectorTab::Object => object_tab_panel(this, cx),
            InspectorTab::Bone => bone_tab_panel(this, &all_rows, cx),
            InspectorTab::Region => regions::panel(this, cx),
        }
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(8.))
        .bg(palette::card())
        .border_1()
        .border_color(palette::border())
        .child(bar)
        .children(body)
        .into_any_element()
}

fn model_actions(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    use gpui_kit::component::Disableable;
    let busy = this.bake_rx.is_some();
    let mut body = vec![];
    let annotation_active = this.annotation_session_open();
    if let Some(rig) = this.shared_rig.get() {
        body.push(inspector_note(
            cx,
            format!("当前蒙皮 · {}", rig.binding_label),
            false,
        ));
    }
    body.push(
        div()
            .text_size(px(palette::text::DETAIL))
            .text_color(palette::muted())
            .child("面部")
            .into_any_element(),
    );
    if this.bake_confirm {
        let legacy = this.shared_rig.get().is_some_and(|r| {
            r.sculpt
                .as_ref()
                .is_some_and(|s| s.lock().unwrap().legacy())
        });
        body.push(inspector_note(
            cx,
            if legacy {
                "旧版没有可重放的手动参数。将备份旧表并重算 52 键，旧修形仅保留在备份中。"
            } else {
                "将备份原表，重算 52 键并自动校准眼睑。是否保留手动校准参数？"
            },
            false,
        ));
        if !legacy {
            body.push(
                Button::new("bake-keep")
                    .primary()
                    .small()
                    .label("保留参数并生成")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.begin_bake(true);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        body.push(
            div()
                .flex()
                .gap_1()
                .child(
                    Button::new("bake-reset")
                        .small()
                        .label("备份后全自动生成")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.begin_bake(false);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("bake-cancel")
                        .small()
                        .ghost()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.bake_confirm = false;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
    } else {
        body.push(
            Button::new("bake-shapes")
                .small()
                .label(if busy {
                    "生成中…"
                } else {
                    "重新生成形态键"
                })
                .disabled(busy || annotation_active || this.sculpt_camera.is_some() || this.partition.is_some())
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.bake_rx.is_none() && this.sculpt_camera.is_none() {
                        this.bake_confirm = true;
                        this.bake_note.clear();
                        cx.notify();
                    }
                }))
                .into_any_element(),
        );
        body.push(
            Button::new("rebind-skeleton")
                .small()
                .label("重新绑定骨骼")
                .disabled(true)
                .tooltip("功能暂未开放")
                .into_any_element(),
        );
    }
    if !annotation_active && !this.annotation_note.is_empty() {
        body.push(inspector_note(cx, this.annotation_note.clone(), false));
    }
    if !this.bake_note.is_empty() {
        body.push(inspector_note(cx, this.bake_note.clone(), false));
    }
    inspector_card(cx, "模型操作", None, body)
}
pub(crate) fn inspector_panel(
    this: &StudioPrototype,
    tab_card: AnyElement,
    view_controls: AnyElement,
    rig_panel_lines: Vec<AnyElement>,
    skin_panel_lines: Vec<AnyElement>,
    pose_panel_lines: Vec<String>,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();

    // View controls moved out of the viewport so it stays GPUI-overlay-free
    // for the stage-C wgpu surface. Axis buttons only; the fixed-view toggle
    // now lives in the topbar.
    let view = inspector_card(cx, "视角", None, vec![view_controls]);

    // Landmark legend card. Swatches keep data semantics (not UI theme colors).
    // Data semantics (not UI theme tokens): convert Rgba swatches to Hsla.
    let amber: Hsla = rgb(0xffbe37).into();
    let blue: Hsla = rgb(0x41cdff).into();
    let pink: Hsla = rgb(0xff699b).into();
    let silver: Hsla = rgb(0xb8c0cc).into();
    let landmark = inspector_card(
        cx,
        "关节点候选",
        Some(("草稿".into(), theme.warning)),
        vec![
            inspector_note(cx, "26 个低置信度 T-Pose 候选点", false),
            legend_row(cx, amber, "琥珀 · 中心 / 面部"),
            legend_row(cx, blue, "蓝 · 角色左侧 (+X)"),
            legend_row(cx, pink, "粉 · 角色右侧 (-X)"),
            legend_row(cx, silver, "银环 · 位于几何体后方（X-Ray）"),
        ],
    );

    // Report cards: rig / skin / pose summaries keep full text, semantic colored.
    let rig = inspector_card(
        cx,
        "骨架 · SHA 1.2",
        Some(("草稿".into(), palette::warning())),
        rig_panel_lines,
    );
    let skin = inspector_card(cx, "蒙皮 · P1-2", None, skin_panel_lines);
    // Pose card: a summary status line (green dot) followed by the live state
    // lines in muted text, matching the design's `.status-line` stack. The
    // old summary's first line repeated the card heading, so it is skipped.
    let mut pose_lines: Vec<AnyElement> = vec![
        div()
            .flex()
            .items_start()
            .gap(px(6.))
            .text_size(px(palette::text::DETAIL))
            .line_height(relative(1.4))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(mono(theme))
                    .text_color(palette::success())
                    .child("●"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(palette::fg())
                    .child(format!(
                        "骨架 {} 骨 · 探针 {} · 表情 5",
                        BoneName::ALL.len(),
                        crate::pose::probes().len()
                    )),
            )
            .into_any_element(),
    ];
    for line in pose_panel_lines
        .iter()
        .filter(|line| line.as_str() != "姿态 · 控制器")
    {
        pose_lines.push(inspector_note(cx, line.clone(), true));
    }
    // The old separate「探针状态」card (pose-only) is folded into this card so
    // the inspector content is identical in every mode.
    pose_lines.push(legend_row(cx, amber, "中轴 / 面部锚点"));
    pose_lines.push(legend_row(cx, blue, "角色左侧 (+X)"));
    pose_lines.push(legend_row(cx, pink, "角色右侧 (-X)"));
    pose_lines.push(inspector_note(
        cx,
        "仅取主体网格 · 确认前需复核与修正",
        true,
    ));
    let pose = inspector_card(cx, "姿态 · 控制器", None, pose_lines);

    div()
        .size_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(palette::panel())
        .text_color(palette::fg())
        .overflow_y_scrollbar()
        .child(super::widgets::panel_title("检查器"))
        .child(view)
        .child(model_actions(this, cx))
        // 卡片顺序三模式一致：视角 → 模型操作 → 对象｜骨骼 Tab → 关节点候选 → 骨架 → 蒙皮 → 姿态。
        .child(tab_card)
        .child(landmark)
        .child(rig)
        .child(skin)
        .child(pose)
        .into_any_element()
}
