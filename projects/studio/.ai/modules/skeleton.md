# SHA

骨名与数量看 config，父子和轴向看 specs，生成异常对照 checks。改关节数量同时核对 viewport 的运行时着色器。

首查 `crates/model-core/src/rig/skeleton/generate.rs` 中的 `generate_draft_skeleton`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/config.rs` | 骨名枚举、关节常量和一致性测试 |
| `crates/model-core/src/character.wgsl` | config 测试引用的关节矩阵声明，运行时着色器在 viewport-render |
| `crates/model-core/src/rig/mod.rs` | 骨架、地标、姿态和蒙皮模块入口 |
| `crates/model-core/src/rig/landmarks.rs` | T 姿态初始地标推断 |
| `crates/model-core/src/rig/skeleton.rs` | 草稿骨架子模块汇总 |
| `crates/model-core/src/rig/skeleton/types.rs` | 骨架数据与按名称查询 |
| `crates/model-core/src/rig/skeleton/specs.rs` | 骨骼规格、轴规则与手指分段表 |
| `crates/model-core/src/rig/skeleton/generate.rs` | 身体、脸、手骨架生成 |
| `crates/model-core/src/rig/skeleton/checks.rs` | 结构约束校验 |
| `crates/model-core/src/rig/skeleton/compare.rs` | Blender 参考骨架对比与报告 |
