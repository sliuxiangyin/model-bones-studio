# weight-brush · 2026-12-21 · main（ahead 4，工作区含他任务改动）

目标与验收条件：编辑模式新增「权重涂抹」工具。工具按钮位于右侧坐标轴（view gizmo）下方，与姿态/标注同一个槽位；点击弹出工具面板，含涂抹、擦除、力度、衰减、笔刷大小、清除权重；全局 Ctrl+Z 撤销 / Ctrl+Shift+Z 重做；样式遵循《规范/UI-样式规范-gpui-kit-1.0.md》（v1.1 口径：语义色 + palette、4px 间距阶梯、13/12/11/10 字号层级，不写死 `rgb()`）。

用户约束：
- 必须先选中骨骼才能涂抹；未选中要给原因提示，不静默无反应。
- 清除范围 = 当前骨骼对**全部顶点**的权重；只受该骨控制的区域**保留权重并提示**（不清零，避免总权重为 0）。
- 每个顶点的各骨骼权重之和恒为 1（自动归一化）。
- 需要笔刷大小与权重热力图。
- 撤销复用全局 Ctrl+Z / Ctrl+Shift+Z。

已证实事实与证据（路径和符号）：
- 纯算法在 model-core：`crates/model-core/src/rig/skinning/brush.rs`（`Brush`/`BrushMode`/`BrushOutcome`/`WeightChange`/`project`/`apply_stroke`/`stroke_on_surface`/`clear_bone`/`restore`）。单测 13 项全通过。
- 槽位类型别名 `Slots = ([u32;4],[f32;4])` 加在 `crates/model-core/src/rig/skinning.rs` 顶部（`pub mod brush;` 同处）；渲染层同名导出见 `service/inspection.rs`（原 `type Slots` 已改 `pub type`）。
- 渲染侧：`crates/viewport-render/src/backend/weight_brush.rs`（`apply_weight_brush` / `clear_bone_weights` / `restore_weight_changes` / `upload_brush_slots` / `brush_ring_instances` / `sync_brush_ring`）。只重写 `Vertex` 的 `[52,84)` 共 32 字节（joints+weights，stride 88，已断言）。
- 跨线程通道：`crates/viewport-render/src/service/brush.rs`（`WeightBrush`/`BrushRequest(Kind)`/`BrushAnswer{kind,outcome,changes}`/`BrushCursor`）。权威槽位只由渲染线程持有，UI 拿回传增量记账。
- 渲染循环接入：`crates/viewport-render/src/service.rs`，命令处理之后 drain 请求、`brush_changed` 并入 dirty、`LoadModel`/`ReloadBody` 分支调 `weight_brush.reset()`；Stroke/Clear 有改动时 `publish_rig` 刷新骨骼统计。
- 圆圈绘制接入：`crates/viewport-render/src/backend/draw.rs`（非雕刻分支、标注之后画 `gizmo_buffer`）。
- UI 面板与按钮：`src/ui/weight_window.rs`（`drawer_rect`/`rail_cutout`/`rail_button`/`drawer`/`sync_weight_sliders`）；注册见 `src/ui/mod.rs`、`src/ui/panels.rs`（viewport_panel 内 children）、`src/ui/gizmo.rs`（`viewport_overlay_cutouts`）。
- 应用状态与指针：`src/app/weight_brush.rs`（`WeightBrushState`/`WeightDrag`/`toggle_weight_brush`/`weight_brush_pointer_{down,move,up}`/`weight_brush_cancel`/`poll_weight_brush`/`commit_weight_drag`/`step_weight_history`）；分发在 `src/app/controls.rs`；撤销路由在 `src/app/history.rs:209` `history_key`（面板打开时优先走 `weight_brush_history_active`）；历史结构 `WeightHistory`（undo/redo 双栈，上限 100 步）。
- 生命周期清理：`src/app/modes.rs`（离开编辑模式收起面板）、`src/app/model_open.rs`（换模型 `history = Default::default()` + `weight_brush.end_and_clear()`）。

本任务改动 / 需要保留的其他修改：
- 本任务新增文件：上述 `rig/skinning/brush.rs`、`backend/weight_brush.rs`、`service/brush.rs`、`src/app/weight_brush.rs`、`src/ui/weight_window.rs`。
- 本任务修改：`rig/skinning.rs`、`backend.rs`（`brush_cursor` 字段、`mod weight_brush`）、`backend/init.rs`（`brush_cursor: None`）、`backend/draw.rs`、`service.rs`、`service/inspection.rs`、`lib.rs`、`src/app.rs`、`src/app/controls.rs`、`src/app/history.rs`、`src/app/modes.rs`、`src/app/model_open.rs`、`src/ui/{mod,panels,gizmo}.rs`。
- 工作区还有**不属于本任务**的未提交改动（loader/binding_cache/weights/finger/auto_detect/cli/inspector/.ai 地图/STATUS.md 等），不要回滚或格式化。

