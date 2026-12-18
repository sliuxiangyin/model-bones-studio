use turn_manager::asr::AsrResult;
use turn_manager::voice::bridge::{
    to_input, CONF_FINAL_NO_MODEL, CONF_PARTIAL_NO_MODEL,
};
use turn_manager::Input;

#[test]
fn final_without_confidence_passes_asr_gate() {
    let r = AsrResult {
        text: "我明天想去北京旅游".into(),
        is_final: true,
        confidence: None,
        ..Default::default()
    };
    let (text, input) = to_input(&r);
    assert_eq!(text, "我明天想去北京旅游");
    assert_eq!(input, Input::Final(CONF_FINAL_NO_MODEL));
    assert!(CONF_FINAL_NO_MODEL >= 0.85, "终稿需越过 ASR 门控");
}

#[test]
fn partial_without_confidence_stays_held() {
    let r = AsrResult {
        text: "我明天想".into(),
        is_final: false,
        confidence: None,
        ..Default::default()
    };
    let (_, input) = to_input(&r);
    assert_eq!(input, Input::Partial(CONF_PARTIAL_NO_MODEL));
    assert!(CONF_PARTIAL_NO_MODEL < 0.65, "中间稿应继续防抖");
}

#[test]
fn real_confidence_is_passed_through_unchanged() {
    let r = AsrResult {
        text: "你好".into(),
        is_final: true,
        confidence: Some(0.72),
        ..Default::default()
    };
    let (_, input) = to_input(&r);
    assert_eq!(input, Input::Final(0.72));
}
