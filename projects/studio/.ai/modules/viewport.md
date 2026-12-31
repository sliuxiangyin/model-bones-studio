# 视口与着色器

极限 DQ 对照查看 `attachment_motion` 的 `failed frames` 和 `over=` 日志。LBS 和保持体积独立判定。Blender 对照入口为 `mat4_to_dquat`、`orthogonalize_m4(axis=1)` 与 `add_weighted_dq_dq`。完整变形矩阵含拉伸，避免在顶点输入上重复缩放。

挂件随动用 `crates/viewport-render/src/backend/validator/tests.rs` 的 `attachment_pose_readback`，复用 `volume.rs` 测试入口 `probe_skin` 对照角色着色器投影前坐标。

带贴图的顶点色由 `loader.rs` 的 `append_node` 相乘，`character.wgsl` 的 `material_sample` 统一颜色和拾取透明覆盖。修改 92 字节顶点布局时同步 `PackedVertex`、`init.rs` 及 `weight_brush.rs` 的布局校验。

画面异常从 draw 查起，资源绑定看 init。拾取比对 camera 和 pick，原生窗口事件转 app。

首查 `crates/viewport-render/src/backend/init.rs` 中的 `new_with_size`。

独立基准（examples 不进入源码索引）：`crates/viewport-render/examples/load_profile.rs` 记录初始化、同设备换模、标准帧回读与指纹；`MBS_LOAD_PROFILE=1` 开启分段日志。

交互基准：`crates/viewport-render/examples/geometry_profile.rs` 使用实体预览、相机变化、完整帧回读；`MBS_SWAP_STRESS=1` 连续换模只等末项。桌面 `MBS_FIRST_FRAME_ONLY=1` 收到首帧后退出且跳过报告写入和自动识别，配合 `MBS_LOAD_PROFILE=1` 区分 present 与回读。

