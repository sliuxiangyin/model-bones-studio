//! 语音话轮编排：把 VAD/ASR 事件流接入 TurnManager。
//! 核心设计：两阶段插话。
//!   阶段 1 —— VAD 检测有效人声：立即临时冻结播放（soft freeze），
//!             仅暂停本层 tick 转发，不改 manager 状态、不触发让话。
//!   阶段 2 —— ASR 返回文本：交给 manager 决策，按意图恢复或真正让话。
//! 临时冻结与真正让话分离，避免用户一声"嗯"就取消已生成内容。
use super::bridge;
use crate::asr::{AsrEngine, AsrEvent};
use crate::vad::{VadEngine, VadEvent};
use crate::{Action, Decider, Llm, State, TurnManager};
use anyhow::Result;

/// 冻结策略阈值：VAD 概率超过此值才算有效人声，避免噪声触发冻结。
pub const DEFAULT_VAD_ACTIVE: f32 = 0.5;

/// 每个有序识别流独立持有，按句编号去重，允许下一句重复相同内容。
#[derive(Default)]
pub struct TranscriptGate {
    committed: Option<(u64, u64)>,
    preview: Option<(u64, u64, String)>,
}

impl TranscriptGate {
    pub fn accept(&mut self, events: Vec<AsrEvent>) -> Result<Vec<crate::asr::AsrResult>> {
        let mut accepted = Vec::new();
        for ev in events {
            let mut r = match ev {
                AsrEvent::Partial(r) | AsrEvent::Final(r) => r,
                AsrEvent::Error(e) => anyhow::bail!("ASR · {e}"),
                _ => continue,
            };
            r.text = r.text.trim().to_owned();
            let key = (r.session_id, r.utterance_id);
            if r.text.is_empty() || self.committed.is_some_and(|(s, u)| s == key.0 && u >= key.1) {
                continue;
            }
            if r.is_final {
                self.committed = Some(key);
                self.preview = None;
            } else {
                let preview = (key.0, key.1, r.text.clone());
                if self.preview.as_ref() == Some(&preview) { continue; }
                self.preview = Some(preview);
            }
            accepted.push(r);
        }
        Ok(accepted)
    }
}

pub struct VoicePipeline<D: Decider, L, A: AsrEngine, V: VadEngine> {
    gate: TranscriptGate,
    pub manager: TurnManager<D, L>,
    pub asr: A,
    pub vad: V,
    vad_active_threshold: f32,
    /// 阶段 1 临时冻结：暂停播放转发，但 manager 仍在正常状态。
    soft_frozen: bool,
    /// 统计：因 VAD 触发的临时冻结次数（调试用）。
    pub freeze_count: u64,
}

impl<D: Decider, L: Llm, A: AsrEngine, V: VadEngine> VoicePipeline<D, L, A, V> {
    pub fn new(manager: TurnManager<D, L>, asr: A, vad: V) -> Self {
        Self {
            manager,
            asr,
            vad,
            gate: TranscriptGate::default(),
            vad_active_threshold: DEFAULT_VAD_ACTIVE,
            soft_frozen: false,
            freeze_count: 0,
        }
    }

    pub fn with_vad_threshold(mut self, t: f32) -> Self {
        self.vad_active_threshold = t;
        self
    }

    pub fn is_soft_frozen(&self) -> bool {
        self.soft_frozen
    }

    /// 送入一帧音频：先过 VAD，再过 ASR；返回话轮动作（若有）。
    pub fn push_audio(
        &mut self,
        frame: &crate::asr::AudioFrame,
        now: u64,
    ) -> Result<Vec<PipelineEvent>> {
        let mut out = Vec::new();

        // 阶段 1：VAD 事件。
        let vad_events = self.vad.push_audio(frame)?;
        for ev in vad_events {
            match ev {
                VadEvent::SpeechStart | VadEvent::SpeechActive
                    if self.vad.probability() >= self.vad_active_threshold =>
                {
                    if self.manager.state() == State::Speaking && !self.soft_frozen {
                        self.soft_frozen = true;
                        self.freeze_count += 1;
                        out.push(PipelineEvent::SoftFreeze);
                    }
                }
                VadEvent::SpeechEnd => {
                    // VAD 段结束但 ASR 终稿可能稍后到达，不立即解冻，
                    // 由 ASR Final 或显式 unfreeze 决定。
                    out.push(PipelineEvent::VadSpeechEnd);
                }
                _ => {}
            }
        }

        // ASR 事件。
        let asr_events = self.asr.push_audio(frame)?;
        for ev in asr_events {
            if let Some(e) = self.on_asr_event(ev, now)? {
                out.push(e);
            }
        }
        Ok(out)
    }

    fn on_asr_event(&mut self, ev: AsrEvent, now: u64) -> Result<Option<PipelineEvent>> {
        match ev {
            AsrEvent::SpeechStart => Ok(Some(PipelineEvent::AsrSpeechStart)),
            ev @ (AsrEvent::Partial(_) | AsrEvent::Final(_)) => {
                if matches!(&ev, AsrEvent::Final(_)) { self.soft_frozen = false; }
                let Some(r) = self.gate.accept(vec![ev])?.pop() else { return Ok(None) };
                let (text, input) = bridge::to_input(&r);
                let action = if r.is_final {
                    self.manager.input(&text, input, now)?
                } else {
                    // 预览不进入 manager 的 450ms 防抖窗口。
                    Action::Hold
                };
                Ok(Some(PipelineEvent::Asr { action, final_: r.is_final, text }))
            }
            AsrEvent::SpeechEnd => Ok(Some(PipelineEvent::AsrSpeechEnd)),
            AsrEvent::Error(msg) => Ok(Some(PipelineEvent::Error(msg))),
        }
    }

    /// ASR 明确给出空终稿或无有效文本时，若仍冻结则恢复播放。
    pub fn unfreeze(&mut self) {
        self.soft_frozen = false;
    }

    /// 播放一帧。临时冻结期间不推进，实现"先冻结、不取消"。
    pub fn tick(&mut self) -> Option<char> {
        if self.soft_frozen {
            return None;
        }
        let id = self.manager.turn_id();
        self.manager.tick(id)
    }

    pub fn start(&mut self) -> Result<()> {
        self.gate = TranscriptGate::default();
        self.soft_frozen = false;
        self.asr.start()?;
        Ok(())
    }

    pub fn finish(&mut self, now: u64) -> Result<Vec<PipelineEvent>> {
        let events = self.asr.finish()?;
        let mut out = Vec::new();
        for ev in events {
            if let Some(e) = self.on_asr_event(ev, now)? {
                out.push(e);
            }
        }
        self.soft_frozen = false;
        Ok(out)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PipelineEvent {
    SoftFreeze,
    VadSpeechEnd,
    AsrSpeechStart,
    Asr {
        action: Action,
        final_: bool,
        text: String,
    },
    AsrSpeechEnd,
    Error(String),
}
