use std::io::Write;
use turn_manager::asr::AudioFrame;
use turn_manager::audio::{resample, AudioSource, WavSource};

/// 生成 16kHz 单声道 16-bit PCM WAV：0.2 秒 1000Hz 正弦波。
fn write_test_wav(path: &std::path::Path, sample_rate: u32, secs: f32) {
    let n = (sample_rate as f32 * secs) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sample_rate as f32).sin();
        data.extend_from_slice(&((v * 8000.0) as i16).to_le_bytes());
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&((36 + data.len()) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());   // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes());   // mono
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&data);
    let mut f = std::fs::File::create(path).unwrap();
    f.write_all(&bytes).unwrap();
}

#[test]
fn wav_source_reads_frames_in_order() {
    let dir = std::env::temp_dir().join("turn_manager_wav_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tone.wav");
    write_test_wav(&path, 16000, 0.2);

    let mut src = WavSource::load(&path, None, 20).unwrap();
    assert_eq!(src.sample_rate(), 16000);
    assert!(src.total_duration_ms() >= 190 && src.total_duration_ms() <= 210);
    let mut count = 0;
    let mut total = 0;
    while let Some(frame) = src.read().unwrap() {
        count += 1;
        total += frame.samples.len();
    }
    assert!(count >= 9 && count <= 11, "0.2s / 20ms ≈ 10 帧，实际 {count}");
    assert_eq!(total, 3200);
    src.close().unwrap();
    assert!(src.read().unwrap().is_none());
}

#[test]
fn wav_source_reports_missing_file() {
    let err = WavSource::load(
        std::path::Path::new("D:/nonexistent/missing.wav"),
        None,
        20,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("读取 WAV 失败"));
}

#[test]
fn resample_changes_length_and_keeps_silence() {
    let silence = vec![0.0f32; 16000]; // 1s @ 16k
    let up = resample(&silence, 16000, 8000);
    assert_eq!(up.len(), 8000);
    assert!(up.iter().all(|s| *s == 0.0));
    let same = resample(&[0.1, 0.2, 0.3], 16000, 16000);
    assert_eq!(same, vec![0.1, 0.2, 0.3]);
}

#[test]
fn audio_frame_reports_duration() {
    let f = AudioFrame::new(vec![0.0; 1600], 16000);
    assert_eq!(f.duration_ms(), 100);
}
