# 实时动作捕捉

先读[问题导航](.ai/ROUTER.md)。采集和预览与检测分层。FFI 只在边界处理，核对缓冲区生命周期、时间戳和坐标单位。

遵循[统一 Rust 规范](../../.ai/RUST_RULES.md)。在本目录使用共享工具，PowerShell 示例如下；二进制由仓库根目录 tools\build-ai-index.ps1 构建。

~~~powershell
..\..\tools\bin\ai-index.exe outline src/main.rs
~~~

改动后按需更新地图，运行 ..\..\tools\bin\ai-index.exe update 和 ..\..\tools\bin\ai-index.exe check。

先 cargo check --locked。实际管线测试需确认 DLL 与模型可用。硬件采集与离线输入分别验证。 任务交接见 [HANDOFF](.ai/HANDOFF.md)。
