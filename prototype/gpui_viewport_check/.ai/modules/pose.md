# 姿态控制

交互查应用层，控制器定义和命中查领域层，画错查后端。手指弯曲转 hand。

首查 `crates/model-core/src/rig/pose/controllers.rs` 中的 `controller_by_id`。

| 文件 | 职责 |
|---|---|
| `src/app/pose_controls.rs` | 姿态交互、角度输入与控制器操作 |
| `crates/model-core/src/rig/pose.rs` | 姿态子模块与探针调度 |
| `crates/model-core/src/rig/pose/state.rs` | 姿态状态、绑定矩阵、关节求值和 CPU 蒙皮 |
| `crates/model-core/src/rig/pose/controllers.rs` | 控制器定义、分组、屏幕布局和命中 |
| `crates/model-core/src/rig/pose/body_probes.rs` | 身体姿态语义探针 |
| `crates/viewport-render/src/backend/controllers.rs` | 控制器叠加绘制实例装配 |
