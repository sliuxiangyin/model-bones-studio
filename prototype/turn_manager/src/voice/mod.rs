//! 语音管线：配置加载、事件定义与话轮编排（P3–P5）。
pub mod bridge;
pub mod config;
pub mod demo;
pub mod pipeline;
pub use config::VoiceConfig;
pub use bridge::to_input;
pub use pipeline::{PipelineEvent, VoicePipeline};

#[cfg(all(feature = "mic", feature = "asr-voxnexus"))]
pub mod mic;

/// 仅启用 mic 但未启用 asr-voxnexus 时，提供设备枚举（不需要真实 ASR）。
#[cfg(all(feature = "mic", not(feature = "asr-voxnexus")))]
pub mod mic {
    pub use crate::audio::list_input_devices;
    pub fn list_devices() -> anyhow::Result<()> {
        let devices = list_input_devices()?;
        if devices.is_empty() {
            println!("未检测到音频输入设备");
            return Ok(());
        }
        println!("可用麦克风设备：");
        for (i, name) in devices.iter().enumerate() {
            println!("  [{i}] {name}");
        }
        Ok(())
    }
}
