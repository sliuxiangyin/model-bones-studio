//! 脚本化模拟 ASR。用于测试话轮流程与无置信度场景，不依赖任何模型。
use super::*;
use std::collections::VecDeque;

/// 按脚本逐帧吐出事件。测试用例预先压入每帧期望事件，便于精确控制时序。
pub struct MockAsr {
    name: String,
    capabilities: AsrCapabilities,
    script: VecDeque<Vec<AsrEvent>>,
    started: bool,
}
impl MockAsr {
    pub fn new() -> Self {
        Self {
            name: "mock-asr".into(),
            capabilities: AsrCapabilities::default(),
            script: VecDeque::new(),
            started: false,
        }
    }
    pub fn with_name(mut self, name: &str) -> Self {
        self.name = name.to_owned();
        self
    }
    pub fn with_capabilities(mut self, c: AsrCapabilities) -> Self {
        self.capabilities = c;
        self
    }
    /// 追加一帧要吐出的事件。多次调用按先进先出顺序返回。
    pub fn push(mut self, events: Vec<AsrEvent>) -> Self {
        self.script.push_back(events);
        self
    }
}
impl Default for MockAsr {
    fn default() -> Self {
        Self::new()
    }
}
impl AsrEngine for MockAsr {
    fn name(&self) -> &str {
        &self.name
    }
    fn capabilities(&self) -> AsrCapabilities {
        self.capabilities
    }
    fn start(&mut self) -> Result<()> {
        self.started = true;
        Ok(())
    }
    fn push_audio(&mut self, _audio: &AudioFrame) -> Result<Vec<AsrEvent>> {
        if !self.started {
            anyhow::bail!("MockAsr not started");
        }
        Ok(self.script.pop_front().unwrap_or_default())
    }
    fn finish(&mut self) -> Result<Vec<AsrEvent>> {
        if !self.started {
            anyhow::bail!("MockAsr not started");
        }
        Ok(self.script.pop_front().unwrap_or_default())
    }
    fn reset(&mut self) -> Result<()> {
        self.script.clear();
        self.started = false;
        Ok(())
    }
}

/// 构造一个中间稿事件。
pub fn partial(text: &str, conf: Option<f32>, revision: u64) -> AsrEvent {
    AsrEvent::Partial(AsrResult {
        text: text.into(),
        revision,
        confidence: conf,
        ..Default::default()
    })
}

/// 构造一个终稿事件。
pub fn final_(text: &str, conf: Option<f32>, revision: u64) -> AsrEvent {
    AsrEvent::Final(AsrResult {
        text: text.into(),
        revision,
        confidence: conf,
        is_final: true,
        ..Default::default()
    })
}
