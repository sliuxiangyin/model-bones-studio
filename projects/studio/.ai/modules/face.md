# 面部几何与闭眼

`crates/model-core/src/face/classic_batch.rs` 的 `ClassicMesh::SharedEyes` 依原顺序选择左右眼权重。eyeLook 随形态键烘焙，预览只叠加身体姿态矩阵。

当前正式流程以 `src/regen.rs` 的标注保存和 `src/app/annotations/shape_batch.rs` 的显式多选生成为准。固定 52 键重算及其命令已停用，历史记录中的 rebuild_face_chain 不再适用。

`src/app/annotations/shape_batch.rs` 在工作线程调用 map_baked_sets，按 ExpressionSet::available 跳过无定位的舌部套装，提交前核对原始选择，按顺序打包并逐页校验，返回后复核模型、部件、标注与选择再替换 face-shapes-selected.bin。恢复与切换均从工程包只读，单套临时预览文件独立。

`crates/model-core/src/face/expression_set.rs` 的 `ExpressionBatch::plan` 按传入顺序追加，命名对照 FaceIt `core/detection_manager.py`。`crates/model-core/src/loader/expression_preview.rs` 的 `PreviewGeometry::bake_sets` 共享骨架拟合，按套烘焙。每套运行时槽 0 是中性，槽 1 起对应 `batch.names`，原始本地名称只用于单套恢复。禁止直接拼接 130 个槽或按本地键名覆盖跨套同名项。

`src/regen.rs` 的 `save_and_rebuild` 在面部写盘前经 `jaw_package::validate_face_draft` 复用 `draft_points`。`src/app/annotations/face_preview.rs` 和 `control_editor.rs` 共用 `shape_path`，自动预览经 `restore_or_bake` 先用 `decode_shapes` 核对输入和校验和，读取失败时只在内存调用 `bake_set`。显式读取仍严格报错。正式保存末端 `rebuild_face_chain` 仍为独立入口。

经典绑定组合入口为 `crates/model-core/src/face/classic_binding.rs` 的 `ClassicBinding::fit`。`head`、`mouth`、`eyeball` 共用同一份骨架与调色板。`crates/model-core/src/face/classic_batch.rs` 的 `ClassicBinding::bake_parts` 保持图元输入顺序，共用姿态表。`crates/model-core/src/face/classic_batch_samples.rs` 负责隔离快照逐帧对照，仅用于测试。`constraint_bake.rs` 中 `PoseGraph::classic_bind_modifier` 在静止状态下使用 `armature_inverse.rs` 的 `rest_inverse` 和 `armature_product`。`reference_rest_channels` 独立核对参考舌骨。`classic_action.rs` 的 `classic_local_frames` 按整数帧求值，`classic_timeline_tracks` 对照局部矩阵与口锁属性。

应用中性姿态从 `classic_constraints.rs` 的 `ClassicConstraints::fit_applied` 进入，`classic_rest.rs` 的 `applied_rest_graph` 与 `finalize_graph` 重建骨轴和父空间矩阵。`classic_placement.rs` 的 `applied_from_reference_endpoints` 仅用于隔离端点偏差。`constraint_bake.rs` 和 `constraint_pose.rs` 分别核对顶点与动态矩阵。

经典 FaceitRig 的 72 点局部空间摆骨见 `crates/model-core/src/face/classic_placement.rs` 的 `place_classic_edit`，共用 `rig_fit.rs` 的 `place_inner`。`PlacedRig::classic_bind_segments` 校验应用姿态前的骨段，按 `PoseGraph` 求值后的 Y 轴与编辑态长度计算绑定头尾。`classic_edit_segments` 分开核对编辑态和应用姿态后的端点。`place_classic_rest` 调用 `crates/model-core/src/face/classic_rest.rs` 的 `classic_rest_graph`，用模板 matrix_local 恢复 Roll 并生成应用前静止与父空间矩阵。`classic_rest_matrices` 核对两种矩阵、约束参数及中性骨段。固定约束模板解析和角色标定见 `crates/model-core/src/face/classic_constraints.rs` 的 `ClassicConstraints::fit`，中性距离计算复用 `PoseGraph::neutral_lengths`。

独立口腔图元的经典 FaceIt 权重查 `crates/model-core/src/face/oral_bake.rs` 中的 `bind_oral`，舌骨热扩散与选中组扩张平滑查 `crates/model-core/src/loader/jaw_heat.rs` 和 `crates/model-core/src/loader/selection_smooth.rs`。逐面装配与稀疏消元见 `crates/model-core/src/loader/selection_heat.rs`，热源正面遮挡见 `crates/model-core/src/correction/mesh.rs` 的 `front_occluded`。`crates/model-core/src/loader/selection_transfer.rs` 的 `BindModifier` 从转移时的对象与骨骼矩阵计算求值网格，按 BVH 最近邻读取源权重。`evaluated_transfer` 独立核对转移，`oral_tracks` 分开对照参考权重及 Rust 权重。


