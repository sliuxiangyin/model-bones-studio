# mouth-teeth-tongue · 2026-12-24 · main@0fdab42

目标与验收条件：复刻 FaceIt 的牙舌语义——下牙/舌头随下颌刚性联动，上牙不动，舌头另能被 11 个舌表情单独驱动；双模型五档逐顶点对照 < 1e-6，GPU 出图，model-core 单测与 ai-index check 通过。

用户约束：范围为「联动 + 舌头自运动（完整）」。`规范/八点动态嘴型约束定稿-V1.0.md` 已冻结 role-1 外部皮肤预览，不得改动、不得重跑参考求值改已部署头壳姿态、不得动签名链文件。脚本只落 `tools/` 或 `prototype/*/tools/`。保留工作区 316 项未提交变更。

已证实事实与证据（路径和符号）：
- FaceIt 语义：顶点组 `faceit_upper_teeth`/`faceit_lower_teeth`/`faceit_tongue`（`core/faceit_data.py:10`）；牙刚性绑 `DEF-teeth.T`/`DEF-teeth.B`；舌绑 3 段 `DEF-tongue*`（`bind/bind_operators.py:440-459,604`）；jawOpen 时 `DEF-teeth.B`/`DEF-tongue*` 与 `DEF-jaw` 同变换，`DEF-teeth.T` 单位阵；11 舌表情见 `core/arkit_shapes.py:6`，动作入口 `animate/animate_operators.py:375-376`。
- 仓库根因：牙舌是独立图元，头壳 CSR 条目覆盖不到；`jaw_preview::route()` 清零颌骨旋转；`MORPH_WEIGHT_SLOTS=64`（`face/morph.rs:45`）已满。
- 空间：GPU 位置 GLB 空间，delta 与 `MouthPart.positions` 为 SHA 空间。
- 已部署侧车 `workspace/tests/jaw-preview/role-1_export.json` sha `4EF0C7EE81237C24`，偏好 `9:140`；nren fixture 与已部署侧车同为 `B7E6D17EF853983D`。

本任务改动 / 需要保留的其他修改：
- 新增 `crates/model-core/src/loader/mouth.rs`；改 `crates/model-core/src/face/jaw_preview.rs`（口腔段、4 元组 Preview、多区间 append、rigid/mouth_part/blend）、`crates/model-core/src/face/jaw_range.rs`（factors）、`crates/model-core/src/loader.rs`、`crates/model-core/src/project.rs`、`crates/viewport-render/src/backend/sculpt.rs`、`src/cli.rs`、`tools/jaw_preview.py`（本地，已 gitignore）。
- 这些文件在 git 里多为未跟踪（`??`）；工作区另有 316 项他人/历史变更（含 `prototype/turn_manager/` 删除），不要清理。

已试方案与结果：
- `cargo +1.100.0 build --locked --manifest-path prototype/gpui_viewport_check/Cargo.toml` → exit 0（默认 toolchain 会因 gpui nightly `drop_guard` 报错）。
- `--export-mouth-parts` 两模型均产出 `workspace/models/<key>/morphs/mouth-parts.json`。
- `jaw_preview.py`（FACEIT_MATCH_GAP=1 + FACEIT_PACK_GRID=1）产出 fixture 的 `.mouth.json`（nren 3318 B / role-1 3285 B）。
- role-1 第 9 支点：已部署 `grid[8].source.influence=0.36926302589526283`、pivot `[-0.000721772,0.004137760675530983,1.6243959928836216]`；sandbox 三个 grid9.ref 的 influence（0.45199/0.45120/0.45724）与 pivot 均不同 → 该支点参考不可用。

仍需验证的假设：
- `Mouth::check(...)?` 在口腔数据不匹配时会让整份嘴部预览（含头壳）作废，是否应降级为只关牙舌联动。
- 从已部署侧车头壳位移场做 Kabsch 刚体拟合能否替代缺失的 grid9 参考（残差需 < 1e-6 量级）。

测试命令、结果、未测项：
- 已跑：上述 cargo build（exit 0）；两模型 `--export-mouth-parts`；fixture `jaw_preview.py`。
- 未跑：`cargo test -p model-core`、GPU 出图、`ai-index update/check`、任何运行时牙舌位移验证。

下一步（最小操作）：
1. 把 nren 的 `.mouth.json` 放进已部署目录 `workspace/tests/jaw-preview/`，跑运行时确认下牙/舌头随张嘴动、上牙不动。
2. 按 `蓝图/牙舌联动与舌头自运动方案.md` §5 出路 A 或 B 解决 role-1 第 9 支点。
3. 再做 P3（11 舌表情独立槽 + 槽位 64→128，同步 `face/morph.rs:45`、`character.wgsl` 的 `array<vec4<f32>,16>`→32 与 `NORMAL_OFFSET 256u`→512u 及 `shape % 64u`→128u、`service/inspection.rs:214` `id<256`→512）。
