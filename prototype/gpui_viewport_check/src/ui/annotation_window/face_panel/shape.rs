//! 形态键 tab: real shape list for the active action set, weight axis for the
//! selected key, saved mesh asset transfer, and the existing playback/keyframe
//! strip until the unified body-animation timeline lands.
use super::*;
use crate::app::{
    StudioPrototype,
    annotations::{DragKind, preview_channel_names},
};
use crate::ui::palette;
use gpui_kit::StatefulInteractiveElement;
use gpui_kit::prelude::FluentBuilder;
use model_core::face::{control_rig::ControlRig, expression_set::ExpressionSet};

use super::super::face_preview::{axis_bar, key_editor, timeline};

fn preset_summary() -> String {
    let mut total = 0usize;
    let mut counts = Vec::new();
    for option in ExpressionSet::ALL {
        let count = option.file().map_or(0, |file| file.timeline().len());
        total += count;
        counts.push(format!("{count} {}", option.label()));
    }
    format!(
        "四套经典动作共 {total} 个预设条目（{}），按动作集分别管理。",
        counts.join(" · ")
    )
}

pub(super) fn pane(app: &StudioPrototype, cx: &Cx) -> Div {
    let state = app.annotation_state();
    let busy = app.annotation_busy();
    let set = state.expression_set;
    let names = preview_channel_names(&state);
    let has_preview = state.face_preview.is_some();
    let has_mesh = state.preview_mesh.is_some();
    let rig = ControlRig::embedded().ok();
    let effective = effective_controls(&state, &names);

    let generate_label = if has_mesh {
        "清除网格预览"
    } else {
        "生成形态键"
    };
    let generate_tip = if has_mesh {
        "清除当前表情网格预览（工程内形态键缓存保留）"
    } else {
        "按当前动作集计算面部权重并烘焙表情网格"
    };
    let library = section(
        "形态键",
        Some(format!(
            "{} · {} 键",
            set.label(),
            names.len().saturating_sub(1)
        )),
    )
    .child(note(cx, preset_summary(), true))
    .child(hstack(vec![
        accent_if(
            !(busy || (!has_mesh && !has_preview)),
            btn("shape-generate", generate_label)
                .tooltip(generate_tip)
                .disabled(busy || (!has_mesh && !has_preview))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_face_preview(true);
                    cx.notify();
                })),
        )
        .into_any_element(),
        btn("shape-save-asset", "保存网格")
            .tooltip("保存当前动作集形态键顶点位移到工程（不覆盖原始 GLB）")
            .disabled(!can_save_shape(app, &state))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shape_asset(true);
                cx.notify();
            }))
            .into_any_element(),
        btn("shape-read-asset", "读取网格")
            .tooltip("从工程读取当前动作集已保存的形态键网格")
            .disabled(busy || has_mesh || !has_preview)
            .on_click(cx.listener(|this, _, _, cx| {
                this.shape_asset(false);
                cx.notify();
            }))
            .into_any_element(),
    ]))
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
        let value = rig
            .and_then(|rig| rig.amount(&effective, name).ok())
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
    let lo = rig.map_or(0., |rig| rig.minimum(&effective, &current));
    let value = rig
        .and_then(|rig| rig.amount(&effective, &current).ok())
        .unwrap_or(0.);
    let fraction = ((value - lo) / (1. - lo)).clamp(0., 1.);

    let dec_name = current.clone();
    let inc_name = current.clone();
    let weight_axis: AnyElement = if has_preview {
        axis_bar(fraction, DragKind::Shape, None, cx)
    } else {
        note(cx, "生成面部骨架后可拖动形态键权重轴。", true)
    };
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

    let edit = section("范围与编辑", Some(format!("{lo:.2} ～ 1.00")))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(field_box(cx, "最小值", format!("{lo:.2}")))
                .child(field_box(cx, "最大值", "1.00".into())),
        )
        .child(hstack(vec![
            btn("shape-rename", "重命名")
                .disabled(true)
                .tooltip("形态键管理尚未迁移到独立工程")
                .into_any_element(),
            btn("shape-mirror", "镜像")
                .disabled(true)
                .tooltip("形态键镜像尚未迁移到独立工程")
                .into_any_element(),
            btn("shape-copy", "复制")
                .disabled(true)
                .tooltip("形态键复制尚未迁移到独立工程")
                .into_any_element(),
            btn("shape-delete", "删除")
                .text_color(palette::danger())
                .disabled(true)
                .tooltip("形态键删除弹窗尚未迁移到独立工程")
                .into_any_element(),
        ]));

    let manual = section("人工修形", Some("独立修正层".into()))
        .child(note(
            cx,
            "人工修形与自动烘焙数据分开保存；重新生成时保留手动修正。",
            true,
        ))
        .child(
            btn("shape-sculpt", "进入人工修形")
                .disabled(true)
                .tooltip("人工修形工具尚未迁移"),
        )
        .child(
            btn("shape-export", "导出独立 GLB")
                .disabled(true)
                .tooltip("独立 GLB 导出尚未迁移（不覆盖原始模型）"),
        );

    let blocked = busy || app.bake_rx.is_some();
    let keys = section(
        "关键帧与播放",
        Some("时间轴与曲线编辑器暂缓，保留已存动作轨迹".into()),
    )
    .child(timeline(
        app.face_player.as_ref(),
        state.control_frame,
        blocked,
        cx,
    ))
    .child(key_editor(
        state.control_frame,
        set == ExpressionSet::Arkit,
        blocked,
        cx,
    ));

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(library)
        .child(value_section)
        .child(edit)
        .child(manual)
        .child(keys)
}

fn field_box(cx: &Cx, label: &'static str, value: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_1()
        .child(
            div()
                .text_size(px(palette::text::DETAIL))
                .text_color(palette::muted())
                .child(label),
        )
        .child(
            div()
                .flex()
                .items_center()
                .h(px(26.))
                .px(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(palette::border())
                .bg(palette::input())
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(palette::text::COUNT))
                .text_color(palette::muted())
                .child(value),
        )
}
