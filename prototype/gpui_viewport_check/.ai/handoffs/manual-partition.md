# manual-partition · 2026-12-21 17:46 · main · 未提交

最新进度以 STATUS.md 及 TODO-实施计划.md 首段为准。已实现首版，原始读取看 loader.rs 的 read_scene，分区与原子快照看 loader/partition.rs，UI 和独立 WGPU 离屏渲染看 src/ui/partition.rs、partition_gpu.rs。入口为 prepare_partition 与 load_confirmed。当前圆环已按用户第 8 批要求改为「围栏」：只允许 S+左键拖动创建单个圆环（开启镜像时右侧同步镜像），点击选中后 X 删除、G 移动、R 倾斜，移除连通块/Tool::Island、横纵径等参数面板与「应用分割」；围栏只限制笔刷范围，不直接改标签。笔刷为独立开关，开启后左键直接按当前区域涂抹，与围栏可同时存在；无围栏自由覆盖，有围栏按平面裁剪，允许选中区域一侧自由覆盖；权限在 `crates/model-core/src/loader/fence.rs`。性能优化新增 `src/ui/partition_paint.rs`：空间索引、投影/深度/围栏缓存、局部三角形预览、GPU 缓冲区复用、增量计数；brush_trace 调试版单组 4 次采样+绘制由 113.22ms 降至 1.41ms，标签摘要一致；收笔做完整渲染校正。221 项常规测试通过。

大腿涂抹问题已解决。单环可见，镜像双选按顶点侧别写入，腰环单一斜面。brush_mask 用目标区域所在多数侧，平票以起笔侧为准。笔刷开启时环线上可落笔。thigh_fence 与 brush_trace 实模测试通过。

圆环调整见 `src/ui/partition_ring.rs` 和 `crates/model-core/src/loader/ring_fit.rs`。G 后直接 R，左键确认才拟合。保持当前法向，断环保留预览。视图点区域联动两侧列表。圆环选中已有青色光晕+亮内核。历史未解：A-pose 实模与跨网格截面、合并网格服饰排除、异常拓扑和原始蒙皮验收。

## 以下为 17:17 实施前调研，旧进度已失效

目标与验收条件：
实施用户确认的「人体分区确认工作区」：首次打开模型先出原始网格、不跑自动识别；人工选身体对象（可多对象）、隐藏服饰；圆环分割器（椭圆、任意斜切、局部拓扑扩展）+ 左右自适应镜像 + 区域修正笔刷；草稿与确认结果按模型独立持久化；确认后才进入标注/骨架/蒙皮。验收：独立工程实测两模型，已有模型数据不被覆盖。

用户约束：
- 先核对再改，保留现有未提交改动，不 reset/清理未追踪文件；不扫描 target/node_modules/.git 等目录。
- UI 固定 gpui-kit 1.0 暗色语义 token；脚本只放 tools/ 或 project/tools/；测试用隔离 workdir（MODEL_BONES_STUDIO_WORKDIR）。
- 已写进规范 V1.2 的长期规则：身体对象由用户最终确认；分区可脱离骨架蒙皮独立完成；分割操作不破坏原始网格拓扑；人工分区优先于自动识别，骨架/蒙皮重算不得覆盖；身体区域明确边界、蒙皮权重允许跨边界平滑过渡；镜像以模型自身对称平面为基准；分区参数按模型独立保存；改动分区后只校验受影响下游，不清空全部人工成果；UI/渲染/算法/存储解耦。
- 身体名称硬编码（"3d人物头部模型""human""身体"等）兼容性差，是本次动机。用户风格：先整理需求确认，再开干；中文回复。

