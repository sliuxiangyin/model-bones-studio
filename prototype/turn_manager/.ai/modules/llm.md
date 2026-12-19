# 大模型适配

首查 `src/llm/mod.rs` 中的 `LlmConfig`。

| 文件 | 职责 |
|---|---|
| `src/llm/mod.rs` | 大模型配置与适配器入口 |
| `src/llm/siliconflow.rs` | SSE 请求和流式输出 |
