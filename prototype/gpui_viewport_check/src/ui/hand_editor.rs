//! Single-hand detail view inside the annotation drawer, independent of the main camera.
use super::palette;
use crate::app::StudioPrototype;
use gpui_kit::*;
use std::{cell::Cell, rc::Rc};

type Cx<'a> = Context<'a, StudioPrototype>;

fn button(
    cx: &Cx,
    label: &'static str,
    enabled: bool,
    action: fn(&mut StudioPrototype),
) -> AnyElement {
    let mut button = div()
        .id(label)
        .rounded_md()
        .px_2()
        .py_1()
        .text_size(px(palette::text::DETAIL))
        .text_color(palette::fg())
        .bg(palette::control())
        .child(label);
    if enabled {
        button = button
            .cursor_pointer()
            .hover(|s| s.bg(palette::accent()).text_color(palette::accent_fg()))
            .on_click(cx.listener(move |this, _, _, cx| {
                action(this);
                cx.notify();
            }));
    } else {
        button = button.text_color(palette::muted());
    }
    button.into_any_element()
}

fn row() -> Div {
    div().flex().items_center().gap_1().flex_shrink_0()
}

pub(crate) fn editor(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let e = &this.hand_editor;
    let ready = e.image.is_some() && !e.busy();
    let side = if e.left { "左手" } else { "右手" };
    let mut body = div()
        .id("hand-detail")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(px(palette::text::DETAIL));
    if e.image.is_some() {
        body = body.child(picture(this, cx));
    } else if !e.busy() {
        body = body.child(button(cx, "重新取景", true, |s| {
            s.hand_editor.shot(false, false)
        }));
    }
    if !e.manual {
        body = body.child(button(
            cx,
            if e.overview {
                "定位特写"
            } else {
                "从全身图重新定位"
            },
            !e.busy() && (!e.overview || e.roi.is_some()),
            |s| s.hand_editor.reframe(),
        ));
    }
    if e.manual {
        body = body.child(
            row()
                .child(format!("已点 {}/21", e.marks.len()))
                .child(button(cx, "撤回", !e.marks.is_empty(), |s| {
                    s.hand_editor.undo()
                }))
                .child(button(cx, "放弃点选", true, |s| {
                    s.hand_editor.reset_box()
                })),
        );
    } else if !e.overview {
        body = body
            .child(
                row()
                    .child(button(cx, "翻面", ready, |s| {
                        s.hand_editor.shot(true, false)
                    }))
                    .child(button(cx, "旋转 90°", ready, |s| {
                        s.hand_editor.shot(false, true)
                    }))
                    .child(button(cx, "重新框选", ready, |s| {
                        s.hand_editor.reset_box()
                    })),
            )
            .child(
                row()
                    .child(button(cx, "识别框内", ready, |s| {
                        s.hand_editor.detect()
                    }))
                    .child(button(cx, "手动从零点选", ready, |s| {
                        s.hand_editor.start_manual()
                    })),
            );
    }
    body = body.child(
        div()
            .flex_shrink_0()
            .text_color(palette::muted())
            .child(e.note.clone()),
    );
    let partial = &this.hand_notes.sides[usize::from(!e.left)];
    if e.manual && e.marks.len() < 21 && (!e.marks.is_empty() || !partial.is_empty()) {
        body = body.child(button(
            cx,
            if e.marks.is_empty() {
                "清除待补草稿"
            } else {
                "暂存待补点"
            },
            ready,
            StudioPrototype::stage_partial_hand,
        ));
    } else if !e.manual && !partial.is_empty() && !e.overview {
        body = body.child(button(
            cx,
            "继续上次补点",
            ready,
            StudioPrototype::resume_partial_hand,
        ));
    }
    if e.marks.len() == 21 {
        body = body.child(row().child(button(
            cx,
            "接受并合入草稿",
            ready,
            StudioPrototype::accept_hand_preview,
        )));
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .p_3()
        .gap_2()
        .child(
            row()
                .justify_between()
                .child(super::widgets::panel_title(format!("{side} · 局部标注")))
                .child(button(cx, "退出特写", true, |s| {
                    s.close_hand_editor();
                })),
        )
        .child(body)
        .into_any_element()
}

pub(super) fn normalized(bounds: Bounds<Pixels>, p: Point<Pixels>) -> [f32; 2] {
    let unit = |v: Pixels, length: Pixels| (f32::from(v) / f32::from(length).max(1.)).clamp(0., 1.);
    [
        unit(p.x - bounds.origin.x, bounds.size.width),
        unit(p.y - bounds.origin.y, bounds.size.height),
    ]
}

fn picture(this: &StudioPrototype, cx: &Cx) -> AnyElement {
    let e = &this.hand_editor;
    let Some(image) = &e.image else {
        return div().into_any_element();
    };
    // Both GPUI event positions and canvas bounds are logical pixels, including after scrolling.
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let layout = bounds.clone();
    let down = bounds.clone();
    let motion = bounds.clone();
    let up = bounds.clone();
    let mut view = div()
        .relative()
        .size(px(264.))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(palette::viewport_clear())
        .rounded_lg()
        .child(
            img(ImageSource::Render(image.clone()))
                .size_full()
                .object_fit(ObjectFit::Fill),
        )
        .child(
            canvas(move |b, _, _| layout.set(b), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.hand_editor
                    .press(normalized(down.get(), event.position));
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            if event.pressed_button == Some(MouseButton::Left)
                && this
                    .hand_editor
                    .drag_to(normalized(motion.get(), event.position), false)
            {
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                cx.stop_propagation();
                if this
                    .hand_editor
                    .drag_to(normalized(up.get(), event.position), true)
                {
                    cx.notify();
                }
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                if this
                    .hand_editor
                    .drag_to(normalized(bounds.get(), event.position), true)
                {
                    cx.notify();
                }
            }),
        );
    if let Some(roi) = e.roi {
        view = view.child(selection(roi));
    }
    for (i, &uv) in e.marks.iter().enumerate() {
        let color = if i == 0 {
            palette::warning()
        } else if i % 4 == 0 {
            palette::success()
        } else {
            palette::accent()
        };
        view = view.child(dot(uv).bg(color).rounded_full());
    }
    view.into_any_element()
}

fn dot([x, y]: [f32; 2]) -> Div {
    div()
        .absolute()
        .left(relative(x))
        .top(relative(y))
        .ml(px(-4.))
        .mt(px(-4.))
        .size(px(8.))
        .border_1()
        .border_color(palette::accent_fg())
}

fn selection([l, t, r, b]: [f32; 4]) -> Div {
    let rect = |x, y, w, h| {
        div()
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .w(relative(w))
            .h(relative(h))
    };
    let mut overlay = div()
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .child(rect(0., 0., 1., t).bg(palette::shadow()))
        .child(rect(0., b, 1., 1. - b).bg(palette::shadow()))
        .child(rect(0., t, l, b - t).bg(palette::shadow()))
        .child(rect(r, t, 1. - r, b - t).bg(palette::shadow()))
        .child(
            rect(l, t, r - l, b - t)
                .border_1()
                .border_color(palette::accent()),
        );
    for uv in [[l, t], [r, t], [r, b], [l, b]] {
        overlay = overlay.child(dot(uv).bg(palette::accent()));
    }
    overlay
}
