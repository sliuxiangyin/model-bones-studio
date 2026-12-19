use std::sync::Arc;

use gpui_kit::component::{ActiveTheme, Icon, Sizable, button::Button};
use gpui_kit::{MouseDownEvent, *};

use crate::{
    app::{AppMode, StudioPrototype},
    config::{BoneName, STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT, VIEWPORT_TOOLBAR_HEIGHT},
    render::ShadingMode,
    pose::probes,
    ui::{
        palette,
        widgets::{face_pose_button, probe_button},
    },
};

/// Menu bar (topmost row): app title, menu words, kit tag.
pub(crate) fn top_bar() -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .h(px(TOP_BAR_HEIGHT))
        .px(px(16.))
        .bg(palette::menubar())
        .text_size(px(13.))
        .line_height(relative(1.5))
        .text_color(palette::fg())
        .child(div().font_weight(FontWeight::BOLD).child("Model Bones Studio"))
        .child(div().child("File    Edit    View    Rig    Help"))
        .child(div().flex_1())
        .child(
            div()
                .text_size(px(12.))
                .text_color(palette::muted())
                .child("GPUI Kit + WGPU GLB viewport"),
        )
        .into_any_element()
}

fn tb_label(label: &'static str) -> AnyElement {
    div()
        .text_size(px(11.))
        .line_height(relative(1.4))
        .text_color(palette::muted())
        .child(label)
        .into_any_element()
}

/// Light-menu size in logical pixels, shared with the native viewport cutout
/// so the dropdown paints above the child surface. Its screen position is
/// derived from the viewport panel rect at render time (see `light_menu_rect`).
pub(crate) const LIGHT_MENU_W: f32 = 168.0;
pub(crate) const LIGHT_MENU_H: f32 = 132.0;

/// Window-space position of the light dropdown, anchored just below the
/// topbar at the right edge of the viewport panel. `image_rect` is
/// `(panel_x, panel_y, panel_w, panel_h)` in window logical pixels.
pub(crate) fn light_menu_rect(image_rect: Option<(f32, f32, f32, f32)>) -> (f32, f32) {
    match image_rect {
        Some((x, y, w, _h)) if w > 0.0 => (x + w - LIGHT_MENU_W - 8.0, y - 3.0),
        // No layout yet: park off-screen so nothing flashes in the wrong spot.
        _ => (-1000.0, -1000.0),
    }
}

/// One item in the topbar mode dropdown.
fn mode_menu_item(
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(5.))
        .text_size(px(12.))
        .line_height(relative(1.4))
        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .text_color(palette::fg())
        .cursor_pointer()
        .hover(|style| style.bg(palette::accent().alpha(0.25)))
        .child(
            div()
                .w(px(6.))
                .h(px(6.))
                .flex_shrink_0()
                .rounded_full()
                .bg(if active { palette::accent() } else { palette::muted() }),
        )
        .child(label)
        .on_click(on_click)
        .into_any_element()
}

