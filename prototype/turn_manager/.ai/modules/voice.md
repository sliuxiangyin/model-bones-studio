# 语音编排

首查 `src/voice/pipeline.rs` 中的 `VoicePipeline`。

| 文件 | 职责 |
|---|---|
| `src/voice/pipeline.rs` | 推送音频、语音门控与两阶段打断 |
| `src/voice/bridge.rs` | 将识别结果转换为引擎输入，区分置信度与语义结束 |
| `src/voice/config.rs` | 配置读取和语言选项 |
| `src/voice/demo.rs` | WAV 演示与事件时间线 |
| `src/voice/mic.rs` | 实时麦克风识别入口 |
| `src/voice/mod.rs` | 语音模块导出 |
| `tests/voice_pipeline.rs` | 管线事件和状态回归 |
| `tests/voice_config.rs` | 参数解析及默认值 |
| `tests/voice_bridge.rs` | 识别置信度缺失与终稿策略 |
