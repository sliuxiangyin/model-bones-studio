//! 脚本化模拟 VAD。测试用例预先压入每帧事件，精确控制时序。
use super::*;
use std::collections::VecDeque;

pub struct MockVad {
    name: String,
    script: VecDeque<Vec<VadEvent>>,
    prob: f32,
}
impl MockVad {
    pub fn new() -> Self {
        Self {
            name: "mock-vad".into(),
            script: VecDeque::new(),
            prob: 0.0,
        }
    }
    pub fn with_name(mut self, name: &str) -> Self {
        self.name = name.to_owned();
        self
    }
    /// 追加一帧要吐出的事件及其人声概率。
    pub fn push(mut self, events: Vec<VadEvent>, prob: f32) -> Self {
        self.script.push_back(events);
        self.prob = prob;
        self
    }
}
impl Default for MockVad {
    fn default() -> Self {
        Self::new()
    }
}
impl VadEngine for MockVad {
    fn name(&self) -> &str {
        &self.name
    }
    fn push_audio(&mut self, _frame: &AudioFrame) -> Result<Vec<VadEvent>> {
        Ok(self.script.pop_front().unwrap_or_default())
    }
    fn probability(&self) -> f32 {
        self.prob
    }
    fn reset(&mut self) -> Result<()> {
        self.script.clear();
        self.prob = 0.0;
        Ok(())
    }
}
