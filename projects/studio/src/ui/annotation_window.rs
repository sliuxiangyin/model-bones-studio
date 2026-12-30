//! In-viewport annotation drawer. Layout and native clipping share one rectangle.
mod correction;
mod face_panel;
mod face_preview;

use super::annotation_groups;
use crate::{
    annotation::AnnotationSet,
    app::{AppMode, StudioPrototype},
    ui::{palette, widgets::inspector_note},
};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Placement, Sizable,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
    },
    *,
};

/// Expanded drawer width, matching the annotation-group design draft. Shared
/// with the pose drawer so both panels sit in the same in-viewport slot.
pub(super) const PANEL_WIDTH: f32 = 300.0;
pub(super) const COLLAPSED_WIDTH: f32 = 26.0;
/// Pose and weight drawers keep two icon rows; shared `rail_top` stays on it.
pub(super) const RAIL_HEIGHT: f32 = 2.0 * 28.0;
const RAIL_ROW_HEIGHT: f32 = 28.0;
/// Annotation rail: 标注 / 面部预览 / 校正, three rows (84 px).
const FACE_RAIL_HEIGHT: f32 = 4.0 * RAIL_ROW_HEIGHT + 3.0;

pub(super) fn rail_top(height: f32) -> f32 {
    152.0_f32.min((height - RAIL_HEIGHT).max(0.0))
}

/// Rail top for the three-icon annotation bar, never clipped by short viewports.
fn face_rail_top(height: f32) -> f32 {
    152.0_f32.min((height - FACE_RAIL_HEIGHT).max(0.0))
}

impl StudioPrototype {
    pub(crate) fn open_annotations(&mut self, cx: &mut Context<Self>) {
        self.enter_app_mode(AppMode::Annotate);
        if self.app_mode == AppMode::Annotate {
            self.annotation_expanded = true;
            self.correction.open = false;
            self.preview_open = false;
        }
        cx.notify();
    }

    pub(crate) fn face_view_width(&self) -> Option<f32> {
        let (_, _, width, _) = self.image_rect?;
        Some(drawer_rect(self).map_or(width, |rect| rect.x))
    }

    fn detection_blocked(&self) -> bool {
        self.annotation_busy() || self.bake_confirm || self.bake_rx.is_some()
    }
}

pub(super) fn drawer_rect(
    app: &StudioPrototype,
) -> Option<crate::app::native_viewport::OverlayCutout> {
    if !app.annotation_adjust_active
        || app.app_mode != AppMode::Annotate
        || app.sculpt_camera.is_some()
    {
        return None;
    }
    let (_, _, w, h) = app.image_rect?;
    if w <= 0. || h <= 0. {
        return None;
    }
    let (y, width, height) = if app.annotation_expanded {
        // The drawer hugs the viewport's right edge from just below the topbar
        // all the way down to the status bar.
        (0.0, PANEL_WIDTH, h)
    } else {
        let y = face_rail_top(h);
        (y, COLLAPSED_WIDTH, FACE_RAIL_HEIGHT)
    };
    Some(crate::app::native_viewport::OverlayCutout {
        x: (w - width).max(0.0),
        y,
        width: width.min(w),
        height: height.min(h - y),
    })
}

pub(super) fn drawer(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> Option<AnyElement> {
    let rect = drawer_rect(app)?;
    let panel = div()
        .id("annotation-drawer")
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
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation());
    if !app.annotation_expanded {
        return Some(
            panel
                .border_1()
                .rounded_lg()
                .bg(palette::topbar())
                .items_center()
                .child(rail_bar(cx))
                .into_any_element(),
        );
    }
    let panel = panel.bg(palette::panel()).border_l_1().shadow(vec![
        BoxShadow::new(px(0.), px(8.), palette::shadow()).blur_radius(px(24.)),
    ]);

    if app.hand_editor_active() {
        return Some(
            panel
                .child(super::hand_editor::editor(app, cx))
                .into_any_element(),
        );
    }
    if app.preview_open {
        return Some(panel.child(face_panel::panel(app, cx)).into_any_element());
    }
    if app.validator_open {
        return Some(panel.child(validator::drawer(app, cx)).into_any_element());
    }
    app.init_body_editor();
    let header = drawer_header(app.correction.open, cx);
    Some(
        panel
            .child(header)
            .when(!app.correction.open, |d| d.child(div().px_3().pb_2().flex_shrink_0().child(body_attachments::tabs(app, cx))))
            .child(drawer_body(app, cx))
            .child(drawer_footer(app, cx))
            .into_any_element(),
    )
}

