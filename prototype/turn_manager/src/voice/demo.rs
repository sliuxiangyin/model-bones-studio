//! CLI 语音管线演示：WAV → VAD → ASR → 话轮，打印事件时间线。
//! 使用 MockAsr（脚本识别流）与 MockVad，便于在无模型/无麦克风环境验证编排。
//! 真实模型接入见需求文档 P2/P3；本演示验证 P4/P5 的编排逻辑。
use crate::asr::{final_, partial, AsrEvent, MockAsr};
use crate::audio::{AudioSource, WavSource};
use crate::vad::{MockVad, VadEvent};
use crate::voice::pipeline::{PipelineEvent, VoicePipeline};
use crate::{MockDecision, MockLlm, Persona, TurnManager};
use anyhow::Result;
use std::path::Path;

pub fn run_voice_demo(wav: &Path) -> Result<()> {
    let mut source = WavSource::load(wav, Some(16000), 20)?;
    println!("语音管线演示：{}", source.name());
    println!("采样率 {} Hz，时长 {} ms\n", source.sample_rate(), source.total_duration_ms());

    // 脚本：第 2 帧开始识别中间稿，第 4 帧给终稿。
    let asr = MockAsr::new()
        .push(vec![])
        .push(vec![])
        .push(vec![AsrEvent::SpeechStart, partial("我想问一下", None, 1)])
        .push(vec![partial("我想问一下明天的天气", None, 2)])
        .push(vec![final_("我想问一下明天的天气怎么样？", None, 3)])
        .push(vec![AsrEvent::SpeechEnd]);
    // VAD：第 2 帧检测到人声，第 4 帧停顿，第 6 帧结束。
    let vad = MockVad::new()
        .push(vec![], 0.0)
        .push(vec![], 0.0)
        .push(vec![VadEvent::SpeechStart], 0.9)
        .push(vec![VadEvent::SpeechActive], 0.9)
        .push(vec![VadEvent::SpeechPause], 0.6)
        .push(vec![VadEvent::SpeechEnd], 0.1);

    let persona = Persona {
        prompt: "default".into(),
        interrupt: false,
        competitive_refuse: 0.0,
    };
    let manager = TurnManager::new(MockDecision, MockLlm, persona);
    let mut pipeline = VoicePipeline::new(manager, asr, vad);
    pipeline.start()?;

    let mut now = 0u64;
    let mut frame_idx = 0;
    while let Some(frame) = source.read()? {
        let events = pipeline.push_audio(&frame, now)?;
        for ev in &events {
            print_event(frame_idx, now, ev);
        }
        // 播放一帧（临时冻结时不输出）。
        if let Some(c) = pipeline.tick() {
            print!("{c}");
        }
        now += frame.duration_ms();
        frame_idx += 1;
        if frame_idx > 32 {
            break;
        }
    }
    println!("\n\n--- 会话结束 ---");
    println!("临时冻结次数：{}", pipeline.freeze_count);
    println!("历史轮次：{}", pipeline.manager.history().len());
    Ok(())
}

fn print_event(frame: usize, now: u64, ev: &PipelineEvent) {
    match ev {
        PipelineEvent::SoftFreeze => println!("[{now:>5}ms #{frame:<2}] VAD   临时冻结播放（等待 ASR 决策）"),
        PipelineEvent::VadSpeechEnd => println!("[{now:>5}ms #{frame:<2}] VAD   语音片段结束"),
        PipelineEvent::AsrSpeechStart => println!("[{now:>5}ms #{frame:<2}] ASR   检测到语音"),
        PipelineEvent::AsrSpeechEnd => println!("[{now:>5}ms #{frame:<2}] ASR   输入结束"),
        PipelineEvent::Asr {
            action,
            final_,
            text,
        } => println!(
            "[{now:>5}ms #{frame:<2}] ASR   {} \"{}\" → {:?}",
            if *final_ { "终稿" } else { "中间稿" },
            text,
            action
        ),
        PipelineEvent::Error(msg) => println!("[{now:>5}ms #{frame:<2}] ERROR {msg}"),
    }
}