已证实事实与证据（路径和符号）：
- 加载链：`crates/model-core/src/loader.rs` `load_glb_with_solver` / `load_glb_with_images` / `read_character`：主体选择 `select_body`（名称+包围盒高度 70%/85%）、`BodyRegionMap::detect(path,&body_mesh,&skeleton,signature)` 在骨架与绑定之间；`display_regions` 供检查器。
- 两阶段分区已有实现：`crates/model-core/src/loader/regions/coarse.rs`（`CoarseRegions`，骨架前、主体网格提取后）；`regions.rs` 精分区复用粗证据；`regions/wrist.rs`。
- 绑定入口：`BindingInputs{regions}` → `binding::bind(strategy,&gltf,&mut vertices,&indices)`；`binding_cache.rs` 指纹含 regions 哈希；`regions.rs` `constrain(&mut weights)`。
- 加载/换模型入口：`src/app/model_open.rs` `open_model_path`→`RenderCommand::LoadModel`→`poll_model_open`→`adopt_model`；`src/app/regions.rs` `RegionView::default()` 在 `adopt_model` 重置。
- 离屏渲染：`src/pose_detect/shot.rs` `render_body_frame_with(&mut renderer,&loaded,options)`、`src/face/shot.rs` `render_face_frame_with`；`backend/skin_view.rs` `set_region_masks(hidden,flash)`、`heat_words`、`region_bits`。
- 渲染服务：`crates/viewport-render/src/service.rs` `RenderCommand::{LoadModel,Regions{hidden,flash},...}`、`SharedRig::available_regions`。
- UI shell：`src/ui/shell.rs` `project_alert` → `window.open_alert_dialog`；`src/ui/panels.rs` 工具栏 `fixed_toggle` 旁新增分区按钮；`src/ui/inspector.rs` 三 Tab（Object/Bone/Region），`src/ui/inspector/regions.rs`。
- 工具链：`cargo +1.100.0`（默认 stable 缺 trim_prefix_suffix，rustfmt 用 `+stable`）；构建 `prototype/gpui_viewport_check/target/debug/gpui_viewport_check.exe`；`tools/bin/ai-index.exe --project gpui_viewport_check update|check`；codegraph MCP/CLI。
- 两个实测模型：`assets/characters/nren-12_preview.glb`、`role-1_export.glb`；工程数据 `workspace/models/<name>/`（annotations/ rig/ skin/ morphs/ cache/ backups/ exports/）；测试隔离目录 `workspace/tests/*`。`role-1_export` 对象名 HG_Body/HG_Eyes/HG_TeethLower/HG_TeethUpper（身体与衣服是否合并未证实）。
- 现状：分区面板代码尚未开始；仅完成需求确认 + 两份规范 V1.2（`规范/人体模型标注与绑定流程规范-V1.0.md`、`规范/身体分区与蒙皮权重规范-V1.0.md`、`规范/README.md`）及工作日志。

本任务改动 / 需要保留的其他修改：
- 本任务尚未改源码（停在调研：已读 `src/app/model_open.rs`、`src/app.rs` `open_model_picker`/`poll_model_open`、`crates/model-core/src/loader.rs`、`face/parts/bindings.rs`、`src/ui/shell.rs`）。
- 必须保留：工作区全部现有未提交改动（方案 C、区域检查器、分区着色、权重笔刷、project.rs 存储层等），以及 `workspace/models` 原始数据与三份 artifacts 报告。

已试方案与结果：
- 无（代码未动）。关键设计决定（待落地）：拆「原始网格加载」与「完整绑定加载」两阶段，首次打开/换模型拦在完整绑定之前，原始网格读取绕过旧主体名称与高度阈值；人工分区结果存独立 `segmentation/` 目录（body-selection、region-rings、labels、draft、manifest），与 `annotations/body-regions.json`（BodyPix 投票）分开；全屏模态工作区复用现有 WGPU 子窗口而非 GPUI 弹窗（WS_CHILD 会盖住弹窗）。

仍需验证的假设：
- 能否把 `load_glb_*` 拆出「解析 GLB→场景/对象列表→原始网格」不触发 `select_body`/骨架/绑定。
- 视口加载命令能否在无 skeleton 时显示原始部件并支持对象显隐/拾取。
- `role-1_export` 身体与衣服是否同一网格对象（影响是否需顶点笔刷排除）。

测试命令、结果、未测项：
- 本任务无新增测试。最近一轮已过：workspace lib/bin 单测 216 项、双模型 GPU 拾取 1、腕部专项 1、`ai-index check`（仅剩陈旧项 `hand: stale entry crates/model-core/src/loader/hand_fit.rs center_joints`）。隔离 `--check` 仍报镜像对称与颈部转动（历史未解决，未改阈值）。三份 artifacts 报告哈希未变。

下一步（最小操作）：
1. `loader.rs` 抽出原始网格读取（对象名、部件、顶点/三角形、材质，无骨架无绑定），并在 `src/app/model_open.rs` 首次打开/换模型时拦截进入分区工作区（判断 `segmentation/manifest.json` 是否已确认）。
2. `src/app/native_viewport.rs` + 渲染线程支持「原始模式」加载与部件显隐/拾取。
3. 新增分区面板 UI（左对象+身体勾选、中视口、右视角/镜像/圆环/区域、底确认），按 gpui-kit 语义 token。
4. 领域模块 `crates/model-core/src/partition/`（圆环→平面求交→拓扑连通扩展→标签；椭圆、任意斜切、局部半径限制、自适应镜像；区域笔刷）；存 `segmentation/`；确认后现有完整加载读取人工标签并冻结优先于自动识别。
5. 隔离工程 `workspace/tests/partition/` 实测两模型，复跑回归与 `ai-index update/check`，同步 STATUS/TODO/规范。
