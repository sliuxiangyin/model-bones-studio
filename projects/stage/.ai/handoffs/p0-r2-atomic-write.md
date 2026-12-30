# p0-r2-atomic-write · 2026-12-30 · 分支 main（HEAD 7f824f1）

目标与验收条件：按 TODO-实施计划.md 顶部「Stage P0 R1 复验与 R2 整改单」完成 R1-01、R1-02、R1-03，补回归用例，复跑 A01–A03 与 07 通用检查，停在 P0 评审点。

用户约束：写域限 projects/stage/src/image_io.rs、projects/stage/src/render/offscreen.rs、相关测试与 Stage 导航和报告；保留原有证据，新证据用 workspace/tests/stage/P0/ 下全新运行目录；不得修改或清理 workspace/tests/mesh-encoder-1230；不改 Studio，不进 P1。

已证实事实与证据（路径和符号）：
- write_atomic 改为 write_atomic_with_token，临时名 .{name}.{进程号}-{序号}-{纳秒}.tmp，OpenOptions create_new 独占创建；replace_with_temporary 失败只 fs::remove_file 本次临时文件，独占创建失败时不删任何文件。src/image_io.rs。
- 单测用 TestRunDir：测试根 workspace/tests/stage/P0/unit，fs::create_dir 独占创建，Drop 只删本轮登记文件再 remove_dir（非递归）。测试结束后 unit 目录为空。
- check_readback_size 在 OffscreenTarget::create 里先于 create_texture 调用，上限取 context.device.limits().max_buffer_size（本机 268435456 字节）。src/render/offscreen.rs。
- CLI 复现：r2-collision 预置 .collision.png.tmp（review-only，11 字节），--headless --size 3x3 运行退出 0，标记字节不变，目录内无本次临时文件。
- 真实超限：--headless --size 16384x16384 退出 1，报「需要 1073741824 字节（每行 65536 字节对齐后），超出设备缓冲上限 268435456 字节」，输出目录未创建。

本任务改动 / 需要保留的其他修改：
- 修改 src/image_io.rs、src/render/offscreen.rs、.ai/VALIDATION.md、.ai/modules/image.md、.ai/modules/render.md、AGENTS.md；新增 .ai/handoffs/p0-r2-atomic-write.md、docs/P0-R2-交付报告.md。
- 新证据目录 workspace/tests/stage/P0/ 下的 r2-run01、r2-collision、r2-neg、unit；原有 run01、run02、run03、review2341 未触碰。
- .ai/PROJECTS.md 的 Stage 登记行是 R1 追加的，本轮未改。

已试方案与结果：R1-03 用 device.limits() 读取上限，不改 src/render/device.rs（超出写域）；check_readback_size 不加入 render::mod.rs 的公共导出，只在模块内与单测使用。

仍需验证的假设：软件后端与无可用设备的诊断分支未实测；Windows 上并发 rename 偶发失败，并发用例只断言至少一次成功、最终内容为某次完整写入且无临时文件残留。

测试命令、结果、未测项：cargo +stable fmt --check 退出 0；cargo check --workspace --all-targets --locked 退出 0；cargo test --workspace --locked 29 passed / 0 failed / 0 ignored（R1 为 19）；ai-index update 退出 0（7 文件 66 函数 85 符号）。未测：软件后端、大尺寸多目标。

下一步（最小操作）：等总控复验 R2；获派工后再进入 P1。
