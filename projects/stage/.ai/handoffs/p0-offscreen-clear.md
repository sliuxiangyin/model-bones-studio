# p0-offscreen-clear · 2026-12-30 23:20 · 分支 main（起点 c7a891c，交付时 HEAD 7f824f1）

目标与验收条件：执行 Stage P0（P0.1 依赖调查、P0.2 建工程与导航、P0.3 离屏最小闭环），交付 A01–A03，停在 P0 评审点，不进入 P1。

用户约束：只写 projects/stage/ 与 .ai/PROJECTS.md 的一行登记；不改 Studio、总控文档和其他项目；不清理他人改动。

已证实事实与证据（路径和符号）：
- Studio 无可复用的静态资产入口：model-core 的 load_glb 系列强制人物流程并带工程目录副作用；viewport-render 的 new_with_size 强制模型路径且要求宽度为 64 的倍数。结论是不依赖这两个 crate，Stage 自建设备、离屏目标与读回。证据见 docs/P0-依赖调查.md。
- wgpu 31.0.1 与 Studio 同版本，锁文件只有一个 wgpu 主版本；依赖树无 gpui、mediapipe、gltf、glam、serde。
- 离屏读回按 256 字节对齐分配并剥离填充：padded_bytes_per_row=1536，tight=1284，321x181 共 232404 字节。
- 渲染目标 Rgba8Unorm，清屏色 [0.2,0.4,0.8,1.0] 写入字节 [51,102,204,255]，PNG 独立解码四角加中心 5 点全部一致。

本任务改动 / 需要保留的其他修改：
- 新增 projects/stage/ 全目录（Cargo.toml、Cargo.lock、rust-toolchain.toml、src/、AGENTS.md、.ai/、docs/）。
- .ai/PROJECTS.md 追加一行 Stage 登记。
- 工作区内其余 20 个已跟踪文件的改动与 7f824f1 提交来自另一会话，本任务未触碰。

已试方案与结果：直接依赖 model-core 或 viewport-render 会连带 C++ 构建与人物流程，放弃；改为只用 wgpu 公共 API 自建。

仍需验证的假设：无 GPU（软件后端）分支未实测；gltf 的 extras/import feature 未实测。

测试命令、结果、未测项：cargo check 与 cargo test --locked 均退出 0，19 项单测通过；格式检查用 cargo +stable fmt 替代（1.100.0 未装 rustfmt）；ai-index update 通过，check 的 stage 部分通过但仓库级脚本落位检查因 workspace/tests/mesh-encoder-1230 失败。

下一步（最小操作）：等总控复验 P0；获派工后再进入 P1（scene、asset、render 扩展与 glam、gltf 依赖）。
