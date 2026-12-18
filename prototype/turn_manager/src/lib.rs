//! Single-owner turn state machine. Time is monotonic milliseconds.
use anyhow::{ensure, Result};
use serde::Deserialize;
mod context;
pub use context::{LlmRequest, ReplyStatus, TurnRecord};
pub mod asr;
pub mod audio;
pub mod vad;
pub mod voice;
#[cfg(feature = "llm-siliconflow")]
pub mod llm;
mod manager;
mod policy;
pub use manager::*;
pub use policy::*;

pub fn pause_ms(c: char) -> u64 {
    match c {
        '，' | ',' | '、' | '：' | ';' | '；' => 100,
        '。' | '？' | '！' | '?' | '!' | '…' => 220,
        _ => 0,
    }
}

pub struct MockDecision;
impl Decider for MockDecision {
    fn predict(&mut self, speaking: bool, _: &[Exchange], user: &str) -> Result<Prediction> {
        Ok(Prediction {
            keep: if speaking {
                keywords(user) == Intent::Backchannel
            } else {
                user.ends_with(['，', ',', '…'])
            },
            confidence: 1.0,
        })
    }
}
impl<T: Decider + ?Sized> Decider for Box<T> {
    fn predict(&mut self, s: bool, h: &[Exchange], u: &str) -> Result<Prediction> {
        (**self).predict(s, h, u)
    }
}
#[cfg(feature = "onnx")]
pub mod firered;

/// Speaking path: only standalone acknowledgements let playback continue.
pub fn keep_speaking(text: &str) -> bool {
    let s = text.trim_matches(|c: char| c.is_whitespace() || "。，！、,.!~～".contains(c));
    matches!(
        s,
        "嗯" | "嗯嗯"
            | "哦"
            | "噢"
            | "对"
            | "对的"
            | "对对"
            | "对对对"
            | "是的"
            | "好的"
            | "好"
            | "然后呢"
            | "继续"
            | "你继续"
            | "你继续说"
            | "我在听"
            | "没错"
    )
}
pub fn explicit_stop(text: &str) -> bool {
    [
        "别说了",
        "先别说",
        "停一下",
        "等一下",
        "先停",
        "暂停",
        "让我说",
        "停下",
    ]
    .iter()
    .any(|w| text.contains(w))
        || text.trim_matches(|c: char| c.is_whitespace() || "。，！,.!".contains(c)) == "停"
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Listening,
    Thinking,
    Speaking,
    Refusing,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Listen,
    Hold,
    Respond,
    Interrupt,
    Yield,
    Refuse,
}
#[derive(Debug, Clone, Copy)]
pub struct Prediction {
    pub keep: bool,
    pub confidence: f32,
}
#[derive(Debug, Clone)]
pub struct Exchange {
    pub user: String,
    pub heard: String,
}
pub trait Decider {
    // Non-keep means start when listening, stop when speaking.
    fn predict(&mut self, speaking: bool, history: &[Exchange], user: &str) -> Result<Prediction>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Competitive,
    Backchannel,
    Question,
    Correction,
    Stop,
    Other,
}
pub fn keywords(s: &str) -> Intent {
    if explicit_stop(s) {
        return Intent::Stop;
    }
    if keep_speaking(s) {
        return Intent::Backchannel;
    }
    if ["你是世界上最傻的人", "你真蠢", "你懂什么", "你胡说"]
        .iter()
        .any(|w| s.contains(w))
    {
        Intent::Competitive
    } else if ["不是这个意思", "不对", "我说的是", "你理解错", "纠正一下"]
        .iter()
        .any(|w| s.contains(w))
    {
        Intent::Correction
    } else if s.contains(['?', '？', '吗'])
        || ["请问", "为什么", "怎么", "我有个问题"]
            .iter()
            .any(|w| s.contains(w))
    {
        Intent::Question
    } else {
        Intent::Other
    }
}
#[derive(Deserialize, Debug, Clone)]
pub struct Persona {
    pub prompt: String,
    pub interrupt: bool,
    pub competitive_refuse: f64,
}
impl Persona {
    pub fn from_json(s: &str) -> Result<Self> {
        if let Ok(policy) = serde_json::from_str::<Policy>(s) {
            ensure!(
                policy.matrix.iter().flatten().all(|x| *x <= 100) && policy.cooldown <= 10000,
                "invalid policy"
            );
            return Ok(policy.persona());
        }
        let p: Self = serde_json::from_str(s)?;
        ensure!(
            (0.0..=1.0).contains(&p.competitive_refuse),
            "invalid probability"
        );
        Ok(p)
    }
}
