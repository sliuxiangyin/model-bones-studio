use std::sync::{Arc, Mutex};

use gpui_kit::component::{ActiveTheme, Icon, Sizable};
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

fn pivot_picker(pivot: Arc<model_core::face::morph::jaw_preview::Pivot>, cx: &mut Context<StudioPrototype>) -> AnyElement {
    let selected = pivot.selected();
    let reset = pivot.clone();
    let label = if selected == 0 { "上一版".to_string() } else if pivot.automatic == Some(selected) {
        format!("自动 {selected}")
    } else { format!("点 {selected}") };
    let mut side = div().relative().w(px(200.)).h(px(144.)).flex_shrink_0()
        .children((!pivot.image.as_os_str().is_empty()).then(|| img(pivot.image.clone()).size_full()));
    for index in 1usize..=9 {
        let choice = pivot.clone();
        side = side.child(div().id(("jaw-site",index)).absolute()
            .left(px(56. + 32. * ((index-1)%3) as f32))
            .top(px(28. + 32. * ((index-1)/3) as f32))
            .size(px(24.)).rounded_full().flex().items_center().justify_center()
            .border_1().border_color(if index==selected {palette::accent()} else {palette::muted()})
            .bg(palette::input()).text_color(if index==selected {palette::accent()} else {palette::fg()})
            .cursor_pointer().hover(|s|s.bg(palette::hover())).child(index.to_string())
            .on_mouse_down(MouseButton::Left,cx.listener(move |_,_:&MouseDownEvent,_,cx| {
                choice.choose(index);
                cx.notify();
            })));
    }
    div().flex().flex_col().items_center().gap_1().text_size(px(11.)).text_color(palette::fg())
        .child(format!("下颌支点 · {label}   左前 / 右后"))
        .child(side)
        .children(pivot.automatic.map(|index| {
            let auto = pivot.clone();
            div().id("jaw-automatic").cursor_pointer().text_color(palette::accent())
                .child(format!("自动匹配幅度 · {index} 号"))
                .on_mouse_down(MouseButton::Left, cx.listener(move |_,_:&MouseDownEvent,_,cx| {
                    auto.choose(index); cx.notify();
                }))
        }))
        .children(pivot.range().filter(|_| pivot.automatic == Some(selected)).map(|level| {
            let restore = pivot.clone();
            let mut row = div().flex().gap_1();
            for value in model_core::face::morph::jaw_preview::LEVELS {
                let target = pivot.clone();
                row = row.child(div().id(("jaw-range", value)).cursor_pointer().p_1().rounded_md()
                    .bg(palette::input()).hover(|s| s.bg(palette::hover()))
                    .text_color(if value == level { palette::accent() } else { palette::fg() })
                    .child(format!("{value}%"))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                        target.set_range(value); cx.notify();
                    })));
            }
            div().flex().flex_col().gap_1().items_center().flex_shrink_0()
                .child(div().flex().gap_2().child(format!("最大张口 · {level}%"))
                    .child(div().id("jaw-range-reset").cursor_pointer().text_color(palette::accent())
                        .child("恢复默认").on_mouse_down(MouseButton::Left, cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                            restore.set_range(if restore.eight_anchor { 140 } else { 100 }); cx.notify();
                        }))))
                .child(row)
                .children((pivot.native_available() && !pivot.native_only()).then(|| {
                    let mut switch = div().flex().gap_1();
                    for (native, label) in [(false, "FaceIt 原版"), (true, "Rust 原生")] {
                        let target = pivot.clone();
                        let active = target.native_active() == native;
                        switch = switch.child(div().id(("jaw-source", usize::from(native)))
                            .cursor_pointer().p_1().rounded_md().bg(palette::input())
                            .text_color(if active { palette::accent() } else { palette::fg() })
                            .hover(|s| s.bg(palette::hover())).child(label)
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                if target.set_native(native) {
                                    this.status = format!("张嘴预览 · {label} · 本次会话有效");
                                    cx.notify();
                                }
                            })));
                    }
                    switch
                }))
        }))
        .child(div().flex().gap_2()
            .child(div().id("jaw-previous").cursor_pointer().p_1().child("恢复上一版")
                .on_mouse_down(MouseButton::Left,cx.listener(move |_,_:&MouseDownEvent,_,cx| {
                    reset.choose(0); cx.notify();
                })))
            .child(div().id("jaw-remember").cursor_pointer().p_1().text_color(palette::accent()).child("保存设置")
                .on_mouse_down(MouseButton::Left,cx.listener(move |this,_:&MouseDownEvent,_,cx| {
                    this.status = match pivot.save() {
                        Ok(()) => "已保存本模型的张嘴预览设置".into(),
                        Err(error) => format!("支点未保存：{error}"),
                    };
                    cx.notify();
                }))))
        .into_any_element()
}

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

