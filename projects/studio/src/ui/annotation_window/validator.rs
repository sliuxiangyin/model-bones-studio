use super::*;

pub(super) fn panel(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let (busy, lines, n, selected) = app.shared_rig.validation_status();
    let blocked = app.detection_blocked() || app.shared_rig.get().is_none();
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded_md()
        .bg(cx.theme().colors.background)
        .child(
            Button::new("skin-validator")
                .small()
                .label(if busy {
                    "正在检测多姿态…"
                } else {
                    "蒙皮质量检测"
                })
                .disabled(busy || blocked)
                .on_click(cx.listener(|app, _, _, cx| {
                    app.shared_rig.start_validation();
                    cx.notify();
                })),
        )
        .child(inspector_note(
            cx,
            "只读检测 · 红色标出边长变化 ≥ 2 倍或面积变化 ≥ 3 倍的面。衣物穿插与急折可回放姿态，红色不代表相交位置。",
            false,
        ));
    let offset = lines.len() - n;
    if selected.is_some() {
        panel = panel.child(
            Button::new("restore-validator")
                .small()
                .label("恢复原姿态")
                .on_click(cx.listener(|app, _, _, cx| {
                    app.shared_rig.validation_preview(None);
                    cx.notify();
                })),
        );
    }
    for (i, line) in lines.into_iter().enumerate() {
        if i >= offset {
            let id = i - offset;
            let active = selected == Some(id);
            panel = panel.child(
                Button::new(("validator-hit", id))
                    .small()
                    .disabled(blocked)
                    .label(if active {
                        "结束预览"
                    } else {
                        "预览异常姿态"
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.shared_rig.validation_preview((!active).then_some(id));
                        cx.notify();
                    })),
            );
        }
        for text in line.lines() {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(if i >= offset {
                        cx.theme().colors.foreground
                    } else {
                        cx.theme().colors.muted_foreground
                    })
                    .child(text.to_owned()),
            );
        }
    }
    panel.into_any_element()
}
