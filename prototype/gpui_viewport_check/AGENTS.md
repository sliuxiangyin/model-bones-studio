# GPUI 视口工作入口

范围仅限本原型。遵循[仓库 Rust 规范](../../.ai/RUST_RULES.md)。界面归 src/ui，事件和状态归 src/app，纯算法归 model-core，GPU 绘制归 viewport-render。领域层不依赖 GUI 或 GPU。命令在本目录执行。先查 [.ai/ROUTER.md](.ai/ROUTER.md) 的一行，再读对应地图。续接任务先按 [.ai/HANDOFF.md](.ai/HANDOFF.md) 找任务记录。不要预读全部地图、历史方案、缓存 JSON、资源或构建目录。

在 PowerShell 直接调用共享工具，之后按需选一条。首次使用先在仓库根目录构建二进制。

~~~powershell
..\..\tools\bin\ai-index.exe symbol sculpt_pointer
..\..\tools\bin\ai-index.exe show sculpt_pointer src/app/sculpt.rs
..\..\tools\bin\ai-index.exe outline src/app/controls.rs
~~~

- 先看定义范围，大函数按行局部读。同名加路径，仍有多个再加起始行。索引查定义，检查调用方时在相关模块内搜索。修改公共接口、跨层排障或结果不足时扩大范围。
- 按需查 [架构](.ai/ARCHITECTURE.md) 和 [验证](.ai/VALIDATION.md)。源码优先。功能进度只记在仓库根目录 STATUS.md。
- 修改源码后执行 `..\..\tools\bin\ai-index.exe update` 和 `..\..\tools\bin\ai-index.exe check`。增删或移动文件要同步地图，功能入口变化同步路由。无需提交生成缓存。
