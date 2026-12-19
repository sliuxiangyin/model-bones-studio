# 标注与重算

点位拖动从 app 查起，覆盖层看后端，保存与重算看 regen。视口抽屉与原生裁切共用 drawer_rect。

首查 `src/app/annotations.rs` 中的 `annotation_state`。

| 文件 | 职责 |
|---|---|
| `src/app/annotations.rs` | 标注选择、射线求交和状态同步 |
| `src/ui/annotation_window.rs` | 视口右侧可收起的标注面板 |
| `src/face/annotate.rs` | 面部自动检测与地标回投影 |
| `src/regen.rs` | 编辑标注落盘和下游数据重算 |
| `src/annotation_tests.rs` | 真实资源标注、GPU 与保存集成测试 |
| `crates/model-core/src/loader/hand_markers.rs` | 双手关节标注、手部缓存缺失时保留已编辑点 |
| `crates/model-core/src/annotation.rs` | 身体和面部统一可编辑标注数据 |
| `crates/viewport-render/src/backend/annotations.rs` | 标注点叠加与渲染端编辑状态 |
