# 场景文件与存储

首查 `src/storage/project.rs` 中的 `open_scene`；保存入口在 `src/storage/atomic.rs` 的 `save_document`，宿主桥接在 `src/persist.rs` 的 `open_scene_file` / `save_scene_file` / `relink_scene_asset`。

| 文件 | 职责 |
|---|---|
| `src/storage/mod.rs` | 存储层声明与导出 |
| `src/storage/sha256.rs` | 内部 SHA-256 实现（保存前后摘要与临时文件回读校验）及标准向量、块边界单测 |
| `src/storage/paths.rs` | 授权根（场景文件所在目录的规范路径）、相对路径规范化、绝对/`..`/链接越界拒绝、glTF 外部资源越界检查与含「授权根」「链接跳转」「外部资源」的诊断；另存相对路径用 `relative_to_root`（需存在为文件）与 `relative_to_root_allow_missing`（缺失占位允许目标文件暂时缺失，仍校验授权根与链接） |
| `src/storage/document.rs` | v1 场景 JSON 文档类型（serde，`deny_unknown_fields`）、解析与完整校验（版本、ID 唯一、名称、未知资产、父引用、自环与环、变换、路径）；`cameras` 数组与 `default_camera` 引用经 `camera::interpret_cameras` 校验（非空唯一 ID、FOV/near/far/rotation/target 规则、默认引用闭合）并保留原始 JSON，`default_camera_preset` 返回有效默认机位；不支持的版本拒绝读写 |
| `src/storage/placeholder.rs` | 缺失主资产的占位盒（24 顶点、12 三角形，包围盒 (-0.5,0,-0.5)..(0.5,1,0.5)）与缺失原因 |
| `src/storage/atomic.rs` | 同目录独占临时文件 `.{name}.{token}.tmp` 写入、sync、回读解析校验，再用 `fs::rename` 替换；覆盖前解析校验目标已有版本（拒绝未知版本/损坏目标并保留原件），替换前确认目标未变化，失败只清理本次临时文件并记录前后摘要；临时文件回读要求解析结果与内存文档严格相等（结构、键集合、数组顺序、整数与浮点写法都必须一致），浮点逐位回读由 serde_json 的 `float_roundtrip` 特性保证（`Cargo.toml` 启用，不新增依赖），不做任何容差 |
| `src/storage/project.rs` | 读取文档、经 `default_camera_preset` 校验并解析机位/default_camera 引用、解析资产并构建 `OpenedScene` / `SceneContents`（保留作者原始 `cameras`/`default_camera` 与有效 `default_camera: Option<CameraPreset>`）；对象先按父节点在子节点之前插入再恢复文档顺序；缺失主资产生成占位，损坏或越界直接报错且不替换会话；`declared_scene_dependencies` 供预检 |
| `src/persist.rs` | 宿主桥接：`open_scene_file` / `save_scene_file` / `relink_scene_asset`、`SaveReport`、`FileHost`（`ScriptHost` 实现）与保存报告格式化；`build_document` 按目标授权根与资产解析路径重算相对路径，无法表达时在写入与会话切换前拒绝；保存时 `cameras/default_camera` 按作者原始值写回，旧四键条目与未知额外字段保留，严格回读不变 |
| `tests/p3_common/mod.rs` | P3 集成夹具：双椅 v1 工程、合成 GLB、缺失/损坏/越界/目录链接、快照与矩阵容差 1e-5、独占测试目录、R4/R5 共用辅助（椅子变换、期望快照、路径断言、另存拒绝、临时文件） |
| `tests/p3_roundtrip.rs` | A31：双椅往返、顶层字段、ID/父子/顺序/引用/显隐/锁定/矩阵、默认机位 `cam-1` 位置/目标/FOV 45 精确保留、重新打开与二次保存摘要稳定；非法文档拒绝且不替换现有会话 |
| `tests/p3_r2_regressions.rs` | R2 回归：失败打开后保存不覆盖目标、后续输入目标拒绝、重复原地保存去重、版本 2/损坏目标拒覆盖、机位 ID 唯一与 `default_camera` 引用闭合、坏引用打开不替换会话、有效默认机位恢复视角/FOV 与无默认机位才 `frame_bounds` |
| `tests/p3_r3_regressions.rs` | R3 回归：首次原地保存后重新打开同名文档再保存被拒、重复原地保存仍通过、父目录缺失的保存失败不标记当前文档 |
| `tests/p3_r4_regressions.rs` | R4 回归：核心另存后保存/重开被预检拒绝、导入资产另存失败仍保护原文档、预期失败保存后继续被拒、同目录与祖先根合法另存/另存后无参保存重开校验通过 |
| `tests/p3_r5_regressions.rs` | R5 回归：另存新根按资产身份重算相对路径（同目录/祖先根与重开校验）、同级空目录与同名不同资产写入前拒绝且不切换文档、缺失占位与整工程移动语义、失败另存后继续无参保存 |
| `tests/p3_cwd.rs` | A32：移除原目录并换工作目录后仍可从相对路径打开，保存仍是相对路径 |
| `tests/p3_paths.rs` | A32：缺失占位与重新关联保留位置/ID/父级/历史；绝对/`..`/链接/glTF 外部资源越界诊断；损坏 JSON/GLB/目录/缺失场景诊断 |
| `tests/p3_save_failure.rs` | A33：临时文件冲突与只读锁替换失败保留原文件与内存快照并清理临时文件；非法文档/版本拒绝写回；运行模式拒绝保存/重连；根外资产拒绝保存 |
| `tests/p3_cli.rs` | 无头 `--session` 的 `open` / `save` / `relink` 宿主接线与运行模式保存拒绝 |
| `tests/p4_lighting_persist.rs` | P4 保存重开：灯光与环境经两次独立进程重开后文档与画面摘要不变（子进程内同时复测 A31 口径），另存按新文档目录重算 HDRI 相对路径、越界拒绝；未解释的灯光与环境原样保留且不切到光照路径 |
| `tests/p4_save_roundtrip.rs` | P4 界面改灯保存回归：文档层严格回读（零附近、次正规数与极端量级逐位相等）、一个最小精度的差异必须判为不同、重复原地保存与重开后再保存逐字节相同；真实会话三步界面改动后原地保存成功，独立重开后 `lighting_config()` 与保存前逐项相等 |
| `tests/p5_roundtrip.rs` | A51 存储往返：三机位重开后矩阵/默认/字段保留；旧场景缺省与原始配置保留；非法机位文档拒绝且不改会话；更新保留未知字段且保存值往返稳定 |

存储层只依赖 `scene/` 与 `asset/`，不读取编辑器状态或 GPU；`storage/` 不反向依赖 `editor/`。场景文件版本 1 顶层字段固定为 `version, assets, objects, lights, environment, cameras, default_camera`；机位预设作为作者配置写入 `cameras`（旧四键条目与未知额外字段保留），`default_camera` 为 null 或引用存在机位；选择、历史、缓存和临时镜头不写入，运行模式的临时镜头调整不覆盖作者配置或默认机位。授权根等于场景文件所在目录的规范路径，链接、目录联接与 glTF 外部资源均不得越出。

P7（A73）：`environment.daylight` 仅以作者字段 `enabled` 与 `preset` 保存；固定开发时刻、宿主时间样本与任何时间字段不进入文档（打开场景会清除固定时刻并保留宿主样本，文档字节在打开前后不变）。旧场景缺少 `daylight` 时不添加该键，保存语义保持；`tests/p7_persist.rs` 覆盖父进程保存/重复保存字节稳定与子进程换钟重开。
