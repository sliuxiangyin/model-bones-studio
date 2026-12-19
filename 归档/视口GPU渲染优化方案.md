# 视口 GPU 渲染优化方案（草案）

> **已归档（2026-12-19）：** P0–P3 已实施，GUI 实机手感与帧时间仍待人工验收。本文档只作追溯，当前状态以 [STATUS.md](../STATUS.md) 为准；归档说明见 [归档说明](README.md)。

- 日期：2026-12-16
- 状态：**P0 + P1 + P2 + P3 已实施**（2026-12-16）；GUI 实机手感/帧时间仍待人工确认
- 适用范围：`prototype/gpui_viewport_check`（workspace 成员 `crates/viewport-render`、`crates/model-core`）

## 0. 结论先行

当前视口**绘制本身已经全 GPU**：mesh、骨架/地标 overlay、组件描边、FXAA 都是 wgpu pipeline，结果直接写 swapchain（stage-C 原生子窗口），不再做每帧颜色回读。剩下的问题都不是“绘制没用 GPU”，而是三类 CPU 侧开销：

1. 组件拾取的 `part_id` 掩码按需做 GPU→CPU 全图回读（**1280×1280×4B ≈ 6.5 MB/次**），并伴随 `device.poll(wait_indefinitely)` 停等。
2. 每帧重算 30 个关节矩阵和不超过 192 个 overlay 实例并上传，即使姿态/相机没变化。
3. 抗锯齿只有 FXAA，没有 MSAA；UI 面板仍由 GPUI 单独绘制（不建议改）。

按收益/风险排序并已全部落地：**P0 拾取回读 GPU 化 → P1 姿态/覆盖层缓存 → P2 overlay 投影 GPU 化 → P3 真 4x MSAA**。P2/P3 属于锦上添花，不是第一版交付阻塞项；实现时以"不改变 headless 三份 artifacts、不改变部件拾取/描边/遮挡语义"为硬约束。

## 1. 现状与证据

### 1.1 运行态

用户截图底部状态栏：

```
GPU render → swapchain: 0.43 ms | WGPU adapter: NVIDIA GeForce RTX 3050 Laptop GPU (Vulkan) (surface)
```

`(surface)` 表示 `NativeViewport` 的 swapchain 路径生效；`shell.rs` 在该状态下不再绘制 GPUI 的 readback 图片。

### 1.2 每帧链路与 CPU/GPU 归属

| 环节 | 代码位置 | 归属 | 频率 | 数据量 |
| --- | --- | --- | --- | --- |
| 相机矩阵上传 | `backend/draw.rs:124-126` | CPU 计算 + GPU 上传 | 每帧 | 64 B |
| 关节矩阵 `compute_joint_matrices` | `backend/draw.rs:128-133` | **CPU 计算** + GPU 上传 | 每帧 | 30 × Mat4 ≈ 1.9 KB |
| overlay 实例投影 `overlay_instances` | 原 `backend/draw.rs:54-99, 139-142` → 现 `overlay_compute.wgsl` | CPU 投影已移除，改 compute | 状态变化时 | 源表构造时上传一次；输出由 GPU 写入 |
| mesh pass：4x 颜色+深度解析 → `scene`；单采样 `part_texture`+`depth` | `backend/draw.rs` interactive | GPU | 每帧 | — |
| overlay 投影 compute → overlay pass / 描边 / FXAA → swapchain | `overlay_compute.wgsl` + `backend/draw.rs` | GPU | 每帧 | — |
| 颜色 readback | `backend/draw.rs:249-259, 271-298` | GPU→CPU | **仅 legacy/headless**（surface 模式关闭） | 6.5 MB（旧路径） |
| part_id 掩码 readback | `backend/draw.rs:260-266, 279-307` | **GPU→CPU** | **按需 hover/click** | **6.5 MB/次** |
| UI 面板 | `src/ui/*` | GPUI 自绘 | 每帧 | — |

