//! 舞台外围控制界面：GPUI 暗色面板（景别/运镜/动作/灯光/状态），视口区域由原生子窗口覆盖。

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use stage::{
    character::PerformanceCommand,
    show::{ShotSize, TrackingMode},
};

use super::{
    ShowApp,
    app::{LightParam, ViewportRect},
};

const TEXT_TITLE: f32 = 13.0;
const TEXT_ROW: f32 = 11.5;
const TEXT_DETAIL: f32 = 10.5;

fn top_bar(app: &ShowApp, cx: &Context<ShowApp>) -> AnyElement {
    let border = cx.theme().colors.border;
    let muted = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    let status = &app.status;
    let shot_label = ShotSize::parse(status.shot)
        .map(|s| s.label_zh())
        .unwrap_or("全身");
    let tracking_label = TrackingMode::parse(status.tracking)
        .map(|t| t.label_zh())
        .unwrap_or("跟随");
    div()
        .flex()
        .items_center()
        .h(px(44.))
        .px_3()
        .gap_3()
        .flex_shrink_0()
        .border_b_1()
        .border_color(border)
        .child(
            div()
                .text_size(px(TEXT_TITLE))
                .font_weight(FontWeight::BOLD)
                .text_color(foreground)
                .child("数字人舞台 · Stage Show"),
        )
        .child(
            div()
                .text_size(px(TEXT_ROW))
                .text_color(muted)
                .child(format!(
                    "景别 {} · 运镜 {} · 动作 {}",
                    shot_label, tracking_label, status.activity_label
                )),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(px(TEXT_DETAIL))
                .text_color(muted)
                .child(format!("演示：{}", app.demo_label())),
        )
        .child(
            div()
                .text_size(px(TEXT_DETAIL))
                .text_color(muted)
                .child(format!(
                    "{:.1} FPS · 本帧 {:.2} ms · 呈现 {} 帧",
                    app.fps, app.last_total_ms, app.presented_frames
                )),
        )
        .into_any_element()
}

fn section_title(title: &str, cx: &Context<ShowApp>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    div()
        .text_size(px(TEXT_DETAIL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .mb_1()
        .child(title.to_string())
        .into_any_element()
}

fn action_button(
    id: &str,
    label: impl Into<String>,
    active: bool,
    cx: &mut Context<ShowApp>,
    on_click: impl Fn(&mut ShowApp, &mut Context<ShowApp>) + 'static,
) -> AnyElement {
    let accent = cx.theme().colors.accent;
    let accent_fg = cx.theme().colors.accent_foreground;
    let input = cx.theme().colors.input;
    let border = cx.theme().colors.border;
    let foreground = cx.theme().colors.foreground;
    let hover_bg = cx.theme().colors.list_hover;
    let (bg, border_color, fg, hover) = if active {
        (accent, accent, accent_fg, accent)
    } else {
        (input, border, foreground, hover_bg)
    };
    let label: String = label.into();
    div()
        .id(id.to_string())
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .h(px(24.))
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(border_color)
        .bg(bg)
        .text_size(px(TEXT_ROW))
        .text_color(fg)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                on_click(this, cx);
                cx.notify();
            }),
        )
        .child(label)
        .into_any_element()
}

fn mini_button(
    id: String,
    label: &'static str,
    cx: &mut Context<ShowApp>,
    on_click: impl Fn(&mut ShowApp, &mut Context<ShowApp>) + 'static,
) -> AnyElement {
    let input = cx.theme().colors.input;
    let border = cx.theme().colors.border;
    let foreground = cx.theme().colors.foreground;
    let hover_bg = cx.theme().colors.list_hover;
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(22.))
        .h(px(20.))
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(input)
        .text_size(px(TEXT_ROW))
        .text_color(foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                on_click(this, cx);
                cx.notify();
            }),
        )
        .child(label)
        .into_any_element()
}

fn stepper_row(
    label: &str,
    value: String,
    param: LightParam,
    cx: &mut Context<ShowApp>,
) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    let dec = mini_button(format!("{label}-dec"), "−", cx, move |this, _| {
        this.adjust_lighting(param, -1.0);
    });
    let inc = mini_button(format!("{label}-inc"), "+", cx, move |this, _| {
        this.adjust_lighting(param, 1.0);
    });
    div()
        .flex()
        .items_center()
        .h(px(22.))
        .gap_1()
        .child(
            div()
                .flex_1()
                .text_size(px(TEXT_ROW))
                .text_color(muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .w(px(54.))
                .flex()
                .justify_end()
                .text_size(px(TEXT_ROW))
                .text_color(foreground)
                .child(value),
        )
        .child(dec)
        .child(inc)
        .into_any_element()
}

