# 语音识别

首查 `src/asr/mod.rs` 中的 `AsrEngine`。

| 文件 | 职责 |
|---|---|
| `src/asr/mod.rs` | 识别抽象、能力和事件协议 |
| `src/asr/mock.rs` | 脚本识别流 |
| `src/asr/voxnexus.rs` | VoxNexus 在线和离线识别适配 |
| `src/asr/language.rs` | 语言偏置与模型副本处理 |
| `tests/asr.rs` | 模拟事件顺序和重置 |