#[derive(Clone, Copy)]
enum RailKind {
    Annotation,
    Preview,
    Correction,
    Validator,
}

fn rail_bar(cx: &Context<StudioPrototype>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .child(rail_button(RailKind::Annotation, cx))
        .child(rail_button(RailKind::Preview, cx))
        .child(div().w(px(18.)).h(px(1.)).bg(palette::border()))
        .child(rail_button(RailKind::Correction, cx))
        .child(rail_button(RailKind::Validator, cx))
        .into_any_element()
}

fn rail_button(kind: RailKind, cx: &Context<StudioPrototype>) -> Button {
    let (id, icon, label) = match kind {
        RailKind::Validator => ("expand-validator", IconName::Search, "蒙皮质量检测"),
        RailKind::Annotation => ("expand-annotations", IconName::Crosshair, "标注"),
        RailKind::Preview => ("expand-face-panel", IconName::Eye, "面部预览"),
        RailKind::Correction => ("expand-correction", IconName::SlidersHorizontal, "校正"),
    };
    Button::new(id)
        .ghost()
        .w(px(COLLAPSED_WIDTH))
        .h(px(RAIL_ROW_HEIGHT))
        .p_0()
        .rounded_md()
        .text_color(palette::muted())
        .icon(Icon::new(icon).with_size(px(13.)))
        .accessibility_label(label)
        .tooltip(label)
        .tooltip_placement(Placement::Right)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.annotation_expanded = true;
            this.validator_open = matches!(kind, RailKind::Validator);
            match kind {
                RailKind::Annotation | RailKind::Validator => {
                    this.correction.open = false;
                    this.preview_open = false;
                }
                RailKind::Preview => { this.switch_binding_tab(true); this.open_face_panel(this.preview_tab); }
                RailKind::Correction => {
                    this.correction.open = true;
                    this.preview_open = false;
                }
            }
            cx.notify();
        }))
}

fn drawer_header(correction: bool, cx: &Context<StudioPrototype>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(12.))
        .pt(px(12.))
        .pb(px(8.))
        .flex_shrink_0()
        .gap_2()
        .child(super::widgets::panel_title(if correction {
            "校正"
        } else {
            "标注"
        }))
        .child(div().flex_1())
        .children(correction.then(|| {
            Button::new("back-to-annotations")
                .ghost()
                .xsmall()
                .text_size(px(palette::text::DETAIL))
                .text_color(palette::fg())
                .label("返回标注")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.correction.open = false;
                    this.preview_open = false;
                    cx.notify();
                }))
        }))
        .child(
            Button::new("close-annotations")
                .ghost()
                .rounded(px(5.))
                .text_size(px(palette::text::ROW))
                .text_color(palette::muted())
                .px(px(6.))
                .py(px(2.))
                .h(px(23.5))
                .label("×")
                .tooltip("收起标注")
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.annotation_busy() { return; }
                    if this.annotation_dirty() && !this.correction.open {
                        this.close_binding_prompt = true;
                    } else {
                        this.annotation_expanded = false;
                        this.correction.open = false;
                    }
                    cx.notify();
                })),
        )
        .into_any_element()
}

#[derive(Clone, Copy)]
enum Target {
    Body,
    Face,
    Fingers,
}