/// Unified topbar pulled full-width across the three columns.
///
/// Left: scene filename select + mode select; center: viewport hint; right:
/// fixed-view toggle + render pipeline status. The old per-column strips
/// (left "SCENE" heading, viewport toolbar hint, inspector toggle) all live
/// here now.
pub(crate) fn topbar(
    cx: &mut Context<StudioPrototype>,
    app_mode: AppMode,
    fixed_views: bool,
    native_active: bool,
    menu_open: bool,
    shading_mode: ShadingMode,
    light_menu_open: bool,
    image_rect: Option<(f32, f32, f32, f32)>,
    model_name: &str,
) -> AnyElement {
    let weak = cx.entity().downgrade();

    // Mode select: blue-tinted accent trigger with a compact dropdown menu
    // matching the design's `.mode-menu` slot (card surface, dot indicator).
    let mode_label = match app_mode {
        AppMode::Edit => "编辑模式",
        AppMode::Pose => "姿态模式",
    };
    let mode_trigger = div()
        .id("app-mode-select")
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(palette::accent())
        .bg(palette::accent().alpha(0.12))
        .text_size(px(12.))
        .line_height(relative(1.4))
        .text_color(palette::fg())
        .whitespace_nowrap()
        .cursor_pointer()
        .child(mode_label)
        .child(
            Icon::new(gpui_kit::assets::IconName::ChevronDown)
                .with_size(px(10.))
                .text_color(palette::muted()),
        )
        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.mode_menu_open = !this.mode_menu_open;
            cx.notify();
        }));
    let edit_weak = weak.clone();
    let pose_weak = weak;
    // The menu sits at the trigger's left edge (topbar 12px + labels/select
    // widths + gaps + 26px trigger + 4px gap), in window logical pixels. It
    // is drawn by GPUI's deferred layer; the native viewport cuts a matching
    // top-left hole so the menu stays above the child surface.
    let mode_menu = menu_open.then(|| {
        deferred(
            anchored()
                .position(point(px(222.), px(73.)))
                .child(
                    div()
                        .occlude()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w(px(132.))
                        .p(px(4.))
                        .rounded(px(8.))
                        .bg(palette::card())
                        .border_1()
                        .border_color(palette::border())
                        .shadow(vec![BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.))])
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(mode_menu_item(
                            "app-mode-edit",
                            "编辑模式",
                            app_mode == AppMode::Edit,
                            move |_, _window, cx| {
                                let _ = edit_weak.update(cx, |this, cx| {
                                    this.enter_app_mode(AppMode::Edit);
                                    cx.notify();
                                });
                            },
                        ))
                        .child(mode_menu_item(
                            "app-mode-pose",
                            "姿态模式",
                            app_mode == AppMode::Pose,
                            move |_, _window, cx| {
                                let _ = pose_weak.update(cx, |this, cx| {
                                    this.enter_app_mode(AppMode::Pose);
                                    cx.notify();
                                });
                            },
                        )),
                ),
        )
    });

    let (light_trigger, light_menu) = light_menu_control(
        cx,
        shading_mode,
        light_menu_open,
        image_rect,
    );

    let pipeline = if native_active {
        "GLB mesh → WGPU → GPU overlay + FXAA → swapchain"
    } else {
        "GLB mesh → WGPU → GPU overlay + FXAA → readback → GPUI"
    };

    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(VIEWPORT_TOOLBAR_HEIGHT))
        .px_3()
        .bg(palette::topbar())
        .border_b_1()
        .border_color(palette::border())
        .text_size(px(12.))
        .line_height(relative(1.4))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(tb_label("场景"))
                .child(
                    div()
                        .id("scene-model-select")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(26.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(palette::border())
                        .bg(palette::input())
                        .text_size(px(12.))
                        .line_height(relative(1.4))
                        .text_color(palette::fg())
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|style| style.bg(palette::hover()))
                        .max_w(px(240.))
                        .truncate()
                        .child(model_name.to_string())
                        .child(
                            Icon::new(gpui_kit::assets::IconName::ChevronDown)
                                .with_size(px(10.))
                                .text_color(palette::muted()),
                        )
                        // Opens the in-app GLB picker; the picked file is
                        // loaded into the running viewport. Clicking the chip
                        // again closes the picker.
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                if this.model_picker_open {
                                    this.close_model_picker(cx);
                                } else {
                                    this.open_model_picker(window, cx);
                                }
                            }),
                        ),
                )
                .child(tb_label("模式"))
                .child(mode_trigger),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .flex_shrink_0()
                .child(fixed_toggle(cx, fixed_views))
                .child(light_trigger)
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(relative(1.4))
                        .text_color(palette::muted())
                        .whitespace_nowrap()
                        .child(pipeline),
                ),
        )
        .children(mode_menu)
        .child(light_menu)
        .into_any_element()
}

