# 场景层

首查 `src/scene/query.rs` 中的 `snapshot`（`Scene::snapshot`）；结构修改在 `src/scene/scene.rs` 的 `Scene`。

| 文件 | 职责 |
|---|---|
| `src/scene/mod.rs` | 场景层模块声明与导出 |
| `src/scene/transform.rs` | 局部变换：平移、旋转、缩放与合法性校验，列向量约定下 world = parent_world * T * R * S；`from_matrix` 拒绝不可表达的矩阵，`try_inverse` 先查行列式 |
| `src/scene/bounds.rs` | 轴对齐包围盒：求并、变换与取景半径 |
| `src/scene/ids.rs` | 稳定 ID：资产 ID 与实例 ID，非空且不含空白 |
| `src/scene/instance.rs` | 实例、快照条目与快照类型，以及 `instance` 与 `group` 构造 |
| `src/scene/scene.rs` | 场景：资产登记、实例增删、改父节点、显隐、锁定、改名、替换资产与结构校验；独立维护注册顺序 `asset_order` 与 `instance_order`（结构失败回滚顺序），供场景文件往返保序；`PartialEq` 供快照基线比较 |
| `src/scene/query.rs` | 只读查询：层级遍历、有效可见与有效锁定、引用计数、世界矩阵、包围盒与只读快照 |
| `src/scene/tests.rs` | 场景层单元测试：ID 唯一、引用闭合、层级环、移除保护与包围盒口径 |
| `src/scene/lighting.rs` | 灯光与环境作者描述（v1 扩展，向后兼容）：字段、单位与默认值表（当前默认 `shadow_bias=0.0001` 在线性光空间深度范围、`shadow_normal_bias=0.001` 米，校验范围保持 0..=0.1 / 0..=1.0 m；`ShadowBiasMode { Linear, Legacy }`：无标记且无 `shadow_bias` 字段为当前线性算法，无标记且显式 `shadow_bias`（含 0）按旧 v1 NDC 语义且缺省取旧 `0.002/0.02`，可选 `shadow_bias_mode=linear|legacy` 显式选模式；线性模式 `to_json` 自动写 marker 且仍写全部 v1 字段，Legacy 不写 marker；显式 `shadow_normal_bias` 两模式均按世界米），`interpret` / `interpret_light` / `interpret_environment` 解释规则，`find_editable_light` 只允许改写可解释条目；未知字段、类型不符或越界值一律标记未解释并保留原 JSON，渲染时忽略并写进诊断 |
| `tests/p1_scene_transform.rs` | 场景集成测试：父子变换手算对照、重复 ID 与层级环、移除保护、快照排序与引用计数、空场景取景、移动与移除一把椅子 |

场景层只依赖基础数学，不做 GPU、文件或时钟操作。失败的操作不留半成品：新增实例与改父节点在结构校验失败时回滚，顺序向量同步恢复。实例带名称与锁定标记；`asset` 为 `None` 表示分组节点，不参与绘制、包围盒与引用计数；快照里的 `visible` 是有效可见性，祖先隐藏即不可见也不可拾取。快照与查询仍按 ID 排序以保持 P2 行为，文档顺序由 `instance_order()` / `asset_order()` 保留。机位预设、默认机位、观察模式、输出画幅与过渡属于作者配置/会话层（`camera/`、`storage/`、`editor/`），场景层不保存相机状态；场景只提供包围盒、有效可见性与世界变换供取景与目标观察使用。

P7 起 `src/scene/lighting.rs` 增可选增量字段 `EnvironmentDesc.daylight: Option<DaylightDesc>`：`DaylightDesc` 仅 `enabled`（缺省 false）与 `preset`（缺省 `demo_cycle`，首版仅 `DaylightPreset::DemoCycle` 非天文演示预设）；缺省旧场景不写该字段、序列化与解释结果保持原样；`daylight` 对象只接受 `enabled`/`preset` 两个键，任何未知字段（含 `time`/`fixed_time`/`host_time`/`hour`/`utc_offset_minutes`）或非布尔/非对象使整个环境标记未解释并原样保留；`is_lit` 与 `daylight_enabled` 把 `daylight.enabled` 计入光照路径；场景层不采样时钟、不持久化时间样本。
