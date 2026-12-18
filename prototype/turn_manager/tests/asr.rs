use turn_manager::asr::*;

#[test]
fn mock_emits_scripted_events_in_order() {
    let mut asr = MockAsr::new()
        .push(vec![AsrEvent::SpeechStart])
        .push(vec![partial("我明天", Some(0.5), 1)])
        .push(vec![partial("我明天想去北京", None, 2)])
        .push(vec![final_("我明天想去北京旅游", None, 3)])
        .push(vec![AsrEvent::SpeechEnd]);
    asr.start().unwrap();

    let frame = AudioFrame::silence(20, 16000);
    assert_eq!(asr.push_audio(&frame).unwrap(), vec![AsrEvent::SpeechStart]);
    assert_eq!(
        asr.push_audio(&frame).unwrap(),
        vec![partial("我明天", Some(0.5), 1)]
    );
    // 无置信度结果必须保留为 None，不得被伪造为分数。
    let third = asr.push_audio(&frame).unwrap();
    match &third[0] {
        AsrEvent::Partial(r) => {
            assert_eq!(r.confidence, None);
            assert_eq!(r.revision, 2);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert_eq!(
        asr.finish().unwrap(),
        vec![final_("我明天想去北京旅游", None, 3)]
    );
}

#[test]
fn capabilities_declare_confidence_absence() {
    let caps = AsrCapabilities::default();
    assert!(caps.streaming);
    assert!(caps.partial_results);
    assert!(!caps.confidence, "无置信度模型默认不声明 confidence");
    assert_eq!(caps.sample_rate, 16000);
}

#[test]
fn reset_clears_script_and_requires_restart() {
    let mut asr = MockAsr::new().push(vec![AsrEvent::SpeechStart]);
    asr.start().unwrap();
    asr.reset().unwrap();
    // 重置后未 start 的新会话应报错，而不是静默返回空。
    assert!(asr
        .push_audio(&AudioFrame::silence(20, 16000))
        .is_err());
}

#[cfg(feature = "asr-voxnexus")]
#[test]
#[ignore = "requires local VoxNexus weights and mixed-language test_speech.wav"]
fn chinese_only_blocks_english_in_partial_and_final_results() {
    use turn_manager::{asr::AsrModel, voice::config::AsrLanguageMode::{Auto, ChineseOnly}};
    let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("models");
    let wav = models.join("silero-vad/test_speech.wav");
    let online = models.join("voxnexus-zh-int8");
    let offline = models.join("voxnexus-zh-int8.offline-backup");
    let mut dirs = vec![
        AsrModel::VoxNexus.directory(),
        AsrModel::ZipformerZh.directory(),
    ];
    if offline.is_dir() {
        dirs.push(offline);
    }
    dirs.retain(|d| d.is_dir());
    for dir in dirs {
        // 新模型与 VoxNexus 语言约束都要求输出偏置可被调整。
        let files = validate_model_dir(&dir).unwrap();
        let streaming = detect_streaming(&files[0]).unwrap();
        let has_english = |text: &str| text.chars().any(|c| c.is_ascii_alphabetic());
        let baseline = transcribe_wav_with_mode(&wav, &dir, 2, Auto).unwrap();
        assert!(baseline.iter().any(|(_, ev)| {
            matches!(ev, AsrEvent::Final(r) if has_english(&r.text))
        }), "混说基线未检出英文，无法验证约束");
        let mut saw_partial = false;
        let mut saw_han = false;
        for (_, ev) in transcribe_wav_with_mode(&wav, &dir, 2, ChineseOnly).unwrap() {
            let result = match ev {
                AsrEvent::Partial(r) => {
                    saw_partial |= !r.text.is_empty();
                    r
                }
                AsrEvent::Final(r) => {
                    saw_han |= r.text.chars().any(|c| matches!(c, '一'..='鿿'));
                    r
                }
                AsrEvent::Error(err) => panic!("{err}"),
                _ => continue,
            };
            assert!(!has_english(&result.text), "{}: {}", dir.display(), result.text);
        }
        assert!(saw_han, "强制中文必须保留有效终稿");
        assert!(!streaming || saw_partial, "流式模型必须产出中间稿");
    }
}

#[test]
fn audio_frame_duration_and_silence() {
    let frame = AudioFrame::silence(1500, 16000);
    assert_eq!(frame.samples.len(), 24000);
    assert_eq!(frame.duration_ms(), 1500);
    assert!(frame.samples.iter().all(|s| *s == 0.0));
}
