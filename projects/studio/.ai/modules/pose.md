# 姿态控制

身体与 FaceIt 表情叠加查 `crates/model-core/src/export/arp_faceit_joint.rs`。测试从隔离工程载入表情，套用 ARP 重心、胸、颈、头姿态，核对头子树各顶点只跟随一次。测试不写出 GLB。

ARP 姿态模式首次进入及全部复位使用 `arp_ik.rs::reset_arp_controls` 求值中立 IK，常规绑定静止状态仍使用 `PoseState::rest`。`ARP_BLEND_EVALUATE_NEUTRAL=1` 在混合回放中走同一入口。

连续 IK/FK 面板查 `src/ui/panels/pose/fk.rs`，状态入口为 `limb_mode.rs` 的 `set_arp_fk_influence`、`edit_arp_ik`，独立输入求解查 `controllers/arp_ik/blend.rs` 的 `PoseState::solve_arp_limb_blend`。`controllers/arp_ik/blend/replay.rs` 检查骨骼头尾、轴向、IK 目标与线性顶点，原版采样查 `tools/arp_limb_blend_probe.py`，GPU 回放查 `attachment_motion.rs::arp_limb_blend_gpu`。

FK 长度与脚趾 XYZ 查 `sync_fk_length_slider`、`sync_fk_toe_sliders` 和应用层 `set_selected_fk_length`、`set_selected_fk_toes`。`limb_mode.rs` 按侧保存 FK 长度及局部脚趾角度，混合档使用同一 FK 通道复算。

双向姿势匹配查 `limb_mode.rs` 的 `match_arp_fk`、`match_arp_ik`、`matched_pole`，面板入口 `match_selected_limb`。`ARP_SNAP_CAPTURE` 用于 `arp_full_body_replay` 的原版三段局部矩阵、长度和变形骨复验。`attachment_native_motion` 分别用 `ARP_MATCH_FK` 或 `ARP_MATCH_IK` 比对两种蒙皮。

FK 关节旋转与整体缩放组合查 `solve_arp_limb` 和 `unscaled_ik_target`。`attachment_native_motion` 同时设 `ARP_FK_CHANNELS=1` 和 `ARP_TRAJECTORY=1`，逐顶点检查原版四肢多轴与模式往返。

全局 `c_traj` 与重心的独立旋转、缩放、复位查 `arp_ik.rs` 的 `trajectory`、`set_arp_root_scale`、`rotate_arp_root_local` 与 `unscaled_ik_target`。组合回放查 `attachment_native_motion` 的 `ARP_TRAJECTORY`。

脚 IK 面板查 `selected_foot_channels`、`set_selected_foot_cursor` 和 `set_selected_toe_rotation`。`arp::foot_roll::from_rig` 在拟合后生成支点，`RuntimeSummary::foot_rolls` 经 `RigBind` 发布。`arp_foot.rs` 的 `change_arp_foot_cursor`、`change_arp_toe_rotation` 和 `solve_cursor_target` 保持控制目标、滚动与脚趾局部 XYZ 旋转独立。

交互查应用层，控制器定义和命中查领域层，画错查后端。手指弯曲转 hand。

首查 `crates/model-core/src/rig/pose/controllers.rs` 中的 `controller_by_id`。IK 控制框、命中和拖动起点查 `PoseState::control_anchor`。手脚 IK 长度及自动拉伸查 `src/ui/panels/pose.rs` 的 `sync_ik_sliders`、`src/app/pose_controls.rs` 的 `set_selected_ik_stretch`，求解及独立复位查 `controllers/arp_ik/stretch.rs` 的 `change_arp_stretch`、`reset_arp_ik`。

原生视口拖动事件经 `native_viewport.rs` child HWND 的 `ModelBonesStudioViewport` 进入 `controls.rs`，释放时查 `pose_pointer_up(position)` 的最终重算。
直接拖动中断查 `src/app/startup.rs` 的窗口激活和捕获事件分发，以及 `src/app/pose_controls/pointer.rs` 的 `interrupt_pose_drag`。键盘启动的 G/R/S 不依赖鼠标捕获。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/rig/pose/controllers/limb_mode.rs` | 默认人形四肢 IK/FK 比例、按侧保存 IK 目标与 FK 局部三段角度、端点切换与匹配 |
| `crates/model-core/src/rig/pose/controllers/arp_ik/stretch.rs` | 手脚 IK 拉伸长度、自动拉伸影响值、目标保持与分通道复位。`change_arp_ik_twist` 调节上臂和大腿扭转，`state.rs` 单独保存上臂控制骨 Y 偏移。应用层入口 `selected_ik_channels` 和 `set_selected_ik_twist` |
| `crates/model-core/src/rig/pose/controllers/arp_independent.rs` | 独立绑定 LBS 对照与保持体积 191 帧采样，`ARP_IK_GRID=1` 扩展至 239 帧，详见 [ARP](arp.md) |
| `crates/model-core/src/rig/pose/controllers/arp_finger.rs` | 默认指节 XYZ FK、拇指对掌、抓握和缩放驱动、指节与四肢原版回放 |
| `crates/model-core/tests/probe_arm_joints.rs` | 旧手臂探针占位，未注册测试 |
| `crates/model-core/tests/probe_edit_hand.rs` | 旧编辑探针占位，未注册测试 |
| `crates/model-core/tests/probe_finger_follow.rs` | 旧手指探针占位，未注册测试 |
| `src/probe_overlay_tests.rs` | 旧覆盖层探针占位，未注册测试 |
| `src/app/pose_controls.rs` | 姿态交互、角度输入与控制器操作 |
| `src/app/pose_controls/keyboard.rs` | 姿态快捷键与重置 |
| `src/app/pose_controls/pointer.rs` | 姿态拖动与模态操作 |
| `crates/model-core/src/rig/pose.rs` | 姿态子模块与探针调度 |
| `crates/model-core/src/rig/pose/state.rs` | 姿态状态、绑定矩阵、关节求值和 CPU 蒙皮 |
| `crates/model-core/src/rig/pose/controllers.rs` | 控制器定义、分组、屏幕布局和命中 |
| `crates/model-core/src/rig/pose/controllers/hit.rs` | 弧线、控制器与操作轴命中判定 |
| `crates/model-core/src/rig/pose/controllers/arp_foot.rs` | ARP 默认脚 IK 局部位移与旋转、脚掌侧翻、脚跟和前掌支点、脚趾旋转与膝极点分离求值（solve_arp_foot_ik） |
| `crates/model-core/src/rig/pose/controllers/arp_ik.rs` | ARP 默认双段 IK、`bend_direction` 静止 X 轴极向校正、肩部跟踪、上臂与大腿扭转驱动、变形骨旋转及扭转回放输入 |
| `crates/model-core/src/rig/pose/controllers/arp_ik/blend.rs` | 独立 IK/FK 控制输入和默认四肢连续混合求解 |
| `crates/model-core/src/rig/pose/controllers/arp_ik/blend/replay.rs` | 原版连续 IK/FK 姿态、控制目标、骨轴与线性顶点的回放及 GPU 骨矩阵采集 |
| `crates/model-core/src/rig/pose/controllers/tests.rs` | 姿态控制器回归测试，含原版 ARP 四肢平移矩阵对照 |
| `crates/model-core/src/rig/pose/body_probes.rs` | 身体姿态语义探针 |
| `crates/viewport-render/src/backend/controllers.rs` | 控制器叠加绘制实例装配 |
