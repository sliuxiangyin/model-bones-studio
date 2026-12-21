# 数字人自动化制作工具 TODO 实施计划

> **本文定位：** 执行档案 —— 记录每个任务「怎么做、验证依据是什么、结果如何」。功能当前状态以 [STATUS.md](STATUS.md) 为唯一事实源，本文不再维护状态结论。已完成任务保留完成条件与证据链接，供追溯；未完成任务保留完整细节。

**状态基准：** 见 [STATUS.md](STATUS.md)（本文件不单独维护）
**文档地图：** 冻结契约见 [规范/](规范/README.md)，未完成方案见 [蓝图/](蓝图/README.md)，历史过程见 [归档/](归档/README.md)，决策理由见 [决策记录/](决策记录/README.md)。
**当前测试资产：** Blender 场景 `D:\code\course\人物\nren-12.blend`
**原则：** 先完成可重复的主体绑定闭环，再扩展面部、衣物、长发和导出。

### 2026-12-21 脚本落位固定目录

- 规则：新建脚本只落 `tools/`（仓库级）或 `prototype/*/tools/`（项目级），`assets/`、`artifacts/`、项目根目录与源码目录不放脚本，产物仍写各自产物目录。口径见 [脚本落位规范](规范/脚本落位规范-V1.0.md)，取舍见 [ADR-008](决策记录/ADR-008-脚本落位与固定目录.md)。
- 归位：`prototype/turn_manager/setup_firered.py` 移到 `prototype/turn_manager/tools/setup_firered.py`，模型根改为相对脚本上两级解析；`prototype/ui-design/controller-example-assets/build-parts.ps1` 移到 `prototype/ui-design/tools/build-parts.ps1`，产物仍写回 controller-example-assets。两处文档引用同步改写。
- 校验：`tools/ai-index/src/layout.rs` 新增脚本落位检查并挂进 `ai-index check`，扩展名 ps1、py、sh、bat、cmd、js、cjs、mjs 越界即报「脚本落位违规」并返回非零，例外只有设计稿的 demo.js。
- 验证：`cargo test --locked --manifest-path tools/ai-index/Cargo.toml` 中新增 script_placement_is_enforced 通过，另有项目路由用例因并发中的视口改动未同步映射而失败，与本次改动无关。`tools\bin\ai-index.exe check --all` 只剩视口索引过期的既有失败；在视口产物目录放一个临时 py 后 check 立即报落位违规，验证后已删除。

### 2026-12-21 工具脚本不入库

- 规则：脚本只留本地，不随库上传。`.gitignore` 排除 `tools/` 下除索引工具源码外的全部内容与 `prototype/*/tools/` 整个目录，`tools/ai-index/` 的 Rust 源码继续入库。已在库的 15 个脚本用 git rm --cached 从索引移除，工作区文件全部保留。
- 校验：`tools/ai-index/src/layout.rs` 增加 git 索引检查，脚本仍在索引里即报「脚本仍在 git 索引」并返回非零。普通 git add 会被忽略规则挡下，强行使其入库时 check 点名报错。
- 文档：根 AGENTS.md、`.ai/INDEX.md` 的构建命令改用 cargo（build-ai-index.ps1 只留本地），设计稿路由去掉本地脚本行并移到项目 AGENTS.md，规范与 ADR-008 记录不入库口径。
- 验证：`cargo test --locked --manifest-path tools/ai-index/Cargo.toml` 新增 tracked_scripts_are_reported 与 repo_scripts_stay_untracked 通过；`tools\bin\ai-index.exe check --all` 无脚本相关失败，只剩视口索引过期的既有失败。

### 2026-12-20 指根校正、分级复检与保存恢复

- 四指按掌法线求厚度，拇指采用自身出指方向。外侧点增加三条射线和同指下一关节约束。拖动只复测受影响区域，按点合并，重新检查跨链结构。确认保护只抑制建议和不确定提示，不屏蔽明确错误；移动后失效，Esc 恢复。
- 历史同时记录坐标、确认、识别来源、面部草稿、手部待补与部件改派。保存失败检查恢复文件、备份、修形和渲染重载，原错误与恢复错误同时报告。
- 在 `prototype/gpui_viewport_check` 运行 `cargo test --locked --workspace -- annotation correction modes:: history:: detection_draft sidecar_roundtrip regen::` 和 `cargo test --locked --workspace -- --ignored correction_real_meshes annotation_gpu_and_save real_finger_roots --nocapture`。两款角色四指指根均可求出候选，role-1_export 右拇指过厚仍保留核对。GPU 副本验证手指和面部确认重开，回滚使用隔离故障测试；实机交互仍待验。

### 2026-12-20 标注连续编辑

- 保存成功以重载的坐标建立基线，取消恢复基线；两者清理本轮历史、选择、警告、部件与手部临时状态，保留标注模式、页面和分组显示。失败保留草稿。换模型、切换模式与关闭窗口仍走原有退出检查。
- `cargo test --locked -p gpui_viewport_check -- app::annotations::session` 覆盖保存后再修改、取消恢复、分组过滤保留和退出隐藏；桌面按钮实机待验。

### 2026-12-20 标注几何校正

- 标注模式收起后，准星下方打开校正。检测只读，批量更改一次进入撤销历史，保存复用原重算事务。手动点默认保护；不可靠截面和口眼歧义留给人工复核。几何距离按主体身高归一化，避免大尺度模型躯干射线过短。
- 在 `prototype/gpui_viewport_check` 下运行 `cargo test --locked --workspace -- correction annotation`；真实样本运行 `cargo test --locked -p gpui_viewport_check -- --ignored correction_real_meshes annotation_gpu_and_save --nocapture`。实测两款角色骨盆与三段脊柱复查在容差内、面部有校正、人工点未覆盖，另用隔离副本测试 GPU 保存重开。实机还需检查双图标、高 DPI 命中、拖动和撤销。


### 2026-12-19 · GLB 系统文件选择

两个入口复用 open_model_picker，独立进程隔离旧版选框崩溃风险，选中后沿用 open_model_path。视口项目执行 `cargo test --locked -p gpui_viewport_check model_`：6 通过，1 项标注样本测试忽略。已检查 Windows 选框实例和过滤器；待在界面实测跨盘打开真实 GLB、取消保留当前模型。

### 2026-12-19 · [GLB 加载 S2](蓝图/GLB渐进加载与缓存方案.md) 首帧实验

在 prototype/gpui_viewport_check 下，RTX 3050 Laptop，开发构建。启动测量设置 MBS_LOAD_PROFILE=1、MBS_FIRST_FRAME_ONLY=1、STUDIO_WINDOW_SIZE=1200x760，用 cargo run --locked -- --input 加模型路径。只测渲染线程开始准备模型到首次 surface present 返回，不含进程前置启动、屏幕扫描、报告写盘及自动识别；每次新进程，非清系统缓存。

| assets/characters/ 下模型 | 三轮桌面首帧 ms | 中位 ms | 同设备切换交互首帧 ms |
|---|---|---:|---:|
| role-1.glb | 890 / 787 / 767 | 787 | 278 |
| role-1_export.glb | 840 / 975 / 899 | 899 | 385 |
| nren-12_preview.glb | 1029 / 1064 / 1109 | 1064 | 435 |

- 修复前 role-1 首次 15870 ms；另一次静止窗口等待，取消时打印 readback，非 present。GPU 上下文原先只在布局时接收；16 ms 轮询接到句柄后唤醒布局，修复后九次均为 present。
- 交互基准：cargo run --locked -p viewport-render --example geometry_profile -- 后接 GLB 路径。1280² 离屏交互帧包含 GPU 回读，不含 UI 线程排队。MBS_SWAP_STRESS=1 依次传 role-1、nren-12_preview、role-1_export、role-1；首个含设备初始化 827 ms，其余如表。旋转缩放后画面变化、四点拾取有命中、隐藏后全零。末帧 d9ddde81dc3e22fd 与独立完整加载一致。取消在图像批次间检查，已进入的解码或形态解析可结束，但不再发布；保存/识别写入期间限制换模。
- 不取消时按表中顺序跑完整交互基准，首帧 870 / 296 / 439 ms，最终帧 1275 / 8388 / 29795 ms，形态键 0 / 52 / 52。后两模型形态键在 888 / 1306 ms 就绪。这轮与构建有重叠，不能视作稳定吞吐或缓存测试。
- cargo build --locked 通过；model-core 78、viewport-render 13（另 10 忽略）、model_open 筛选 3 通过。ai-index update/check 通过。实际窗口只自动测首次呈现，未人工验收长时间操作、全部光照或保存流程。独立启动的设备创建、首帧前的骨架和权重求解、旧批次占用解码名额仍是后续优化点。

### 2026-12-19 · [GLB 加载 S0/S1](蓝图/GLB渐进加载与缓存方案.md) 实验

在 prototype/gpui_viewport_check 下设置 $env:MBS_LOAD_PROFILE='1'，运行 `cargo run --locked -p viewport-render --example load_profile -- ../../assets/characters/role-1.glb ../../assets/characters/role-1_export.glb ../../assets/characters/nren-12_preview.glb`，发布对照加 --release。库实机测试设置 $env:MODEL_BONES_STUDIO_ROOT=(Resolve-Path ../..).Path，执行 `cargo test --locked -p viewport-render --lib native_vs_upscaled -- --ignored --nocapture`。

- RTX 3050 Laptop，固定相机 256² 标准模式，首个模型创建设备，后两次在同一设备换模。各组仅一次，含 GPU 回读，不含进程启动、GUI 和自动识别；编译和测试负载有波动，数字不作冷热缓存或正式验收结论。
- 按命令顺序，原 dev 总耗时 34893 / 39701 / 57747 ms；解码缩放 20617 / 17587 / 27637 ms，预览补偿 11265 / 18941 / 24102 ms。去冗余后 dev 3472 / 14640 / 37378 ms；再把两个库调至 opt-level 2 后 1744 / 6877 / 25010 ms。独立 release 1834 / 14521 / 28292 ms（有并行构建负载）。不能从单次数据推断 release 比 dev 慢。
- 后两模型颜色+深度指纹与基线相同。role-1 原生 2K 对旧 4K 放大，深度一致，前景 RGB 平均绝对差 0.1626/255，峰值 5/255。库测试 model-core 78 通过、viewport-render 11 通过 10 忽略，其中上述 GPU 对照单独运行通过。nren-12 本次三模型基准未复现旧 face-shot 的异常退出，不代表旧命令故障已定位。
- 下轮重点：隔离大图解码与滤波用时，独立测 GUI 首次呈现，加入渐进几何及取消、分辨率池和复开缓存。

