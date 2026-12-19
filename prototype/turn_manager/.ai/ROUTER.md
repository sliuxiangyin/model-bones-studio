# 功能入口

| 地图 | 问题 | 首查符号 |
|---|---|---|
| [话轮状态与策略](modules/turn.md) | 打断、主动开口、思考、流式回复和上下文 | `TurnManager` |
| [语音编排](modules/voice.md) | 冻结恢复、插话、识别稿进入话轮与配置 | `VoicePipeline` |
| [语音识别](modules/asr.md) | 识别结果、语言约束与 VoxNexus 模型 | `AsrEngine` |
| [采集与人声检测](modules/audio.md) | WAV、麦克风、切帧与 Silero VAD | `AudioSource` |
| [大模型适配](modules/llm.md) | 配置与流式生成，话轮取消转 turn | `LlmConfig` |
| [话轮调试器](modules/debugger.md) | GPUI 调试面板、运行快照和策略调参 | `Engine` |
