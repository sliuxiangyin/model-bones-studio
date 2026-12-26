//! Shared controls for the face-preview tabs: drag axis bar plus the existing
//! keyframe/playback strip that stays in the shape tab until the unified body
//! animation timeline lands.
use super::*;
use crate::app::annotations::DragKind;
use gpui_kit::prelude::FluentBuilder;

pub(super) fn axis_bar(
    v: f32,
    kind: DragKind,
    y: Option<f32>,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    use crate::ui::hand_editor::normalized;
    use gpui_kit::{Bounds, MouseButton, MouseDownEvent, MouseMoveEvent, canvas, px, relative, rgb};
    let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
    let layout = bounds.clone();
    let down = bounds.clone();
    div()
        .relative()
        .h(px(if y.is_some() { 78. } else { 14. }))
        .w_full()
        .rounded_md()
        .bg(rgb(0x485565))
        .child(if let Some(y) = y {
            div()
                .absolute()
                .left(relative(v))
                .top(relative(y))
                .ml(px(-4.))
                .mt(px(-4.))
                .size(px(8.))
                .rounded_full()
                .bg(rgb(0xffce57))
        } else {
            div()
                .h_full()
                .w(relative(v))
                .rounded_md()
                .bg(rgb(0x239b89))
        })
        .child(
            canvas(move |b, _, _| layout.set(b), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s.drag_face_axis(normalized(down.get(), e.position), kind);
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
            if e.pressed_button == Some(MouseButton::Left) {
                cx.stop_propagation();
                s.drag_face_axis(normalized(bounds.get(), e.position), kind);
                cx.notify();
            }
        }))
        .into_any_element()
}

pub(super) fn timeline(
    player: Option<&crate::app::annotations::FacePlayer>,
    frame: u32,
    blocked: bool,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let info = player.map(|p| p.display(frame));
    let mut panel = div().flex().flex_col().gap_1().text_sm().child(
        Button::new("play-face-track")
            .xsmall()
            .disabled(blocked)
            .label(if info.is_some_and(|i| i.0) {
                "暂停"
            } else {
                "播放已保存动作 · 30 fps"
            })
            .tooltip("从当前帧播放，末帧重新开始。未保存的组合将被替换")
            .on_click(cx.listener(|s, _, _, cx| {
                s.toggle_face_clip();
                cx.notify();
            })),
    );
    if let Some((_, progress, first, last)) = info {
        panel = panel
            .child(format!("第 {frame} 帧 · 范围 {first}–{last}"))
            .child(axis_bar(progress, DragKind::Timeline, None, cx));
    }
    panel.into_any_element()
}

pub(super) fn key_editor(
    frame: u32,
    mirror: bool,
    blocked: bool,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    use crate::app::annotations::ClipAction::*;
    let b = |id: &'static str, label: &'static str, a| {
        Button::new(id)
            .label(label)
            .xsmall()
            .disabled(blocked)
            .on_click(cx.listener(move |s, _, _, cx| {
                s.edit_control_key(a);
                cx.notify();
            }))
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .when(mirror, |p| {
            p.child(b("mirror-now", "左右镜像当前组合", Mirror)).child(
                div()
                    .flex()
                    .justify_between()
                    .child(b("mirror-clip", "另存已保存轨道镜像", MirrorTrack))
                    .child(b("mirror-read", "读取镜像帧", ReadMirror)),
            )
        })
        .child(
            div()
                .flex()
                .justify_between()
                .child(b("key-minus", "上一帧", Previous))
                .child(format!("第 {frame} 帧"))
                .child(b("key-plus", "下一帧", Next)),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child(b("jump-back", "上一关键帧", Jump(false)))
                .child(b("jump-ahead", "下一关键帧", Jump(true))),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child(b("shift-back", "前移一帧", Shift(-1)))
                .child(b("duplicate-key", "复制到下帧", Duplicate))
                .child(b("shift-ahead", "后移一帧", Shift(1))),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child(b("bind-key", "用此帧创建滑块", Bind))
                .child(b("detach-key", "解除滑块", Unbind)),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child(b("key-save", "保存并烘焙", Save))
                .child(b("key-load", "读取", Load))
                .child(b("key-inverse", "反烘焙", Inverse))
                .child(b("key-erase", "删帧", Erase)),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child(b("track-bake", "整段烘焙", BakeTrack))
                .child(b("track-inverse", "整段反烘焙", ReverseTrack))
                .child(b("track-read", "读取反解", ReadReverse)),
        )
        .into_any_element()
}
