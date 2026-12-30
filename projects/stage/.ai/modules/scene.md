# 场景层

首查 `src/scene/scene.rs` 中的 `snapshot`（`Scene::snapshot`）。

| 文件 | 职责 |
|---|---|
| `src/scene/mod.rs` | 场景层模块声明与导出 |
| `src/scene/transform.rs` | 局部变换：平移、旋转、缩放与合法性校验，列向量约定下 world = parent_world * T * R * S |
| `src/scene/bounds.rs` | 轴对齐包围盒：求并、变换与取景半径 |
| `src/scene/scene.rs` | 稳定 ID、资产登记、实例、层级、世界矩阵、只读快照与结构校验 |
| `tests/p1_scene_transform.rs` | 场景集成测试：父子变换手算对照、重复 ID 与层级环、移除保护、快照排序与引用计数、空场景取景、移动与移除一把椅子 |

场景层只依赖基础数学，不做 GPU、文件或时钟操作。失败的操作不留半成品：新增实例与改父节点在结构校验失败时回滚。
