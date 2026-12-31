//! 面板共用样式：语义色 token、4px 间距阶梯、固定字号层级（规范 1.1）。

use std::{cell::RefCell, rc::Rc};

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use super::editor::{Rect, StageEditor};

/// 面板标题：13px Bold。
pub const TEXT_TITLE: f32 = 13.0;
/// 区块标题/正文行：12px。
pub const TEXT_ROW: f32 = 12.0;
/// 说明、单位、按钮：11px。
pub const TEXT_DETAIL: f32 = 11.0;
/// 计数与轴字母：10px。
pub const TEXT_COUNT: f32 = 10.0;

/// 把元素在窗口本地逻辑像素里的矩形按 key 写进共享表。
///
/// 测量层是不带监听器的画布：GPUI 的命中测试只收集包含该点的 hitbox，
/// 没有 `BlockMouseExceptScroll` 的元素不会挡住下面的按钮。
pub fn rect_probe_into(
    key: String,
    map: Rc<RefCell<std::collections::BTreeMap<String, Rect>>>,
) -> AnyElement {
    canvas(
        move |bounds, _, _| {
            map.borrow_mut()
                .insert(key.clone(), Rect::from_bounds(bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// 语义色按钮：启用/选中/危险/禁用都取自主题 token。
///
/// 外层相对定位的包装层只用来挂测量画布，把按钮实测矩形记进 `rects`，
/// 供 UI 脚本按控件 ID 派发真实鼠标事件。
pub fn button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    enabled: bool,
    active: bool,
    danger: bool,
    rects: &Rc<RefCell<std::collections::BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
    on_click: impl Fn(&mut StageEditor, &mut Context<StageEditor>) + 'static,
) -> AnyElement {
    let accent = cx.theme().colors.accent;
    let accent_fg = cx.theme().colors.accent_foreground;
    let input = cx.theme().colors.input;
    let border = cx.theme().colors.border;
    let muted_fg = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    let danger_color = cx.theme().colors.danger;
    let hover_bg = cx.theme().colors.list_hover;
    let (bg, border_color, fg, hover) = if active {
        (accent, accent, accent_fg, accent)
    } else if !enabled {
        (input, border, muted_fg, input)
    } else if danger {
        (input, border, danger_color, hover_bg)
    } else {
        (input, border, foreground, hover_bg)
    };
    let id: String = id.into();
    let mut element = div()
        .id(id.clone())
        .flex()
        .items_center()
        .justify_center()
        .h(px(24.))
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(border_color)
        .bg(bg)
        .text_size(px(TEXT_ROW))
        .line_height(relative(1.5))
        .text_color(fg)
        .child(label.into().to_string());
    if enabled {
        element = element
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    on_click(this, cx);
                    cx.notify();
                }),
            );
    }
    div()
        .relative()
        .child(element.into_any_element())
        .child(rect_probe_into(id, Rc::clone(rects)))
        .into_any_element()
}

/// 工具条分组分隔线（1px 线宽，不是间距）。
pub fn divider(cx: &Context<StageEditor>) -> AnyElement {
    let border = cx.theme().colors.border;
    div()
        .w(px(1.))
        .h(px(16.))
        .flex_shrink_0()
        .bg(border)
        .into_any_element()
}

/// 区块标题：12px Semibold 次要色。
pub fn section_title(label: impl Into<SharedString>, cx: &Context<StageEditor>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    div()
        .text_size(px(TEXT_ROW))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .child(label.into().to_string())
        .into_any_element()
}

/// 说明/提示文字：11px 次要色。
pub fn muted_text(label: impl Into<SharedString>, cx: &Context<StageEditor>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    div()
        .text_size(px(TEXT_DETAIL))
        .line_height(relative(1.4))
        .text_color(muted)
        .child(label.into().to_string())
        .into_any_element()
}

/// 透明测量层：把元素在窗口本地逻辑像素里的矩形写进共享单元。
pub fn rect_probe(cell: Rc<RefCell<Option<Rect>>>) -> AnyElement {
    canvas(
        move |bounds, _, _| {
            *cell.borrow_mut() = Some(Rect::from_bounds(bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}
