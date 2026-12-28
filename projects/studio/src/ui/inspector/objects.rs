use super::*;

pub(super) fn sculpt_panel(
    this: &StudioPrototype,
    cx: &Context<StudioPrototype>,
) -> Vec<AnyElement> {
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
pub(super) fn tree_row_element(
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
                .child(crate::ui::widgets::object_eye("object", name, hidden, cx))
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
pub(super) fn shape_editor_panel(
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
