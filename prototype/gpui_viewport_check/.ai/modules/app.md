# 应用状态与输入

拖拽、滚轮先看 controls，原生子窗口漏事件再查 native_viewport。按钮外观转 ui，姿态手势转 pose。

首查 `src/app/controls.rs` 中的 `viewport_mouse_up_at`。

| 文件 | 职责 |
|---|---|
| `src/app.rs` | StudioPrototype 共享状态、对象选择、相机操作和拾取协调 |
| `src/app/modes.rs` | 编辑、姿态、标注模式切换，草稿挂起恢复与双入口 Tab 快捷键 |
| `src/app/history.rs` | 双入口撤销重做，标注、姿态与形态键历史 |
| `src/app/controls.rs` | 视口按下、移动、释放与滚轮分发，区分修形和普通操作 |
| `src/app/native_viewport.rs` | Windows 子窗口、GPU 就绪唤醒、事件队列、布局和遮挡区域 |
| `src/app/model_dialog.rs` | Windows 独立进程 GLB 文件对话框、单行回执、取消与断连释放、路径校验 |
| `src/app/model_open.rs` | 系统选框调度、应用内回退、连续打开与过期回执隔离、后台阶段提示与模型状态重置 |
| `src/app/visibility.rs` | 对象显隐与独显快照恢复，含回归测试 |
| `src/app/parts.rs` | 按 GLB 节点聚合标注对象，改派展开到各分段，校验模型路径并保存 |
