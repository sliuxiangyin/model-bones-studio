use std::{collections::HashSet, sync::{Arc, Mutex}, time::Instant};

use gpui_kit::component::{ActiveTheme, Icon, Sizable, button::{Button, ButtonVariants}, scroll::ScrollableElement};
use gpui_kit::*;
use gpui_kit::StatefulInteractiveElement;

use crate::{
    app::{SCENE_FLASH_DURATION, StudioPrototype},
    config::RIGHT_PANEL_WIDTH,
    ui::widgets::{inspector_card, inspector_note, legend_row},
};

/// One row of the scene collection: the eye glyph itself is the toggle —
/// open eye = visible, closed eye = hidden — so the state is carried by
/// shape, not colour alone. A compact ghost `Button` supplies hover,
/// press and focus states while keeping the row to a single text line.
pub(crate) fn scene_visibility_row(
    cx: &Context<StudioPrototype>,
    name: String,
    hidden: &HashSet<String>,
    hidden_parts: Arc<Mutex<HashSet<String>>>,
    flash: f32,
) -> AnyElement {
    let theme = cx.theme();
    let visible = !hidden.contains(&name);
    let weak = cx.entity().downgrade();
    let node = name.clone();
    // Explicit icon colour: the SVG uses `currentColor`, so set it on the
    // Icon element itself — Button's variant fg does not reach `.icon()`.
    // Dark theme's `accent` is neutral-800 (darker than muted_foreground),
    // so visible uses `accent_foreground` (near-white). Hidden previously
    // used `muted_foreground` (neutral-400) but the thin closed-eye stroke
    // read too dim; `tab_foreground` is one step brighter (dark: neutral-300,
    // light: neutral-700) — legible yet clearly below the open-eye white.
    let icon_color = if visible {
        theme.accent_foreground
    } else {
        theme.tab_foreground
    };
    let eye = Icon::new(if visible {
        gpui_kit::assets::IconName::Eye
    } else {
        gpui_kit::assets::IconName::EyeClosed
    })
    .text_color(icon_color);
    div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .rounded_md()
        // Transient highlight for the just-picked component. `flash` is a
        // 1→0 fade driven by the UI timer; at zero alpha 0 paints nothing.
        // Primary token (not a raw rgb literal) keeps the theme contract.
        .bg(theme.primary.alpha(flash * 0.38))
        .child(
            div()
                .flex_1()
                // Compact list: 11px is one step below `text_xs` (12px), an
                // intentional density override requested for this long list.
                .text_size(px(11.))
                .line_height(relative(1.2))
                .truncate()
                .text_color(if visible { theme.foreground } else { theme.muted_foreground })
                .child(name),
        )
        .child(
            Button::new(format!("scene-visibility:{node}"))
                .icon(eye)
                .ghost()
                // Icon-only buttons ignore `compact()`; `xsmall()` takes the
                // eye hitbox from 32px to 20px and is what tightens the row.
                .xsmall()
                .accessibility_label(format!(
                    "{} {}",
                    if visible { "隐藏" } else { "显示" },
                    node
                ))
                .on_click(move |_, _, app| {
                    if let Ok(mut set) = hidden_parts.lock() {
                        if !set.remove(&node) {
                            set.insert(node.clone());
                        }
                    }
                    let _ = weak.update(app, |_, cx| cx.notify());
                }),
        )
        .into_any_element()
}

