//! 左栏机位面板：页签、预设列表、表单与观察控制；按钮全部经会话命令执行。
//!
//! 作者机位编辑按钮只在编辑模式启用；切换机位、观察模式、画幅与镜头移动在运行模式
//! 仍可用，但只改运行时状态，不写作者配置与默认机位。

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::Input;
use gpui_kit::*;
use stage::{
    camera::{CameraMode, CameraPreset, OutputAspect},
    editor::Mode,
};

use super::{
    camera_actions::LeftTab,
    editor::{LEFT_W, Rect, StageEditor},
    widgets::{
        TEXT_COUNT, TEXT_DETAIL, TEXT_ROW, button, muted_text, rect_probe, rect_probe_into,
        section_title,
    },
};

type Rects = Rc<std::cell::RefCell<std::collections::BTreeMap<String, Rect>>>;

pub fn left_tab_bar(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let background = cx.theme().colors.background;
    let border = cx.theme().colors.border;
    let tab = editor.left_tab;
    let rects = &editor.control_rects;
    div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(28.))
        .flex_shrink_0()
        .px_2()
        .bg(background)
        .border_b_1()
        .border_r_1()
        .border_color(border)
        .child(button(
            "tab-scene",
            "场景",
            true,
            tab == LeftTab::Scene,
            false,
            rects,
            cx,
            |this, cx| this.open_left_tab(LeftTab::Scene, cx),
        ))
        .child(button(
            "tab-cameras",
            "机位",
            true,
            tab == LeftTab::Cameras,
            false,
            rects,
            cx,
            |this, cx| this.open_left_tab(LeftTab::Cameras, cx),
        ))
        .into_any_element()
}

fn input_box(editor: &StageEditor, key: &str, aria: &str) -> AnyElement {
    let Some(entity) = editor.camera_input_entity(key) else {
        return div().into_any_element();
    };
    let id = format!("camera-{key}-input");
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .child(
            Input::new(entity)
                .id(SharedString::from(id.clone()))
                .aria_label(SharedString::from(aria.to_string()))
                .small(),
        )
        .child(rect_probe_into(id, Rc::clone(&editor.control_rects)))
        .into_any_element()
}

fn label_chip(text: &str, width: f32, cx: &Context<StageEditor>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    div()
        .w(px(width))
        .flex_shrink_0()
        .text_size(px(TEXT_COUNT))
        .text_color(muted)
        .child(text.to_string())
        .into_any_element()
}

fn preset_row(
    preset: &CameraPreset,
    active: Option<&str>,
    default: Option<&str>,
    edit_mode: bool,
    rects: &Rects,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    let foreground = cx.theme().colors.foreground;
    let id = preset.id.clone();
    let is_active = active == Some(id.as_str());
    let is_default = default == Some(id.as_str());
    let prefix = format!(
        "{}{}",
        if is_default { "★" } else { "" },
        if is_active { "●" } else { "" }
    );
    let load_id = id.clone();
    let use_id = id.clone();
    let default_id = id.clone();
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(TEXT_ROW))
                .text_color(foreground)
                .child(format!("{prefix}{id}")),
        )
        .child(button(
            format!("camera-load:{id}"),
            "载",
            true,
            false,
            false,
            rects,
            cx,
            move |this, cx| this.load_camera_into_inputs(&load_id, cx),
        ))
        .child(button(
            format!("camera-use:{id}"),
            "切",
            true,
            is_active,
            false,
            rects,
            cx,
            move |this, cx| this.switch_camera_from_row(&use_id, cx),
        ))
        .child(button(
            format!("camera-default:{id}"),
            "默",
            edit_mode,
            is_default,
            false,
            rects,
            cx,
            move |this, cx| {
                let _ = this.apply_command(
                    stage::editor::Command::SetDefaultCamera {
                        id: Some(default_id.clone()),
                    },
                    cx,
                );
            },
        ))
        .into_any_element()
}

