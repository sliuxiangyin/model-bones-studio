# h1-human-stage · 2027-01-01 · 无分支（工作区直接修改，未提交；部分早期文件由外部自动提交 `fa4e813` 收入 HEAD）

目标与验收条件：数字人舞台首版。简易舞台（地面背景、可调聚光灯与补光）；合法带骨骼测试数字人可演示待机/走/停/转身/挥手并保留替换 Studio 人物接口；手动导播四景别（特写/近景/全身/远景）与两组独立运镜（跟随/环绕），切换不中断动作、过渡中可改选；Windows 实时视口按 Studio 方式由 wgpu 直接呈现并核实设备/耗时；交付入口、动态证据、可复跑命令、回归结果与未完成项。

用户约束：只改 `projects/stage/` 与该任务独立证据目录 `workspace/tests/stage/human-stage/`；`projects/studio/` 只读；保留 P8 暂停与所有未提交改动，不删除既有文件；不建分支/worktree、不动 git 索引与 `.gitignore`、不提交推送；脚本只放 `projects/stage/tools/`；证据放 `workspace/tests/stage/<任务>/<运行>/`；遵守 `projects/stage/AGENTS.md`、仓库规则与 `ai-index`。

已证实事实与证据（路径和符号）：
- 默认角色：`projects/stage/assets/characters/mannequin/AnimationLibrary.glb`（53 关节、46 片段、待机 Idle_Loop 2.5s、行走 Walk_Loop 1.333s、身高 1.75m、行走速度 0.937 m/s；Ecctrl MIT + Quaternius UAL CC0，`NOTICE.md` / `ECCTRL-LICENSE.txt`）。本地 Studio 导出（nren-12 等）无动画或蒙皮残缺，见报告第 3 节。
- 源码：`src/character/{mod,asset,clip,rig,performance}.rs`（`CharacterAsset::load_with_options`、`LoadOptions`、`Performance`、`CharacterAnchors`）；`src/show/{director,lighting,capture}.rs`、`src/show/render/{mod.rs,show.wgsl}`（`Director::update`、`StageLighting::solve`、`ShowRenderer::render_surface/capture`）；`src/show_ui/{mod,app,native,view}.rs` 与 `src/bin/stage-show.rs`（`ShowApp::tick`、`ChildViewport`、`SurfaceHost`、`DemoRunner`）。
- 证据：`workspace/tests/stage/human-stage/run01/` 下 `capture/`（138 PNG + 6 联系表 + report.json，实测 800x450 捕获中位 1.21ms/P95 1.99ms）、`live/`（24s/1482 帧/61.7fps/中位 1.323ms/P95 2.344ms，演示完成，12 张窗口截图）、`manual/`（25s/1580 帧/63.2fps/19 个原生事件，15 张窗口截图，最终 full/follow/idle）、`test-workspace.txt`（498 passed / 0 failed / 0 ignored，格式化后重跑最终日志）、`test-workspace-fail-before-lighting-fix.txt`（修复前灯光弧度失败记录）。
- 实机设备：NVIDIA GeForce RTX 3050 Laptop GPU · Vulkan · 驱动 591.86 · 交换链 Rgba8Unorm · 视口 1175x965（DPI 1.25）· `cpu_readback_per_frame=false`。

本任务改动 / 需要保留的其他修改：
- 本任务新增/修改：`projects/stage/Cargo.toml`、`Cargo.lock`、`src/character/*`、`src/show/*`、`src/show_ui/*`、`src/bin/stage-show.rs`、`tests/p_human_*.rs`、`assets/characters/mannequin/{AnimationLibrary.glb,NOTICE.md,ECCTRL-LICENSE.txt}`、`.ai/ROUTER.md`、`.ai/VALIDATION.md`、`.ai/modules/{character,show}.md`、`.ai/handoffs/h1-human-stage.md`、`docs/H1-数字人舞台-交付报告.md`；本地忽略脚本 `tools/{screenshot_window,stage_show_demo_evidence,stage_show_manual_evidence,stage_show_input}.ps1`。
- 需要保留的并行改动（未触碰）：`STATUS.md`、`TODO-实施计划.md`、`projects/studio/crates/.../replay.rs` 等 Studio 文件、`蓝图/README.md` 与新增蓝图文档。

已试方案与结果：
- 直接使用本地 Studio 导出人物演示步态：不可行（无动画/蒙皮残缺）；改为 CC0/MIT 假人 + 通用角色层与 `--character/--idle-clip/--walk-clip/--walk-speed/--target-height` 替换接口。
- 实时呈现：最初 16ms tick 仅约 30fps；改 8ms 唤醒后 release 实测 60–64fps，仍为 GUI 线程同步 poll，不读回整帧；GPUI 外围 + Win32 WS_CHILD + SurfaceHost 方案已实机验证。
- 全量测试发现 `StageLighting::solve` 重复 to_radians 导致转身后灯光不旋转；已修复并从修复后 release 重建、重生成 capture/live/manual 证据。
- 截屏取证时 `SetForegroundWindow` 会抢焦点导致真实键盘误触接管演示；新增脚本改置顶显示并把焦点还原原窗口，演示证据已重新取得 `演示完成`。

仍需验证的假设：
- 真实 Studio 人物（含贴图、人形命名或需要 `rig_overrides`、Idle/Walk 循环片段）接入后的外观与动作匹配度未实测。
- 非本机 GPU/驱动/软件后端、多显示器、其他 DPI、非 Windows 平台未实测。
- GPUI 主窗口 `on_key_down` 快捷键路径与子窗口 PostMessage 手动证据共用 `handle_key`，但未单独做自动化按键测试。

测试命令、结果、未测项：`cargo check --workspace --all-targets --locked --offline` 退出 0；`cargo test --workspace --locked --offline` 498 passed / 0 failed / 0 ignored（含 p_human_character 6、p_human_director 6、p_human_render 2、stage-show 3、lib 247）；18 个 H1 Rust 文件 `rustfmt +stable --edition 2024 --check` 通过；`git diff --check -- projects/stage` 通过；`ai-index --project stage update/check` 结果见交付报告第 8 节。未测项见报告第 9 节。

下一步（最小操作）：交总控独立复验首版；用真实 Studio 人物按 `LoadOptions` / 命令行参数替换验证；如需更流畅可再评估独立渲染线程，但当前 60–64fps 已满足首版；不推进 P8。
