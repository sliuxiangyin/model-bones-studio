//! Full-width lower split. The status bar remains outside both workspace rows.
use super::palette as p;
use crate::{
    app::StudioPrototype,
    config::{STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT, VIEWPORT_TOOLBAR_HEIGHT},
};
use gpui_kit::{component::ActiveTheme, *};
use std::{collections::VecDeque, path::PathBuf, time::Instant};
type Cx<'a> = Context<'a, StudioPrototype>;
#[derive(Default, Clone, Copy, PartialEq)]
pub(crate) enum Level {
    #[default]
    Info,
    Ok,
    Warn,
    Error,
}
impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Info => "信息",
            Self::Ok => "完成",
            Self::Warn => "警告",
            Self::Error => "错误",
        }
    }
    fn color(self) -> Hsla {
        match self {
            Self::Info => p::muted().into(),
            Self::Ok => p::success().into(),
            Self::Warn => p::warning().into(),
            Self::Error => p::danger().into(),
        }
    }
}
#[derive(Default)]
pub(crate) struct Bottom {
    pub open: bool,
    preferred: Option<f32>,
    drag: Option<(f32, f32)>,
    pub path: PathBuf,
    start: Option<Instant>,
    rows: VecDeque<(String, Level, String)>,
    only: bool,
    perf: bool,
    task_start: Option<Instant>,
    paused: bool,
    scroll: ScrollHandle,
    pub current: String,
    pub step: usize,
    pub total: usize,
    pub running: bool,
    pub startup: bool,
    warning: bool,
    level: Level,
}
impl Bottom {
    pub fn begin(&mut self, path: PathBuf) {
        self.path = path;
        self.start = Some(Instant::now());
        self.rows.clear();
        self.only = false;
        self.perf = false;
        self.task_start = self.start;
        self.paused = false;
        self.warning = false;
        self.step = 0;
        self.total = 0;
        self.startup = true;
        self.progress("正在检查工程数据");
    }
    pub fn add(&mut self, level: Level, text: &str) {
        if self.rows.len() >= 500 {
            self.rows.pop_front();
        }
        if level == Level::Warn {
            self.warning = true;
        }
        let elapsed = self
            .start
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        self.rows
            .push_back((format!("{elapsed:.2}s"), level, text.into()));
        if !self.paused {
            self.scroll.scroll_to_bottom();
        }
    }
    pub fn progress(&mut self, text: &str) {
        self.task_start.get_or_insert_with(Instant::now);
        self.running = true;
        self.level = Level::Info;
        self.current = text.into();
        self.add(Level::Info, text);
    }
    pub fn complete(&mut self, text: &str, failed: bool) {
        self.running = false;
        self.level = if failed {
            Level::Error
        } else if self.warning
            || ["待处理", "请框选", "请核对", "待补点", "失败"]
                .iter()
                .any(|s| text.contains(s))
        {
            Level::Warn
        } else {
            Level::Ok
        };
        self.current = match self.level {
            Level::Error => "任务失败",
            Level::Warn => "请查看警告",
            _ if self.startup => "工程已就绪",
            _ => "识别完成",
        }
        .into();
        if let Some(start) = self.task_start.take() {
            let total = format!("性能 · 任务总耗时 · {} ms", start.elapsed().as_millis());
            self.add(Level::Info, &total);
            if std::env::var_os("MBS_LOAD_PROFILE").is_some() {
                println!("[load] {total} · {text}");
            }
        }
        self.add(self.level, text);
    }
    fn visible(&self, l: Level, text: &str) -> bool {
        if self.perf {
            return text.starts_with("性能 · ");
        }
        !self.only || matches!(l, Level::Warn | Level::Error)
    }
    pub fn height(&self, w: &Window) -> f32 {
        if !self.open {
            return 0.;
        }
        let space = w.bounds().size.height.as_f32()
            - TOP_BAR_HEIGHT
            - VIEWPORT_TOOLBAR_HEIGHT
            - STATUS_BAR_HEIGHT;
        self.preferred
            .unwrap_or(240.)
            .max(120.)
            .min((space * 0.7).max(0.).floor())
    }
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
    }
    // Keep the native surface at its original size. A zero-height cutout
    // still means previewing, including when reversing past the start point.
    pub(super) fn preview_cutout(
        &self,
        rect: Option<(f32, f32, f32, f32)>,
        console_top: f32,
    ) -> Option<crate::app::native_viewport::OverlayCutout> {
        self.drag?;
        let (_, top, width, height) = rect.filter(|_| self.open)?;
        let y = (console_top - top).clamp(0., height);
        Some(crate::app::native_viewport::OverlayCutout {
            x: 0.,
            y,
            width,
            height: height - y,
        })
    }
    fn drag_to(&mut self, pointer: f32, release: bool) {
        let Some((y, h)) = self.drag else { return };
        let raw = h + y - pointer;
        if release {
            self.drag = None;
            if raw < 64. {
                self.open = false;
                self.preferred = Some(h);
                return;
            }
        }
        self.preferred = Some(raw);
    }
    pub fn moving(&mut self, e: &MouseMoveEvent, w: &Window, cx: &mut Cx) {
        if self.drag.is_none() {
            return;
        }
        if e.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            cx.notify();
            return;
        }
        let previous = self.height(w);
        self.drag_to(e.position.y.as_f32(), false);
        let height = self.height(w);
        self.preferred = Some(height);
        if height != previous {
            cx.notify();
        }
    }
    pub fn release(&mut self, e: &MouseUpEvent, w: &Window, cx: &mut Cx) {
        if self.drag.is_some() {
            self.drag_to(e.position.y.as_f32(), true);
            if self.open {
                self.preferred = Some(self.height(w));
            }
            cx.notify();
        }
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for (path, msg) in model_core::arp::binding_store::drain() {
            if path == self.path {
                if msg.contains("失败") {
                    self.add(Level::Warn, &msg)
                } else if self.running
                    && (self.total == 0 || self.step == self.total)
                    && msg.starts_with("正在")
                {
                    self.progress(&msg)
                } else {
                    self.add(Level::Info, &msg)
                }
                changed = true;
            }
        }
        changed
    }
}
fn toggle(s: &mut StudioPrototype, cx: &mut Cx) {
    s.bottom.open = !s.bottom.open;
    if !s.bottom.paused {
        s.bottom.scroll.scroll_to_bottom();
    }
    cx.notify();
}
pub(super) fn status(b: &Bottom, cx: &mut Cx) -> AnyElement {
    let color = if b.running {
        p::accent().into()
    } else {
        b.level.color()
    };
    let label = if b.running {
        let i = b.start.map_or(0, |t| t.elapsed().as_millis() / 120);
        format!("{} {}", ["◐", "◓", "◑", "◒"][(i % 4) as usize], b.current)
    } else {
        b.current.clone()
    };
    let meter = (b.running && b.total > 0 && b.step > 0).then(|| {
        div()
            .flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .children((0..b.total).map(|i| {
                div().w(px(12.)).h(px(4.)).rounded_full().bg(if i < b.step {
                    p::accent()
                } else {
                    p::control()
                })
            }))
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(p::muted())
                    .child(format!("{}/{}", b.step, b.total)),
            )
    });
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h_full()
        .border_l_1()
        .border_color(p::border())
        .child(
            div()
                .id("task-log")
                .cursor_pointer()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .h_full()
                .text_color(color)
                .hover(|d| d.bg(p::hover()))
                .child(div().max_w(px(220.)).truncate().child(label))
                .children(meter)
                .child(">_")
                .on_click(cx.listener(|s, _, _, cx| {
                    s.bottom.open = true;
                    s.bottom.only = false;
                    s.bottom.perf = false;
                    if !s.bottom.paused {
                        s.bottom.scroll.scroll_to_bottom();
                    }
                    cx.notify();
                })),
        )
        .child(
            div()
                .id("bottom-toggle")
                .px_2()
                .cursor_pointer()
                .text_color(p::fg())
                .hover(|d| d.bg(p::hover()))
                .child(if b.open { "∨" } else { "∧" })
                .on_click(cx.listener(|s, _, _, cx| toggle(s, cx))),
        )
        .into_any_element()
}
fn action(
    id: &'static str,
    label: &'static str,
    selected: bool,
    f: fn(&mut StudioPrototype, &mut Cx),
    cx: &Cx,
) -> AnyElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .text_color(p::fg())
        .bg(if selected { p::control() } else { p::card() })
        .hover(|d| d.bg(p::hover()))
        .child(label)
        .on_click(cx.listener(move |s, _, _, cx| {
            f(s, cx);
            cx.notify();
        }))
        .into_any_element()
}
fn toolbar(b: &Bottom, cx: &Cx) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(32.))
        .flex_shrink_0()
        .px_3()
        .bg(p::card())
        .child(
            div()
                .h_full()
                .flex()
                .items_center()
                .border_b_2()
                .border_color(p::accent())
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Console"),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(p::muted())
                .child(
                    b.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
        )
        .child(action(
            "issues",
            "仅异常",
            b.only,
            |s, _| {
                s.bottom.perf = false;
                s.bottom.only = !s.bottom.only;
                s.bottom.scroll.scroll_to_bottom();
            },
            cx,
        ))
        .child(action(
            "perf",
            "性能",
            b.perf,
            |s, _| {
                s.bottom.only = false;
                s.bottom.perf = !s.bottom.perf;
                s.bottom.scroll.scroll_to_bottom();
            },
            cx,
        ))
        .child(action(
            "follow",
            "跟随输出",
            !b.paused,
            |s, _| {
                s.bottom.paused = !s.bottom.paused;
                if !s.bottom.paused {
                    s.bottom.scroll.scroll_to_bottom();
                }
            },
            cx,
        ))
        .child(action(
            "copy-log",
            "复制日志",
            false,
            |s, cx| {
                let b = &s.bottom;
                let text = b
                    .rows
                    .iter()
                    .filter(|r| b.visible(r.1, &r.2))
                    .map(|(t, l, m)| format!("{t} [{}] {m}", l.label()))
                    .collect::<Vec<_>>()
                    .join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            },
            cx,
        ))
        .child(action(
            "clear-log",
            "清空",
            false,
            |s, _| s.bottom.rows.clear(),
            cx,
        ))
        .child(action("collapse-log", "−", false, toggle, cx))
}
pub(super) fn panel(b: &Bottom, w: &Window, cx: &Cx) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let height = b.height(w);
    let grip = div()
        .id("console-divider")
        .h(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::ResizeUpDown)
        .bg(p::topbar())
        .hover(|d| d.bg(p::accent()))
        .child(div().w(px(48.)).h(px(4.)).rounded_full().bg(p::muted()))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                if e.click_count == 2 {
                    s.bottom.preferred = None;
                    s.bottom.drag = None;
                } else {
                    s.bottom.drag = Some((e.position.y.as_f32(), height));
                }
                cx.stop_propagation();
                cx.notify();
            }),
        );
    let mut log = div()
        .id("console-lines")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&b.scroll)
        .px_3()
        .py_2()
        .bg(p::input());
    if !b.paused {
        let count = b.rows.iter().filter(|r| b.visible(r.1, &r.2)).count();
        if count > 0 {
            b.scroll.scroll_to_item(count - 1);
        }
    }
    let mut empty = true;
    for (t, l, m) in &b.rows {
        if !b.visible(*l, m) {
            continue;
        }
        empty = false;
        log = log.child(
            div()
                .flex()
                .gap_2()
                .py_1()
                .child(
                    div()
                        .w(px(72.))
                        .text_right()
                        .font_family(mono.clone())
                        .text_color(p::muted())
                        .child(t.clone()),
                )
                .child(div().text_color(l.color()).child(l.label()))
                .child(div().flex_1().min_w_0().child(m.clone())),
        );
    }
    if empty {
        log = log.child(if b.only {
            "当前没有警告或错误"
        } else {
            "暂无输出"
        });
    }
    div()
        .h(px(height))
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .text_size(px(11.))
        .line_height(relative(1.4))
        .bg(p::panel())
        .child(grip)
        .child(toolbar(b, cx))
        .child(log)
        .into_any_element()
}
#[cfg(test)]
#[::core::prelude::v1::test]
fn console_drag_preview_and_commit() {
    let mut b = Bottom::default();
    b.open = true;
    b.drag = Some((504., 240.));
    let rect = Some((0., 80., 960., 420.));
    b.drag_to(404., false);
    let clip = b.preview_cutout(rect, 400.).unwrap();
    assert_eq!((clip.y, clip.height, clip.width), (320., 100., 960.));
    b.drag_to(554., false);
    assert_eq!(b.preview_cutout(rect, 550.).unwrap().height, 0.);
    b.drag_to(564., true);
    assert_eq!(b.preferred, Some(180.));
    assert!(b.preview_cutout(rect, 560.).is_none());
    b.drag = Some((564., 180.));
    b.drag_to(690., true);
    assert!(!b.open && b.drag.is_none() && b.preferred == Some(180.));
}
#[cfg(test)]
#[::core::prelude::v1::test]
fn new_project_resets_log_but_not_layout() {
    let mut b = Bottom::default();
    b.open = true;
    b.begin("first".into());
    b.add(Level::Warn, "待处理");
    b.complete("结束", false);
    assert!(b.level == Level::Warn);
    b.begin("second".into());
    assert!(b.open && b.rows.len() == 1 && !b.warning);
}
