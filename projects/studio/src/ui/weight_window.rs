//! 编辑模式的权重涂抹抽屉：工具按钮、涂抹/擦除、力度、衰减、笔刷大小与清除权重。
//!
//! 布局与交互沿用 `pose_window` / `annotation_window`：展开时贴视口右缘，收起时缩成
//! 右侧坐标轴（view gizmo）下方的一个工具按钮；原生子窗口按同一矩形让位（`drawer_rect`）。
//! 样式遵循《UI-样式规范-gpui-kit-1.1》：只用语义色与 palette、4px 间距阶梯、
//! 面板标题 13 / ROW 12 / DETAIL 11 / COUNT 10 的字号层级，不写死 `rgb()`。

use super::annotation_window::{COLLAPSED_WIDTH, PANEL_WIDTH, RAIL_HEIGHT, rail_top};
use crate::app::{AppMode, BrushTool, StudioPrototype};
use crate::ui::{palette, widgets::panel_title};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Placement, Sizable};
use gpui_kit::*;

/// 面板上的滑杆条数：力度 / 衰减 / 笔刷大小。
pub(crate) const SLIDER_COUNT: usize = 3;

/// 展开面板在原生子窗口上占用的矩形。
pub(crate) fn drawer_rect(
    app: &StudioPrototype,
) -> Option<crate::app::native_viewport::OverlayCutout> {
    // 只在编辑模式出现；雕刻与标注抽屉各自占位时让位，避免两个面板叠在一起。
    if app.app_mode != AppMode::Edit || app.sculpt_camera.is_some() || !app.weight_brush.open {
        return None;
    }
    let (_, _, w, h) = app.image_rect?;
    if w <= 0. || h <= 0. {
        return None;
    }
    Some(crate::app::native_viewport::OverlayCutout {
        x: (w - PANEL_WIDTH).max(0.0),
        y: 0.0,
        width: PANEL_WIDTH.min(w),
        height: h,
    })
}

/// 收起状态的工具按钮矩形（右侧坐标轴下方）。
fn rail_top_rect(app: &StudioPrototype) -> Option<(f32, f32, f32)> {
    if app.app_mode != AppMode::Edit || app.sculpt_camera.is_some() || app.weight_brush.open || app.partition.is_some() {
        return None;
    }
    let (_, _, w, h) = app.image_rect?;
    if w <= 0. || h <= 0. {
        return None;
    }
    Some((rail_top(h), COLLAPSED_WIDTH, RAIL_HEIGHT * 3.))
}

/// 收起状态按钮对应的原生子窗口让位矩形。
pub(crate) fn rail_cutout(
    app: &StudioPrototype,
) -> Option<crate::app::native_viewport::OverlayCutout> {
    let (y, width, height) = rail_top_rect(app)?;
    let (_, _, w, h) = app.image_rect?;
    Some(crate::app::native_viewport::OverlayCutout {
        x: (w - width).max(0.0),
        y,
        width: width.min(w),
        height: height.min(h - y),
    })
}

/// 坐标轴下方的工具按钮（GPUI 绘制，与姿态/标注同一视觉与命中口径）。
pub(crate) fn rail_button(
    app: &StudioPrototype,
    cx: &Context<StudioPrototype>,
) -> Option<AnyElement> {
    let (y, width, height) = rail_top_rect(app)?;
    let row = (RAIL_HEIGHT - 8.).max(20.);
    let busy = app.model_open_rx.is_some() || app.auto_detect_rx.is_some()
        || app.bake_rx.is_some() || app.annotation_job_rx.is_some() || app.shared_rig.get().is_none();
    let button = Button::new("open-weight-brush")
        .ghost()
        .size(px(22.))
        .h(px(row))
        .p_0()
        .rounded_md()
        .text_color(palette::muted())
        .icon(Icon::new(IconName::Brush).with_size(px(13.)))
        .accessibility_label("权重涂抹")
        .tooltip("权重涂抹")
        .tooltip_placement(Placement::Right)
        .on_click(cx.listener(|this, _, _, cx| this.toggle_weight_brush(cx)));
    Some(
        div()
            .absolute()
            .right_0()
            .top(px(y))
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(palette::topbar())
            .child(button)
            .child(
                Button::new("open-body-regions")
                    .ghost()
                    .size(px(22.))
                    .h(px(row))
                    .p_0()
                    .rounded_md()
                    .text_color(palette::muted())
                    .icon(Icon::new(IconName::Layers).with_size(px(13.)))
                    .accessibility_label("身体分区")
                    .disabled(busy)
                    .tooltip(if busy { "身体分区 · 请等待加载、识别或保存完成" } else { "身体分区 · 自动识别与手动校正" })
                    .tooltip_placement(Placement::Right)
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(path) = app.model_path.clone() {
                            app.prepare_partition(path, true, cx);
                        }
                    })),
            )
            .child(
                Button::new("recalculate-body-binding")
                    .ghost()
                    .size(px(22.))
                    .h(px(row))
                    .p_0()
                    .rounded_md()
                    .text_color(palette::muted())
                    .icon(Icon::new(IconName::RotateCcw).with_size(px(13.)))
                    .accessibility_label("重新计算绑定")
                    .disabled(busy)
                    .tooltip("重新计算绑定 · 使用已确认的身体分区和已保存的手绘权重")
                    .tooltip_placement(Placement::Right)
                    .on_click(cx.listener(|app, _, _, cx| app.recalculate_binding(cx))),
            )
            .into_any_element(),
    )
}

