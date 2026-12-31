# 启动与检查

命令行开关查 cli，生成操作查 generate，运行时检查查 `arp/runtime.rs`，报告写入查 report。

首查 `src/main.rs` 中的 `main`。

| 文件 | 职责 |
|---|---|
| `src/binding_cli.rs` | --binding、--smplx-template、--check-binding 的解析、assets/smplx/neutral.smplx.json 自动发现与无头验证 |
| `src/main.rs` | 宿主入口与跨 crate 别名 |
| `crates/studio-check/src/main.rs` | 无窗口命令行检查入口 |
| `src/cli.rs` | 无参数启动空工作区，--input <GLB> 指定模型，--check 使用显式输入执行 ARP 验证。面部和手部诊断默认输出到工作目录下 tests/ |
| `src/cli/portrait.rs` | 无头面部截图参数与执行 |
| `src/cli/hands.rs` | 手部探针、烘焙与手指姿态 |
| `src/cli/landmarks.rs` | FaceIt 地标、摆骨与姿态重锚定 |
| `src/cli/parts.rs` | 唇缝、口腔几何与部件分类 |
| `src/cli/snapshots.rs` | 面部姿态、标注和形态键验收 |
| `src/cli/model.rs` | 模型信息、导出及身体检测 |
| `src/generate.rs` | cli 的生成与实时重新生成子模块 |
| `crates/model-core/src/arp/runtime.rs` | `run_runtime_check` / `run_runtime_check_loaded` 检查 ARP 骨架、蒙皮和挂件 |
| `crates/model-core/src/report.rs` | 报告输出接口与写入实现 |
