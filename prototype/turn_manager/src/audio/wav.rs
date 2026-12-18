//! 轻量 WAV 文件源：解析 16-bit PCM，按帧切分，可选重采样。
//! 用于离线验证模型加载与识别质量，也可模拟实时输入。
use super::*;
use anyhow::{ensure, Context, Result};

#[derive(Debug)]
pub struct WavSource {
    name: String,
    samples: Vec<f32>,
    sample_rate: u32,
    cursor: usize,
    frame_size: usize,
    target_rate: u32,
    closed: bool,
}

impl WavSource {
    /// 加载 WAV。target_rate=None 时保持文件采样率。
    pub fn load(path: &std::path::Path, target_rate: Option<u32>, frame_ms: u32) -> Result<Self> {
        let bytes = std::fs::read(path)
            .with_context(|| format!("读取 WAV 失败: {}", path.display()))?;
        let (samples, sample_rate) = parse_pcm16_wav(&bytes)?;
        let target_rate = target_rate.unwrap_or(sample_rate);
        let samples = super::resample(&samples, sample_rate, target_rate);
        let frame_size = (target_rate as u64 * frame_ms as u64 / 1000) as usize;
        ensure!(frame_size > 0, "frame_ms 过小");
        Ok(Self {
            name: path.to_string_lossy().into_owned(),
            samples,
            sample_rate: target_rate,
            cursor: 0,
            frame_size,
            target_rate,
            closed: false,
        })
    }

    pub fn with_target_rate(mut self, rate: u32) -> Self {
        if rate != self.target_rate {
            self.samples = super::resample(&self.samples, self.target_rate, rate);
            self.target_rate = rate;
            self.sample_rate = rate;
            self.frame_size = (rate as u64 * 20 / 1000) as usize;
        }
        self
    }

    pub fn total_duration_ms(&self) -> u64 {
        self.samples.len() as u64 * 1000 / self.sample_rate.max(1) as u64
    }
}

impl AudioSource for WavSource {
    fn name(&self) -> &str {
        &self.name
    }
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    fn read(&mut self) -> Result<Option<AudioFrame>> {
        if self.closed || self.cursor >= self.samples.len() {
            return Ok(None);
        }
        let end = (self.cursor + self.frame_size).min(self.samples.len());
        let frame = AudioFrame::new(self.samples[self.cursor..end].to_vec(), self.sample_rate);
        self.cursor = end;
        Ok(Some(frame))
    }
    fn close(&mut self) -> Result<()> {
        self.closed = true;
        Ok(())
    }
}

/// 解析 16-bit PCM WAV，返回 (归一化 f32 采样, 采样率)。仅支持单声道；
/// 双声道取平均。不支持的格式明确报错。
fn parse_pcm16_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32)> {
    ensure!(bytes.len() >= 44, "WAV 文件过短");
    ensure!(&bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE", "不是有效 WAV");
    let mut pos = 12usize;
    let mut sample_rate = 0u32;
    let mut channels = 0u16;
    let mut bits = 0u16;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = &bytes[pos + 8..(pos + 8 + size).min(bytes.len())];
        match id {
            b"fmt " => {
                ensure!(body.len() >= 16, "fmt 块过短");
                let format = u16::from_le_bytes([body[0], body[1]]);
                ensure!(format == 1, "仅支持 PCM 格式 WAV");
                channels = u16::from_le_bytes([body[2], body[3]]);
                sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                bits = u16::from_le_bytes([body[14], body[15]]);
            }
            b"data" => data = Some(body),
            _ => {}
        }
        pos += 8 + size + (size & 1); // 偶数字节对齐
    }
    ensure!(sample_rate > 0, "WAV 缺少采样率");
    ensure!(bits == 16, "仅支持 16-bit WAV，实际 {bits} bit");
    let data = data.context("WAV 缺少 data 块")?;
    ensure!(channels == 1 || channels == 2, "仅支持单/双声道，实际 {channels}");
    let bytes_per_sample = 2 * channels as usize;
    let frame_count = data.len() / bytes_per_sample;
    let mut out = Vec::with_capacity(frame_count);
    for i in 0..frame_count {
        let base = i * bytes_per_sample;
        let mut sum = 0f32;
        for c in 0..channels as usize {
            let raw = i16::from_le_bytes([data[base + c * 2], data[base + c * 2 + 1]]);
            sum += raw as f32 / 32768.0;
        }
        out.push(sum / channels as f32);
    }
    Ok((out, sample_rate))
}
