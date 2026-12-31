# 应用状态与输入

拖拽、滚轮先看 controls，原生子窗口漏事件再查 native_viewport。按钮外观转 ui，姿态手势转 pose。

首查 `src/app/controls.rs` 中的 `viewport_mouse_up_at`。

| 文件 | 职责 |
|---|---|
| `src/app.rs` | StudioPrototype 共享状态和骨骼树遍历，初始化查 startup，选择查 selection，相机查 camera，拾取查 picking |
| `src/app/camera.rs` | 相机、视图快捷键与视口尺寸同步 |
| `src/app/picking.rs` | 视口像素映射、对象与骨骼拾取 |
| `src/app/selection.rs` | 对象树、形态键与选中项同步 |
| `src/app/startup.rs` | 应用初始化及窗口状态构造 |
| `src/app/modes.rs` | 编辑、姿态、标注模式切换，草稿挂起恢复与双入口 Tab 快捷键 |
| `src/app/history.rs` | 双入口撤销重做，标注、姿态、形态键与权重历史 |
| `src/app/controls.rs` | 视口按下、移动、释放与滚轮分发，区分修形、分区围栏与笔刷、权重涂抹和普通操作 |
| `src/app/native_viewport.rs` | Windows 子窗口、GPU 就绪唤醒、事件队列、布局和遮挡区域 |
| `src/app/model_dialog.rs` | Windows 独立进程 GLB 文件对话框、单行回执、取消与断连释放、路径校验 |
| `src/app/model_open.rs` | 系统选框、自动打开、`prepare_partition` 手动校正入口、`request_binding` 提交分区候选，`recalculate_binding` 独立重算，`poll_model_open` 仅在 `NeedsPartition` 错误时打开分区 |
| `src/app/visibility.rs` | 对象显隐与独显快照恢复，含回归测试 |
| `src/app/parts.rs` | 按 GLB 节点聚合标注对象，改派展开到各分段，校验模型路径并保存 |
| `src/app/regions.rs` | 身体区域显隐、独显快照和临时高亮请求 |
| `src/app/weight_brush.rs` | Ctrl + 左键、变形骨校验、按编号结算、取消回滚、逐笔撤销恢复与清除确认 |
| `src/app/weight_brush_tests.rs` | 连笔与异步回传、取消、空笔、清除、保存标记及模型切换回归 |
| `src/app/weight_save.rs` | 逐笔增量、磁盘基线与保存队列（写模型旁的 .weights.json） |