## 标注优化 · 2026-12-19

- 检查器与标注面板共用固定文字层级，详见[样式规范 §6](规范/UI-样式规范-gpui-kit-1.0.md)。收起按钮距视口上沿 152 逻辑像素，短窗口限位。切换模式保留未保存草稿，取消与保存使用原面板底栏；回归检查包括收起按钮位置和模式循环。

- 对象级绑定：由 GLB 源节点聚合面板列表，改派、解除和保存展开至各网格分段。同名独立对象以节点编号区分。实模专项 `cargo test --locked -p gpui_viewport_check nren_body_panel_is_one_object -- --ignored --nocapture`：nren-12_preview 主体列表 1 行，节点 0，分段 0、1，45,863 顶点、74,293 三角面。工作区回归 122 通过；同名对象保存重读和多分段改派均有测试。

- 对齐[标注面板设计稿](prototype/ui-design/模型标注分组-设计稿.html)，以模式选择和 Tab 取代独立顶栏按钮。GPUI 与 Windows 原生子窗口共用模式切换。回归用例 `mode_menu_and_tab_cycle_agree`；`role_teeth_are_bound_without_manual_confirmation` 使用项目角色复核上牙和下牙的真实刚性权重。

- [已确认的需求与验收步骤](蓝图/模型标注优化需求设计.md)。视口识别与 CLI 共用身体、面部候选构造。手部复用同轮 Pose 锚点，按模型高度和腕到指端距离定框，同帧深度映射回 SHA。指骨数量变化时重建叠加层源缓冲。
- 在 `prototype/gpui_viewport_check` 运行 `cargo test --locked --workspace`；真实资产另跑 `cargo test --locked -p gpui_viewport_check annotation_tests:: -- --ignored --test-threads=1 --nocapture` 及 `cargo test --locked -p gpui_viewport_check hand::capture -- --include-ignored --nocapture`，使用隔离副本做写盘测试。
- 首次绑定：nren-12_preview 左右各 21 点，30 根指骨全部有权重，CPU 握拳移动 1357 / 1168 个顶点。role-1_export 左手 15 根指骨有权重，移动 1740 个顶点；右手候选未通过左右/深度复核（第 18 号点），保留人工纠偏路径。未实测窗口缩放、鼠标框选、手工改派全过程及串指程度。

## P0：导入真实人物模型并完成规范评估、骨架标准（已完成 → 见 [STATUS.md](STATUS.md)）

- [x] **检查 Rust + GPUI Kit + WGPU 视口技术链路** — 已满足：两阶段原型（测试立方体、真实人物网格）均通过 GPU readback → CPU → GPUI 显示，基本集成可行；结论与设备见 [视口原型说明](prototype/gpui_viewport_check/README.md)。
- [x] **导入真实人物模型并建立安全工作副本** — 已满足：原件复制到 `assets/characters/nren-12_working.blend`（SHA-256 一致），导出 `nren-12_preview.glb`（16 网格）接入视口；资产哈希见 [模型资产清单](assets/characters/nren-12.manifest.json)，截图见 [真实模型视口截图](prototype/gpui_viewport_check/artifacts/nren-12-glb-in-studio.png)。模型来源/授权待补录。
- [x] **基于真实模型确认规范并确定项目内部骨架约定** — 已满足：冻结 SHA Skeleton 1.0（右手 +Z-up、-Y 朝前、角色左 +X、T-Pose、26 骨），详见 [骨架约定](规范/SHA-V1-骨架约定.md)；模型结论为「可进入绑定原型，带拓扑/接缝/尺寸 warning」。检查报告已归档：[Blender 模型规范检查报告](归档/Blender模型规范检查报告.md)。标注流程约定见 [P1 关节候选与人工标注流程](蓝图/P1-关节候选标注流程.md)；具体运行时与物理身高留到 P3 定标阶段。

## P1：完成主体骨架与蒙皮原型

**2026-12-14 优先级重排：** 为先打通端到端管道，P1 关键路径改为「Studio 内生成草稿骨架 → 简化自动权重 → WGPU 蒙皮与姿态操控 → 姿态语义回归」。标注确认闭环（选择/拖动/补删/确认/保存重开）整体延后到管道走通之后；在此之前，Studio 直接从算法候选生成**明确标记为 draft 的骨架**。这是有记录的原型捷径，不是标准变更：SHA Skeleton 1.0 与《P1 关节候选标注流程》的数据约定不变，「未确认候选不能生成最终骨架」的门槛在标注闭环回归后恢复。变形质量问题（头颈接缝、肘膝折叠）继续记为 warning，不阻塞管道；但管道正确性（权重确实驱动网格、左右语义正确、无网格爆炸）必须验证，否则「走通」不可信。

- [x] **P1-1 在 Studio 内生成草稿骨架** — 已满足：`src/skeleton.rs` 从 26 候选点构建层级/bind/局部轴，`--check` 8/8 结构检查通过（23 变形、镜像不对称 0.012、轴正交 4e-7）。偏差与候选生成器修正细节见 [执行档案](归档/TODO-已完成项执行记录.md)。报告 `artifacts/p1-1-draft-rig-report.txt`。
- [x] **P1-2 主体自动权重（简化版先行）** — 已满足：`src/skinning.rs` 的 `WeightSolver` + `NearestSegmentSolver`，`--check` 13/13（7 结构 + 6 区域主导 100%）。求解器细节见 [执行档案](归档/TODO-已完成项执行记录.md)。报告 `artifacts/p1-2-weights-report.txt`。
- [x] **P1-3 WGPU 蒙皮与姿态操控** — 已满足：`src/pose.rs` + `src/character.wgsl` + `gpu_renderer.rs` 实现 4 影响 LBS、点击拾取骨、Alt+拖动旋转、复位；中立姿态自检一致，GUI 探针点击像素变化 0.4%。实现细节见 [执行档案](归档/TODO-已完成项执行记录.md)。
- [x] **P1-4 姿态语义回归** — 已满足：`src/pose.rs::run_probes` 9 探针 + 3 镜像断言 12/12 通过，数值与 Blender 参考高度吻合。探针表见 [执行档案](归档/TODO-已完成项执行记录.md)。报告 `artifacts/p1-4-probe-report.txt`。
- [x] **蒙皮权重腿部左右隔离修复（2026-12-17）** — 已满足：`rig/skinning.rs` 新增 `LegBands`，在平滑之后按髋/膝/踝/趾分带投影重算腿链权重（中线仅裆部窄带过渡，对侧腿骨清零）；`p1-2` 新增 left/right leg isolation 断言（对侧最大 0、大腿中段 min 1.0），`p1-4` 新增左右髋/膝隔离零漂移断言。问题记录与根因见 `artifacts/蒙皮权重问题汇总-2026-12-17.md`，修复后产物 `artifacts/nren-12-sha-legs.glb`。

### P1 延后项（管道走通后回归）

- [ ] **算法给出关节候选，用户可手动修正（标注确认闭环）**
  - 输入经用户确认的主体网格、角色前向/上向和左右侧；先以角色高度 `H` 归一化，生成肩、肘、腕、髋、膝、踝及中轴关节候选和置信度。
  - 在 Studio 中显示候选点与骨架连线；用户可选择关节、拖动位置、手动新增/删除、切换左右标记，并逐项确认。
  - 低置信度或检测失败时允许从空标注手动放点；未确认候选不能直接生成最终骨架。
  - 保存源网格标识、坐标约定、算法候选、人工改动和确认状态，保证关闭重开后可继续编辑。
  - 点位必须只依据主体身体网格计算，衣服/头发/附件不得混入定位输入；视口需支持部件显隐及深度遮挡或 X-Ray 显示，避免后叠加标记造成“点浮在衣服/头发上”的假象。身体关节点按身体表面距离提示异常；`root` 按双脚支撑中点和地面高度单独校验。
  - 完成条件：同一输入可重复得到相同候选；人工改点/补点/确认可保存；确认结果可供下一步生成 SHA Skeleton 1.0。
  - 当前状态：已构建并运行从指定主体 GLB 网格生成 26 个低置信度候选、叠加到视口的第一版；位置仍主要来自归一化 T-Pose 比例，不能视为识别精度通过。首轮 Blender 近邻核对确认点位计算只取身体网格；视口已读回深度缓冲，用银色环/暗色中心标出被模型表面遮挡的候选。选择、拖动/坐标修正、部件显隐、补删、确认和保存/重开尚未实现。**此闭环延后执行；候选生成器保留，并作为 P1-1 草稿骨架的输入。**
  - 交互和数据约定：[P1 关节候选与人工标注流程](蓝图/P1-关节候选标注流程.md)。
- [ ] **建立基准测试动作**
  - 九个局部轴探针的 Studio 版预设与方向断言由 P1-4 覆盖；仍需补齐腕、踝单关节动作、组合测试（双臂抬起、躯干旋转、屈膝和步态预备姿态）和局部变形质量检查。
  - 完成条件：动作参数固定、可重复运行并记录结果。
- [ ] **记录绑定质量和人工修正成本**
  - 保存关节位置、权重覆盖率、动作截图和失败区域。
  - 记录算法自动完成比例及必须人工调整的位置。
  - 完成条件：能判断此模型是否适合自动绑定，以及哪些算法步骤需要改进。
  - 肘部权重局部平滑对照未带来改善，未合入 v0；肘点位置无明显偏差，Y/Z 两种测试旋转轴各有取舍，后续检查局部拓扑并统一动作/骨骼轴约定。