已试方案与结果：
- 投影/命中放在 model-core 做纯数学（而非在 UI 与 GPU 各写一遍），单测可直接覆盖；发现并修掉两个真实缺陷：相机背面顶点投影翻转（`clip.w <= 0` 置 INF 跳过）、圆圈多加 0.5 像素偏移（改回控制器叠加层的 `px_to_ndc` 约定）。
- 撤销用「按顶点增量」而非整份快照：全模型约 2.6 万顶点 × 32B，100 步快照会撑爆内存。
- 抬起时若渲染线程仍有回传在途，`committing + inflight` 挂起结算，避免最后几个事件漏出撤销历史。

仍需验证的假设：
- `Vertex` 字节布局 52/32/88 依赖 `repr(C)` 与现有字段顺序；若 `loader::Vertex` 增删字段必须同步 `SLOTS_OFFSET`（已有断言测试兜底）。
- 深度容差 `radius * 0.06` 只是经验值，需在真实角色上目检「笔刷是否刷穿前后层 / 是否刷不到薄结构」。
- 圆圈用屏幕像素半径（看到的半径=刷到的半径），未做「按模型表面距离」口径，需确认是否符合预期。

已知缺口（重要）：
- **涂抹结果尚未落盘**：`model_core::export::export_glb` 从磁盘 GLB 重读，不含渲染线程内存里的槽位；`ReloadBody` 重算绑定也会丢弃涂抹。需要「导出/保存时把 `body_slots` 写回 GLB」的通路，或显式编辑层 sidecar（`TODO-实施计划.md` 2026-12-20 段落要求编辑层独立于原始分区票据）。
- 骨骼统计 `publish_rig` 在涂抹后刷新，但 UI 端「蒙皮检查」面板文案未针对涂抹后的重新校验。
- `weight_window.rs` 有 1 处 unused 参数告警；`history.rs` 的 `WeightHistory::clear` / `EditHistory::clear_weights` 目前未被调用（落盘或重算接入时再用）。

测试命令、结果、未测项：
- `cargo test --locked -p model-core --lib rig::skinning::brush` → 13 passed。
- `cargo test --locked -p viewport-render --lib` → 26 passed / 11 ignored。
- `cargo check --locked`（整个 workspace）→ 通过，仅少量 unused 告警。
- 未测：`cargo test --locked` 全量、`cargo run --locked -- --check`（规范要求 33/33 + 三份 artifacts SHA256 不变）、GUI 实机目检（按钮位置/面板样式/涂抹与清除手感/撤销重做/高 DPI）、`tools\bin\ai-index.exe update` 与 `check`（源码已改动，尚未跑）。

下一步（最小操作）：
1. 在 `prototype/gpui_viewport_check` 跑 `cargo test --locked --workspace -- weight brush skinning::brush modes:: history::` 与 `cargo run --locked -- --check`，确认 33/33 与 artifacts 不变。
2. 跑 `..\..\tools\bin\ai-index.exe update` + `check`，把新文件补进 `.ai/modules/skinning.md`、`ui.md`、`app.md` 三张地图，并在根 `STATUS.md`「人体分区与上肢隔离 / 复杂服装模拟 / 高级权重编辑」处更新状态（当前只写"权重笔刷尚未形成完整视口流程"）。
3. 启动视口实机验收：确认按钮在坐标轴下方、面板样式合规范、未选骨有提示、涂抹/擦除/力度/衰减/笔刷大小生效、清除含保留提示、Ctrl+Z/Ctrl+Shift+Z 各回一步、切模式自动收起。
4. 再决定落盘方案（导出回写 `body_slots` 或独立编辑层 sidecar），这是本功能可用的前提。

## 后续改动 · 2026-12-21 · 笔刷圆圈改成正圆

用户反馈：涂抹时视口里的圆圈是椭圆，要改成圆。

根因（已核实）：视口内容渲染在 1280×1280 的正方形参考帧里，再整幅拉伸到面板矩形，所以参考帧里的任何圆在面板上都会横向拉成椭圆。笔刷圆圈原本直接用参考帧像素画圆（`backend/weight_brush.rs`），命中判定也用参考帧里的各向同性距离，于是圆圈和实际刷到的范围都是椭圆。姿态控制器早就处理过这件事（`backend/controllers.rs::push_ellipse` 用 `rx / aspect` 压扁横向），笔刷漏了这一步。

