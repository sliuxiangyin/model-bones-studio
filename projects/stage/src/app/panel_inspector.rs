//! 右栏检查器：对象信息、数值变换输入与结构操作按钮（锁定/运行模式禁用）。

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::Input;
use gpui_kit::*;
use stage::editor::{Command, Mode};

use super::{
    editor::{RIGHT_W, Rect, StageEditor},
    widgets::{TEXT_COUNT, TEXT_DETAIL, TEXT_ROW, TEXT_TITLE, button, rect_probe, section_title},
};

pub fn inspector_panel(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let background = cx.theme().colors.background;
    let border = cx.theme().colors.border;
    let foreground = cx.theme().colors.foreground;
    div()
        .relative()
        .flex()
        .flex_col()
        .w(px(RIGHT_W))
        .h_full()
        .flex_shrink_0()
        .bg(background)
        .border_l_1()
        .border_color(border)
        .p_3()
        .gap_2()
        .child(
            div()
                .text_size(px(TEXT_TITLE))
                .font_weight(FontWeight::BOLD)
                .text_color(foreground)
                .child("检查器"),
        )
        .child(info_card(editor, cx))
        .child(transform_card(editor, cx))
        .child(actions_card(editor, cx))
        .child(snap_card(editor, cx))
        .child(rect_probe(Rc::clone(&editor.inspector_rect)))
        .into_any_element()
}

fn card(cx: &Context<StageEditor>, children: Vec<AnyElement>) -> AnyElement {
    let background = cx.theme().colors.popover;
    let border = cx.theme().colors.border;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(background)
        .border_1()
        .border_color(border)
        .children(children)
        .into_any_element()
}

fn info_row(cx: &Context<StageEditor>, label: &str, value: &str) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(TEXT_DETAIL))
        .line_height(relative(1.4))
        .child(
            div()
                .w(px(48.))
                .flex_shrink_0()
                .text_color(muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(TEXT_ROW))
                .text_color(foreground)
                .child(value.to_string()),
        )
        .into_any_element()
}

fn info_card(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    let mut children = vec![section_title("对象", cx)];
    let Some(instance) = editor.selected_instance() else {
        children.push(
            div()
                .text_size(px(TEXT_DETAIL))
                .line_height(relative(1.4))
                .text_color(muted)
                .child("未选中对象：点击层级行或视口表面")
                .into_any_element(),
        );
        return card(cx, children);
    };
    let scene = editor.session.scene();
    let visible = scene.effective_visible(&instance.id);
    let locked = scene.effective_locked(&instance.id);
    let mut missing_reason: Option<String> = None;
    let asset_text = match &instance.asset {
        Some(asset) => match editor.session.asset(asset) {
            Some(entry) => {
                if let Some(reason) = &entry.missing {
                    missing_reason = Some(reason.clone());
                    let relative = entry
                        .relative_path
                        .as_ref()
                        .map(|path| path.display().to_string())
                        .or_else(|| entry.path.as_ref().map(|path| path.display().to_string()))
                        .unwrap_or_default();
                    format!("{} · {}（缺失占位）", asset.as_str(), relative)
                } else {
                    match &entry.path {
                        Some(path) => {
                            let name = path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            format!("{} · {}", asset.as_str(), name)
                        }
                        None => asset.as_str().to_string(),
                    }
                }
            }
            None => format!("{}（未登记）", asset.as_str()),
        },
        None => "分组（无资产）".to_string(),
    };
    let parent = instance
        .parent
        .as_ref()
        .map(|parent| parent.as_str().to_string())
        .unwrap_or_else(|| "无".to_string());
    let visible_text = format!(
        "{}（自身{}）",
        if visible { "可见" } else { "隐藏" },
        if instance.visible { "可见" } else { "隐藏" }
    );
    let locked_text = format!(
        "{}（自身{}）",
        if locked { "已锁定" } else { "未锁定" },
        if instance.locked {
            "锁定"
        } else {
            "未锁定"
        }
    );
    children.push(info_row(cx, "名称", &instance.name));
    children.push(info_row(cx, "ID", instance.id.as_str()));
    children.push(info_row(cx, "资产", &asset_text));
    if let Some(reason) = &missing_reason {
        children.push(info_row(cx, "缺失", reason));
    }
    children.push(info_row(cx, "父节点", &parent));
    children.push(info_row(cx, "可见", &visible_text));
    children.push(info_row(cx, "锁定", &locked_text));
    card(cx, children)
}

