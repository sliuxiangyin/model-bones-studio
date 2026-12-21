# 话轮状态与策略

首查 `src/manager.rs` 中的 `TurnManager`。

| 文件 | 职责 |
|---|---|
| `src/manager.rs` | 话轮状态机、回复流和主动发言调度 |
| `src/lib.rs` | 库入口、公共类型和时间规则 |
| `src/main.rs` | 命令行启动和模式选择 |
| `src/context.rs` | 对话历史、回复状态和请求上下文 |
| `src/policy.rs` | 人格策略、意图与阈值 |
| `src/firered.rs` | 语义结束检测与发言规则，模型准备另见 tools/setup_firered.py |
| `tests/context.rs` | 历史窗口与提交状态 |
| `tests/firered.rs` | 结束判定和硬规则 |
| `tests/initiative.rs` | 主动发言时序 |
| `tests/policy.rs` | 策略矩阵和冷却 |
| `tests/scenarios.rs` | 多轮替换和取消场景 |
| `tests/stream.rs` | 流式打断、冻结与回滚 |
| `tests/thinking.rs` | 首次播放前的替换 |
