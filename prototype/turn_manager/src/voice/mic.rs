//! 实时麦克风识别（feature `mic` + `asr-voxnexus`）。
//! 麦克风采集 → VoxNexus 流式识别 → 实时打印中间稿/终稿。
//! 采集与识别解耦：AudioSource 拉取帧，AsrEngine 消费帧；退出时冲刷尾音。
use crate::asr::{AsrEngine, AsrEvent, VoxNexusAsr};
use crate::audio::{list_input_devices, AudioSource, MicrophoneSource};
use anyhow::{anyhow, Result};
use std::io::{self, BufRead};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 列出可用麦克风设备。
pub fn list_devices() -> Result<()> {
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

/// 实时识别主循环。device_hint 为设备名子串（None 用默认设备）。
/// 按回车或输入 q 结束；结束时冲刷尾音并输出终稿。
pub fn run_mic(device_hint: Option<&str>, model_dir: &Path, threads: i32) -> Result<()> {
    run_mic_with_mode(device_hint, model_dir, threads, super::config::AsrLanguageMode::configured()?)
}

pub fn run_mic_with_mode(
    device_hint: Option<&str>, model_dir: &Path, threads: i32, mode: super::config::AsrLanguageMode,
) -> Result<()> {
    let sample_rate = 16000u32;
    let frame_ms = 20u32;

    let mut mic = MicrophoneSource::open(device_hint, sample_rate, frame_ms)?;
    println!(
        "麦克风：{} | {} Hz | {} ms/帧",
        mic.name(),
        mic.sample_rate(),
        mic.frame_ms()
    );
    println!("加载 VoxNexus 模型：{}", model_dir.display());
    let mut asr = VoxNexusAsr::load_with_mode(model_dir, threads, mode)?;
    asr.start()?;
    println!("开始实时识别。对着麦克风说话；按回车或输入 q 结束。\n");

    // stdin 监听线程：任意一行输入都视为结束指令。
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _ = io::stdin().lock().lines().next();
        let _ = ctrl_tx.send(());
    });

    let started = Instant::now();
    let mut last_partial = String::new();
    let mut got_final = false;
    loop {
        // 先检查退出信号（非阻塞）。
        if ctrl_rx.try_recv().is_ok() {
            break;
        }
        match mic.read()? {
            Some(frame) => {
                let events = asr.push_audio(&frame)?;
                for ev in events {
                    match ev {
                        AsrEvent::SpeechStart => {
                            println!("\r[检测到语音]                    ");
                        }
                        AsrEvent::Partial(r) => {
                            // 中间稿覆盖式刷新，用 \r 回到行首。
                            if r.text != last_partial {
                                print!("\r中间稿: {:<40}", r.text);
                                let _ = io::Write::flush(&mut io::stdout());
                                last_partial = r.text;
                            }
                        }
                        AsrEvent::Final(r) => {
                            let secs = started.elapsed().as_secs_f64();
                            println!("\r终稿 [{secs:6.2}s]: {}", r.text);
                            last_partial.clear();
                            got_final = true;
                        }
                        AsrEvent::SpeechEnd => {
                            // 一段话说完，VoxNexus 已给出终稿。
                        }
                        AsrEvent::Error(e) => eprintln!("\n[ASR 错误] {e}"),
                    }
                }
            }
            None => {
                // 无音频帧时短暂休眠，避免忙等。
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    println!("\n\n结束采集，冲刷尾音…");
    let tail = asr.finish()?;
    let mut final_text = String::new();
    for ev in tail {
        if let AsrEvent::Final(r) = ev {
            if !r.text.is_empty() {
                final_text = r.text;
            }
        }
    }
    if !final_text.is_empty() {
        println!("最终识别: {}", final_text);
    } else if !got_final {
        println!("（未得到有效的最终识别结果）");
    }

    let _ = mic.close();
    Ok(())
}

/// 便于在 feature 未完全启用时给出明确提示。
pub fn mic_requires_features() -> anyhow::Error {
    anyhow!("--mic 需要同时启用 mic 与 asr-voxnexus feature：cargo run --features \"mic,asr-voxnexus\" -- --mic")
}
