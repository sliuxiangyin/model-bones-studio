mod skin;
use std::time::Instant;

use gpui_kit::StatefulInteractiveElement;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::Input,
    menu::{ContextMenuExt, PopupMenuItem},
    scroll::ScrollableElement,
};
use gpui_kit::*;

use crate::{
    app::{BoneRow, InspectorTab, SCENE_FLASH_DURATION, StudioPrototype, TreeSlot},
    config::BoneName,
    ui::{
        palette,
        widgets::{inspector_card, inspector_note, legend_row},
    },
};

/// One tree level of indentation, in px. A multiple of the 4px spacing ladder,
/// so nesting reads as a step without breaking the spacing rule (§8).
const TREE_INDENT: f32 = 16.0;

/// Bone list uses half the object tree's indent: its hierarchy reaches 9 levels
/// (hand -> finger -> segment), so 16px would eat >140px of the 260px panel and
/// truncate every name. 8px keeps the deepest legible while still reading as a
/// step. Independent of `TREE_INDENT` so the object tree is untouched.
const BONE_TREE_INDENT: f32 = 8.0;

/// Row shell shared by every tree level: fixed 24px line, tight gap, 11px text
/// (one step below `text_xs`, the same density override the old scene list
/// used), indented by level.
///
/// `flex_shrink_0` is load-bearing: the scroll area is height-capped, and a
/// default-shrink row would be squeezed instead of overflowing, so the list
/// would neither scroll nor keep its rows apart.
fn tree_row(level: f32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .flex_shrink_0()
        .pl(px(6.0 + TREE_INDENT * level))
        .pr(px(6.))
        .rounded(px(5.))
        .text_size(px(palette::text::ROW))
        .line_height(relative(1.5))
}

/// Disclosure glyph. The two icons (not a rotated one) keep the state legible
/// at 11px, where a rotated chevron reads as a smudge.
fn tree_chevron(open: bool, color: Hsla) -> AnyElement {
    Icon::new(if open {
        gpui_kit::assets::IconName::ChevronDown
    } else {
        gpui_kit::assets::IconName::ChevronRight
    })
    .with_size(px(11.))
    .text_color(color)
    .into_any_element()
}

/// Blank chevron slot for rows that cannot expand, so names stay aligned with
/// their siblings whether or not they have children.
fn tree_chevron_blank() -> AnyElement {
    div()
        .w(px(11.))
        .h(px(11.))
        .flex_shrink_0()
        .into_any_element()
}

fn tree_glyph(icon: gpui_kit::assets::IconName, color: Hsla) -> AnyElement {
    Icon::new(icon)
        .with_size(px(12.))
        .text_color(color)
        .into_any_element()
}

fn mono(theme: &gpui_kit::component::Theme) -> SharedString {
    theme.mono_font_family.clone()
}

