//! 中栏视口：离屏渲染图 + 三轴手柄叠加层 + 指针/环绕/变换事件。

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use super::{editor::StageEditor, gizmo, widgets::TEXT_ROW};

/// 视口三轴手柄的数据语义色（X 红 / Y 绿 / Z 蓝）：属于 3D 视口叠加数据，
/// 按 UI 样式规范第 3 节例外保留 rgb()，与主题无关。
const AXIS_COLORS: [u32; 3] = [0xE05A5AFF, 0x5FBF6BFF, 0x5A8FE0FF];

/// 裁剪内缩量：最大线宽 4 像素的一半，保证描边不越过视口边界。
const STROKE_INSET: f32 = 2.0;

pub fn viewport_panel(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let background = cx.theme().colors.background;
    let container = div()
        .id("viewport")
        .relative()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(background)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                let scale = window.scale_factor();
                this.pointer_down(
                    event.position.x.as_f32(),
                    event.position.y.as_f32(),
                    scale,
                    cx,
                );
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.pointer_right_down(cx);
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
            if this.ui_drag.is_none() && this.pointer_down.is_none() {
                return;
            }
            let scale = window.scale_factor();
            this.pointer_move(
                event.position.x.as_f32(),
                event.position.y.as_f32(),
                scale,
                cx,
            );
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, event: &MouseUpEvent, window, cx| {
                let scale = window.scale_factor();
                this.pointer_up(
                    event.position.x.as_f32(),
                    event.position.y.as_f32(),
                    scale,
                    cx,
                );
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, event: &MouseUpEvent, window, cx| {
                let scale = window.scale_factor();
                this.pointer_up(
                    event.position.x.as_f32(),
                    event.position.y.as_f32(),
                    scale,
                    cx,
                );
            }),
        );
    let content = match &editor.frame {
        Some(image) => img(ImageSource::Render(image.clone()))
            .size_full()
            .object_fit(ObjectFit::Fill)
            .into_any_element(),
        None => viewport_placeholder(cx).into_any_element(),
    };
    container
        .child(content)
        .child(gizmo_overlay(editor))
        .into_any_element()
}

fn viewport_placeholder(cx: &Context<StageEditor>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    div()
        .flex()
        .size_full()
        .items_center()
        .justify_center()
        .text_size(px(TEXT_ROW))
        .text_color(muted)
        .child("离屏渲染不可用：请查看状态栏错误")
        .into_any_element()
}

fn gizmo_overlay(editor: &StageEditor) -> AnyElement {
    let cell = std::rc::Rc::clone(&editor.viewport_rect);
    let selected = editor
        .selected_world()
        .map(|(_, world, rotation)| (world, rotation));
    let kind = editor.tool;
    let space = editor.space;
    let camera = *editor.session.camera();
    let rect = editor.session.render_rect();
    let render_rect_px = (
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    );
    let render_rect_logical = editor.render_rect_logical();
    let scale = editor.scale;
    let dragged_axis = editor.ui_drag.map(|drag| drag.axis);
    canvas(
        move |bounds, _, _| {
            *cell.borrow_mut() = Some(super::editor::Rect::from_bounds(bounds));
            let Some((world, rotation)) = selected else {
                return Vec::new();
            };
            if render_rect_px.2 <= 0.0 || render_rect_px.3 <= 0.0 {
                return Vec::new();
            }
            let handle_len = gizmo::handle_world_len(&camera, world);
            let handles = gizmo::axis_handles_in_rect(
                &camera,
                world,
                rotation,
                kind,
                space,
                render_rect_px,
                scale,
                handle_len,
            );
            // 叠加层只画输出画幅内框里的部分：手柄端点落在框外时按内框裁剪，
            // 黑边与相邻面板都不画；内缩半个最大线宽，避免描边越界。
            handles
                .iter()
                .filter(|handle| handle.visible)
                .filter_map(|handle| {
                    let (start, end) = gizmo::clip_segment_to_rect(
                        handle.origin,
                        handle.end,
                        render_rect_logical,
                        STROKE_INSET,
                    )?;
                    Some((
                        handle.index,
                        bounds.origin + point(px(start.x), px(start.y)),
                        bounds.origin + point(px(end.x), px(end.y)),
                    ))
                })
                .collect::<Vec<_>>()
        },
        move |_bounds, segments, window, _| {
            for (axis, start, end) in segments {
                let width = if dragged_axis == Some(axis) { 4.0 } else { 2.0 };
                let mut path = PathBuilder::stroke(px(width));
                path.move_to(start);
                path.line_to(end);
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgba(AXIS_COLORS[axis]));
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}