- [x] **P1 蒙皮检查与绑定复用（2026-12-20）** — [三轮双模型复测](prototype/gpui_viewport_check/artifacts/p1-checks-20261220/samples.json)。同一输入指纹下，两角色的 quality 和 15 个 actions 与 P0 逐轮一致。nren-12_preview 权重检查 21/22、动作 28/28；role-1_export 为 19/22、16/18，缺眉骨与双手末节缺主导样本需单列。检查口径改变，不能按通过数推断变形改善。
  - 编辑或姿态模式的骨骼页切换叠加、权重、主导、拉伸、关闭。拉伸按当前 GPU 形变计算三条对应边的最大倍率，超过 1.5 标红。Ctrl 单击仅查可见主体，按命中面最大重心坐标选角点，读取含眼睑修正的最终权重；点击影响骨名跳转热图。标注和雕刻期间暂停诊断。显卡单缓冲上限不足时禁用逐面视图。
  - 缓存默认位于 %LOCALAPPDATA%/ModelBonesStudio/bindings，MODEL_BONES_BINDING_CACHE_DIR 可重定向，设置 MODEL_BONES_DISABLE_BINDING_CACHE 禁用、MODEL_BONES_BINDING_CACHE_TRACE 观察命中。无自动淘汰；规则变化更新 RULES_VERSION。P0 始终绕过缓存，缓存缺失、损坏、不可写时走正常求解。局部眼睑和独立部件在缓存之后装配。
  - 在 prototype/gpui_viewport_check 运行 `cargo test --locked -p model-core --test binding_cache -- --ignored --nocapture` 检查两角色冷载、热载、导出逐位相同。GPU 检查使用 `cargo test --locked -p viewport-render -- service::inspection::tests inspect_switch_pose_reload_and_restore --include-ignored --test-threads=1`。桌面鼠标、缩放和布局需另验。
- [x] **P0 蒙皮对照基线（2026-12-20）** — [实测报告](归档/P0-蒙皮权重与动作基线-20261220.md)。在 prototype/gpui_viewport_check 运行 `cargo test --locked -p model-core --bin p0_baseline` 和 `& ./tools/p0-baseline.ps1 -Runs 5`。每模型预热一次、独立进程交替五轮，使用现有标注，拆分通用求解与规则成本。新算法按同输入、同选区比较双臂上举、深蹲、下颌与指骨影响，保留旧规则原始结果。
- [ ] **权重求解器换成扩散求解（热扩散 / 体素）** — 2026-12-19 评估后**后置**
  - 现状：`rig/skinning.rs::NearestSegmentSolver` = 点到骨段距离的反平方衰减 + 2 轮邻接平滑 + 腿部 `LegBands` 投影 + top-4 截断。它不知道表面连通性与遮挡，手指、下巴、躯干之间会串权重。
  - 评估数据：基准角色 `nren-12_preview.glb` 主体网格 45863 顶点 / 74293 三角 / 55 根变形骨，整包加载 2.2–2.5 s（含求解），权重检查 21/22，唯一 FAIL 是 `chin follows the jaw`（1850/3064）；导出模型 `role-1_export.glb` 26575 顶点 / 23 变形骨，加载约 0.8 s，检查 9/18。
  - 改动量：不是小改。要新写一套 `WeightSolver` 实现（每根骨在表面做热扩散再归一化），并解决三件事——① 成本：朴素实现是「骨数 × 顶点 × 邻接 × 迭代」，必须做半径裁剪 / 稀疏活跃集 / SOR，否则加载会从 2 s 拖到十几秒；② 可见性：不做射线可见性测试，手指与贴身手臂仍会互相渗；③ 回归：下颌闸门、面部规则、眉周带、手指分区都建立在求解器输出上，`p1-2` artifacts 基线哈希要重标定，22 项权重检查要重新验收。
  - 决策：先不动，保留 `WeightSolver` trait 作为替换点。MediaPipe 检测区域只适合当**约束与选区**（如 `head_region_floor` 用 `neck` 点圈头部），不适合当权重来源。

### Blender 侧已完成参考（对照用，不代表 Studio 能力）

- [x] **生成第一版标准骨架（Blender 参考实现）** — 已满足：[SHA Skeleton 1.0 Blender 实现版](assets/characters/nren-12_p1_body_rig_v1_sha_axes.blend) 26 根骨骼（23 变形），结构检查通过；作为 P1-1 位置对比参考。动作视觉质量仍在验证中。
- [x] **主体网格权重（Blender 对照数据）** — 已满足：Blender 自动权重修整为每顶点 ≤4 影响、权重和为 1；作为 P1-2 对照参考，不作为 Studio 能力证据。详见 [执行档案](归档/TODO-已完成项执行记录.md) 与 [P1 原型记录](归档/P1-主体骨架与蒙皮原型记录.md)。

## P2：接入面部与附属部件

- [x] **眼球与口腔部件刚性跟随**
  - 确认眼球旋转中心与左右侧。
  - 上牙跟随头部/上颌，下牙跟随下颌，舌头跟随口腔主体。
  - 完成条件：头部转动和下颌开合时，部件不漂移、不跟错骨骼。
  - 实测（P2-0/P2-2，2026-12-15）：眼球枢轴取几何包围盒中心（左 +0.1598/-0.2686/+5.9600，右 -0.1567/-0.2701/+5.9601）；上牙刚性挂 head，下牙与舌头刚性挂 jaw；jaw 枢轴重置到髁突。详见 [P2 面部骨骼绑定方案](蓝图/P2-面部骨骼绑定方案.md)。
- [x] **面部表情能力评估**
  - 检查眼睑、嘴唇、嘴角、眉毛拓扑是否支持基础变形。
  - 先验证是否已有可复用形态键；当前场景除 Basis 外未发现表情键。
  - 完成条件：对每个统一控制键标记“通过/不支持/失败”，不把下颌运动误报成完整表情。
  - 实测（P2-3，2026-12-15）：眨眼（左/右）、张嘴、皱眉四个键接口全 pass 并出图；形态键类键位上报「不支持」。第二轮优化后眨眼生成能力也转 pass（睑皮在头壳里，靠上睑权重带驱动，绕眼球球心横轴 52° 全闭），张嘴按唇缝分区（缝两端内用两源最短边距竞争的内壁归属、端点外径向软过渡），上下唇沿口裂线分开露出口腔，嘴角无红线撕裂。详见 [P2 面部骨骼绑定方案](蓝图/P2-面部骨骼绑定方案.md)。
- [ ] **衣物绑定测试**
  - 先测试主体衣物和袖口，再测试鞋子。
  - 查验现存顶点组和空目标 Armature 修改器；未经验证不直接复用旧权重。
  - 完成条件：抬臂、肘弯、躯干旋转、屈膝时无明显脱离、异常拉伸或严重穿插。
  - 实测（P2-0，2026-12-15）：衣 ×3、鞋 ×2 的部件几何无法证实名称先验，置信度仅 0.60，按基线要求**不自动绑定**、保持 root 绑定并标 PENDING；正确做法是跨躯干/跨足部用权重而非刚性挂接，待人工确认类别后再做。
- [x] **头发与刚性附件跟随**
  - 长发先绑定到头部，暂不做摆动骨骼和物理模拟。
  - 若后续有眼镜、帽子等，再按刚性挂点验证。
  - 完成条件：头部运动时没有漂移或异常旋转，并明确标注尚不支持动态效果。
  - 实测（P2-2，2026-12-15）：头发部件置信度 0.95 confirmed，刚性挂 head，随头运动无漂移；摆动骨骼与物理模拟明确不支持。


- [x] **面部自动标注（运行时 MediaPipe）**
  - mediapipe crate 作为运行时依赖；输入是工程自己的 WGPU 渲染器出的面部图，像素与模型一致。
  - 实测：478 landmarks（含虹膜），8 张不同朝向渲染图 8/8 检出；eye ring 16 点、brow 10 点、lip 20 点。
  - 眼球枢轴以几何包围盒中心为准，模型 iris 只作交叉校验（偏差 0.0748 / 0.0743）。
  - 完成条件：导入资产后能即时给出面部锚点，不要求用户先跑外部脚本。已满足。
- [x] **面部骨骼与面部权重规则（SHA Skeleton 1.1）**
  - 骨架 26 -> 30 骨：新增 lid_upper_l/r、brow_l/r（parent=head，做成 control 骨，不进权重调色板）；jaw 枢轴重置到髁突。
  - 上睑骨由头壳眼孔边界环按**环自身 z 中位数**切上下段（不用眼球球心判断上下：孔缘开口中心低于球心），但枢轴取**过眼球球心的横轴**（x 取内外眦、y/z 取球心）；眉骨由眉部件包围盒内端 -> 外端推导。
  - 面部权重：口裂线 = 上下唇之间的缝线（`face_shell.rs::lip_curves` 按锚点走链规则实测两条唇缘曲线，检出 x ∈ [-0.0706,+0.0814]，39 切片）；缝两端内用两源最短边距竞争判内壁归属（head 2808 / jaw 1541 / tie 32 / unreachable 0，规则区与几何判据差异 92：jaw→head 79、head→jaw 13），平局/不可达回落几何判据（有符号距离 + 唇缘近者）并做 4 轮多数表决；缝两端当临时嘴角边界，端点外以端点为圆心径向软过渡（半径/半宽 2026-12-19 改为**按检出缝宽的比例 0.2**，本资产 0.0304 与原写死的 0.03 等价，换资产自动跟着嘴宽走）；缝内靠端点的硬标签 2026-12-19 改为**角点弧**：离端点越近越往颅骨侧收（角点当铰链），下颌权重沿唇缘平缓爬升，不再是 0/1 硬跳变；口腔后方与 front_limit（`face_front_limit` = -0.0984）之后交还求解器（混合权重必须降序）。`--lip-gap` 打印唇缝与内壁归属诊断。
  - 标注层唇角收口（2026-12-19）：FaceIt 唇链的汇合点 `mouth_side` 原来按「嘴角 → 脸颊轮廓点 50/280」混出来，落在脸颊高处，上下唇链在那里方向相反（角点夹角实测 13°，FaceIt 原生几何同处仅 1.1°），唇线在角点折成尖角。新增 `faceit.rs::apply_lip_corner_convergence`：汇合点改为沿下唇缘方向从嘴角外推（0.08×嘴宽），轮廓回到模型自己的唇形（角点夹角 43°）；规则幂等，旧 sidecar 直接读也生效，人工改过的点不受影响；sidecar 格式与原始检测值（`auto_position`）不变。
  - 完成条件：四根面部骨可生成、面部权重无撕裂、张嘴不拉长鼻梁。已满足（唇缝 + 内壁归属两轮修正后通过，jaw_open 嘴角目视无红线撕裂；真实嘴角仍为临时边界，见 P2 方案 §15）。
  - 遗留（已处理）：`规范/SHA-V1-骨架约定.md` §5.1 冻结骨名表已按 1.1 升版记录（30 根 = 23 deform + 7 control）；代码里 `--check` 报告头仍写「SHA Skeleton 1.0」，未改。