/// 「对象」Tab 内容：一棵可折叠的 GLB 对象树。
///
/// 文件 → 节点（眼睛切换显隐）→ 形态键（仅带形态键的节点出现，行尾显示数量）
/// → 搜索框 + 全部形态键（行尾显示当前值）。滑块不进列表：右键某一形 → 编辑，
/// 才在那一行下面展开一个滑动框；拖动实时写进 `morph_weights`。
///
/// 卡片标题与对象计数已经并进顶部的 Tab 栏（见 `object_bone_tab_card`），
/// 这里只返回内容区元素。
fn object_tab_panel(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> Vec<AnyElement> {
    let slots = this.tree_slots();
    // The picked component's row fades once; `flash` is 1→0 over the duration
    // driven by the UI timer.
    let flash = this.scene_flash.map(|(part, at): (u32, Instant)| {
        let remaining = 1.0 - at.elapsed().as_secs_f32() / SCENE_FLASH_DURATION.as_secs_f32();
        (part, remaining.clamp(0.0, 1.0))
    });
    let rows: Vec<AnyElement> = slots
        .iter()
        .map(|slot| tree_row_element(this, slot, flash, cx))
        .collect();
    // Scroll the tree, not the inspector. `track_scroll` + native
    // `overflow_y_scroll` keep `scene_scroll` as the one handle the viewport
    // pick reveals rows through (gpui-component's scrollbar wrapper would key
    // its own handle and the reveal silently does nothing).
    let list = tree_list("object-tree-list", this.scene_scroll.clone(), rows);
    let note = inspector_note(cx, "右键眼部形态键可校准眼睑", true);
    vec![note, list]
}

mod regions;

fn tree_list(
    id: &'static str,
    scroll: gpui_kit::ScrollHandle,
    rows: Vec<AnyElement>,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_0p5()
        .max_h(px(300.))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .children(rows)
        .vertical_scrollbar(&scroll)
        // Keep the inspector behind the tree out of wheel hit testing.
        // Rows and the scrollbar remain above this hitbox.
        .occlude()
        .into_any_element()
}

mod objects;
use objects::*;

mod bones;
use bones::*;

/// 合并后的「对象 / 骨骼」Tab 卡片（设计稿 `右面板-对象骨骼Tab-设计稿.html`）。
///
/// 原「对象」与「骨骼列表」两张卡片合成一张：顶部胶囊（Pill）Tab 承担标题与
/// 计数（对象数；骨数·控制数），内容区只渲染当前 Tab。两个列表各自保留原来的
/// 滚动句柄（`scene_scroll` / `bone_scroll`），切换 Tab 不重置滚动位置。
pub(crate) fn object_bone_tab_card(
    this: &StudioPrototype,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();
    let all_rows = this.bone_rows();
    let control_count = all_rows.iter().filter(|row| !row.deform).count();
    let active = this.inspector_tab;
    let tabs = [
        (
            InspectorTab::Object,
            "对象",
            format!("{}", this.object_count()),
        ),
        (
            InspectorTab::Bone,
            "骨骼",
            format!("{}·{}控", all_rows.len(), control_count),
        ),
        (
            InspectorTab::Region,
            "区域",
            this.available_regions().count_ones().to_string(),
        ),
    ];

    // 胶囊 Tab：选中项 = 描边 + 深底（card2 #22252c）+ 前景色加粗；未选中透明。
    let mut bar = div().flex().items_center().gap_1();
    for (tab, label, count) in tabs {
        let selected = tab == active;
        let mut button = div()
            .id(match tab {
                InspectorTab::Object => "inspector-tab:object",
                InspectorTab::Bone => "inspector-tab:bone",
                InspectorTab::Region => "inspector-tab:region",
            })
            .flex()
            .items_center()
            .whitespace_nowrap()
            .gap_1()
            .h(px(26.))
            .px_1()
            .rounded_full()
            .border_1()
            .border_color(if selected {
                palette::border()
            } else {
                theme.transparent
            })
            .bg(if selected {
                palette::topbar()
            } else {
                theme.transparent
            })
            .text_size(px(palette::text::ROW))
            .line_height(relative(1.4))
            .cursor_pointer()
            .child(
                div()
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if selected {
                        palette::fg()
                    } else {
                        palette::muted()
                    })
                    .child(label),
            )
            .child(
                div()
                    .px(px(6.))
                    .rounded_full()
                    .bg(palette::muted().alpha(0.15))
                    .text_size(px(palette::text::COUNT))
                    .line_height(relative(1.4))
                    .font_family(mono(theme))
                    .text_color(palette::muted())
                    .child(count),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.sculpt_camera.is_none() && this.inspector_tab != tab {
                    this.inspector_tab = tab;
                    cx.notify();
                }
            }));
        if !selected {
            button = button.hover(|style| style.bg(palette::hover()));
        }
        bar = bar.child(button);
    }

    let body = if this.sculpt_camera.is_some() {
        sculpt_panel(this, cx)
    } else {
        match active {
            InspectorTab::Object => object_tab_panel(this, cx),
            InspectorTab::Bone => bone_tab_panel(this, &all_rows, cx),
            InspectorTab::Region => regions::panel(this, cx),
        }
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(8.))
        .bg(palette::card())
        .border_1()
        .border_color(palette::border())
        .child(bar)
        .children(body)
        .into_any_element()
}

