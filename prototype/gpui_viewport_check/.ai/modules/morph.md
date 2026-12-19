# 形态键与修形

拖拽从 app 地图的 controls 到 sculpt_pointer，检查渲染同步查 sync_sculpt，写盘查 save_batch。烘焙与手工修形需分别排查。

首查 `src/app/sculpt.rs` 中的 `sculpt_pointer`。

| 文件 | 职责 |
|---|---|
| `src/app/sculpt.rs` | 烘焙任务、修形模式、指针与快捷键 |
| `crates/viewport-render/src/backend/sculpt.rs` | 修形交互计算、坐标转换与视口同步 |
| `crates/model-core/src/face/sculpt.rs` | 焊接空间编辑、版本判断和批量保存 |
| `crates/model-core/src/face/morph.rs` | 形态键集合、槽位索引和加载 |
| `crates/model-core/src/face/pose_bake.rs` | 将 DEF 姿态表重锚定到拟合骨架 |
| `crates/model-core/src/face/morph_bake.rs` | 从姿态和权重烘焙稀疏位移 |
| `crates/model-core/src/face/morph_normals.rs` | 闭眼法线旋转与分段重建 |
