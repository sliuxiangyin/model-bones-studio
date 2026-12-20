//! Correction controls share the annotation draft, scroll area and footer.
use super::*;
use crate::annotation::DiagnosticLevel;
use crate::ui::widgets::panel_heading;

type Cx<'a> = Context<'a, StudioPrototype>;

pub(super) fn content(app: &StudioPrototype, cx: &Cx) -> Vec<AnyElement> {
    let state = &app.correction;
    let blocked = app.detection_blocked();
    let no_scope = !(state.body || state.face || state.fingers);
    let mut options = section("校正范围", None, cx)
        .child(toggle("身体", state.body, blocked, cx, |a| {
            &mut a.correction.body
        }))
        .child(toggle("面部", state.face, blocked, cx, |a| {
            &mut a.correction.face
        }))
        .child(toggle("手指", state.fingers, blocked, cx, |a| {
            &mut a.correction.fingers
        }))
        .child(div().pt_2().child(panel_heading("校正选项")))
        .child(toggle(
            "保留手动点",
            state.preserve,
            blocked,
            cx,
            |a| &mut a.correction.preserve,
        ))
        .child(toggle("拖动辅助", state.assist, blocked, cx, |a| {
            &mut a.correction.assist
        }))
        .child(
            div()
                .flex()
                .gap_2()
                .pt_2()
                .child(action(false, blocked || no_scope, cx))
                .child(action(true, blocked || no_scope, cx)),
        );
    let hint = if blocked {
        "当前任务结束后可继续校正。"
    } else if no_scope {
        "请至少选择一个校正范围。"
    } else {
        "检测不修改点位。自动校正仅更新草稿，保存后生效。"
    };
    options = options.child(inspector_note(cx, hint, true));
    vec![
        options.into_any_element(),
        confirmation(app, blocked, cx),
        results(app, blocked, cx),
    ]
}

fn toggle(
    label: &'static str,
    enabled: bool,
    blocked: bool,
    cx: &Cx,
    field: fn(&mut StudioPrototype) -> &mut bool,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .text_color(if blocked {
            palette::muted()
        } else {
            palette::fg()
        })
        .child(label)
        .child(
            Button::new(label)
                .xsmall()
                .w(px(48.))
                .rounded_md()
                .bg(if enabled {
                    palette::toggle_on()
                } else {
                    palette::control()
                })
                .border_1()
                .border_color(if enabled {
                    palette::toggle_on_border()
                } else {
                    palette::border()
                })
                .text_size(px(palette::text::DETAIL))
                .label(if enabled { "开启" } else { "关闭" })
                .accessibility_label(label)
                .disabled(blocked)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.detection_blocked() {
                        let value = field(this);
                        *value = !*value;
                        this.refresh_diagnostics();
                        cx.notify();
                    }
                })),
        )
}

fn action(apply: bool, disabled: bool, cx: &Cx) -> Button {
    let label = if apply {
        "自动校正"
    } else {
        "检测异常"
    };
    Button::new(label)
        .xsmall()
        .flex_1()
        .h(px(28.))
        .rounded_md()
        .text_size(px(palette::text::DETAIL))
        .text_color(if disabled {
            palette::muted()
        } else {
            palette::fg()
        })
        .bg(cx.theme().input)
        .border_1()
        .border_color(cx.theme().border)
        .label(label)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, _, cx| {
            let state = &this.correction;
            if !this.detection_blocked() && (state.body || state.face || state.fingers) {
                this.run_correction(apply, cx);
            }
        }))
}

fn confirmation(app: &StudioPrototype, blocked: bool, cx: &Cx) -> AnyElement {
    let state = app.annotation_state();
    let mut panel = section("人工确认", None, cx);
    let Some(point) = state.selected.as_deref().and_then(|key| state.find(key)) else {
        return panel
            .child(inspector_note(
                cx,
                "选择视口中的点或下方条目，再确认位置。",
                true,
            ))
            .into_any_element();
    };
    let key = point.key.clone();
    let error = state
        .warnings
        .iter()
        .any(|(k, v)| k == &key && *v == DiagnosticLevel::Error);
    let label = if point.confirmed {
        "取消确认"
    } else {
        "确认位置"
    };
    let disabled = blocked
        || !point.valid
        || !point.position.is_finite()
        || (error && !point.confirmed)
        || !app.part_pending.is_empty();
    let hint = if error {
        "请先修复错误，确认不能消除红色提示。"
    } else if point.confirmed {
        "已确认 · 自动校正和重识别均会保留，移动后需重新确认。"
    } else {
        "确认仅保护当前位置，保存后生效。"
    };
    panel = panel.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(palette::text::DETAIL))
                    .text_color(if point.confirmed {
                        palette::success()
                    } else {
                        palette::fg()
                    })
                    .child(format!("{} · {}", point.index, point.name)),
            )
            .child(
                Button::new("confirm-annotation")
                    .xsmall()
                    .h(px(26.))
                    .text_size(px(palette::text::DETAIL))
                    .rounded_md()
                    .label(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !disabled && !this.detection_blocked() {
                            this.toggle_confirmation(&key, cx);
                        }
                    })),
            ),
    );
    panel
        .child(inspector_note(cx, hint, true))
        .into_any_element()
}

fn results(app: &StudioPrototype, blocked: bool, cx: &Cx) -> AnyElement {
    let state = &app.correction;
    let mut list = div().flex().flex_col().flex_shrink_0().gap_1().child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(panel_heading("检测结果"))
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(palette::text::COUNT))
                    .text_color(palette::muted())
                    .child(state.issues.len().to_string()),
            ),
    );
    if !state.summary.is_empty() {
        list = list.child(inspector_note(cx, state.summary.clone(), true));
    } else if state.issues.is_empty() {
        list = list.child(inspector_note(cx, "点击“检测异常”查看结果。", true));
    }
    if !state.issues.is_empty() {
        list = list.child(inspector_note(
            cx,
            "点选条目定位。黄色表示无法判定，不一定放错。",
            true,
        ));
    }
    for (index, (key, label, level)) in state.issues.iter().enumerate() {
        let (prefix, color) = match level {
            DiagnosticLevel::Error => ("错误", palette::danger()),
            DiagnosticLevel::Suggestion => ("建议", palette::correction_suggestion()),
            DiagnosticLevel::Review => ("核对", palette::correction_review()),
        };
        let mut row = div()
            .id(("correction-issue", index))
            .px_2()
            .py_1()
            .rounded_md()
            .text_size(px(palette::text::DETAIL))
            .line_height(relative(1.4))
            .text_color(if blocked { palette::muted() } else { color })
            .child(format!("{prefix} · {label}"));
        if !blocked {
            let key = key.clone();
            row = row
                .cursor_pointer()
                .hover(|s| s.bg(palette::hover()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.detection_blocked() {
                        this.select_issue(&key, cx);
                    }
                }));
        }
        list = list.child(row);
    }
    list.into_any_element()
}