fn status_badge(status: String, _cx: &Context<StudioPrototype>) -> AnyElement {
    let color = if ["未检出", "失败", "未有效绑定", "无有效权重"]
        .iter()
        .any(|word| status.contains(word))
    {
        palette::danger()
    } else if status.contains('待') || status.contains('未') || status.starts_with("权重 ") {
        palette::warning()
    } else {
        palette::muted()
    };
    div()
        .flex_1()
        .min_w_0()
        .text_size(px(palette::text::DETAIL))
        .text_color(color)
        .child(status)
        .into_any_element()
}

fn detection_controls(
    target: Target,
    visible: bool,
    blocked: bool,
    cx: &Context<StudioPrototype>,
) -> (Button, Button) {
    let (label, action, eye) = match target {
        Target::Body => ("身体", "ARP 自动识别（身体）", "annot-show-body"),
        Target::Face => ("面部", "自动识别（面部）", "annot-show-face"),
        Target::Fingers => ("手指", "自动识别（手指）", "annot-show-fingers"),
    };
    let detect = Button::new(action)
        .xsmall()
        .flex_shrink_0()
        .h(px(26.))
        .px(px(10.))
        .py(px(3.))
        .rounded(px(7.))
        .bg(cx.theme().input)
        .border_1()
        .border_color(cx.theme().border)
        .text_color(palette::fg())
        .text_size(px(palette::text::DETAIL))
        .label(label)
        .accessibility_label(action)
        .tooltip(action)
        .disabled(blocked)
        .on_click(cx.listener(move |this, _, _, cx| {
            if this.detection_blocked() {
                return;
            }
            match target {
                Target::Body => this.start_auto_detect(cx),
                Target::Face => this.start_face_detect(cx),
                Target::Fingers => this.start_hand_detect([true, true], cx),
            };
        }));
    let verb = if visible { "隐藏" } else { "显示" };
    let toggle = Button::new(eye)
        .ghost()
        .size(px(20.))
        .rounded(px(5.))
        .flex_shrink_0()
        .text_color(if visible {
            palette::fg()
        } else {
            palette::muted()
        })
        .icon(Icon::new(if visible {
            IconName::Eye
        } else {
            IconName::EyeClosed
        }))
        .accessibility_label(format!("{verb}{label}标注"))
        .tooltip(format!("{verb}{label}标注"))
        .on_click(cx.listener(move |this, _, _, cx| {
            match target {
                Target::Body => this.annotation_toggle_visible_set(AnnotationSet::Body),
                Target::Face => this.annotation_toggle_visible_set(AnnotationSet::Face),
                Target::Fingers => this.toggle_fingers(),
            };
            cx.notify();
        }));
    (detect, toggle)
}

fn detection_row((detect, toggle): (Button, Button), status: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .h(px(30.))
        .gap(px(8.))
        .px(px(4.))
        .rounded(px(7.))
        .hover(|style| style.bg(palette::hover()))
        .child(detect)
        .child(status)
        .child(toggle)
        .into_any_element()
}

fn hand_row(
    left: bool,
    status: String,
    blocked: bool,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let side = if left { "左手" } else { "右手" };
    let label = "手动框选";
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(palette::text::DETAIL))
        .child(side)
        .child(status_badge(status, cx))
        .child(
            Button::new(if left { "retry-left" } else { "retry-right" })
                .xsmall()
                .label("重试")
                .tooltip(format!("仅重新识别{side}"))
                .disabled(blocked)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.detection_blocked() {
                        this.start_hand_detect([left, !left], cx);
                    }
                })),
        )
        .child(
            Button::new(if left { "manual-left" } else { "manual-right" })
                .xsmall()
                .text_size(px(palette::text::DETAIL))
                .text_color(palette::fg())
                .label(label)
                .tooltip(format!("自动识别失败时手动框选{side}"))
                .disabled(blocked)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.detection_blocked() {
                        this.open_hand_editor(left, cx);
                    }
                })),
        )
        .into_any_element()
}

