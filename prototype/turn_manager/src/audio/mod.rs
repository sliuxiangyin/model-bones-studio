//! 音频输入抽象层。核心逻辑只依赖 AudioSource，
//! 麦克风(CPAL)与 WAV 文件是两种可互换实现。
use anyhow::Result;
use crate::asr::AudioFrame;

mod wav;
pub use wav::WavSource;

#[cfg(feature = "mic")]
mod microphone;
#[cfg(feature = "mic")]
pub use microphone::{list_input_devices, MicrophoneSource};

/// 音频输入源。read() 返回下一帧；返回 Ok(None) 表示输入结束。
pub trait AudioSource: Send {
    fn name(&self) -> &str;
    fn sample_rate(&self) -> u32;
    fn read(&mut self) -> Result<Option<AudioFrame>>;
    fn close(&mut self) -> Result<()>;
}

/// 线性插值重采样。麦克风设备采样率各异，统一转换到目标采样率。
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let out_len = (samples.len() as f64 * ratio).round() as usize;
    (0..out_len)
        .map(|i| {
            let src = i as f64 / ratio;
            let i0 = src.floor() as usize;
            let i1 = (i0 + 1).min(samples.len() - 1);
            let frac = src - i0 as f64;
            samples[i0] * (1.0 - frac) as f32 + samples[i1] * frac as f32
        })
        .collect()
}