- [x] **运行时分发方式落地（2026-12-15 完成）**
  - 布局已定：`gpui_viewport_check.exe` 同级放 `runtime/mediapipe/libmediapipe.dll`、`runtime/models/face_landmarker.task`、`assets/characters/nren-12_preview.glb`、`assets/characters/nren-12_p1_rig_v1_sha_axes.json`。
  - `src/runtime.rs` 统一按 exe 相对路径解析资源（源码运行时向上查找工作区；可用 `MODEL_BONES_STUDIO_ROOT` 覆盖），不再使用 `CARGO_MANIFEST_DIR`；报告落盘也从 exe 同级 `artifacts/` 开始查找。
  - `mediapipe` 关闭默认 `download` feature，程序无联网下载分支；`--annotate-face` 在首次 dlopen 前设置 `MEDIAPIPE_LIB` 指向随包 DLL，显式环境变量优先。
  - 实测：独立临时目录仅放 exe + runtime/ + assets/，`--annotate-face` 478 landmarks、8 项面部锚点全部输出；`--check` 全链 33/33 通过，三份 artifacts 哈希与源码目录运行一致。
- [x] **基准资产复测眨眼生成能力（P2-4）——已取消**
  - 取消原因：睑皮在头壳里（不是独立网格），改为上睑权重带驱动后眨眼生成能力已转 pass，不再需要外部基准资产。
  - 实现：上睑骨绕过眼球球心的横轴转 52° 全闭（56° 轻微重叠）；权重带在调色板回填之后直接写 `Vertex.joints/weights`。
- [x] **形态键（P2-5）路线 D 烘焙与运行时** — 已完成（2026-12-16/17，详见 [P2-形态键方案](蓝图/P2-形态键方案.md)）
  - S1 解析 + S2 72 地标映射（17 direct / 40 ring / 15 derived）→ S3 199 骨摆位 + 90 DEF 骨权重 → S4 全量 52 形烘焙（`faceit_morphs.json`，51 形有位移，`tongueOut` 为 0）→ S5 GPU CSR morph + 52 形滑杆（对象树右键「编辑」内联展开滑块 + 复位）。2026-12-17 口径改为全 52 形原始语义导出（`mouthClose` 不再减 `jawOpen`，`eyeLook*` 照常导出）。
  - 导出：`--export-glb` 已写入 `mesh.extras.targetNames` 与 52 个 `POSITION` target，内嵌 draft/complete 缺项报告，Blender 5.2.3 回读通过（60 骨、17 蒙皮图元、52 键）。
  - 仍未做：**鼠标直接拖拽修形**（抓取表面、局部平滑衰减、影响半径、按次撤销、按角色/形态键保存重开）、**其余形态键的法线增量**（左右闭眼已按网格计算，视口和 GLB 复用）、`tongueOut` 空键（舌头部件未并入形态键）、8 激活上限 / 互斥策略、显式权重归零与正式发布配置。
- [ ] **重要需求｜在视口中用鼠标直接拖拽编辑形态键（未开工）**（适用于全部 52 个形态键，为动漫角色修正自动生成的表情。选中形态键并进入「编辑轨迹」后，直接按住模型表面需要修正的位置，沿期望方向拖到目标位置，松开后可继续抓取另一处。拖动方向和距离由鼠标决定，滑杆仅用于预览。）
  - 首版建议支持局部平滑跟随、调整影响范围、按次撤销，以及按角色和形态键保存修正。
  - 验收示例：在 `eyeBlinkLeft` 中抓住左上眼皮拖到期望的闭合位置，再单独微调眼尾。应能保持下眼皮和眼球原位，保存重开后保留修正，中性脸及其他形态键保持原样。再选一个嘴角或眉部形态键，用同一交互完成修正。
  - 当前仅具备滑杆 + 复位（2026-12-17）；上述编辑交互尚未开工。
- [x] **眉毛驱动范围修复（P2-6）：眉周皮肤跟随（方案 A，2026-12-15 续完成）**
  - 问题：`brow_l/brow_r` 当前是 control 骨，只刚性挂眉毛部件；`browInnerUp` / `browDown` 时眉毛动、额头皮肤不动，看起来像贴纸滑动。
  - 决策：**眉毛保持独立部件，不合并进头部网格**（独立发片是常规组织方式；合并会破坏独立材质/UV/换眉型能力，且眉头眉尾会被额头、眼睑权重拉歪）。
  - 方案 A（先做，纯规则可回归）：
    1. `brow_l/brow_r` 由 control 改为 deform，进入权重调色板（骨骼总数 30 不变，deform/control 由 23/7 变为 25/5）。
    2. 眉毛部件权重 1.0 到对应眉骨（保持现有刚性跟随）。
    3. 头壳上加眉周衰减权重带：以眉骨线段（`face_shell.rs` 已由眉部件包围盒推出）为中心，垂直方向约一个眉高半径 smoothstep 衰减；眉线附近皮肤权重 0.6–0.8，向上下衰减到 0，其余仍为 head；眉头侧（鼻根）衰减窄，眉尾侧稍宽。
    4. 实现方式复用上睑权重带的写法（调色板回填后直接写 `Vertex.joints/weights`）。
  - 方案 B（后置）：形态键 `browInnerUp` / `browDown` 同时包含眉毛部件与额头皮肤变形，依赖 P2-5；形态键落地后 A 作为骨骼级粗动、B 叠加细纹，两者不冲突。
  - 完成条件：`--face-pose` 出图 brow_down / brow_up 时眉周皮肤与骨骼同步位移、眉头处鼻根皮肤不明显上抬；`--check` 新增「眉周皮肤跟随」断言（眉线附近头壳顶点对 brow 骨权重 > 0 的比例）；SHA 1.1 骨名表 §5.1 的 deform/control 标记同步更新，artifacts 按新基线记录。
  - 实测（2026-12-15 续）：`brow_l/r` 升为 deform（55 deform / 5 control，骨名与父级不变），面部骨提前到通用求解器之前 append；`apply_brow_weight_rules` 先清掉求解器撒到全脸的眉骨权重，再在头壳眉线附近回填 0.75 峰值衰减带（内端窄、外端宽）。`--check` 新断言 `brow skin follows brow bones` = 274/304 通过，`palette is the deform bone set` 55/55，全部检查退出码 0；`--face-pose` 补上 `brow_up`（轴 X +25°，左眉 341 顶点平均位移 0.0593），GUI FACE POSES 增为五个按钮。眉毛部件仍独立刚性挂接，形态键 P2-5 未做。
  - 面部绑定 A 类已修复（2026-12-15）：A2 眉骨从平直线改为按眉部件顶点拟合眉弓弧线（head/tail 取真实眉头/眉尾，y/z 随眉形起伏）；A3 舌头从 100% 刚性挂 jaw 改为舌根 100% jaw → 舌尖 60% jaw + 40% head 渐变。
  - 面部绑定 B 类已收口（2026-12-16）：B1 下颌加髁突前移（`PoseState.translations`，`world = T · parent · local`，`jaw_open` 平移 `(0,-0.05,-0.01)`，下巴由后缩 `+0.0442` 变为前下 `-0.0058/-0.0423`）；B2 新增下睑带 `LidBand::lower_weight`（`LOWER_PEAK=0.10`/`LOWER_FALLOFF=0.045`，1439 顶点平均 0.038）——实现口径改为**同轴正权重**，原设想的负权重会把下睑压回去；B3 睫毛睑缘改 `LASH_BLEND=0.008` smoothstep 软过渡。B4 嘴角判定为**设计如此、不修**：检出缝两端（-0.0706/+0.0814）即当前正确口径，人脸本身不对称，不强制对称化；真实嘴角走**人工标注**，属脱离原型后必做能力（记在 §15/§16）。验收基线：build 0 warning、`cargo test --workspace` 5/5、`--check` 20/20 + deform 55/60 + brow skin 620/659、`--face-pose` 5/5 pass。
  - 面部绑定 C 类 + D1 已收口（2026-12-16）：C1 面部 pose 判据从「位移 > 1e-3」升级为语义断言（眨眼＝上睑缘相对眦线闭合率，实测 154%/163%；张嘴＝唇缝开口增量 `0.0112 → 0.0722`；眉＝方向 + 眉周跟随率），block 计入 `--face-pose` 退出码，反证 8° 眨眼闭合率 25% → block + 退出码 1；C2 新增头壳**混权 LBS** 跟随统计（brow 166 顶点 91% 同向、blink 481/461），`brow_up` 的 expectation 首次真正被验证；C3 `relocate_bone_head` 把 `eye_l/r` 挪到眼珠包围盒中心（0.0120 / 0.0076），并给 `bind pose matches landmarks` 加 `RELOCATED_PIVOTS` 登记口径（容差 0.02，报告写明迁移量）；C4 `ACCEPTED_PENDING_PARTS` + `check_pending` 让未登记 PENDING 在 `--check` 直接 block（实测 5 accepted / 0 blocking）；D1 审计发现真实缺陷在**下睑带泄漏**（方盒筛掉的 2143 顶点带 0.10 峰值权重＝鼻侧/脸侧/后脑皮肤，眨眼会一起拉走），方盒换成按「到睑缘多边形距离」的平滑眼窝窗 `LID_GATE_START=0.075 / LID_GATE_END=0.12`，上睑带不受影响、眨眼数字不变，下睑有效覆盖 1439 → 460–510 顶点，`--check` 新增 reach 双向审计并计入退出码。
  - 遗留观察（未改）：眨眼闭合率 >120% 说明睑缘越过眦线约 6 mm（压实闭合），静态图无问题；想更接近真人可把 blink 角度从 52° 降到 ~45°，纯参数。
  - C/D 类已全部收口；下一步按原优先级推进（衣物/头发权重 → 手指遗留两项 → 形态键 P2-5 → 标注确认闭环 → 导出验证闭环）。
  - **P2-5 形态键路线已定（2026-12-16）：路线 D · FaceIt 骨网烘焙**（详见 [P2-形态键方案](蓝图/P2-形态键方案.md)）。否决 A 手雕（误差大、微调难）、B 程序化（形状不完美）、C 重定向（单状态脸无样本）。原理：FaceIt 自带骨网 + 52 姿势表 → 绑定 → 摆姿势 → 烘焙顶点位移。推进顺序 S1 解析 FaceIt 数据 → S2 地标映射 → S3 骨网放置 → S4 烘焙 → S5 运行时。MediaPipe 当前定位为流程打通 + 辅助后期人工标注；人工标注约定按 FaceIt 语义点标。
  - 睫毛白色修复（2026-12-16）：loader 对无贴图图元改为 `baseColorFactor × COLOR_0`（glTF 规范），睫毛恢复深棕。
  - 张嘴幅度（2026-12-16 讨论）：20°（开口 47% 嘴宽）偏大，13°（36%）更自然；代码未改，对比图在 `face_probe_out/jaw_discuss/`，待决策。
  - **[x] S2 地标映射完成（2026-12-16）**：`crates/model-core/src/face/faceit.rs` 72 条映射 + `--faceit-landmarks` CLI，实跑 **17 direct / 40 ring / 15 derived / 0 missing**，15 个 C 档点列入人工复核（12/13/15/16/26/27/59/60/65–71）。sidecar 写 `assets/characters/nren-12_preview_faceit_landmarks.json`，72 点叠画核对图 `face_probe_out/faceit/probe_dots.png`（绿=A/B，红=C）。三个实跑才暴露的坑已修：① 快照 margin 1.15 把下巴切出画面（MediaPipe 下颌 6 点全读背景）→ 1.45；② 邻点深度沿原射线投射会点进颅骨（y 跑到 +0.11…+0.45）→ 三维点改沿「采到深度的那个像素」投射，搜索半径 1→2→4→8 px；③ 下颌环点序≠弧长，`jaw_hinge` t 0.62 落在颊中 → 0.88，`jaw_mid` → 0.52。验收：build 0 warning、`cargo test --workspace` 7/7、`--check` 20/20 退出码 0。
  - S3（骨网放置）/ S4（52 姿势烘焙）/ S5（运行时 morph）未开工。