#[derive(IntoElement)]
struct FingerDetails {
    summary: &'static str,
    controls: (Button, Button),
    hands: [AnyElement; 2],
}

impl RenderOnce for FingerDetails {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let expanded = window.use_keyed_state(self.summary, cx, |_, _| self.summary != "已识别");
        let open = *expanded.read(cx);
        let summary = Button::new("hand-details")
            .xsmall()
            .ghost()
            .text_size(px(palette::text::DETAIL))
            .text_color(if self.summary == "已识别" {
                palette::muted()
            } else {
                palette::warning()
            })
            .px_0()
            .gap(px(4.))
            .label(self.summary)
            .icon(Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            }))
            .tooltip(if open {
                "收起双手"
            } else {
                "展开双手并框选纠偏"
            })
            .on_click(move |_, window, cx| {
                expanded.update(cx, |value, _| *value = !*value);
                window.refresh();
            });
        let row = detection_row(
            self.controls,
            div().flex_1().min_w_0().child(summary).into_any_element(),
        );
        let column = div().flex().flex_col().gap_1().child(row);
        if open {
            column.children(self.hands)
        } else {
            column
        }
    }
}

pub(super) fn section(
    title: &'static str,
    hint: Option<&'static str>,
    _cx: &Context<StudioPrototype>,
) -> Div {
    div().flex().flex_col().flex_shrink_0().gap(px(6.)).child(
        div()
            .flex()
            .justify_between()
            .items_center()
            .px(px(2.))
            .child(super::widgets::panel_heading(title))
            .children(hint.map(|text| {
                div()
                    .text_size(px(palette::text::DETAIL))
                    .text_color(palette::muted())
                    .child(text)
            })),
    )
}

fn drawer_toolbar(
    app: &StudioPrototype,
    cx: &Context<StudioPrototype>,
    [body_visible, face_visible, fingers_visible]: [bool; 3],
) -> AnyElement {
    let blocked = app.detection_blocked();
    let [body, face, left, right] = app.annotation_statuses();
    let summary = match (left.as_str(), right.as_str()) {
        ("识别中…", _) | (_, "识别中…") => "识别中…",
        ("已识别", "已识别") => "已识别",
        ("待保存", "待保存" | "已识别") | ("已识别", "待保存") => "待保存",
        (_, "已识别" | "待保存") => "左手待处理",
        ("已识别" | "待保存", _) => "右手待处理",
        _ => "双手待处理",
    };
    section("自动识别", Some("显示标注"), cx)
        .child(
            Button::new("detect-missing")
                .xsmall()
                .label("仅识别缺失")
                .tooltip("只补缺失分组，保留手工待补点，保存后生效")
                .disabled(blocked)
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.detection_blocked() {
                        this.detect_missing(cx);
                    }
                })),
        )
        .when(app.binding_face_tab, |d| d.child(detection_row(
            detection_controls(Target::Face, face_visible, blocked, cx), status_badge(face, cx),
        )))
        .when(!app.binding_face_tab, |d| d.child(detection_row(
            detection_controls(Target::Body, body_visible, blocked, cx), status_badge(body, cx),
        )).child(FingerDetails {
            summary, controls: detection_controls(Target::Fingers, fingers_visible, blocked, cx),
            hands: [hand_row(true, left, blocked, cx), hand_row(false, right, blocked, cx)],
        }))
        .into_any_element()
}