本轮改动：
- `crates/model-core/src/rig/skinning/brush.rs`：`Brush` 增加 `aspect`（面板宽高比），命中距离改为 `sqrt((aspect*dx)^2 + dy^2)`，命中范围在参考帧里是半轴 `(radius/aspect, radius)` 的椭圆、落到面板上仍是圆；`apply_stroke` 与 `stroke_on_surface` 的锚点判定共用 `Brush::distance`。
- `crates/viewport-render/src/backend/weight_brush.rs`：新增 `ring_ndc_radius`，圆圈横向 NDC 半径除以 `self.aspect`（即面板宽高比），与命中判定同一口径。
- `src/app/weight_brush.rs`：新增 `frame_radius_from_screen` 与 `StudioPrototype::brush_radius_frame`，界面滑杆的屏幕像素按 `WIDTH / 面板高` 换算成参考帧纵向半径（落笔与光标两处都用），面板高度变化时屏幕尺寸不变。

验证：`cargo check --locked --workspace` 通过；`cargo test --locked -p model-core --lib rig::skinning::brush` 14 passed、`-p viewport-render --lib` 26 passed、`--bin gpui_viewport_check` 49 passed（均 0 failed）；新增单测 `aspect_keeps_the_hit_region_a_screen_circle`（model-core）与 `ring_is_a_circle_on_screen_after_the_panel_stretch`（viewport-render）钉住"屏幕上是圆"。`rustfmt --edition 2024 --check`（项目工具链 1.100.0 未装 rustfmt，用 stable 跑）：本次新增行无差异，`brush.rs` 剩余差异来自本任务上一轮未格式化的代码，未顺手改。未做：GUI 实机目检（圆圈是否正圆、笔刷大小手感）。

## 后续改动 · 2026-12-21 · 滑杆初值与笔刷参数对齐

用户反馈：力度/衰减/笔刷大小三个滑杆的初始刻度位置与实际参数对不上。

根因（已核实）：`SliderState::new()` 的值是 `SliderValue::Single(0.0)`（gpui-base-1.0.0 `src/slider.rs`），`min()/max()` 只把滑块停在区间端点、不改值，所以新建滑杆停在各自下限（力度 0.05 / 衰减 0.00 / 大小 10.00）；而面板读数与实际笔刷用的是 `WeightBrushState` 的 0.50 / 0.50 / 60.00，三者必然对不上，必须拖一下滑杆才会写入真实参数。

本轮改动：`src/ui/weight_window.rs::sync_weight_sliders` 改为每次打开面板都按当前笔刷参数重建三个滑杆，并用 `default_value()` 把初值设成参数值（不直接改 `SliderState` 私有字段，避免依赖 gpui 内部 API）；`SLIDER_COUNT` 改用 `debug_assert_eq!` 约束参数表长度。

验证：`cargo check --locked --workspace` 通过；`cargo test --locked --bin gpui_viewport_check` 49 passed / 0 failed；`rustfmt --edition 2024 --check` 本次新增行无差异。未做：GUI 实机目检（滑杆刻度与读数是否一致）。同类问题在形态键滑杆（`src/app.rs::sync_morph_sliders`，新建滑杆值同样是 0，而形态键权重来自 sidecar）可能也存在，本次未改。

## 后续改动 · 2026-12-21 · 权重涂抹面板底栏改版

用户要求：去掉「保存并导出」；「保存权重」改名「保存」并挪到面板底部固定操作栏，左侧按钮改「关闭」（关闭面板、保留已涂抹权重），参照标注操作面板（`annotation_window::drawer_footer`）。

本轮改动：
- `src/ui/weight_window.rs`：删 `save_row`；新增 `footer`（保存状态行 + 固定底栏）与 `footer_buttons`（左「关闭」/ 右「保存」）；保存按钮调用 `save_painted_weights()`，不再带参数。
- `src/app/weight_save.rs`：删 `Target.export` 与后台 `painted::export_copy` 分支，保存只写模型旁的 `.weights.json`。
- `src/app/history.rs`：Ctrl + S 入口同步为 `save_painted_weights()`。
- 同步：`.ai/modules/ui.md`、`.ai/modules/app.md`、根 `STATUS.md`。

保留与边界：model-core 的 `painted::export_copy` 仍在（`crates/model-core/tests/painted_weights.rs` 依赖），只是视口不再调用；旧「保存并导出」本就不含涂抹回写（`export_glb` 从磁盘重读），删除不丢能力。头部「×」保留，与标注面板同样保留「×」+ 底栏操作两个入口。

验证：`cargo check --locked --workspace` 通过（仅存量告警）；`cargo test --locked --bin gpui_viewport_check` 49 passed / 0 failed，其中权重相关 7 项全通过；`rustfmt --edition 2024 --check`（用 stable 工具链，项目工具链 1.100.0 未装 rustfmt）显示本轮改动的 `weight_window.rs`、`weight_save.rs` 无差异，`history.rs` 剩余差异来自本任务上一轮未格式化的代码，未顺手改。未做：GUI 实机目检（底栏固定、关闭按钮、保存落盘提示）。