- [x] **手指骨骼（P2-7，SHA Skeleton 1.2，每手 15 骨）** — 已完成（2026-12-15）
  - 前置可行性（2026-12-15，详见 [P2 手指骨骼方案](归档/P2-手指骨骼方案.md)）：MediaPipe 手部在 pitch ≥ 0 一侧 **18/18 = 100%** 检出（置信度 0.63–0.999），21 点逐指落在指尖/指节/指根/腕点；pitch < 0 一侧严格阈值 0/8，所以渲染视角必须固定在 pitch ≥ 0。**该侧实测是手背**，见下方 2026-12-15 复查更正。
  - 粒度：每手 15 骨（拇指 3 + 四指各 3），total 30 → 60 根；`hand_l/r` 保留为掌骨；变形骨 23 → 53，控制骨 7，镜像基名 26 对。
  - 落地方案：`load_glb` 保持纯 CPU、可重入，所以拆两段——`--bake-hands` 渲染手背图（pitch ≥ 0）→ MediaPipe 21 点 → 深度回投影 → 写 `<模型名>_hand_joints.json`（sidecar，带顶点量化签名，过期自动作废；缺失/过期时**不加指骨**并在报告里明说，绝不编造关节）；`load_glb` 读 sidecar 生成 60 骨。
  - FFI（`src/hand_landmarker.rs`）：随包 DLL 是 v0.10.35 ABI（56 字节 `MpBaseOptions`、`handedness` 在 result 首位），与 pip mediapipe 1.4.0 的 21 点 normalized + world 坐标逐位一致（max|Δ|=0）。
  - 权重求解在建骨前先用网格截面修正手背投影点。指管之间按焊接网格上的最短路径和骨轴距离分区，指根沿实际三角形边平滑，大鱼际渐变至拇指掌骨。原始 sidecar 保持不变。
  - 验收（2026-12-15 历史基线）：结构 60 骨齐 / 26 对镜像 / 轴正交 4.17e-7；权重 53 palette、45863 顶点、6 区域主导 100%；手指探针 **20/20 pass**（fist_l −38.6%、fist_r −54.7%、palm_l 0.00000、palm_r 0.00061、point 食指 0.00058/0.00000 对 无名指 0.244、oppose 掌平面内收拢 +37.0%/+51.4%，阈值 ≥25%）；8 张姿态出图在 `assets/characters/hand_probe_out/finger_pose/`。
  - 2026-12-18 复查发现，点指图中从食指下方拉出的三角形来自中指末节错误混入食指权重。独立指管的窄缝也会满足旧版距离比阈值。通过逐指、交替和不同屈曲程度的控制器回归，按最大边长变化检测这类局部问题。
  - 未验证：深度回投影的 3D 点位绝对精度、非 T-Pose 与手套类资产、1.2 骨架尚未在 Blender 侧重重建。
  - 2026-12-15 复查更正：烘焙与出图里说的「掌侧」实为**手背**（pitch +90 在 GLB +Y 上方，掌心朝 −Z）。MediaPipe 只认这一侧（18/18），真掌面 0/8；21 点因此回投影到背侧皮肤，骨轴贴背侧表面而非管心。`--finger-pose` 默认机位已改为 pitch −90（真掌侧），新增 `--pitch` / `--yaw`，8 张验收图已重出。
  - 复查待办（按优先级，暂不影响可用性；3/4 已于 2026-12-15 续完成）：
    1. 对掌姿态拇指远节穿进掌面（左 75/201、右 49/129 顶点，最深 0.074/0.063），掌侧图上是一条锯齿交线；扫 12 组外展×横摆无改善，根因是拇指铰链轴按四指同一掌心法线建（冻结契约），要改轴向规则或让掌面跟随凹陷。审计 `pose.rs::thumb_penetration` 只进报告不进判定。
    2. ~~掌/指边界权重悬崖~~（已完成，2026-12-18）：掌骨主导顶点 100% `hand_*`，紧邻顶点 0.34 `pinky_01` / 0.26 `ring_01`，握拳/点指时指根掌面三角形拉伸 4.99×/4.43×/4.11×。已由 `apply_hand_weight_rules` 的 MCP 连续过渡与指管重建修复，掌指接缝三角形 102/105 → 0/0，`--check` 新增接缝/跨指/单指隔离回归。
    3. ~~烘焙健壮性~~（已完成）：四视角全评估并按 presence/visibility + handedness 置信度择优；handedness 不符换视角（全不符时兜底不镜像）；`world` landmarks 做尺度无关骨段比例校验，中位偏差 >50% 告警（本资产实测 28–34%）。生产 sidecar 未重烘焙；临时 GLB 副本完整跑 `--bake-hands` 通过（生产基线不变）。
    4. ~~代码注释措辞~~（已完成）：`hand_bake.rs` 文件头与 `VIEW_CANDIDATES` 注释已改为「手背优先」。

## P3：完成导出验证闭环

- [ ] **确定正式导出配置**
  - 选择一个实际下游运行时作为兼容验证目标（Unity、Unreal、Godot 或用户指定环境），确认 GLB 坐标、骨架、权重、材质和形态键兼容要求。
  - 完成条件：导出参数及资产元数据格式有版本记录。
- [ ] **导出并重新导入验证**
  - 对比骨骼名/层级、网格、材质、权重、表情映射和动作结果。
  - 完成条件：重新导入后关键结构和动作测试仍通过。
- [ ] **生成模型质量报告**
  - 汇总规范检查、绑定状态、面部支持、附属部件状态、导出结果和剩余警告。
  - 完成条件：状态为 pass/warning/block，失败原因可定位且不虚报完成。

## P4：扩展测试覆盖

- [ ] 收集并授权至少一套无衣物或简单衣物的标准 T Pose 基准人体。
- [ ] 增加不同体型、不同拓扑、不同面部结构的正例。
- [ ] 增加错误朝向、非标准姿势、缺失肢体、严重穿插等负例。
- [ ] 扩大基准集后统计重复运行一致性、成功率和失败原因。
- [ ] 基于失败样例再决定是否投入 AI 辅助识别或修复。

## 阶段实施方案：视口直连 WGPU 与 crate 拆分（2026-12-15 立项；阶段 A–D 完成，阶段 E 待验收）

**目标（本次改造范围）：**

1. 视口由「WGPU 离屏渲染 → `copy_texture_to_buffer` readback → CPU 字节 → GPUI `RenderImage`」改为独立 WGPU 子窗口直接 present，去掉每帧 CPU 像素往返，完成"真正使用 GPU"。
2. 罗盘（导航 gizmo：6 轴 + 2 层背景 + 热区）与固定视角/正交视角按钮从视口浮层移到右侧 inspector 面板；视口内只保留场景、骨架/组件叠加与拾取——这些本来就由 wgpu 绘制。
3. 以 Cargo workspace 拆分 crate，让渲染核心不依赖 gpui-kit，可被不同 UI 前端（当前 gpui-kit、后续子窗口宿主）复用。

**约束与既有结论（来自原型实测与上游调研）：**

