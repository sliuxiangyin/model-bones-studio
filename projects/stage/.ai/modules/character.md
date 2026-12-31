# 数字人角色层

首查 `src/character/asset.rs` 中的 `load_with_options`（`CharacterAsset` 方法）。

| 文件 | 职责 |
|---|---|
| `src/character/mod.rs` | 模块声明与导出；文件头写明 Studio 人物替换接口约定（人形命名或 `rig_overrides`、Idle/Walk 类循环片段或显式片段名、面向 +Z / +Y 向上、统一缩放身高） |
| `src/character/rig.rs` | 人形骨骼角色识别：Rigify/Mixamo/ARP 等命名归一（`LeftLeg` 等独立腿骨识别为小腿），`HumanoidRig`、`HumanoidRole` 与 `RigOverrides` 显式覆盖表 |
| `src/character/asset.rs` | 通用 GLB 读取（`Gltf::open` + `import_buffers`）：多 skin 合并到不超过 128 关节调色板、权重清理归一、缺法线重建、按需解码基础色贴图并缩放到不超过 1024；动画片段读取 LINEAR/STEP/CUBICSPLINE（取中间关键值并计数）；静止姿态蒙皮求身高与 `model_scale`、头骨权重顶点求头部锚点；`LoadOptions`（目标身高、骨骼覆盖、待机/行走片段名、行走速度覆盖）与 `CharacterSummary::to_json`；`SkinnedVertex` 64 字节（位置/法线/UV/关节索引/权重），`SKINNED_VERTEX_BYTES` |
| `src/character/clip.rs` | 本地 TRS 与父链世界矩阵、片段采样、最短弧四元数插值、姿态混合、GPU 关节调色板 `model * world * inverse_bind`、支撑脚后移速度估计（`estimate_walk_speed`） |
| `src/character/performance.rs` | 动作状态机：`Idle / Walk / Stop / Turn / Wave` 命令；行走为原地循环配合根位移并按速度比推进片段相位；停止减速混合回待机；转身为 1.15 秒 180 度原地 smootherstep 叠加踏步权重；挥手 2.6 秒世界空间增量旋转叠加右臂链（上臂/前臂/手），行走中会先减速停下；每帧输出调色板、世界矩阵、`CharacterAnchors` 与 `PerformanceSnapshot` |
| `tests/p_human_character.rs` | 集成测试：默认假人摘要、步态位移与双脚前后差/头部起伏、停止、180 度转身、挥手手位超过头顶并回落、替换选项（身高/片段名/速度覆盖） |

默认测试数字人为 `assets/characters/mannequin/AnimationLibrary.glb`（Ecctrl MIT 模型 + Quaternius Universal Animation Library CC0 动作，53 关节、46 片段、Idle_Loop/Walk_Loop），来源与 SHA-256 见同目录 `NOTICE.md`，许可见 `ECCTRL-LICENSE.txt`。

角色层只依赖 GLB 与常规人形约定，不绑定单个样本；Studio 导出资产通过 `--character` 与 `--idle-clip` / `--walk-clip` / `--walk-speed` / `--target-height` 或 `LoadOptions` 接入。
