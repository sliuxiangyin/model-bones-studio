# 共享索引

仓库根目录执行，Rust 工具链需支持 edition 2024。首次编译使用 Cargo 缓存或访问依赖源。

~~~text
cargo build --release --locked --manifest-path tools/ai-index/Cargo.toml
tools\bin\ai-index.exe list
tools\bin\ai-index.exe --project turn_manager symbol TurnManager
tools\bin\ai-index.exe --project motion_capture outline src/detector.rs
tools\bin\ai-index.exe --project mediapipe_probe show main src/main.rs
cargo test --locked --manifest-path tools/ai-index/Cargo.toml
~~~

二进制在 tools\bin\ai-index.exe，不入库。本机可用 build-ai-index.ps1 脚本构建，该脚本只留本地、不随库上传；团队与新克隆用 cargo build --release --locked --manifest-path tools/ai-index/Cargo.toml 构建，未构建时可用 cargo run -q --locked --manifest-path tools/ai-index/Cargo.toml -- 加相同子命令。二进制按自身位置向上找 .ai/PROJECTS.md 定位仓库根，复制到仓库外仍可用（当前目录在仓库内时）。示例用 Windows 反斜杠，其他 shell 改成正斜杠。仓库根目录须明确指定项目。项目内部及其后代目录可按当前目录判定。显式 --project ID 放在子命令前，优先于目录推断。

| 子命令 | 行为 |
|---|---|
| module ID | 输出一份职责地图，ID 为模块文件名去掉扩展名 |
| outline PATH | 列文件行数与定义范围 |
| symbol NAME [PATH] | 精确查定义或限定名后缀，显示同名候选 |
| show NAME [PATH] [LINE] | 唯一匹配时显示定义，可追加起始行消歧 |
| update | 仅重解析 SHA-256 变化的文件，移除失效路径 |
| check | 校验缓存、地图入口、源码覆盖、重复路径、脚本落位，以及各项目 AGENTS、路由、交接与验证文档里的链接、路径和 cargo 命令 |
| update --all / check --all | 遍历登记项目，有失败时返回非零退出码 |

扫描每个 Rust 项目的 src、tests、crates/*/{src,tests} 和 debugger/{src,tests} 下的 rs 与 wgsl。索引查定义，不推断调用关系或展开宏。查询源码时会刷新本项目 .ai/generated/index-v1.json。严格只读时使用地图和局部搜索。解析失败时不会用旧索引冒充最新结果。docs 项目只核对登记文件是否存在，无符号缓存。

脚本落位由 check 一并校验：扫描全仓 ps1、py、sh、bat、cmd、js、cjs、mjs 文件，只允许出现在 `tools/` 或 `prototype/*/tools/`，越界报「脚本落位违规」；脚本只留本地、不随库上传，出现在 git 索引里报「脚本仍在 git 索引」。两种情况都返回非零退出码。口径见 [脚本落位规范](../规范/脚本落位规范-V1.0.md)。

新增 Rust 项目在 PROJECTS.md 注册，创建项目 AGENTS.md、.ai/HANDOFF.md、.ai/ROUTER.md 和模块表。照已有格式保留“首查”行与路由中的同名符号，每个源码路径只登记一次。新增扫描目录时同步修改工具与测试。业务验证由子项目单独执行。