- GPUI 0.3.0 / gpui-kit 1.0.0 未提供稳定的外部 wgpu 纹理接口：gpui #1666 / #3168 / #4007 均为 `not_planned`，Zed #60572 / #64849 无合入实现；"[patch.crates-io] 打快照补丁"是上游唯一认可的临时手段，会绑死版本。因此"外部纹理塞进 GPUI"不可行，改走独立 wgpu 子窗口。
- 子窗口方案下，输入翻译、坐标/DPI 映射、拾取闭环、焦点/键盘、窗口生命周期都要在新宿主里各自落地；把罗盘/按钮移出视口可避免在 wgpu 里重做文本渲染与命中测试，是降低改造面积极关键的一步。
- 当前是单 binary crate：`src/main.rs` 只有 12 个 `mod`，`crate::` 路径遍地；`render` 反向依赖 `loader` / `pipeline` / `pose` / `skeleton` / `report`（`src/render/service.rs:15-21`）。拆分前必须先把纯数据/算法下沉，否则会形成循环依赖。
- `Cargo.toml` 的 `[profile.dev.package."*"] opt-level = 3` 是为 8192² 纹理解码加速（opt-level 0 需 ~113 s，3 需 ~5 s）；workspace 成员同样按 package 处理，拆 crate 后必须显式配置成员 profile，否则改渲染代码每次都全量带优化重编译。
- 验证必须用真实工具链二进制 + 独立 target：`$env:PATH = 'C:\Users\woddp\.rustup\toolchains\1.100.0-x86_64-pc-windows-msvc\bin;' + $env:PATH`，`$env:CARGO_TARGET_DIR = 'target-verify'`。直接 `cargo` 在此环境权限失败，共享 target 曾与 GUI 进程争用 `rust_embed_impl-*.dll` 触发 LNK1104。

### 阶段 A：workspace 骨架 + model-core 抽取（2026-12-15 完成）

- [x] 把 `prototype/gpui_viewport_check` 升级为 Cargo workspace root，`model-core` 作为首个成员；根包（GUI 二进制）保留在 crate 根。显式配置 `[profile.dev.package.model-core] opt-level = 0`，覆盖通配的 `opt-level = 3`，避免成员 crate 全量带优化重编译。`viewport-render` / `studio-app` 推迟到阶段 B/C 需要时再建，避免空壳成员。
- [x] `model-core` 收纳无 GPU、无 GUI 的纯数据/算法：`config`、`loader`(+weights)、`rig/*`（landmarks / pose / skeleton / skinning）、`face/{bones,parts,shell}`、`pipeline`、`report`、`runtime`、`hand/bones`。逐个把 `pub(crate)` 提升为 `pub`（loader 42 处 + pipeline 4 处），并确认没有反向引用 gpui 或 wgpu。
- [x] 破解 `loader → hand_bones → face_shot::FaceFrame` 循环：`FaceFrame`、`HandLandmark`、`HandDetection` 都是纯数据（Vec/Mat4/f32），下沉为 core 的 `face/frame.rs` 与 `hand/landmark.rs`；GPU 宿主侧 `face/shot.rs`、`hand/landmarker.rs` 改为 re-export，保持 `crate::face_shot::FaceFrame` 等路径不变。
- [x] 主 crate `main.rs` 用 `pub use model_core::{config,loader,pipeline,report,runtime}` + 别名（`pose`/`skeleton`/`skinning`/`face_bones`/`hand_bones` 等）替代原 `mod` 声明，使宿主机内 122 处 `crate::` 引用原样有效；删除已搬走的重复源文件。
- [x] `hand/bake.rs` / `hand/landmarker.rs`（MediaPipe FFI + 渲染出图）与 `face/{annotate,pose,shot}`（GPU 出图）暂留宿主层，阶段 B 再定归属。
- [x] 验收：`cargo check --locked` 无警告；`model-core` 单测 3/3 通过（骨名唯一、链到 root、shader 数组与 JOINT_COUNT 一致）；`--check` 全链通过（骨架 8/8、权重 17/17 含眉周、姿态 12/12 + 手指 20/20）。三份 artifacts 哈希与原始代码对照逐字节一致：`p1-1=261A0F07`、`p1-2=D3EB2AB8`、`p1-4=8B7488AF`（此前记忆里的 `15252D60`/`6A7A2A55` 是 P2-6 之前的旧基线，已作废）。`cargo tree -p model-core` 确认无 gpui / wgpu / mediapipe / libloading / pollster——core 可被任意宿主复用。改造前源码备份在 `prototype/gpui_viewport_check_pre_refactor_backup.tar.gz`。

### 阶段 B：viewport-render crate（2026-12-15 完成）

- [x] 把 wgpu 后端（`render/backend/*`）、`camera`、`overlay`、`service` 与 4 个 `.wgsl` shader 整体移入 `viewport-render`，只依赖 model-core（+ glam/wgpu/bytemuck/pollster/gltf/anyhow），不依赖 gpui-kit。修正 4 处 `crate::render::*` 自引用为 `crate::*`，3 处 shader `include_str!` 相对路径由 `../../` 改为 `../`。
- [x] 主 crate `main.rs` 用 `pub use viewport_render as render` 替代 `mod render`，使宿主内所有 `crate::render::*` 路径原样有效；删除已搬走的 `src/render/` 与无引用的顶层 `.wgsl`。
- [x] `FrameMessage` 的 CPU 字节回传保留为兼容路径（headless 快照仍需），但不再作为 GUI 的必经通道（阶段 C 改为直接 present）。
- [x] 验收：`cargo check --locked` 无警告；`cargo tree -p viewport-render` 确认无 gpui 依赖；`--check` 全链通过且三份 artifacts 哈希与阶段 A 一致（`261A0F07`/`D3EB2AB8`/`8B7488AF`）；GPU headless `--face-pose --only brow_up` 出图通过（577 顶点平均位移 0.0669）。`--finger-pose`/`--annotate-face` 依赖 MediaPipe 运行时库，路径未改，走原有宿主层，阶段 E 再统一复测。

### 阶段 C：wgpu 子窗口直连（代码完成，GUI 运行时待验收，2026-12-16）

**当前状态：** Windows 子窗口、surface 交接、输入桥接、拾取和回退路径都已写入；`cargo check --locked` 无警告，`cargo test --locked` 2/2，`--check` 全链通过且三份哈希不变（`261A0F07`/`D3EB2AB8`/`8B7488AF`），GPU headless `--face-pose --only brow_up` 通过。当前环境仍无法肉眼确认子窗口 present/交互，最终验收需在有显示器的 Windows 上运行 GUI。

**架构决定：**
- `attach_native_view` 是 macOS `NSView` 专用，Windows 不用；自建 `WS_CHILD | WS_VISIBLE | WS_TABSTOP` HWND，复用 gpui 的 Windows 消息泵，不另开消息循环。
- GPUI 主线程创建 WndProc/HWND，并通过 `<Window as HasWindowHandle>::window_handle()` 取真实父 HWND；`src/app/native_viewport.rs` 负责 `SetWindowPos` 跟随、DPI/尺寸、焦点/捕获与 `DestroyWindow`。
- wgpu `Surface` 留在 GUI 线程（遵守 raw-window-handle 的线程归属）；渲染线程用 `GpuContext` 的 clone 创建资源，GUI 线程 `SurfaceHost::acquire()` 得到 `SurfaceTexture` 后经 bounded channel 交给渲染线程，渲染线程调用 `Queue::present`。
- `post.wgsl` 保留 readback 路径的 `.bgr` FXAA；swapchain 使用独立的 `fs_fxaa_surface`（普通 RGB）和按目标格式创建的 pipeline。surface 优先 `Rgba8Unorm`，其次 `Bgra8Unorm`；sRGB 变体暂不支持。
- 子窗口聚焦时的鼠标/滚轮/键盘事件经 channel 回到 16 ms UI 循环，复用 `viewport_*_at` 与 `handle_*_named` 纯逻辑；`image_rect` 仍是 GPUI 与原生坐标的共同映射基准。
- 回退开关：设置 `MODEL_BONES_STUDIO_NATIVE_VIEWPORT=0` 或 `MODEL_BONES_STUDIO_LEGACY_VIEWPORT=1` 可禁用子窗口；surface 创建失败时自动销毁 HWND、断开 texture channel，渲染线程恢复 readback 路径。

**已落地（待 GUI 实测）：**

- [x] `NativeViewport` 跟随 viewport 布局，创建/销毁 child HWND；surface 尺寸按 DPI 与 image rect 重配置。
- [x] 颜色输出直接写 swapchain 并 present；正常帧不再 `copy_texture_to_buffer`，`FrameMessage.color` 在 surface 模式为空；component-id mask 仍按需读回用于拾取。
- [x] 鼠标/滚轮/键盘桥接：left drag orbit、Shift+drag pan、Alt+drag bone rotate、wheel zoom、`R`/`Shift+R`、固定视角数字键；鼠标离开子窗口仍保持 capture。
- [x] 拾取仍走 component mask + CPU 骨骼投影，与姿态快照同源；native 模式下隐藏 GPUI 的 `component_label`，组件名保留在右侧 inspector。
- [x] 编译与非 GUI 回归：`cargo check --locked`、`cargo test --locked`、`--check` 哈希、`--face-pose` 出图全部无回归。

**待 GUI 运行时验收：**

- [ ] 启动后模型出现在子窗口且颜色正确（无红蓝对调）；orbit / pan / 滚轮 zoom 与点击选骨骼/组件可用。
- [ ] 缩放、移动、最小化/恢复、跨 DPI 时子窗口贴合 viewport；关闭时不残留 HWND，且不抢主窗口焦点。
- [ ] 状态栏显示 `GPU render → swapchain`，`last_render_ms` 不再包含颜色 readback 耗时；如需回退，设置上述环境变量后能恢复原 readback 视口。

### 阶段 D：罗盘与视角按钮移到右侧（2026-12-15 完成）

- [x] 保留 `compass.rs::gizmo_axes` / `gizmo_layers` / `gizmo_hits` 的方向与投影数学，新增 `view_controls_panel()` 聚合罗盘 + 固定视角开关 + 正交视角按钮；从 `viewport_panel` 删除右上角浮层与三个参数。
- [x] 右侧 inspector 面板新增"视角"卡片（`view`），置于"对象"之上，复用现有 `set_view` / `toggle_fixed_views` / `view_button` 回调。`shell.rs` 改为把 `view_controls` 传给 inspector 而非视口。
- [x] 验收：`cargo check --locked` 无警告；`--check` 全链通过且三份 artifacts 哈希不变（`261A0F07`/`D3EB2AB8`/`8B7488AF`）。
- [x] 遗留已处理：阶段 C 原生子窗口启用时隐藏视口内的 `component_label` GPUI 浮层，组件名由右侧 inspector 显示；legacy 回退路径仍保留原浮标。罗盘与视角按钮仍在右侧面板。

### 阶段 E：回归与收尾

