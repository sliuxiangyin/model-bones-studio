use crate::{Action, Exchange, Intent, Progress};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyStatus {
    Streaming,
    Completed,
    Interrupted,
    Unplayed,
}
#[derive(Debug, Clone, Copy)]
pub struct TurnRecord {
    pub id: u64,
    pub progress: Progress,
    pub status: ReplyStatus,
    pub reason: &'static str,
}
#[derive(Debug, Clone)]
pub struct LlmRequest {
    pub system: String,
    pub action: Action,
    pub history: Vec<Exchange>,
    pub trigger: String,
    pub follow_up: bool,
}
impl LlmRequest {
    pub(crate) fn new(
        prompt: &str,
        action: Action,
        history: &[Exchange],
        trigger: &str,
        follow_up: bool,
    ) -> Self {
        let control = if follow_up {
            "[STRATEGY=FOLLOW_UP] 回答刚才缓存的问题。"
        } else if action == Action::Interrupt {
            "[STRATEGY=INTERRUPT_A] 简短回应触发抢话的内容。"
        } else {
            "[STRATEGY=RESPOND] 正常回应用户。"
        };
        Self {
            system: format!("{prompt}\n{control}"),
            action,
            history: history[history.len().saturating_sub(12)..].to_vec(),
            trigger: trigger.into(),
            follow_up,
        }
    }
}
#[derive(Default)]
pub(crate) struct Mood {
    level: u8,
    at: u64,
}
impl Mood {
    pub fn level(&self, now: u64) -> u8 {
        self.level
            .saturating_sub((now.saturating_sub(self.at) / 5000).min(4) as u8)
    }
    pub fn observe(&mut self, intent: Intent, now: u64) {
        let level = self.level(now);
        self.level = match intent {
            Intent::Competitive => (level + 1).min(4),
            Intent::Stop => return,
            _ => level.saturating_sub(1),
        };
        self.at = now;
    }
    pub fn rates(&self, base: [u8; 2], now: u64) -> [u8; 2] {
        let bonus = self.level(now).saturating_sub(1) * 10;
        base.map(|v| {
            if v == 0 {
                0
            } else {
                v.saturating_add(bonus).min(100)
            }
        })
    }
}