fn model_actions(this: &StudioPrototype, cx: &Context<StudioPrototype>) -> AnyElement {
    use gpui_kit::component::Disableable;
    let busy = this.bake_rx.is_some();
    let mut body = vec![];
    let annotation_active = this.annotation_session_open();
    if let Some(rig) = this.shared_rig.get() {
        body.push(inspector_note(
            cx,
            format!("当前蒙皮 · {}", rig.binding_label),
            false,
        ));
    }
    body.push(
        div()
            .text_size(px(palette::text::DETAIL))
            .text_color(palette::muted())
            .child("面部")
            .into_any_element(),
    );
    body.push(
        Button::new("open-shape-sets")
            .small()
            .label("选择表情集与生成形态键")
            .disabled(busy || this.annotation_busy() || this.sculpt_camera.is_some() || this.partition.is_some())
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.annotation_session_open() {
                    this.open_annotations(cx);
                }
                if this.annotation_session_open() {
                    this.open_face_panel(crate::app::annotations::FacePanelTab::Shape);
                }
                cx.notify();
            }))
            .into_any_element(),
    );
    if !annotation_active && !this.annotation_note.is_empty() {
        body.push(inspector_note(cx, this.annotation_note.clone(), false));
    }
    if !this.bake_note.is_empty() {
        body.push(inspector_note(cx, this.bake_note.clone(), false));
    }
    inspector_card(cx, "模型操作", None, body)
}
pub(crate) fn inspector_panel(
    this: &StudioPrototype,
    tab_card: AnyElement,
    view_controls: AnyElement,
    rig_panel_lines: Vec<AnyElement>,
    skin_panel_lines: Vec<AnyElement>,
    pose_panel_lines: Vec<String>,
    cx: &Context<StudioPrototype>,
) -> AnyElement {
    let theme = cx.theme();

    // View controls moved out of the viewport so it stays GPUI-overlay-free
    // for the stage-C wgpu surface. Axis buttons only; the fixed-view toggle
    // now lives in the topbar.
    let view = inspector_card(cx, "视角", None, vec![view_controls]);

    // Landmark legend card. Swatches keep data semantics (not UI theme colors).
    // Data semantics (not UI theme tokens): convert Rgba swatches to Hsla.
    let amber: Hsla = rgb(0xffbe37).into();
    let blue: Hsla = rgb(0x41cdff).into();
    let pink: Hsla = rgb(0xff699b).into();
    let silver: Hsla = rgb(0xb8c0cc).into();
    let landmark = inspector_card(
        cx,
        "关节点候选",
        Some(("草稿".into(), theme.warning)),
        vec![
            inspector_note(cx, "26 个低置信度 T-Pose 候选点", false),
            legend_row(cx, amber, "琥珀 · 中心 / 面部"),
            legend_row(cx, blue, "蓝 · 角色左侧 (+X)"),
            legend_row(cx, pink, "粉 · 角色右侧 (-X)"),
            legend_row(cx, silver, "银环 · 位于几何体后方（X-Ray）"),
        ],
    );

    // Report cards: rig / skin / pose summaries keep full text, semantic colored.
    let rig = inspector_card(
        cx,
        "骨架 · SHA 1.2",
        Some(("草稿".into(), palette::warning())),
        rig_panel_lines,
    );
    let skin = inspector_card(cx, "蒙皮 · P1-2", None, skin_panel_lines);
    // Pose card: a summary status line (green dot) followed by the live state
    // lines in muted text, matching the design's `.status-line` stack. The
    // old summary's first line repeated the card heading, so it is skipped.
    let mut pose_lines: Vec<AnyElement> = vec![
        div()
            .flex()
            .items_start()
            .gap(px(6.))
            .text_size(px(palette::text::DETAIL))
            .line_height(relative(1.4))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(mono(theme))
                    .text_color(palette::success())
                    .child("●"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(palette::fg())
                    .child(format!(
                        "骨架 {} 骨 · 探针 {} · 表情 5",
                        BoneName::ALL.len(),
                        crate::pose::probes().len()
                    )),
            )
            .into_any_element(),
    ];
    for line in pose_panel_lines
        .iter()
        .filter(|line| line.as_str() != "姿态 · 控制器")
    {
        pose_lines.push(inspector_note(cx, line.clone(), true));
    }
    // The old separate「探针状态」card (pose-only) is folded into this card so
    // the inspector content is identical in every mode.
    pose_lines.push(legend_row(cx, amber, "中轴 / 面部锚点"));
    pose_lines.push(legend_row(cx, blue, "角色左侧 (+X)"));
    pose_lines.push(legend_row(cx, pink, "角色右侧 (-X)"));
    pose_lines.push(inspector_note(
        cx,
        "仅取主体网格 · 确认前需复核与修正",
        true,
    ));
    let pose = inspector_card(cx, "姿态 · 控制器", None, pose_lines);

    div()
        .size_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(palette::panel())
        .text_color(palette::fg())
        .overflow_y_scrollbar()
        .child(super::widgets::panel_title("检查器"))
        .child(view)
        .child(model_actions(this, cx))
        // 卡片顺序三模式一致：视角 → 模型操作 → 对象｜骨骼 Tab → 关节点候选 → 骨架 → 蒙皮 → 姿态。
        .child(tab_card)
        .child(landmark)
        .child(rig)
        .child(skin)
        .child(pose)
        .into_any_element()
}