fn controls_panel(app: &ShowApp, cx: &mut Context<ShowApp>) -> AnyElement {
    let background = cx.theme().colors.background;
    let border = cx.theme().colors.border;
    let muted = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    let danger = cx.theme().colors.danger;
    let shot_now = app.current_shot();
    let tracking_now = app.current_tracking();
    let orbit_speed = app.orbit_speed();
    let lighting = app.current_lighting();
    let activity = app.status.activity;

    let mut shot_row = div().flex().gap_1().mb_1();
    for shot in ShotSize::ALL {
        shot_row = shot_row.child(action_button(
            &format!("shot-{}", shot.code()),
            shot.label_zh(),
            shot == shot_now,
            cx,
            move |this, _| this.choose_shot(shot),
        ));
    }

    let tracking_row = div()
        .flex()
        .gap_1()
        .mb_1()
        .child(action_button(
            "tracking-follow",
            "跟随",
            tracking_now == TrackingMode::Follow,
            cx,
            |this, _| this.choose_tracking(TrackingMode::Follow),
        ))
        .child(action_button(
            "tracking-orbit",
            "环绕",
            tracking_now == TrackingMode::Orbit,
            cx,
            |this, _| this.choose_tracking(TrackingMode::Orbit),
        ));

    let orbit_dec = mini_button("orbit-speed-dec".into(), "−", cx, |this, _| {
        this.step_orbit_speed(-1.0);
    });
    let orbit_inc = mini_button("orbit-speed-inc".into(), "+", cx, |this, _| {
        this.step_orbit_speed(1.0);
    });
    let orbit_row = div()
        .flex()
        .items_center()
        .h(px(22.))
        .gap_1()
        .mb_1()
        .child(
            div()
                .flex_1()
                .text_size(px(TEXT_ROW))
                .text_color(muted)
                .child("环绕速度"),
        )
        .child(
            div()
                .w(px(54.))
                .flex()
                .justify_end()
                .text_size(px(TEXT_ROW))
                .text_color(foreground)
                .child(format!("{orbit_speed:.0}°/s")),
        )
        .child(orbit_dec)
        .child(orbit_inc);

    let pause_label = if app.orbit_paused {
        "继续环绕"
    } else {
        "暂停环绕"
    };
    let orbit_buttons = div()
        .flex()
        .gap_1()
        .child(action_button(
            "orbit-pause",
            pause_label,
            app.orbit_paused,
            cx,
            |this, _| this.toggle_orbit_pause(),
        ))
        .child(action_button(
            "view-reset",
            "复位视角",
            false,
            cx,
            |this, _| this.reset_view(),
        ));

    let command_button =
        |cmd: PerformanceCommand, active_code: &'static str, cx: &mut Context<ShowApp>| {
            action_button(
                &format!("action-{}", cmd.code()),
                cmd.label_zh(),
                activity == active_code,
                cx,
                move |this, _| this.command_action(cmd),
            )
        };
    let action_row1 = div()
        .flex()
        .gap_1()
        .mb_1()
        .child(command_button(PerformanceCommand::Idle, "idle", cx))
        .child(command_button(PerformanceCommand::Walk, "walking", cx))
        .child(command_button(PerformanceCommand::Stop, "stopping", cx));
    let action_row2 = div()
        .flex()
        .gap_1()
        .child(command_button(PerformanceCommand::Turn, "turning", cx))
        .child(command_button(PerformanceCommand::Wave, "waving", cx))
        .child(action_button(
            "character-reset",
            "复位人物",
            false,
            cx,
            |this, _| this.reset_character(),
        ));

    let light_row = div()
        .flex()
        .gap_1()
        .mb_1()
        .child(action_button(
            "key-toggle",
            if lighting.key_enabled {
                "聚光灯：开"
            } else {
                "聚光灯：关"
            },
            lighting.key_enabled,
            cx,
            |this, _| this.toggle_key_light(),
        ))
        .child(action_button(
            "fill-toggle",
            if lighting.fill_enabled {
                "补光：开"
            } else {
                "补光：关"
            },
            lighting.fill_enabled,
            cx,
            |this, _| this.toggle_fill_light(),
        ));

    let light_steppers = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(stepper_row(
            "聚光强度",
            format!("{:.2}", lighting.key_intensity),
            LightParam::KeyIntensity,
            cx,
        ))
        .child(stepper_row(
            "聚光角度",
            format!("{:.0}°", lighting.key_angle_deg),
            LightParam::KeyAngle,
            cx,
        ))
        .child(stepper_row(
            "聚光方位（相对人物）",
            format!("{:.0}°", lighting.key_azimuth_deg),
            LightParam::KeyAzimuth,
            cx,
        ))
        .child(stepper_row(
            "聚光高度",
            format!("{:.0}°", lighting.key_elevation_deg),
            LightParam::KeyElevation,
            cx,
        ))
        .child(stepper_row(
            "补光强度",
            format!("{:.2}", lighting.fill_intensity),
            LightParam::FillIntensity,
            cx,
        ))
        .child(stepper_row(
            "补光方位",
            format!("{:.0}°", lighting.fill_azimuth_deg),
            LightParam::FillAzimuth,
            cx,
        ))
        .child(stepper_row(
            "环境光",
            format!("{:.2}", lighting.ambient_intensity),
            LightParam::Ambient,
            cx,
        ))
        .child(stepper_row(
            "背景亮度",
            format!("{:.2}", lighting.background_intensity),
            LightParam::Background,
            cx,
        ))
        .child(div().flex().mt_1().child(action_button(
            "light-reset",
            "恢复默认灯光",
            false,
            cx,
            |this, _| this.reset_lighting(),
        )));

    let status = &app.status;
    let status_lines = [
        format!(
            "动作：{} · 挥手波幅 {:.2} · 步态权重 {:.2}",
            status.activity_label, status.wave_amount, status.walk_weight
        ),
        format!(
            "相机：距离 {:.2}m · 方位 {:.1}° · 俯仰 {:.1}°",
            status.distance, status.azimuth, status.pitch
        ),
        format!(
            "人物：x {:.2}m z {:.2}m · 朝向 {:.0}°",
            status.root_x, status.root_z, status.heading_deg
        ),
        format!(
            "设备：{} · {}（驱动 {}）",
            app.gpu_name, app.gpu_backend, app.gpu_driver
        ),
        format!("角色：{}", app.character_line),
        format!(
            "交换链：{} · wgpu 直接呈现（交互不读回整帧）",
            if app.surface_format.is_empty() {
                "建立中"
            } else {
                app.surface_format.as_str()
            }
        ),
        "视口：左键拖动转向/俯仰 · 滚轮缩放".to_string(),
        "按键：1-4 景别 · Q/W 运镜 · I/G/S/T/H 动作 · R 复位".to_string(),
    ];
    let mut status_box = div().flex().flex_col().gap_1();
    for line in status_lines {
        status_box = status_box.child(
            div()
                .text_size(px(TEXT_DETAIL))
                .text_color(muted)
                .child(line),
        );
    }
    let error_box = app
        .init_error
        .clone()
        .or_else(|| app.viewport_error.clone())
        .map(|error| {
            div()
                .mt_1()
                .text_size(px(TEXT_DETAIL))
                .text_color(danger)
                .child(format!("错误：{error}"))
                .into_any_element()
        });

    let mut content = div()
        .id("controls-content")
        .flex()
        .flex_col()
        .gap_1()
        .child(section_title("景别（1-4）", cx))
        .child(shot_row)
        .child(section_title("运镜（Q 跟随 / W 环绕）", cx))
        .child(tracking_row)
        .child(orbit_row)
        .child(orbit_buttons)
        .child(section_title("动作", cx))
        .child(action_row1)
        .child(action_row2)
        .child(section_title("灯光", cx))
        .child(light_row)
        .child(light_steppers)
        .child(section_title("状态", cx))
        .child(status_box);
    if let Some(error) = error_box {
        content = content.child(error);
    }
    div()
        .id("controls-scroll")
        .w(px(340.))
        .flex_shrink_0()
        .h_full()
        .p_3()
        .bg(background)
        .border_l_1()
        .border_color(border)
        .overflow_y_scroll()
        .child(content)
        .into_any_element()
}