/// Light-preset dropdown: an icon-only trigger plus its three-option menu.
/// Returns the trigger (for the topbar cluster) and the deferred menu layer
/// (so it paints above the native child surface).
fn light_menu_control(
    cx: &mut Context<StudioPrototype>,
    shading_mode: ShadingMode,
    open: bool,
    image_rect: Option<(f32, f32, f32, f32)>,
) -> (AnyElement, AnyElement) {
    let weak = cx.entity().downgrade();
    let trigger = div()
        .id("shading-mode-select")
        .flex()
        .items_center()
        .justify_center()
        .h(px(26.))
        .w(px(28.))
        .rounded(px(6.))
        .border_1()
        .border_color(if open { palette::accent() } else { palette::border() })
        .bg(if open { palette::accent().alpha(0.12) } else { palette::control() })
        .text_color(palette::fg())
        .cursor_pointer()
        .child(
            Icon::new(gpui_kit::assets::IconName::Sun)
                .with_size(px(14.))
                .text_color(palette::fg()),
        )
        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.light_menu_open = !this.light_menu_open;
            cx.notify();
        }))
        .into_any_element();

    let menu = open.then(|| {
        let w1 = weak.clone();
        let w2 = weak.clone();
        let w3 = weak;
        let (menu_x, menu_y) = light_menu_rect(image_rect);
        deferred(
            anchored()
                .position(point(px(menu_x), px(menu_y)))
                .child(
                    div()
                        .occlude()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w(px(LIGHT_MENU_W))
                        .p(px(4.))
                        .rounded(px(8.))
                        .bg(palette::card())
                        .border_1()
                        .border_color(palette::border())
                        .shadow(vec![BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.))])
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(light_menu_item(
                            w1,
                            "shade-standard",
                            "标准光照",
                            shading_mode == ShadingMode::Standard,
                            ShadingMode::Standard,
                        ))
                        .child(light_menu_item(
                            w2,
                            "shade-material-preview",
                            "材质预览",
                            shading_mode == ShadingMode::MaterialPreview,
                            ShadingMode::MaterialPreview,
                        ))
                        .child(light_menu_item(
                            w3,
                            "shade-flat",
                            "平光 / 无光照",
                            shading_mode == ShadingMode::Flat,
                            ShadingMode::Flat,
                        )),
                ),
        )
        .into_any_element()
    }).unwrap_or_else(|| div().into_any_element());

    (trigger, menu)
}

/// One shading-mode row in the light dropdown.
fn light_menu_item(
    weak: gpui::WeakEntity<StudioPrototype>,
    id: &'static str,
    label: &'static str,
    active: bool,
    mode: ShadingMode,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(5.))
        .text_size(px(12.))
        .line_height(relative(1.4))
        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .text_color(palette::fg())
        .cursor_pointer()
        .hover(|style| style.bg(palette::accent().alpha(0.25)))
        .child(
            div()
                .w(px(6.))
                .h(px(6.))
                .flex_shrink_0()
                .rounded_full()
                .bg(if active { palette::accent() } else { palette::muted() }),
        )
        .child(label)
        .on_click(move |_, _window, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.set_shading_mode(mode);
                cx.notify();
            });
        })
        .into_any_element()
}

/// Fixed-view toggle, now living in the topbar instead of the inspector card.
fn fixed_toggle(cx: &mut Context<StudioPrototype>, fixed_views: bool) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(if fixed_views {
            palette::toggle_on_border()
        } else {
            palette::border()
        })
        .bg(if fixed_views {
            palette::toggle_on()
        } else {
            palette::control()
        })
        .text_size(px(12.))
        .line_height(relative(1.4))
        .text_color(palette::fg())
        .whitespace_nowrap()
        .cursor_pointer()
        .child(
            Icon::new(gpui_kit::assets::IconName::LockKeyhole)
                .with_size(px(12.))
                .text_color(palette::fg()),
        )
        .child(if fixed_views { "视角固定" } else { "固定视角" })
        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.toggle_fixed_views();
            cx.notify();
        }))
        .into_any_element()
}

fn scene_chevron(open: bool) -> AnyElement {
    Icon::new(if open {
        gpui_kit::assets::IconName::ChevronDown
    } else {
        gpui_kit::assets::IconName::ChevronRight
    })
    .with_size(px(10.))
    .text_color(palette::muted())
    .into_any_element()
}

fn scene_chevron_blank() -> AnyElement {
    div().w(px(10.)).h(px(10.)).flex_shrink_0().into_any_element()
}

fn scene_row() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .flex_shrink_0()
        .px(px(6.))
        .rounded(px(5.))
        .text_size(px(12.))
        .line_height(relative(1.5))
        .hover(|style| style.bg(palette::hover()))
}

fn scene_glyph(icon: gpui_kit::assets::IconName) -> AnyElement {
    Icon::new(icon)
        .with_size(px(12.))
        .text_color(palette::muted())
        .into_any_element()
}

