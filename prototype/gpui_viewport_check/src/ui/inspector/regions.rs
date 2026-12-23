use super::*;
use crate::{loader::BodyRegion, ui::widgets::eye_button};
use gpui_kit::{MouseButton, MouseDownEvent, assets::IconName};

pub(super) fn panel(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> Vec<AnyElement> {
    let all = this.available_regions();
    if all == 0 {
        return vec![inspector_note(cx, "暂无身体区域", true)];
    }
    let mut rows = vec![row(this, cx, 0, "身体区域", all)];
    if !this.regions.collapsed {
        for (region, name) in BodyRegion::ROWS {
            if all & region.bit() != 0 {
                rows.push(row(this, cx, region.bit(), name, all));
            }
        }
    }
    vec![
        inspector_note(cx, "点击名称高亮 · 右键点击眼睛独显或恢复", true),
        tree_list("region-tree-list", this.region_scroll.clone(), rows),
    ]
}

fn row(
    this: &StudioPrototype,
    cx: &Context<StudioPrototype>,
    bit: u32,
    name: &'static str,
    all: u32,
) -> AnyElement {
    let theme = cx.theme();
    let root = bit == 0;
    let mask = if root { all } else { bit };
    let hidden = this.regions.hidden & mask == mask;
    let label = div()
        .flex()
        .items_center()
        .gap_1()
        .flex_1()
        .min_w_0()
        .cursor_pointer()
        .child(if root {
            tree_chevron(!this.regions.collapsed, theme.tab_foreground)
        } else {
            tree_chevron_blank()
        })
        .child(tree_glyph(
            if root {
                IconName::File
            } else {
                IconName::Component
            },
            theme.muted_foreground,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(if root {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if hidden {
                    theme.muted_foreground
                } else {
                    theme.foreground
                })
                .child(name),
        )
        .children(root.then(|| {
            div()
                .text_size(px(palette::text::COUNT))
                .font_family(mono(theme))
                .text_color(theme.muted_foreground)
                .child(all.count_ones().to_string())
        }))
        .id(SharedString::from(format!("tree-region:{bit}")))
        .on_click(cx.listener(move |this, _, _, cx| {
            if root {
                this.regions.collapsed = !this.regions.collapsed;
            } else if !hidden {
                this.flash_region(bit);
            }
            cx.notify();
        }));
    let eye = eye_button("region", name, hidden).on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.region_eye(bit, event.modifiers.shift);
            cx.notify();
        }),
    );
    let eye = if root {
        eye
    } else {
        eye.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.region_eye(bit, true);
                cx.notify();
            }),
        )
    };
    tree_row(if root { 0. } else { 1. })
        .hover(|style| style.bg(theme.list_hover))
        .child(label)
        .child(eye)
        .into_any_element()
}
