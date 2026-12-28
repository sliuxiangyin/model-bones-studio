//! Face preview drawer. Keep generation feedback above the scrollable key list.
mod ctrl;
mod expr;
mod rig;
mod shape;

use super::*;
use crate::{
    app::annotations::FacePanelTab,
    render::AnnotationOverlayState,
    ui::{
        palette,
        widgets::{inspector_note, panel_heading, panel_title},
    },
};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable,
        input::{Input, InputState},
    },
};
use model_core::face::control_rig::{ControlRig, Controls};

pub(super) type Cx<'a> = Context<'a, StudioPrototype>;

/// Controls matching what the renderer currently shows: the active combo, or
/// a fresh set with the currently selected pose at full strength.
pub(super) fn effective_controls(state: &AnnotationOverlayState, names: &[String]) -> Controls {
    if let Some(c) = &state.preview_controls {
        return c.clone();
    }
    let mut c = Controls::for_set(state.expression_set, names);
    if let Some(pose) = state.preview_pose()
        && pose.label != "neutral"
        && let Ok(rig) = ControlRig::embedded()
    {
        let _ = rig.set(&mut c, &pose.label, 1.);
    }
    c
}

pub(super) fn panel(app: &StudioPrototype, cx: &Cx) -> AnyElement {
    let pane: AnyElement = match app.preview_tab {
        FacePanelTab::Rig => rig::pane(app, cx).into_any_element(),
        FacePanelTab::Expr => expr::pane(app, cx).into_any_element(),
        FacePanelTab::Ctrl => ctrl::pane(app, cx).into_any_element(),
        FacePanelTab::Shape => shape::pane(app, cx).into_any_element(),
    };
    let mut content = vec![pane];
    if !app.annotation_note.is_empty() {
        content.insert(0, note(cx, app.annotation_note.clone(), false));
    }
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(header(cx))
        .child(tabs(app, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(12.))
                .px(px(12.))
                .pt(px(4.))
                .pb(px(12.))
                .overflow_y_scrollbar()
                .children(content),
        )
        .child(footer(app, cx))
        .into_any_element()
}

fn header(cx: &Cx) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px(px(12.))
        .pt(px(12.))
        .pb(px(8.))
        .flex_shrink_0()
        .child(panel_title("面部预览"))
        .child(div().flex_1())
        .child(
            Button::new("close-face-panel")
                .ghost()
                .rounded(px(5.))
                .h(px(23.5))
                .px(px(6.))
                .py(px(2.))
                .text_size(px(palette::text::ROW))
                .text_color(palette::muted())
                .label("×")
                .tooltip("收起面部预览，保留状态")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_face_panel();
                    cx.notify();
                })),
        )
        .into_any_element()
}

fn tabs(app: &StudioPrototype, cx: &Cx) -> AnyElement {
    let mut row = div()
        .flex()
        .gap(px(2.))
        .px(px(12.))
        .pb(px(8.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(palette::border());
    for tab in FacePanelTab::ALL {
        let active = app.preview_tab == tab;
        row = row.child(
            Button::new(format!("face-tab-{}", tab.label()))
                .ghost()
                .flex_1()
                .h(px(26.))
                .p_0()
                .rounded_full()
                .border_1()
                .border_color(if active {
                    palette::border()
                } else {
                    palette::panel()
                })
                .bg(if active {
                    palette::topbar()
                } else {
                    palette::panel()
                })
                .text_size(px(palette::text::ROW))
                .text_color(if active {
                    palette::fg()
                } else {
                    palette::muted()
                })
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .label(tab.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_face_panel(tab);
                    cx.notify();
                })),
        );
    }
    row.into_any_element()
}

