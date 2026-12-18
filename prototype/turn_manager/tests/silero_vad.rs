//! Silero VAD 真实模型测试。默认忽略：需本地 models/silero-vad/silero_vad.onnx。
#![cfg(feature = "silero-vad")]
use std::path::Path;
use turn_manager::asr::AudioFrame;
use turn_manager::vad::{SileroVad, VadEngine, VadEvent};

fn model_path() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("models/silero-vad/silero_vad.onnx").leak()
}

fn frame(samples: Vec<f32>) -> AudioFrame {
    AudioFrame::new(samples, 16000)
}

/// 读取 16-bit PCM 单声道 WAV（测试样本固定为此格式）。
fn read_wav_mono_16k(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).expect("测试语音样本缺失");
    let mut pos = 12usize; // 跳过 RIFF header
    let mut data = Vec::new();
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        if id == b"data" {
            data = bytes[pos..pos + size].to_vec();
            break;
        }
        pos += size + (size % 2);
    }
    data.chunks_exact(2)
        .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
        .collect()
}

#[test]
#[ignore = "requires local silero_vad.onnx"]
fn loads_model_and_reports_detection() {
    let mut vad = SileroVad::load(model_path()).expect("Silero VAD 应能加载本地模型");
    assert_eq!(vad.name(), "silero-vad");
    assert_eq!(vad.probability(), 0.0);

    // 纯静音：不应产生语音开始事件。
    let silence = frame(vec![0.0; 16000]);
    let ev = vad.push_audio(&silence).unwrap();
    assert!(!ev.contains(&VadEvent::SpeechStart));
    assert!(!ev.contains(&VadEvent::SpeechActive));

    // 真实中文语音样本（models/silero-vad/test_speech.wav），应触发语音开始。
    // Silero 对人声训练，纯正弦音会被判为噪声，故不用合成音。
    let speech = read_wav_mono_16k(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("models/silero-vad/test_speech.wav"),
    );
    let mut started = false;
    let mut ended = false;
    for chunk in speech.chunks(16000) {
        for ev in vad.push_audio(&frame(chunk.to_vec())).unwrap() {
            if ev == VadEvent::SpeechStart { started = true; }
            if ev == VadEvent::SpeechEnd { ended = true; }
        }
    }
    assert!(started, "真实人声应触发 SpeechStart");
    assert!(ended, "语音段结束应触发 SpeechEnd");

    // 冲刷尾部并复位。
    vad.flush();
    vad.reset().unwrap();
    assert_eq!(vad.probability(), 0.0);
}
