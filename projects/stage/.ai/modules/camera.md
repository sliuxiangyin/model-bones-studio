# 相机与取景

首查 `src/camera/preset.rs` 中的 `CameraPreset`（`validate_camera_preset` / `interpret_cameras`）；姿态插值在 `src/camera/pose.rs`，输出画幅在 `src/camera/output.rs`，取景与投影求值在 `src/camera/mod.rs` 的 `camera_from_preset` / `frame_bounds`。

| 文件 | 职责 |
|---|---|
| `src/camera/mod.rs` | `Camera` 视图/投影矩阵与合法性校验、右手透视深度 0..1、垂直 FOV 以度保存；`camera_from_preset`（有 `rotation` 时以四元数为准，否则由 position/target 推导；缺失 near/far 由会话按场景自动裁剪范围覆盖）与 `frame_bounds`（按包围盒取景，空包围盒按单位盒）；`default_view_direction` |
| `src/camera/preset.rs` | `OutputAspect`（16:9 / 9:16 精确整数比）、`CameraMode`（free/orbit/fixed/target，旧条目缺省 free）、`CameraPreset` 字段（id/position/target/可选 rotation/fov_y/成对 near-far/可选 aspect/mode/target_object/transition_secs）与 `CameraConfig`；`interpret_cameras` 校验数组、ID 非空唯一、默认机位引用闭合，`validate_camera_preset` 校验 FOV∈(0,180)、position≠target、rotation 有限非零、near>0 且 far>near、target 模式需 target_object、transition≥0 有限；`preset_to_json` / `append_camera_entry` / `replace_camera_entry` / `remove_camera_entry` / `default_camera_json` 保留未知额外字段与旧四键最小格式 |
| `src/camera/pose.rs` | `CameraPose`（位置、世界朝向四元数、fov_y、near、far、目标锚点距离）；`from_camera` / `to_camera(aspect)`；`slerp_shortest` 统一半球后球面插值（近重合退化为归一线性），`interpolate_pose` 对位置、FOV、near/far 与目标距离线性插值、旋转走最短弧 |
| `src/camera/output.rs` | `PixelRect`：`full`、`fit_aspect` 按 16:9 / 9:16 精确整数倍取最大居中内框、`is_full` 与 `contains` 供渲染排版、拾取与手柄裁剪使用；letterbox 合成在渲染层 `compose_frame_in_rect` |

垂直视场角用度保存，数学调用处转弧度；投影为右手透视、深度范围 0..1，与 wgpu 一致。机位预设只描述作者配置，运行模式的临时姿态、过渡、观察模式与输出画幅由编辑会话持有，不写入场景或覆盖默认机位；相机模块不依赖 GPU、存储或界面。A63 的近裁面净空与连续路径检测在编辑层 `session/avoidance.rs` 调用空间模块的 `pose_hits`/`check_path`，相机模块本身不依赖场景几何；R2 的区间保守覆盖按 `CameraPose` 的位置、朝向最短弧、FOV、near/far 与目标距离插值构造上界，真实相交与保守判定都安全切镜而不生成中间穿墙帧。

P7（A71）：宿主本地时间采样与自动昼夜求值完全不进入相机、`CameraPose` 或过渡插值；过渡进度只由显式单调 `delta_secs`（界面 `Instant` 计时）推进，墙钟跨午夜/时区变化/系统回拨/休眠恢复不会改变静态机位或当前过渡姿态/进度，也不会产生非有限或退化矩阵（`tests/p7_time_camera.rs` 对照注入前后的视图/投影矩阵、行列式与投影深度列）。