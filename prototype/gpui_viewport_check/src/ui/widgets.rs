use std::sync::Mutex;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::app::StudioPrototype;

/// Lines from a shared summary mutex, rendered as inspector rows.
/// Render a report line. Status words and numeric tails get semantic colors
/// from the active gpui-kit theme; no hard-coded `rgb()` (style contract §3).
pub(crate) fn report_line(cx: &Context<StudioPrototype>, line: &str) -> AnyElement {
    let theme = cx.theme();
    let (body, tone) = if let Some(rest) = line.strip_prefix("[pass] ") {
        (rest, theme.success)
    } else if let Some(rest) = line.strip_prefix("[warn] ") {
        (rest, theme.warning)
    } else if let Some(rest) = line.strip_prefix("[error] ") {
        (rest, theme.danger)
    } else if line.starts_with("=== ") || line.starts_with("--- ") {
        (line, theme.muted_foreground)
    } else if line.starts_with("     ") || line.starts_with("    ") {
        (line, theme.muted_foreground)
    } else {
        (line, theme.foreground)
    };

    let is_status = line.starts_with("[pass] ")
        || line.starts_with("[warn] ")
        || line.starts_with("[error] ");
    div()
        .flex()
        .gap_1()
        .items_start()
        .text_xs()
        .line_height(relative(1.35))
        .child(
            div()
                .flex_shrink_0()
                .font_family(theme.mono_font_family.clone())
                .text_color(tone)
                .child(if is_status { "●" } else { " " }),
        )
        .child(div().flex_1().min_w_0().text_color(tone).child(body.to_string()))
        .into_any_element()
}

pub(crate) fn summary_lines(summary: &Mutex<Vec<String>>, cx: &Context<StudioPrototype>) -> Vec<AnyElement> {
    summary
        .lock()
        .map(|lines| lines.iter().map(|line| report_line(cx, line)).collect())
        .unwrap_or_default()
}

/// One semantic-colored card: surface background, themed border, 12px pad.
/// Section headings are small/muted; values inherit the foreground token.
pub(crate) fn inspector_card(
    cx: &Context<StudioPrototype>,
    heading: &'static str,
    badge: Option<(SharedString, Hsla)>,
    body: Vec<AnyElement>,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(heading),
                )
                .children(badge.map(|(label, color)| {
                    div()
                        .text_xs()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(color.alpha(0.18))
                        .text_color(color)
                        .child(label)
                        .into_any_element()
                })),
        )
        .children(body)
        .into_any_element()
}

pub(crate) fn inspector_note(cx: &Context<StudioPrototype>, text: impl Into<SharedString>, muted: bool) -> AnyElement {
    let theme = cx.theme();
    div()
        .text_xs()
        .line_height(relative(1.35))
        .text_color(if muted { theme.muted_foreground } else { theme.foreground })
        .child(text.into())
        .into_any_element()
}

pub(crate) fn legend_row(cx: &Context<StudioPrototype>, swatch: Hsla, label: &'static str) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .child(
            div()
                .w(px(9.))
                .h(px(9.))
                .rounded_full()
                .bg(swatch)
                .flex_shrink_0(),
        )
        .child(div().text_color(theme.foreground).child(label))
        .into_any_element()
}

/// One P1-4 probe button: resets the pose and applies the probe's single
/// bone rotation so the viewport shows the semantic action.
pub(crate) fn probe_button(
    label: &'static str,
    bone: &'static str,
    axis: usize,
    degrees: f32,
    cx: &mut Context<StudioPrototype>,
) -> AnyElement {
    div()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(0x383c46))
        .cursor_pointer()
        .child(label)
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            if let Some(rig) = this.shared_rig.get() {
                if let Some(index) = rig.bind.bone_index(bone) {
                    if let Ok(mut pose) = this.pose.lock() {
                        pose.reset_all();
                        pose.set_axis_rotation(index, axis, degrees);
                    }
                }
            }
            cx.notify();
        }))
        .into_any_element()
}

/// One P2-3 face pose button: resets the pose and applies the face bone's
/// rotation so the viewport shows the expression.
///
/// 轴与符号与离线验收一致（`face_pose` 里按语义择优的那一档），所以视口里
/// 看到的和 `--face-pose` 出图是同一个动作。
pub(crate) fn face_pose_button(
    label: &'static str,
    bone: &'static str,
    axis: usize,
    degrees: f32,
    cx: &mut Context<StudioPrototype>,
) -> AnyElement {
    div()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(0x51392e))
        .cursor_pointer()
        .child(label)
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            if let Some(rig) = this.shared_rig.get() {
                if let Some(index) = rig.bind.bone_index(bone) {
                    if let Ok(mut pose) = this.pose.lock() {
                        pose.reset_all();
                        pose.set_axis_rotation(index, axis, degrees);
                    }
                }
            }
            cx.notify();
        }))
        .into_any_element()
}