pub(crate) fn drawer(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> Option<AnyElement> {
    let rect = drawer_rect(app)?;
    let sliders = app.weight_sliders.clone();
    let note = app.weight_brush_note();
    let tool = app.weight_brush.tool;
    let values = (
        app.weight_brush.strength,
        app.weight_brush.falloff,
        app.weight_brush.radius,
    );
    let bone = app.selected().and_then(|index| {
        app.shared_rig.get().and_then(|rig| {
            rig.skeleton
                .bones
                .get(index)
                .map(|b| (b.name.clone(), b.deform))
        })
    });
    let status = app.weight_brush.status_line.clone();
    let panel = div()
        .id("weight-brush-drawer")
        .absolute()
        .right_0()
        .top(px(rect.y))
        .w(px(rect.width))
        .h(px(rect.height))
        .text_color(palette::fg())
        .text_size(px(palette::text::ROW))
        .line_height(relative(1.5))
        .border_color(cx.theme().border)
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(palette::panel())
        .border_l_1()
        .shadow(vec![
            BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.)),
        ])
        // 面板吃掉鼠标事件，避免拖滑杆时顺带旋转相机。
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation());
    let body = div()
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .p_3()
        .flex()
        .flex_col()
        .gap_3()
        .child(target_card(
            bone.as_ref().map(|(name, deform)| (name.clone(), *deform)),
            cx,
        ))
        .child(tool_card(tool, cx))
        .child(params_card(sliders, values, cx))
        .child(history_row(app, cx))
        .child(clear_card(app.weight_brush.confirm_clear.is_some(), cx))
        .child(status_card(&status, cx))
        .children(note.as_deref().map(hint_card));
    Some(
        panel
            .child(header(cx))
            .child(body)
            .child(footer(app, cx))
            .into_any_element(),
    )
}

/// 底部固定操作栏：左侧关闭面板，右侧保存权重。
///
/// 与「标注」操作面板同一口径（`annotation_window::drawer_footer`）：操作按钮固定在
/// 面板底部，不随上面的内容滚动；保存只写模型旁的 `.weights.json`。
fn footer(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let save = &app.weight_brush.save;
    let text = if save.busy() {
        save.message.clone()
    } else if save.dirty() {
        if save.message.is_empty() {
            "有未保存的权重 · Ctrl + S 保存".to_string()
        } else {
            format!("有未保存的权重 · {}", save.message)
        }
    } else if save.message.is_empty() {
        "Ctrl + S 保存 · 重开模型自动载入".to_string()
    } else {
        save.message.clone()
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px(px(12.))
        .py(px(10.))
        .border_t_1()
        .border_color(cx.theme().border)
        .flex_shrink_0()
        .child(
            div()
                .text_size(px(palette::text::COUNT))
                .text_color(if save.dirty() {
                    palette::warning()
                } else {
                    palette::muted()
                })
                .child(text),
        )
        .child(footer_buttons(save.busy(), cx))
        .into_any_element()
}

/// 底栏两个操作：左侧关闭面板，右侧保存权重。
fn footer_buttons(busy: bool, cx: &Context<StudioPrototype>) -> AnyElement {
    div()
        .flex()
        .gap_2()
        .child(
            Button::new("close-weight-brush")
                .small()
                .flex_1()
                .h(px(32.))
                .rounded(px(8.))
                .text_size(px(palette::text::ROW))
                .border_1()
                .border_color(cx.theme().border)
                .bg(palette::topbar())
                .text_color(palette::fg())
                .label("关闭")
                .tooltip("关闭权重涂抹面板，已涂抹的权重保留")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_weight_brush(cx))),
        )
        .child(
            Button::new("paint-save")
                .small()
                .flex_1()
                .h(px(32.))
                .rounded(px(8.))
                .text_size(px(palette::text::ROW))
                .font_weight(FontWeight::SEMIBOLD)
                .border_1()
                .border_color(palette::fg())
                .bg(palette::fg())
                .text_color(palette::panel())
                .label(if busy { "保存中…" } else { "保存" })
                .disabled(busy)
                .tooltip("Ctrl + S · 写入模型旁的 .weights.json")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_painted_weights();
                    cx.notify();
                })),
        )
        .into_any_element()
}

