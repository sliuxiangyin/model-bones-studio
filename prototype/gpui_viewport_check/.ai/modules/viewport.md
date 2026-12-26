# 视口与着色器

画面异常从 draw 查起，资源绑定看 init。拾取比对 camera 和 pick，原生窗口事件转 app。

首查 `crates/viewport-render/src/backend/init.rs` 中的 `new_with_size`。

独立基准（examples 不进入源码索引）：`crates/viewport-render/examples/load_profile.rs` 记录初始化、同设备换模、标准帧回读与指纹；`MBS_LOAD_PROFILE=1` 开启分段日志。

交互基准：`crates/viewport-render/examples/geometry_profile.rs` 使用实体预览、相机变化、完整帧回读；`MBS_SWAP_STRESS=1` 连续换模只等末项。桌面 `MBS_FIRST_FRAME_ONLY=1` 收到首帧后退出且跳过报告写入和自动识别，配合 `MBS_LOAD_PROFILE=1` 区分 present 与回读。

| 文件 | 职责 |
|---|---|
| `crates/viewport-render/src/lib.rs` | 渲染库导出与领域别名 |
| `crates/viewport-render/src/backend.rs` | GPU 上下文、资源状态和后端子模块入口 |
| `crates/viewport-render/src/backend/init.rs` | 设备、管线、纹理和着色器绑定 |
| `crates/viewport-render/src/backend/progressive.rs` | 几何首帧占位、后台贴图与形态键、取消及回收 |
| `crates/viewport-render/src/service/geometry.rs` | 单读取线程、合并连续请求、隔离回执 |
| `crates/viewport-render/src/backend/illumination.rs` | 材质预览按需光照任务、精确分位数、RGBA 上传 |
| `crates/viewport-render/src/backend/resources.rs` | 贴图数组、形态键表与骨架叠加行的共享构建 |
| `crates/viewport-render/src/backend/reload.rs` | 同一 GPU 设备上换模型的资源重建、更新定位与预览几何 |
| `crates/viewport-render/src/backend/expression_mesh.rs` | `capture` 共享焊接结果，`sync_expression_mesh` 独立预览绑定组与单项或组合权重，组合按中性基准累加差值，`expression_gpu_restore` 离屏回读镜像、跟踪与中性恢复 |
| `crates/viewport-render/src/backend/draw.rs` | 交互帧绘制、叠加实例和呈现，`region_points` 与 `rest_landmark` 提供离屏取景所用的静止数据 |
| `crates/viewport-render/src/backend/raw.rs` | 离屏原始帧读取 |
| `crates/viewport-render/src/backend/surface.rs` | 子窗口表面配置、缩放与取帧 |
| `crates/viewport-render/src/service/inspection.rs` | 诊断模式、最终权重槽统计、可见主体变形后射线拾取及双模型 GPU 回归 |
| `crates/viewport-render/tests/skin_view.rs` | GPU 模式切换、异常拉伸、材质还原、标注和模型重载回归 |
| `crates/viewport-render/src/backend/partition_view.rs` | `partition_preview` 上传草稿区间、围栏及笔圈，`partition_depth` 按需读取主视口深度 |
| `crates/viewport-render/src/backend/skin_view.rs` | 主体位图、离屏取景临时遮罩与恢复、选骨权重、逐面主导骨与拉伸 GPU 管线 |
| `crates/viewport-render/src/service.rs` | 渲染线程、命令、帧消息、共享骨架与部件源节点编号。`ApplyPartition` 传递候选，`publish_rig` 共享分区标签、主体及设备；`jaw_preview::route` 在渲染快照中切换原骨骼和 FaceIt 回放，`src/ui/panels.rs` 的 `pivot_picker` 通过共享 Pivot 选择预烘焙支点，避免双驱动。backend/draw.rs 隐藏内部槽，`set_auto_jaw_snapshot` 与交互共用 route 和 Pivot::apply。`src/face/shot.rs` 的 jaw_series 启用 MODEL_BONES_AUTO_JAW=1 后输出自动幅度五档图，再设 MODEL_BONES_JAW_SLIDER=1 可从 jawOpen 权重输入对照控制器。面板经 Preview::pivot_for 按槽位显示自动选择，并提示控制器优先。`backend/sculpt.rs` 的 `sync_sculpt` 消费幅度变更并重建形态缓冲，完整槽名不变则保留权重。MODEL_BONES_JAW_RANGE 可验证 100/120/140/160 档 |
| `crates/viewport-render/src/camera.rs` | 轴向正交 / 自由透视相机矩阵和屏幕投影 |
| `crates/viewport-render/src/gizmo.rs` | 方向轴布局、缩放与命中几何 |
| `crates/viewport-render/src/overlay.rs` | 骨骼和地标的叠加颜色与锚点 |
| `crates/viewport-render/src/character.wgsl` | 实际人物顶点蒙皮、形态键与像素着色，按 init 引用定位 |
| `crates/viewport-render/src/post.wgsl` | 后处理与 FXAA 抗锯齿 |
| `crates/viewport-render/src/overlay_compute.wgsl` | GPU 叠加投影计算 |
| `crates/viewport-render/src/pick.wgsl` | 组件 ID 掩码采样与拾取 |
| `crates/viewport-render/src/mip.wgsl` | 贴图降采样 |
| `crates/viewport-render/src/viewport.wgsl` | 旋转预览着色器，当前 init 未直接引用 |
