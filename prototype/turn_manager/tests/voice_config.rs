use turn_manager::asr::check_model_dir;
use turn_manager::voice::VoiceConfig;

#[test]
fn language_default_override_and_typo() {
    use turn_manager::voice::config::AsrLanguageMode::*;
    assert_eq!(VoiceConfig::from_str("{}").unwrap().asr.language_mode, ChineseFirst);
    for (name, mode) in [("auto", Auto), ("chinese_only", ChineseOnly), ("chinese_first", ChineseFirst)] {
        let cfg = serde_json::json!({"asr":{"provider":"voxnexus", "language_mode":name}});
        assert_eq!(VoiceConfig::from_str(&cfg.to_string()).unwrap().asr.language_mode, mode);
    }
    assert!(VoiceConfig::from_str(r#"{"asr":{"provider":"voxnexus","language_mode":"typo"}}"#).is_err());
}

const SAMPLE: &str = r#"{
  "audio": { "sample_rate": 16000, "frame_ms": 20, "pre_roll_ms": 300 },
  "vad": {
    "provider": "silero", "model_dir": "models/silero-vad",
    "threshold": 0.5, "min_speech_ms": 100, "silence_ms": 500
  },
  "asr": {
    "provider": "voxnexus", "model_dir": "models/voxnexus-zh-int8",
    "threads": 2,
    "options": { "decoding_method": "modified_beam_search", "max_active_paths": 4, "blank_penalty": 0.6 }
  },
  "eot": { "provider": "firered", "threshold": 0.5 }
}"#;

#[test]
fn parses_requirement_sample_config() {
    let cfg = VoiceConfig::from_str(SAMPLE).unwrap();
    assert_eq!(cfg.audio.sample_rate, 16000);
    assert_eq!(cfg.vad.provider, "silero");
    assert_eq!(cfg.asr.provider, "voxnexus");
    assert_eq!(cfg.asr.options.max_active_paths, Some(4));
    assert_eq!(cfg.asr.options.blank_penalty, Some(0.6));
    assert_eq!(cfg.eot.provider, "firered");
}

#[test]
fn missing_fields_use_defaults() {
    let cfg = VoiceConfig::from_str(r#"{"asr": {"provider": "mock"}}"#).unwrap();
    assert_eq!(cfg.audio.sample_rate, 16000);
    assert_eq!(cfg.vad.provider, "mock");
    assert_eq!(cfg.asr.threads, Some(2));
}

#[test]
fn rejects_invalid_sample_rate_and_threshold() {
    assert!(VoiceConfig::from_str(r#"{"audio": {"sample_rate": 1000}}"#).is_err());
    assert!(VoiceConfig::from_str(r#"{"vad": {"threshold": 1.5}}"#).is_err());
    assert!(VoiceConfig::from_str(r#"{"asr": {"threads": 0}}"#).is_err());
}

#[test]
fn check_model_dir_reports_missing_files() {
    let dir = std::path::Path::new("D:/code/model-bones-studio/prototype/turn_manager/models/__nonexistent__");
    let err = check_model_dir(dir).unwrap_err().to_string();
    assert!(err.contains("encoder.onnx"), "错误信息应列出缺失文件: {err}");
}
