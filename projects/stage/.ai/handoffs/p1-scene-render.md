# p1-scene-render · 2026-12-30 · 分支 main（HEAD 7f824f1）

目标与验收条件：按 TODO-实施计划.md 顶部「Stage P0 R2 复验与 P1 派工」执行 P1.1–P1.4，完成 A11–A14，保留 P0 能力与回归测试，在 projects/stage/docs/ 提交 P1-交付报告.md，停在 P1 评审点等总控验收。

用户约束：写域限 projects/stage 的 scene、asset、render、基础 camera、lib/main/cli 接线、测试与导航报告；不修改 Studio，不进 P2，不处理 workspace/tests/mesh-encoder-1230；新证据写入 workspace/tests/stage/P1/ 下全新运行目录；优先真实 GLB，不硬编码模型位置或名称；机器上 Python 由 uv 管理。

已证实事实与证据（路径和符号）：
- 场景层 src/scene/：Transform、Aabb、Scene；world = parent_world * T * R * S；add_instance 与 set_parent 在结构校验失败时回滚，不留半成品。
- 资产层 src/asset/gltf_load.rs 的 load_asset：必需扩展、动画、蒙皮、形变目标、顶点色、切线、第二套及以后 UV、非 OPAQUE 材质记入 unsupported；未被引用网格与未被基础色引用的图像记入 skipped；空模型报错。AssetCache::reload 失败保留原条目。
- 渲染层 src/render/scene_render.rs 的 render_scene：Depth32Float + LessEqual + 写入，cull_mode 关闭，同一资产多实例共享一套 GPU 资源。
- 入口层 src/report.rs 只属二进制，不进库；scene_report_json 输出每实例世界矩阵、世界与屏幕包围盒、资产统计、GPU 统计、绘制计数、帧哈希与比较结果。
- 证据目录 a11-run03、a11-run04、a12-run02、a13-run02、a14-run02；tools/verify_p1_reports.py 41 项断言全部通过。
- 必需扩展的拒绝由 gltf 1.4.1 文档校验完成，读取层 check_extensions 的同名校验在当前版本下不会先触发。

本任务改动 / 需要保留的其他修改：
- 新增 src/scene/、src/asset/、src/camera/、src/cli/scene_args.rs、src/report.rs、src/render/{readback,gpu_asset,pipeline,scene_render}.rs 与 scene.wgsl；改 src/cli.rs、src/main.rs、src/lib.rs、src/render/{mod,offscreen}.rs、Cargo.toml 与锁文件。
- 新增 tests/support/mod.rs、tests/p1_asset_load.rs、tests/p1_scene_transform.rs；tools/ 下新增 make_p1_fixtures.py、verify_p1_reports.py。
- 更新 .ai/ROUTER.md、.ai/VALIDATION.md、.ai/modules/{cli,render}.md、AGENTS.md；新增 .ai/modules/{scene,asset,camera}.md 与 docs/P1-交付报告.md。
- .ai/PROJECTS.md 的 Stage 登记行是 P0 集成人追加的，本轮未改。

已试方案与结果：
- 集成测试最初因夹具缺少 glTF 规范要求的 POSITION min/max 被文档校验拒绝，补齐后通过。
- 四个新增函数超过 100 行，按 .ai/RUST_RULES.md 拆分：ScenePipeline::new、render_scene、scene_report_json、parse_scene；拆分前后帧哈希与 PNG 字节数一致。
- 资产拼装与夹具派生都用仓库内 Python 脚本经 uv 运行，不用 Blender。

仍需验证的假设：软件后端与无可用设备的诊断分支未实测；KayKit 许可未从权威页面直接确认；room.glb 与 cup.glb 是派生资产，来源与许可见报告。

测试命令、结果、未测项：cargo +stable fmt --check 退出 0；cargo check --workspace --all-targets --locked 退出 0 无警告；cargo test --workspace --locked 96 passed / 0 failed；P0 清屏回归退出 0 且 mismatches=0；verify_p1_reports.py 41 项通过。未测：软件后端、大尺寸多目标、真实 GLB 的 Draco 与 KTX2 输入。

下一步（最小操作）：等总控验收 P1。
