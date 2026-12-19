# 话轮与语音

先读[问题导航](.ai/ROUTER.md)。话轮状态在 src/manager.rs，音频和识别通过接口接入。debugger 是独立包，调试界面和调参放在 debugger/src，避免把 GPUI 带入核心库。不要读取或打印密钥。

遵循[统一 Rust 规范](../../.ai/RUST_RULES.md)。在本目录使用共享工具，PowerShell 示例如下；二进制由仓库根目录 tools\build-ai-index.ps1 构建。

~~~powershell
..\..\tools\bin\ai-index.exe outline src/main.rs
~~~

改动后按需更新地图，运行 ..\..\tools\bin\ai-index.exe update 和 ..\..\tools\bin\ai-index.exe check。

优先 cargo test --locked --no-default-features --test voice_pipeline 或替换为相关测试名。该命令不覆盖真实模型、麦克风、在线请求和调试器。debugger 的默认特性可能下载原生库。 任务交接见 [HANDOFF](.ai/HANDOFF.md)。
