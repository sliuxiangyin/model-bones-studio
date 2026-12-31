# 蒙皮与权重

全身变形先查通用求解，局部异常再看脸手覆盖。CPU 姿态转 pose，GPU 执行转 viewport。

首查 `crates/model-core/src/loader/weights.rs` 中的 `apply_face_weight_rules`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/loader/fence.rs` | 单笔可写顶点、肢体隐式镜像和躯干单平面裁剪 |
| `crates/model-core/src/loader/ring_direction.rs` | 局部连通采样、主轴与相邻截面估计、候选方向评分 |
| `crates/model-core/src/loader/ring_fit.rs` | 固定法向局部网格求交、闭环校验与椭圆包围 |
| `crates/model-core/src/loader/partition.rs` | 正式分区初始化、损坏记录恢复与备份、`NeedsPartition` 分流、文件签名、草稿、修订冲突检查与确认备份 |
| `crates/model-core/src/loader/regions/coarse.rs` | 首次几何与 BodyPix 提示，`from_labels` 从正式标签提取手腕、指尖候选和手部遮罩依据 |
| `crates/model-core/src/loader/regions/wrist.rs` | 绑定姿态腕点、局部截面与左右偏移校验，独立于蒙皮过渡带 |
| `crates/model-core/src/loader/regions.rs` | 标注骨段分区，校验可选 BodyPix 票与左右归属，约束上肢权重 |
| `crates/model-core/tests/region_motion.rs` | 独立胯部样本与前臂旋转测试，覆盖纯几何和两种带票模式 |
| `crates/model-core/src/loader/binding.rs` | 绑定模式、原始骨架与 SMPL-X 选择、显式失败和自动回退 |
| `crates/model-core/src/loader/original.rs` | 按图元和逆绑定矩阵恢复兼容 SHA 权重与附属部件 |
| `crates/model-core/src/loader/original/rig.rs` | 从 GLB 关节层级恢复静止骨架 |
| `crates/model-core/src/loader/original/tests.rs` | 原始关节、逆绑定和权重数据校验 |
| `crates/model-core/src/loader/smplx.rs` | SMPL-X 静止模板分段配准、关节语义映射、权重迁移与目标手腿约束 |
| `crates/model-core/src/loader/smplx/surface.rs` | 模板三角形 BVH 与最近点重心插值 |
| `crates/model-core/src/loader/smplx/tests.rs` | 合成模板拟合、插值与异常输入 |
| `crates/model-core/src/rig/skinning/hands.rs` | 腕掌尺度、接触面连通性和腕部过渡 |
| `crates/model-core/tests/binding_modes.rs` | 真实模板跨角色变形、强制失败、回退与独立 GLB 导出回读 |
| `crates/model-core/tests/hand_motion.rs` | 贴腿、错误初权重和双手抬臂验证 |
| `crates/model-core/src/bin/p0_baseline/main.rs` | P0 只读入口、实际加载分段计时和进程内存，批量复测用 tools/p0-baseline.ps1 |
| `crates/model-core/src/bin/p0_baseline/quality.rs` | 逐骨影响与主导覆盖、跨区权重哨点 |
| `crates/model-core/src/bin/p0_baseline/motion.rs` | 15 项骨架相对姿态与目标/观察区域 |
| `crates/model-core/src/bin/p0_baseline/motion/geometry.rs` | 静止选区、位移、拉伸和面积压缩 |
| `crates/model-core/src/rig/skinning.rs` | 通用权重求解与蒙皮检查（含下颌影响域检查） |
| `crates/model-core/src/rig/skinning/validation.rs` | 区域权重检查与诊断 |
| `crates/model-core/src/loader/weights.rs` | 通用求解后的下颌影响域闸门、脸手特化权重和影响写入 |
| `crates/model-core/src/loader/weights/hand.rs` | 手指链、网格距离与手部权重约束 |
| `crates/model-core/src/loader/jaw_tests.rs` | 下颌影响域闸门的回归测试 |
| `crates/model-core/src/rig/skinning/brush.rs` | 权重笔刷纯算法：屏幕投影与背面剔除、按面板宽高比还原的屏幕圆判定、圆形衰减、四槽归一化、清除与保留上报、撤销增量 |
| `crates/viewport-render/src/backend/weight_brush.rs` | 渲染线程按笔刷重写顶点槽位（只动 `[52,84)` 32 字节）、清除/恢复写回与笔刷圆圈（横向半径按宽高比压扁，屏幕上成正圆） |
| `crates/viewport-render/src/service/brush.rs` | UI↔渲染线程涂抹通道：请求快照、笔画编号与回传类型、光标状态、模型代次校验 |

下颌权重异常先查 `apply_jaw_region_gate`：通用求解器把变形骨当线段处理，下颌骨段
（髁突 → 下巴）穿过颅骨内部，不设闸门时后脑勺、颈后、上胸口都被下颌抢走。
