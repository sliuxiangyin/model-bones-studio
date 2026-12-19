# 按任务选项目

只看命中的项目。表格前两列也是共享索引的注册表，项目名对应 prototype 下的直接子目录。rust 使用符号索引，docs 只校验文件导航。新增原型按相同格式登记。

| 项目 | 类型 | 关键词 | 工作入口 |
|---|---|---|---|
| `gpui_viewport_check` | rust | GLB 导入导出、骨架与蒙皮权重、形态键与修形、面部几何与闭眼、手部关节与手指、姿态控制器、标注与重算、GPUI 视口与界面、命令行启动 | [视口](../prototype/gpui_viewport_check/AGENTS.md) |
| `turn_manager` | rust | 对话、打断、麦克风、ASR、VAD、LLM、语音调试器 | [语音](../prototype/turn_manager/AGENTS.md) |
| `motion_capture` | rust | 摄像头实时画面、每帧人体/手/脸检测输出、MediaPipe 任务启停 | [捕捉](../prototype/motion_capture/AGENTS.md) |
| `mediapipe_probe` | rust | 单图 FaceLandmarker 探针、模型加载验证 | [探针](../prototype/mediapipe_probe/AGENTS.md) |
| `ui-design` | docs | HTML 设计稿、布局、样式参考 | [设计](../prototype/ui-design/AGENTS.md) |

## 同名领域归属

下列说法会同时命中多个项目，按本表判别后再动手：

| 说法 | 属于 | 不属于 |
|---|---|---|
| 姿态 | gpui_viewport_check：姿态控制器、骨骼姿态与 IK | motion_capture：每帧姿态检测结果 |
| 人脸、面部 | gpui_viewport_check：面部几何、闭眼、头壳与权重 | motion_capture：每帧人脸检测框与地标 |
| 手、手指 | gpui_viewport_check：手部关节、握拳、手部权重 | motion_capture：每帧手部检测点 |
| 标注、地标 | gpui_viewport_check：视口内标注、拖拽与重算落盘 | mediapipe_probe：单图 FaceLandmarker 验证 |
| GLB、权重 | gpui_viewport_check：模型导入导出与蒙皮权重 | motion_capture：不处理模型资产 |

修改索引本身直接查 tools/ai-index/src，项目选择在 projects.rs，解析在 symbols.rs，缓存与查询在 main.rs，文档校验在 docs.rs。跨项目任务逐个指定项目，避免混用同名入口。
