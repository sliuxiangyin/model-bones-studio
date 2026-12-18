//! The main view owns all edit state. This non-modal window only observes it.
use crate::{
    app::{AppMode, StudioPrototype},
    ui::{
        palette,
        widgets::{inspector_note, legend_row},
    },
};
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
    },
    *,
};

struct AnnotationWindow {
    owner: WeakEntity<StudioPrototype>,
}

impl StudioPrototype {
    pub(crate) fn open_annotations(&mut self, parent: &Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.annotation_window {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            return;
        }
        if self.annotation_adjust_active
            || self.app_mode != AppMode::Edit
            || self.sculpt_camera.is_some()
            || self.bake_confirm
            || self.bake_rx.is_some()
        {
            return;
        }
        let bounds = parent.bounds();
        let width = px(322.);
        let height = (bounds.size.height - px(96.)).clamp(px(410.), px(670.));
        let origin = point(
            bounds.origin.x + bounds.size.width - width - px(16.),
            bounds.origin.y + px(48.),
        );
        let options = WindowOptions {
            kind: WindowKind::Floating,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin,
                size: size(width, height),
            })),
            window_min_size: Some(size(px(285.), px(330.))),
            titlebar: Some(TitlebarOptions {
                title: Some("模型标注调整".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let owner = cx.entity();
        let task = open_window(options, cx, move |window, cx| {
            let weak = owner.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                weak.update(cx, |studio, cx| {
                    let close = studio.request_annotation_close();
                    cx.notify();
                    close
                })
                .unwrap_or(true)
            });
            cx.new(|cx| {
                cx.observe_in(&owner, window, |_, studio, window, cx| {
                    if studio.read(cx).annotation_adjust_active {
                        cx.notify();
                    } else {
                        window.remove_window();
                    }
                })
                .detach();
                cx.observe_release_in(&owner, window, |_, _, window, _| window.remove_window())
                    .detach();
                AnnotationWindow {
                    owner: owner.downgrade(),
                }
            })
        });
        self.begin_adjustment();
        cx.notify();
        cx.spawn(async move |owner, cx| {
            let opened = task.await;
            let _ = owner.update(cx, |studio, cx| {
                match opened {
                    Ok((handle, _)) if studio.annotation_adjust_active => {
                        studio.annotation_window = Some(handle)
                    }
                    Ok((handle, _)) => {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                    }
                    Err(err) => {
                        studio.finish_adjustment();
                        studio.annotation_note = format!("无法打开标注窗口，{err}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for AnnotationWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self
            .owner
            .update(cx, |studio, cx| annotation_adjust_panel(studio, cx))
            .unwrap_or_default();
        div()
            .size_full()
            .bg(palette::panel())
            .text_color(palette::fg())
            .text_size(px(13.))
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .overflow_y_scrollbar()
            .children(rows)
    }
}

fn annotation_adjust_panel(
    this: &StudioPrototype,
    cx: &Context<StudioPrototype>,
) -> Vec<AnyElement> {
    use gpui_kit::component::Disableable;
    let state = this.annotation_state();
    let busy = this.annotation_busy();
    let blocked = busy || this.bake_rx.is_some();
    let (body_changed, face_changed) = this.annotation_changed_counts();
    let selected = state
        .selected
        .as_ref()
        .and_then(|key| state.find(key).cloned());
    let mut body: Vec<AnyElement> = Vec::new();
    if this.annotation_confirm_close {
        body.push(inspector_note(
            cx,
            "有未保存的标注，放弃修改并关闭窗口吗？",
            false,
        ));
        body.push(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("confirm-discard")
                        .small()
                        .label("放弃并关闭")
                        .on_click(cx.listener(|this, _, _, cx| this.annotation_discard(cx))),
                )
                .child(
                    Button::new("keep-adjusting")
                        .small()
                        .primary()
                        .label("继续调整")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.annotation_confirm_close = false;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        return body;
    }
    body.push(inspector_note(
        cx,
        format!(
            "已加载：身体 {} 点 · 面部 {} 点",
            state.body_count(),
            state.face_count()
        ),
        false,
    ));
    if !state.face_available && !state.face_status.is_empty() {
        body.push(inspector_note(cx, state.face_status.clone(), true));
    }
    body.push(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("annot-show-body")
                    .small()
                    .ghost()
                    .label(if state.show_body {
                        "身体：显示"
                    } else {
                        "身体：隐藏"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.annotation_toggle_visible_set(crate::annotation::AnnotationSet::Body);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("annot-show-face")
                    .small()
                    .ghost()
                    .label(if state.show_face {
                        "面部：显示"
                    } else {
                        "面部：隐藏"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.annotation_toggle_visible_set(crate::annotation::AnnotationSet::Face);
                        cx.notify();
                    })),
            )
            .into_any_element(),
    );
    body.push(inspector_note(
        cx,
        "拖动微调：身体用屏幕平面拖动，滚轮沿视线调深度；面部沿视线吸附皮肤表面。Esc 取消当前拖动。",
        true,
    ));
    if let Some(point) = selected {
        let flags = match (
            point.set == crate::annotation::AnnotationSet::Face && point.derived,
            point.edited,
        ) {
            (true, true) => "C 档派生 · 已手动调整",
            (true, false) => "C 档派生（琥珀光环）",
            (false, true) => "已手动调整（白芯）",
            (false, false) => "自动标注",
        };
        body.push(inspector_note(
            cx,
            format!(
                "选中：{} · {} #{} · {}",
                point.name,
                point.set_label(),
                point.index,
                flags
            ),
            false,
        ));
        body.push(inspector_note(
            cx,
            format!(
                "侧别：{} · 坐标 ({:.3}, {:.3}, {:.3})",
                point.side.label(),
                point.position.x,
                point.position.y,
                point.position.z
            ),
            true,
        ));
        body.push(
            Button::new("annot-reset-selected")
                .small()
                .label("恢复自动值")
                .disabled(blocked)
                .on_click(cx.listener(|this, _, _, cx| this.annotation_reset_selected(cx)))
                .into_any_element(),
        );
    } else {
        body.push(inspector_note(cx, "点击视口中的标记以选中并微调", true));
    }
    body.push(
        Button::new("annot-reset-all")
            .small()
            .ghost()
            .label("全部恢复自动值")
            .disabled(blocked)
            .on_click(cx.listener(|this, _, _, cx| this.annotation_reset_all(cx)))
            .into_any_element(),
    );
    let dirty = body_changed + face_changed > 0;
    body.push(inspector_note(
        cx,
        if dirty {
            format!(
                "未保存更改：身体 {} 点 · 面部 {} 点",
                body_changed, face_changed
            )
        } else {
            "没有未保存的更改".to_string()
        },
        true,
    ));
    body.push(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("annot-save")
                    .primary()
                    .small()
                    .label(if busy {
                        "保存并重算中…"
                    } else {
                        "保存并重算"
                    })
                    .disabled(blocked || !dirty)
                    .on_click(cx.listener(|this, _, _, cx| this.annotation_save(cx))),
            )
            .child(
                Button::new("annot-discard")
                    .ghost()
                    .small()
                    .label("放弃更改")
                    .disabled(blocked)
                    .on_click(cx.listener(|this, _, _, cx| this.annotation_discard(cx))),
            )
            .into_any_element(),
    );
    if busy {
        body.push(inspector_note(
            cx,
            "正在保存并重算（身体骨架 + 面部骨架/权重/形态键），完成前不可拖动…",
            true,
        ));
    }
    if !this.annotation_note.is_empty() {
        body.push(inspector_note(cx, this.annotation_note.clone(), false));
    }
    // Legend sits below the actions so the selected-marker info and the
    // 保存/放弃 buttons stay visible without scrolling.
    let amber: Hsla = rgb(0xffbe37).into();
    let blue: Hsla = rgb(0x41cdff).into();
    let pink: Hsla = rgb(0xff699b).into();
    let lip: Hsla = rgb(0xff606c).into();
    let green: Hsla = rgb(0x7ee28c).into();
    let brow: Hsla = rgb(0xffd048).into();
    let teal: Hsla = rgb(0x74d0b0).into();
    body.push(inspector_note(cx, "图例", true));
    body.push(legend_row(cx, amber, "身体中轴 / C 档派生光环"));
    body.push(legend_row(cx, blue, "身体角色左 (+X) / 面部眼环"));
    body.push(legend_row(cx, pink, "身体角色右 (-X)"));
    body.push(legend_row(cx, green, "面部：鼻 / 耳前 / 颧颊 / 下颌"));
    body.push(legend_row(cx, brow, "面部：眉"));
    body.push(legend_row(cx, lip, "面部：唇"));
    body.push(legend_row(cx, teal, "面部：额头；白芯=已改，白环=选中"));
    body
}
