use super::*;

pub fn panel(s: &mut StudioPrototype, window: &mut Window, cx: &mut Cx) -> AnyElement {
    if s.model_open_rx.is_some() {
        return session::message("正在校验分区并重新计算绑定…");
    }
    if s.partition.as_ref().unwrap().prompt != 0 {
        return session::prompt(s, cx);
    }
    let drawer = drawer_rect(s);
    s.sync_partition_view(window);
    let edge = s.image_rect.map_or(256., |(_, _, width, height)| {
        (width - 252.).min(height - 44.).max(64.)
    });
    let w = s.partition.as_mut().unwrap();
    if let Some(count) = w.recognizing {
        // Do not mount any editing controls, keyboard handlers or viewport listeners while busy.
        let mut layer = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(palette::bg());
        if let Some(image) = &w.image {
            layer = layer.child(
                img(ImageSource::Render(image.clone()))
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .opacity(0.3),
            );
        }
        return layer
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(palette::border())
                    .bg(palette::panel())
                    .p_4()
                    .text_color(palette::fg())
                    .text_size(px(13.))
                    .child("正在自动识别身体分区…")
                    .child(
                        div()
                            .text_color(palette::muted())
                            .text_size(px(12.))
                            .child(format!("正在处理 {count} 个身体顶点，请稍候")),
                    ),
            )
            .into_any_element();
    }
    if let Some(ticket) = w.flash
        && !w.flash_scheduled
    {
        w.flash_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |s, cx| {
                if let Some(w) = s.partition.as_mut()
                    && w.flash == Some(ticket)
                {
                    w.flash = None;
                    w.controls.overlay_only = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    if w.gpu.is_some() {
        if w.pan_origin.is_none()
            && w.stroke.is_none()
            && w.controls.edit.is_none()
            && w.gesture.start.is_none()
        {
            let orbit = w.last.is_some() && !w.pending_click;
            let side = crate::ui::partition_gpu::resolution(edge, window.scale_factor(), orbit);
            w.resize_grid(side);
        }
        if w.motion.base && w.last.is_some() && w.controls.edit.is_some() {
            w.motion_frame();
            if w.controls.overlay_only {
                window.request_animation_frame();
            }
        } else if w.pan_origin.is_none() && (w.dirty || w.controls.overlay_only) {
            if w.dirty && !w.gesture.dragging && w.controls.edit.is_none() {
                w.controls.overlay_only = false;
            }
            w.dirty = false;
            match w.redraw() {
                Ok(img) => {
                    if w.controls.overlay_only {
                        window.request_animation_frame();
                    }
                    if let Some(old) = w.image.replace(img) {
                        let _ = window.drop_image(old);
                    }
                }
                Err(e) => w.e.note = e.to_string(),
            }
        }
    }
    let counts = w.counts();
    let side = |id: &'static str| {
        div()
            .id(id)
            .w(px(248.))
            .flex_shrink_0()
            .h_full()
            .bg(palette::panel())
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
    };
    let mut right = div()
        .id("partition-settings")
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(
            row()
                .child(session::action(cx, "自动识别", 1))
                .child(button(cx, "撤销", false, |w| w.undo(false)))
                .child(button(cx, "恢复", false, |w| w.undo(true))),
        )
        .child(w.angle_control(cx))
        .child(button(cx, "删除围栏", false, |w| w.ring_key("x")))
        .child(row().child(button(cx, "左右镜像", w.mirror, |w| w.mirror ^= true)))
        .child(
            row()
                .child("对称面")
                .child(button(cx, "X−", false, |w| {
                    w.mark();
                    w.e.record.symmetry -= w.span * 0.002;
                }))
                .child(button(cx, "X+", false, |w| {
                    w.mark();
                    w.e.record.symmetry += w.span * 0.002;
                }))
                .child(format!("{:.3}", w.e.record.symmetry)),
        );
    right = right
        .child("按住键 + 左拖 · G 移动 · S 新建或缩放 · R 倾斜 · X 移除")
        .child(button(
            cx,
            if w.brushing {
                "笔刷 · 已开启"
            } else {
                "笔刷"
            },
            w.brushing,
            |w| {
                w.finish(false);
                w.brushing ^= true;
            },
        ));
    if w.brushing {
        right = right
            .child(
                row()
                    .child(button(cx, "缩小", false, |w| {
                        w.brush = (w.brush - 4.).max(2.)
                    }))
                    .child(format!("{} px", w.brush))
                    .child(button(cx, "扩大", false, |w| {
                        w.brush = (w.brush + 4.).min(100.)
                    })),
            )
            .child({
                let name = |id: u8| BodyRegion::ROWS[id as usize - 1].1;
                let other = mirror_label(w.label);
                if w.mirror && other != w.label {
                    format!(
                        "左键涂抹 · {} / {}",
                        name(w.label.min(other)),
                        name(w.label.max(other))
                    )
                } else {
                    format!("左键涂抹 · {}", name(w.label))
                }
            });
    }
    right = right.child(format!(
        "身体区域    {} / 15",
        counts[1..].iter().filter(|&&n| n > 0).count()
    ));
    let mut regions = div()
        .id("partition-regions")
        .flex()
        .flex_col()
        .gap_2()
        .min_h(px(144.))
        .flex_1()
        .overflow_y_scroll()
        .track_scroll(&w.regions);
    for (j, (_, name)) in BodyRegion::ROWS.iter().enumerate() {
        let id = (j + 1) as u8;
        regions = regions.child(row().child(session::region_eye(w, id, cx)).child(button(
            cx,
            format!("{name}    {}", counts[j + 1]),
            paired(id, w.label, w.mirror),
            move |w| w.reveal(id),
        )));
    }
    right = right.child(regions);
    if w.gpu.is_some() {
        right = right.child(button(cx, "将点选对象指定为身体", false, |w| {
            if let Some(i) = w.active {
                w.mark();
                let node = w.e.parts[i].source_node;
                let next = !w.e.record.body[i];
                for (j, p) in w.e.parts.iter().enumerate() {
                    if p.source_node == node {
                        w.e.record.body[j] = next;
                    }
                }
                w.select_body();
            }
        }));
    }
    let right = side("partition-tools")
        .child(
            row()
                .child(div().flex_1().child("身体分区"))
                .child(session::action(cx, "关闭", 2)),
        )
        .child(right)
        .child(format!("未分区 {}", counts[0]))
        .child(w.e.note.clone())
        .child(session::action(cx, "确认并重新计算绑定", 3))
        .child(session::action(cx, "放弃修改", 2));
    if let Some(rect) = drawer {
        return div()
            .absolute()
            .right_0()
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .occlude()
            .overflow_hidden()
            .text_color(palette::fg())
            .text_size(px(12.))
            .child(right)
            .into_any_element();
    }
    if w.gpu.is_none() {
        return div().into_any_element();
    }
    let middle = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(viewport(w, edge, cx))
        .child(
            row()
                .child(button(cx, "−", false, |w| {
                    w.zoom_at(StudioPrototype::view_zoom(w.zoom, -50.), [0.; 2])
                }))
                .child(button(cx, "适配", false, |w| {
                    w.zoom = 1.;
                    w.pan = [0.; 2];
                }))
                .child(button(cx, "+", false, |w| {
                    w.zoom_at(StudioPrototype::view_zoom(w.zoom, 62.5), [0.; 2])
                }))
                .child(if w.brushing {
                    "左键涂抹 · Ctrl 旋转 · Shift 平移"
                } else {
                    "左键旋转 · Shift 平移 · 滚轮缩放"
                }),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(palette::bg())
        .text_color(palette::fg())
        .text_size(px(12.))
        .child(div().flex().flex_1().min_h_0().child(middle).child(right))
        .into_any_element()
}
