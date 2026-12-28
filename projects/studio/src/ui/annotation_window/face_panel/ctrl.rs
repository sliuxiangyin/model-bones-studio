//! 控制器 tab: live Control Rig value axes (dynamic sliders, eye gaze /
//! tracking / target, auto close) and per-project controller definitions.
use crate::app::annotations::RigEdit;
fn action(
    cx: &Cx,
    id: impl Into<SharedString>,
    label: &'static str,
    edit: RigEdit,
    blocked: bool,
) -> AnyElement {
    btn(id, label)
        .disabled(blocked)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.edit_rig(edit.clone());
            cx.notify();
        }))
        .into_any_element()
}
use super::*;
use crate::app::{
    StudioPrototype,
    annotations::{CtrlGroup, DragKind, preview_channel_names},
};
use model_core::face::{control_rig::ControlRig, expression_set::ExpressionSet};

use super::super::face_preview::axis_bar;

/// Same four full-range sliders as `control_layout::FULL_RANGE`.
const DYNAMIC: [(&'static str, &'static str); 4] = [
    ("mouthPucker", "mouthPucker · 嘟嘴"),
    ("mouthFunnel", "mouthFunnel · 漏斗嘴"),
    ("tongueOut", "tongueOut · 伸舌"),
    ("cheekPuff", "cheekPuff · 鼓腮"),
];

fn pct(value: f32) -> String {
    format!("{:.0}%", value * 100.)
}

fn signed(value: f32) -> String {
    let n = (value * 100.).round() as i32;
    if n > 0 {
        format!("+{n}%")
    } else {
        format!("{n}%")
    }
}

