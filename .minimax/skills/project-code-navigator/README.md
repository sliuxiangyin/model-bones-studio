# 多项目 AI 代码导航使用指南

在 AI 客户端打开整个仓库 `D:\code\model-bones-studio`，让它可以读取根目录和目标原型。日常开发可直接复制下面的提示词，不必自己运行命令。

## 0. 仓库文档分层

根目录只留状态与执行入口，其余文档分三层；问到进度时按这张表取用，不要通读全部文档：

| 问题 | 去哪 |
|---|---|
| 某功能做到哪一步 | `STATUS.md`（唯一事实源） |
| 某任务怎么做、验证依据 | `TODO-实施计划.md` |
| 需求 / 骨架 / 样式口径 | `规范/`（冻结契约） |
| 未完成方案的细节与未决项 | `蓝图/` |
| 为什么这么选 | `决策记录/`（ADR） |
| 历史过程追溯 | `归档/`（已完成，不作为现状依据） |

新增文档按同一套分层落位：长期有效的契约进 `规范/`，带未完成项的方案进 `蓝图/`，做完的移入 `归档/`，决策写进 `决策记录/`，不要往根目录加散文档；每个目录自带 `README.md` 索引。

以 `target` 开头的目录是构建产物，AI 不应扫描或引用。

脚本守同一条规矩：新建脚本只放 `tools/`（仓库级）或 `prototype/*/tools/`（项目级），产物目录只放产物；脚本只留本地、不随库上传。越界脚本与仍在 git 索引里的脚本会被 `ai-index check` 拦下，口径见 [脚本落位规范](../../../规范/脚本落位规范-V1.0.md)。

## 1. 新窗口如何开工

**开始任务**　把最后一句换成自己的需求。

> 使用 project-code-navigator 技能。若无法按名加载，读取 .minimax/skills/project-code-navigator/SKILL.md。按根目录 AGENTS.md 和 .ai/PROJECTS.md 选择项目，先查对应地图和函数索引，再局部读取代码。请定位语音插话时冻结播放的处理入口，列出文件、符号和依据，暂不改业务代码。

**允许修改时**　追加具体目标和验收条件。例如：

> 在 turn_manager 修复这个问题。先查可复用函数，遵守 .ai/RUST_RULES.md，补回归测试。完成后同步本项目索引与地图，说明改动、测试结果和未验证项。

**检查技能是否生效**　试着让 AI 用索引分别查 turn_manager 的 TurnManager 和 gpui_viewport_check 的 sculpt_pointer。前者应指向 src/manager.rs，后者应指向 src/app/sculpt.rs。让 AI 说明实际加载方式。能查到函数仅表明定位成功，不能证明技能自动触发。

## 2. 选择正确的项目

| 任务 | 项目 | 直接查看 |
|---|---|---|
| 骨架、修形、眼皮、GPUI 视口 | gpui_viewport_check | [视口地图](../../../prototype/gpui_viewport_check/.ai/ROUTER.md) |
| 语音识别、打断、VAD、话轮调试器 | turn_manager | [语音地图](../../../prototype/turn_manager/.ai/ROUTER.md) |
| 摄像头、实时姿态、手脸检测 | motion_capture | [动作捕捉地图](../../../prototype/motion_capture/.ai/ROUTER.md) |
| 单张图片的人脸检测验证 | mediapipe_probe | [单图探针地图](../../../prototype/mediapipe_probe/.ai/ROUTER.md) |
| HTML 布局和控制器示例 | ui-design | [设计稿地图](../../../prototype/ui-design/.ai/ROUTER.md) |

设计稿只做文件导航。语音调试器和话轮库共用 turn_manager 索引。跨项目任务分别查找，不共享缓存或交接记录。

## 3. 切换窗口或换 AI

**离开前**　把 vad-delay 换成易记的任务短名。

> 按 prototype/turn_manager/.ai/HANDOFF.md 将任务存为 vad-delay。写明目标、已确认事实、待验证假设、改动归属、已试方案、测试结果和下一步。保存后告诉我文件路径。

**回来后**　让新窗口打开同一份工作区。

> 使用 project-code-navigator 继续 turn_manager 的 vad-delay。读取 prototype/turn_manager/.ai/handoffs/vad-delay.md，核对当前分支、已暂存和未暂存改动，再从下一步继续。

交接文件按需创建。关闭窗口不会自动保存进度。忘记短名时让 AI 只列目标项目 .ai/handoffs 下的文件名。并行任务分别命名。

## 4. 在其他客户端复用

MiniMax Code 可尝试按名称调用。若豆包工作模式或 WorkBuddy 的当前版本提供本地技能导入，可选 `.minimax/dist/project-code-navigator.zip`，或解压后选择含 SKILL.md 的目录。两者的导入和自动触发尚未实测。支持读取本地文件时也可直接用第一节的提示词。

ZIP 只包含技能说明。客户端仍需访问同一份仓库，执行索引还需要本地命令权限和 Rust 工具链。没有命令权限时，按功能地图局部查找。严格只读时也用此方式，避免刷新缓存。

## 5. PowerShell 手动查询和维护

在仓库根目录执行。首次构建需要本地 Cargo 依赖缓存或访问依赖源。

~~~powershell
cargo build --release --locked --manifest-path tools/ai-index/Cargo.toml
tools\bin\ai-index.exe list
tools\bin\ai-index.exe --project turn_manager module voice
tools\bin\ai-index.exe --project turn_manager symbol TurnManager
tools\bin\ai-index.exe --project turn_manager outline src/manager.rs
tools\bin\ai-index.exe --project gpui_viewport_check show sculpt_pointer src/app/sculpt.rs
~~~

先用 module 查职责，outline 看大纲，symbol 查定义，show 读短函数。同名时给出相对项目路径，仍有重名再追加起始行。索引不推断调用链。

日常修改后只维护目标项目。以下以语音为例。

~~~powershell
tools\bin\ai-index.exe --project turn_manager update
tools\bin\ai-index.exe --project turn_manager check
~~~

首次初始化所有项目或全仓维护时执行：

~~~powershell
tools\bin\ai-index.exe update --all
tools\bin\ai-index.exe check --all
~~~

- 提示找不到项目时，确认 --project 在子命令之前。在 prototype 直接子项目目录内改用 ..\..\tools\bin\ai-index.exe，可省略 --project 和项目名。
- check 发现缓存过期时先 update。parsed 0 表示没有重新解析文件。新增或移动源码时同步模块地图，首查符号发生变化时同时更新路由。
- Rust 文件超过 400 行或函数超过 60 行时检查职责。新增或扩展后超过 600 行或 100 行优先拆分。索引检查不代替规范核对、业务测试或界面验证。

更多说明见[仓库入口](../../../AGENTS.md)、[项目注册表](../../../.ai/PROJECTS.md)、[共享索引](../../../.ai/INDEX.md)、[Rust 规范](../../../.ai/RUST_RULES.md)、[文档地图](../../../README.md)和[技能源文件](SKILL.md)。
