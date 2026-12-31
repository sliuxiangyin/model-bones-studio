use super::*;
use gpui_kit::prelude::FluentBuilder;

impl StudioPrototype {
    pub(super) fn sync_fk_blend_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(amount) = self.selected_fk_influence() else {
            return;
        };
        let slider = self.fk_blend_slider.get_or_insert_with(|| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(1.)
                    .step(0.001)
                    .default_value(amount)
            });
            cx.subscribe(&slider, |this, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(SliderValue::Single(value)) = event else {
                    return;
                };
                if this
                    .selected_fk_influence()
                    .is_some_and(|current| current != *value)
                {
                    this.set_selected_fk_influence(value.clamp(0., 1.));
                    cx.notify();
                }
            })
            .detach();
            slider
        });
        if slider.read(cx).value() != SliderValue::Single(amount) {
            slider.update(cx, |s, cx| s.set_value(amount, window, cx));
        }
    }

    fn fk_degrees(&self) -> Option<[f32; 3]> {
        let id = self.pose_selected?;
        let pose = self.pose.lock().ok()?;
        if !pose.arp_fk_active(id) {
            return None;
        }
        Some(
            pose.arp_fk_angles(id)?[self.fk_segment]
                .to_array()
                .map(f32::to_degrees),
        )
    }

    pub(super) fn sync_fk_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_fk_length_slider(window, cx);
        self.sync_fk_toe_sliders(window, cx);
        let Some(angles) = self.fk_degrees() else {
            return;
        };
        let sliders = self.fk_sliders.get_or_insert_with(|| {
            std::array::from_fn(|i| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(-180.)
                        .max(180.)
                        .step(0.1)
                        .default_value(angles[i])
                });
                cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                    let SliderEvent::Change(SliderValue::Single(value)) = event else {
                        return;
                    };
                    let Some(mut values) = this.fk_degrees() else {
                        return;
                    };
                    values[i] = value.clamp(-180., 180.);
                    this.set_selected_fk_angles(values);
                    cx.notify();
                })
                .detach();
                slider
            })
        });
        for (slider, angle) in sliders.iter().zip(angles) {
            if slider.read(cx).value() != SliderValue::Single(angle) {
                slider.update(cx, |s, cx| s.set_value(angle, window, cx));
            }
        }
    }

    fn fk_length_slot(&self) -> Option<usize> {
        Some(usize::from(self.pose_selected?.starts_with("foot_")))
    }

    fn sync_fk_length_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((length, slot)) = self.selected_fk_length().zip(self.fk_length_slot()) else {
            return;
        };
        let min = [0.5, 0.1][slot];
        let slider = self.fk_length_sliders[slot].get_or_insert_with(|| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(4.)
                    .step(0.001)
                    .default_value(length)
            });
            cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(SliderValue::Single(value)) = event else {
                    return;
                };
                if this.fk_length_slot() == Some(slot)
                    && this
                        .selected_fk_length()
                        .is_some_and(|length| length != *value)
                {
                    this.set_selected_fk_length(value.clamp(min, 4.));
                    cx.notify();
                }
            })
            .detach();
            slider
        });
        if slider.read(cx).value() != SliderValue::Single(length) {
            slider.update(cx, |state, cx| state.set_value(length, window, cx));
        }
    }

    fn sync_fk_toe_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(angles) = self.selected_fk_toes() else {
            return;
        };
        let sliders = self.fk_toe_sliders.get_or_insert_with(|| {
            std::array::from_fn(|i| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(-180.)
                        .max(180.)
                        .step(0.1)
                        .default_value(angles[i])
                });
                cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                    let SliderEvent::Change(SliderValue::Single(value)) = event else {
                        return;
                    };
                    let Some(mut angles) = this.selected_fk_toes() else {
                        return;
                    };
                    angles[i] = value.clamp(-180., 180.);
                    this.set_selected_fk_toes(angles);
                    cx.notify();
                })
                .detach();
                slider
            })
        });
        for (slider, angle) in sliders.iter().zip(angles) {
            if slider.read(cx).value() != SliderValue::Single(angle) {
                slider.update(cx, |state, cx| state.set_value(angle, window, cx));
            }
        }
    }
}

