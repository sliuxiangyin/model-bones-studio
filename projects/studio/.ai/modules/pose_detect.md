# 人体姿态检测

MediaPipe 检测失败先查 detect 与 FFI，取景看 shot，索引对应看 mapping。检测结果只是候选，可靠性校验在 sanity；自动识别的编排看 auto 与 face。

首查 `src/pose_detect/pipeline.rs` 中的 `detect_pose`。候选点构造看 candidates，校验看 sanity。ARP 身体移植 1.7 的 MediaPipe → ARP 标记 → 变形骨接线看 arp_rig 与 arp_rig_media，命令行 `--arp-rig` 见 arp_rig_cli，原版对照数据导出看 arp_rig_dump。

| 文件 | 职责 |
|---|---|
| `src/pose_detect/mod.rs` | 模块声明 |
| `src/pose_detect/mediapipe_ffi.rs` | MediaPipe PoseLandmarker 的 v0.10.35 C API 绑定（compile-time assert 锁布局） |
| `src/pose_detect/detect.rs` | RGBA 帧 → 人体 landmark（图像坐标 + 米制 world landmark） |
| `src/pose_detect/shot.rs` | 全身离屏取景：只画主体身体，按包围盒构图，输出颜色/深度/相机矩阵 |
| `src/pose_detect/mapping.rs` | MediaPipe 33 点索引表、语义名与 SHA 直连表 |
| `src/pose_detect/backproject.rs` | 图像 landmark → SHA 空间点（深度缓冲反投影） |
| `src/pose_detect/candidates.rs` | 一次检测 → SHA 26 个必需地标的候选点 |
| `src/pose_detect/sanity.rs` | 人体合理性校验：必要点、单调性、左右对称、可见度 |
| `src/pose_detect/pipeline.rs` | 取景 → 检测 → 粗分区复核候选 → 报告；视口自动识别与 `--detect-pose` 共用 |
| `src/pose_detect/auto.rs` | 身体自动识别全链：取景 → 检测 → 回投影 → 校验 → 几何居中 → 写回 sidecar |
| `src/pose_detect/face.rs` | 面部自动识别：Face Landmarker → FaceIt 72 地标 → 回填 jaw/eye 身体候选 → 骨网/权重/形态键 |
| `src/pose_detect/arp_rig.rs` | ARP 1.7 应用检测接线：`ArpRigSettings`/`ArpRigOptions`/`ArpRigOutcome`，`detect_rig`（取景 → MediaPipe → 回投影 → 标记 → 网格自动检测 → 参考骨 → 变形骨）、`build_from_input` 与直接收手动标记的 `build_from_manual_markers`；错误映射 `auto_detect_hint`/`pipeline_hint` 与 `format_report` |
| `src/pose_detect/arp_rig_media.rs` | 检测结果转 `PoseInput`：Pose 33 点深度回投影与低可见度记录、双手 21 点（优先手部侧车，缺失侧按需特写检测）、FaceIt 下巴锚点（标定后 `chin_center` 优先、`chin_bottom` 回退） |
| `src/pose_detect/arp_rig_cli.rs` | `--arp-rig` 参数解析、校验与无头运行（`--dump <json>` 写对照数据） |
| `src/pose_detect/arp_rig_dump.rs` | `--arp-rig --dump <json>` 数据导出：Pose/手部/下巴输入、手动/自动标记、网格顶点/三角形、`foot_dir`、变形骨 rest |
| `src/pose_detect/arp_rig_tests.rs` | ARP 检测接线测试：默认设置、合成帧回投影、`auto_detect_fixture` 全链对照、错误提示、CLI 参数 |