/// Scene collection card: one switch per GLB node (component id 0 is the
/// empty background slot). Published by the render thread with the rig.
pub(crate) fn scene_collection_card(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let hidden = this.hidden_parts.lock().map(|guard| guard.clone()).unwrap_or_default();
    let components: Vec<String> = this
        .shared_rig
        .get()
        .map(|rig| {
            rig.components
                .iter()
                .skip(1)
                .map(|component| component.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let note = if components.is_empty() {
        inspector_note(cx, "场景加载中…", true)
    } else {
        inspector_note(
            cx,
            format!("{} 个场景对象 · 点眼睛切换显隐", components.len()),
            true,
        )
    };
    // A long scene list gets its own scroll region so the cards below it
    // stay reachable: scroll the list, not the whole inspector. Rows are
    // single text lines with 4px gaps to keep the card compact. The shared
    // ScrollHandle is what a viewport click uses to reveal the picked row.
    let flash = this.scene_flash.map(|(part, at): (u32, Instant)| {
        let remaining = 1.0 - at.elapsed().as_secs_f32() / SCENE_FLASH_DURATION.as_secs_f32();
        (part, remaining.clamp(0.0, 1.0))
    });
    let mut rows = Vec::with_capacity(components.len());
    for (index, name) in components.into_iter().enumerate() {
        let part_id = index as u32 + 1; // component 0 is the background slot
        let intensity = flash
            .filter(|(part, _)| *part == part_id)
            .map(|(_, remaining)| remaining)
            .unwrap_or(0.0);
        rows.push(scene_visibility_row(
            cx,
            name,
            &hidden,
            this.hidden_parts.clone(),
            intensity,
        ));
    }
    // The scroll region must be tracked by `scene_scroll` itself: a viewport
    // click calls `scene_scroll.scroll_to_item()`, whose `active_item` is only
    // consumed by the element that has `track_scroll` + a real `overflow`.
    // gpui-component's `overflow_y_scrollbar()` wraps the div and tracks the
    // scroll area with its *own* keyed handle, so the outer `scene_scroll`
    // never sees any child bounds and the reveal silently does nothing. Use
    // gpui-pre's native `overflow_y_scroll()` on this div and attach the
    // scrollbar visual with the *same* handle.
    let scroll = this.scene_scroll.clone();
    let list = div()
        .id("scene-collection-list")
        .flex()
        .flex_col()
        .gap_1()
        .max_h(px(180.))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .children(rows)
        // Appended last so this absolute overlay stays after the rows in
        // `child_bounds`; `scroll_to_item(part - 1)` still maps to row `part`.
        .vertical_scrollbar(&scroll)
        // Isolate the scroll chain. The inspector root is also scrollable, and
        // gpui fans a wheel event out to every hovered scrollable hitbox. Without
        // this, scrolling over the list moves both the list and the whole panel
        // ("外部滚动"). gpui dispatches in bubble order inner-first, so this
        // listener runs after the built-in scroll handler (which still scrolls
        // the list) and stops the event before it reaches the outer panel.
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .into_any_element();
    let body = vec![note, list];
    inspector_card(cx, "场景集合", None, body)
}

/// BlendShape card: one slider per exported shape. Names come from the
/// render thread (sidecar order); `morph_sliders` are created lazily in
/// `StudioPrototype::sync_morph_sliders`. While the sidecar is still loading,
/// the card shows a single "loading" note so the panel does not jump later.
pub(crate) fn morph_card(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let theme = cx.theme();
    let names: Vec<String> = this
        .morph_names
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let sliders = &this.morph_sliders;
    // Badge count is data-driven: the sidecar may ship 43 or 52 shapes
    // depending on the export policy, so never hard-code the number here.
    let badge_text: String = if names.is_empty() {
        "待加载".to_string()
    } else {
        format!("{} 形", names.len())
    };
    let badge = (
        SharedString::from(badge_text),
        if names.is_empty() { theme.muted_foreground } else { theme.success },
    );
    let body: Vec<AnyElement> = if names.is_empty() || sliders.len() != names.len() {
        vec![inspector_note(cx, "形态键侧车加载中…", true)]
    } else {
        names
            .iter()
            .zip(sliders.iter())
            .map(|(name, slider)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .line_height(relative(1.2))
                            .text_color(theme.foreground)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .child(gpui_kit::component::slider::Slider::new(slider)),
                    )
                    .into_any_element()
            })
            .collect()
    };
    inspector_card(cx, "形态键 · BlendShape", Some(badge), body)
}

pub(crate) fn inspector_panel(
    scene_card: AnyElement,
    view_controls: AnyElement,
    rig_panel_lines: Vec<AnyElement>,
    skin_panel_lines: Vec<AnyElement>,
    pose_panel_lines: Vec<String>,
    morph: AnyElement,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();

    // View controls moved out of the viewport so it stays GPUI-overlay-free
    // for the stage-C wgpu surface. Compass + fixed-view toggle + axis buttons.
    let view = inspector_card(cx, "视角", None, vec![view_controls]);

    // Object card. Also surfaces the current component selection so the
    // picked part has a persistent textual home besides the floating chip.
    let object = inspector_card(
        cx,
        "对象",
        None,
        vec![inspector_note(cx, "nren-12 角色 GLB", false)],
    );

    // Landmark legend card. Swatches keep data semantics (not UI theme colors).
    // Data semantics (not UI theme tokens): convert Rgba swatches to Hsla.
    let amber: Hsla = rgb(0xffbe37).into();
    let blue: Hsla = rgb(0x41cdff).into();
    let pink: Hsla = rgb(0xff699b).into();
    let silver: Hsla = rgb(0xb8c0cc).into();
    let landmark = inspector_card(
        cx,
        "关节点候选",
        Some(("草稿".into(), theme.warning)),
        vec![
            inspector_note(cx, "26 个低置信度 T-Pose 候选点", false),
            legend_row(cx, amber, "琥珀 · 中心 / 面部"),
            legend_row(cx, blue, "蓝 · 角色左侧 (+X)"),
            legend_row(cx, pink, "粉 · 角色右侧 (-X)"),
            legend_row(cx, silver, "银环 · 位于几何体后方（X-Ray）"),
            inspector_note(cx, "仅取主体网格 · 确认前需复核与修正", true),
        ],
    );

    // Report cards: rig / skin / pose summaries keep full text, semantic colored.
    let rig = inspector_card(cx, "骨架 · SHA 骨架 1.0", Some(("草稿".into(), theme.warning)), rig_panel_lines);
    let skin = inspector_card(cx, "蒙皮 · P1-2 自动权重", None, skin_panel_lines);
    let pose_lines: Vec<AnyElement> = pose_panel_lines
        .iter()
        .map(|line| inspector_note(cx, line.clone(), false))
        .collect();
    let pose = inspector_card(cx, "姿态 · P1-3 草稿", None, pose_lines);

    div()
        .w(px(RIGHT_PANEL_WIDTH))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(theme.popover)
        .text_color(theme.foreground)
        .overflow_y_scrollbar()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.foreground)
                .child("检查器"),
        )
        .child(view)
        .child(object)
        .child(scene_card)
        .child(landmark)
        .child(rig)
        .child(skin)
        .child(pose)
        .child(morph)
        .into_any_element()
}
