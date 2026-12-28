//! Generate, restore, preview and export the selected FaceIt expression sets.
use super::super::face_preview::axis_bar;
use super::*;
use crate::app::{
    StudioPrototype,
    annotations::{DragKind, preview_channel_names},
};
use crate::ui::palette;
use gpui_kit::StatefulInteractiveElement;
use gpui_kit::prelude::FluentBuilder;
use model_core::face::expression_set::ExpressionSet;

pub(super) fn pane(app: &StudioPrototype, cx: &Cx) -> Div {
    let state = app.annotation_state();
    let busy = app.annotation_busy();
    let set = state.expression_set;
    let names = preview_channel_names(&state);
    let has_preview = state.face_preview.is_some();
    let has_mesh = state.preview_mesh.is_some();
    let direct = !state.saved_shape_sets.is_empty();
    let changed = direct && state.shape_selection != state.saved_shape_sets;
    let count = |s: ExpressionSet| s.file().map_or(0, |file| file.timeline().len());
    let total: usize = state.shape_selection.iter().copied().map(count).sum();
    let library = section(
        "选择表情集",
        Some(format!(
            "已选 {} 套 · 最多 {total} 键",
            state.shape_selection.len()
        )),
    )
    .child(note(
        cx,
        "按勾选顺序生成。未指定舌头时自动跳过 Tongue。",
        true,
    ))
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .children(ExpressionSet::ALL.into_iter().map(|option| {
                let index = state.shape_selection.iter().position(|s| *s == option);
                chip(
                    format!("shape-select-{:?}", option),
                    format!(
                        "{}{}  {}",
                        index.map_or_else(String::new, |i| format!("{} · ", i + 1)),
                        option.label(),
                        count(option)
                    ),
                    index.is_some(),
                )
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_shape_set(option);
                    cx.notify();
                }))
            })),
    )
    .child(hstack(vec![
        accent_if(
            !busy && !state.shape_selection.is_empty(),
            btn("shape-batch", "一键生成形态键")
                .tooltip("保存面部标注并替换所选形态键，备份上一版。身体草稿和源 GLB 不变")
                .disabled(busy || state.shape_selection.is_empty())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shape_batch(true, None);
                    cx.notify();
                })),
        )
        .into_any_element(),
        btn("shape-reopen", "恢复上次生成")
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| {
                this.shape_batch(false, None);
                cx.notify();
            }))
            .into_any_element(),
    ]))
    .when(!state.saved_shape_sets.is_empty(), |panel| {
        panel
            .child(note(
                cx,
                format!(
                    "跨套组合 · 已启用 {} 个形态键，切换保留权重",
                    state.shape_weights.len()
                ),
                false,
            ))
            .child(div().flex().flex_wrap().gap_1().children(
                state.saved_shape_sets.iter().copied().map(|option| {
                    chip(
                        format!("shape-page-{:?}", option),
                        option.label().to_owned(),
                        has_mesh && option == set,
                    )
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shape_batch(false, Some(option));
                        cx.notify();
                    }))
                }),
            ))
    })
    .child(hstack(vec![
        btn("shape-zero", "全部归零")
            .disabled(busy || !has_mesh)
            .on_click(cx.listener(|this, _, _, cx| {
                this.reset_face_controls();
                cx.notify();
            }))
            .into_any_element(),
        btn("shape-export-glb", "导出 GLB")
            .tooltip("将身体骨架与已生成的形态键保存到原模型同目录，重名自动编号，预览权重归零")
            .disabled(busy || !direct || changed)
            .on_click(cx.listener(|this, _, _, cx| {
                this.export_shape_glb();
                cx.notify();
            }))
            .into_any_element(),
        btn("shape-focus", "聚焦面部")
            .disabled(busy || !has_preview)
            .on_click(cx.listener(|this, _, _, cx| {
                this.frame_face_controls();
                cx.notify();
            }))
            .into_any_element(),
    ]))
    .child(note(
        cx,
        if changed {
            "选择已更改。请重新生成或恢复上次生成后再导出。"
        } else if direct {
            "形态键已保存到工程，重新打开同一路径的模型时自动读取。"
        } else {
            "生成后自动保存到工程。面部标注或部件改变后需重新生成。"
        },
        !changed,
    ));
    if !direct || !has_mesh || !has_preview {
        return library;
    }
    let library = library
        .child(note(
            cx,
            format!(
                "{} · 当前页 {} 键",
                set.label(),
                names.len().saturating_sub(1)
            ),
            false,
        ))
        .child(search_box(&app.shape_search));

    let query = app.shape_query.trim().to_lowercase();
    let matched: Vec<&String> = names
        .iter()
        .skip(1)
        .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
        .collect();
    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .max_h(px(196.))
        .overflow_y_scrollbar();
    if matched.is_empty() {
        list = list.child(
            div()
                .px(px(6.))
                .py(px(10.))
                .text_size(px(palette::text::DETAIL))
                .text_color(palette::muted())
                .child("未找到匹配的形态键"),
        );
    }
    for name in &matched {
        let value = state
            .shape_weights
            .get(name.as_str())
            .copied()
            .unwrap_or(0.);
        let label = name.to_string();
        let clicked_label = label.clone();
        let selected = app.shape_selected.as_deref() == Some(name.as_str());
        let row = div()
            .id(SharedString::from(format!("shape-row:{label}")))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .px(px(6.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_size(px(palette::text::DETAIL))
            .text_color(palette::fg())
            .when(selected, |row| row.bg(palette::accent().alpha(0.2)))
            .when(!selected, |row| {
                row.hover(|style| style.bg(palette::hover()))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.shape_selected = Some(clicked_label.clone());
                cx.notify();
            }))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(palette::text::COUNT))
                    .text_color(if value > 0.0005 {
                        palette::success()
                    } else {
                        palette::muted()
                    })
                    .child(format!("{value:.2}")),
            );
        list = list.child(row);
    }
    let library = library.child(list);

    let current = app
        .shape_selected
        .clone()
        .filter(|name| names.iter().any(|n| n == name))
        .or_else(|| names.get(1).cloned())
        .unwrap_or_else(|| "—".into());
    let lo = 0.;
    let value = state.shape_weights.get(&current).copied().unwrap_or(0.);
    let dec_name = current.clone();
    let inc_name = current.clone();
    let weight_axis = axis_bar(value.clamp(0., 1.), DragKind::Shape, None, cx);
    let value_section = section("形态键权重", None)
        .child(range_head(
            cx,
            format!("{current} · 当前形态键"),
            format!("{value:.2}"),
        ))
        .child(weight_axis)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(palette::text::DETAIL))
                .child(div().flex_1().child("形态键权重"))
                .child(
                    mini("shape-weight-dec", "−")
                        .disabled(busy || !has_preview)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let next = (value - 0.05).clamp(lo, 1.);
                            this.set_face_shape_weight(&dec_name, next);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(palette::text::COUNT))
                        .text_color(palette::muted())
                        .child(format!("{value:.2}")),
                )
                .child(
                    mini("shape-weight-inc", "+")
                        .disabled(busy || !has_preview)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let next = (value + 0.05).clamp(lo, 1.);
                            this.set_face_shape_weight(&inc_name, next);
                            cx.notify();
                        })),
                ),
        );

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(library)
        .child(value_section)
}