fn header(cx: &Context<StudioPrototype>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(12.))
        .pt(px(12.))
        .pb(px(8.))
        .flex_shrink_0()
        .gap_2()
        .child(panel_title("权重涂抹"))
        .child(div().flex_1())
        .child(
            Button::new("close-weight-drawer")
                .ghost()
                .rounded(px(5.))
                .text_size(px(palette::text::ROW))
                .text_color(palette::muted())
                .px(px(6.))
                .py(px(2.))
                .h(px(23.5))
                .label("×")
                .tooltip("收起权重涂抹面板")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_weight_brush(cx))),
        )
        .into_any_element()
}

/// 卡片外壳：与检查器一致的 card 底 + border 描边 + p_3 + gap_2。
fn card(title: &'static str, cx: &Context<StudioPrototype>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(palette::card())
        .child(
            div()
                .text_size(px(palette::text::ROW))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette::muted())
                .child(title),
        )
}

/// 目标骨骼：未选中时说明原因，选中控制骨时说明不可涂抹。
fn target_card(bone: Option<(String, bool)>, cx: &Context<StudioPrototype>) -> AnyElement {
    let (text, warning) = match &bone {
        None => ("请先在骨骼列表或视口里选中一根变形骨。".to_string(), true),
        Some((name, false)) => (format!("{name} 是控制骨，不参与蒙皮，无法涂抹。"), true),
        Some((name, true)) => (format!("当前目标：{name}"), false),
    };
    card("目标骨骼", cx)
        .child(
            div()
                .text_size(px(palette::text::DETAIL))
                .line_height(relative(1.4))
                .text_color(if warning {
                    palette::warning()
                } else {
                    palette::fg()
                })
                .child(text),
        )
        .into_any_element()
}

/// 涂抹 / 擦除 两把笔。
fn tool_card(active: BrushTool, cx: &Context<StudioPrototype>) -> AnyElement {
    let mut row = div().flex().gap_1().items_center();
    for tool in [BrushTool::Paint, BrushTool::Erase] {
        let on = tool == active;
        row = row.child(
            Button::new(format!("weight-tool-{}", tool.label()))
                .xsmall()
                .flex_1()
                .min_w_0()
                .h(px(25.))
                .px_0()
                .rounded_md()
                .text_size(px(palette::text::DETAIL))
                .label(tool.label())
                .tooltip(if on {
                    "当前笔型"
                } else {
                    "切换到该笔型"
                })
                .bg(if on {
                    palette::toggle_on()
                } else {
                    palette::control()
                })
                .border_1()
                .border_color(if on {
                    palette::toggle_on_border()
                } else {
                    palette::border()
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_weight_tool(tool, cx))),
        );
    }
    card("画笔", cx)
        .child(row)
        .child(
            div()
                .text_size(px(palette::text::DETAIL))
                .line_height(relative(1.4))
                .text_color(palette::muted())
                .child("按住 Ctrl + 左键涂抹或擦除，松开任一键收笔。右键取消当前笔。"),
        )
        .into_any_element()
}

/// 力度 / 衰减 / 笔刷大小三条滑杆。
fn params_card(
    sliders: Vec<Entity<SliderState>>,
    values: (f32, f32, f32),
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let mut out = card("参数", cx);
    for (index, (label, hint, value)) in [
        ("力度", "每次涂抹的影响强度", values.0),
        ("衰减", "中心强、边缘弱的过渡程度", values.1),
        ("笔刷大小", "圆圈半径（屏幕像素）", values.2),
    ]
    .iter()
    .enumerate()
    {
        let Some(slider) = sliders.get(index).cloned() else {
            continue;
        };
        out = out.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(palette::text::DETAIL))
                                .text_color(palette::fg())
                                .child(*label),
                        )
                        .child(
                            div()
                                .text_size(px(palette::text::COUNT))
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(palette::muted())
                                .child(format!("{value:.2}")),
                        ),
                )
                .child(Slider::new(&slider))
                .child(
                    div()
                        .text_size(px(palette::text::COUNT))
                        .line_height(relative(1.4))
                        .text_color(palette::muted())
                        .child(*hint),
                ),
        );
    }
    out.into_any_element()
}

