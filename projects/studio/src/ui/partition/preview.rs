use super::*;

pub(super) fn viewport(w: &Workspace, edge: f32, cx: &Cx) -> AnyElement {
    let rect = Rc::new(Cell::new(Bounds::default()));
    let layout = rect.clone();
    let down = rect.clone();
    let scroll = rect.clone();
    let release = rect.clone();
    let outside = rect.clone();
    let owner = cx.weak_entity();
    let mut view = div().relative().size(px(edge)).overflow_hidden();
    if let Some(image) = &w.image {
        // Translate the composited model and fences until release, then refresh depth once.
        let origin = w.pan_origin.unwrap_or(w.pan);
        view = view.child(
            img(ImageSource::Render(image.clone()))
                .absolute()
                .left(px((w.pan[0] - origin[0]) * edge * 0.5))
                .top(px((origin[1] - w.pan[1]) * edge * 0.5))
                .size_full()
                .object_fit(ObjectFit::Fill),
        );
    }
    if w.controls.display.is_some() || w.controls.overlay_only {
        view = view.child(w.motion_layer(edge));
    }
    if w.brushing && w.gesture.hover && w.controls.edit.is_none() && !w.gesture.dragging {
        let [x, y] = w.controls.cursor;
        let radius = w.brush * edge / SIZE as f32;
        view = view.cursor_crosshair().child(
            div()
                .absolute()
                .left(px((x + 1.) * edge * 0.5 - radius))
                .top(px((1. - y) * edge * 0.5 - radius))
                .size(px(2. * radius))
                .rounded_full()
                .border_2()
                .border_color(palette::fg()),
        );
    }
    view.id("partition-viewport")
        .on_hover(cx.listener(|s, inside: &bool, _, cx| {
            if !*inside && let Some(w) = s.partition.as_mut() {
                w.leave_hover();
                cx.notify();
            }
        }))
        .child(
            canvas(
                move |b, _, _| layout.set(b),
                move |b, _, window, _| drag_ui::listen(owner, b, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, ev: &MouseDownEvent, window, cx| {
                let focused = s.focus.is_focused(window);
                s.focus.focus(window, cx);
                if let Some(w) = s.partition.as_mut() {
                    w.down(
                        coordinates(down.get(), ev.position),
                        ev.modifiers.control,
                        ev.modifiers.shift,
                    );
                    w.trace_input(&format!(
                        "left-down focus_before={focused} shift={} ctrl={}",
                        ev.modifiers.shift, ev.modifiers.control
                    ));
                    cx.notify();
                }
            }),
        )
        .on_scroll(cx.listener(move |s, ev: &ScrollEvent, _, cx| {
            if let Some(w) = s.partition.as_mut() {
                if w.stroke.is_some() {
                    w.finish(false);
                }
                let delta = StudioPrototype::wheel_delta(ev);
                if w.controls.edit.is_some() {
                    w.wheel_angle(delta)
                } else {
                    let next = StudioPrototype::view_zoom(w.zoom, delta);
                    w.zoom_at(next, coordinates(scroll.get(), ev.position));
                }
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_mouse_move(cx.listener(move |s, ev: &MouseMoveEvent, _, cx| {
            let Some(w) = s.partition.as_mut() else {
                return;
            };
            if w.pan_origin.is_some() || w.gesture.start.is_some() || w.controls.edit.is_some() {
                return;
            }
            w.controls.cursor = coordinates(rect.get(), ev.position);
            if w.brushing {
                w.gesture.hover = true;
                cx.notify();
            }
            let Some(old) = w.last else {
                if ev.pressed_button == Some(MouseButton::Left) {
                    w.trace_input("move-left");
                }
                return;
            };
            if ev.pressed_button != Some(MouseButton::Left) {
                w.trace_input("end:move-without-left");
                w.finish(false);
                return;
            }
            let xy = w.controls.cursor;
            let dx = xy[0] - old[0];
            let dy = xy[1] - old[1];
            let px_dx = dx * f32::from(rect.get().size.width) * 0.5;
            let px_dy = -dy * f32::from(rect.get().size.height) * 0.5;
            if w.pending_click && px_dx.hypot(px_dy) < 3. {
                w.trace_input("move-left");
                return;
            }
            w.pending_click = false;
            w.last = Some(xy);
            if w.stroke.is_some() {
                let steps = (dx.hypot(dy) * SIZE as f32 / w.brush).ceil().clamp(1., 32.) as usize;
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    w.paint([old[0] + t * dx, old[1] + t * dy]);
                }
            } else {
                // The preview rotates the mesh, whereas the main viewport orbits the camera.
                let (yaw, pitch) = StudioPrototype::orbit_angles(-w.yaw, w.pitch, px_dx, px_dy);
                w.yaw = -yaw;
                w.pitch = pitch;
            }
            if w.stroke.is_none() {
                w.dirty = true;
            }
            cx.notify();
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |s, ev: &MouseUpEvent, _, cx| {
                if let Some(w) = s.partition.as_mut() {
                    let b = release.get();
                    w.release_drag(coordinates(b, ev.position), f32::from(b.size.width), true);
                    cx.notify();
                }
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |s, ev: &MouseUpEvent, _, cx| {
                if let Some(w) = s.partition.as_mut()
                    && w.last.is_some()
                {
                    let b = outside.get();
                    w.release_drag(coordinates(b, ev.position), f32::from(b.size.width), false);
                    cx.notify();
                }
            }),
        )
        .on_mouse_down_out(cx.listener(|s, ev: &MouseDownEvent, _, cx| {
            if ev.button != MouseButton::Right {
                return;
            }
            if let Some(w) = s.partition.as_mut()
                && w.last.is_some()
            {
                w.trace_input("end:right-click-outside");
                w.finish(true);
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|s, _, _, cx| {
                if let Some(w) = s.partition.as_mut() {
                    w.trace_input("end:right-click");
                    w.finish(true);
                    cx.notify();
                }
            }),
        )
        .into_any_element()
}
