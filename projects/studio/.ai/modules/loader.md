# 资源与模型

ARP 身体绑定由 `body_source::bind_body` 调 `body_export::bind_voxel_body`，Sharp 深度 7，`poly_mesh::quad_triangles` 与最近面查询共用翻转规则。挂件 Auto 仍走 `bind_body_export`。合缝仅测试编译，未接入生产。Petite 抬臂检查见 `audit_arm_skin`，对照输入见 `dump_bind_input`。

`crates/model-core/src/loader/dental.rs` 的 `resolve` 对有 `extras.dental.arches` 的合并口腔校验牙弓范围、三角面和剩余舌体，生成 `FaceRegion` 供定位与烘焙共用。显式分组优先。`dental_fixture` 使用 `DENTAL_FIXTURE` 指定测试资产。

FaceIt 次级网格默认 AUTO，`FaceOptions.auto_weights` 随 `PreviewGeometry` 进入 `map_baked_sets`，`expression_asset.rs` 对睫毛、眉毛和面部毛发校验模式。桌面与 `grouped_eye_roundtrip` 共用入口。

FaceIt 分阶段对照使用 `tools/faceit_reference.py` 的 `MBS_TRACE_LIDS=1` 采集分组 A2F，`classic_bind.rs` 的 `audit_weights` 通过 `MBS_AUDIT_BIND=1` 输出各阶段权重差异。`replay_lash_expansion` 只回放原版清理后输入，独立生成仍用 `grouped_eye_roundtrip`。

FaceIt 经典凸包入口为 `crates/model-core/src/loader/jaw_hull.rs` 的 `classic_inside`，`classic_hull.rs` 处理合面和最近面判定，`bullet_hull.cpp` 提供 Bullet 有序三角扇。共用双眼分组与支点见 `crates/model-core/src/loader/mouth.rs` 的 `eye_sides`、`eye_group_pivot`。真实网格回归见 `crates/model-core/src/loader/jaw_frames.rs` 的 `grouped_eye_roundtrip`。`FACEIT_ATTACHMENT_MODEL`、`FACEIT_ATTACHMENT_SET` 选择模型与表情集。`PreviewGeometry::map_secondary` 调用 `ClassicBinding::bake_secondary`，`classic_bind.rs` 的 `bind_secondary` 分流自动热扩散和最近顶点权重传递。

`weights.rs` 和 `jaw_tests.rs` 归 [蒙皮](skinning.md)。`apply_jaw_region_gate` 两次范围限制可在测试构建用 MODEL_BONES_JAW_TRACE 采样。`jaw_asset_baseline` 双模型口裂、下颌权重和归一化诊断的隔离方式见根实施计划。

经典主网格绑定在 `crates/model-core/src/loader/classic_bind.rs` 的 `bind_classic_head`。复用 `selection_heat.rs` 带符号热扩散、`jaw_hull.rs` 凸包和 `selection_transfer.rs` 求值后转移。`prepare_head` 同时保留全局平滑前的权重供 `bind_lashes` 转移，睫毛和舌头复用 `selection_smooth.rs` 的 `expand_groups`。经典选区见 `jaw_hull.rs` 的 `classic_inside`，建边顺序与根骨平滑见 `classic_heat_samples.rs` 的 `classic_raw_heat` 在根骨处理前分别以参考骨段、自主骨段对照原始 ARMATURE_AUTO 权重。`classic_bind.rs` 的 `smoothing_order`、`smooth_root`。`selection_heat.rs` 的 `solve_columns`/`auto_raw_columns` 提供不筛选/不缩放的原始列解供 ARP `HEAT_MAP` 复用，`solve_signed` 行为不变。`tools/faceit_root_probe.py` 仅供 `classic_root_stages` 开发对照。旧八点 `jaw_heat::bind` 保持原入口。

正常导入看 `read_character` 与 `read_with_partition`，先读 `partition::confirmed`，缺失时才用初步骨架检测并由 `partition::initialize` 保存。正式标签驱动手部提示、最终骨架和权重。草稿预计算看 `load_partition_candidate`，`Record::publish` 在资源准备完成后检查修订并备份分区与权重。

`crates/model-core/src/project.rs` 管理工作目录、路径索引、系统锁和分组文件。`crates/model-core/src/project/content.rs` 的 `check_model` 在 `read_character` 加载标注前校验内容。形态键读取见 `crates/viewport-render/src/backend/progressive.rs`，重建和回滚共用 `src/regen.rs` 的 `face_artifact`。

