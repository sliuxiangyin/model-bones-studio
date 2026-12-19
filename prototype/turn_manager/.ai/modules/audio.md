# 采集与人声检测

首查 `src/audio/mod.rs` 中的 `AudioSource`。

| 文件 | 职责 |
|---|---|
| `src/audio/mod.rs` | 输入源抽象与音频帧 |
| `src/audio/wav.rs` | PCM 读取及重采样 |
| `src/audio/microphone.rs` | CPAL 设备、回调和采集队列 |
| `src/vad/mod.rs` | 人声事件与检测接口 |
| `src/vad/mock.rs` | 可控模拟人声事件 |
| `src/vad/silero.rs` | Silero 原生检测适配 |
| `tests/audio.rs` | 文件输入和音频帧 |
| `tests/vad.rs` | 模拟 VAD 生命周期 |
| `tests/silero_vad.rs` | 需本地模型的检测测试 |