/// Light-menu width in logical pixels: the dropdown is at least this wide so
/// the three preset labels line up. Its height follows the rows.
pub(crate) const LIGHT_MENU_W: f32 = 168.0;

/// Caption shown next to the sun icon for the current lighting preset.
fn shading_label(mode: ShadingMode) -> &'static str {
    match mode {
        ShadingMode::Standard => "标准光照",
        ShadingMode::MaterialPreview => "材质预览",
        ShadingMode::Flat => "平光",
        ShadingMode::Solid => "实体",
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
        .children(active.then(||div().text_xs().text_color(palette::muted()).child("Tab")))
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
    region_colors: bool,
    symmetry: bool,
    native_active: bool,
    menu_open: bool,
    shading_mode: ShadingMode,
    light_menu_open: bool,
    menu_rect: Arc<Mutex<Option<(f32, f32, f32, f32)>>>,
    model_name: &str,
    mode_rect: Arc<Mutex<Option<(f32, f32, f32, f32)>>>,
) -> AnyElement {
    let weak = cx.entity().downgrade();

    // Mode select: blue-tinted accent trigger with a compact dropdown menu
    // matching the design's `.mode-menu` slot (card surface, dot indicator).
    let mode_label = app_mode.label();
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
            this.light_menu_open = false;
            this.mode_menu_open = !this.mode_menu_open;
            cx.notify();
        }));
    let popup = base::Popup::new("app-mode-popup", mode_trigger.into_any_element())
        .anchor(Anchor::TopLeft)
        .offset(px(4.))
        .on_position(move |position, _| {
            let b = position.bounds;
            if let Ok(mut rect) = mode_rect.lock() {
                *rect = Some((b.origin.x.into(), b.origin.y.into(), b.size.width.into(), b.size.height.into()));
            }
        });
    let mode_trigger = if menu_open {
        let items = AppMode::ALL.map(|mode| {
            let owner = weak.clone();
            mode_menu_item(mode.label(), mode.label(), app_mode == mode, move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.enter_app_mode(mode);
                    this.focus.focus(window, cx);
                    cx.notify();
                });
            })
        });
        popup.content(div().occlude().flex().flex_col().gap_1().min_w(px(136.)).p_1()
            .rounded_lg().bg(palette::card()).border_1().border_color(palette::border())
            .shadow(vec![BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.))])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(items)).into_any_element()
    } else { popup.into_any_element() };

    let light_control = light_menu_control(
        cx,
        shading_mode,
        light_menu_open,
        menu_rect,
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
                        // The chip also dismisses the fallback picker.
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
                .child(mode_trigger),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .flex_shrink_0()
                .child(div().h(px(20.)).w(px(1.)).bg(palette::border()))
                .child(view_toggle(fixed_views, gpui_kit::assets::IconName::LockKeyhole,
                    if fixed_views { "视角固定" } else { "固定视角" })
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.toggle_fixed_views();
                        cx.notify();
                    })))
                .child(light_control)
                .child(view_toggle(region_colors, gpui_kit::assets::IconName::Layers, "分区")
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.toggle_region_colors();
                        cx.notify();
                    })))
                .child(annotation_symmetry(cx, app_mode == AppMode::Annotate, symmetry))
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(relative(1.4))
                        .text_color(palette::muted())
                        .whitespace_nowrap()
                        .child(pipeline),
                ),
        )
        .into_any_element()
}