`src/app/controls.rs:96` 中鼠标移动超过 2px 就置位 `mask_request`，因此鼠标快速移动时会连续触发全图 readback。

### 1.3 关键约束

- `GpuRenderer` 已持有 `part_texture`（`R32Uint`，`COPY_SRC | TEXTURE_BINDING`），且 `post.wgsl:77-82` 已经在用 `textureLoad(part_mask, pixel, 0)` 读它——GPU 侧采样无需新增纹理能力。
- `InteractiveFrame.part_ids: Option<Vec<u32>>` 是当前 UI 拾取的数据契约（`backend.rs:36-40`、`app.rs:182-195`）。
- 骨名冻结契约（`BoneName`，30 根）与三份 artifacts 是回归基线，任何方案都不得改名或改基线内容。
- 历史记录里所有纹理 `sample_count: 1`、"已开 MSAA"是错误说法；P3 后仅 interactive 的颜色/深度附件为 4x，`scene`（解析目标）、`output` 与 `part_texture` 仍为单采样，headless `render_raw` 完全没动。

## 2. P0：组件拾取零回读（推荐先做）✅ 已实施

### 2.1 目标

`part_id` 掩码永远不离开 GPU；一次 hover/click 只回读 4～16 字节，并取消 `wait_indefinitely` 级别的大 buffer 映射停等。

### 2.2 实施结果（2026-12-16）

实现与本节设计一致，并有两处收紧：

- 新增 `crates/viewport-render/src/pick.wgsl`（compute，`workgroup_size(4)`），按 `pick.wgsl` 里的 `PickParams.points[4]` 采样 `part_texture`，写 16 字节 storage buffer。
- 掩码全图回读**彻底移除**（`part_readback` buffer 与 `copy_texture_to_buffer` 都删掉了），surface 与 legacy 两条路径统一走点拾取。原方案里"legacy 保留全掩码"的保守做法没有采用：全图掩码的消费者只有 `src/app.rs` 的 hover/click，`--check` 与 `--face-shot` 走 `render_raw`，从不读掩码，因此直接统一更干净。
- `render_interactive` 的 `want_mask: bool` 换成 `pick: Option<&[(u32, u32)]>`；`InteractiveFrame.part_ids: Option<Vec<u32>>` 换成 `pick_ids: Option<Vec<u32>>`（按请求顺序，长度 ≤ 4）。
- 跨线程请求从 `Arc<AtomicBool>` 换成 `Arc<Mutex<PickRequest>>`：`ask((x,y)) -> u64` 返回序号，`take()` 取走待答像素。`PickAnswer { sequence, part_ids }` 带回序号，UI 侧 `resolve_pick` 用序号丢弃过期答案，避免"拾取的是上一帧画面"。
- pick pass 紧跟 mesh pass 放进**同一个 encoder**，所以答案必然属于请求时那帧的相机/姿态（方案 §8 的错位风险自然消除）。
- 交互侧：拖拽期间不再发拾取请求；hover 与点击都只请求光标那 1 个像素。

回读量：6.5 MB/次 → 16 B/次。

### 2.3 过渡方案（未采用）

原定 64×64 tile 过渡（16 KB）只在 compute 绑定受阻时才需要；实际 `Limits::downlevel_defaults()` 下 storage buffer 绑定一次通过，compute 路径直接可用。

### 2.4 验收

- **GPU 回归测试 `backend::tests::point_pick_matches_full_mask_readback`**（`#[ignore]`，需要真实 adapter）：渲染一帧后，把 compute 点拾取的 4 个点（画面中心、背景角、两条边）逐一与"旧式全掩码回读"的同像素值比对，断言完全一致。
- surface 模式不再出现全尺寸 `part_readback` 的 `copy_texture_to_buffer`；回读字节数 6.5 MB → 16 B。
- `cargo check --locked` 零 warning、`cargo test --locked` 2/2 通过、`cargo run -- --check` 全 pass（probe 20/20）。
- **未做**：GUI 实机 hover/点击手感与帧时间截图确认（需人工在窗口里操作）。

