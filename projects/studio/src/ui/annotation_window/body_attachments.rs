//! 身体部件按源节点显示，方案仍逐分片保存。
use super::*;
use gpui_kit::{component::input::Input, prelude::FluentBuilder};
use model_core::arp::attachments::{Editor, Mode, Picker, Plan, eligible, key};
use std::path::Path;

type Target = (usize, Option<usize>);
struct Object {
    node: usize,
    name: String,
    parts: Vec<(usize, String)>,
}
fn groups(items: impl Iterator<Item = (usize, String, usize, String)>) -> Vec<Object> {
    let mut rows: Vec<Object> = vec![];
    for (node, name, index, k) in items {
        if let Some(row) = rows.iter_mut().find(|r| r.node == node) {
            row.parts.push((index, k));
        } else {
            rows.push(Object {
                node,
                name,
                parts: vec![(index, k)],
            });
        }
    }
    rows
}
impl Object {
    fn keys(&self, sub: Option<usize>) -> Vec<String> {
        self.parts
            .iter()
            .filter(|(i, _)| sub.is_none_or(|s| s == *i))
            .map(|(_, k)| k.clone())
            .collect()
    }
}
fn toggle(plan: &mut Plan, keys: &[String]) {
    let all = keys.iter().all(|k| plan.selected.contains_key(k));
    for k in keys {
        if all {
            plan.selected.remove(k);
        } else {
            plan.selected.entry(k.clone()).or_insert(Mode::Auto);
        }
    }
}
fn label(name: &str) -> String {
    let (base, side) = if let Some(s) = name.strip_suffix(".l") {
        (s, "左")
    } else if let Some(s) = name.strip_suffix(".r") {
        (s, "右")
    } else {
        (name, "")
    };
    let part = match base {
        "head.x" => "头部",
        "neck.x" => "颈部",
        "hand" => "手",
        "foot" => "脚",
        "shoulder" => "肩膀",
        "arm_stretch" => "上臂",
        "forearm_stretch" => "前臂",
        "thigh_stretch" => "大腿",
        "leg_stretch" => "小腿",
        "toes" => "脚趾",
        _ => return name.into(),
    };
    format!("{side}{part} · {name}")
}
enum Action {
    Expand(usize),
    Focus(Target, u32),
    Toggle(Target, Vec<String>),
    Menu(Picker),
    Set(Vec<String>, Mode),
}
fn act(app: &mut StudioPrototype, path: &Path, action: &Action, cx: &mut Context<StudioPrototype>) {
    let Some(rig) = app.shared_rig.get() else {
        return;
    };
    if rig.model_path != path {
        return;
    }
    let blocked = app.annotation_busy() || app.bake_rx.is_some();
    if let Action::Focus(_, id) = action {
        if *id != 0 {
            app.set_selected_part(Some(*id));
        }
    }
    let mut cache = app.body_attachments.borrow_mut();
    let Some(ed) = cache.as_mut() else { return };
    if ed.path != path || ed.plan.signature != rig.part_signature {
        return;
    }
    let mut changed = false;
    match action {
        Action::Expand(n) => {
            if !ed.expanded.insert(*n) {
                ed.expanded.remove(n);
                if ed.focus.is_some_and(|t| t.0 == *n) {
                    ed.focus = Some((*n, None));
                    ed.menu = None;
                }
            }
        }
        Action::Focus(t, _) => {
            ed.focus = Some(*t);
            ed.menu = None;
        }
        _ if blocked => return,
        Action::Toggle(t, keys) => {
            toggle(&mut ed.plan, keys);
            ed.focus = Some(*t);
            ed.menu = None;
            changed = true;
        }
        Action::Menu(p) => ed.menu = (ed.menu != Some(*p)).then_some(*p),
        Action::Set(keys, m) => {
            for k in keys {
                if let Some(slot) = ed.plan.selected.get_mut(k) {
                    *slot = m.clone();
                }
            }
            ed.menu = None;
            changed = true;
        }
    }
    if changed {
        ed.note = match ed
            .plan
            .validate(&rig.part_signature, &rig.part_classifications)
            .and_then(|_| ed.plan.save(path, true))
        {
            Ok(()) => "草稿已保存，尚未应用".into(),
            Err(e) => format!("草稿保存失败：{e:#}"),
        };
    }
    cx.notify();
}