impl Render for ShowApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_initialized {
            self.focus.focus(window, cx);
            self.focus_initialized = true;
        }
        self.scale = window.scale_factor().max(0.01);

        let background = cx.theme().colors.background;
        let foreground = cx.theme().colors.foreground;
        let danger = cx.theme().colors.danger;

        let rect_store = Rc::clone(&self.viewport_rect);
        let probe = canvas(
            move |bounds, _, _| {
                let rect = ViewportRect {
                    x: bounds.origin.x.as_f32(),
                    y: bounds.origin.y.as_f32(),
                    w: bounds.size.width.as_f32(),
                    h: bounds.size.height.as_f32(),
                };
                *rect_store.borrow_mut() = Some(rect);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element();

        let viewport_body: AnyElement = match (&self.init_error, &self.viewport_error) {
            (Some(error), _) | (None, Some(error)) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_size(px(TEXT_ROW))
                .text_color(danger)
                .child(format!("舞台视口不可用：{error}"))
                .into_any_element(),
            _ => div()
                .relative()
                .size_full()
                .bg(rgb(0x05070b))
                .child(probe)
                .into_any_element(),
        };

        let top = top_bar(self, cx);
        let panel = controls_panel(self, cx);

        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .text_size(px(TEXT_ROW))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let mods = &event.keystroke.modifiers;
                if mods.control || mods.platform || mods.alt {
                    return;
                }
                let name = event.keystroke.key.to_ascii_lowercase();
                if !matches!(
                    name.as_str(),
                    "1" | "2" | "3" | "4" | "q" | "w" | "i" | "g" | "s" | "t" | "h" | "r"
                ) {
                    return;
                }
                this.handle_key(&name);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(top)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(rgb(0x05070b))
                            .child(viewport_body),
                    )
                    .child(panel),
            )
    }
}
