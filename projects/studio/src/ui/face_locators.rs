//! Internal markers share selection and flash with surface points.
use super::*;
use crate::render::AnnotationOverlayState;

pub(crate) fn jaw_mode(
    enabled: bool,
    state: &AnnotationOverlayState,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let mut row = div().flex().gap_1();
    for (value, label) in [(false, "FaceIt 原版"), (true, "张嘴增强")] {
        row = row.child(
            option(format!("jaw-mode-{value}"), label, enabled == value, cx).on_click(cx.listener(
                move |app, _, _, cx| {
                    let mut opts = app.face_options();
                    opts.jaw_enhanced = value;
                    app.set_face_options(opts, cx);
                },
            )),
        );
    }
    let mut panel = div().flex().flex_col().gap_1().child(row);
    if enabled {
        let tip = match state.locators.iter().find(|p| p.index == 112) {
            Some(p) if p.name == "neck_anchor_chin" => "#0 → #112 · G + 左键调整颈前点",
            Some(_) => "#1 → #112 · G + 左键调整颈前点",
            None => "未定位颈前点，跳过颏下控制线",
        };
        panel = panel.child(
            div()
                .text_size(px(palette::text::DETAIL))
                .text_color(palette::muted())
                .child(tip),
        );
    }
    panel.into_any_element()
}

pub(crate) fn rows(
    state: &AnnotationOverlayState,
    cx: &Context<StudioPrototype>,
) -> Vec<AnyElement> {
    state
        .locators
        .iter()
        .map(|p| {
            let id = p.index;
            let key = p.key.clone();
            let name = match id {
                112 => "#112 颈前固定点",
                102 => "#102 下颌转轴",
                101 => "#101 左眼旋转中心",
                111 => "#111 右眼旋转中心",
                106 => "#106 上牙定位点",
                107 => "#107 下牙定位点",
                _ => unreachable!(),
            };
            let select = option(
                format!("locator-{id}"),
                name,
                state.selected.as_ref() == Some(&key),
                cx,
            )
            .on_click(cx.listener(move |app, _, _, cx| app.select_issue(&key, cx)));
            let mut row = div().flex().items_center().justify_between().child(select);
            if p.edited {
                let reset = if matches!(id, 101 | 111) {
                    "双眼恢复自动"
                } else {
                    "恢复自动"
                };
                row = row.child(
                    option(format!("locator-reset-{id}"), reset, false, cx).on_click(cx.listener(
                        move |app, _, _, cx| {
                            let mut o = app.face_options();
                            match id {
                                112 => o.neck_anchor = None,
                                102 => o.jaw_pivot = None,
                                106 => o.upper_locator = None,
                                107 => o.lower_locator = None,
                                101 | 111 => o.manual_eyes = None,
                                _ => return,
                            }
                            app.set_face_options(o, cx);
                        },
                    )),
                );
            } else {
                row = row.child(
                    div()
                        .text_size(px(palette::text::DETAIL))
                        .text_color(palette::muted())
                        .child("自动"),
                );
            }
            row.into_any_element()
        })
        .collect()
}