pub(super) fn pane(app: &StudioPrototype, cx: &Cx) -> Div {
    let state = app.annotation_state();
    let busy = app.annotation_busy();
    let group = app.ctrl_group;
    let set = state.expression_set;
    let names = preview_channel_names(&state);
    let active = state.active_control_name();
    let has_preview = state.face_preview.is_some();
    let has_mesh = state.preview_mesh.is_some();
    let interactive = has_preview && has_mesh;
    let can_zero = !busy
        && has_preview
        && (state.preview_controls.is_some()
            || state.control_selected.is_some()
            || state.preview_index != 0);
    let rig = ControlRig::embedded().ok();
    let effective = effective_controls(&state, &names);
    let bones = rig.map_or(0, |rig| rig.bones.len());

    let mut chips = div().flex().flex_wrap().gap(px(6.));
    for option in CtrlGroup::ALL {
        chips = chips.child(
            chip(
                format!("ctrl-group-{}", option.label()),
                option.label(),
                group == option,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ctrl_group = option;
                cx.notify();
            })),
        );
    }
    let rig_section = section("Control Rig", Some("FaceIt Control Rig 1.7".into()))
        .child(note(
            cx,
            format!("{bones} 骨（66 静态 + 12 动态滑块骨）· 52 个驱动"),
            true,
        ))
        .child(hstack(vec![
            action(
                cx,
                "ctrl-generate",
                "生成控制器",
                RigEdit::Generate,
                busy || !has_preview || state.rig_config.revision != 0,
            ),
            action(
                cx,
                "ctrl-update",
                "更新",
                RigEdit::Update,
                busy || state.rig_config.revision == 0,
            ),
            btn("ctrl-zero", "归零")
                .tooltip("复位全部控制量并回到中性姿态")
                .disabled(!can_zero)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_face_controls();
                    cx.notify();
                }))
                .into_any_element(),
        ]))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(2.))
                .child(panel_heading("控制器分组"))
                .child(
                    btn("ctrl-frame-face", "聚焦面部")
                        .disabled(busy || !has_preview)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.frame_face_controls();
                            cx.notify();
                        })),
                ),
        )
        .child(chips)
        .child(note(
            cx,
            "金色轴为当前选中控制器；Esc 取消拖动并恢复整份控制快照。",
            true,
        ));

    let mut rows: Vec<AnyElement> = Vec::new();
    if !interactive {
        rows.push(
            btn(
                "ctrl-prepare",
                if has_preview {
                    "计算表情网格"
                } else {
                    "准备控制器预览"
                },
            )
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| this.prepare_face_controls(cx)))
            .into_any_element(),
        );
        let message = app.auto_detect_progress.clone().unwrap_or_else(|| {
            if app.annotation_note.is_empty() {
                "使用当前标注生成面骨和表情网格。缺少标注时自动识别，仅更新草稿。".into()
            } else {
                app.annotation_note.clone()
            }
        });
        rows.push(note(cx, message, false));
    } else if let Some(label) = active.as_deref() {
        if group == CtrlGroup::All || group.matches(label) {
            if let Some(rig) = rig {
                let min = rig.minimum(&effective, label);
                let amount = rig.amount(&effective, label).unwrap_or(0.);
                let fraction = ((amount - min) / (1. - min)).clamp(0., 1.);
                rows.push(
                    range_head(cx, format!("当前表情 · {label}"), pct(amount)).into_any_element(),
                );
                rows.push(axis_bar(fraction, DragKind::Axis, None, cx));
                if set == ExpressionSet::Arkit {
                    let gain = effective.gain(label);
                    rows.push(range_head(cx, "驱动倍率", pct(gain)).into_any_element());
                    rows.push(axis_bar(
                        (gain * 0.5).clamp(0., 1.),
                        DragKind::Gain,
                        None,
                        cx,
                    ));
                }
            }
        } else {
            rows.push(note(cx, "当前表情不属于所选控制器分组。", true));
        }
    } else {
        rows.push(note(
            cx,
            "拖动下方滑块可组合动作。选中视口控制轴后，可调整该通道的强度和倍率。",
            true,
        ));
    }
    let current = section(
        "当前控制器",
        Some(active.clone().unwrap_or_else(|| "—".into())),
    )
    .children(rows);

    let mut dynamic_rows: Vec<AnyElement> = Vec::new();
    for (name, label) in DYNAMIC {
        if !interactive || (group != CtrlGroup::All && !group.matches(name)) {
            continue;
        }
        let (min, amount) = match rig {
            Some(rig) => (
                rig.minimum(&effective, name),
                rig.amount(&effective, name).unwrap_or(0.),
            ),
            None => (0., 0.),
        };
        let fraction = ((amount - min) / (1. - min)).clamp(0., 1.);
        dynamic_rows.push(range_head(cx, label, signed(amount)).into_any_element());
        dynamic_rows.push(axis_bar(fraction, DragKind::Slider(name), None, cx));
    }
    let dynamic = (!dynamic_rows.is_empty()).then(|| {
        section("动态滑块", Some("−100% ～ +100% · 中点归零".into())).children(dynamic_rows)
    });

    let eye =
        (interactive
            && set == ExpressionSet::Arkit
            && (group == CtrlGroup::All || group == CtrlGroup::Brow))
            .then(|| {
                let pad = effective.gaze_pad();
                let [x, y, z, t] = effective.look_at();
                let depth = ((y + 1.) / 1.9).clamp(0., 1.);
                section("眼神", Some("二维主控 + 三维跟踪".into()))
                    .child(range_head(cx, "双眼主控 · 叠加单眼偏移", "eyeLook"))
                    .child(axis_bar(
                        pad[0].clamp(0., 1.),
                        DragKind::Gaze,
                        Some(pad[1].clamp(0., 1.)),
                        cx,
                    ))
                    .child(range_head(
                        cx,
                        format!("三维跟踪 {}% · 0% 使用二维主控", (t * 100.).round()),
                        "Damped Track",
                    ))
                    .child(axis_bar(t.clamp(0., 1.), DragKind::Tracking, None, cx))
                    .child(range_head(cx, "目标位置 · 水平 / 垂直", "c_eye_lookat"))
                    .child(axis_bar(
                        ((x + 1.) * 0.5).clamp(0., 1.),
                        DragKind::Target,
                        Some(((1. - z) * 0.5).clamp(0., 1.)),
                        cx,
                    ))
                    .child(range_head(cx, "目标距离 · 远 → 近", pct(depth)))
                    .child(axis_bar(depth, DragKind::Depth, None, cx))
                    .children(effective.eye_offsets().into_iter().enumerate().map(
                        |(i, [x, y, z])| {
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(range_head(
                                    cx,
                                    if i == 0 {
                                        "左眼目标"
                                    } else {
                                        "右眼目标"
                                    },
                                    "位置 / 深度",
                                ))
                                .child(axis_bar(
                                    (x + 1.) * 0.5,
                                    DragKind::Eye(i == 1),
                                    Some((1. - z) * 0.5),
                                    cx,
                                ))
                                .child(axis_bar(
                                    (1. + y) * 0.5,
                                    DragKind::EyeDepth(i == 1),
                                    None,
                                    cx,
                                ))
                        },
                    ))
            });

    let auto = (interactive && (group == CtrlGroup::All || group == CtrlGroup::Jaw)).then(|| {
        let value = rig
            .and_then(|rig| rig.auto_close(&effective).ok())
            .unwrap_or(0.)
            .clamp(0., 1.);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(range_head(cx, "自动闭嘴", pct(value)))
            .child(axis_bar(value, DragKind::AutoClose, None, cx))
    });

    let cfg = &state.rig_config;
    let blocked = busy || !has_preview;
    let mut custom = section("自定义控制器", Some(format!("修订 {}", cfg.revision)))
        .child(note(
            cx,
            "从表情页选通道，再新建或关联。改名使用剪贴板文字。",
            true,
        ))
        .child(hstack(vec![
            action(
                cx,
                "ctrl-custom-new",
                "新建",
                RigEdit::Add,
                blocked || active.is_none(),
            ),
            action(cx, "ctrl-custom-save", "保存模板", RigEdit::Export, blocked),
            action(cx, "ctrl-custom-read", "读取模板", RigEdit::Import, blocked),
        ]));
    for (i, s) in cfg.sliders.iter().enumerate() {
        let v = s.amount(&effective);
        let gain = active.as_ref().and_then(|n| s.links.get(n)).copied();
        let button =
            |id, label, op, off| action(cx, format!("custom-{i}-{id}"), label, op, blocked || off);
        custom = custom
            .child(range_head(cx, s.name.clone(), signed(v)))
            .child(note(
                cx,
                s.links
                    .iter()
                    .map(|(n, v)| format!("{n} × {v:.2}"))
                    .collect::<Vec<_>>()
                    .join(" · "),
                true,
            ))
            .child(axis_bar(
                if s.signed { (v + 1.) * 0.5 } else { v },
                DragKind::User(i),
                None,
                cx,
            ))
            .child(hstack(vec![
                button(
                    0,
                    if s.signed { "双向" } else { "正向" },
                    RigEdit::Range(i),
                    false,
                ),
                button(1, "上移", RigEdit::Up(i), i == 0),
                btn(format!("rename-{i}"), "粘贴改名")
                    .disabled(blocked)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let n = cx
                            .read_from_clipboard()
                            .and_then(|item| item.text())
                            .unwrap_or_default();
                        this.edit_rig(RigEdit::Rename(i, n));
                        cx.notify();
                    }))
                    .into_any_element(),
                button(2, "删除", RigEdit::Remove(i), false),
            ]))
            .child(hstack(vec![
                button(
                    3,
                    if gain.is_some() {
                        "取消关联"
                    } else {
                        "关联当前"
                    },
                    RigEdit::Link(i),
                    active.is_none(),
                ),
                button(
                    4,
                    "反向",
                    RigEdit::Gain(i, -gain.unwrap_or(1.)),
                    gain.is_none(),
                ),
                button(
                    5,
                    "减半",
                    RigEdit::Gain(i, gain.unwrap_or(1.) * 0.5),
                    gain.is_none(),
                ),
                button(
                    6,
                    "加倍",
                    RigEdit::Gain(i, gain.unwrap_or(1.) * 2.),
                    gain.is_none(),
                ),
            ]));
    }
    let mut management = section("驱动目标与集合", None).child(action(
        cx,
        "rig-connect",
        if cfg.connected {
            "解除驱动"
        } else {
            "连接驱动"
        },
        RigEdit::Connect,
        blocked,
    ));
    for (i, n) in app.rig_targets().into_iter().enumerate() {
        management = management.child(hstack(vec![
            note(cx, n.clone(), true),
            action(
                cx,
                format!("target-{i}"),
                if state
                    .preview_controls
                    .as_ref()
                    .and_then(|c| c.target_mask.as_ref())
                    .unwrap_or(&cfg.excluded)
                    .contains(&n)
                {
                    "启用"
                } else {
                    "停用"
                },
                RigEdit::Target(n),
                blocked,
            ),
        ]));
    }
    management = management.child(hstack(
        [
            ("Left", "左"),
            ("Right", "右"),
            ("Special", "特殊"),
            ("Sliders", "滑块"),
        ]
        .into_iter()
        .map(|(n, l)| {
            chip(format!("group-{n}"), l, !cfg.hidden.contains(n))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_rig(RigEdit::Group(n.into()));
                    cx.notify();
                }))
                .into_any_element()
        })
        .collect(),
    ));
    let custom = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(custom)
        .child(management);

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(rig_section)
        .child(current)
        .children(dynamic)
        .children(eye)
        .children(auto)
        .child(custom)
}
