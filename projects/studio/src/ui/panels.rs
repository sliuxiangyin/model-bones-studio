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

mod lighting;
use lighting::*;
mod pose;
pub(crate) use pose::pose_panel;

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
                        .child(if app.model_path.is_none() && app.model_open_rx.is_none() {
                            "点击顶部「打开 GLB 模型」开始"
                        } else if native_active {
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