## 3. P1：姿态与 overlay 实例缓存（低风险）✅ 已实施

### 3.1 目标

模型/相机静止时不再重复做 CPU 矩阵与投影计算、也不再重复上传两个 buffer。

### 3.2 实施结果（2026-12-16）

缓存放在 `GpuRenderer` 内部（比方案里"在 service.rs 派生标志再传进去"更省一次跨线程状态同步）：

- `cached_pose` / `cached_camera` / `cached_selected_bone` / `cached_selected_part` / `cached_joints` / `overlay_instance_count`。
- 相机 uniform 仅在 `camera_changed` 时上传；关节矩阵仅在 `pose_changed` 时计算并上传；outline uniform 仅在 `selected_part` 变化时上传；overlay 实例仅在 `pose/camera/selection` 任一变化时重算并上传，绘制用缓存的 `overlay_instance_count`。
- `set_visible_parts` 只重建 index buffer，不触发任何缓存失效。
- `render_raw`（headless 快照）会清空这些缓存，因为它会用另一套 framing 覆盖相机/关节 buffer。

### 3.3 验收

- **GPU 回归测试 `backend::tests::cached_frame_matches_fresh_frame_and_tracks_changes`**（`#[ignore]`）：同一状态下连渲两帧断言逐像素相同；选中 chest、改变 chest 姿态、改变相机三种情况都断言画面确实变化。
- **未做**：GUI 实机静止画面截图与帧时间对比。

## 4. P2：overlay 投影完全 GPU 化 ✅ 已实施

### 4.1 实施结果（2026-12-16）

- 新增 `crates/viewport-render/src/overlay_compute.wgsl`（compute，`workgroup_size(64)`）。每根骨预烘两条源记录（线段 + 头部圆点），每个地标一条；源表记录 SHA 空间端点、正常/选中/遮挡颜色、半径与锚点关节索引，**构造时上传一次**，不再每帧重算或上传。
- 每帧仅在姿态/相机/选中态变化时 dispatch：从既有 `joints_buffer` / `camera_buffer` 读关节与相机，直接把最终 NDC 坐标、深度与颜色写入 `overlay_buffer`（`STORAGE | VERTEX`，不再 `COPY_DST`）；overlay pass 固定绘制烘焙好的实例数。被相机剔除的端点在 GPU 上折叠成退化四边形，保持旧 CPU 的过滤语义。
- 未采用 `draw_indirect`：源记录数固定，退化四边形代价可以忽略，省掉一个 indirect buffer 与一附加密同步。
- 颜色规则仍由 `overlay.rs` 的 `bone_overlay_colors` / `landmark_overlay_color` / `occluded_color` 提供，只在初始化时烘进源表；`BoneName` 契约未触碰。
- WGSL 注意：新规范里 `meta` 是保留字，shader 字段命名为 `source_meta` / `overlay_meta`（Rust 侧布局不变）。

### 4.2 验收

- **GPU 回归测试 `backend::tests::gpu_overlay_projection_matches_cpu_and_msaa_is_active`**（`#[ignore]`，真实 adapter）：回读 GPU 写入的实例，chest 段的两个端点与 NDC 深度逐一和旧 CPU `project_to_ndc` 结果比对（1e-4）；并断言选中态能改色。
- 原有 `cached_frame_matches_fresh_frame_and_tracks_changes` 仍通过，说明缓存与"画面确实随姿态/相机/选中变化"没有被 GPU 化破坏。
- **未做**：GUI 实机 hover/点击手感与帧时间对比；release 模式的收益实测（预期很小）。

## 5. P3：真 4x MSAA ✅ 已实施

### 5.1 路径选择

采用原方案的"**拆分 pass**"，但只拆颜色与部件图，不做深度 resolve：