- [ ] 全链回归（`cargo check --locked`、`cargo test --locked`、`cargo run --locked -- --check`）与 artifacts 哈希比对；更新 README、方案文档与本节状态。
- [ ] 记录未决风险：子窗口跨 DPI、多显示器、z-order 边界、上级窗口重绘协调；按实测补充。

**执行顺序：** A → B → C → D → E。每阶段单独验收后再进入下一阶段；任一阶段回归不通过则停下定位，不带着失败往下走。

## 当前优先执行顺序

> 各任务的完成状态见 [STATUS.md](STATUS.md) 的 E 节；本节只记执行先后关系。

1. **端到端管道已可操作**（详见 [STATUS.md](STATUS.md)）：导入 GLB → 自动草稿骨架 → 自动简化权重 → 视口点选骨骼/拖动旋转/探针按钮 → 实时变形；`cargo run --locked` 启动 GUI，`cargo run --locked -- --check` 无头回归。
2. 变形质量问题（头颈接缝、肘膝折叠）统一保留为 warning，待主流程稳定后集中列修正点和可选方案再处理。
3. 标注确认闭环在变形质量处理之后回归：把 draft 骨架升级为确认流程产出，恢复「未确认候选不能生成正式骨架」门槛；候选生成器与数据约定保持不变。
4. 导出验证阶段再选定实际下游运行时，检查 GLB、尺寸和骨架兼容性。

  - 手部动态变形回归见 [STATUS.md](STATUS.md) D 节「蒙皮权重手部修复」及 `prototype/gpui_viewport_check/artifacts/p1-4-probe-report.txt` 中的 `stretch_l/r`。

## 当前风险/限制

- Blender 当前 MCP 插件协议为 15，工具服务期望 19；只读检查可用，后续场景自动化如遇兼容问题再升级插件。
- 原始场景 `nren-12.blend` 和静态预览 GLB 没有有效 Armature；P1 工作副本 `nren-12_p1_body_rig_v0.blend` 已含主体骨架和主体权重，但其他部件仍未绑定（Studio 侧 P2-0/P2-2 已完成眼球、上下牙、舌头、眉、睫毛、头发的刚性绑定；衣、鞋仍未绑定）。
- 形态键路线 D 已打通 S1–S5（52 形烘焙、51 形有位移、GPU 运行时 + 滑杆），`--export-glb` 已可写出 52 个 `POSITION` target 与 `targetNames`；仍缺：鼠标拖拽修形（当前仅滑杆 + 复位）、其他形态的法线增量（左右闭眼已支持。视口的局部底色保护和中间阶段不随标准 GLB 导出）、`tongueOut` 空键（舌头部件未并入）、8 激活上限 / 互斥策略、显式权重归零与正式发布配置。
- 眉毛仍刚性挂 `brow_l/r`，但 P2-6 已把两骨升为 deform 并在头壳加眉周衰减带，`--check` 断言 274/304 近眉顶点带眉骨权重；细表情（真实皱纹/嘴角）已由形态键覆盖一部分，真实嘴角标注仍待人工标注闭环。
- 手指骨已落地（P2-7，SHA 1.2，60 骨），但依赖 sidecar：`nren-12_preview_hand_joints.json` 缺失或顶点签名过期时，`load_glb` 会退回 30 骨并在报告里明说，不会编造关节。换模型/改网格必须先重跑 `--bake-hands`。
- 手指间距很小时需结合网格连通性排查。换资产后需复查点指与交替屈指，特别是指间真实连面、重叠表面和手套模型。
- MediaPipe 手部检测对视角敏感：只认 pitch ≥ 0 一侧（严格阈值 18/18），pitch < 0 一侧 0/8。**注意这一侧实测是手背**（掌心朝 −Z），此前文档叫「掌侧」；烘焙出的 21 点落在背侧皮肤上，加载时用指骨截面校正，截面不可靠时保留原链。标注流程必须显式取该视角并把所用视角记入报告。
- 对掌穿插仍需人工复核。2026-12-18 二次修复后，掌面深度审计标记左手 9/234、右手 0/210 个拇指顶点，左侧最大深度 0.0067（SHA 单位）。该统计是局部深度估算。
- 面部表情的**接口可用**与**生成能力**均已 pass：眨眼靠头壳内的上睑权重带驱动（绕眼球球心横轴 52° 全闭），张嘴按唇缝分区（缝两端内两源距离竞争的内壁归属 + 端点外径向软过渡）露出口腔，jaw_open 嘴角目视无红线撕裂；残留限制是真实嘴角仍以检出缝两端作临时边界（左右不对称），后续人工标注真实嘴角。表情细节已由 51 个非空形态键覆盖；`tongueOut` 仍为空键。
- libmediapipe 运行时库约 27.4MB 已放入 `prototype/gpui_viewport_check/runtime/mediapipe/`，随包分发只需复制 `runtime/` 与 `assets/`；crate 的 `download` feature 已关闭，缺 DLL 会直接报错。
- `规范/SHA-V1-骨架约定.md` §5.1 已升到 60 根（SHA 1.2，含每手 15 指骨），代码侧 `config::JOINT_COUNT = 60`、`--check` 报告头与层级断言同步写 1.2，`annotations.rs` 的 `SKELETON_STANDARD` 也升为 `SHA-Skeleton-1.2`。新基线：`p1-1` = `261A0F07`、`p1-2` = `D3EB2AB8`、`p1-4` = `8B7488AF`（P2-6 骨名表 deform/control 标记与眉周权重带变更后的基线；此前记忆中的 `15252D60` / `6A7A2A55` 及更早的 `2801E60A` / `584E118D` / `2DD4630B` 均已作废）。
- 当前源场景为 Z-up；Studio 内部约定已固定为右手 +Z-up。下游如采用不同轴向，在 P3 导出适配时转换。

## P3：MediaPipe 人体检测与骨架生成（2026-12-19 新增）

> 需求与设计见 [蓝图：MediaPipe 人体检测与骨架生成需求设计](蓝图/MediaPipe人体检测与骨架生成需求设计.md)。目标：导入模型不保证是 T-Pose，改用 MediaPipe 检测真实人体关节 → 深度回投影成 SHA 候选点 → 人工确认 → 生成正确的身体骨架；脸部沿用同一思路。

- [x] **S0 MediaPipe Pose FFI 与资源（2026-12-19 落地）**
  - 本项目内新写 `src/pose_detect/mediapipe_ffi.rs`：v0.10.35 ABI（PoseLandmarkerOptions 88 字节 / Result 48 字节），compile-time assert 锁布局；不动 `motion_capture`。
  - 随包 DLL 实测只导出 `MpPoseLandmarkerCreate` / `DetectForVideo` / `Close`，**没有 DetectForImage** → 只能 VIDEO 模式 + 单调时间戳，单图检测按「视频第 0 帧」喂。
  - `pose_landmarker_lite.task` 从 `motion_capture/runtime/models/` 复制进本项目 `runtime/models/`。
  - 完成条件：`cargo check` 通过；`--detect-pose` 能跑出 33 点。
- [x] **S1 全身离屏取景 + 端到端检测（2026-12-19 落地并实测）**
  - `src/pose_detect/shot.rs`：复用视口自己的 WGPU 管线，只画主体身体部件（不画头发与衣物，衣物会盖住手臂轮廓），按包围盒构图，输出颜色 + 深度 + 相机矩阵。
  - `src/pose_detect/pipeline.rs`：取景 → 检测 → 报告；`--detect-pose` 打印 33 点与肩腕高度差（粗看 T/A-Pose）。
  - 完成条件：`--detect-pose` 在基准角色上稳定检出人体并给出合理的肩/肘/腕/髋/膝/踝位置。
  - 实测（2026-12-19）：基准角色 `nren-12_preview.glb` 正面取景 1024² → 33 个 landmark 全部检出（可见度 0.64–1.00），产出 23 个 SHA 候选点、`sanity: ok`；肩肘腕左右位置与基准角色一致，**左右语义实测确认：MediaPipe `left_*` → SHA +X**（正面取景时角色左落在图像右侧，与 FaceLandmarker 的 X 镜像不同，两个检测器语义要分别校验）。
  - 顺带修掉一个启动即崩的问题：`loader.rs` 把 `TEXTURE_SIZE` 提到 4096，而设备仍按 `downlevel_defaults()` 申请（贴图上限 2048），贴图数组创建被 wgpu 校验拒绝、渲染线程 panic。改为按适配器真实能力申请 + 贴图边长按设备收敛（本机 RTX 3050 上限 32768，实际用 4096）。

- [x] **S2 深度回投影 + SHA 26 点映射 + 合理性校验（2026-12-19 落地并实测）**
  - 复用 `face::annotate` 的深度回投影策略（1→2→4→8 px 递增搜索取最前表面）；渲染空间是 GLB Y-up，转 SHA 用 `face_bones::glb_point_to_sha`。
  - MediaPipe 33 点 → SHA 26 个必需地标；中轴点（pelvis/spine_01/spine_02/chest/neck/head/root）与 jaw/eye_l/eye_r 需插值或由面部检测补齐。
  - 合理性校验：肢体长度比例、关节顺序单调、左右对称、轮廓贴合、可见度门槛；任一项不过则整组拒绝并保留原候选。
  - 左右语义必须实机校验一次再写死（Pose 与 Face 两个检测器的左右语义不保证一致）。
- [x] **S3 视口入口与标注抽屉联动（2026-12-19 落地，待实机验收）**
  - 视口内「自动识别（身体）」按钮 → 写候选 → 标注抽屉高亮低置信度点；重新识别保留 `edited=true` 的人工点。
- [x] **S4 面部链路进视口（2026-12-19 落地，待实机验收）**
  - 串起已有 `face_annotate` → `faceit_landmarks` → `rig_fit` → `faceit_weights` → `pose_bake`；产物与 CLI 一致；顺带回填 jaw/eye_l/eye_r。
- [x] **S5 加载即自动识别 + 状态栏进度（2026-12-19 落地，待实机验收）**
  - 探测 GLB 是否自带 `skins`：有则报告「自带 N 根骨，未自动采用」，无则自动跑识别。
  - 7 个阶段进度显示在底部状态栏右端（`ui/panels.rs::status_bar` 现有 `model_note` 位置）。
