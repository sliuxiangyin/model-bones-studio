use gpui_kit::component::ActiveTheme;
use gpui_kit::component::{
    Theme, ThemeMode,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::Duration;

fn near_chat_bottom(max_y: Pixels, offset_y: Pixels) -> bool {
    // GPUI 的纵向偏移从顶部的 0 变化到底部的 -max_y。
    max_y + offset_y < px(24.)
}

#[cfg(test)]
mod tests {
    use super::{near_chat_bottom, px};

    #[test]
    fn chat_follows_growing_history_unless_scrolled_up() {
        assert!(near_chat_bottom(px(0.), px(0.)));
        for max in [100., 250., 600.] {
            assert!(near_chat_bottom(px(max), px(-max)));
            assert!(near_chat_bottom(px(max), px(23. - max)));
            assert!(!near_chat_bottom(px(max), px(24. - max)));
            assert!(!near_chat_bottom(px(max), px(0.)));
        }
    }
}

impl Render for Studio {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        let mono = cx.theme().mono_font_family.clone();
        use turn_manager::{asr::AsrModel, voice::config::AsrLanguageMode as Language};
        let s = &self.s;
        let row = || div().flex().items_center().gap_2();
        let col = || div().flex().flex_col().gap_3();
        let card = || {
            col()
                .p_4()
                .bg(c.popover)
                .border_1()
                .border_color(c.border)
                .rounded_lg()
        };
        let label = |text: &'static str| div().text_xs().text_color(c.muted_foreground).child(text);
        let btn = |key: &'static str| {
            div()
                .id(key)
                .cursor_pointer()
                .text_sm()
                .px_3()
                .py_2()
                .rounded_md()
                .bg(c.accent)
                .text_color(c.accent_foreground)
                .hover(move |v| v.bg(c.primary).text_color(c.primary_foreground))
                .child(key)
        };
        let command = |label: &'static str, cmd: Cmd| {
            btn(label).on_click(cx.listener(move |view, _, _, _| view.engine.send(cmd.clone())))
        };
        let val = |v: &str| {
            div().text_sm().child(if v.is_empty() {
                "—".to_owned()
            } else {
                v.to_owned()
            })
        };
        let bar = |p: f32, color: Hsla| {
            div()
                .h_2()
                .rounded_full()
                .overflow_hidden()
                .bg(c.border)
                .child(
                    div()
                        .h_full()
                        .w(relative(p.clamp(0., 1.)))
                        .bg(color)
                        .rounded_full(),
                )
        };
        let p = s.progress;
        let metric = |name: &'static str, n: usize, color: Hsla| {
            row()
                .child(div().w_16().child(label(name)))
                .child(
                    div()
                        .flex_1()
                        .child(bar(n as f32 / p.generated.max(1) as f32, color)),
                )
                .child(
                    div()
                        .w_12()
                        .text_right()
                        .text_sm()
                        .font_family(mono.clone())
                        .child(n.to_string()),
                )
        };
        let header = row()
            .justify_between()
            .child(
                row()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("话轮调试器"),
                    )
                    .child(label("TURN STUDIO")),
            )
            .child(
                row()
                    .child(
                        div()
                            .text_sm()
                            .text_color(if s.ready { c.success } else { c.warning })
                            .child(s.status.clone()),
                    )
                    .child(div().text_sm().child(format!("{}型", lab::LABELS[s.index])))
                    .child(
                        btn(if self.tuning {
                            "返回事件"
                        } else {
                            "人格策略"
                        })
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.inspect = false;
                            v.tuning = !v.tuning;
                            cx.notify()
                        })),
                    )
                    .child(
                        btn(if self.inspect {
                            "返回对话"
                        } else {
                            "上下文"
                        })
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.tuning = false;
                            v.inspect = !v.inspect;
                            cx.notify()
                        })),
                    )
                    .child(command("重置会话", Cmd::Reset))
                    .when(s.llm_real || s.llm_note.is_empty(), |v| {
                        v.child(command(
                            if s.llm_real { "切换模拟回复" } else { "切换真实大模型" },
                            Cmd::LlmToggle(!s.llm_real),
                        ))
                    }),
            );
        // 仅当用户停在底部附近时才自动跟随新消息；向上翻看历史时不被拉回。
        if near_chat_bottom(self.scroll.max_offset().y, self.scroll.offset().y) {
            self.scroll.scroll_to_bottom();
        }
        let tag = |t: String| div().text_xs().text_color(c.muted_foreground).child(t);
        let chat: Vec<(turn_manager::TurnRecord, turn_manager::Exchange)> =
            s.archive.iter().rev().cloned().collect();
        let conversation = card()
            .flex_1()
            .min_h_0()
            .child(
                row()
                    .justify_between()
                    .child(tag(format!("聊天记录   /   {}   ·   模拟播放", s.llm_name)))
                    .child(
                        div()
                            .text_color(c.success)
                            .text_sm()
                            .child(format!("#{}    {}", s.turn, s.state)),
                    ),
            )
            .when(!s.llm_note.is_empty(), |v| {
                v.child(div().text_xs().text_color(c.warning).child(s.llm_note.clone()))
            })
            .child(
                div()
                    .id("conversation")
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0()
                    .child(
                        col()
                            .gap_2()
                            .when(chat.is_empty(), |v| {
                                v.child(label("点击「麦克风」说话，或输入文字后按 Enter 发送。"))
                            })
                            .children(chat.iter().map(|(r, h)| {
                                use turn_manager::ReplyStatus::*;
                                let (status, placeholder) = match r.status {
                                    Streaming => ("生成与播放中", "（等待数字人开口…）"),
                                    Completed => ("已播完", "（本轮没有播出内容）"),
                                    Interrupted => ("被打断 · 保留已播内容", "（尚未播出即被打断）"),
                                    Unplayed => ("未播出", "（未播出）"),
                                };
                                col()
                                    .gap_1()
                                    .child(tag(format!("用户  A   ·   #{}", r.id)))
                                    .child(div().text_sm().child(h.user.clone()))
                                    .child(
                                        row()
                                            .justify_between()
                                            .child(tag("数字人  B   ·   实际已播".into()))
                                            .child(tag(status.to_owned())),
                                    )
                                    .child(div().text_sm().child(if h.heard.is_empty() {
                                        placeholder.to_owned()
                                    } else {
                                        h.heard.clone()
                                    }))
                            })),
                    ),
            );
        let input = card()
            .child(
                row().flex_wrap().children(
                    ["文字", "中间片段 95%", "终稿 95%", "低置信 35%"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, t)| {
                            btn(t)
                                .when(self.mode == i, |b| {
                                    b.bg(c.primary).text_color(c.primary_foreground)
                                })
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.mode = i;
                                    cx.notify()
                                }))
                        }),
                ),
            )
            .child(
                row()
                    .child(div().flex_1().child(Input::new(&self.field)))
                    .child(
                        btn("发送")
                            .bg(c.primary)
                            .text_color(c.primary_foreground)
                            .on_click(cx.listener(|v, _, w, cx| v.send(w, cx))),
                    )
                    .child(
                        btn(if s.mic_active { "停止语音" } else { "麦克风" })
                            .when(s.mic_active, |b| {
                                b.bg(c.danger).text_color(c.background)
                            })
                            .on_click(cx.listener(|v, _, _, _| v.engine.send(Cmd::MicToggle))),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .child(label("语音"))
                    .when(!s.mic_active, |r| {
                        r.children([Language::Auto, Language::ChineseFirst, Language::ChineseOnly]
                            .into_iter().map(|mode| {
                                btn(mode.label())
                                    .when(s.language == mode, |b| b.bg(c.primary).text_color(c.primary_foreground))
                                    .on_click(cx.listener(move |v, _, _, _| v.engine.send(Cmd::SetLanguage(mode))))
                            }))
                    })
                    .when(s.mic_active, |r| r.child(label(s.language.label())))
                    .child(label("模型"))
                    .when(!s.mic_active, |r| {
                        r.children([AsrModel::VoxNexus, AsrModel::ZipformerZh]
                            .into_iter().map(|model| {
                                btn(model.label())
                                    .when(s.asr_model == model, |b| b.bg(c.accent).text_color(c.background))
                                    .on_click(cx.listener(move |v, _, _, _| v.engine.send(Cmd::SetAsrModel(model))))
                            }))
                    })
                    .when(s.mic_active, |r| r.child(label(s.asr_model.label())))
                    .child(div().text_xs().child(s.mic_status.clone()))
                    .when(!s.vad_name.is_empty(), |r| {
                        r.child(
                            div()
                                .text_xs()
                                .text_color(if s.vad_active { c.accent } else { c.muted_foreground })
                                .child(if s.vad_active { "● 人声" } else { "○ 静音" }),
                        )
                    }),
            )
            .child(
                row()
                    .flex_wrap()
                    .child(label("快捷测试"))
                    .children(
                        [
                            ("完整句", "请问明天的天气怎么样"),
                            ("附和", "嗯"),
                            ("打断", "等一下"),
                            ("挑衅", "你胡说"),
                        ]
                        .into_iter()
                        .map(|(a, b)| command(a, Cmd::Say(b.into(), Fragment::Text))),
                    )
                    .child(command("重判草稿", Cmd::Resume)),
            );
        let log =
            card()
                .h(px(208.))
                .child(
                    row()
                        .flex_wrap()
                        .child(label("重放测试"))
                        .child(command("连续插话", Cmd::Scenario(0)))
                        .child(command("争论", Cmd::Scenario(1)))
                        .child(command("识别抖动", Cmd::Scenario(2)))
                        .child(command("思考补充", Cmd::Scenario(3)))
                        .child(command("沉默追问", Cmd::Scenario(4)))
                        .child(command("停止重放", Cmd::Cancel)),
                )
                .child(label("决策时间轴   /   最新在上 · 重放将开始新会话"))
                .child(
                    div().id("log").overflow_y_scroll().flex_1().child(
                        col()
                            .when(s.events.is_empty(), |v| {
                                v.child(label(
                                    "点击「完整句」发起对话，播放中点击「附和」或「打断」。",
                                ))
                            })
                            .children(s.events.iter().map(|x| {
                                div().text_sm().font_family(mono.clone()).child(x.clone())
                            })),
                    ),
                );
        use engine::Edit;
        let adjust = |id: usize, title: &'static str, edit: Edit| {
            div()
                .id(("adjust", id))
                .cursor_pointer()
                .text_sm()
                .bg(c.accent)
                .rounded_md()
                .child(title)
                .px_2()
                .py_1()
                .on_click(cx.listener(move |v, _, _, _| v.engine.send(Cmd::Tune(edit))))
        };
        let strategy = card().flex_1().min_h_0().child(
            div().id("strategy").overflow_y_scroll().flex_1().child(
                col()
                    .gap_2()
                    .child(
                        row()
                            .flex_wrap()
                            .children(turn_manager::NAMES.into_iter().enumerate().map(
                                |(i, name)| {
                                    command(name, Cmd::Tune(Edit::Select(i)))
                                        .when(i == s.index, |b| {
                                            b.bg(c.primary).text_color(c.primary_foreground)
                                        })
                                },
                            ))
                            .child(command("恢复预设", Cmd::Tune(Edit::Restore))),
                    )
                    .child(
                        row()
                            .child(div().w_16().child(label("意图")))
                            .child(div().w_32().child(label("主动抢话")))
                            .child(div().w_32().child(label("拒绝让出")))
                            .child(label("倾听 / 让出")),
                    )
                    .children(turn_manager::ROWS.into_iter().enumerate().map(|(i, name)| {
                        let rates = s.policy.matrix[i];
                        row()
                            .child(div().w_16().text_sm().child(name))
                            .children(rates.into_iter().enumerate().map(|(j, n)| {
                                let id = 4 * i + 2 * j;
                                row()
                                    .w_32()
                                    .child(adjust(id, "−", Edit::Rate(i, j, -5)))
                                    .child(
                                        div()
                                            .w_12()
                                            .text_sm()
                                            .text_right()
                                            .font_family(mono.clone())
                                            .child(format!("{n}%")),
                                    )
                                    .child(adjust(id + 1, "+", Edit::Rate(i, j, 5)))
                            }))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(c.muted_foreground)
                                    .font_family(mono.clone())
                                    .child(format!("{}% / {}%", 100 - rates[0], 100 - rates[1])),
                            )
                    }))
                    .child(
                        row()
                            .flex_wrap()
                            .child(label("冷却时间"))
                            .child(adjust(20, "−", Edit::Cool(-250)))
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(mono.clone())
                                    .child(format!("{} ms", s.policy.cooldown)),
                            )
                            .child(adjust(21, "+", Edit::Cool(250)))
                            .child(command(
                                if s.policy.review {
                                    "缓存 → 待续草稿"
                                } else {
                                    "缓存 → 忽略"
                                },
                                Cmd::Tune(Edit::Review),
                            )),
                    )
                    .child(
                        row()
                            .flex_wrap()
                            .children((6..9).map(|i| {
                                command(lab::LABELS[i], Cmd::Tune(Edit::Select(i)))
                                    .when(s.index == i, |b| {
                                        b.bg(c.primary).text_color(c.primary_foreground)
                                    })
                            }))
                            .child(command("复制到 A", Cmd::Copy(6)))
                            .child(command("复制到 B", Cmd::Copy(7)))
                            .child(command("复制到 C", Cmd::Copy(8))),
                    )
                    .child(
                        row()
                            .flex_wrap()
                            .child(command("保存到本地", Cmd::Save))
                            .child(command("重新加载", Cmd::Load))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .child(s.notice.clone()),
                            ),
                    )
                    .child(label("模拟流速  /  首字延迟在下一轮生效，速度可实时调整"))
                    .child(
                        row().flex_wrap().children(
                            ["首字 ms", "生成 字/秒", "播放 字/秒"]
                                .into_iter()
                                .enumerate()
                                .map(|(i, k)| {
                                    let step = [50, 5, 1][i];
                                    let change = |j: usize, t: &'static str, d: i64| {
                                        div()
                                            .id(("speed", j))
                                            .bg(c.accent)
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .cursor_pointer()
                                            .child(t)
                                            .on_click(cx.listener(move |v, _, _, _| {
                                                v.engine.send(Cmd::Speed(i, d))
                                            }))
                                    };
                                    row()
                                        .child(label(k))
                                        .child(change(2 * i, "−", -step))
                                        .child(
                                            div()
                                                .font_family(mono.clone())
                                                .text_sm()
                                                .child(s.speed[i].to_string()),
                                        )
                                        .child(change(2 * i + 1, "+", step))
                                }),
                        ),
                    )
                    .child(label(
                        "复制会替换目标槽的临时内容；保存写入全部配置，不含对话。",
                    )),
            ),
        );
        let decision = card()
            .child(
                row().justify_between().child(label("最近决策")).child(
                    div()
                        .text_sm()
                        .font_family(mono.clone())
                        .child(format!("{:.1} ms", s.ms)),
                ),
            )
            .child(
                div()
                    .text_2xl()
                    .text_color(c.primary)
                    .child(if s.action.is_empty() {
                        "等待输入".into()
                    } else {
                        s.action.clone()
                    }),
            )
            .child(val(&s.reason))
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child(s.detail.clone()),
            )
            .child(
                row().justify_between().child(label("语义结束概率")).child(
                    div()
                        .font_family(mono.clone())
                        .text_sm()
                        .child(s.prob.map_or_else(
                            || {
                                if s.action.is_empty() {
                                    "—".into()
                                } else {
                                    "未使用模型".into()
                                }
                            },
                            |v| format!("{:.1}%", 100. * v),
                        )),
                ),
            )
            .child(bar(s.prob.unwrap_or(0.), c.primary));
        let playback = card()
            .child(label("流式进度   /   字符"))
            .child(metric("已生成", p.generated, c.primary))
            .child(metric("已合成", p.synthesized, c.warning))
            .child(metric("已播放", p.played, c.success));
        let cache = card().flex_1().min_h_0().child(
            div().id("cache").flex_1().overflow_y_scroll().child(
                col()
                    .child(label("待续输入"))
                    .child(val(&s.draft))
                    .child(label("插话缓存   /   不进入当前回复"))
                    .child(val(&s.cache)),
            ),
        );
        col()
            .size_full()
            .p_4()
            .bg(c.background)
            .text_color(c.foreground)
            .child(header)
            .child(
                div()
                    .flex()
                    .gap_3()
                    .flex_1()
                    .min_h_0()
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .when(self.inspect, |v| {
                                let [a, b] = s.policy.matrix[0];
                                let [x, y] = s.rates;
                                let panel = col()
                                    .child(
                                        row()
                                            .flex_wrap()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_color(c.primary)
                                                    .child(format!("紧张度  {}/4", s.tension)),
                                            )
                                            .child(val(&format!(
                                                "对抗 · 抢话 {a} → {x}%   拒让 {b} → {y}%"
                                            )))
                                            .child(command(
                                                if s.auto {
                                                    "自动补答 · 开"
                                                } else {
                                                    "自动补答 · 关"
                                                },
                                                Cmd::ToggleAuto,
                                            )),
                                    )
                                    .child(label(if !s.policy.review {
                                        "人格策略已关闭缓存复查，播放完成后忽略插话。"
                                    } else if s.auto {
                                        "播放完成后补答缓存问题，其余内容转草稿。"
                                    } else {
                                        "播放完成后保留草稿，点击重判可继续。"
                                    }))
                                    .child(label("最近一次模拟请求   /   SYSTEM 与控制指令"));
                                let panel = if let Some(r) = &s.request {
                                    panel
                                        .child(val(&r.system))
                                        .child(label("HISTORY   /   仅已播内容，最多 12 轮"))
                                        .when(r.history.is_empty(), |el| {
                                            el.child(val("首轮，无历史"))
                                        })
                                        .children(r.history.iter().map(|h| {
                                            col().child(val(&format!("用户    {}", h.user))).when(
                                                !h.heard.is_empty(),
                                                |el| {
                                                    el.child(val(&format!("数字人    {}", h.heard)))
                                                },
                                            )
                                        }))
                                        .child(label("USER   /   本轮触发消息"))
                                        .child(div().text_color(c.success).child(r.trigger.clone()))
                                } else {
                                    panel.child(val("发送一句话后可查看实际请求。"))
                                };
                                let panel = panel
                                    .child(label("会话记录   /   最新在上 · 生成、合成、已播字数"))
                                    .children(s.archive.iter().map(|(r, h)| {
                                        use turn_manager::ReplyStatus::*;
                                        let status = match r.status {
                                            Streaming => "进行中",
                                            Completed => "完成",
                                            Interrupted => "中断",
                                            Unplayed => "未播",
                                        };
                                        let p = r.progress;
                                        div()
                                            .bg(c.background)
                                            .rounded_md()
                                            .p_3()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_family(mono.clone())
                                                    .text_color(c.muted_foreground)
                                                    .child(format!(
                                                        "#{}   {status} · {}     {} / {} / {}",
                                                        r.id,
                                                        r.reason,
                                                        p.generated,
                                                        p.synthesized,
                                                        p.played
                                                    )),
                                            )
                                            .child(val(&h.user))
                                            .child(val(&h.heard))
                                    }));
                                v.child(
                                    card().min_h_0().flex_1().child(
                                        div()
                                            .id("requests")
                                            .overflow_y_scroll()
                                            .flex_1()
                                            .child(panel),
                                    ),
                                )
                            })
                            .when(!self.tuning && !self.inspect, |v| v.child(conversation))
                            .when(!self.tuning, |v| v.child(input))
                            .when(self.tuning, |v| v.child(strategy))
                            .when(!self.tuning && !self.inspect, |v| v.child(log)),
                    )
                    .child(
                        col()
                            .w(px(312.))
                            .child(decision)
                            .child(playback)
                            .child(cache),
                    ),
            )
    }
}
use engine::{Cmd, Snapshot};
use turn_manager::Input as Fragment;
mod engine;
mod lab;
use engine::Engine;