| 文件 | 职责 |
|---|---|
| `crates/viewport-render/src/lib.rs` | 渲染库导出与领域别名 |
| `crates/viewport-render/src/backend.rs` | GPU 上下文、资源状态和后端子模块入口 |
| `crates/viewport-render/src/backend/init.rs` | 设备、管线、纹理和着色器绑定 |
| `crates/viewport-render/src/backend/init/targets.rs` | 渲染目标、深度及部件纹理创建 |
| `crates/viewport-render/src/backend/init/antialias.rs` | 后处理着色器与三种输出格式的抗锯齿管线 |
| `crates/viewport-render/src/backend/init/outline.rs` | 选中部件描边与混合配置 |
| `crates/viewport-render/src/backend/init/picking.rs` | 部件拾取计算管线与回读缓冲 |
| `crates/viewport-render/src/backend/progressive.rs` | 几何首帧占位、后台贴图与形态键、取消及回收，texture_cache 按传入模型路径定位同步和渐进贴图缓存 |
| `crates/viewport-render/src/service/geometry.rs` | 单读取线程、合并连续请求、隔离回执 |
| `crates/viewport-render/src/backend/illumination.rs` | 材质预览按需光照任务、精确分位数、RGBA 上传 |
| `crates/viewport-render/src/backend/shared_color.rs` | 同设备、同尺寸及有序像素相同的底色数组和 mip 共用，弱引用注册，最后一个使用方释放后失效 |
| `crates/viewport-render/src/backend/resources.rs` | 贴图数组、形态键表与八面体骨骼来源行（头/尾顶点、环角、配色）的共享构建 |
| `crates/viewport-render/src/backend/material.rs` | 按图元关联法线、粗糙度、金属度，上传森林环境光和 AgX 表。材质预览在 character.wgsl 计算环境反射和多样本透明覆盖，post.wgsl 计算接触遮蔽。交互材质预览用 MSAA 中间色的 alpha 标识半透明覆盖，fxaa_color 仅在这些像素做局部降噪与三档遮蔽，最终输出恢复不透明 |
| `crates/viewport-render/src/backend/reload.rs` | 同一 GPU 设备上换模型的资源重建、更新定位与预览几何 |
| `crates/viewport-render/src/backend/expression_mesh.rs` | `capture` 共享焊接结果，`sync_expression_mesh` 独立预览绑定组与单项或组合权重，组合按中性基准累加差值，`expression_gpu_restore` 离屏回读镜像、跟踪与中性恢复 |
| `crates/viewport-render/src/backend/draw.rs` | 交互帧绘制、叠加实例和呈现，`region_points` 与 `rest_landmark` 提供离屏取景所用的静止数据 |
| `crates/viewport-render/src/backend/raw.rs` | 离屏原始帧读取 |
| `crates/viewport-render/src/backend/surface.rs` | 子窗口表面配置、缩放与取帧 |
| `crates/viewport-render/src/service/inspection.rs` | 诊断模式、最终权重槽统计、可见主体变形后射线拾取及双模型 GPU 回归 |
| `crates/viewport-render/tests/skin_view.rs` | GPU 模式切换、异常拉伸、材质还原、标注和模型重载回归 |
| `crates/viewport-render/src/backend/partition_view.rs` | `partition_preview` 上传草稿区间、围栏及笔圈，`partition_depth` 按需读取主视口深度 |
| `crates/viewport-render/src/backend/validator.rs` | 手动检测快照、CPU 基准、结果与独立预览 |
| `crates/viewport-render/src/backend/validator/poses.rs` | ARP 多姿态采样与未覆盖项 |
| `crates/viewport-render/src/backend/validator/gpu.rs` | 设备限制、GPU 调度、敏感面 CPU 复核 |
| `crates/viewport-render/src/backend/validator/scan.wgsl` | 蒙皮与逐面变形峰值 |
| `crates/viewport-render/src/backend/validator/diagnosis.rs` | 边长峰值回放、邻接权重突变与衰减、孤立远骨串扰对照及诊断摘要 |
| `crates/viewport-render/src/backend/validator/joint_trial.rs` | 仅测试编译的多姿态邻域联合求解与逐指标退化限制 |
| `crates/viewport-render/src/backend/validator/repair.rs` | 仅测试编译的局部平滑、调和重建与逐姿态退化对照 |
| `crates/viewport-render/src/backend/validator/regional.rs` | 隔离试验，局部候选融合、分组评价与回退 |
| `crates/viewport-render/src/backend/validator/strategies.rs` | Petite A/B/C/D 隔离对照，固定姿态与肩部面集合，D 通过本地 tools/validator_inpaint.py 对 C 快照补全衣物权重 |
| `crates/viewport-render/src/backend/validator/contact.rs` | 三角面横穿及急折判定，测试另含固定肩部区域对照 |
| `crates/viewport-render/src/backend/validator/garments.rs` | 手动报告的衣物与待分类挂件检测，身体 BVH 重拟合、静止相交排除、姿态回放 |
| `crates/viewport-render/src/backend/validator/tests.rs` | 形变指标与隔离 Petite 双后端回归 |
| `crates/viewport-render/src/backend/validator/attachment_motion.rs` | `attachment_native_motion` 对照 Blender 原生修改器与 Studio GPU 的 Auto 挂件逐帧顶点，覆盖多材质重复块、线性蒙皮及保持体积。`ARP_TWIST_CHANNELS=1` 另测 44 帧身体与挂件连续扭转 |
| `crates/viewport-render/src/backend/validator/attachment_motion/alternate_ik.rs` | 读取 `ARP_ALTERNATE_IK=1` 原版变形骨矩阵，对照手脚交替操作时的骨头位置和轴向 |
| `crates/viewport-render/src/backend/volume.rs` | ARP 保持体积的关节旋转、CPU 双四元数变形，与 character.wgsl 同步 |
| `crates/viewport-render/src/backend/volume_gpu.rs` | 仅测试，复用 character.wgsl 回读投影前坐标，与 Blender 保持体积网格逐点比较 |
| `crates/viewport-render/src/backend/full_skin.rs` | ARP 身体超过四项的完整权重行、按场景顶点映射、重绑与笔刷覆盖、Petite GPU 对照 |
| `crates/viewport-render/src/backend/skin_view.rs` | 主体位图、离屏取景临时遮罩与恢复、选骨权重、逐面主导骨与拉伸 GPU 管线 |
| `crates/viewport-render/src/service.rs` | 渲染线程、命令、帧消息、共享骨架与部件源节点编号。`ApplyPartition` 传递候选，`publish_rig` 共享分区标签、主体及设备；`jaw_preview::route` 在渲染快照中切换原骨骼和 FaceIt 回放，`src/ui/panels.rs` 的 `pivot_picker` 通过共享 Pivot 选择预烘焙支点，避免双驱动。backend/draw.rs 隐藏内部槽，`set_auto_jaw_snapshot` 与交互共用 route 和 Pivot::apply。`src/face/shot.rs` 的 jaw_series 启用 MODEL_BONES_AUTO_JAW=1 后输出自动幅度五档图，再设 MODEL_BONES_JAW_SLIDER=1 可从 jawOpen 权重输入对照控制器。面板经 Preview::pivot_for 按槽位显示自动选择，并提示控制器优先。`backend/sculpt.rs` 的 `sync_sculpt` 消费幅度变更并重建形态缓冲，完整槽名不变则保留权重。MODEL_BONES_JAW_RANGE 可验证 100/120/140/160 档 |
| `crates/viewport-render/src/service/brush_batch.rs` | 单帧笔刷请求、权重发布和光标刷新 |
| `crates/viewport-render/src/service/publication.rs` | 绑定与标注状态发布 |
| `crates/viewport-render/src/camera.rs` | 轴向正交 / 自由透视相机矩阵和屏幕投影 |
| `crates/viewport-render/src/gizmo.rs` | 方向轴布局、缩放、命中几何与 `ViewGizmoState` 共享状态 |
| `crates/viewport-render/src/overlay.rs` | 八面体骨骼叠加配色（侧别、选中、遮挡） |
| `crates/viewport-render/src/character.wgsl` | 实际人物顶点蒙皮、形态键与像素着色，按 init 引用定位 |
| `crates/viewport-render/src/post.wgsl` | 后处理与 FXAA 抗锯齿 |
| `crates/viewport-render/src/bone_octa.wgsl` | 八面体骨骼叠加：逐骨实例化 8 个三角面，关节矩阵变形、平面明暗、深度变暗与选中/隐藏过滤 |
| `crates/viewport-render/src/pick.wgsl` | 组件 ID 掩码采样与拾取 |
| `crates/viewport-render/src/mip.wgsl` | 贴图降采样 |
| `crates/viewport-render/src/viewport.wgsl` | 旋转预览着色器，当前 init 未直接引用 |
| `crates/viewport-render/src/backend/text.rs` | FXAA 后 2D 中文文字与半透明面板浮层：`set_overlay_text`、`MODEL_BONES_VIEWPORT_TEXT`、`MODEL_BONES_CJK_FONT`、wgpu_text 字体图集 |
| `crates/viewport-render/src/text_panel.wgsl` | 文字浮层背后的半透明圆角面板着色器 |
| `crates/viewport-render/src/backend/gizmo_overlay.rs` | FXAA 后 wgpu 坐标轴浮层：透明背景、SDF 管线/实例缓冲/wgpu_text 标签，`set_view_gizmo` 与 `ViewGizmoState` |
| `crates/viewport-render/src/backend/gizmo_overlay_shapes.rs` | 坐标轴几何与配色：圆盘/轴线/端点实例、HSL lighten、标签布局与配色辅助 |
| `crates/viewport-render/src/gizmo_overlay.wgsl` | 坐标轴圆盘、圆头线段和圆点的 SDF 着色器 |
示例（不进入源码索引）：`crates/viewport-render/examples/text_overlay.rs` 文字浮层验证出图，默认写 `artifacts/text-overlay-check.png`；`crates/viewport-render/examples/view_gizmo.rs` 坐标轴浮层验证出图，默认写 `artifacts/gizmo-overlay-check.png`；`crates/viewport-render/examples/bone_octa.rs` 八面体骨骼叠加验证出图，默认写 `artifacts/bone-octa-check.png`。
