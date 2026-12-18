//! CPAL 实时麦克风采集（可选 feature `mic`）。
//! 采集回调只做「转换 + 切帧 + 入队」，不执行识别、不阻塞，符合 AudioSource 的拉取模型。
use super::resample;
use crate::asr::AudioFrame;
use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use std::sync::mpsc::{self, Receiver};

/// 枚举系统音频输入设备名称。
pub fn list_input_devices() -> Result<Vec<String>> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    for dev in host
        .input_devices()
        .map_err(|e| anyhow!("枚举音频输入设备失败: {e}"))?
    {
        if let Ok(desc) = dev.description() {
            names.push(desc.name().to_owned());
        }
    }
    Ok(names)
}

fn device_name(dev: &Device) -> String {
    dev.description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "<unknown>".into())
}

/// 打开默认输入设备，或按名称子串匹配（大小写不敏感）。
pub struct MicrophoneSource {
    name: String,
    sample_rate: u32,
    frame_ms: u32,
    rx: Receiver<AudioFrame>,
    // Stream 必须保持存活，drop 即停止采集。
    stream: Option<Stream>,
}

impl MicrophoneSource {
    pub fn open(device_hint: Option<&str>, target_rate: u32, frame_ms: u32) -> Result<Self> {
        let host = cpal::default_host();
        let device = match device_hint {
            None => host
                .default_input_device()
                .ok_or_else(|| anyhow!("没有默认输入设备；请用 --mic-device 指定"))?,
            Some(hint) => {
                let h = hint.to_lowercase();
                host.input_devices()
                    .map_err(|e| anyhow!("枚举输入设备失败: {e}"))?
                    .find(|d| device_name(d).to_lowercase().contains(&h))
                    .ok_or_else(|| anyhow!("未找到匹配 \"{hint}\" 的输入设备"))?
            }
        };
        let name = device_name(&device);

        // 选一个设备支持的输入格式，优先 f32，其次 i16，再 u16。
        let supported = device
            .supported_input_configs()
            .map_err(|e| anyhow!("读取设备支持格式失败: {e}"))?
            .collect::<Vec<_>>();
        anyhow::ensure!(!supported.is_empty(), "设备 {name} 未报告任何输入格式");
        let range = supported
            .iter()
            .find(|f| f.sample_format() == SampleFormat::F32)
            .or_else(|| supported.iter().find(|f| f.sample_format() == SampleFormat::I16))
            .or_else(|| supported.iter().find(|f| f.sample_format() == SampleFormat::U16))
            .ok_or_else(|| anyhow!("设备 {name} 无 f32/i16/u16 输入格式"))?;
        let sample_format = range.sample_format();
        let channels = range.channels() as usize;
        let min_rate = range.min_sample_rate();
        let max_rate = range.max_sample_rate();

        // 尽量用目标采样率；不支持时回退到最接近设备范围的值，采集后再重采样。
        let actually_rate = if min_rate <= target_rate && target_rate <= max_rate {
            target_rate
        } else {
            target_rate.clamp(min_rate, max_rate)
        };
        let need_resample = actually_rate != target_rate;
        let config = StreamConfig {
            channels: channels as u16,
            sample_rate: actually_rate,
            buffer_size: cpal::BufferSize::Default,
        };

        let (tx, rx) = mpsc::channel::<AudioFrame>();
        let frame_len = (target_rate as usize * frame_ms as usize / 1000).max(1);

        // WASAPI 偶发 DATA_DISCONTINUITY（音频帧不连续）属无害抖动，GetBuffer 仍继续供数。
        // 这类抖动不表示采集中断，直接静默丢弃，避免控制台/GUI 把它误读成"错误"；
        // 其他真实错误仍即时输出。
        let error_callback = move |err: cpal::Error| {
            let msg = err.to_string();
            if msg.contains("underrun or overrun") {
                return;
            }
            eprintln!("[CPAL] 采集错误: {msg}");
        };

        // 回调里的跨帧累积缓冲（样本已转 mono f32）。
        let mut carry: Vec<f32> = Vec::with_capacity(frame_len * 2);
        let stream = device
            .build_input_stream_raw(
                config,
                sample_format,
                move |data: &cpal::Data, _| {
                    let mono = decode_mono(data, sample_format, channels);
                    let samples = if need_resample {
                        resample(&mono, actually_rate, target_rate)
                    } else {
                        mono
                    };
                    carry.extend_from_slice(&samples);
                    while carry.len() >= frame_len {
                        let frame: Vec<f32> = carry.drain(..frame_len).collect();
                        if tx.send(AudioFrame::new(frame, target_rate)).is_err() {
                            break;
                        }
                    }
                },
                error_callback,
                None,
            )
            .with_context(|| format!("无法为设备 {name} 建立采集流"))?;
        stream
            .play()
            .with_context(|| format!("无法启动设备 {name} 采集"))?;

        Ok(Self {
            name,
            sample_rate: target_rate,
            frame_ms,
            rx,
            stream: Some(stream),
        })
    }

    pub fn frame_ms(&self) -> u32 {
        self.frame_ms
    }
}

impl super::AudioSource for MicrophoneSource {
    fn name(&self) -> &str {
        &self.name
    }
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    /// 非阻塞读取：有音频帧就返回，没有则返回 Ok(None)。
    fn read(&mut self) -> Result<Option<AudioFrame>> {
        match self.rx.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) if self.stream.is_none() => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow!("麦克风采集线程已断开")),
        }
    }
    fn close(&mut self) -> Result<()> {
        drop(self.stream.take());
        Ok(())
    }
}

/// 把 CPAL 原始字节按样本格式解码为 f32，多声道取平均成单声道。
fn decode_mono(data: &cpal::Data, format: SampleFormat, channels: usize) -> Vec<f32> {
    let ch = channels.max(1);
    let samples = match format {
        SampleFormat::F32 => data
            .as_slice::<f32>()
            .map(|s| s.to_vec())
            .unwrap_or_default(),
        SampleFormat::I16 => data
            .as_slice::<i16>()
            .map(|s| s.iter().map(|&v| v as f32 / 32768.0).collect())
            .unwrap_or_default(),
        SampleFormat::U16 => data
            .as_slice::<u16>()
            .map(|s| s.iter().map(|&v| (v as f32 - 32768.0) / 32768.0).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    if ch == 1 {
        return samples;
    }
    samples
        .chunks(ch)
        .map(|frame| frame.iter().sum::<f32>() / ch as f32)
        .collect()
}