fn footer(app: &StudioPrototype, cx: &Cx) -> AnyElement {
    if let Some(flag) = &app.shape_cancel {
        use std::sync::atomic::Ordering;
        let stopping = flag.load(Ordering::Relaxed);
        return div().flex().flex_shrink_0().p_3().child(
            btn("cancel-shape-generation", if stopping { "正在取消…" } else { "取消生成" })
                .disabled(stopping)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(flag) = &this.shape_cancel {
                        flag.store(true, Ordering::Relaxed);
                        this.annotation_note = "正在取消，等待当前计算结束…".into();
                        cx.notify();
                    }
                }))
        ).into_any_element();
    }
    if let Some(job) = &app.track_job {
        let job = job.clone();
        return div()
            .flex()
            .items_center()
            .justify_between()
            .flex_shrink_0()
            .p_3()
            .child(job.status(&app.annotation_note))
            .child(
                btn("cancel-face-track", "取消烘焙")
                    .disabled(!job.running())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        job.cancel();
                        cx.notify();
                    })),
            )
            .into_any_element();
    }
    let state = app.annotation_state();
    let blocked = app.annotation_busy();
    div()
        .flex()
        .items_center()
        .gap_2()
        .px(px(12.))
        .py(px(10.))
        .border_t_1()
        .border_color(palette::border())
        .flex_shrink_0()
        .child(
            Button::new("face-reset-neutral")
                .small()
                .flex_1()
                .h(px(32.))
                .rounded(px(8.))
                .text_size(px(palette::text::ROW))
                .border_1()
                .border_color(palette::border())
                .bg(palette::topbar())
                .text_color(palette::fg())
                .label("恢复中性")
                .tooltip("清除当前组合并回到中性姿态")
                .disabled(blocked)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_face_controls();
                    cx.notify();
                })),
        )
        .child(
            Button::new("face-save-shape")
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
                .label("保存")
                .tooltip("保存标注和部件设置。形态键在生成成功后自动保存到工程。")
                .disabled(blocked || !state.loaded || !app.annotation_adjust_active)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.annotation_save(cx);
                    cx.notify();
                })),
        )
        .into_any_element()
}

pub(super) fn section(title: &'static str, hint: Option<String>) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(2.))
                .child(panel_heading(title))
                .children(hint.map(|text| {
                    div()
                        .text_size(px(palette::text::DETAIL))
                        .text_color(palette::muted())
                        .child(text)
                })),
        )
}

pub(super) fn btn(id: impl Into<SharedString>, label: &'static str) -> Button {
    Button::new(id.into())
        .xsmall()
        .h(px(26.))
        .px(px(10.))
        .rounded(px(7.))
        .border_1()
        .border_color(palette::border())
        .bg(palette::input())
        .text_size(px(palette::text::DETAIL))
        .text_color(palette::fg())
        .label(label)
}

pub(super) fn accent(b: Button) -> Button {
    b.border_color(palette::accent())
        .bg(palette::accent())
        .text_color(palette::accent_fg())
        .font_weight(FontWeight::SEMIBOLD)
}

/// Accent only while the action is actually available; disabled buttons stay
/// grey so a not-yet-migrated command never reads as clickable.
pub(super) fn accent_if(enabled: bool, b: Button) -> Button {
    if enabled { accent(b) } else { b }
}

pub(super) fn mini(id: impl Into<SharedString>, label: &'static str) -> Button {
    Button::new(id.into())
        .xsmall()
        .w(px(22.))
        .h(px(22.))
        .p_0()
        .rounded(px(5.))
        .border_1()
        .border_color(palette::border())
        .bg(palette::control())
        .text_size(px(palette::text::ROW))
        .text_color(palette::fg())
        .label(label)
}

pub(super) fn chip(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
) -> Button {
    let b = Button::new(id.into())
        .xsmall()
        .h(px(24.))
        .px(px(9.))
        .rounded(px(6.))
        .border_1()
        .text_size(px(palette::text::DETAIL))
        .label(label);
    if active {
        b.border_color(palette::border())
            .bg(palette::topbar())
            .text_color(palette::fg())
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        b.border_color(palette::control())
            .bg(palette::control())
            .text_color(palette::muted())
    }
}

pub(super) fn range_head(
    cx: &Cx,
    label: impl Into<SharedString>,
    readout: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(palette::text::DETAIL))
        .text_color(palette::fg())
        .child(label.into())
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(palette::text::COUNT))
                .text_color(palette::muted())
                .child(readout.into()),
        )
}

pub(super) fn search_box(input: &Entity<InputState>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(palette::border())
        .bg(palette::input())
        .child(
            Input::new(input)
                .xsmall()
                .appearance(false)
                .cleanable(true)
                .prefix(
                    Icon::new(IconName::Search)
                        .with_size(px(12.))
                        .text_color(palette::muted()),
                ),
        )
}

/// Wrapped inspection note constrained to the drawer width.
pub(super) fn note(cx: &Cx, text: impl Into<SharedString>, muted: bool) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .child(inspector_note(cx, text, muted))
        .into_any_element()
}

pub(super) fn hstack(children: Vec<AnyElement>) -> Div {
    div().flex().gap(px(6.)).children(children)
}
