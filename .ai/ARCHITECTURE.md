# 工作区边界

各原型独立构建。根目录只共享导航、Rust 规范和 tools/ai-index。不要为索引合并 Cargo 工作区或锁文件。

- gpui_viewport_check 负责模型、骨架、视口交互和绘制。UI 参考稿按需查看 ui-design，改设计稿不会同步 Rust 界面。
- motion_capture 采集实时画面并产生结构化检测结果。mediapipe_probe 用单图验证 FaceLandmarker。视口中自动标注的入口仍在视口项目。不要根据相同的 MediaPipe 名称推断三者运行时相连。
- turn_manager 负责音频、识别和对话决策。debugger 是依赖父库的独立 Cargo 包，导航和索引随 turn_manager 管理。

全局项目表负责选目录。模块地图记录职责。符号由本地缓存生成。交接按项目和任务分开。

仓库文档按层取用：根目录 `STATUS.md` 是功能状态唯一事实源，`TODO-实施计划.md` 是执行档案；`规范/` 是冻结契约，`蓝图/` 是未完成方案，`归档/` 是已完成追溯，`决策记录/` 说明取舍理由。分层原则见 ADR-006，根目录收敛见 ADR-007。