/// Both trees use the GLB node names consumed by the renderer.
pub(crate) fn scene_panel(this: &StudioPrototype, cx: &mut Context<StudioPrototype>) -> AnyElement {
    use gpui_kit::component::scroll::ScrollableElement;
    let objects = this.scene_objects();
    let hidden = this.hidden_parts.lock().map(|s| s.clone()).unwrap_or_default();
    let owner = this.shapes_owner();
    let count = this.morph_names.lock().map(|s| s.len()).unwrap_or(0);
    let root = scene_row()
        .child(scene_chevron(true))
        .child(scene_glyph(gpui_kit::assets::IconName::File))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette::fg())
                .child(this.model_name.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(10.))
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(palette::muted())
                .child(objects.len().to_string()),
        )
        .into_any_element();

    div()
        .size_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(palette::panel())
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::BOLD)
                .text_color(palette::fg())
                .child("场景"),
        )
        // Explicit entry point for the in-app GLB picker. The topbar chip
        // opens the same panel; this one is plain GPUI, so it always works
        // even while the native viewport owns the pointer.
        .child(
            Button::new("open-other-model")
                .small()
                .label("打开其它 GLB…")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_model_picker(window, cx);
                })),
        )
        .child(div().text_size(px(11.)).text_color(palette::muted()).child("右键眼睛独显，再次右键恢复"))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_h_0().overflow_y_scrollbar()
                .child(root)
                .children(objects.into_iter().map(|(id,name)| {
                    let off = hidden.contains(&name);
                    scene_row().child(scene_chevron_blank())
                        .child(scene_glyph(gpui_kit::assets::IconName::Component))
                        .child(div().flex_1().min_w_0().truncate()
                            .text_color(if off { palette::muted() } else { palette::fg() }).child(name.clone()))
                        .children((owner == Some(id)).then(|| div().text_size(px(10.)).child(format!("{count} 形"))))
                        .child(crate::ui::widgets::object_eye("scene", &name, off, cx))
                })),
        ).into_any_element()
}

/// Pose-mode left panel: view preset, skeleton-overlay toggle, controller
/// list (click selects, value column mirrors the pose state) and the probe
/// buttons kept from the previous panel.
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
            .border_color(if active { palette::accent() } else { palette::border() })
            .bg(if active { palette::accent().alpha(0.22) } else { palette::control() })
            .text_size(px(11.))
            .line_height(relative(1.3))
            .text_color(if active { palette::fg() } else { palette::muted() })
            .cursor_pointer()
            .hover(|style| style.bg(palette::accent().alpha(0.18)))
            .child(label)
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                match view {
                    // Clicking the hand button while already in a hand close-up
                    // flips to the other hand, matching key 3.
                    crate::app::PoseView::Hand(_) => this.toggle_hand_view(),
                    other => this.set_pose_view(other),
                }
                cx.notify();
            }))
            .into_any_element()
    };

    let visible_hand_ids: Option<Vec<&'static str>> =
        if group == crate::pose::ControllerGroup::Hand {
            Some(this.pose_layout().into_iter().map(|layout| layout.id).collect())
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
                .border_color(if show_bones { palette::accent() } else { palette::border() })
                .bg(if show_bones { palette::accent() } else { palette::input() })
                .child(if show_bones {
                    div().text_size(px(10.)).text_color(palette::accent_fg()).child("✓").into_any_element()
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
        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.pose_show_bones = !this.pose_show_bones;
            cx.notify();
        }));

    let group_label = match group {
        crate::pose::ControllerGroup::Body => "控制器 · 人体（10）",
        crate::pose::ControllerGroup::Face => "控制器 · 面部（7）",
        crate::pose::ControllerGroup::Hand => "控制器 · 手指（5）",
    };
    let hand_label: &'static str = if group == crate::pose::ControllerGroup::Hand {
        if hand_left { "手部 · 左" } else { "手部 · 右" }
    } else {
        "手部特写"
    };

    div()
        .size_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(10.))
        .bg(palette::panel())
        .child(section_heading("视图"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(view_button("全身", crate::app::PoseView::Body, group == crate::pose::ControllerGroup::Body, cx))
                .child(view_button("面部特写", crate::app::PoseView::Face, group == crate::pose::ControllerGroup::Face, cx))
                .child(view_button(hand_label, crate::app::PoseView::Hand(true), group == crate::pose::ControllerGroup::Hand, cx)),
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
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.pose_modal = None;
                    this.pose_values = crate::pose::ControllerValues::default();
                    if let Ok(mut pose) = this.pose.lock() {
                        pose.reset_all();
                    }
                    this.flash_pose("已复位全部姿态");
                    cx.notify();
                })),
        )
        .child(section_heading("探针 · P1-4 / P2-3"))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(5.))
                .children(
                    probes()
                        .iter()
                        .map(|probe| probe_button(probe.label, probe.bone, probe.axis, probe.degrees, cx))
                        .collect::<Vec<_>>(),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(5.))
                .children(
                    [
                        ("左眨眼", BoneName::LidUpperL.as_str(), 1usize, 52.0f32),
                        ("右眨眼", BoneName::LidUpperR.as_str(), 1usize, -52.0f32),
                        ("张嘴", BoneName::Jaw.as_str(), 0usize, -20.0f32),
                        ("皱眉", BoneName::BrowL.as_str(), 0usize, -25.0f32),
                        ("扬眉", BoneName::BrowL.as_str(), 0usize, 25.0f32),
                    ]
                    .into_iter()
                    .map(|(label, bone, axis, degrees)| face_pose_button(label, bone, axis, degrees, cx))
                    .collect::<Vec<_>>(),
                ),
        )
        .into_any_element()
}