pub(super) fn tabs(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    let mut bar = div()
        .flex()
        .gap_1()
        .p_1()
        .rounded_full()
        .bg(cx.theme().popover)
        .flex_shrink_0();
    for (i, title) in ["身体绑定", "面部绑定"].into_iter().enumerate() {
        let face = i == 1;
        let active = app.binding_face_tab == face;
        bar = bar.child(
            div()
                .id(("binding-tab", i))
                .flex_1()
                .flex()
                .justify_center()
                .items_center()
                .h(px(28.))
                .rounded_full()
                .cursor_pointer()
                .text_size(px(palette::text::ROW))
                .text_color(palette::muted())
                .when(active, |d| {
                    d.bg(palette::topbar())
                        .border_1()
                        .border_color(cx.theme().border)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette::fg())
                })
                .when(!active, |d| d.hover(|s| s.bg(cx.theme().muted)))
                .child(title)
                .when(app.binding_dirty(face), |d| {
                    d.child(
                        div()
                            .ml_1()
                            .size(px(6.))
                            .rounded_full()
                            .bg(cx.theme().warning),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_binding_tab(face);
                    cx.notify();
                })),
        );
    }
    bar.into_any_element()
}

pub(super) fn panel(app: &StudioPrototype, cx: &Context<StudioPrototype>) -> Option<AnyElement> {
    let rig = app.shared_rig.get()?;
    let rows = groups(
        rig.part_classifications
            .iter()
            .zip(&rig.part_nodes)
            .filter(|(c, _)| eligible(c.kind))
            .map(|(c, &node)| (node, c.node.clone(), c.primitive, key(c))),
    );
    let mut cache = app.body_attachments.borrow_mut();
    if cache
        .as_ref()
        .is_none_or(|ed| ed.path != rig.model_path || ed.plan.signature != rig.part_signature)
    {
        *cache = Some(Editor::load(
            &rig.model_path,
            &rig.part_signature,
            &rig.part_classifications,
        ));
    }
    let ed = cache.as_mut()?;
    let sel = &ed.plan.selected;
    let picked = |r: &&Object| r.parts.iter().any(|(_, k)| sel.contains_key(k));
    let count = rows.iter().filter(picked).count();
    if ed.focus.is_none() {
        ed.focus = rows
            .iter()
            .find(picked)
            .or(rows.first())
            .map(|r| (r.node, None));
    }
    let disabled = app.annotation_busy() || app.bake_rx.is_some();
    let action = |a: Action| {
        let path = ed.path.clone();
        cx.listener(move |this, _, _, cx| act(this, &path, &a, cx))
    };
    let small = px(palette::text::DETAIL);
    let row_size = px(palette::text::ROW);
    let info = |s: String| div().text_size(small).text_color(palette::muted()).child(s);
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_2()
        .flex_shrink_0()
        .text_size(row_size)
        .text_color(palette::fg())
        .child(
            div()
                .flex()
                .justify_between()
                .child("身体主体")
                .child(info("始终参与绑定".into())),
        )
        .child(info("勾选要随身体运动的部件。未选部件保留原绑定。".into()))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child("身体部件绑定")
                .child(
                    info(format!("已选 {count} / {} 个对象", rows.len()))
                        .text_size(px(palette::text::COUNT))
                        .font_family(cx.theme().mono_font_family.clone()),
                ),
        );
    let mut tree = div()
        .id("attachment-tree")
        .max_h(px(240.))
        .overflow_y_scroll()
        .track_scroll(&app.binding_scroll);
    let mut index = 0usize;
    for obj in &rows {
        let many = obj.parts.len() > 1;
        let open = ed.expanded.contains(&obj.node);
        let id = rig
            .components
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, c)| c.name == obj.name)
            .map_or(0, |(i, _)| i as u32);
        for sub in std::iter::once(None).chain(
            obj.parts
                .iter()
                .filter(|_| many && open)
                .map(|(i, _)| Some(*i)),
        ) {
            index += 1;
            let t = (obj.node, sub);
            let keys = obj.keys(sub);
            let active: Vec<_> = keys.iter().filter_map(|k| sel.get(k)).collect();
            let partial = !active.is_empty() && active.len() != keys.len();
            let state = match active.first() {
                None => "未选",
                Some(m) if active.iter().any(|x| x != m) => "多种方式",
                Some(Mode::Auto) => "自动",
                Some(Mode::Surface) => "沿用权重",
                Some(Mode::Rigid(n)) if n.is_empty() => "待选骨骼",
                _ => "固定",
            };
            let mut line = div()
                .flex()
                .items_center()
                .h(px(24.))
                .gap_1()
                .rounded_md()
                .when(sub.is_some(), |d| d.pl_4())
                .when(ed.focus == Some(t), |d| {
                    d.bg(cx.theme().accent.opacity(0.16))
                })
                .hover(|s| s.bg(cx.theme().muted));
            let arrow = div()
                .id(("attachment-fold", index))
                .w(px(16.))
                .flex()
                .items_center()
                .when(many && sub.is_none(), |d| {
                    d.cursor_pointer()
                        .child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .small(),
                        )
                        .on_click(action(Action::Expand(obj.node)))
                });
            let check = div()
                .id(("attachment-check", index))
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .when(!active.is_empty(), |d| {
                    d.bg(cx.theme().accent)
                        .text_color(cx.theme().accent_foreground)
                        .child(if partial { "−" } else { "✓" })
                })
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .on_click(action(Action::Toggle(t, keys.clone())))
                })
                .when(disabled, |d| d.opacity(0.5));
            line = line.child(arrow).child(check).child(
                div()
                    .id(("attachment-focus", index))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .child(sub.map_or_else(|| obj.name.clone(), |i| format!("分片 {}", i + 1)))
                    .on_click(action(Action::Focus(t, id))),
            );
            if many && sub.is_none() {
                line = line.child(
                    info(if partial {
                        format!("{}/{} 片", active.len(), keys.len())
                    } else {
                        format!("{} 片", keys.len())
                    })
                    .text_size(px(palette::text::COUNT))
                    .font_family(cx.theme().mono_font_family.clone()),
                );
            }
            tree = tree.child(line.child(info(state.into())));
        }
    }
    panel = panel.child(tree);
    if rows.is_empty() {
        panel = panel.child(info("没有可选的身体部件".into()));
    }
    let bones = || rig.skeleton.bones.iter().filter(|b| b.deform);
    if let Some((node, sub)) = ed.focus
        && let Some(obj) = rows.iter().find(|r| r.node == node)
    {
        let keys = obj.keys(sub);
        let active: Vec<_> = keys.iter().filter_map(|k| sel.get(k)).collect();
        let mut detail = div()
            .flex()
            .flex_col()
            .gap_1()
            .rounded_lg()
            .p_2()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(sub.map_or_else(
                        || obj.name.clone(),
                        |i| format!("{} · 分片 {}", obj.name, i + 1),
                    )))
                    .child(info(format!("已选 {} 片", active.len()))),
            );
        let choose = |p: Picker, title: &'static str, value: String| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(info(title.into()))
                .child(
                    Button::new(("binding-picker", p as usize))
                        .small()
                        .flex_1()
                        .text_size(small)
                        .label(value)
                        .icon(IconName::ChevronDown)
                        .disabled(disabled)
                        .on_click(action(Action::Menu(p))),
                )
        };
        let option = |i: usize, title: String, m: Mode| {
            div()
                .id(("binding-option", i))
                .h(px(24.))
                .flex()
                .items_center()
                .px_2()
                .text_size(small)
                .hover(|s| s.bg(cx.theme().muted))
                .child(title)
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .on_click(action(Action::Set(keys.clone(), m)))
                })
        };
        if let Some(&m) = active.first() {
            let mixed = active.iter().any(|x| *x != m);
            let (title, hint) = if mixed {
                ("多种方式", "修改方式将统一应用到已勾选的分片。")
            } else {
                match m {
                    Mode::Auto => ("ARP 自动绑定", "根据部件形状计算权重，适合普通衣物。"),
                    Mode::Surface => ("沿用身体权重", "参照附近皮肤变形，适合贴身衣物。"),
                    Mode::Rigid(_) => ("固定到骨骼", "整体跟随一根骨骼，不弯曲，适合硬质配饰。"),
                }
            };
            detail = detail.child(choose(Picker::Mode, "绑定方式", title.into()));
            if ed.menu == Some(Picker::Mode) {
                for (i, (s, mode)) in [
                    ("ARP 自动绑定", Mode::Auto),
                    ("沿用身体权重", Mode::Surface),
                    ("固定到骨骼", Mode::Rigid(String::new())),
                ]
                .into_iter()
                .enumerate()
                {
                    detail = detail.child(option(i, s.into(), mode));
                }
            }
            if !mixed && let Mode::Rigid(n) = m {
                detail = detail.child(choose(
                    Picker::Bone,
                    "跟随骨骼",
                    if n.is_empty() {
                        "请选择骨骼".into()
                    } else {
                        label(n)
                    },
                ));
                if ed.menu == Some(Picker::Bone) {
                    detail = detail.child(Input::new(&app.binding_search).small());
                    let mut list = div()
                        .id("binding-bones")
                        .max_h(px(144.))
                        .overflow_y_scroll();
                    let mut found = false;
                    for (i, b) in bones().enumerate() {
                        let s = label(&b.name);
                        if s.to_lowercase()
                            .contains(&app.binding_query.trim().to_lowercase())
                        {
                            found = true;
                            list = list.child(option(i + 10, s, Mode::Rigid(b.name.clone())));
                        }
                    }
                    if !found {
                        list = list.child(info("没有匹配的骨骼".into()));
                    }
                    detail = detail.child(list);
                }
            }
            detail = detail.child(info(hint.into()));
        } else {
            detail = detail.child(info("勾选后可设置绑定方式。".into()));
        }
        panel = panel.child(detail);
    }
    let invalid = sel
        .values()
        .any(|m| matches!(m,Mode::Rigid(n) if !bones().any(|b|b.name==*n)));
    let note = if invalid {
        "请为固定部件选择有效的跟随骨骼"
    } else {
        &ed.note
    };
    let color = if note.contains("失败") {
        cx.theme().danger
    } else if note.contains("已应用") {
        cx.theme().success
    } else if invalid || note.contains("草稿") {
        cx.theme().warning
    } else {
        palette::muted()
    };
    Some(
        panel
            .child(info(note.into()).text_color(color))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{Mode, Plan, groups, toggle};
    #[test]
    fn object_toggle_preserves_partial_modes_and_distinct_nodes() {
        let rows = groups(
            [
                (1, "shorts".into(), 0, "a".into()),
                (2, "shorts".into(), 0, "c".into()),
                (1, "shorts".into(), 1, "b".into()),
            ]
            .into_iter(),
        );
        assert_eq!(rows.len(), 2);
        let mut plan = Plan {
            voxel_resolution: 7,
            signature: String::new(),
            selected: Default::default(),
        };
        plan.selected.insert("a".into(), Mode::Surface);
        toggle(&mut plan, &rows[0].keys(None));
        assert_eq!(plan.selected["a"], Mode::Surface);
        assert_eq!(plan.selected["b"], Mode::Auto);
        assert!(!plan.selected.contains_key("c"));
        toggle(&mut plan, &rows[0].keys(Some(1)));
        assert_eq!(plan.selected.len(), 1);
        toggle(&mut plan, &rows[0].keys(None));
        toggle(&mut plan, &rows[0].keys(None));
        assert!(plan.selected.is_empty());
    }
}