fn history_row(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let (undo, redo) = app.weight_counts();
    let mut row = div().flex().gap_2();
    for (forward, name, count, keys) in [
        (false, "撤销", undo, "Ctrl + Z"),
        (true, "恢复", redo, "Ctrl + Shift + Z"),
    ] {
        row = row.child(
            Button::new(format!("weight-history-{forward}"))
                .xsmall()
                .flex_1()
                .rounded_md()
                .label(format!("{name}  {count}"))
                .tooltip(keys)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.step_weight_history(forward);
                    cx.notify();
                })),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(row)
        .child(
            div()
                .text_color(palette::muted())
                .text_size(px(palette::text::COUNT))
                .child("Ctrl + Z 撤销 · Ctrl + Shift + Z 恢复"),
        )
        .into_any_element()
}

/// 确认时重新校验目标骨骼，清除操作独立记一步。
fn clear_card(confirm: bool, cx: &Context<StudioPrototype>) -> AnyElement {
    card("清除权重", cx)
        .child(
            div()
                .text_size(px(palette::text::DETAIL))
                .line_height(relative(1.4))
                .text_color(palette::muted())
                .child("把当前骨骼对全部顶点的权重交还给其他骨骼；只受它影响的区域会保留并提示。"),
        )
        .children(confirm.then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_color(palette::warning())
                        .child("确认清除当前骨骼在整个主体上的权重？"),
                )
                .child(
                    Button::new("weight-cancel-clear")
                        .xsmall()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.weight_brush.confirm_clear = None;
                            cx.notify();
                        })),
                )
        }))
        .child(
            Button::new("weight-clear-bone")
                .xsmall()
                .h(px(25.))
                .rounded_md()
                .text_size(px(palette::text::DETAIL))
                .label(if confirm {
                    "确认清除"
                } else {
                    "清除当前骨骼权重"
                })
                .tooltip("清除当前选中骨骼的权重（可撤销）")
                .bg(palette::control())
                .border_1()
                .border_color(palette::border())
                .on_click(cx.listener(|this, _, _, cx| this.clear_weight_bone(cx))),
        )
        .into_any_element()
}

/// 上一次操作的结果（改了多少点、多少区域被保留）。
fn status_card(text: &str, cx: &Context<StudioPrototype>) -> AnyElement {
    card("本次操作", cx)
        .child(
            div()
                .text_size(px(palette::text::DETAIL))
                .line_height(relative(1.4))
                .text_color(palette::muted())
                .child(text.to_string()),
        )
        .into_any_element()
}

/// 需要用户注意的提示（未选骨骼等），用 warning 语义色。
fn hint_card(text: &str) -> AnyElement {
    div()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(palette::warning())
        .text_size(px(palette::text::DETAIL))
        .line_height(relative(1.4))
        .text_color(palette::warning())
        .child(text.to_string())
        .into_any_element()
}

/// 滑杆实体延迟创建，与形态键滑杆同一套做法（面板打开时才需要）。
///
/// 初值取当前笔刷参数：`SliderState::new()` 的值是 0，只会被钳到各自行程下限，
/// 与面板显示的力度/衰减/笔刷大小对不上。每次打开面板都按当前参数重建滑杆，
/// 保证滑杆位置、数字读数与实际参数三者一致（换模型会重置参数）。
impl StudioPrototype {
    pub(crate) fn sync_weight_sliders(&mut self, cx: &mut Context<Self>) {
        let params = [
            (0.05_f32, 1.0_f32, 0.05_f32, self.weight_brush.strength),
            (0.0_f32, 1.0_f32, 0.05_f32, self.weight_brush.falloff),
            (10.0_f32, 300.0_f32, 5.0_f32, self.weight_brush.radius),
        ];
        debug_assert_eq!(params.len(), SLIDER_COUNT);
        self.weight_sliders.clear();
        for (index, (min, max, step, value)) in params.iter().enumerate() {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(*min)
                    .max(*max)
                    .step(*step)
                    .default_value(*value)
            });
            let slot = index;
            cx.subscribe(&slider, move |this, _entity, event: &SliderEvent, cx| {
                if let SliderEvent::Change(SliderValue::Single(value)) = event {
                    match slot {
                        0 => this.set_weight_strength(*value, cx),
                        1 => this.set_weight_falloff(*value, cx),
                        _ => this.set_weight_radius(*value, cx),
                    }
                }
            })
            .detach();
            self.weight_sliders.push(slider);
        }
    }
}