1. interactive 网格颜色渲染进 `scene_msaa`（`Rgba8Unorm`，`sample_count: 4`）+ `depth_msaa`（`Depth32Float`，4x），render pass 的 `resolve_target` 直接写回单采样 `scene`。
2. 另起一个单采样 pass，用 `pipeline_part` 只写 `part_texture`（`R32Uint`）与单采样 `depth`；`depth` 继续供 overlay 的 `textureLoad` 做遮挡判断，整数 id 完全不经过多重采样。
3. overlay / 描边 / FXAA 链路不变；headless `render_raw` 继续使用原 `pipeline` 与单采样附件，三份 artifacts 不受影响。

没有申请额外 device feature（`Features::empty()` 即可）：wgpu 31 的颜色 resolve 是核心能力，深度只做 4x 渲染不做 resolve，绕开了后端限制。相比"超采样替代"，分辨率不变、没有 4x 带宽；相比"全链路 MSAA"，部件拾取与遮挡语义保持原样。

### 5.2 代价与验收

- 每帧多一次几何绘制（顶点着色器跑两遍），换来真实 4x 覆盖采样；FXAA 保留，只做轻度收尾。
- **GPU 回归测试**同时断言 `scene_msaa.sample_count() == 4`、`depth_msaa.sample_count() == 4`、`scene` 与 `part_texture` 仍为 1，防止"名义开启"重演。
- 离线交互式截图 `artifacts/viewport_msaa_check.png`（1280²，由临时 headless 入口渲染，验证后入口已撤销）：人物、骨架投影、颜色与遮挡均正常。
- **未做**：GUI 窗口内的 hover/点击、状态栏 `(surface)` 与帧时间实机确认；跨 DPI/多显示器/窗口 z-order 风险仍沿用阶段 E 记录。

## 6. 非目标

- 不把 GPUI 面板合并进同一个 swapchain：那是另一套 UI 渲染栈，重写成本远高于收益。
- 不改骨名冻结契约、不动 `规范/SHA-V1-骨架约定.md §5.1`。
- 不在本方案中改 UI 颜色/间距规范。

## 7. 实施顺序与回归清单

1. 开工前备份到 `.workbuddy/backup-YYYYMMDD-gpu-opt/{src,artifacts}`（本次已备份 `src` / `crates` / `artifacts`）。
2. 先做 P0（若 compute 绑定受阻则走 64×64 tile 过渡），完成后单独回归。**已完成**
3. 再做 P1，回归。**已完成**
4. 再做 P2（GPU 投影）与 P3（真 4x MSAA），各自独立阶段并分别回归。**均已完成**

每阶段固定回归：

```bash
cd prototype/gpui_viewport_check
CARGO_TARGET_DIR=target-verify cargo check --locked
CARGO_TARGET_DIR=target-verify cargo test --locked
CARGO_TARGET_DIR=target-verify cargo run --locked -- --check
```

（默认 `target/` 可能被运行中的 GUI/rust-analyzer 锁住 proc-macro DLL 导致 LNK1104，验证统一用 `target-verify`。）

本轮 GPU 冒烟测试共 3 个（`#[ignore]`，需要真实 adapter）：点拾取对照全掩码、帧缓存一致性、GPU overlay 投影对照 CPU + MSAA 采样数断言。

```bash
MODEL_BONES_STUDIO_ROOT="D:/code/model-bones-studio" \
CARGO_TARGET_DIR=target-verify cargo test --locked -p viewport-render -- --ignored
```

`MODEL_BONES_STUDIO_ROOT` 是必需的：lib 测试可执行文件比 app exe 深好几层，`runtime::resource` 的向上查找够不到 `assets/`。

本轮结果：`cargo check --locked` 零 warning、常规测试 2/2 通过、GPU 测试 3/3 通过、`--check` 20/20 probe pass；离线交互路径截图 `artifacts/viewport_msaa_check.png` 目视正常。仍需 GUI 窗口内手动 hover/点击、确认状态栏 `(surface)` 与帧时间/内存不劣化。

### 本次 artifacts 说明