路径失败查 runtime，GLB 数据异常查 loader，导出异常查 export。权重处理转 skinning。

首查 `crates/model-core/src/export.rs` 中的 `export_glb`（3.5 起身体骨架/蒙皮为 `ARP Skeleton`，由 `arp::body_source::export_body` 推导，非身体部件经 `export/skin.rs` 保留旧 SHA 关节闭包；核心写出在 `crates/model-core/src/export/glb.rs`；导出 mesh node 带 `extras.sourceNode`，`loader/scene_nodes.rs` 的 `select_body` 据此合并导出拆分节点）。四套真实烘焙和工程回读测试见 `crates/model-core/src/export/tests.rs`，使用隔离工程副本。工程包与 GLB 逐顶点核验见 `crates/model-core/src/export/verify.rs`。源形态键坐标转换、追加和冲突保护见 `crates/model-core/src/export/source_targets.rs`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/lib.rs` | 领域库入口、兼容别名与公共导出 |
| `crates/model-core/src/project.rs` | 工作目录、路径索引、文件锁与原子写入 |
| `crates/model-core/src/project/content.rs` | GLB 内容校验与替换保护 |
| `crates/model-core/src/runtime.rs` | 运行资源与已选模型路径解析，未选模型时返回错误。test_model_path 仅用于回归测试，支持 MODEL_BONES_TEST_MODEL |
| `crates/model-core/src/loader.rs` | GLB 加载入口与场景读取，角色组装查 assembly，部件确认查 classification，身体标注查 annotations_io |
| `crates/model-core/src/loader/assembly.rs` | 分区读取和角色组装 |
| `crates/model-core/src/loader/scene_nodes.rs` | 主体选择与场景节点遍历 |
| `crates/model-core/src/loader/annotations_io.rs` | 身体标注持久化及检测合并 |
| `crates/model-core/src/loader/classification.rs` | 部件分类签名、人工确认与面部配置 |
| `crates/model-core/src/loader/annotation_sidecar_tests.rs` | 身体标注兼容与往返测试 |
| `crates/model-core/tests/binding_cache.rs` | 隔离双模型验证缓存命中、绕过、损坏恢复和导出一致性 |
| `crates/model-core/src/loader/binding_cache.rs` | 默认求解、独立策略与绕缓存计时、最终权重输入签名 |
| `crates/model-core/src/loader/binding_cache/storage.rs` | 固定宽度记录、数据有效性与校验、原子发布 |
| `crates/model-core/src/loader/binding_cache/tests.rs` | 缓存失效与异常路径回归 |
| `crates/model-core/src/loader/textures.rs` | 实际引用的底色层映射、尺寸与有界解码，cached_layers 按工程缓存 RGBA8 并校验源图与像素 |
| `crates/model-core/src/loader/part_sidecar_tests.rs` | 部件确认 sidecar 往返测试：同名节点隔离、人工覆盖、签名作废、空表删除 |
| `crates/model-core/src/loader/part_rules_tests.rs` | 未确认部件不加面部骨、不校正眼球枢轴、不驱动面部权重规则的回归测试（含真实资产不变量） |
| `src/glb_info.rs` | GLB 容器与结构摘要（不加载模型即可诊断导出） |
| `crates/model-core/src/arp/body_source/seams.rs` | ARP 临时绑定网格接缝配对和原顶点映射 |
| `crates/model-core/src/export.rs` | 导出静止网格与 ARP 蒙皮 GLB：`export_glb`/`export_checked`/`build_with_pages`/测试辅助 `write_scene_for_test` |
| `crates/model-core/src/export/glb.rs` | GLB 写出核心：`Buffers`、`GlbScene`、ARP/旧骨皮肤行、mesh node `extras.sourceNode`、形态键缓冲与 glTF 装配、report 字段（`boneCount`/`arpBoneCount`/`legacyBoneCount`/`skinName`/`missingBones`） |
| `crates/model-core/src/export/skin.rs` | 皮肤规划 `plan`/`LegacyBones`：ARP 骨世界矩阵（Rx(-90°)·T(head)·W(roll)）、非身体部件引用的旧 SHA 骨祖先闭包 `legacy_map`、节点 local/逆绑定矩阵/extras.deform、骨名冲突检查 |
| `crates/model-core/src/export/tests.rs` | GLB 导出测试：`all_presets_glb_roundtrip`、`blink_normals_round_trip_as_glb_endpoint_deltas`、忽略的 `annotated_shapes_roundtrip` |
| `crates/model-core/src/export/source_targets.rs` | 展平 GLB 节点层级时保留源形态键：原始节点世界矩阵与方向换算 |
| `crates/model-core/src/export/verify.rs` | 仅测试：重新打开 Studio 工程包与序列化 GLB 的材质/贴图/二进制、ARP 与 legacy 蒙皮矩阵/权重/形态键位移对照 |
| `crates/model-core/src/loader/painted.rs` | 手绘权重按唯一骨名重映射，整层预检失败保留原件并拒绝覆盖，迁移首次保存前备份。ARP 手绘层延后到 arp/runtime.rs 挂接完成后应用，覆盖对应多权重行 |
| `crates/model-core/src/loader/jaw_heat.rs` | `face::jaw_heat::bind` 独立候选，`diffuse` 迭代求解，`smooth_skin` 邻接平滑，`heat_assets` 保留早期对照；`auto_heat_columns` 为 ARP HEAT_MAP 提供每展开骨段一列的 ARMATURE_AUTO 原始解（`source` 距离按 Blender f32 顺序 `len / (0.5 * (cosine + 1.001))`） |
| `crates/model-core/src/loader/jaw_hull.rs` | `gate` 用 72 点凸包限制面部作用域，`align_eyes` 仅对拟合拒绝且未经人工编辑或确认的眼睑、眼角点使用拟合骨端，仅测试 |
| `crates/model-core/src/loader/classic_hull.rs` | FaceIt `create_facial_hull`：Bullet 扇形顺序、Blender `join_triangles`、MEDIAN_POINT 缩放与合面/最近面判定 |
| `crates/model-core/src/loader/dental.rs` | 解析导出 `extras.dental.arches` 为图元局部 FaceIt 分组（校验牙弓范围、三角面与剩余舌体） |
| `crates/model-core/src/loader/jaw_line.rs` | 颈前点查找、控制线与侧向平滑 |
| `crates/model-core/src/loader/lip_arc.rs` | 增强 jawOpen 唇缘横向修正，Studio 7/8 对应 Classic 13/12 |
| `crates/model-core/src/loader/jaw_line_samples.rs` | 增强与离线样本对照、缓存和闭嘴组合测试 |
| `crates/model-core/src/loader/jaw_frames.rs` | 五档控制器网格、原始顶点映射与 `replay_faceit_jaw` 原版矩阵回放 |
| `crates/model-core/src/loader/classic_bind.rs` | 头壳、睫毛独立 AUTO 热扩散和眼睑组清理。`jaw_frames.rs` 的 `export_real_eyes` 导出对照输入 |
| `crates/model-core/src/loader/mouth.rs` | 口腔部件读取，复用 SHA 坐标和局部三角形提取 |
| `crates/model-core/src/loader/expression_asset.rs` | `encode_shapes` / `decode_shapes` 保存 CSR 位移，校验标注、几何、定位和通道 |
| `crates/model-core/src/loader/face_regions.rs` | `PickMesh` 静止网格拾取、局部顶点指定、临时分组和 CSR 原序回写。`FaceOptions` 与部件指定同文件保存。 |
| `crates/model-core/src/loader/expression_preview.rs` | `PreviewGeometry` 从已加载模型采集几何，`bake_set` 为四套预设调用经典批量绑定，`bake` 默认 ARKit，`merge` 按 GPU 顶点区间合并 CSR |
| `crates/model-core/src/loader/selection_heat.rs` | 头壳与舌头共用 `auto_weights` 进行百倍缩放、骨段检查和带符号求解。复用 `jaw_heat.rs` 的 `heat_rows`、`source`。八点嘴型保留 `solve` 的扩散与归一化 |
| `crates/model-core/src/loader/selection_smooth.rs` | 权重扩张与平滑 |
| `crates/model-core/src/loader/classic_heat_samples.rs` | `classic_raw_heat` 对照原始自动权重 |
| `crates/model-core/src/loader/selection_transfer.rs` | `evaluate_source` 求值源点，`tongue_source_hits` 对照最近邻，`evaluated_transfer` 单验参考几何转移 |
| `crates/model-core/tests/painted_weights.rs` | 双模型副本权重读写、原件保护、导出访问器及 ARP 手绘分区重绑回归 |