fn transform_card(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let disabled = !editor.selected_editable();
    let muted = cx.theme().colors.muted_foreground;
    let mut children = vec![section_title("变换（局部）", cx)];
    for (label, start) in [("平移", 0usize), ("旋转 °", 3), ("缩放", 6)] {
        let mut fields = div().flex().items_center().gap_1();
        for (axis, name) in ["X", "Y", "Z"].iter().enumerate() {
            let index = start + axis;
            fields = fields.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(TEXT_COUNT))
                            .text_color(muted)
                            .child(*name),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&editor.fields[index])
                                // 稳定 ID 与无障碍标签：事件派发测试与读屏都按名字定位。
                                .id(SharedString::from(format!("field-{}", index + 1)))
                                .aria_label(SharedString::from(format!("{label} {name}")))
                                .small()
                                .disabled(disabled),
                        ),
                    ),
            );
        }
        children.push(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(TEXT_DETAIL))
                        .line_height(relative(1.4))
                        .text_color(muted)
                        .child(label),
                )
                .child(fields)
                .into_any_element(),
        );
    }
    card(cx, children)
}

fn actions_card(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let edit_mode = editor.session.mode() == Mode::Edit;
    let has_selection = editor.selected_id().is_some();
    let locked = editor.selected_locked();
    let editable = edit_mode && has_selection && !locked;
    let history = editor.session.history();
    let can_undo = edit_mode && history.can_undo();
    let can_redo = edit_mode && history.can_redo();
    let mut children = vec![
        section_title("操作", cx),
        action_buttons(editable, can_undo, can_redo, &editor.control_rects, cx),
    ];
    if let Some(note) = actions_note(edit_mode, has_selection && locked, cx) {
        children.push(note);
    }
    card(cx, children)
}

fn snap_card(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    let text = editor
        .session
        .last_snap()
        .map(|report| report.summary())
        .unwrap_or_else(|| "尚未执行贴合：选中未锁定对象后点击“贴合”".to_string());
    card(
        cx,
        vec![
            section_title("贴合支撑", cx),
            div()
                .id("snap-report")
                .text_size(px(TEXT_DETAIL))
                .line_height(relative(1.4))
                .text_color(if editor.session.last_snap().is_some() {
                    foreground
                } else {
                    muted
                })
                .child(text)
                .into_any_element(),
        ],
    )
}

fn action_buttons(
    editable: bool,
    can_undo: bool,
    can_redo: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap_2()
        .child(button(
            "act-duplicate",
            "复制",
            editable,
            false,
            false,
            rects,
            cx,
            |this, cx| this.duplicate_selected(cx),
        ))
        .child(button(
            "act-snap",
            "贴合",
            editable,
            false,
            false,
            rects,
            cx,
            |this, cx| {
                if let Some(id) = this.selected_id() {
                    this.apply_command(Command::SnapToSupport { id }, cx);
                }
            },
        ))
        .child(button(
            "act-delete",
            "删除",
            editable,
            false,
            true,
            rects,
            cx,
            |this, cx| {
                if let Some(id) = this.selected_id() {
                    this.apply_command(Command::Delete { id }, cx);
                }
            },
        ))
        .child(button(
            "act-undo",
            "撤销",
            can_undo,
            false,
            false,
            rects,
            cx,
            |this, cx| {
                this.apply_command(Command::Undo, cx);
            },
        ))
        .child(button(
            "act-redo",
            "重做",
            can_redo,
            false,
            false,
            rects,
            cx,
            |this, cx| {
                this.apply_command(Command::Redo, cx);
            },
        ))
        .child(button(
            "act-frame",
            "取景",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| {
                this.apply_command(Command::ViewFrame, cx);
            },
        ))
        .into_any_element()
}

fn actions_note(
    edit_mode: bool,
    locked: bool,
    cx: &mut Context<StageEditor>,
) -> Option<AnyElement> {
    let muted = cx.theme().colors.muted_foreground;
    let text = if !edit_mode {
        "运行模式：编辑按钮与输入框已禁用，权限由命令入口拒绝"
    } else if locked {
        "对象或祖先已锁定：可查看属性，禁止修改"
    } else {
        return None;
    };
    Some(
        div()
            .text_size(px(TEXT_DETAIL))
            .line_height(relative(1.4))
            .text_color(muted)
            .child(text)
            .into_any_element(),
    )
}
