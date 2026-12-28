use super::*;

/// Light-preset dropdown: a labelled trigger plus its three-option menu.
///
/// The trigger keeps its place in the topbar row and the menu hangs directly
/// below it. `base::Popup` measures the trigger and reports the menu's
/// window-space rect every frame; the native child viewport releases that
/// rectangle so the menu paints above the wgpu surface.
pub(super) fn light_menu_control(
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
        .border_color(if open {
            palette::accent()
        } else {
            palette::border()
        })
        .bg(if open {
            palette::accent().alpha(0.12)
        } else {
            palette::control()
        })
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
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.mode_menu_open = false;
                this.light_menu_open = !this.light_menu_open;
                cx.notify();
            }),
        )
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
                .shadow(vec![
                    BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.)),
                ])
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
pub(super) fn light_menu_item(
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
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(palette::fg())
        .cursor_pointer()
        .hover(|style| style.bg(palette::accent().alpha(0.25)))
        .child(
            div()
                .w(px(6.))
                .h(px(6.))
                .flex_shrink_0()
                .rounded_full()
                .bg(if active {
                    palette::accent()
                } else {
                    palette::muted()
                }),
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
pub(super) fn view_toggle(
    active: bool,
    icon: gpui_kit::assets::IconName,
    label: &'static str,
) -> gpui_kit::Div {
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