fn annotation_symmetry(cx: &mut Context<StudioPrototype>, enabled: bool, active: bool) -> AnyElement {
    use gpui_kit::prelude::FluentBuilder;
    let on = enabled && active;
    let theme = cx.theme();
    let ink = if on { theme.primary_foreground } else if enabled { theme.foreground } else { theme.muted_foreground };
    let fill = if on { theme.primary } else { theme.background };
    let border = if on { theme.primary } else { theme.border };
    let half = || div().w(px(5.)).h(px(12.)).border_1().border_color(ink);
    let mirror = div().flex().items_center().gap(px(2.))
        .child(half().rounded_l_md())
        .child(div().w(px(1.)).h(px(16.)).bg(ink))
        .child(half().rounded_r_md());
    div().id("annotation-symmetry").flex().items_center().gap_1().px_2()
        .h(px(26.)).rounded_md().border_1().border_color(border).bg(fill).text_color(ink)
        .child(mirror).child(if on { "对称开" } else { "对称" })
        .when(enabled, |el| el.cursor_pointer().on_mouse_down(MouseButton::Left,
            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if this.app_mode == AppMode::Annotate && this.annotation_drag.is_none() {
                    this.annotation_symmetry ^= true;
                    this.focus.focus(window, cx);
                    this.annotation_note = if this.annotation_symmetry {
                        "标注对称已开启，选中后按住 G 移动鼠标"
                    } else { "标注对称已关闭" }.into();
                    cx.notify();
                }
            })))
        .into_any_element()
}

/// Light-preset dropdown: a labelled trigger plus its three-option menu.
///
/// The trigger keeps its place in the topbar row and the menu hangs directly
/// below it. `base::Popup` measures the trigger and reports the menu's
/// window-space rect every frame; the native child viewport releases that
/// rectangle so the menu paints above the wgpu surface.
fn light_menu_control(
    cx: &mut Context<StudioPrototype>,
    shading_mode: ShadingMode,
    open: bool,
    menu_rect: Arc<Mutex<Option<(f32, f32, f32, f32)>>>,
) -> AnyElement {
    let weak = cx.entity().downgrade();
    let trigger = div()
        .id("shading-mode-select")
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(if open { palette::accent() } else { palette::border() })
        .bg(if open { palette::accent().alpha(0.12) } else { palette::control() })
        .text_size(px(12.))
        .line_height(relative(1.4))
        .text_color(palette::fg())
        .whitespace_nowrap()
        .cursor_pointer()
        .child(
            Icon::new(gpui_kit::assets::IconName::Sun)
                .with_size(px(14.))
                .text_color(palette::fg()),
        )
        .child(shading_label(shading_mode))
        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.mode_menu_open = false;
            this.light_menu_open = !this.light_menu_open;
            cx.notify();
        }))
        .into_any_element();

    let popup = base::Popup::new("shading-mode-popup", trigger)
        .anchor(Anchor::TopLeft)
        .offset(px(4.))
        .on_position({
            let menu_rect = menu_rect.clone();
            move |position, _trigger| {
                let bounds = position.bounds;
                if let Ok(mut guard) = menu_rect.lock() {
                    *guard = Some((
                        bounds.origin.x.into(),
                        bounds.origin.y.into(),
                        bounds.size.width.into(),
                        bounds.size.height.into(),
                    ));
                }
            }
        });

    if !open {
        // Closed: no content, and the stale rect must not keep a hole open in
        // the native viewport.
        if let Ok(mut guard) = menu_rect.lock() {
            *guard = None;
        }
        return popup.into_any_element();
    }

    let w1 = weak.clone();
    let w2 = weak.clone();
    let w3 = weak.clone();
    let w4 = weak;
    popup
        .content(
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
                ))
                .child(light_menu_item(
                    w4,
                    "shade-solid",
                    "实体",
                    shading_mode == ShadingMode::Solid,
                    ShadingMode::Solid,
                )),
        )
        .into_any_element()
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

