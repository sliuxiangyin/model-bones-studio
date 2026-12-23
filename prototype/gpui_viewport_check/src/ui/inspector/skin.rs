//! Diagnostics for the actual bind used by the viewport. No mutation of mesh weights.
use super::*;
use crate::ui::widgets::panel_heading;
use crate::{app::AppMode, render::service::SkinView};
use gpui_kit::component::Disableable;

type Cx<'a> = Context<'a, StudioPrototype>;

pub(super) fn panel(app: &StudioPrototype, cx: &Cx) -> AnyElement {
    if app.app_mode == AppMode::Annotate || app.sculpt_camera.is_some() {
        return inspector_note(cx, "蒙皮检查在编辑或姿态模式下可用。", true);
    }
    let active = app.shared_rig.skin_view();
    let triangles = app
        .shared_rig
        .get()
        .is_none_or(|rig| rig.triangle_view_available);
    let mut out = div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_shrink_0()
        .child(panel_heading("蒙皮检查"));
    let mut modes = div().flex().gap_1().items_center();
    for (mode, label, tip) in [
        (SkinView::Selection, "叠加", "保留材质，叠加选骨蓝色权重"),
        (SkinView::Weight, "权重", "显示选中骨骼的 0–1 权重"),
        (SkinView::Dominant, "主导", "按顶点最大权重骨骼分色"),
        (
            SkinView::Stretch,
            "拉伸",
            "对比当前姿态与绑定姿态的三角面边长",
        ),
        (SkinView::Off, "关闭", "仅显示常规材质或着色"),
    ] {
        modes = modes.child(
            Button::new(format!("skin-view-{}", mode as u32))
                .xsmall()
                .flex_1()
                .min_w_0()
                .h(px(25.))
                .px_0()
                .rounded_md()
                .text_size(px(palette::text::DETAIL))
                .label(label)
                .tooltip(tip)
                .disabled(!triangles && matches!(mode, SkinView::Dominant | SkinView::Stretch))
                .bg(if mode == active {
                    palette::toggle_on()
                } else {
                    palette::control()
                })
                .border_1()
                .border_color(if mode == active {
                    palette::toggle_on_border()
                } else {
                    palette::border()
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shared_rig.set_skin_view(mode);
                    cx.notify();
                })),
        );
    }
    out = out.child(modes);
    if !triangles {
        out = out.child(inspector_note(
            cx,
            "模型超过显卡单缓冲限制，主导与拉伸不可用。",
            true,
        ));
    }
    let hint = match active {
        SkinView::Weight => "蓝 0  ·  青 0.25  ·  绿 0.5  ·  黄 0.75  ·  红 1",
        SkinView::Dominant => "颜色区分主导骨。点选查询可查看对应骨名。",
        SkinView::Stretch => "每面取最长拉伸倍率，超过 1.5 倍标红。",
        SkinView::Selection if app.app_mode == AppMode::Pose => {
            "姿态模式请切到权重、主导或拉伸查看。"
        }
        SkinView::Selection => "选中变形骨，蓝色深浅表示影响强度。",
        SkinView::Off => "已关闭蒙皮着色。",
    };
    out = out.child(inspector_note(cx, hint, true));
    if let Some(rig) = app.shared_rig.get()
        && let Some(i) = app.selected()
        && let (Some(bone), Some(s)) = (rig.skeleton.bones.get(i), rig.bone_stats.get(i))
    {
        let text = if !bone.deform && s.affected == 0 {
            format!("{} · 控制骨，无蒙皮权重", bone.name)
        } else if s.affected == 0 {
            format!("{} · 无有效影响顶点", bone.name)
        } else {
            format!(
                "{} · 影响 {} 点 · 主导 {} 点 · 峰值 {:.1}% · 均值 {:.1}%",
                bone.name,
                s.affected,
                s.dominant,
                s.peak * 100.,
                100. * s.sum / s.affected as f64
            )
        };
        out = out.child(inspector_note(cx, text, false));
    } else if active == SkinView::Weight {
        out = out.child(inspector_note(cx, "请从下方列表选择变形骨。", false));
    }
    out = out.child(inspector_note(
        cx,
        if app.weight_brush.open {
            "Ctrl + 左键涂抹或擦除。收起权重面板后可查询顶点。"
        } else {
            "Ctrl + 单击主体查询顶点。点击骨名查看权重热图。"
        },
        true,
    ));
    if let Some(seq) = app.vertex_query {
        if let Some(hit) = app.shared_rig.vertex_sample(seq) {
            let ratio = hit
                .stretch
                .map(|v| format!("{v:.2}×"))
                .unwrap_or_else(|| "退化面".into());
            out = out.child(inspector_note(
                cx,
                format!(
                    "采样 · 顶点 #{} · 面 #{} · {}",
                    hit.vertex, hit.triangle, ratio
                ),
                false,
            ));
            for (name, value) in hit.influences {
                let index = app
                    .shared_rig
                    .get()
                    .and_then(|rig| rig.bind.bone_index(&name));
                let row = div()
                    .id(SharedString::from(format!("sample-{name}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .rounded_md()
                    .hover(|s| s.bg(palette::hover()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(palette::text::DETAIL))
                            .text_color(palette::fg())
                            .child(name),
                    )
                    .child(
                        div()
                            .w(px(54.))
                            .h(px(4.))
                            .rounded_full()
                            .bg(palette::control())
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(palette::accent())
                                    .w(relative(value.clamp(0., 1.))),
                            ),
                    )
                    .child(
                        div()
                            .w(px(67.))
                            .text_right()
                            .font_family(mono(cx.theme()))
                            .text_size(px(palette::text::COUNT))
                            .child(format!("{:.3}%", value * 100.)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_selected(index);
                        this.shared_rig.set_skin_view(SkinView::Weight);
                        cx.notify();
                    }));
                out = out.child(row);
            }
        } else {
            out = out.child(inspector_note(
                cx,
                "未命中可见主体，请避开遮挡物重新采样。",
                true,
            ));
        }
    }
    out.into_any_element()
}