pub fn cameras_panel(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let background = cx.theme().colors.background;
    let border = cx.theme().colors.border;
    let muted = cx.theme().colors.muted_foreground;
    let warning_color = cx.theme().colors.warning;
    let rects = &editor.control_rects;
    let edit_mode = editor.session.mode() == Mode::Edit;
    let presets = editor.session.camera_presets();
    let active = editor.session.active_camera().map(str::to_string);
    let default = editor.session.default_camera_id();
    let mode = editor.session.observe_mode();
    let aspect = editor.session.output_aspect();
    let transition = editor.camera_transition_secs;
    let warning = editor.session.camera_warning().map(str::to_string);
    let route = editor
        .session
        .last_camera_route()
        .map(|report| report.summary())
        .unwrap_or_else(|| "无".to_string());
    let target = editor
        .session
        .target_object()
        .map(str::to_string)
        .unwrap_or_else(|| "无".to_string());
    let rect = editor.session.render_rect();
    let active_text = active.clone().unwrap_or_else(|| "无".to_string());
    let default_text = default.clone().unwrap_or_else(|| "无".to_string());
    let aspect_text = aspect.map_or("跟随窗口", |value| value.as_str());
    let summary = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(TEXT_DETAIL))
                .text_color(muted)
                .child(format!("活动：{active_text}"))
                .child(format!("默认：{default_text}")),
        )
        .child(
            div()
                .text_size(px(TEXT_DETAIL))
                .text_color(muted)
                .child(format!(
                    "观察：{} · 画幅：{} · 过渡：{transition}s",
                    mode.label(),
                    aspect_text
                )),
        )
        .child(
            div()
                .text_size(px(TEXT_DETAIL))
                .text_color(muted)
                .child(format!(
                    "目标：{target} · 内框：{}x{} @{},{}",
                    rect.width, rect.height, rect.x, rect.y
                )),
        )
        .child(
            div()
                .id("camera-warning")
                .text_size(px(TEXT_DETAIL))
                .line_height(relative(1.35))
                .text_color(if warning.is_some() {
                    warning_color
                } else {
                    muted
                })
                .child(match &warning {
                    Some(message) => format!("提示：{message}"),
                    None => "提示：无".to_string(),
                }),
        )
        .child(
            // 路径摘要（含见证与判定）较长：限制为两行高的独立滚动区，避免挤掉下方
            // 观察控制；完整内容可滚动查看。
            div()
                .id("camera-route-box")
                .w_full()
                .h(px(30.))
                .flex_shrink_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .id("camera-route")
                        .text_size(px(TEXT_DETAIL))
                        .line_height(relative(1.35))
                        .text_color(muted)
                        .child(format!("路径：{route}")),
                ),
        );

    let mut preset_rows: Vec<AnyElement> = Vec::new();
    for preset in &presets {
        preset_rows.push(preset_row(
            preset,
            active.as_deref(),
            default.as_deref(),
            edit_mode,
            rects,
            cx,
        ));
    }
    if preset_rows.is_empty() {
        preset_rows.push(muted_text("没有机位：调整视角后填写 ID 新建", cx));
    }
    // 固定高度并禁止被外层 Flex 压缩：长路径/警告提示换行后列表仍保留 80px
    // 可视区，超出内容由滚轮滚动（R1 的列表曾被压成约 10px 导致按钮不可点）。
    let preset_list = div()
        .relative()
        .flex_shrink_0()
        .h(px(80.))
        .child(
            div()
                .id("camera-list")
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .h_full()
                .overflow_y_scroll()
                .children(preset_rows),
        )
        .child(rect_probe_into("camera-list".to_string(), Rc::clone(rects)));

    let form = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(label_chip("ID", 28.0, cx))
                .child(input_box(editor, "id", "机位 ID")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(label_chip("目标", 28.0, cx))
                .child(input_box(editor, "target", "目标对象 ID")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(label_chip("FOV", 28.0, cx))
                .child(input_box(editor, "fov", "垂直 FOV")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(label_chip("近", 28.0, cx))
                .child(input_box(editor, "near", "近裁面"))
                .child(label_chip("远", 20.0, cx))
                .child(input_box(editor, "far", "远裁面")),
        );

    // 左栏宽 240 逻辑像素：五个操作分两行，避免“清默认”被挤出面板。
    let actions = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(button(
                    "camera-create",
                    "新建",
                    edit_mode,
                    false,
                    false,
                    rects,
                    cx,
                    |this, cx| this.create_camera_from_inputs(cx),
                ))
                .child(button(
                    "camera-update",
                    "更新",
                    edit_mode,
                    false,
                    false,
                    rects,
                    cx,
                    |this, cx| this.update_camera_from_inputs(cx),
                ))
                .child(button(
                    "camera-delete",
                    "删除",
                    edit_mode,
                    false,
                    true,
                    rects,
                    cx,
                    |this, cx| this.delete_camera_from_inputs(cx),
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(button(
                    "camera-default",
                    "设为默认",
                    edit_mode,
                    false,
                    false,
                    rects,
                    cx,
                    |this, cx| this.set_default_camera_from_inputs(cx),
                ))
                .child(button(
                    "camera-default-clear",
                    "清默认",
                    edit_mode,
                    false,
                    false,
                    rects,
                    cx,
                    |this, cx| this.clear_default_camera(cx),
                )),
        );

    let mode_row = div()
        .flex()
        .items_center()
        .gap_1()
        .child(label_chip("观察", 28.0, cx))
        .child(button(
            "cam-mode-free",
            "自由",
            true,
            mode == CameraMode::Free,
            false,
            rects,
            cx,
            |this, cx| this.set_camera_observe_mode(CameraMode::Free, cx),
        ))
        .child(button(
            "cam-mode-orbit",
            "轨道",
            true,
            mode == CameraMode::Orbit,
            false,
            rects,
            cx,
            |this, cx| this.set_camera_observe_mode(CameraMode::Orbit, cx),
        ))
        .child(button(
            "cam-mode-fixed",
            "固定",
            true,
            mode == CameraMode::Fixed,
            false,
            rects,
            cx,
            |this, cx| this.set_camera_observe_mode(CameraMode::Fixed, cx),
        ))
        .child(button(
            "cam-mode-target",
            "目标",
            true,
            mode == CameraMode::Target,
            false,
            rects,
            cx,
            |this, cx| this.set_camera_observe_mode(CameraMode::Target, cx),
        ));

    let aspect_row = div()
        .flex()
        .items_center()
        .gap_1()
        .child(label_chip("画幅", 28.0, cx))
        .child(button(
            "cam-aspect-window",
            "窗口",
            true,
            aspect.is_none(),
            false,
            rects,
            cx,
            |this, cx| this.set_camera_output_aspect(None, cx),
        ))
        .child(button(
            "cam-aspect-16x9",
            "16:9",
            true,
            aspect == Some(OutputAspect::Landscape16x9),
            false,
            rects,
            cx,
            |this, cx| this.set_camera_output_aspect(Some(OutputAspect::Landscape16x9), cx),
        ))
        .child(button(
            "cam-aspect-9x16",
            "9:16",
            true,
            aspect == Some(OutputAspect::Portrait9x16),
            false,
            rects,
            cx,
            |this, cx| this.set_camera_output_aspect(Some(OutputAspect::Portrait9x16), cx),
        ));

    let transition_row = div()
        .flex()
        .items_center()
        .gap_1()
        .child(label_chip("过渡", 28.0, cx))
        .child(button(
            "cam-trans-0",
            "0s",
            true,
            (transition - 0.0).abs() < 1e-6,
            false,
            rects,
            cx,
            |this, cx| this.set_camera_transition(0.0, cx),
        ))
        .child(button(
            "cam-trans-05",
            "0.5s",
            true,
            (transition - 0.5).abs() < 1e-6,
            false,
            rects,
            cx,
            |this, cx| this.set_camera_transition(0.5, cx),
        ))
        .child(button(
            "cam-trans-1",
            "1s",
            true,
            (transition - 1.0).abs() < 1e-6,
            false,
            rects,
            cx,
            |this, cx| this.set_camera_transition(1.0, cx),
        ));

    let fly_row = div()
        .flex()
        .items_center()
        .gap_1()
        .child(label_chip("飞行", 28.0, cx))
        .child(button(
            "cam-fly-forward",
            "前",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_fly(0.5, 0.0, 0.0, cx),
        ))
        .child(button(
            "cam-fly-back",
            "后",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_fly(-0.5, 0.0, 0.0, cx),
        ))
        .child(button(
            "cam-fly-left",
            "左",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_fly(0.0, -0.5, 0.0, cx),
        ))
        .child(button(
            "cam-fly-right",
            "右",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_fly(0.0, 0.5, 0.0, cx),
        ))
        .child(button(
            "cam-fly-up",
            "上",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_fly(0.0, 0.0, 0.5, cx),
        ))
        .child(button(
            "cam-fly-down",
            "下",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_fly(0.0, 0.0, -0.5, cx),
        ));

    let look_row = div()
        .flex()
        .items_center()
        .gap_1()
        .child(label_chip("转向", 28.0, cx))
        .child(button(
            "cam-look-left",
            "左",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_look(15.0, 0.0, cx),
        ))
        .child(button(
            "cam-look-right",
            "右",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_look(-15.0, 0.0, cx),
        ))
        .child(button(
            "cam-look-up",
            "上",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_look(0.0, 10.0, cx),
        ))
        .child(button(
            "cam-look-down",
            "下",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_look(0.0, -10.0, cx),
        ));

    let orbit_row = div()
        .flex()
        .items_center()
        .gap_1()
        .child(label_chip("环绕", 28.0, cx))
        .child(button(
            "cam-orbit-left",
            "左",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_orbit(15.0, 0.0, cx),
        ))
        .child(button(
            "cam-orbit-right",
            "右",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_orbit(-15.0, 0.0, cx),
        ))
        .child(button(
            "cam-orbit-up",
            "上",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_orbit(0.0, 10.0, cx),
        ))
        .child(button(
            "cam-orbit-down",
            "下",
            true,
            false,
            false,
            rects,
            cx,
            |this, cx| this.camera_orbit(0.0, -10.0, cx),
        ));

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
        .child(
            div()
                .id("cameras-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap_1()
                .p_2()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(section_title("机位预设", cx))
                        .child(
                            div()
                                .text_size(px(TEXT_COUNT))
                                .text_color(muted)
                                .child(format!("{} 个", presets.len())),
                        ),
                )
                .child(summary)
                .child(preset_list)
                .child(section_title("编辑（捕获当前视角）", cx))
                .child(form)
                .child(actions)
                .child(section_title("运行时观察（不写作者配置）", cx))
                .child(mode_row)
                .child(aspect_row)
                .child(transition_row)
                .child(fly_row)
                .child(look_row)
                .child(orbit_row),
        )
        .child(rect_probe(Rc::clone(&editor.tree_rect)))
        .into_any_element()
}
