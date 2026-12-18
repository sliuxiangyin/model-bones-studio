//! VoxNexus-ASR-zh-28M-v1 (INT8 ONNX) via sherpa-onnx Rust bindings.
//! 仅在 `asr-voxnexus` feature 下编译。模型为 gated 资源，需自行获取并校验；
//! 缺少文件时明确报错，不静默降级、不伪装识别结果。
//!
//! 支持两种导出（由 encoder.onnx 的 metadata 自动识别，上层无感）：
//!   - 流式 `int8/`      -> OnlineRecognizer，实时中间稿；
//!   - 非流式 `offline-int8/` -> OfflineRecognizer，缓冲整段后一次性识别。

use super::*;
use crate::voice::config::AsrLanguageMode;
use anyhow::{ensure, Context, Result};
use sherpa_onnx::{
    OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig,
    OnlineModelConfig, OnlineRecognizer, OnlineRecognizerConfig, OnlineStream,
    OnlineTransducerModelConfig,
};
use std::path::{Path, PathBuf};

/// 结束输入前补充的静音时长。流式 0.96s 分块导出需冲刷尾音，
/// 官方示例用 1.5s 静音刷新最后 1–2 个字。
const TAIL_FLUSH_MS: u64 = 1500;
const SAMPLE_RATE: u32 = 16000;

/// 实际使用的识别后端。上层通过 AsrEngine 统一访问，不感知差异。
enum Backend {
    /// 流式：OnlineRecognizer + 当前 OnlineStream。
    Online {
        recognizer: OnlineRecognizer,
        stream: Option<OnlineStream>,
    },
    /// 非流式：OfflineRecognizer，push_audio 期间缓冲样本，finish 时整段识别。
    Offline {
        recognizer: OfflineRecognizer,
        buffer: Vec<f32>,
    },
}

pub struct VoxNexusAsr {
    backend: Backend,
    streaming: bool,
    session_id: u64,
    utterance_id: u64,
    revision: u64,
    started: bool,
}

impl VoxNexusAsr {
    /// 从模型目录加载，自动识别流式/非流式。默认 2 线程。
    /// 目录中需含 encoder/decoder/joiner.onnx 与 tokens.txt。
    pub fn load(dir: &Path) -> Result<Self> {
        Self::load_with_threads(dir, 2)
    }

    /// 加载并可覆盖推理线程数。
    pub fn load_with_threads(dir: &Path, threads: i32) -> Result<Self> {
        Self::load_with_mode(dir, threads, AsrLanguageMode::configured()?)
    }

    pub fn load_with_mode(dir: &Path, threads: i32, mode: AsrLanguageMode) -> Result<Self> {
        ensure!(threads > 0, "推理线程数必须为正");
        let (encoder, decoder, joiner, tokens) = discover_model_files(dir)?;
        let str_path = |p: &Path| -> Result<String> {
            Ok(p.canonicalize()
                .with_context(|| format!("无法定位模型文件 {}", p.display()))?
                .to_string_lossy()
                .into_owned())
        };
        let encoder_s = str_path(&encoder)?;
        let decoder_s = str_path(&decoder)?;
        // sherpa 在 create 时同步加载权重，返回后即可移除临时文件。
        let adjusted = language::prepare(&joiner, &tokens, mode)
            .with_context(|| format!("无法应用{}，可切回 auto", mode.label()))?;
        let joiner_s = match &adjusted {
            Some(file) => str_path(file)?,
            None => str_path(&joiner)?,
        };
        let tokens_s = str_path(&tokens)?;

        let streaming = detect_streaming(&encoder)
            .with_context(|| format!("无法解析模型元数据: {}", encoder.display()))?;

        let backend = if streaming {
            let mut config = OnlineRecognizerConfig::default();
            config.model_config = OnlineModelConfig {
                transducer: OnlineTransducerModelConfig {
                    encoder: Some(encoder_s),
                    decoder: Some(decoder_s),
                    joiner: Some(joiner_s),
                },
                tokens: Some(tokens_s),
                num_threads: threads,
                ..Default::default()
            };
            config.decoding_method = Some("modified_beam_search".into());
            config.max_active_paths = 4;
            config.blank_penalty = 0.6;
            config.enable_endpoint = true;
            // 静音断句阈值：说完话稍作停顿即可产出终稿，触发话轮回复。
            // rule1 仅需尾随静音；rule2 已出字时更灵敏；rule3 超长强制断句。
            config.rule1_min_trailing_silence = 1.5;
            config.rule2_min_trailing_silence = 0.8;
            config.rule3_min_utterance_length = 20.0;
            let recognizer = OnlineRecognizer::create(&config)
                .context("VoxNexus 流式识别器初始化失败：检查 ONNX 运行库与模型完整性")?;
            Backend::Online {
                recognizer,
                stream: None,
            }
        } else {
            let mut config = OfflineRecognizerConfig::default();
            config.model_config = OfflineModelConfig {
                transducer: OfflineTransducerModelConfig {
                    encoder: Some(encoder_s),
                    decoder: Some(decoder_s),
                    joiner: Some(joiner_s),
                },
                tokens: Some(tokens_s),
                num_threads: threads,
                ..Default::default()
            };
            config.decoding_method = Some("modified_beam_search".into());
            config.max_active_paths = 4;
            config.blank_penalty = 0.6;
            let recognizer = OfflineRecognizer::create(&config)
                .context("VoxNexus 非流式识别器初始化失败：检查 ONNX 运行库与模型完整性")?;
            Backend::Offline {
                recognizer,
                buffer: Vec::new(),
            }
        };

        Ok(Self {
            backend,
            streaming,
            session_id: 0,
            utterance_id: 0,
            revision: 0,
            started: false,
        })
    }

