use std::sync::Mutex;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::{app::StudioPrototype, ui::palette};

pub(crate) fn object_eye(scope: &'static str, name: &str, hidden: bool, cx: &Context<StudioPrototype>) -> AnyElement {
    let toggle = name.to_owned();
    let solo = toggle.clone();
    eye_button(scope, name, hidden)
        .on_mouse_down(MouseButton::Right, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.object_eye(&solo, true);
            cx.notify();
        }))
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.object_eye(&toggle, false);
            cx.notify();
        })).into_any_element()
}

pub(crate) fn eye_button(scope: &str, name: &str, hidden: bool) -> Stateful<Div> {
    use gpui_kit::{assets::IconName, component::{Icon, Sizable}};
    div().id(SharedString::from(format!("{scope}-eye:{name}")))
        .size(px(18.)).flex_shrink_0().flex().items_center().justify_center()
        .rounded(px(4.)).cursor_pointer().hover(|style| style.bg(palette::hover()))
        .child(Icon::new(if hidden { IconName::EyeClosed } else { IconName::Eye })
            .with_size(px(13.)).text_color(if hidden { palette::muted() } else { palette::fg() }))
}

/// Lines from a shared summary mutex, rendered as inspector rows.
/// Status words get a semantic dot; the body keeps the foreground color so the
/// card stays quiet like the design draft's `.status-line`.
pub(crate) fn report_line(cx: &Context<StudioPrototype>, line: &str) -> AnyElement {
    let theme = cx.theme();
    let (body, tone, is_status) = if let Some(rest) = line.strip_prefix("[pass] ") {
        (rest, palette::success(), true)
    } else if let Some(rest) = line.strip_prefix("[warn] ") {
        (rest, palette::warning(), true)
    } else if let Some(rest) = line.strip_prefix("[error] ") {
        (rest, palette::danger(), true)
    } else if line.starts_with("=== ") || line.starts_with("--- ") {
        (line, palette::muted(), false)
    } else if line.starts_with("     ") || line.starts_with("    ") {
        (line, palette::muted(), false)
    } else {
        (line, palette::fg(), false)
    };

    div()
        .flex()
        .gap(px(6.))
        .items_start()
        .text_size(px(palette::text::DETAIL))
        .line_height(relative(1.4))
        .child(
            div()
                .flex_shrink_0()
                .font_family(theme.mono_font_family.clone())
                .text_color(tone)
                .child(if is_status { "●" } else { " " }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(if is_status { palette::fg() } else { tone })
                .child(body.to_string()),
        )
        .into_any_element()
}

pub(crate) fn summary_lines(summary: &Mutex<Vec<String>>, cx: &Context<StudioPrototype>) -> Vec<AnyElement> {
    summary
        .lock()
        .map(|lines| lines.iter().map(|line| report_line(cx, line)).collect())
        .unwrap_or_default()
}

/// One design card: `#2a2d35` surface, 1px border, 8px radius, 12px pad.
/// Section headings are 12px semibold muted; badges are 11px pills.
pub(crate) fn inspector_card(
    _cx: &Context<StudioPrototype>,
    heading: &'static str,
    badge: Option<(SharedString, Hsla)>,
    body: Vec<AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(8.))
        .bg(palette::card())
        .border_1()
        .border_color(palette::border())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    panel_heading(heading),
                )
                .children(badge.map(|(label, color)| {
                    div()
                        .text_size(px(palette::text::DETAIL))
                        .line_height(relative(1.3))
                        .px(px(8.))
                        .py(px(1.))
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

pub(crate) fn panel_title(label: impl Into<SharedString>) -> Div {
    div().text_size(px(palette::text::TITLE))
        .font_weight(FontWeight::BOLD).text_color(palette::fg()).child(label.into())
}

pub(crate) fn panel_heading(label: impl Into<SharedString>) -> Div {
    div().text_size(px(palette::text::ROW))
        .font_weight(FontWeight::SEMIBOLD).text_color(palette::muted()).child(label.into())
}

pub(crate) fn inspector_note(cx: &Context<StudioPrototype>, text: impl Into<SharedString>, muted: bool) -> AnyElement {
    let _ = cx;
    div()
        .text_size(px(palette::text::DETAIL))
        .line_height(relative(1.4))
        .text_color(if muted { palette::muted() } else { palette::fg() })
        .child(text.into())
        .into_any_element()
}

pub(crate) fn legend_row(cx: &Context<StudioPrototype>, swatch: Hsla, label: &'static str) -> AnyElement {
    let _ = cx;
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(palette::text::DETAIL))
        .line_height(relative(1.4))
        .child(
            div()
                .w(px(9.))
                .h(px(9.))
                .rounded_full()
                .bg(swatch)
                .flex_shrink_0(),
        )
        .child(div().text_color(palette::fg()).child(label))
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
        .px(px(9.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(palette::control())
        .text_size(px(palette::text::DETAIL))
        .line_height(relative(1.4))
        .text_color(palette::fg())
        .whitespace_nowrap()
        .cursor_pointer()
        .child(label)
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            if let Some(rig) = this.shared_rig.get() {
                if let Some(index) = rig.bind.bone_index(bone) {
                    if let Ok(mut pose) = this.pose.lock() {
                        pose.reset_all();
                        pose.set_axis_rotation(index, axis, degrees);
                    }
                    // Probe buttons drive the pose directly; keep the face
                    // controller handles in sync with the reset pose.
                    this.pose_values = crate::pose::ControllerValues::default();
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
        .px(px(9.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(palette::face())
        .text_size(px(palette::text::DETAIL))
        .line_height(relative(1.4))
        .text_color(palette::fg())
        .whitespace_nowrap()
        .cursor_pointer()
        .child(label)
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            if let Some(rig) = this.shared_rig.get() {
                if let Some(index) = rig.bind.bone_index(bone) {
                    if let Ok(mut pose) = this.pose.lock() {
                        pose.reset_all();
                        pose.set_axis_rotation(index, axis, degrees);
                    }
                    // Face pose buttons overwrite face bones directly; reset
                    // the slider handles so the overlay does not disagree.
                    this.pose_values = crate::pose::ControllerValues::default();
                }
            }
            cx.notify();
        }))
        .into_any_element()
}
