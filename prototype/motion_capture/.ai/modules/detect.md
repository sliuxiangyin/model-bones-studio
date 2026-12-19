# 多任务检测

首查 `src/detector.rs` 中的 `Detector`。

| 文件 | 职责 |
|---|---|
| `src/detector.rs` | 安全封装与任务启停 |
| `src/ffi.rs` | MediaPipe Tasks C ABI 和指针定义 |
| `src/schema.rs` | 帧结果、归一化及世界坐标类型 |
| `src/resource.rs` | DLL 和模型资源路径 |
| `src/lib.rs` | 公开模块和库入口 |
| `tests/pipeline.rs` | 模型管线集成测试 |
