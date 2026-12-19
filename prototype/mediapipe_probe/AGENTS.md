# MediaPipe 单图探针

先读[问题导航](.ai/ROUTER.md)。只处理 FaceLandmarker 的最小验证。批量或摄像头问题先确认是否属于 motion_capture。

遵循[统一 Rust 规范](../../.ai/RUST_RULES.md)。在本目录使用共享工具，PowerShell 示例如下；二进制由仓库根目录 tools\build-ai-index.ps1 构建。

~~~powershell
..\..\tools\bin\ai-index.exe outline src/main.rs
~~~

改动后按需更新地图，运行 ..\..\tools\bin\ai-index.exe update 和 ..\..\tools\bin\ai-index.exe check。

先 cargo check --locked。运行需显式提供本机模型和图片，避免依赖示例中的绝对路径。 任务交接见 [HANDOFF](.ai/HANDOFF.md)。
