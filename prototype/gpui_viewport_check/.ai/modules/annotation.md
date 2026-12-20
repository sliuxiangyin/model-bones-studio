# 标注与重算

点位拖动从 app 查起，覆盖层看后端，保存与重算看 regen。视口抽屉与原生裁切共用 drawer_rect。

首查 `src/app/annotations.rs` 中的 `annotation_state`。
| `src/app/detection_draft.rs` | 分组预览、单侧候选合并和指骨权重状态 |
| `src/app/hand_editor.rs` | 单手取景会话、框选和逐点补录 |
| `src/ui/hand_editor.rs` | 抽屉内局部图、框选及点位预览 |
| `src/app/auto_detect.rs` | 启动补缺和抽屉内三项独立识别调度 |

| 文件 | 职责 |
|---|---|
| `src/app/annotations.rs` | 标注选择、射线求交和状态同步 |
| `src/app/annotations/session.rs` | 保存更新基线、取消还原基线、显式退出与连续编辑回归 |
| `src/ui/annotation_window.rs` | 标注模式浮层、罗盘下双图标限位、自动识别与固定保存取消栏 |
| `src/ui/annotation_window/correction.rs` | 校正分组、保护选项、确认与取消确认、分级定位列表 |
| `src/app/correction/report.rs` | 按点缓存、手掌和面部关联复检、分组结果合并、严重程度排序 |
| `src/regen/rollback.rs` | 事务快照、文件与备份恢复、修形和渲染重载、失败聚合回归 |
| `src/app/correction.rs` | 诊断、分组识别后校正、拖动辅助、草稿与撤销、真实网格测试 |
| `crates/model-core/src/correction.rs` | 尺度归一化、面部贴肤与唇眼保护 |
| `crates/model-core/src/correction/body.rs` | 躯干多截面、肩髋和肢体指链局部居中、四指掌面测厚与拇指独立截面 |
| `crates/model-core/src/correction/mesh.rs` | BVH 三角面近邻与截面求交 |
| `crates/model-core/src/correction/quality.rs` | 中轴顺序、折弯、重合与左右骨段差异 |
| `crates/model-core/src/correction/tests.rs` | 居中、贴肤、多层歧义与结构回归 |
| `src/ui/annotation_groups.rs` | 按对象计数与展示、来源选择、更换及解除，含 nren 主体单行回归 |
| `src/face/annotate.rs` | 面部自动检测与地标回投影 |
| `src/regen.rs` | 先核验部件草稿对应模型，再备份、写入标注并重算，失败回滚 |
| `src/annotation_tests.rs` | 真实资源标注、GPU 与保存集成测试 |
| `crates/model-core/src/loader/hand_markers.rs` | 双手关节标注、手部缓存缺失时保留已编辑点 |
| `crates/model-core/src/annotation.rs` | 身体和面部统一可编辑标注数据 |
| `crates/viewport-render/src/backend/annotations.rs` | 标注点叠加与渲染端编辑状态 |