/// Shared topbar toggle for camera lock and region visualization.
fn view_toggle(active: bool, icon: gpui_kit::assets::IconName, label: &'static str) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(if active {
            palette::toggle_on_border()
        } else {
            palette::border()
        })
        .bg(if active {
            palette::toggle_on()
        } else {
            palette::control()
        })
        .text_size(px(12.))
        .line_height(relative(1.4))
        .text_color(palette::fg())
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|style| style.border_color(palette::toggle_on_border()))
        .child(Icon::new(icon).with_size(px(12.)).text_color(palette::fg()))
        .child(label)
}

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
        .children(this.shared_rig.heat_jaw().map(|enabled| {
            div().id("jaw-preview-mode").flex().items_center().justify_between()
                .p_1().rounded_md().cursor_pointer().bg(palette::input())
                .hover(|s| s.bg(palette::hover())).text_size(px(11.))
                .text_color(palette::fg())
                .child(if enabled { "张嘴 · FaceIt 预览" } else { "张嘴 · 原骨骼" })
                .child(div().text_color(palette::accent()).child("切换"))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.shared_rig.toggle_heat_jaw();
                    cx.notify();
                }))
        }))
        .children((this.shared_rig.heat_jaw() == Some(true)).then(|| {
            div().text_size(px(11.)).text_color(palette::fg())
                .child("下颌控制器优先，归零后使用 jawOpen 滑块")
        }))
        .children(this.shared_rig.get().and_then(|rig| rig.pivot.clone())
            .filter(|_| this.shared_rig.heat_jaw() == Some(true))
            .map(|pivot| pivot_picker(pivot, cx)))
        .children((group == crate::pose::ControllerGroup::Face).then(|| {
            let pivot = this.shared_rig.get().and_then(|rig| rig.pivot.clone());
            let label = match pivot {
                Some(p) if p.eight_anchor && this.shared_rig.heat_jaw() != Some(true) =>
                    "八点嘴型 · 已关闭，请切换到 FaceIt".to_string(),
                Some(p) if p.eight_anchor && p.automatic != Some(p.selected()) =>
                    "八点嘴型 · 请恢复自动支点".to_string(),
                Some(p) if p.native_active() => format!("八点嘴型 · Rust 原生 · {}%", p.range().unwrap_or(100)),
                Some(p) if p.eight_anchor => format!("八点嘴型 · 已启用 · {}%", p.range().unwrap_or(100)),
                _ if this.auto_detect_rx.is_some() || this.bake_rx.is_some() => "八点嘴型 · 等待生成结果".to_string(),
                _ => "八点嘴型 · 未加载，请检查标注并重生成形态键".to_string(),
            };
            div().text_size(px(11.)).text_color(palette::fg()).child(label)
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
    native_active: bool, drawer:Option<AnyElement>,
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
                // The view-axis gizmo is drawn by the wgpu viewport after FXAA
                // (transparent corner, no GPUI cutout). The other view buttons
                // stay in the right inspector card; a clicked component is
                // revealed in the scene collection instead of a cursor-following
                // name chip.
                .children(super::annotation_window::drawer(app, cx))
                .children(super::pose_window::drawer(app, cx))
                .children(super::weight_window::drawer(app, cx))
        .children(drawer)
                // 权重涂抹的工具按钮：与姿态/标注同一个槽位，位于右侧坐标轴下方。
                .children(super::weight_window::rail_button(app, cx))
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
        .children(app.stream_note().or_else(|| (!app.model_note.is_empty()).then(||app.model_note.clone())).map(|note| {
            div()
                .flex_shrink_0()
                .text_color(palette::accent())
                .child(note)
        }))
        .children(label.map(|text| {
            div().flex_shrink_0().text_color(palette::fg()).child(text)
        }))
        // Auto-detection progress sits at the right end of the status bar.
        .children(app.auto_detect_progress.as_ref().map(|text| {
            div()
                .flex_shrink_0()
                .text_color(palette::accent())
                .child(text.clone())
        }))
        .into_any_element()
}
