# 仓库工作入口

先按 [.ai/PROJECTS.md](.ai/PROJECTS.md) 选项目，只读该目录的 AGENTS.md 和命中的地图。涉及 Rust 再读 [Rust 规范](.ai/RUST_RULES.md)。跨项目边界见 [架构](.ai/ARCHITECTURE.md)。功能状态只认仓库根目录 [STATUS.md](STATUS.md)（当前覆盖视口项目）。换客户端或手动查询见 [AI 代码导航使用指南](.minimax/skills/project-code-navigator/README.md)。保留现有未提交改动。无需预读全部原型、缓存、历史计划、模型或产物。

根目录 PowerShell 示例，首次使用先构建二进制并更新相应缓存。

~~~powershell
powershell -ExecutionPolicy Bypass -File tools\build-ai-index.ps1
tools\bin\ai-index.exe list
tools\bin\ai-index.exe --project turn_manager outline src/manager.rs
tools\bin\ai-index.exe --project gpui_viewport_check symbol sculpt_pointer
~~~

按需替换子命令为 module、outline、symbol、show。源码路径相对所选项目。修改后运行该项目的 update 和 check。全仓维护或首次初始化才使用以下两条命令，check 只校验不修复，同时核对文档里的链接、路径和 cargo 命令。

~~~powershell
tools\bin\ai-index.exe update --all
tools\bin\ai-index.exe check --all
~~~

二进制在 tools\bin\ai-index.exe，由 tools\build-ai-index.ps1 生成，不入库；改动 tools\ai-index\src 后重跑该脚本。在 prototype 的直接子项目内用 ..\..\tools\bin\ai-index.exe 即可省略 --project。其他 shell 及参数说明见 [共享工具](.ai/INDEX.md)。

文档分层：根目录只留状态与执行入口，功能状态只认 [STATUS.md](STATUS.md)，执行过程看 [TODO-实施计划.md](TODO-实施计划.md)；冻结契约在 [规范/](规范/README.md)，未完成方案在 [蓝图/](蓝图/README.md)，历史过程在 [归档/](归档/README.md)，决策理由在 [决策记录/](决策记录/README.md)，整体索引见 [README.md](README.md)。新文档按此分层落位，不要往根目录加散文档。

交接按目标项目 .ai/HANDOFF.md 操作。新窗口可以直接说“继续 turn_manager 的 vad-delay，先核对项目和工作区”。不在项目间自动复制上下文。
