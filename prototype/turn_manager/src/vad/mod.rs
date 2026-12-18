//! 人声检测抽象层。VAD 只回答"用户有没有在说话"，
//! 与 ASR（说了什么）和 EOT（是否表达完整）相互独立、可替换。
use anyhow::Result;
use crate::asr::AudioFrame;

mod mock;
pub use mock::MockVad;

#[cfg(feature = "silero-vad")]
mod silero;
#[cfg(feature = "silero-vad")]
pub use silero::SileroVad;

/// VAD 事件。SpeechPause 表示句内停顿，SpeechEnd 表示片段结束。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VadEvent {
    SpeechStart,
    SpeechActive,
    SpeechPause,
    SpeechEnd,
}

pub trait VadEngine: Send {
    fn name(&self) -> &str;
    /// 送入一帧音频，返回本帧产生的事件。
    fn push_audio(&mut self, frame: &AudioFrame) -> Result<Vec<VadEvent>>;
    /// 人声概率，供调试显示；无模型的实现返回 0.0。
    fn probability(&self) -> f32;
    fn reset(&mut self) -> Result<()>;
}