经典 FaceitRig 的动作与烘焙位于 `crates/model-core/src/face/`。`expression_file.rs` 读取有序预设，`classic_action.rs` 的 `classic_local_peaks` 求局部峰值帧与程序化眨眼，`constraint_pose.rs` 的 `PoseGraph` 按依赖执行约束，`constraint_bake.rs` 的 `pose_table` 按绑定骨名衔接 `morph_bake.rs`。局部输入和顶点查 `fitted_morph_bake`，求值矩阵单查 `compare_copy_stack`。

闭眼留缝先查 lid_contact 和 eyelid，周围皮肤旋转看 blink_rotation，阴影转 morph。嘴唇分区查 shell/mouth。

面部检测未找到脸时查 [面部标注](annotation.md) 中 `src/face/annotate.rs` 的 `head_framing`。先核对正式头部标签和静止取景，再检查回投。

首查 `crates/model-core/src/face/lid_contact.rs` 中的 `contact_guard`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/face/parts/bindings.rs` | 主体重选、眼球分区与按对象检查上下牙候选 |
| `crates/model-core/src/face/parts/tests.rs` | 眼球分侧、缺件与分类测试 |
| `src/face/mod.rs` | 宿主面部模块声明 |
| `src/face/shot.rs` | 离屏面部取景、部件筛选与截图（部件关键词中英文通吃，半高换算在这里） |
| `src/face/annotation_overlay.rs` | 离线复刻视口的面部标注叠加出图（地标点 + 连线 + 骨网） |
| `src/face/pose.rs` | 面部姿态验收、采样与出图 |
| `crates/model-core/src/face/mod.rs` | 面部领域子模块导出 |
| `crates/model-core/src/face/frame.rs` | 离屏面部帧数据类型 |
| `crates/model-core/src/face/parts.rs` | 部件分类、刚性挂接和待定报告 |
| `crates/model-core/src/face/bones.rs` | 眼球枢轴和眼眉骨几何推导 |
| `crates/model-core/src/face/faceit.rs` | FaceIt 语义地标、镜像和约束解析 |
| `crates/model-core/src/face/faceit/landmark_io.rs` | 地标文档保存与恢复 |
| `crates/model-core/src/face/faceit/tests.rs` | 地标解析及保存回归测试 |
| `crates/model-core/src/face/rig_fit.rs` | 基于语义地标拟合 FaceIt 骨架 |
| `crates/model-core/src/face/rig_fit/similarity.rs` | 正面和三维相似变换拟合 |
| `crates/model-core/src/face/rig_fit/tests.rs` | 拟合与摆骨回归测试 |
| `crates/model-core/src/face/faceit_weights.rs` | FaceIt 离线烘焙变形骨权重 |
| `crates/model-core/src/face/jaw_geometry.rs` | `edges` 与 `nearest_five` 供八点修正和支点评分共用 |
| `crates/model-core/src/face/jaw_calibration.rs` | `grid`、`select`、`jaw_transform`、`solve`、`match_lips` 分别处理耳前支点、评分、刚体、幅度和下唇等开口匹配 |
| `crates/model-core/src/bin/jaw_calibrate.rs` | 行式 JSON 请求，`tools/jaw_native.py` 负责向 Blender 请求采样 |
| `crates/model-core/src/face/jaw_package.rs` | `Source::generate` 复用原生求解与序列化，Studio 和 CLI 共用 |
| `src/jaw_update.rs` | `Update::solve`、`publish` 校验当前标注与头壳后原子写入工程，单改下唇侧点走 `refresh`，视口用 `StudioSculpt::install_jaw` 同步 |
| `crates/model-core/src/bin/jaw_bind.rs` | `--native` 生成含三项标注摘要的独立候选。`jaw_range::independent` 读取工程 `morphs/jaw-native.json`，`Ranges::attach` 加载按原版签名命名的切换包，`pivot_picker` 控制来源 |
| `crates/model-core/src/face/jaw_native.rs` | `Inputs::generate` 以模板动作近似约束，完整稀疏权重、支点评分、等开口匹配与四档八点修正 |
| `crates/model-core/src/face/lip_eight.rs` | `Correction::new` 投影八点，`Correction::correct` 修正已张开姿态并检查口裂和法线 |
| `crates/model-core/src/face/lip_field.rs` | 将参考唇骨矩阵差与顶点组权重折叠为纯 Rust 局部位移场，暂用于迁移期校准 |
| `crates/model-core/src/bin/lip_eight.rs` | 从标准输入读取网格、八点与多组位移，标准输出返回校正位移 |
| `crates/model-core/src/face/eyelid.rs` | 焊接网格眼睑边缘排序与配对 |
| `crates/model-core/src/face/lid_contact.rs` | 闭眼分段接触修正 |
| `crates/model-core/src/face/armature_inverse.rs` | 静止修改器和 `classic_rest::parent_segment` 共用分块求逆。`finalize_bone` 与 `classic_neutral` 复用父空间端点变换 |
| `crates/model-core/src/face/classic_action.rs` | 峰值及连续帧局部姿态 |
| `crates/model-core/src/face/classic_batch.rs` | 多图元共享姿态表 |
| `crates/model-core/src/face/classic_batch_samples.rs` | 多部件、连续帧及 `classic_full_mesh_tracks` 四套表情完整网格对照 |
| `crates/model-core/src/face/classic_binding.rs` | 经典绑定入口与调色板 |
| `crates/model-core/src/face/jaw_enhanced.rs` | 可选 ARKit 张嘴增强，在独立姿态图求解 20°、牙前缘滑移、下唇及中间骨 0.90 |
| `crates/model-core/src/face/classic_constraints.rs` | 模板约束与应用中性姿态 |
| `crates/model-core/src/face/classic_placement.rs` | 编辑态摆骨与骨段 |
| `crates/model-core/src/face/classic_rest.rs` | 静止骨轴和父空间重建 |
| `crates/model-core/src/face/constraint_bake.rs` | 修改器和姿态烘焙 |
| `crates/model-core/src/face/constraint_pose.rs` | 骨架约束图求值，按骨缓存局部空间逆变换 |
| `crates/model-core/src/face/constraint_axes.rs` | `apply_parent` 分开处理位置与轴，`track_y` 处理阻尼跟踪，`stretch` 处理拉伸与标定 |
| `crates/model-core/src/face/expression_file.rs` | 表情文件解析 |
| `crates/model-core/src/face/control_space.rs` | 拟合骨尾、Roll、集合和父变换，`bind_gaze` 对齐主目标位移 |
| `crates/model-core/src/face/control_config.rs` | `RigConfig` 版本、区域、滑块映射、范围及冲突校验 |
| `crates/model-core/src/face/control_template.rs` | FaceIt 模板有序读写、区域枚举和原子合并，兼容 Studio 旧模板 |
| `crates/model-core/src/face/control_layout.rs` | `generate_sliders` 扩展四组滑块，控制骨贴合、`axis_handle` 与 `handle` 共用局部位移，`attach_widgets` 按驱动骨合并线框，`slider_template_positions` 对照模板 |
| `crates/model-core/src/face/control_clip.rs` | 关键帧、眼神与倍率存档、局部插值、整段镜像副本、共享轴冲突检查 |
| `crates/model-core/src/face/control_gaze.rs` | 三维目标、二维淡出、复用 track_y 求双眼局部旋转 |
| `crates/model-core/src/face/control_mirror.rs` | ARKit 控制量、增益及眼神方向镜像与往返测试 |
| `crates/model-core/src/face/control_tracks.rs` | 仅当前 v3 权重轨道，`bake_object_curves` 按关键帧目标开关生成差异曲线并接收部件覆盖曲线，`inverse_targets` 检查共享控制器冲突 |
| `crates/model-core/src/face/expression_set.rs` | 四套经典动作集和资源入口 |
| `crates/model-core/src/face/control_rig.rs` | ControlRig 1.7 静止模板、共享轴、倍率与表情驱动，原版公式对照见 `original_control_formulas` |
| `crates/model-core/src/face/landmark_layout.rs` | 标注布局 |
| `crates/model-core/src/face/landmark_migration.rs` | 旧点位只读迁移、工作副本 `draft_points` 与 `preview_deform_bones`。三模型预览回归见 `classic_placement.rs` 的 `studio_preview_poses` |
| `crates/model-core/src/face/oral_bake.rs` | 牙舌绑定与轨迹 |
| `crates/model-core/src/lip_sides.rs` | 唇侧点处理 |
| `crates/model-core/src/face/blink_rotation.rs` | 眼睑周边皮肤旋转和拟合 |
| `crates/model-core/src/face/shell.rs` | 头壳与唇线几何入口 |
| `crates/model-core/src/face/shell/geometry.rs` | 头壳焊接、边界环与口裂几何 |
| `crates/model-core/src/face/shell/lip_guide.rs` | 用 FaceIt 6–9 号最终点限定口裂连续区间，校验失败保留原测量 |
| `crates/model-core/src/face/shell/mouth.rs` | 唇面分区和唇线追踪 |
| `crates/viewport-render/src/backend/blink.rs` | 渲染端闭眼状态、检查与显示 |
| `crates/viewport-render/src/backend/blink_compare.rs` | 闭眼对比出图 |
