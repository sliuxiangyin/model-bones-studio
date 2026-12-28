use super::*;

/// Pose drawer content: view preset, skeleton-overlay toggle, controller
/// list (click selects, value column mirrors the pose state) and the probe
/// buttons kept from the previous panel. Hosted by `ui::pose_window`.
pub(crate) fn pose_panel(this: &StudioPrototype, cx: &mut Context<StudioPrototype>) -> AnyElement {
    use crate::pose::{ControllerSide, controllers_in_group};

    let (group, side) = this.pose_focus();
    let hand_left = !matches!(side, Some(ControllerSide::Right));
    let selected = this.pose_selected;
    let show_bones = this.pose_show_bones;
    let mono = cx.theme().mono_font_family.clone();

    let section_heading = |label: &'static str| -> AnyElement {
        div()
            .text_size(px(11.))
            .line_height(relative(1.4))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(palette::muted())
            .child(label)
            .into_any_element()
    };

    let view_button = |label: &'static str,
                       view: crate::app::PoseView,
                       active: bool,
                       cx: &mut Context<StudioPrototype>|
     -> AnyElement {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .h(px(23.))
            .rounded(px(5.))
            .border_1()
            .border_color(if active {
                palette::accent()
            } else {
                palette::border()
            })
            .bg(if active {
                palette::accent().alpha(0.22)
            } else {
                palette::control()
            })
            .text_size(px(11.))
            .line_height(relative(1.3))
            .text_color(if active {
                palette::fg()
            } else {
                palette::muted()
            })
            .cursor_pointer()
            .hover(|style| style.bg(palette::accent().alpha(0.18)))
            .child(label)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    match view {
                        // Clicking the hand button while already in a hand close-up
                        // flips to the other hand, matching key 3.
                        crate::app::PoseView::Hand(_) => this.toggle_hand_view(),
                        other => this.set_pose_view(other),
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
    };

    let visible_hand_ids: Option<Vec<&'static str>> = if group == crate::pose::ControllerGroup::Hand
    {
        Some(
            this.pose_layout()
                .into_iter()
                .map(|layout| layout.id)
                .collect(),
        )
    } else {
        None
    };
    let controller_rows: Vec<AnyElement> = controllers_in_group(group)
        .filter(|def| {
            visible_hand_ids
                .as_ref()
                .map_or(true, |ids| ids.iter().any(|id| *id == def.id))
        })
        .map(|def| {
            let color: Hsla = match def.side {
                ControllerSide::Center => rgb(0xffbe37).into(),
                ControllerSide::Left => rgb(0x41cdff).into(),
                ControllerSide::Right => rgb(0xff699b).into(),
            };
            let is_selected = selected == Some(def.id);
            let value = this.pose_controller_value(def);
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(21.))
                .px(px(6.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|style| style.bg(palette::hover()));
            if is_selected {
                row = row.bg(palette::accent().alpha(0.24));
            }
            row.child(
                div()
                    .w(px(7.))
                    .h(px(7.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(color),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .line_height(relative(1.3))
                    .text_color(palette::fg())
                    .child(def.label),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(mono.clone())
                    .text_size(px(10.))
                    .line_height(relative(1.3))
                    .text_color(palette::muted())
                    .child(value),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if this.pose_modal.is_some() {
                        this.confirm_pose_modal();
                    }
                    if this.pose_group() != def.group {
                        return;
                    }
                    this.select_pose_controller(Some(def.id));
                    cx.notify();
                }),
            )
            .into_any_element()
        })
        .collect();

    let show_bones_row = div()
        .id("pose-show-bones")
        .flex()
        .items_center()
        .gap(px(7.))
        .h(px(24.))
        .px(px(6.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|style| style.bg(palette::hover()))
        .child(
            div()
                .w(px(13.))
                .h(px(13.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.))
                .border_1()
                .border_color(if show_bones {
                    palette::accent()
                } else {
                    palette::border()
                })
                .bg(if show_bones {
                    palette::accent()
                } else {
                    palette::input()
                })
                .child(if show_bones {
                    div()
                        .text_size(px(10.))
                        .text_color(palette::accent_fg())
                        .child("✓")
                        .into_any_element()
                } else {
                    div().into_any_element()
                }),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(palette::fg())
                .child("显示骨骼（叠加）"),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(px(10.))
                .text_color(palette::muted())
                .child(if show_bones { "60 骨" } else { "已隐藏" }),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.pose_show_bones = !this.pose_show_bones;
                cx.notify();
            }),
        );

    let group_label = match group {
        crate::pose::ControllerGroup::Body => "控制器 · 人体（10）",
        crate::pose::ControllerGroup::Face => "控制器 · 面部（7）",
        crate::pose::ControllerGroup::Hand => "控制器 · 手指（5）",
    };
    let hand_label: &'static str = if group == crate::pose::ControllerGroup::Hand {
        if hand_left {
            "手部 · 左"
        } else {
            "手部 · 右"
        }
    } else {
        "手部特写"
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(10.))
        .child(section_heading("视图"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(view_button(
                    "全身",
                    crate::app::PoseView::Body,
                    group == crate::pose::ControllerGroup::Body,
                    cx,
                ))
                .child(view_button(
                    "面部特写",
                    crate::app::PoseView::Face,
                    group == crate::pose::ControllerGroup::Face,
                    cx,
                ))
                .child(view_button(
                    hand_label,
                    crate::app::PoseView::Hand(true),
                    group == crate::pose::ControllerGroup::Hand,
                    cx,
                )),
        )
        .child(
            div()
                .text_size(px(10.))
                .line_height(relative(1.4))
                .text_color(palette::muted())
                .child("1 / 2 / 3 切换；滚轮放大到面部/手部自动切换控制器"),
        )
        .child(section_heading("显示"))
        .child(show_bones_row)
        .children(this.shared_rig.heat_jaw().map(|enabled| {
            div()
                .id("jaw-preview-mode")
                .flex()
                .items_center()
                .justify_between()
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .bg(palette::input())
                .hover(|s| s.bg(palette::hover()))
                .text_size(px(11.))
                .text_color(palette::fg())
                .child(if enabled {
                    "张嘴 · FaceIt 预览"
                } else {
                    "张嘴 · 原骨骼"
                })
                .child(div().text_color(palette::accent()).child("切换"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.shared_rig.toggle_heat_jaw();
                        cx.notify();
                    }),
                )
        }))
        .children((this.shared_rig.heat_jaw() == Some(true)).then(|| {
            div()
                .text_size(px(11.))
                .text_color(palette::fg())
                .child("下颌控制器优先，归零后使用 jawOpen 滑块")
        }))
        .children(
            this.shared_rig
                .get()
                .and_then(|rig| rig.pivot.clone())
                .filter(|_| this.shared_rig.heat_jaw() == Some(true))
                .map(|pivot| pivot_picker(pivot, cx)),
        )
        .children((group == crate::pose::ControllerGroup::Face).then(|| {
            let pivot = this.shared_rig.get().and_then(|rig| rig.pivot.clone());
            let label = match pivot {
                Some(p) if p.eight_anchor && this.shared_rig.heat_jaw() != Some(true) => {
                    "八点嘴型 · 已关闭，请切换到 FaceIt".to_string()
                }
                Some(p) if p.eight_anchor && p.automatic != Some(p.selected()) => {
                    "八点嘴型 · 请恢复自动支点".to_string()
                }
                Some(p) if p.native_active() => {
                    format!("八点嘴型 · Rust 原生 · {}%", p.range().unwrap_or(100))
                }
                Some(p) if p.eight_anchor => {
                    format!("八点嘴型 · 已启用 · {}%", p.range().unwrap_or(100))
                }
                _ if this.auto_detect_rx.is_some() || this.bake_rx.is_some() => {
                    "八点嘴型 · 等待生成结果".to_string()
                }
                _ => "八点嘴型 · 未加载，请检查标注并重生成形态键".to_string(),
            };
            div()
                .text_size(px(11.))
                .text_color(palette::fg())
                .child(label)
        }))
        .child(section_heading(group_label))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .children(controller_rows),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .px(px(9.))
                .py(px(5.))
                .rounded(px(6.))
                .bg(palette::face())
                .text_size(px(11.))
                .line_height(relative(1.4))
                .text_color(palette::fg())
                .cursor_pointer()
                .hover(|style| style.bg(palette::accent().alpha(0.25)))
                .child("复位全部")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.pose_modal = None;
                        this.pose_values = crate::pose::ControllerValues::default();
                        if let Ok(mut pose) = this.pose.lock() {
                            pose.reset_all();
                        }
                        this.flash_pose("已复位全部姿态");
                        cx.notify();
                    }),
                ),
        )
        .child(section_heading("探针 · P1-4 / P2-3"))
        .child(
            div().flex().flex_wrap().gap(px(5.)).children(
                probes()
                    .iter()
                    .map(|probe| {
                        probe_button(probe.label, probe.bone, probe.axis, probe.degrees, cx)
                    })
                    .collect::<Vec<_>>(),
            ),
        )
        .child(
            div().flex().flex_wrap().gap(px(5.)).children(
                [
                    ("左眨眼", BoneName::LidUpperL.as_str(), 1usize, 52.0f32),
                    ("右眨眼", BoneName::LidUpperR.as_str(), 1usize, -52.0f32),
                    ("张嘴", BoneName::Jaw.as_str(), 0usize, -20.0f32),
                    ("皱眉", BoneName::BrowL.as_str(), 0usize, -25.0f32),
                    ("扬眉", BoneName::BrowL.as_str(), 0usize, 25.0f32),
                ]
                .into_iter()
                .map(|(label, bone, axis, degrees)| {
                    face_pose_button(label, bone, axis, degrees, cx)
                })
                .collect::<Vec<_>>(),
            ),
        )
        .into_any_element()
}
