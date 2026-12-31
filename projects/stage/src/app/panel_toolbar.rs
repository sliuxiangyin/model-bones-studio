//! 顶部工具条：模式、变换工具、变换空间与操作提示。

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::Input;
use gpui_kit::*;
use stage::editor::{Mode, TransformKind, TransformSpace};

use super::{
    editor::{Rect, StageEditor, TOP_H},
    widgets::{TEXT_ROW, TEXT_TITLE, button, divider, muted_text, rect_probe_into},
};

pub fn toolbar(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let edit_mode = editor.session.mode() == Mode::Edit;
    let bg = cx.theme().colors.popover;
    let border = cx.theme().colors.border;
    let fg = cx.theme().colors.foreground;
    let rects = &editor.control_rects;
    let has_document = editor.session.document_path().is_some();
    let document_name = editor
        .session
        .document_path()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "未打开文档".to_string());
    div()
        .flex()
        .items_center()
        .gap_2()
        .h(px(TOP_H))
        .flex_shrink_0()
        .px_3()
        .bg(bg)
        .border_b_1()
        .border_color(border)
        .text_size(px(TEXT_ROW))
        .text_color(fg)
        .child(
            div()
                .text_size(px(TEXT_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Stage Editor"),
        )
        .child(mode_group(edit_mode, rects, cx))
        .child(tool_group(editor.tool, edit_mode, rects, cx))
        .child(space_group(editor.space, edit_mode, rects, cx))
        .child(divider(cx))
        .child(muted_text(format!("文档 {document_name}"), cx))
        .child(save_path_field(editor, has_document, edit_mode, rects, cx))
        .child(button(
            "file-save",
            "保存",
            edit_mode,
            false,
            false,
            rects,
            cx,
            |this, cx| this.save_scene(cx),
        ))
        .child(div().flex_1())
        .child(muted_text(
            "拖轴手柄变换 · 空白拖动环绕镜头 · Esc/右键取消",
            cx,
        ))
        .into_any_element()
}

/// 无文档的新场景显示首次保存路径输入；已有文档时隐藏，仅显示文档名。
fn save_path_field(
    editor: &StageEditor,
    has_document: bool,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    if has_document {
        return div().into_any_element();
    }
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(muted_text("保存到", cx))
        .child(
            div()
                .relative()
                .w(px(220.))
                .child(
                    Input::new(&editor.save_path_input)
                        .id(SharedString::from("save-path"))
                        .aria_label(SharedString::from("首次保存路径"))
                        .small()
                        .disabled(!edit_mode),
                )
                .child(rect_probe_into("save-path".to_string(), Rc::clone(rects))),
        )
        .into_any_element()
}

fn mode_group(
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(divider(cx))
        .child(muted_text("模式", cx))
        .child(button(
            "mode-edit",
            "编辑",
            true,
            edit_mode,
            false,
            rects,
            cx,
            |this, cx| this.set_mode(Mode::Edit, cx),
        ))
        .child(button(
            "mode-run",
            "运行",
            true,
            !edit_mode,
            false,
            rects,
            cx,
            |this, cx| this.set_mode(Mode::Run, cx),
        ))
        .into_any_element()
}

fn tool_group(
    tool: TransformKind,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(divider(cx))
        .child(muted_text("工具", cx))
        .child(button(
            "tool-translate",
            "移动",
            edit_mode,
            tool == TransformKind::Translate,
            false,
            rects,
            cx,
            |this, cx| this.set_tool(TransformKind::Translate, cx),
        ))
        .child(button(
            "tool-rotate",
            "旋转",
            edit_mode,
            tool == TransformKind::Rotate,
            false,
            rects,
            cx,
            |this, cx| this.set_tool(TransformKind::Rotate, cx),
        ))
        .child(button(
            "tool-scale",
            "缩放",
            edit_mode,
            tool == TransformKind::Scale,
            false,
            rects,
            cx,
            |this, cx| this.set_tool(TransformKind::Scale, cx),
        ))
        .into_any_element()
}

fn space_group(
    space: TransformSpace,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(divider(cx))
        .child(muted_text("空间", cx))
        .child(button(
            "space-world",
            "世界",
            edit_mode,
            space == TransformSpace::World,
            false,
            rects,
            cx,
            |this, cx| this.set_space(TransformSpace::World, cx),
        ))
        .child(button(
            "space-local",
            "局部",
            edit_mode,
            space == TransformSpace::Local,
            false,
            rects,
            cx,
            |this, cx| this.set_space(TransformSpace::Local, cx),
        ))
        .into_any_element()
}
