//! Native-viewport overlay cutouts.
//!
//! The wgpu viewport is a native child HWND that normally paints above GPUI.
//! `NativeViewport::set_overlay_cutouts` carves holes out of that HWND so GPUI
//! overlays (mode/light dropdowns and editor drawers) remain visible and
//! interactive above the native surface. The corner view gizmo is not a GPUI
//! overlay anymore: the wgpu viewport draws it after FXAA with a transparent
//! background.

use crate::app::{StudioPrototype, native_viewport::OverlayCutout};

/// Logical-pixel cutouts the native child viewport must release to GPUI:
/// the top-left mode/light menu holes while open, plus the drawer rails.
pub(crate) fn viewport_overlay_cutouts(app: &StudioPrototype, modal: bool) -> Vec<OverlayCutout> {
    // 原生子窗口高于 GPUI 图层。模态期间让整个视口交回 GPUI 绘制与命中。
    if modal && let Some((_, _, width, height)) = app.image_rect {
        return vec![OverlayCutout { x: 0., y: 0., width, height }];
    }
    let mut cutouts = Vec::new();
    for (open, rect) in [(app.mode_menu_open, &app.mode_menu_rect), (app.light_menu_open, &app.light_menu_rect)] {
        if !open { continue; }
        let menu_rect = rect.lock().ok().and_then(|guard| *guard);
        if let (Some((menu_x, menu_y, menu_w, menu_h)), Some((panel_x, panel_y, _, _))) =
            (menu_rect, app.image_rect)
        {
            let x = (menu_x - panel_x - 6.0).max(0.0);
            let width = menu_x + menu_w + 6.0 - panel_x - x;
            if width <= 0.0 { continue; }
            cutouts.push(OverlayCutout {
                // Cutout coords are relative to the native child window (the
                // viewport panel), while the menu is positioned in window space.
                x,
                y: (menu_y - panel_y - 4.0).max(0.0),
                width,
                height: menu_h + 8.0,
            });
        }
    }
    cutouts.extend(super::annotation_window::drawer_rect(app));
    cutouts.extend(super::pose_window::drawer_rect(app));
    cutouts.extend(super::weight_window::drawer_rect(app));
    cutouts.extend(super::partition::drawer_rect(app));
    // 收起状态的权重工具按钮也占用原生子窗口的一小块矩形。
    cutouts.extend(super::weight_window::rail_cutout(app));
    cutouts.extend(super::model_picker::picker_rect(app));
    cutouts
}