    /// 实时逐块检查端点。结束输入时先解完全部尾音，再读取一次最终假设。
    fn decode_online_ready(
        recognizer: &OnlineRecognizer,
        stream: &OnlineStream,
        session_id: u64,
        utterance_id: &mut u64,
        revision: &mut u64,
        flushing: bool,
    ) -> Vec<AsrEvent> {
        let mut out = Vec::new();
        loop {
            if flushing {
                while recognizer.is_ready(stream) {
                    recognizer.decode(stream);
                }
            } else if recognizer.is_ready(stream) {
                recognizer.decode(stream);
            } else {
                break;
            }
            let endpoint = flushing || recognizer.is_endpoint(stream);
            if let Some(r) = recognizer.get_result(stream).filter(|r| !r.text.trim().is_empty()) {
                *revision += 1;
                let result = AsrResult {
                    session_id,
                    utterance_id: *utterance_id,
                    revision: *revision,
                    text: r.text,
                    is_final: endpoint,
                    confidence: None,
                    stability: None,
                    start_ms: 0,
                    end_ms: 0,
                };
                out.push(if endpoint { AsrEvent::Final(result) } else { AsrEvent::Partial(result) });
            }
            if flushing {
                break;
            }
            // 空端点也必须重置，否则长时间静音会影响下一句。
            if endpoint {
                recognizer.reset(stream);
                *utterance_id += 1;
                *revision = 0;
            }
        }
        out
    }
}

impl AsrEngine for VoxNexusAsr {
    fn name(&self) -> &str {
        if self.streaming {
            "VoxNexus-ASR-zh-28M-v1-INT8-streaming"
        } else {
            "VoxNexus-ASR-zh-28M-v1-INT8-offline"
        }
    }

    fn capabilities(&self) -> AsrCapabilities {
        AsrCapabilities {
            streaming: self.streaming,
            partial_results: self.streaming,
            confidence: false,
            timestamps: false,
            punctuation: false,
            sample_rate: SAMPLE_RATE,
        }
    }

    fn start(&mut self) -> Result<()> {
        match &mut self.backend {
            Backend::Online { recognizer, stream } => {
                *stream = Some(recognizer.create_stream());
            }
            Backend::Offline { buffer, .. } => {
                buffer.clear();
            }
        }
        self.utterance_id += 1;
        self.revision = 0;
        self.started = true;
        Ok(())
    }

    fn push_audio(&mut self, audio: &AudioFrame) -> Result<Vec<AsrEvent>> {
        ensure!(self.started, "VoxNexusAsr 未 start");
        ensure!(
            audio.sample_rate == SAMPLE_RATE,
            "VoxNexus 需要 {SAMPLE_RATE} Hz，实际 {} Hz；请在采集层重采样",
            audio.sample_rate
        );
        match &mut self.backend {
            Backend::Online { recognizer, stream } => {
                let s = stream
                    .as_ref()
                    .context("VoxNexus 流不存在，可能已 finish")?;
                s.accept_waveform(SAMPLE_RATE as i32, &audio.samples);
                Ok(Self::decode_online_ready(
                    recognizer,
                    s,
                    self.session_id,
                    &mut self.utterance_id,
                    &mut self.revision,
                    false,
                ))
            }
            Backend::Offline { buffer, .. } => {
                // 非流式模型：缓冲全部音频，finish 时一次性识别。
                buffer.extend_from_slice(&audio.samples);
                Ok(Vec::new())
            }
        }
    }

    fn finish(&mut self) -> Result<Vec<AsrEvent>> {
        ensure!(self.started, "VoxNexusAsr 未 start");
        let mut events = Vec::new();
        match &mut self.backend {
            Backend::Online { recognizer, stream } => {
                {
                    let s = stream
                        .as_ref()
                        .context("VoxNexus 流不存在，已 finish")?;
                    let tail = vec![0.0; (TAIL_FLUSH_MS * SAMPLE_RATE as u64 / 1000) as usize];
                    s.accept_waveform(SAMPLE_RATE as i32, &tail);
                    s.input_finished();
                }
                let s = stream.as_ref().unwrap();
                events.extend(Self::decode_online_ready(
                    recognizer,
                    s,
                    self.session_id,
                    &mut self.utterance_id,
                    &mut self.revision,
                    true,
                ));
                *stream = None;
            }
            Backend::Offline {
                recognizer, buffer, ..
            } => {
                if !buffer.is_empty() {
                    let s = recognizer.create_stream();
                    s.accept_waveform(SAMPLE_RATE as i32, buffer);
                    recognizer.decode(&s);
                    if let Some(r) = s.get_result() {
                        if !r.text.is_empty() {
                            self.revision += 1;
                            events.push(AsrEvent::Final(AsrResult {
                                session_id: self.session_id,
                                utterance_id: self.utterance_id,
                                revision: self.revision,
                                text: r.text,
                                is_final: true,
                                confidence: None,
                                stability: None,
                                start_ms: 0,
                                end_ms: 0,
                            }));
                        }
                    }
                }
                buffer.clear();
            }
        }
        events.push(AsrEvent::SpeechEnd);
        self.started = false;
        Ok(events)
    }

