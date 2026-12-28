//! 表情 tab: real preset list per action set, live search/category filter,
//! current-expression strength/gain axes, combo state and auto close.
use super::*;
use crate::app::{
    StudioPrototype,
    annotations::{ClipAction, DragKind, ExprCategory, preview_channel_names},
};
use crate::ui::palette;
use gpui_kit::StatefulInteractiveElement;
use gpui_kit::prelude::FluentBuilder;
use model_core::face::{control_rig::ControlRig, expression_set::ExpressionSet};

use super::super::face_preview::axis_bar;

pub(super) fn pane(app: &StudioPrototype, cx: &Cx) -> Div {
    let state = app.annotation_state();
    let busy = app.annotation_busy();
    let set = state.expression_set;
    let names = preview_channel_names(&state);
    let pose = state.preview_pose().map(|p| p.label.clone());
    let has_preview = state.face_preview.is_some();
    let has_mesh = state.preview_mesh.is_some();
    let combo_active = state.preview_controls.is_some();
    let blocked_controls = busy || !has_mesh;
    let rig = ControlRig::embedded().ok();
    let effective = effective_controls(&state, &names);

    let mut set_chips = div().flex().flex_wrap().gap(px(6.));
    for option in ExpressionSet::ALL {
        let count = option.file().map_or(0, |file| file.timeline().len());
        set_chips = set_chips.child(
            chip(
                format!("expr-set-{}", option.label()),
                format!("{} {}", option.label(), count),
                option == set,
            )
            .disabled(busy)
            .tooltip("切换动作集并重新生成候选面骨预览")
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.annotation_busy() {
                    this.request_face_preview(false, Some(option));
                    cx.notify();
                }
            })),
        );
    }
    let mut category_chips = div().flex().flex_wrap().gap(px(6.));
    for category in ExprCategory::ALL {
        category_chips = category_chips.child(
            chip(
                format!("expr-category-{}", category.label()),
                category.label(),
                app.expr_category == category,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.expr_category = category;
                cx.notify();
            })),
        );
    }

    let query = app.expr_query.trim().to_lowercase();
    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .max_h(px(196.))
        .overflow_y_scrollbar();
    let matched: Vec<&String> = names
        .iter()
        .skip(1)
        .filter(|name| {
            app.expr_category.matches(name)
                && (query.is_empty() || name.to_lowercase().contains(&query))
        })
        .collect();
    if matched.is_empty() {
        list = list.child(
            div()
                .px(px(6.))
                .py(px(10.))
                .text_size(px(palette::text::DETAIL))
                .text_color(palette::muted())
                .child(format!(
                    "未找到匹配的表情（共 {} 项）",
                    names.len().saturating_sub(1)
                )),
        );
    }
    for name in matched {
        let selected = pose.as_deref() == Some(name.as_str());
        let weight = percent_weight(&state, name);
        let label = name.clone();
        let row = div()
            .id(SharedString::from(format!("expr-row:{label}")))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .px(px(6.))
            .rounded(px(5.))
            .text_size(px(palette::text::DETAIL))
            .text_color(if has_preview && !busy {
                palette::fg()
            } else {
                palette::muted()
            })
            .when(selected, |row| row.bg(palette::accent().alpha(0.2)))
            .when(!selected, |row| {
                row.hover(|style| style.bg(palette::hover()))
            })
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(palette::text::COUNT))
                    .text_color(if weight > 0.5 {
                        palette::success()
                    } else {
                        palette::muted()
                    })
                    .child(format!("{}%", weight.round() as i32)),
            );
        let row = if has_preview && !busy {
            row.cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_face_expression(&label);
                    cx.notify();
                }))
        } else {
            row
        };
        list = list.child(row);
    }

    let library = section(
        "表情库",
        Some(format!(
            "{} · {} 项",
            set.label(),
            names.len().saturating_sub(1)
        )),
    )
    .child(set_chips)
    .child(search_box(&app.expr_search))
    .child(category_chips)
    .child(list);

    let cur_label = pose.clone().filter(|label| label != "neutral");
    let (cur_min, cur_amount) = match (cur_label.as_deref(), rig) {
        (Some(label), Some(rig)) => (
            rig.minimum(&effective, label),
            rig.amount(&effective, label).unwrap_or(0.),
        ),
        _ => (0., 0.),
    };
    let cur_fraction = if cur_label.is_some() {
        ((cur_amount - cur_min) / (1. - cur_min)).clamp(0., 1.)
    } else {
        0.
    };
    let current = section("当前表情", None).child(range_head(
        cx,
        format!("当前表情 · {}", cur_label.as_deref().unwrap_or("未选择")),
        format!("{:.0}%", cur_amount * 100.),
    ));
    let current = if !has_mesh {
        current.child(note(
            cx,
            "请先在“形态键”页生成形态键网格，再调整表情强度与组合。",
            true,
        ))
    } else if let Some(label) = cur_label.as_deref() {
        let mut block = current
            .child(axis_bar(cur_fraction, DragKind::Axis, None, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(palette::text::DETAIL))
                    .child(div().flex_1().child("表情强度"))
                    .child(
                        mini("expr-strength-dec", "−")
                            .disabled(blocked_controls)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.adjust_face_control(Some(-0.1), false);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(palette::text::COUNT))
                            .text_color(palette::muted())
                            .child(format!("{:.0}%", cur_amount * 100.)),
                    )
                    .child(
                        mini("expr-strength-inc", "+")
                            .disabled(blocked_controls)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.adjust_face_control(Some(0.1), false);
                                cx.notify();
                            })),
                    ),
            );
        if set == ExpressionSet::Arkit {
            let gain = effective.gain(label);
            block = block
                .child(range_head(cx, "驱动倍率", format!("{:.0}%", gain * 100.)))
                .child(axis_bar(
                    (gain * 0.5).clamp(0., 1.),
                    DragKind::Gain,
                    None,
                    cx,
                ));
        }
        block
    } else {
        current.child(note(
            cx,
            "从中性姿态开始：先在列表选择表情，或开启组合后叠加。",
            true,
        ))
    };

    let mirror_disabled = blocked_controls || set != ExpressionSet::Arkit || !combo_active;
    let combo_button = btn("expr-combo", "组合表情")
        .tooltip("开启组合编辑：可叠加多个表情；再次点击退出组合")
        .disabled(blocked_controls || !has_preview)
        .when(combo_active, |b| {
            b.bg(palette::toggle_on())
                .border_color(palette::toggle_on_border())
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.adjust_face_control(None, false);
            cx.notify();
        }));
    let action_row = hstack(vec![
        btn("expr-mirror", "左右镜像")
            .tooltip("镜像当前组合的左右表情（仅 ARKit）")
            .disabled(mirror_disabled)
            .on_click(cx.listener(|this, _, _, cx| {
                this.edit_control_key(ClipAction::Mirror);
                cx.notify();
            }))
            .into_any_element(),
        combo_button.into_any_element(),
        btn("expr-reset", "恢复中性")
            .tooltip("清除当前组合并回到中性姿态")
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| {
                this.reset_face_controls();
                cx.notify();
            }))
            .into_any_element(),
    ]);

    let mut combo_rows = Vec::new();
    if combo_active {
        if let (Some(c), Some(rig)) = (state.preview_controls.as_ref(), rig) {
            for name in names.iter().skip(1) {
                let weight = rig.weight(c, name).unwrap_or(0.);
                if weight.abs() > 1e-4 {
                    let selected = state.control_selected.as_deref() == Some(name.as_str());
                    combo_rows.push(combo_row(cx, name, weight, selected));
                }
            }
        }
    }
    let combo_list = if combo_rows.is_empty() {
        div()
            .px(px(6.))
            .py(px(4.))
            .text_size(px(palette::text::DETAIL))
            .text_color(palette::muted())
            .child("当前没有叠加表情，点击上方表情列表预览。")
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .max_h(px(96.))
            .overflow_y_scrollbar()
            .children(combo_rows)
            .into_any_element()
    };

    let auto = state
        .preview_controls
        .as_ref()
        .and_then(|c| rig.as_ref().and_then(|r| r.auto_close(c).ok()))
        .unwrap_or(0.)
        .clamp(0., 1.);
    let auto_close = if has_preview && has_mesh {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(range_head(cx, "自动闭嘴", format!("{:.0}%", auto * 100.)))
            .child(axis_bar(auto, DragKind::AutoClose, None, cx))
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(range_head(cx, "自动闭嘴", "—"))
            .child(note(
                cx,
                if has_preview {
                    "计算表情网格后可调整自动闭嘴。"
                } else {
                    "生成面部骨架后可调整自动闭嘴。"
                },
                true,
            ))
    };

    let current = current
        .child(action_row)
        .child(range_head(cx, "当前组合", "按中性基准叠加"))
        .child(combo_list)
        .child(auto_close);

    let manage = section("表情管理", Some(set.label().into())).child(hstack(vec![
        frozen("expr-manage-new", "新建", "表情管理弹窗尚未迁移到独立工程"),
        frozen(
            "expr-manage-rename",
            "重命名",
            "表情重命名尚未迁移到独立工程",
        ),
        frozen("expr-manage-copy", "复制", "表情复制尚未迁移到独立工程"),
        btn("expr-manage-delete", "删除")
            .text_color(palette::danger())
            .disabled(true)
            .tooltip("表情删除弹窗尚未迁移到独立工程")
            .into_any_element(),
    ]));

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(library)
        .child(current)
        .child(manage)
}

fn percent_weight(state: &AnnotationOverlayState, name: &str) -> f32 {
    if let (Some(c), Ok(rig)) = (state.preview_controls.as_ref(), ControlRig::embedded()) {
        if let Ok(weight) = rig.weight(c, name) {
            return (weight.max(0.) * 100.).round();
        }
    }
    match state.preview_pose() {
        Some(pose) if pose.label == name => 100.,
        _ => 0.,
    }
}

fn combo_row(cx: &Cx, name: &str, weight: f32, selected: bool) -> AnyElement {
    let label = name.to_owned();
    div()
        .id(SharedString::from(format!("combo-row:{name}")))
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
            this.select_face_channel(&label);
            cx.notify();
        }))
        .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(palette::text::COUNT))
                .text_color(palette::success())
                .child(format!("{:.0}%", weight * 100.)),
        )
        .into_any_element()
}

fn frozen(id: &'static str, label: &'static str, tip: &'static str) -> AnyElement {
    btn(id, label)
        .disabled(true)
        .tooltip(tip)
        .into_any_element()
}