struct Studio {
    field: Entity<InputState>,
    engine: Engine,
    s: Snapshot,
    mode: usize,
    tuning: bool,
    inspect: bool,
    scroll: ScrollHandle,
}
impl Studio {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入一段话，按 Enter 发送"));
        cx.subscribe_in(&field, window, |this, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.send(w, cx)
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(32))
                    .await;
                if this
                    .update(cx, |view, cx| {
                        if let Some(s) = view.engine.read() {
                            view.s = s;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let engine = Engine::new();
        if std::env::args().any(|a| a == "--policy") {
            engine.send(Cmd::Tune(engine::Edit::Select(4)));
        }
        if std::env::args().any(|a| a == "--idle-demo") {
            engine.send(Cmd::Scenario(4));
        } else if std::env::args().any(|a| a == "--think-demo") {
            engine.send(Cmd::Speed(0, 3000));
            engine.send(Cmd::Scenario(3));
        } else if std::env::args().any(|a| a == "--demo") {
            engine.send(Cmd::Say("我今天想去".into(), Fragment::Partial(0.95)));
            engine.send(Cmd::Say("我今天想去北京旅游".into(), Fragment::Final(0.95)));
            engine.send(Cmd::Say("嗯".into(), Fragment::Text));
        }
        Self {
            field,
            engine,
            s: Snapshot {
                status: "加载中文模型…".into(),
                ..Default::default()
            },
            mode: 0,
            inspect: std::env::args().any(|a| a == "--context"),
            tuning: std::env::args().any(|a| a == "--policy")
                && !std::env::args().any(|a| a == "--context"),
            scroll: ScrollHandle::new(),
        }
    }
    fn send(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let text = self.field.read(cx).value().to_string();
        if text.trim().is_empty() || !self.s.ready {
            return;
        }
        self.engine.send(Cmd::Say(
            text,
            [
                Fragment::Text,
                Fragment::Partial(0.95),
                Fragment::Final(0.95),
                Fragment::Partial(0.35),
            ][self.mode],
        ));
        self.field.update(cx, |i, cx| i.set_value("", w, cx));
    }
}
fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let options = WindowOptions {
            window_min_size: Some(size(px(896.), px(592.))),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1060.), px(680.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("Turn Studio — 话轮调试器".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        open_window(options, cx, |window, cx| {
            cx.new(|cx| Studio::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}
