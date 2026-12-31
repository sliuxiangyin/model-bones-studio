# 手部关节

检测失败看 landmarker，点落在表面看 hand_fit，握拳拉伸看 finger。骨段定义转 skeleton。

首查 `crates/model-core/src/loader/hand_fit.rs` 中的 `center_joints`。

| 文件 | 职责 |
|---|---|
| `src/hand/capture.rs` | 正式分区标签裁剪单手（腕缝保留短前臂袖口）、特写常驻 worker 复用离屏渲染器、分区腕掌定位、单侧失败复核、手背取景和同帧回投 |
| `src/hand/mod.rs` | 宿主手部检测与烘焙入口 |
| `src/hand/landmarker.rs` | MediaPipe 手部动态库加载及 FFI |
| `src/hand/bake.rs` | 手背离屏检测、深度回投影与关节缓存。默认手部模型多视角未命中的侧别复用 `capture::automatic_with_renderer`，自定义 task 仍使用指定模型 |
| `src/hand/geometry.rs` | 手掌主轴、指链贴合度与取景机位换算 |
| `crates/model-core/src/hand/mod.rs` | 纯数据手部模块入口 |
| `crates/model-core/src/hand/landmark.rs` | 手部检测点数据类型 |
| `crates/model-core/src/hand/bones.rs` | 手部关节几何与伴随文件读写 |
| `crates/model-core/src/loader/hand_fit.rs` | 将表面点移向手指内部 |
| `crates/model-core/src/loader/hand_tests.rs` | 厚度、邻指接触与居中回归 |
| `crates/model-core/src/rig/pose/finger.rs` | 握拳、对掌、手指姿态和拉伸诊断 |