pub(crate) fn viewport_panel(
    app: &StudioPrototype,
    image: Option<Arc<RenderImage>>,
    native_active: bool,
    cx: &mut Context<StudioPrototype>,
) -> AnyElement {
    div()
            .id("viewport")
        .flex()
        .size_full()
        .min_w_0()
        .flex_col()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.viewport_mouse_down(event, cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.viewport_right_mouse_down(event, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.viewport_mouse_move(event, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, cx| {
                this.viewport_mouse_up(event, cx);
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.viewport_scroll(event, cx);
            }))
            .bg(palette::bg())
        .child(
            div()
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(palette::muted())
                .child(if let Some(image) = image {
                    // The square framebuffer is rendered with the panel's
                    // aspect, then stretched to fill the panel; Fill avoids
                    // the old centred letterboxes on wide windows.
                    img(ImageSource::Render(image))
                        .size_full()
                        .object_fit(ObjectFit::Fill)
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size_full()
                        .child(if native_active {
                            "Initializing WGPU child viewport…"
                        } else {
                            "Initializing GPU viewport…"
                        })
                        .into_any_element()
                })
                // The view-axis gizmo is drawn by GPUI in a top-right hole
                // carved out of the native wgpu child window (see
                // ui::gizmo + NativeViewport::set_overlay_cutouts). The other
                // view buttons stay in the right inspector card; a clicked
                // component is revealed in the scene collection instead of a
                // cursor-following name chip.
                .children(crate::ui::gizmo::view_gizmo_overlay(app))
                .children(super::annotation_window::drawer(app, cx))
                // The model picker is drawn inside the viewport, so the
                // native child window releases the same rectangle.
                .children(super::model_picker::picker(app, cx))
        ).into_any_element()
}

pub(crate) fn status_bar(app: &StudioPrototype, render_status: String, status: String) -> AnyElement {
    let label = app
        .annotation_overlay
        .lock()
        .ok()
        .and_then(|state| super::annotation_label::selected_label(&state));
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(14.))
        .h(px(STATUS_BAR_HEIGHT))
        .px_3()
        .bg(palette::menubar())
        .text_size(px(11.))
        .line_height(relative(1.4))
        .text_color(palette::muted())
        .child(render_status)
        .child("|")
        .child(div().flex_1().min_w_0().truncate().child(status))
        // The open/load round reports here: the file name while the render
        // thread works, then the result of the load.
        .children((!app.model_note.is_empty()).then(|| {
            div()
                .flex_shrink_0()
                .text_color(palette::accent())
                .child(app.model_note.clone())
        }))
        .children(label.map(|text| {
            div().flex_shrink_0().text_color(palette::fg()).child(text)
        }))
        .into_any_element()
}
