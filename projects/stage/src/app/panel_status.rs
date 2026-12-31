//! 底部状态栏：模式、选中对象、历史条数、视口尺寸/缩放与最近命令结果。

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use super::{
    editor::{BOTTOM_H, StageEditor},
    widgets::TEXT_DETAIL,
};

pub fn status_bar(editor: &StageEditor, cx: &Context<StageEditor>) -> AnyElement {
    let background = cx.theme().colors.popover;
    let border = cx.theme().colors.border;
    let muted = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    let danger = cx.theme().colors.danger;
    let mono = cx.theme().mono_font_family.clone();
    let mode = editor.session.mode();
    let selection = editor
        .selected_id()
        .map(|id| id.as_str().to_string())
        .unwrap_or_else(|| "无".to_string());
    let history = editor.session.history();
    let (vw, vh) = editor.viewport_px;
    let active_camera = editor
        .session
        .active_camera()
        .map(str::to_string)
        .unwrap_or_else(|| "无".to_string());
    let observe = editor.session.observe_mode().label();
    let aspect = editor
        .session
        .output_aspect()
        .map_or("窗口", |value| value.as_str());
    let result_color = if editor.last_error {
        danger
    } else {
        foreground
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(BOTTOM_H))
        .flex_shrink_0()
        .px_3()
        .bg(background)
        .border_t_1()
        .border_color(border)
        .text_size(px(TEXT_DETAIL))
        .line_height(relative(1.4))
        .text_color(muted)
        .child(format!("模式：{}", mode.label()))
        .child(format!("选中：{selection}"))
        .child(div().font_family(mono.clone()).child(format!(
            "历史：撤销 {} / 重做 {}",
            history.undo_len(),
            history.redo_len()
        )))
        .child(
            div()
                .font_family(mono.clone())
                .child(format!("视口：{vw}x{vh} px · scale {:.2}", editor.scale)),
        )
        .child(
            div()
                .font_family(mono)
                .child(format!("机位：{active_camera} · {observe} · {aspect}")),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(result_color)
                .child(format!("最近：{}", editor.last_result)),
        )
        .into_any_element()
}