pub(super) fn controls(
    this: &StudioPrototype,
    cx: &mut Context<StudioPrototype>,
) -> Option<AnyElement> {
    let amount = this.selected_fk_influence()?;
    let active = amount == 1.0;
    let button = |label: &'static str, selected: bool| {
        div()
            .flex_1()
            .flex()
            .justify_center()
            .rounded(px(4.))
            .py(px(4.))
            .bg(if selected {
                palette::accent().alpha(0.22)
            } else {
                palette::control()
            })
            .cursor_pointer()
            .child(label)
    };
    let mut panel = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(11.))
        .child(
            div()
                .flex()
                .gap(px(4.))
                .children([(false, "IK"), (true, "FK")].map(|(fk, label)| {
                    button(label, amount == if fk { 1.0 } else { 0.0 }).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.switch_selected_fk(fk);
                            cx.notify();
                        }),
                    )
                }))
                .when(matches!(amount, 0.0 | 1.0), |row| {
                    row.child(
                        button(
                            if active {
                                "匹配到 IK"
                            } else {
                                "匹配到 FK"
                            },
                            false,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                this.match_selected_limb(!active);
                                cx.notify();
                            }),
                        ),
                    )
                }),
        );
    if let Some(slider) = this.fk_blend_slider.as_ref() {
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .child(div().w(px(90.)).child(format!("FK {:.1}%", amount * 100.0)))
                .child(div().flex_1().child(Slider::new(slider))),
        );
    }
    panel = panel.children(extra_controls(this, cx));
    if let Some((angles, sliders)) = this.fk_degrees().zip(this.fk_sliders.as_ref()) {
        let segments = if this.pose_selected?.starts_with("hand_") {
            ["上臂", "前臂", "手腕"]
        } else {
            ["大腿", "小腿", "脚踝"]
        };
        panel = panel
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .children(segments.into_iter().enumerate().map(|(i, label)| {
                        button(label, i == this.fk_segment).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                this.fk_segment = i;
                                cx.notify();
                            }),
                        )
                    })),
            )
            .children(["X", "Y", "Z"].into_iter().enumerate().map(|(i, axis)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(24.))
                    .child(div().w(px(90.)).child(format!("{axis} {:.1}°", angles[i])))
                    .child(div().flex_1().child(Slider::new(&sliders[i])))
            }))
            .child(
                div()
                    .cursor_pointer()
                    .py(px(4.))
                    .child("关节归零")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.set_selected_fk_angles([0.; 3]);
                            cx.notify();
                        }),
                    ),
            );
    }
    Some(panel.into_any_element())
}

fn extra_controls(this: &StudioPrototype, cx: &mut Context<StudioPrototype>) -> Option<Div> {
    let length = this.selected_fk_length()?;
    let slider = this.fk_length_sliders[this.fk_length_slot()?].as_ref()?;
    let row = |label: String, slider: &Entity<SliderState>| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .child(div().w(px(106.)).child(label))
            .child(div().flex_1().child(Slider::new(slider)))
    };
    let mut controls = div()
        .flex()
        .flex_col()
        .child(row(format!("FK 长度 {length:.3}"), slider));
    if let Some((angles, sliders)) = this.selected_fk_toes().zip(this.fk_toe_sliders.as_ref()) {
        controls = controls
            .children(
                ["X", "Y", "Z"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, axis)| row(format!("FK 脚趾 {axis} {:.1}°", angles[i]), &sliders[i])),
            )
            .child(
                div()
                    .cursor_pointer()
                    .py(px(4.))
                    .child("FK 脚趾归零")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.set_selected_fk_toes([0.; 3]);
                            cx.notify();
                        }),
                    ),
            );
    }
    Some(controls)
}
