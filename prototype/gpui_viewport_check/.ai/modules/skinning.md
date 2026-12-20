# 蒙皮与权重

全身变形先查通用求解，局部异常再看脸手覆盖。CPU 姿态转 pose，GPU 执行转 viewport。

首查 `crates/model-core/src/loader/weights.rs` 中的 `apply_face_weight_rules`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/bin/p0_baseline/main.rs` | P0 只读入口、实际加载分段计时和进程内存，批量复测用 tools/p0-baseline.ps1 |
| `crates/model-core/src/bin/p0_baseline/quality.rs` | 逐骨影响与主导覆盖、跨区权重哨点 |
| `crates/model-core/src/bin/p0_baseline/motion.rs` | 15 项骨架相对姿态与目标/观察区域 |
| `crates/model-core/src/bin/p0_baseline/motion/geometry.rs` | 静止选区、位移、拉伸和面积压缩 |
| `crates/model-core/src/rig/skinning.rs` | 通用权重求解与蒙皮检查（含下颌影响域检查） |
| `crates/model-core/src/loader/weights.rs` | 通用求解后的下颌影响域闸门、脸手特化权重和影响写入 |
| `crates/model-core/src/loader/jaw_tests.rs` | 下颌影响域闸门的回归测试 |

下颌权重异常先查 `apply_jaw_region_gate`：通用求解器把变形骨当线段处理，下颌骨段
（髁突 → 下巴）穿过颅骨内部，不设闸门时后脑勺、颈后、上胸口都被下颌抢走。