- [x] **S6 规范修订与文档闭环（2026-12-19 落地）**
  - `规范/SHA-V1-骨架约定.md` §4 参考姿势条款：从「只支持 T-Pose」改为「支持检测确认的静立姿势（T/A/自然站姿）」，骨名与父子契约不动；文件头加修订注记，SHA-Skeleton 1.2 冻结表未动。
  - 状态与证据同步到 [STATUS.md](STATUS.md) 与 `.ai/modules/{face,pose_detect}.md`。

- [x] **S10 未确认部件不加骨、不校正枢轴（2026-12-19 落地）**
  - 规则一（新增骨）：面部骨只由**已确认**的部件推导——`loader/weights.rs::derive_face_bones` 与 `loader.rs::brow_meshes` 都加 `confirmed` 门槛，未确认的眼球不出上睑骨、未确认的眉部件不出眉骨（眉弓拟合的顶点也跟着不给，两边顺序保持一致）。
  - 规则二（校正已有骨）：`loader.rs::relocate_eye_pivots` 遇到未确认的眼球部件直接跳过——骨头留在 landmark 估算点，**不删骨**（眼球骨本来就在骨架里，删掉比不校正更糟）。`format_eye_pivots` 的空记录文案改为「no confirmed eyeball part」。
  - 规则三（权重规则）：`apply_face_weight_rules` 改用 `confirmed_lower_teeth_geometry`——只认**已确认**的下牙部件，未确认时整条规则不跑、不改任何权重。口裂分区（`lower_teeth_geometry` → `MouthSheet`）按选择保留：它是几何测量，不是权重归属；下颌影响域闸门照旧运行，它只收权、不新增归属。舌头的软权重带与睫毛的逐顶点绑定本来就已经卡 `confirmed`。
  - 决策：FaceIt 定位器不动（缺定位器会让骨网缺骨、形态键退化）。
  - 实测：基准角色 `nren-12_preview.glb` 全部眼球／眉部件已确认 → 4 根面部骨、2 个枢轴、60 骨，行为不变；`role-1_export.glb` 的 `HG_Eyes`／`HG_TeethLower`／`HG_TeethUpper` 只有名称先验（0.60，未确认）→ 不再出面部骨、不校正枢轴，26 骨；在对象树里确认后整模重载才补上。
  - 回归：`loader::part_rules_tests` 6 条（未确认不加骨、已确认照旧出骨、未确认不校正枢轴、已确认照旧校正、未确认不驱动面部权重规则、真实资产上的不变量），`cargo test -p model-core` 77 passed / 0 failed；`cargo check` 与 `ai-index check` 退出码 0。
  - 遗留：GUI 实机验收；exe 被运行中的 app 占用，需关掉后重新构建。

- [x] **S9 部件确认 UI + sidecar（2026-12-19 落地）**
  - 目标：眼球、牙齿、舌头、眉毛、睫毛这类部件分类不可靠时，让用户手动确认类别；确认结果落盘、重开有效，部件几何变了就作废。规则（「未确认不加对应骨骼」）留到下一步，本轮只做入口。
  - model-core：`PartClassification` 加 `manual` 字段、`PartKind::from_label` 逆映射；`loader.rs` 新增 `part_classification_signature` / `restore_part_classifications` / `write_part_classifications`，`load_glb` 分类后立即叠回 sidecar；`LoadedCharacter` 加 `part_signature`（写 sidecar 时要带同一个签名）。签名不符、读不到、解析失败都静默回退自动分类——分类 sidecar 不该让模型加载失败。
  - viewport-render：`GpuRenderer` 保存 `classifications` / `part_signature` / `model_path`（初次加载、换模型、身体重算三处都要更新），`SharedRig` 发布给 UI。
  - UI：对象树每个部件一行（`src/app/parts.rs` 出数据、`src/ui/inspector.rs` 画行），点行展开类别下拉与分类依据，行尾「确认」写 sidecar；人工确认过的部件多一行「撤销人工确认」。写盘与重载放后台线程，界面轮询结果。
  - 决策：确认后走**整模重载**（`RenderCommand::LoadModel`）而不是身体重算——分类会改面部骨与刚性挂接，骨骼清单可能跟着变，而 `reload_body` 只接受骨骼清单不变的重建。
  - 验证：`cargo check` 退出码 0（无新增警告）；`cargo test -p model-core` 71 passed / 0 failed（新增 sidecar 往返 4 条：人工确认覆盖、签名作废、空表删除、缺失/损坏回退）；`ai-index update` 与 `check` 退出码 0。
  - 遗留：规则未上（未确认的部件仍按自动分类参与面部骨生成与眼球枢轴校正）；GUI 实机点击未验收；exe 被运行中的 app 占用，需关掉后重新构建。

- [x] **S8 面部权重规则越界修复（2026-12-19 落地）**
  - 症状：role-1 上 jaw 权重覆盖整片躯干（视口热图里下半身全蓝），`--check` 报 jaw 主导 7499/26575 个顶点、5467 个在下巴以下。
  - 根因：不是求解器，是 `loader/weights.rs::apply_face_weight_rules` 的作用域。它遍历 `body_ranges.first()` 的全部顶点并强制写 jaw/head 权重，而头身合并的模型（role-1 的 `HG_Body` 单一 primitive）里"第一个 body range"就是整具身体；`shell_height` 同样按全身算，退化路径的过渡带被放大到半个身子，身体顶点直接饱和成 jaw。
  - 触发时机：S7 给部件分类加英文先验后 `HG_TeethLower` 被认成下牙，`lower_teeth_geometry` 第一次返回非空，这条规则才开始在导出模型上跑——是 S7 引入的回归。
  - 修法：新增 `head_region_floor`，独立头壳存在时返回 `None`（行为不变）；头身合并时用 body 标注的 `neck` 点圈出头部，规则只在颈线以上生效，头高也按头部算。
  - 回归：`loader::jaw_tests::merged_head_body_keeps_jaw_off_the_torso`（真实资产 role-1，断言颈部以下没有 jaw 主导的顶点）；`cargo test -p model-core` 67 passed / 0 failed。
  - 遗留（用户选择本轮只修越界）：`hand_l/hand_r/toe_l/toe_r` 仍 influences no vertex；求解器仍是欧氏距离反幂衰减，遮挡处会串权重。

- [x] **S7 导出模型适配与无头全链实测（2026-12-19 落地）**
  - 目标：任意姿势、任意结构的导出模型都能跑通「身体识别 → 面部识别 → 面部骨网 → 形态键」，不依赖 SHA 资产集的中文命名与独立头壳。
  - 试的角色：`role-1_export.glb`（4 个网格 `HG_Body`/`HG_Eyes`/`HG_TeethLower`/`HG_TeethUpper`，无蒙皮，头身并成一张网格）。查出三处结构差异：
    1. **部件命名是英文**：面部关键词只认中文 → 五官部件一个都选不中。改 `face/shot.rs` 的关键词表（中英文通吃、大小写不敏感）与 `model-core/src/face/parts.rs::name_prior` 的英文先验（`HG_TeethUpper` → 上牙、`HG_Eyes` → 眼球）。
    2. **头身合并成一张网格**：按头壳部件包围盒取景会把整具身体框进画面，脸只剩几十像素，MediaPipe 直接报「no face」。新增 `face/annotate.rs::head_framing`：优先用 body 标注的 head/neck 定位（检测值，最准），其次用面部部件包围盒 + 身体网格顶部（几何自适配，不写死人体比例），都没有才退回按包围盒取景。
    3. **两只眼装在同一个部件里**：包围盒横跨双眼、中心在中轴上，分不出左右。`loader.rs::relocate_eye_pivots` 改为这种情况用 body 标注的 eye_l/eye_r 分侧；`face/parts.rs::assign_bones` 对这类部件不做刚性挂接（否则转一只眼会带着另一只转）。
  - 另一处阻塞：模型没有舌头 → 参考骨网里的 `DEF-tongue.*` 摆不出来 → 重锚定整表失败（`重锚定上下文缺少变形骨`）。改 `model-core/src/face/pose_bake.rs::reanchor_table`：模型没有的部件不参与重锚定，缺骨从表里去掉，缺该部件的表情整条去掉。
  - 顺带修掉一个真实缺陷：`loader.rs::merge_body_detection` 之前不记来源，jaw/eye 回填会盖掉人工点；现在 `DetectedBodyPoint` 带 `source`，合并时写回 `source=mediapipe_face`。
  - 无头实测（在 `%TEMP%` 的副本上跑，不污染 `assets/characters/`）：`--auto-detect` → 33 landmark、更新 23 点、**保留人工点 2 个**（D3 成立）、待确认无；`--auto-detect-face` → 72 地标写入、jaw/eye_l/eye_r 回填（`source=mediapipe_face`，左右对称 +X/−X 正确）、面部骨网 + 52 形态键烘焙完成（6 个眼形未校准，如实报告）。
  - 完成条件：`cargo check` 通过；上面两条命令在导出模型上退出码 0 且产物齐全（`_faceit_landmarks/_rig/_weights/_pose_reanchored/_morphs`）。
  - 从零导入（模型旁没有任何 sidecar）也要能识别：这时身体标注还是几何比例估出来的，`head`/`neck` 的位置不可信——拿它取景会把镜头带偏、MediaPipe 直接报「no face」。因此头部取景分三档：**实测点**（检测或人工拖的 head/neck）→ **面部部件包围盒 + 身体网格顶部**（几何自适配）→ **身体顶部兜底**（模型连独立面部部件都没有时，只用于取景，不产生任何骨架坐标）。新增 `model-core/src/loader.rs::body_landmark_sources` 读 sidecar 的来源标记，`face/annotate.rs::head_framing` 据此只采信实测点。
  - 从零实测（`%TEMP%\` 全新副本，只放 glb）：`--auto-detect-face` 退出码 0，72 地标 + 面部骨网 + 52 形态键齐全；身体标注写出 26 点（23 `geometry_t_pose` + 3 `mediapipe_face`），jaw/eye_l/eye_r 左右对称正确。
  - 回归：`cargo test -p model-core` 66 passed / 0 failed（含新增的 `face::rig_fit::tests::missing_teeth_and_tongue_mark_bones_removed` 与既有面部、下颌、权重单测）；`ai-index check` 退出码 0。
