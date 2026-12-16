use std::sync::Arc;

use gpui_kit::{MouseDownEvent, *};

use crate::{
    app::StudioPrototype,
    config::{BoneName, LEFT_PANEL_WIDTH, STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT,
        VIEWPORT_TOOLBAR_HEIGHT},
    pose::probes,
    ui::widgets::{face_pose_button, probe_button},
};

pub(crate) fn top_bar() -> AnyElement {
    div()
        .flex()
        .items_center()
        .h(px(TOP_BAR_HEIGHT))
        .px_4()
        .gap_4()
        .bg(rgb(0x292c34))
        .child("Model Bones Studio")
        .child("File    Edit    View    Rig    Help")
        .child("GPUI Kit + WGPU GLB viewport").into_any_element()
}

pub(crate) fn scene_panel(cx: &mut Context<StudioPrototype>) -> AnyElement {
    div()
        .w(px(LEFT_PANEL_WIDTH))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(rgb(0x252830))
        .child("SCENE")
        .child("▾ Character")
        .child("   Body mesh")
        .child("   Clothes")
        .child("   Hair")
        .child("   Facial parts")
        .child("POSE PROBES · P1-4")
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(
                    probes()
                        .iter()
                        .map(|probe| {
                            probe_button(
                                probe.label,
                                probe.bone,
                                probe.axis,
                                probe.degrees,
                                cx,
                            )
                        })
                        .collect::<Vec<_>>(),
                )
        )
        .child("FACE POSES · P2-3")
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(
                    [
                        // 上睑骨是铰链骨：绕骨长方向（局部 Y）转，轴与角度取自
                        // --face-pose 的实测（左右骨互为镜像，符号相反）。
                        ("左眨眼", BoneName::LidUpperL.as_str(), 1usize, 52.0f32),
                        ("右眨眼", BoneName::LidUpperR.as_str(), 1usize, -52.0f32),
                        ("张嘴", BoneName::Jaw.as_str(), 0usize, -20.0f32),
                        ("皱眉", BoneName::BrowL.as_str(), 0usize, -25.0f32),
                        ("扬眉", BoneName::BrowL.as_str(), 0usize, 25.0f32),
                    ]
                    .into_iter()
                    .map(|(label, bone, axis, degrees)| {
                        face_pose_button(label, bone, axis, degrees, cx)
                    })
                    .collect::<Vec<_>>(),
                )
        )
        .child(
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(0x51392e))
                .cursor_pointer()
                .child("复位姿态")
                .on_mouse_down(MouseButton::Left, cx.listener(
                    move |this, _: &MouseDownEvent, _, cx| {
                        if let Ok(mut pose) = this.pose.lock() {
                            pose.reset_all();
                        }
                        cx.notify();
                    },
                )),
        )
        .into_any_element()
}

pub(crate) fn viewport_panel(image: Option<Arc<RenderImage>>, fixed_views: bool, native_active: bool, cx: &mut Context<StudioPrototype>) -> AnyElement {
    div()
            .id("viewport")
        .flex()
        .flex_1()
        .min_w_0()
        .flex_col()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.viewport_mouse_down(event, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.viewport_mouse_move(event, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, cx| {
                this.viewport_mouse_up(event, cx);
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.viewport_scroll(event, cx);
            }))
            .bg(rgb(0x17191e))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .h(px(VIEWPORT_TOOLBAR_HEIGHT))
                .px_2()
                .bg(rgb(0x22252c))
                .child(if fixed_views {
                    "固定视角：8/2/4/6/7/9 切视角 · 点击选中骨骼+组件(描边/名称) · Alt+拖动旋转(X/Shift=Y/Ctrl=Z) · Shift+左键平移 · R 复位"
                } else {
                    "自由视角：左键拖动旋转 · 点击选中骨骼+组件(描边/名称) · Alt+左键旋转(X/Shift=Y/Ctrl=Z) · R 复位 · 滚轮缩放"
                })
                .child(if native_active {
                    "GLB mesh → WGPU → GPU overlay + FXAA → swapchain"
                } else {
                    "GLB mesh → WGPU → GPU overlay + FXAA → readback → GPUI"
                }),
        )
        .child(
            div()
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .child(if let Some(image) = image {
                    img(ImageSource::Render(image))
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size_full()
                        .child(if native_active {
                            "Initializing WGPU child viewport…"
                        } else {
                            "Initializing GPU viewport…"
                        })
                        .into_any_element()
                })
                // View controls (compass + view buttons) live in the right
                // inspector card; the viewport stays free of GPUI overlays so
                // stage C can put a wgpu surface child window here. A clicked
                // component is revealed in the scene collection instead of a
                // cursor-following name chip.
        ).into_any_element()
}

pub(crate) fn status_bar(render_status: String, status: String) -> AnyElement {
        div()
            .flex()
            .items_center()
            .h(px(STATUS_BAR_HEIGHT))
            .px_3()
            .bg(rgb(0x292c34))
            .child(render_status)
            .child(format!("   |   {status}")).into_any_element()
}