fn drawer_body(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let mut children = if app.correction.open {
        correction::content(app, cx)
    } else {
        annotation_content(app, cx)
    };
    if (app.correction.open || !app.binding_face_tab) && let Some(binding) = correction::finger_binding(app, cx) {
        children.insert(usize::from(!app.correction.open), binding);
    }
    let busy = app.annotation_busy();
    if let Some(progress) = &app.auto_detect_progress {
        children.push(inspector_note(cx, progress.clone(), false));
    }
    if busy && app.auto_detect_rx.is_none() {
        children.push(inspector_note(cx, "正在处理标注或更新绑定…", true));
    }
    if !app.annotation_note.is_empty() {
        children.push(inspector_note(cx, app.annotation_note.clone(), false));
    }
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(12.))
        .pt(px(4.))
        .px(px(12.))
        .pb(px(12.))
        .id(("binding-drawer", usize::from(app.binding_face_tab)))
        .track_scroll(&app.drawer_scroll[usize::from(app.binding_face_tab)])
        .overflow_y_scroll()
        .children(children)
        .into_any_element()
}

use gpui_kit::prelude::FluentBuilder;
mod body_attachments;
mod validator;

fn annotation_content(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> Vec<AnyElement> {
    let state = app.annotation_state();
    let mut children = vec![drawer_toolbar(
        app,
        cx,
        [state.show_body, state.show_face, state.show_fingers],
    )];
    if app.binding_face_tab {
        children.push(
            section("面部部件绑定", None, cx)
                .children(annotation_groups::part_groups(app, cx))
                .into_any_element(),
        );
    } else {
        children.extend(body_attachments::panel(app, cx));
        return children;
    }
    if !state.locators.is_empty() {
        children.push(
            section("面部特殊标注", None, cx)
                .child(annotation_groups::face_locators::jaw_mode(app.face_options().jaw_enhanced, &state, cx))
                .children(annotation_groups::face_locators::rows(&state, cx))
                .into_any_element(),
        );
    }
    if state.face_status.starts_with("面部标注读取失败") {
        children.push(inspector_note(cx, state.face_status.clone(), true));
    }
    children
}

fn drawer_footer(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    if app.close_binding_prompt {
        return div().flex().flex_col().p_3().gap_2().child("放弃两页未保存的修改？")
            .child(Button::new("keep-editing").small().label("继续编辑").on_click(cx.listener(|s,_,_,cx| {
                s.close_binding_prompt = false; cx.notify();
            })))
            .child(Button::new("discard-tabs").small().label("放弃修改并收起").on_click(cx.listener(|s,_,_,cx| {
                s.discard_binding_tabs(cx);
            }))).into_any_element();
    }
    let busy = app.annotation_busy();
    let blocked = busy || app.bake_rx.is_some();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(10.))
        .border_t_1()
        .border_color(cx.theme().border)
        .flex_shrink_0()
        .child(
            Button::new("annot-discard")
                .small()
                .flex_1()
                .h(px(32.))
                .rounded(px(8.))
                .text_size(px(palette::text::ROW))
                .border_1()
                .border_color(cx.theme().border)
                .bg(palette::topbar())
                .text_color(palette::fg())
                .label("取消")
                .disabled(blocked)
                .on_click(cx.listener(|this, _, _, cx| this.annotation_discard(cx))),
        )
        .child(
            Button::new("annot-save")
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
                .label(if app.annotation_job_rx.is_some() {
                    "保存中…"
                } else {
                    "保存"
                })
                .disabled(blocked || !app.binding_dirty(app.binding_face_tab))
                .on_click(cx.listener(|this, _, _, cx| this.annotation_save(cx))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    #[test]
    fn rail_stays_below_compass_and_inside_short_viewports() {
        assert_eq!(super::rail_top(720.), 152.);
        assert_eq!(super::rail_top(160.), 104.);
        assert_eq!(super::rail_top(20.), 0.);
    }

    #[test]
    fn face_rail_with_three_icons_stays_on_screen() {
        assert_eq!(super::FACE_RAIL_HEIGHT, 84.);
        assert_eq!(super::face_rail_top(720.), 152.);
        assert_eq!(super::face_rail_top(200.), 116.);
        assert_eq!(super::face_rail_top(60.), 0.);
    }
}
