# 索引与验证

在 prototype/gpui_viewport_check 下使用项目 Rust 工具链。工具有独立 workspace 和 Cargo.lock，首次构建需要已有依赖缓存或可访问 Cargo 源。没有后台进程。

~~~powershell
..\..\tools\bin\ai-index.exe update
..\..\tools\bin\ai-index.exe check
..\..\tools\bin\ai-index.exe module morph
..\..\tools\bin\ai-index.exe outline src/app/controls.rs
..\..\tools\bin\ai-index.exe symbol main
..\..\tools\bin\ai-index.exe show main src/main.rs
..\..\tools\bin\ai-index.exe show StudioPrototype::sculpt_pointer
..\..\tools\bin\ai-index.exe symbol contact_guard
..\..\tools\bin\ai-index.exe symbol cs_pick
cargo test --locked --manifest-path ../../tools/ai-index/Cargo.toml
~~~

二进制由仓库根目录 tools\build-ai-index.ps1 构建。

## 如何选命令

- module 返回一份职责地图。outline 列文件中的符号范围。symbol 按完整名或末尾名称精确查定义，show 只在唯一匹配时显示对应源码行。可在名称后追加原型相对路径及当前起始行。行号从 1 起，含结束行，Rust 范围可能包含属性和文档注释。
- update、symbol、show、outline 在本机读取 src 和 crates/*/src 内的 rs、wgsl 文件并算 SHA-256，只重新解析内容变化的文件，移除消失的路径。缓存位于 .ai/generated/index-v1.json，写完再替换。首次或 JSON 无法解码时重建。解析失败时保留旧缓存并报错，先处理提示的文件或直接局部读源码。变更索引格式或解析规则时升级缓存文件名。
- check 只检查，不刷新。缓存缺失或过期会失败，运行 update 后再检查。每个源码路径须在一份地图的表格首列用反引号登记。保持现有首查行和路由链接格式，检查会比对入口文件、符号、漏记、重复和失效路径。职责文字需人工核实。
- Rust 使用 syn 解析，包含条件编译分支和 trait 声明，不展开宏，不做类型推导。WGSL 用词法分组提取函数和结构体，起点为 fn 或 struct，不含前置阶段属性。特殊 WGSL 语法可能超出 Rust 分词器支持范围。跨文件引用请另查调用方。

## 业务验证按风险选择

- 仅改导航或工具时运行上面的独立测试及 check。测试在工具 target 内使用隔离数据，项目地图测试只读业务源码。
- 改领域算法先用 cargo test --locked -p model-core 加对应测试名过滤。跨库接口可运行 cargo check --locked --workspace。
- 涉及 GUI 或 GPU 时还要用真实模型复现对应操作，记录输入、前后结果与未测项。运行会写出模型、伴随文件或报告的命令前先核对输出位置和已有改动。
