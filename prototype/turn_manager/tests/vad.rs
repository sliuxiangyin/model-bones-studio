use turn_manager::asr::AudioFrame;
use turn_manager::vad::{MockVad, VadEvent, VadEngine};

#[test]
fn mock_vad_emits_speech_lifecycle() {
    let mut vad = MockVad::new()
        .push(vec![VadEvent::SpeechStart], 0.8)
        .push(vec![VadEvent::SpeechActive], 0.9)
        .push(vec![VadEvent::SpeechPause], 0.2)
        .push(vec![VadEvent::SpeechEnd], 0.1);
    let frame = AudioFrame::silence(20, 16000);
    assert_eq!(vad.push_audio(&frame).unwrap(), vec![VadEvent::SpeechStart]);
    assert_eq!(vad.push_audio(&frame).unwrap(), vec![VadEvent::SpeechActive]);
    assert_eq!(vad.push_audio(&frame).unwrap(), vec![VadEvent::SpeechPause]);
    assert_eq!(vad.push_audio(&frame).unwrap(), vec![VadEvent::SpeechEnd]);
    assert_eq!(vad.probability(), 0.1);
}

#[test]
fn vad_reset_clears_script() {
    let mut vad = MockVad::new().push(vec![VadEvent::SpeechStart], 0.7);
    vad.reset().unwrap();
    assert!(vad.push_audio(&AudioFrame::silence(20, 16000))
        .unwrap()
        .is_empty());
    assert_eq!(vad.probability(), 0.0);
}
