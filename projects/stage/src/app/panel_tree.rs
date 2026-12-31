//! 左栏层级树：缩进 16px/层、行高 24，行尾显隐与锁定开关。

use std::{cell::RefCell, rc::Rc};

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use stage::editor::{Command, HierarchyRow};

use super::{
    editor::{LEFT_W, StageEditor},
    widgets::{TEXT_COUNT, TEXT_DETAIL, TEXT_ROW, rect_probe, rect_probe_into, section_title},
};

pub fn tree_panel(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let rows = editor.session.hierarchy();
    let edit_mode = editor.edit_mode();
    let background = cx.theme().colors.background;
    let border = cx.theme().colors.border;
    let muted = cx.theme().colors.muted_foreground;
    let rects = &editor.control_rects;
    let elements: Vec<AnyElement> = rows
        .iter()
        .map(|row| tree_row(row, edit_mode, rects, cx))
        .collect();
    div()
        .relative()
        .flex()
        .flex_col()
        .w(px(LEFT_W))
        .flex_1()
        .min_h_0()
        .bg(background)
        .border_r_1()
        .border_color(border)
        .p_3()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(section_title("层级", cx))
                .child(
                    div()
                        .text_size(px(TEXT_COUNT))
                        .text_color(muted)
                        .child(format!("{} 个实例", rows.len())),
                ),
        )
        .child(
            div()
                .id("tree-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(elements),
        )
        .child(rect_probe(Rc::clone(&editor.tree_rect)))
        .into_any_element()
}

fn tree_row(
    row: &HierarchyRow,
    edit_mode: bool,
    rects: &Rc<RefCell<std::collections::BTreeMap<String, crate::app::editor::Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    let transparent = cx.theme().transparent;
    let list_active = cx.theme().colors.list_active;
    let list_hover = cx.theme().colors.list_hover;
    let foreground = cx.theme().colors.foreground;
    let muted = cx.theme().colors.muted_foreground;
    let warning = cx.theme().colors.warning;
    // 隐藏或锁定（含祖先影响）的行用 muted 文字。
    let text_color = if row.locked || !row.visible {
        muted
    } else {
        foreground
    };
    let background = if row.selected {
        list_active
    } else {
        transparent
    };
    let hover_bg = if row.selected {
        list_active
    } else {
        list_hover
    };
    let eye_color = if edit_mode && row.own_visible {
        foreground
    } else {
        muted
    };
    let lock_color = if edit_mode && row.own_locked {
        warning
    } else {
        muted
    };
    let selected_id = row.id.clone();
    let row_id = format!("tree-row:{}", row.id.as_str());
    let row_element = div()
        .id(row_id.clone())
        .flex()
        .items_center()
        .gap_1()
        .h(px(24.))
        .flex_shrink_0()
        .pl(px(12.0 + 16.0 * row.depth as f32))
        .pr_2()
        .rounded_md()
        .bg(background)
        .hover(move |style| style.bg(hover_bg))
        .cursor_pointer()
        .text_size(px(TEXT_ROW))
        .line_height(relative(1.5))
        .text_color(text_color)
        .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
        .child(eye_chip(row, edit_mode, eye_color, rects, cx))
        .child(lock_chip(row, edit_mode, lock_color, rects, cx))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.apply_command(
                    Command::Select {
                        ids: vec![selected_id.clone()],
                    },
                    cx,
                );
                cx.notify();
            }),
        );
    div()
        .relative()
        .child(row_element.into_any_element())
        .child(rect_probe_into(row_id, Rc::clone(rects)))
        .into_any_element()
}

fn eye_chip(
    row: &HierarchyRow,
    edit_mode: bool,
    color: Hsla,
    rects: &Rc<RefCell<std::collections::BTreeMap<String, crate::app::editor::Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    let label = if row.own_visible { "显" } else { "隐" };
    let id = row.id.clone();
    let next = !row.own_visible;
    chip_button(
        format!("tree-eye:{}", row.id.as_str()),
        label,
        color,
        edit_mode,
        rects,
        cx,
        move |this, cx| {
            this.apply_command(
                Command::SetVisible {
                    id: id.clone(),
                    visible: next,
                },
                cx,
            );
        },
    )
}

fn lock_chip(
    row: &HierarchyRow,
    edit_mode: bool,
    color: Hsla,
    rects: &Rc<RefCell<std::collections::BTreeMap<String, crate::app::editor::Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    let label = if row.own_locked { "锁" } else { "解" };
    let id = row.id.clone();
    let next = !row.own_locked;
    chip_button(
        format!("tree-lock:{}", row.id.as_str()),
        label,
        color,
        edit_mode,
        rects,
        cx,
        move |this, cx| {
            this.apply_command(
                Command::SetLocked {
                    id: id.clone(),
                    locked: next,
                },
                cx,
            );
        },
    )
}

fn chip_button(
    id: String,
    label: &'static str,
    color: Hsla,
    enabled: bool,
    rects: &Rc<RefCell<std::collections::BTreeMap<String, crate::app::editor::Rect>>>,
    cx: &mut Context<StageEditor>,
    on_click: impl Fn(&mut StageEditor, &mut Context<StageEditor>) + 'static,
) -> AnyElement {
    let hover = cx.theme().colors.list_hover;
    let probe_id = id.clone();
    let mut chip = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(20.))
        .h(px(20.))
        .flex_shrink_0()
        .rounded_md()
        .text_size(px(TEXT_DETAIL))
        .line_height(relative(1.4))
        .text_color(color)
        .child(label);
    if enabled {
        chip = chip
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
        .child(chip.into_any_element())
        .child(rect_probe_into(probe_id, Rc::clone(rects)))
        .into_any_element()
}
