use turn_manager::asr::{final_, partial, AudioFrame, MockAsr};
use turn_manager::vad::{MockVad, VadEvent};
use turn_manager::voice::pipeline::{PipelineEvent, VoicePipeline};
use turn_manager::{Action, MockDecision, MockLlm, Persona, State, TurnManager};

fn pipeline(
    asr: MockAsr,
    vad: MockVad,
) -> VoicePipeline<MockDecision, MockLlm, MockAsr, MockVad> {
    let persona = Persona {
        prompt: "default".into(),
        interrupt: false,
        competitive_refuse: 0.0,
    };
    let manager = TurnManager::new(MockDecision, MockLlm, persona).with_thinking();
    VoicePipeline::new(manager, asr, vad)
}

/// 让数字人进入播放状态：喂一个终稿问题。
fn enter_speaking(p: &mut VoicePipeline<MockDecision, MockLlm, MockAsr, MockVad>, now: u64) {
    let _ = p.manager.input("请介绍一下你自己", turn_manager::Input::Text, now);
    // 推进到 Thinking/Speaking
    for _ in 0..200 {
        let _ = p.manager.advance(p.manager.turn_id(), 40, true);
        if p.manager.state() == State::Speaking {
            break;
        }
    }
    assert_eq!(p.manager.state(), State::Speaking, "应先进入播放态");
}

#[test]
fn vad_freezes_playback_without_yielding() {
    let asr = MockAsr::new().push(vec![]);
    let vad = MockVad::new().push(vec![VadEvent::SpeechStart], 0.9);
    let mut p = pipeline(asr, vad);
    p.start().unwrap();
    enter_speaking(&mut p, 0);
    let turn_before = p.manager.turn_id();

    let frame = AudioFrame::silence(20, 16000);
    let events = p.push_audio(&frame, 100).unwrap();
    assert!(events.contains(&PipelineEvent::SoftFreeze));
    assert!(p.is_soft_frozen());
    // 关键：临时冻结不改变话轮状态、不触发让话。
    assert_eq!(p.manager.state(), State::Speaking);
    assert_eq!(p.manager.turn_id(), turn_before);
    assert_eq!(p.freeze_count, 1);
    // 冻结期间 tick 不播放。
    assert_eq!(p.tick(), None);
}

#[test]
fn final_resumes_playback() {
    let asr = MockAsr::new()
        .push(vec![])
        .push(vec![final_("请介绍一下你自己", None, 1)]);
    let vad = MockVad::new()
        .push(vec![VadEvent::SpeechStart], 0.9)
        .push(vec![VadEvent::SpeechActive], 0.9);
    let mut p = pipeline(asr, vad);
    p.start().unwrap();
    enter_speaking(&mut p, 0);

    let frame = AudioFrame::silence(20, 16000);
    let _ = p.push_audio(&frame, 100).unwrap();
    assert!(p.is_soft_frozen());
    let events = p.push_audio(&frame, 200).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        PipelineEvent::Asr { final_: true, .. }
    )));
    assert!(!p.is_soft_frozen(), "终稿到达后解除冻结");
}

#[test]
fn low_probability_vad_does_not_freeze() {
    let asr = MockAsr::new().push(vec![]);
    // 概率 0.2 低于阈值 0.5，视为噪声。
    let vad = MockVad::new().push(vec![VadEvent::SpeechStart], 0.2);
    let mut p = pipeline(asr, vad);
    p.start().unwrap();
    enter_speaking(&mut p, 0);

    let events = p.push_audio(&AudioFrame::silence(20, 16000), 100).unwrap();
    assert!(!events.contains(&PipelineEvent::SoftFreeze));
    assert!(!p.is_soft_frozen());
}

#[test]
fn partial_does_not_commit_final_decision() {
    let asr = MockAsr::new().push(vec![partial("我想问一下", None, 1)]);
    let vad = MockVad::new().push(vec![], 0.0);
    let mut p = pipeline(asr, vad);
    p.start().unwrap();

    let events = p.push_audio(&AudioFrame::silence(20, 16000), 10).unwrap();
    // 中间稿走 Hold，不产生正式回复。
    assert!(events.iter().any(|e| matches!(
        e,
        PipelineEvent::Asr {
            action: Action::Hold,
            final_: false,
            ..
        }
    )));
    assert!(p.manager.history().is_empty(), "中间稿不应写入历史");
    assert_eq!(p.manager.timeout(1000), None);
}

#[test]
fn flush_deduplicates_by_utterance_not_text() {
    use turn_manager::asr::AsrEvent;
    use turn_manager::voice::pipeline::TranscriptGate;
    let mut gate = TranscriptGate::default();
    let first = final_("你好", None, 2);
    let mut next = first.clone();
    if let AsrEvent::Final(r) = &mut next { r.utterance_id += 1; }
    let results = gate.accept(vec![first, final_("你好啊", None, 3), next]).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].text, results[1].text);
    assert_ne!(results[0].utterance_id, results[1].utterance_id);
}

#[test]
fn finish_forwards_pending_question_only_once() {
    let asr = MockAsr::new().push(vec![final_("今天天气怎么样？", None, 1), final_("今天天气怎么样？", None, 2)]);
    let mut p = pipeline(asr, MockVad::new());
    p.start().unwrap();
    let events = p.finish(1000).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(p.manager.history().len(), 1);
}