    fn reset(&mut self) -> Result<()> {
        match &mut self.backend {
            Backend::Online { stream, .. } => *stream = None,
            Backend::Offline { buffer, .. } => buffer.clear(),
        }
        self.started = false;
        self.revision = 0;
        Ok(())
    }
}

/// 从 encoder.onnx 二进制的 protobuf metadata 判断流式/非流式。
/// 规则：metadata 中出现 `non-streaming` 字样 => 非流式；否则流式。
/// 这是无 sherpa-onnx 依赖的轻量探测，只在加载时执行一次。
pub fn detect_streaming(onnx_path: &Path) -> Result<bool> {
    let data = std::fs::read(onnx_path)
        .with_context(|| format!("无法读取 {}", onnx_path.display()))?;
    // 在二进制中直接搜索 metadata 值片段；ONNX metadata_props 以明文存储。
    let has_non_streaming = find_bytes(&data, b"non-streaming").is_some()
        || find_bytes(&data, b"non_streaming").is_some();
    Ok(!has_non_streaming)
}

/// 在模型目录中发现 transducer 四件套。同时兼容 VoxNexus 的固定命名
/// 与 sherpa-onnx 官方发布包的 `encoder-epoch-*.int8.onnx` 等命名。
fn discover_model_files(dir: &Path) -> Result<(PathBuf, PathBuf, PathBuf, PathBuf)> {
    let find = |prefix: &str, suffix: &str| -> Result<PathBuf> {
        let fixed = dir.join(format!("{prefix}.{suffix}"));
        let candidates: Vec<PathBuf> = std::fs::read_dir(dir)
            .with_context(|| format!("无法读取模型目录 {}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|e| e == "onnx" || e == "txt")
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(prefix) && n.ends_with(suffix))
            })
            .collect();
        if fixed.is_file() {
            return Ok(fixed);
        }
        ensure!(
            candidates.len() == 1,
            "模型目录中 {prefix}* 文件应恰好一个，实际 {} 个：{}",
            candidates.len(),
            candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        );
        Ok(candidates[0].clone())
    };
    // tokens 用 txt 后缀；onnx 三件套用 onnx 后缀。
    let tokens = dir.join("tokens.txt");
    ensure!(tokens.is_file(), "模型文件缺失: {}", tokens.display());
    let encoder = find("encoder", "onnx")?;
    let decoder = find("decoder", "onnx")?;
    let joiner = find("joiner", "onnx")?;
    Ok((encoder, decoder, joiner, tokens))
}

/// 便于在配置层校验目录（无 sherpa-onnx 依赖时也可调用）。
pub fn validate_model_dir(dir: &Path) -> Result<Vec<PathBuf>> {
    let (encoder, decoder, joiner, tokens) = discover_model_files(dir)?;
    Ok(vec![encoder, decoder, joiner, tokens])
}

/// 用真实 VoxNexus 模型识别一个 16 kHz 单声道 WAV，返回带时间戳的事件流。
/// 供 CLI `--asr-wav` 验证真实推理链路。
pub fn transcribe_wav(
    wav: &Path,
    model_dir: &Path,
    threads: i32,
) -> Result<Vec<(u64, AsrEvent)>> {
    transcribe_wav_with_mode(wav, model_dir, threads, AsrLanguageMode::configured()?)
}

pub fn transcribe_wav_with_mode(
    wav: &Path, model_dir: &Path, threads: i32, mode: AsrLanguageMode,
) -> Result<Vec<(u64, AsrEvent)>> {
    use crate::audio::{AudioSource, WavSource};

    check_model_dir(model_dir)?;
    let mut source = WavSource::load(wav, Some(SAMPLE_RATE), 20)?;
    ensure!(
        source.sample_rate() == SAMPLE_RATE,
        "VoxNexus 需要 {SAMPLE_RATE} Hz，WAV 源为 {} Hz",
        source.sample_rate()
    );
    let mut asr = VoxNexusAsr::load_with_mode(model_dir, threads, mode)?;
    asr.start()?;

    let mut out = Vec::new();
    let mut now = 0u64;
    while let Some(frame) = source.read()? {
        for ev in asr.push_audio(&frame)? {
            out.push((now, ev));
        }
        now += frame.duration_ms();
    }
    for ev in asr.finish()? {
        out.push((now, ev));
    }
    Ok(out)
}

fn check_model_dir(dir: &Path) -> Result<()> {
    validate_model_dir(dir).map(|_| ())
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
