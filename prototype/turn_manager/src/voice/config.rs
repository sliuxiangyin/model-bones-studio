//! 语音管线配置。模型路径与参数全部外置，源码不写死本机路径。
//! 对应需求文档第 9 节。
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize)]
pub struct VoiceConfig {
    #[serde(default)]
    pub audio: AudioConfig,
    #[serde(default)]
    pub vad: VadConfig,
    #[serde(default)]
    pub asr: AsrConfig,
    #[serde(default)]
    pub eot: EotConfig,
}
impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            audio: AudioConfig::default(),
            vad: VadConfig::default(),
            asr: AsrConfig::default(),
            eot: EotConfig::default(),
        }
    }
}
impl VoiceConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path)
            .with_context(|| format!("读取语音配置失败: {}", path.display()))?;
        let cfg: Self = serde_json::from_str(&s)
            .with_context(|| format!("解析语音配置失败: {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }
    pub fn from_str(s: &str) -> Result<Self> {
        let cfg: Self = serde_json::from_str(s).context("解析语音配置失败")?;
        cfg.validate()?;
        Ok(cfg)
    }
    /// 校验参数范围。不检查模型文件是否存在（可能在另一台机器加载）。
    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            (8000..=48000).contains(&self.audio.sample_rate),
            "audio.sample_rate 超出范围"
        );
        anyhow::ensure!(self.audio.frame_ms > 0, "audio.frame_ms 必须为正");
        anyhow::ensure!(
            (0.0..=1.0).contains(&self.vad.threshold),
            "vad.threshold 必须在 0..1"
        );
        anyhow::ensure!(self.vad.min_speech_ms < self.vad.silence_ms
            || self.vad.silence_ms == 0,
            "vad.min_speech_ms 不应大于 silence_ms");
        if let Some(n) = self.asr.threads {
            anyhow::ensure!(n > 0, "asr.threads 必须为正");
        }
        anyhow::ensure!(
            (0.0..=1.0).contains(&self.eot.threshold),
            "eot.threshold 必须在 0..1"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AudioConfig {
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
    #[serde(default = "default_frame_ms")]
    pub frame_ms: u32,
    #[serde(default = "default_pre_roll")]
    pub pre_roll_ms: u32,
}
fn default_sample_rate() -> u32 {
    16000
}
fn default_frame_ms() -> u32 {
    20
}
fn default_pre_roll() -> u32 {
    300
}
impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16000,
            frame_ms: 20,
            pre_roll_ms: 300,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct VadConfig {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub model_dir: Option<PathBuf>,
    #[serde(default = "default_threshold")]
    pub threshold: f32,
    #[serde(default = "default_min_speech")]
    pub min_speech_ms: u32,
    #[serde(default = "default_silence")]
    pub silence_ms: u32,
}
fn default_provider() -> String {
    "mock".into()
}
fn default_threshold() -> f32 {
    0.5
}
fn default_min_speech() -> u32 {
    100
}
fn default_silence() -> u32 {
    500
}
impl Default for VadConfig {
    fn default() -> Self {
        Self {
            provider: "mock".into(),
            model_dir: None,
            threshold: 0.5,
            min_speech_ms: 100,
            silence_ms: 500,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsrLanguageMode {
    Auto,
    #[default]
    ChineseFirst,
    ChineseOnly,
}

impl AsrLanguageMode {
    pub fn configured() -> Result<Self> {
        let path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/configs/voice.json"));
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        Ok(VoiceConfig::load(path)?.asr.language_mode)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动识别",
            Self::ChineseFirst => "中文优先",
            Self::ChineseOnly => "强制中文",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AsrConfig {
    #[serde(default)]
    pub language_mode: AsrLanguageMode,
    pub provider: String,
    #[serde(default)]
    pub model_dir: Option<PathBuf>,
    #[serde(default = "default_threads")]
    pub threads: Option<i32>,
    #[serde(default)]
    pub options: AsrOptions,
}
fn default_threads() -> Option<i32> {
    Some(2)
}
impl Default for AsrConfig {
    fn default() -> Self {
        Self {
            provider: "mock".into(),
            model_dir: None,
            threads: Some(2),
            language_mode: AsrLanguageMode::default(),
            options: AsrOptions::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AsrOptions {
    #[serde(default = "default_decoding")]
    pub decoding_method: Option<String>,
    #[serde(default = "default_paths")]
    pub max_active_paths: Option<i32>,
    #[serde(default = "default_blank")]
    pub blank_penalty: Option<f32>,
}
fn default_decoding() -> Option<String> {
    Some("modified_beam_search".into())
}
fn default_paths() -> Option<i32> {
    Some(4)
}
fn default_blank() -> Option<f32> {
    Some(0.6)
}
impl Default for AsrOptions {
    fn default() -> Self {
        Self {
            decoding_method: Some("modified_beam_search".into()),
            max_active_paths: Some(4),
            blank_penalty: Some(0.6),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct EotConfig {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default = "default_threshold")]
    pub threshold: f32,
}
impl Default for EotConfig {
    fn default() -> Self {
        Self {
            provider: "mock".into(),
            threshold: 0.5,
        }
    }
}
