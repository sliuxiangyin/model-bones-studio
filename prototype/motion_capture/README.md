# motion_capture

独立的 MediaPipe 实时人体动作 / 手势 / 表情检测 crate，为后续模型提供结构化“指导动作”信号。
不依赖也不修改 `../gpui_viewport_check`，自带 `runtime/`（DLL + 模型）与构建产物。

## 能力

| 任务 | 模型 | 输出 |
| --- | --- | --- |
| 人体姿态 | `pose_landmarker_lite.task` | 33 个归一化 landmark + 33 个世界坐标（米） |
| 手部 | `hand_landmarker.task` | 每手 21 个 landmark + 世界坐标 + 左右手置信度（最多 2 手） |
| 面部表情 | `face_landmarker.task` | 478 个 landmark + 52 个表情 blendshape（`eyeBlinkLeft`、`jawOpen` 等） |

所有任务以 MediaPipe VIDEO 模式运行，时间戳单调递增，支持跨帧跟踪。

## 运行

```powershell
cd prototype/motion_capture
cargo run --release

# 单张图片（自检）
cargo run --release -- --image ..\..\assets\characters\face_probe_out\rust_face_front.png

# 列摄像头
cargo run --release -- --list

# 摄像头 15 秒，写 NDJSON
cargo run --release -- --max-seconds 15 --output capture.ndjson
```

## 姿态预览窗口

```powershell
cargo run --release -- --view                 # 打开原生 Win32 窗口：摄像头画面 + 骨架叠加
cargo run --release -- --view --output capture.ndjson   # 预览同时录制每帧 JSON
```

- 实时叠加：人体姿态（绿线 + 黄色关节）、手部（左手橙 / 右手青）、面部（粉色轮廓 + 478 点），默认画面镜像。
- 窗口快捷键：`P` 开关姿态、`H` 开关手部、`F` 开关面部、`M` 开关镜像、`Esc` 退出（关闭按钮同样退出）。
- 顶部 HUD 显示 FPS、推理耗时、各类检测数量与各开关状态；关闭某项检测会同时释放对应模型，推理更快。
- 仅在 Windows 且启用 `camera` feature 时可用；窗口为纯 Win32 GDI 软件渲染，不依赖 gpui-kit。

## 输出

stdout（或 `--output` 文件）每帧一行紧凑 JSON：`timestamp_ms`、`width`、`height`、`poses`、`hands`、`faces`。
进度与错误只写 stderr。局域网/管道消费示例：

```powershell
cargo run --release -- --quiet | python downstream_consumer.py
```

## 作为库使用

```rust
use motion_capture::{Detector, DetectorConfig};

let mut detector = Detector::new(DetectorConfig::from_bundled_models()?)?;
let frame = detector.detect(&rgba_bytes, width, height, timestamp_ms)?;
// frame: FrameResult（serde Serialize/Deserialize）
```

## 资源解析

`MOTION_CAPTURE_ROOT` 可显式指定 crate 根目录；否则从 cwd / 可执行文件向上查找
`runtime/mediapipe/libmediapipe.dll` 与 `runtime/models/*.task`。`MEDIAPIPE_LIB` 可覆盖 DLL 路径。
模型来自 MediaPipe 官方发布（v0.10.35 运行时 ABI）。
