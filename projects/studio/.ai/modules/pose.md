# 姿态控制

交互查应用层，控制器定义和命中查领域层，画错查后端。手指弯曲转 hand。

首查 `crates/model-core/src/rig/pose/controllers.rs` 中的 `controller_by_id`。

| 文件 | 职责 |
|---|---|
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
| `crates/model-core/src/rig/pose/controllers/arp_ik.rs` | ARP 默认双段 IK 平移的肩部跟踪、扭转和变形骨旋转 |
| `crates/model-core/src/rig/pose/controllers/tests.rs` | 姿态控制器回归测试，含原版 ARP 四肢平移矩阵对照 |
| `crates/model-core/src/rig/pose/body_probes.rs` | 身体姿态语义探针 |
| `crates/viewport-render/src/backend/controllers.rs` | 控制器叠加绘制实例装配 |
