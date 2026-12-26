# Model Bones Studio

数字人自动化制作工具：GLB 导入 → 自动骨架与蒙皮 → 面部与形态键 → 导出验证。

**先看哪里：**

| 你想知道 | 去 |
|---|---|
| 某个功能做到哪一步 | [STATUS.md](STATUS.md)（唯一事实源） |
| 某个任务怎么做、验证依据 | [TODO-实施计划.md](TODO-实施计划.md) |
| 需求 / 骨架 / 界面口径 | [规范/](规范/README.md)（冻结契约） |
| 未完成方案的细节与未决项 | [蓝图/](蓝图/README.md) |
| 为什么这么选 | [决策记录/](决策记录/README.md) |
| 历史过程追溯 | [归档/](归档/README.md) |
| Agent 怎么开工 | [AGENTS.md](AGENTS.md) |

## 文档分层

根目录只保留四份入口文档，其余按性质分目录：

- **状态层** `STATUS.md` —— 所有「已完成 / 部分完成 / 未开始」判定只在这里写一次，状态变化时刷新顶部「状态基准」日期。
- **执行层** `TODO-实施计划.md` —— 记录每个任务怎么做、验证依据是什么、结果如何；**不写状态结论**。
- **契约层** `规范/` —— 产品需求基线、SHA 骨架约定、UI 样式规范。长期有效，冻结；改口径要升版本号。
- **蓝图层** `蓝图/` —— 尚未完成的方案与需求设计。完成后移入 `归档/`。
- **归档层** `归档/` —— 已完成文档，只作追溯，不作为现状依据。
- **决策层** `决策记录/` —— ADR，回答「为什么这么选」。

分层原则见 [ADR-006](决策记录/ADR-006-文档分层与可逆归档.md)，根目录收敛的决策见 [ADR-007](决策记录/ADR-007-根目录收敛与三层目录.md)。

**写新文档前先定归属：** 长期有效的契约进 `规范/`；有未完成项的方案进 `蓝图/`；做完的进 `归档/`；不要往根目录加散文档。正文里引用仓库内路径统一写成仓库根相对路径（如 `规范/SHA-V1-骨架约定.md`），markdown 链接用相对路径以便直接点击。

## 仓库结构

| 路径 | 内容 |
|---|---|
| `prototype/` | 五个独立原型，见 [.ai/PROJECTS.md](.ai/PROJECTS.md) 的项目注册表 |
| `prototype/gpui_viewport_check/` | 视口主体：模型导入、骨架、蒙皮、面部、形态键、GPUI 界面 |
| `prototype/turn_manager/` | 语音话轮引擎与调试器 |
| `prototype/motion_capture/` | 实时动作捕捉 |
| `prototype/mediapipe_probe/` | MediaPipe 单图探针 |
| `prototype/ui-design/` | HTML 设计稿 |
| `tools/ai-index/` | 共享符号索引工具（源码）；二进制在 `tools/bin/`，不入库 |
| `.ai/` | 项目注册表、模块地图、Rust 规范、共享索引说明 |
| `.minimax/skills/project-code-navigator/` | 项目代码导航技能与使用指南 |
| `assets/` `artifacts/` `target-verify/` | 模型资产、运行产物、构建验证目录（`target*` 目录为构建产物，不扫描） |

## 快速上手

在仓库根目录执行。首次使用先构建索引二进制：

~~~powershell
powershell -ExecutionPolicy Bypass -File tools\build-ai-index.ps1
tools\bin\ai-index.exe list
tools\bin\ai-index.exe --project gpui_viewport_check symbol sculpt_pointer
~~~

视口项目的无头回归（在 `prototype/gpui_viewport_check` 内）：

~~~powershell
cargo run --locked -- --check
~~~

更多说明见 [共享索引](.ai/INDEX.md)、[Rust 规范](.ai/RUST_RULES.md)、[工作区边界](.ai/ARCHITECTURE.md)。
FaceIt Rust 原生核心
├── 原版骨架系统
├── 原版控制器系统
├── 原版约束求值系统
├── 原版蒙皮权重系统
├── 原版表情系统
└── 原版形态键烘焙系统
          ↓
Studio 自研增强层
├── 八点动态嘴型
├── 九支点自动选择
├── 多档张嘴幅度
└── 后续自主校正功能


模块	移植要求
面部标注	1:1 对齐
面部骨架生成及定位	1:1 对齐
控制骨、变形骨、机制骨	完整实现
骨骼父子关系及约束	完整实现
Rigify 骨骼链求值	完整实现
嘴角骨骼连接机制	完整实现
嘴唇骨骼细分	完整实现
Bone Heat 自动权重	原理及结果对齐
Smart Weighting	完整实现
权重平滑及归一化	完整实现
表情控制器及关键帧	完整实现
52 个 ARKit 表情	逐项对齐
表情混合及形态键烘焙	完整实现
表情修形、校正	完整实现
眼睛、眼睑、眉毛联动	完整实现
牙齿、舌头及口腔联动	纳入完整移植范围
其他 FaceIt 功能	通过源码盘点补齐
