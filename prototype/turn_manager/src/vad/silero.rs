//! Silero VAD 适配器（feature `silero-vad`）。
//! 基于 sherpa-onnx 的 VoiceActivityDetector，把语音段检测转成项目统一的 VadEvent。
//! 与 ASR 解耦：VAD 只回答"有没有人在说话"，不关心说了什么。
use super::{VadEngine, VadEvent};
use crate::asr::AudioFrame;
use anyhow::{ensure, Context, Result};
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use std::path::Path;

/// sherpa-onnx 内部按 window_size 分块推理；512 样本 = 32ms @ 16kHz。
const WINDOW_SIZE: i32 = 512;
/// 内部样本缓存上限（秒），足够覆盖一次长句。
const BUFFER_SECONDS: f32 = 30.0;
const SAMPLE_RATE: u32 = 16000;

/// Silero VAD 引擎。模型路径外置，线程数可配。
pub struct SileroVad {
    name: String,
    detector: VoiceActivityDetector,
    /// 上一帧是否处于语音中，用于生成 Start/Pause 边沿事件。
    detected: bool,
}

impl SileroVad {
    pub fn load(model: &Path) -> Result<Self> {
        Self::load_with_threads(model, 1)
    }

    pub fn load_with_threads(model: &Path, threads: i32) -> Result<Self> {
        ensure!(threads > 0, "VAD 推理线程数必须为正");
        ensure!(
            model.is_file(),
            "Silero VAD 模型缺失: {}。请从 sherpa-onnx 官方发布页获取 silero_vad.onnx",
            model.display()
        );
        let model_s = model
            .canonicalize()
            .with_context(|| format!("无法定位 VAD 模型 {}", model.display()))?
            .to_string_lossy()
            .into_owned();

        let mut config = VadModelConfig::default();
        config.sample_rate = SAMPLE_RATE as i32;
        config.num_threads = threads;
        config.silero_vad = SileroVadModelConfig {
            model: Some(model_s),
            threshold: 0.5,
            min_silence_duration: 0.5,
            min_speech_duration: 0.25,
            window_size: WINDOW_SIZE,
            max_speech_duration: 10.0,
        };

        let detector = VoiceActivityDetector::create(&config, BUFFER_SECONDS)
            .context("Silero VAD 初始化失败：检查模型与 ONNX 运行库")?;
        Ok(Self {
            name: "silero-vad".into(),
            detector,
            detected: false,
        })
    }

    /// 冲刷尾部缓存，把尚未成段的语音推入输出队列（结束采集时调用）。
    pub fn flush(&mut self) {
        self.detector.flush();
    }

    /// 吐出并清空当前所有已完成语音段，供调试查看。
    pub fn drain_segments(&mut self) -> Vec<Vec<f32>> {
        let mut out = Vec::new();
        while let Some(seg) = self.detector.front() {
            out.push(seg.samples().to_vec());
            self.detector.pop();
        }
        out
    }
}

impl VadEngine for SileroVad {
    fn name(&self) -> &str {
        &self.name
    }

    fn push_audio(&mut self, frame: &AudioFrame) -> Result<Vec<VadEvent>> {
        ensure!(
            frame.sample_rate == SAMPLE_RATE,
            "Silero VAD 需要 {SAMPLE_RATE} Hz，实际 {} Hz",
            frame.sample_rate
        );
        self.detector.accept_waveform(&frame.samples);

        let mut out = Vec::new();
        let now = self.detector.detected();
        match (self.detected, now) {
            (false, true) => {
                out.push(VadEvent::SpeechStart);
                out.push(VadEvent::SpeechActive);
            }
            (true, true) => out.push(VadEvent::SpeechActive),
            (true, false) => out.push(VadEvent::SpeechPause),
            (false, false) => {}
        }
        self.detected = now;

        // 已完成语音段入队：一帧内可能有多个，合并为一个 SpeechEnd。
        if !self.detector.is_empty() {
            while self.detector.front().is_some() {
                self.detector.pop();
            }
            out.push(VadEvent::SpeechEnd);
        }
        Ok(out)
    }

    /// sherpa-onnx 不暴露逐帧概率；detected 已含阈值与时长平滑，
    /// 映射为 1.0/0.0 供 VoicePipeline 的阈值判断与调试显示。
    fn probability(&self) -> f32 {
        if self.detected { 1.0 } else { 0.0 }
    }

    fn reset(&mut self) -> Result<()> {
        self.detector.reset();
        self.detected = false;
        Ok(())
    }
}
