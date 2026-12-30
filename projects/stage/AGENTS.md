# Stage 场景模块

先读 [Stage 开发总控与执行入口](../../蓝图/Stage/README.md)，再按其中的表格读协作规则、架构、任务卡和验收。功能进度只认仓库根目录 [STATUS.md](../../STATUS.md)。本项目是独立 Cargo workspace，不修改 Studio 的代码、工作区和锁文件。

## 权限与写入范围

- 写域仅限 projects/stage/；只有 P0 集成人可以在 [.ai/PROJECTS.md](../../.ai/PROJECTS.md) 追加 Stage 登记行。
- 根目录文件、蓝图、规范、Studio 和其他项目由总控协调。越界需求写成变更申请，不自行扩大范围。
- 不覆盖、还原、暂存、提交或清理他人的改动；新文件一律列入交付清单。

## 导航

先查 [.ai/ROUTER.md](.ai/ROUTER.md) 的一行，再读对应地图；续接任务先看 [.ai/HANDOFF.md](.ai/HANDOFF.md)。依赖调查与选型证据在 [docs/P0-依赖调查.md](docs/P0-依赖调查.md)，P1 交付报告在 [docs/P1-交付报告.md](docs/P1-交付报告.md)，验证命令与负例在 [.ai/VALIDATION.md](.ai/VALIDATION.md)。

## 索引命令

在仓库根目录执行，PowerShell 示例如下：

~~~powershell
tools\bin\ai-index.exe --project stage update
tools\bin\ai-index.exe --project stage check
tools\bin\ai-index.exe --project stage outline src/cli.rs
~~~

二进制由仓库根目录的 tools/build-ai-index.ps1 本地构建，不入库。改动源码后先 update 再 check，增删或移动文件要同步模块地图。

## 扫描排除与脚本位置

- 禁止递归扫描 target、node_modules、.git、build、dist、out、.cache 等产物或备份目录，禁止主动清理。
- 脚本只放 projects/stage/tools/（现有 merge_glb.py、make_p1_fixtures.py、verify_p1_reports.py），遵守[脚本落位规范](../../规范/脚本落位规范-V1.0.md)。
- 开发测试数据与证据写到 workspace/tests/stage/<任务号>/<运行标识>/，不覆盖源模型、真实工程和他人证据。

## 验证

在仓库根目录执行，完整清单与预期见 [.ai/VALIDATION.md](.ai/VALIDATION.md)：

~~~powershell
cargo fmt --manifest-path projects/stage/Cargo.toml --all -- --check
cargo check --manifest-path projects/stage/Cargo.toml --workspace --all-targets --locked
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked
~~~

1.100.0 工具链未安装 rustfmt 时，格式检查用 stable 工具链的同一命令替代，完整清单与 R2 复现命令见 .ai/VALIDATION.md。
