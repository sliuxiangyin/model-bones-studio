//! 语音识别抽象层。核心话轮引擎只依赖本模块定义的类型与 trait，
//! 不感知具体模型。更换 ASR 只需新增一个 `AsrEngine` 实现。
use anyhow::Result;

mod mock;
pub use mock::{final_, partial, MockAsr};

#[cfg(feature = "asr-voxnexus")]
mod voxnexus;
#[cfg(feature = "asr-voxnexus")]
mod language;
#[cfg(feature = "asr-voxnexus")]
pub use voxnexus::{
    detect_streaming, transcribe_wav, transcribe_wav_with_mode, validate_model_dir, VoxNexusAsr,
};

/// 可切换的 transducer ASR 模型。目录按模型名解析，不写死文件名。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AsrModel {
    #[default]
    VoxNexus,
    ZipformerZh,
}

impl AsrModel {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "voxnexus" | "voxnexus-zh" => Ok(Self::VoxNexus),
            "zipformer" | "zipformer-zh" => Ok(Self::ZipformerZh),
            other => anyhow::bail!("未知 ASR 模型: {other}（可选 voxnexus / zipformer）"),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VoxNexus => "voxnexus",
            Self::ZipformerZh => "zipformer",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::VoxNexus => "VoxNexus · 实时",
            Self::ZipformerZh => "Zipformer · 高精度",
        }
    }
    pub fn directory(self) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("models")
            .join(match self {
                Self::VoxNexus => "voxnexus-zh-int8",
                Self::ZipformerZh => "sherpa-onnx-streaming-zipformer-zh-int8-2025-06-30",
            })
    }
}

/// VoxNexus 模型目录所需文件（无外部依赖，配置加载与自检均可调用）。
pub const VOXNEXUS_REQUIRED_FILES: [&str; 4] =
    ["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"];

/// 校验模型目录完整性。缺失时列出具体文件，不静默通过。
pub fn check_model_dir(dir: &std::path::Path) -> Result<Vec<std::path::PathBuf>> {
    use anyhow::ensure;
    let mut paths = Vec::new();
    for name in VOXNEXUS_REQUIRED_FILES {
        let p = dir.join(name);
        ensure!(p.is_file(), "VoxNexus 模型文件缺失: {}", p.display());
        paths.push(p);
    }
    Ok(paths)
}

/// 16 kHz 单声道 f32 PCM 音频帧。采集层负责把设备采样率转换到目标采样率。
#[derive(Clone, Debug, PartialEq)]
pub struct AudioFrame {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}
impl AudioFrame {
    pub fn new(samples: Vec<f32>, sample_rate: u32) -> Self {
        Self {
            samples,
            sample_rate,
        }
    }
    /// 静音帧，用于流式模型结束前刷新尾音（如 VoxNexus 需 1.5 s）。
    pub fn silence(duration_ms: u64, sample_rate: u32) -> Self {
        let n = (duration_ms as u64 * sample_rate as u64 / 1000) as usize;
        Self::new(vec![0.0; n], sample_rate)
    }
    pub fn duration_ms(&self) -> u64 {
        self.samples.len() as u64 * 1000 / self.sample_rate.max(1) as u64
    }
}

/// 模型能力声明。上层据此适配流式/离线、有无置信度等差异。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsrCapabilities {
    pub streaming: bool,
    pub partial_results: bool,
    pub confidence: bool,
    pub timestamps: bool,
    pub punctuation: bool,
    pub sample_rate: u32,
}
impl Default for AsrCapabilities {
    fn default() -> Self {
        Self {
            streaming: true,
            partial_results: true,
            confidence: false,
            timestamps: false,
            punctuation: false,
            sample_rate: 16000,
        }
    }
}

/// 统一识别结果。`confidence`、`stability` 可为 None（模型未提供），
/// 上层不得伪造固定分数；无置信度时依靠文本稳定性与终稿状态判断。
#[derive(Clone, Debug, PartialEq)]
pub struct AsrResult {
    pub session_id: u64,
    pub utterance_id: u64,
    pub revision: u64,
    pub text: String,
    pub is_final: bool,
    pub confidence: Option<f32>,
    pub stability: Option<f32>,
    pub start_ms: u64,
    pub end_ms: u64,
}
impl Default for AsrResult {
    fn default() -> Self {
        Self {
            session_id: 0,
            utterance_id: 0,
            revision: 0,
            text: String::new(),
            is_final: false,
            confidence: None,
            stability: None,
            start_ms: 0,
            end_ms: 0,
        }
    }
}

/// ASR 事件流。Partial/Final 携带完整结果对象，历史事件由 revision 与 id 区分。
#[derive(Clone, Debug, PartialEq)]
pub enum AsrEvent {
    SpeechStart,
    Partial(AsrResult),
    Final(AsrResult),
    SpeechEnd,
    Error(String),
}

/// 所有语音识别实现的统一接口。核心引擎仅通过此 trait 交互。
pub trait AsrEngine: Send {
    fn name(&self) -> &str;
    fn capabilities(&self) -> AsrCapabilities;

    /// 开始一段会话。可在此重置流式状态。
    fn start(&mut self) -> Result<()>;

    /// 送入一帧音频，返回本帧产生的零到多个事件。
    fn push_audio(&mut self, audio: &AudioFrame) -> Result<Vec<AsrEvent>>;

    /// 音频输入结束。实现应在此刷新尾音并给出终稿。
    fn finish(&mut self) -> Result<Vec<AsrEvent>>;

    /// 清空会话与所有未完成识别结果。
    fn reset(&mut self) -> Result<()>;
}