- `p1-2-weights-report.txt`、`p1-4-probe-report.txt`：哈希与改动前完全一致。
- `p1-1-draft-rig-report.txt`：较早的磁盘文件是在 P2-7 手部骨骼接入之前生成的，缺 `=== P2-7 hand bones (SHA 1.2) ===` 段落；本轮跑 `--check` 重新生成后补上该段，随后连续两次运行哈希稳定（报告判定内容没有变化）。该变化与视口渲染优化无关。

## 7.5 视窗角落三轴罗盘（2026-12-16 追加）

- 目标：把原先只在右侧 Inspector 的 X/Y/Z 导航罗盘，按用户选择移到模型视窗角落，**随视角旋转且可点击切视角**。原右侧控件保留（含"固定视角"开关与六个正交视角按钮），两处共用同一套方向数学。
- 约束：Stage-C 原生视窗是盖在 GPUI 之上的子 HWND，GPUI 叠层会被完全遮住；罗盘必须画进 WGPU overlay，回退（readback）模式也自然可见。
- 实现：
  - 新增 `crates/viewport-render/src/gizmo.rs`：共享 `view_gizmo_axes(yaw,pitch)`（相机 basis 与 `camera.rs` 一致）与 `view_gizmo_hit(x,y,yaw,pitch)`（1280 参考像素命中），右侧 `ui/compass.rs` 改为调用它缩放 SVG 半径，两处不可能漂移。
  - `backend/draw.rs`：相机变化时生成 13 个屏幕空间 `OverlayInstance`（1 个背板圆 + 6 轴 × 线段+端点），写入独立 `gizmo_buffer`，在同一个 overlay pass 里追加一次 draw；深度设 -1 保证不被模型遮挡，headless `render_raw` 完全没变。
  - `app/controls.rs`：`viewport_mouse_down_at` 在拖动/拾取前先做罗盘命中，命中即 `set_view` 并消费本次点击；原生与回退模式共用这一路径。
- 回归：`cargo check --locked` 零 warning；常规 2/2 + viewport-render 2/2（新增罗盘命中/方向单测）；GPU 忽略测试 3/3；`--check` probe 20/20。离线截图 `artifacts/viewport_gizmo_check.png` 目视确认左上角罗盘清晰、轴向正确。artifacts 三份哈希与改动前源码跑出的基线一致。
- **待人工验证**：GUI 窗口内点击罗盘端点是否确实切到对应视角；原生 `(surface)` 模式下的命中位置。

## 8. 未决问题

- wgpu 31 对 storage buffer 的最小绑定尺寸/对齐约束需以实际 device limits 复核（当前 `downlevel_defaults()`）。**已复核**：`max_storage_buffers_per_shader_stage = 4`，本实现只用 1 个，16 字节结果 buffer 绑定通过。
- 查询点与相机快照必须来自同一帧，否则会出现"拾取的是上一帧画面"的错位；实现时要把坐标和帧状态一起传递。**已解决**：pick pass 与 mesh pass 在同一个 encoder 内提交，另加请求序号丢弃过期答案。
- P0 是否完全取消 `device.poll` 停等：仍需 poll 极小 buffer，但等待时间应显著缩短；以实测帧时间为准。**仍是 poll**，只是映射的 buffer 从 6.5 MB 变成 16 B。
- P2 实施中发现新版 WGSL 把 `meta` 列为保留字，`overlay_compute.wgsl` 改用 `source_meta` / `overlay_meta`；Rust 侧 `OverlaySource.meta` / `OverlayInstance.meta` 只是宿主字段名，布局不受影响。
- P3 刻意保留单采样 `part_texture`：不要为了"一个 pass 统一采样数"把整数 id 也改成 4x——拾取Mask与描边依赖精确整数值，而且 overlay 的 `textureLoad` 需要单采样深度。
- **待人工验证**：GUI 里的 hover 提示、点击选中组件/骨骼、状态栏 `(surface)` 与帧时间，都需要实际操作窗口确认。
