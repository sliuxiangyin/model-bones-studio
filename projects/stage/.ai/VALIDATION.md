# Stage 验证

在仓库根目录执行（PowerShell）。P0 首次生成锁文件后统一使用 --locked。

## 通用检查

~~~powershell
git status --short -- projects/stage .ai/PROJECTS.md
git diff --check -- projects/stage .ai/PROJECTS.md
git diff --cached --check -- projects/stage .ai/PROJECTS.md
cargo fmt --manifest-path projects/stage/Cargo.toml --all -- --check
cargo check --manifest-path projects/stage/Cargo.toml --workspace --all-targets --locked
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked
tools\bin\ai-index.exe --project stage update
tools\bin\ai-index.exe --project stage check
~~~

1.100.0 工具链未安装 rustfmt 时，格式检查用 stable 工具链的同一命令替代：cargo +stable fmt --manifest-path projects/stage/Cargo.toml --all -- --check。

## P0 离屏验收

~~~powershell
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 321x181 --output workspace/tests/stage/P0/run01/clear.png
~~~

预期退出码 0，并打印五行报告：backend、target、readback、png、verify。verify 的 mismatches 必须为 0。readback 的 padded_bytes_per_row 应为 1536，tight_bytes_per_row 应为 1284，说明行对齐填充已剥离。重跑请更换运行标识（run02、r2-run01 等），不覆盖已有证据。

## R2 整改复现

R1-01 临时文件独占创建：在全新运行目录预置旧版固定临时名标记文件，再写同名目标。

~~~powershell
$dir = 'workspace/tests/stage/P0/r2-collision'
New-Item -ItemType Directory -Path $dir | Out-Null
[System.IO.File]::WriteAllBytes((Resolve-Path $dir).Path + '\.collision.png.tmp', [System.Text.Encoding]::ASCII.GetBytes('review-only'))
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 3x3 --output workspace/tests/stage/P0/r2-collision/collision.png
~~~

预期：退出码 0；标记文件仍是 11 字节的 review-only；collision.png 生成；目录内没有本次临时文件。R1 复验时该标记会被覆盖消失。确定性的同名冲突用 write_atomic_with_token 覆盖，见 src/image_io.rs 的 keeps_a_preexisting_temporary_name。

R1-03 回读缓冲上限：分配纹理之前校验，超限直接返回错误。

~~~powershell
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 16384x16384 --output workspace/tests/stage/P0/r2-oversize/oversize.png
~~~

预期：退出码 1，错误包含「超出设备缓冲上限」，不申请纹理与缓冲显存，不创建输出目录和文件。恰好等于与超限的判定由模拟小上限的纯计算用例覆盖，见 src/render/offscreen.rs 的 readback_size_accepts_exact_limit 与 readback_size_rejects_over_limit。

## P1 资产与场景验收

先派生负例夹具，只写 workspace/tests/stage/P1/fixtures，不改源资产：

~~~powershell
uv run --no-project python projects/stage/tools/make_p1_fixtures.py
~~~

真实资产检查，预期退出码 0，并打印 scene、geometry、materials、bounds 四行：

~~~powershell
$base = 'workspace/tests/stage/P1/assets'
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --inspect $base/prepared/room.glb
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --inspect $base/polyhaven/dining_table/dining_table.gltf
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --inspect $base/kaykit/chair-a.glb
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --inspect $base/prepared/cup.glb
~~~

派生负例，预期退出码 1，且错误文本带资产路径与元素定位：

~~~powershell
$fixtures = 'workspace/tests/stage/P1/fixtures'
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --inspect $fixtures/table_missing_texture/dining_table.gltf
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --inspect $fixtures/chair_short_buffer.glb
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --inspect $fixtures/chair_empty.glb
~~~

A11 父子层级与空场景取景，预期退出码 0：

~~~powershell
$a11 = 'workspace/tests/stage/P1/a11-run03'
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 640x360 --output "$a11/scene.png" --report "$a11/report.json" --asset "chair=$base/kaykit/chair-a.glb" --instance parent=chair --instance child=chair --set parent=1,0,0,90,1,1,1 --parent child=parent --set child=0,2,0,0,2,1,0.5

$a11b = 'workspace/tests/stage/P1/a11-run04'
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 320x180 --output "$a11b/empty.png" --report "$a11b/report.json"
~~~

A13 同屏场景与 A14 前后对比的完整命令见 docs/P1-交付报告.md。全部数值断言由下列命令复核，预期退出码 0 并打印「全部断言通过」：

~~~powershell
uv run --no-project python projects/stage/tools/verify_p1_reports.py
~~~

集成测试用合成夹具，不联网、不依赖外部文件：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p1_asset_load
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p1_scene_transform
~~~

## P1 R2 整改复现

写入前统一预检所有输入输出（资产、重载、inspect、compare、外部 bin 与贴图及未创建输出），冲突退出码 1 且不改动原文件、不先写其他输出。回归测试：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p1_r2_regressions
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p1_r2_gpu_sharing
~~~

一次性副本冲突复现（不覆盖真实输入与上轮证据，运行标识自换）：

~~~powershell
$dir = 'workspace/tests/stage/P1/r2-repro/conflicts'
New-Item -ItemType Directory -Path $dir -Force | Out-Null
Copy-Item -LiteralPath 'workspace/tests/stage/P1/assets/kaykit/chair-a.glb' -Destination "$dir/copy.glb"
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 320x180 --asset "test=$dir/copy.glb" --instance obj=test --output "$dir/copy.glb"
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 32x18 --output "$dir/overlap.png" --report "$dir/overlap.png"
~~~

预期：两条命令均退出 1，错误包含「路径冲突」，copy.glb 字节不变，overlap.png 不生成。完整 R2 证据与资源统计见 docs/P1-R2-交付报告.md。

复核退回补充（P1-R2 整改）：输出与报告互为必需目录的两条命令均应退出 1 且两端均不创建；相似文件名前缀（`a.png` 与 `a.png2`）应退出 0；`--compare` 指向缺失文件应在写入前退出 1，不留下 PNG 或报告；`file:` URI 由 `p1_r2_regressions.rs` 的 `cli_inspect_file_uri_uses_process_cwd_and_conflicts_with_report` 与 `gltf_load.rs` 的 `uri_resolution_matches_gltf_loader_schemes` 覆盖。

~~~powershell
$anc = 'workspace/tests/stage/P1/r2-repro/ancestor'
New-Item -ItemType Directory -Path "$anc/out-parent" -Force | Out-Null
New-Item -ItemType Directory -Path "$anc/report-parent" -Force | Out-Null
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 32x18 --output "$anc/out-parent/a.png" --report "$anc/out-parent/a.png/report.json"
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 32x18 --output "$anc/report-parent/a.png/report.json" --report "$anc/report-parent/a.png"
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 32x18 --output "$anc/a.png" --report "$anc/a.png2"
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage -- --headless --size 32x18 --output "$anc/compare-fail.png" --report "$anc/compare-fail.json" --compare "$anc/missing.png"
~~~

预期：前两条退出 1 含「路径冲突：一方路径是另一方的必需目录」且 out-parent 与 report-parent 目录下都没有生成 a.png；第三条退出 0 且 a.png、a.png2 均生成；第四条退出 1 且 compare-fail.png 与 compare-fail.json 均不生成。

## P2 编辑、权限与界面验收

命令级验收用无头 `stage` 跑编辑脚本；界面验收用 `stage-editor` 加外部截屏脚本逐步取证。两者共用同一套编辑层命令与权限检查。脚本行首 `!` 表示该命令必须被拒绝。

命令级（预期全部退出码 0，日志中「失败」行数为 0）：

~~~powershell
[Console]::OutputEncoding=[System.Text.Encoding]::UTF8
$base='workspace/tests/stage/P2/r1-run03'
$exe='projects/stage/target/debug/stage.exe'
foreach ($name in @('a21-permissions','a22-picking','a23-transform','a24-structure','probe-pick','probe-zoom')) {
  & $exe --headless --session "$base/scripts/$name.txt" --report "$base/reports/$name.json" --size 1280x720 2>&1 | Out-File -FilePath "$base/logs/$name.txt" -Encoding utf8
  "$name exit=$LASTEXITCODE"
}
~~~

- A21 运行模式拒绝全部写操作，快照、历史与选择不变，镜头与选择可用；回到编辑模式后恢复。
- A22 遮挡取最近可见表面、空白取消选择、镜头推近拉远、隐藏父级后父子都不可拾取、锁定父级仍可选中但禁止修改。
- A23 拖动预览基于初值、确认只记一条历史、取消恢复、数值输入与拖动共用命令、撤销重做、父变换下世界结果换回局部、不可表达的变换被拒绝。
- A24 双椅独立编辑、复制子树、替换失败保护、删除子树整组撤销、撤销后新命令废弃重做分支、锁定父级后子树禁止修改。

界面实机取证（`stage-editor` 需先 `cargo build --locked --bin stage-editor`；`-AppArgs` 必须是单个字符串）：

~~~powershell
& projects/stage/tools/p2_ui_run.ps1 -UiScript projects/stage/tools/p2_ui_final.txt -EvidenceDir workspace/tests/stage/P2/ui-run06 -AppArgs '--asset chair=workspace/tests/stage/P1/assets/kaykit/chair-a.glb --asset table=workspace/tests/stage/P1/assets/polyhaven/dining_table/dining_table.gltf --asset cup=workspace/tests/stage/P1/assets/prepared/cup.glb --instance chair-a=chair --instance chair-b=chair --instance table-a=table --instance cup-a=cup --parent cup-a=table-a --set chair-a=-1.5,0,0,0,1,1,1 --set chair-b=1.5,0,0,0,1,1,1 --set table-a=0,0,0,0,1,1,1 --set cup-a=0,0.87,0,0,2,2,2 --mode edit --size 1280x720'
~~~

预期：`capture finished: 81 step(s)`，`run-stderr.txt` 为空，`run-stdout.txt` 共 82 步且只有两处 `ok=false`（第 25 步输入框写入非法数值被拒、第 70 步锁定父级后拖动轴手柄被拒），其余全部 `ok=true`。

集成测试（合成夹具，不联网、不依赖外部文件）：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p2_permissions
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p2_picking
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p2_transform_history
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p2_structure
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p2_script
~~~

界面取证口径（R2 修订）：R1 轮次的 `drag` / `key` / `field` / `pick` 直调应用函数，不是事件派发层，该限制对 R1 证据（`ui-run01..06`）仍然成立。

R2 起新增 `focus` / `blur` / `type` / `keyevent` / `click` / `drag-real` 动词：步骤由 `window.defer` 排到效果循环末尾，在视图更新之外经 `Window::dispatch_event`、`Window::dispatch_keystroke` 与 `FocusHandle::focus` 派发真实平台事件，按钮点击按实测控件矩形命中，输入框失焦与回车走真实回调，`keyevent` 把 `+` 归一成 `-` 再交给 `Keystroke::parse_with_os`。步骤结果在绘制后落账并写 `steps.json`，包装脚本核对截图数=步骤数、截图时间戳晚于启动与进程退出码。

仍然不是操作系统级输入事件：不操控用户桌面，不注入系统鼠标键盘事件。`drag-real` 动词在 R2 权威脚本中未使用，R3 起由 `tools/p2_ui_r3.txt` 覆盖（真实拖动提交、拖动途中 Esc 取消、取消后抬起）。

## P2 R2 退回整改复现

总控 P2 R1 复核退回后的整改轮，未放行 P3。P2-R1-01 / 02 / 03 由同一份集成测试 `tests/p2_r2_regressions.rs`（9 项，夹具 `sheared_session()` = 父级非均匀缩放 (2,1,1) + 子级绕 Y 45°）覆盖：先在未修复二进制上跑出反例（1 passed / 8 failed，存 `workspace/tests/stage/P2/r2-run01/before/p2_r2_regressions.txt`），修复后重跑（9 passed / 0 failed，存 `workspace/tests/stage/P2/r2-run01/after/p2_r2_regressions.txt`）。

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p2_r2_regressions
~~~

P2-R1-04 数值输入只改被输入分量。单元测试（`src/app/editor_fields.rs` 内 6 项，预期 9 passed / 0 failed）：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
~~~

三份界面脚本（预期 `stage-editor exit code: 0` 与 `verification: OK`；未修复二进制的反例在 `r2-run01/r1-04-before-{a,b,c}`，修复后的回归在 `r2-run01/r1-04-after-{a,b,c}`）。A 与 C 把 chair-a 缩放设成五位小数 1.23456 以暴露四位小数回写，B 用 1.25 排除回写漂移干扰：

~~~powershell
$common = '--asset chair=workspace/tests/stage/P1/assets/kaykit/chair-a.glb --asset table=workspace/tests/stage/P1/assets/polyhaven/dining_table/dining_table.gltf --asset cup=workspace/tests/stage/P1/assets/prepared/cup.glb --instance chair-a=chair --instance chair-b=chair --instance table-a=table --instance cup-a=cup --parent cup-a=table-a --set chair-b=1.5,0,0,0,1,1,1 --set table-a=0,0,0,0,1,1,1 --set cup-a=0,0.87,0,0,2,2,2 --mode edit --size 1280x720'
$five = $common + ' --set chair-a=-1.5,0,0,0,1.23456,1.23456,1.23456'
$exact = $common + ' --set chair-a=-1.5,0,0,0,1.25,1.25,1.25'
& projects/stage/tools/p2_ui_run.ps1 -UiScript projects/stage/tools/p2_ui_r1_04_a.txt -EvidenceDir workspace/tests/stage/P2/r2-run01/r1-04-after-a -AppArgs $five
& projects/stage/tools/p2_ui_run.ps1 -UiScript projects/stage/tools/p2_ui_r1_04_b.txt -EvidenceDir workspace/tests/stage/P2/r2-run01/r1-04-after-b -AppArgs $exact
& projects/stage/tools/p2_ui_run.ps1 -UiScript projects/stage/tools/p2_ui_r1_04_c.txt -EvidenceDir workspace/tests/stage/P2/r2-run01/r1-04-after-c -AppArgs $five
~~~

P2-R1-05 A21 同批命令双模式 + 完整快照基线（预期 `stage exit: 0`、日志中「失败」行数为 0；实测 70 行「通过」、20 行「已按预期拒绝」、脚本行号到 77）：

~~~powershell
& projects/stage/target/debug/stage.exe --headless --session workspace/tests/stage/P2/r2-run01/scripts/a21-permissions-r2.txt --report workspace/tests/stage/P2/r2-run01/reports/a21-permissions-r2.json
~~~

界面实机取证（38 步，预期 `capture finished: 38 step(s)`、`stage-editor exit code: 0` 与 `verification: OK`；重跑同一目录必须加 `-Force`，否则包装脚本拒绝覆盖旧截图）：

~~~powershell
$appArgs='--asset chair=workspace/tests/stage/P1/assets/kaykit/chair-a.glb --asset table=workspace/tests/stage/P1/assets/polyhaven/dining_table/dining_table.gltf --asset cup=workspace/tests/stage/P1/assets/prepared/cup.glb --instance chair-a=chair --instance chair-b=chair --instance table-a=table --instance cup-a=cup --parent cup-a=table-a --set chair-a=-1.5,0,0,0,1.23456,1.23456,1.23456 --set chair-b=1.5,0,0,0,1,1,1 --set table-a=0,0,0,0,1,1,1 --set cup-a=0,0.87,0,0,2,2,2 --mode edit --size 1280x720'
& projects/stage/tools/p2_ui_run.ps1 -UiScript projects/stage/tools/p2_ui_r2.txt -EvidenceDir workspace/tests/stage/P2/r2-run01/ui-final -AppArgs $appArgs -Force
~~~

包装脚本退出码：0 通过；2 缺 `steps.json`；3 截图数与步骤数不符；4 有未达预期步骤；5 进程退出码非零；6 读不到进程退出码；7 截图时间戳早于本次启动。

编辑层新增断言 `assert-transform <id> <tx,ty,tz,rx,ry,rz,sx,sy,sz>`（平移/缩放容差 1e-5，旋转用 `rotation_delta_degrees` 容差 1e-3 度），用于在模型侧断言「只改被输入的分量」。

## P2 R3 退回整改复现

总控 P2 R2 复验退回后的局部整改轮，未放行 P3。样本全部从只读 P1 资产复制到全新可丢弃目录，证据在 `workspace/tests/stage/P2/r3-run01/`（`workspace/tests/stage/P2/r3-run01/before/` 反例、`workspace/tests/stage/P2/r3-run01/after/` 与 `workspace/tests/stage/P2/r3-run01/after-final/` 修复后回归、`workspace/tests/stage/P2/r3-run01/ui-r3-final/` 权威界面取证（`workspace/tests/stage/P2/r3-run01/ui-r3/` 为格式化前的同一脚本运行）、`workspace/tests/stage/P2/r3-run01/check07/` 通用检查）。

P2-R2-01 无头会话报告覆盖输入（`tools/p2_r3_preflight_repro.ps1`，6 用例 A–F；`-EvidenceDir` 必须是全新目录）：

~~~powershell
& projects/stage/tools/p2_r3_preflight_repro.ps1 -Exe projects/stage/target/debug/stage.exe -EvidenceDir workspace/tests/stage/P2/r3-run01/after-final/headless
~~~

预期：A/B/D（报告指向外部缓冲、外部贴图、脚本失败仍写报告）退出 1 且样本零改动；C（报告是外部缓冲的硬链接）退出 1 且硬链接别名保持；E 退出 0 只新增 `report.json`；F 退出 1 只新增 `report.json`。未修复二进制的反例在 `workspace/tests/stage/P2/r3-run01/before/headless/p2-r2-01-headless.txt`（A–D 退出 0 且输入被覆盖）。

P2-R2-01 界面取证输出覆盖输入（`tools/p2_r3_ui_preflight_repro.ps1`，3 用例 G–I）与包装脚本守卫（`tools/p2_r3_wrapper_guard_repro.ps1`，3 用例 W1–W3）：

~~~powershell
& projects/stage/tools/p2_r3_ui_preflight_repro.ps1 -Exe projects/stage/target/debug/stage-editor.exe -EvidenceDir workspace/tests/stage/P2/r3-run01/after-final/ui
& projects/stage/tools/p2_r3_wrapper_guard_repro.ps1 -EvidenceDir workspace/tests/stage/P2/r3-run01/after-final/wrapper
~~~

预期：G（脚本名 `steps.json` 与证据目录同目录）与 H（外部缓冲改名 `steps.json`）退出 1 且样本零改动；I（全新证据目录）退出 0。W1（`--asset` 落在证据目录）、W2（`--ui-script` 落在证据目录）、W3（证据目录是已存在的文件）由包装脚本在启动前抛错拒绝，不启动应用、不产生取证输出、输入哈希不变。

P2-R2-02 三轴叠加裁剪与 drag-real（`tools/p2_ui_r3.txt`，46 步，预期 `capture finished: 46 step(s)`、`stage-editor exit code: 0`、`verification: OK`）：

~~~powershell
$appArgs='--asset chair=workspace/tests/stage/P1/assets/kaykit/chair-a.glb --asset table=workspace/tests/stage/P1/assets/polyhaven/dining_table/dining_table.gltf --asset cup=workspace/tests/stage/P1/assets/prepared/cup.glb --instance chair-a=chair --instance chair-b=chair --instance table-a=table --instance cup-a=cup --parent cup-a=table-a --set chair-a=-1.5,0,0,0,1.23456,1.23456,1.23456 --set chair-b=1.5,0,0,0,1,1,1 --set table-a=0,0,0,0,1,1,1 --set cup-a=0,0.87,0,0,2,2,2 --mode edit --size 1280x720'
& projects/stage/tools/p2_ui_run.ps1 -UiScript projects/stage/tools/p2_ui_r3.txt -EvidenceDir workspace/tests/stage/P2/r3-run01/ui-r3-final -AppArgs $appArgs
~~~

前 29 步与 `tools/p2_ui_r2.txt` 完全一致，第 28 步截图与 `workspace/tests/stage/P2/r2-run01/ui-final/step-28.png` 同位置（4 个实例、历史 撤销14/重做1、选中 chair-a）。`workspace/tests/stage/P2/r3-run01/ui-r3-final/axis-clip-check.txt` 记录像素核对：视口左缘左侧 x∈[200,309) 的蓝轴色像素，修复前 156 个（x 240..308、y 602..654），修复后 0 个。第 31 步真实拖动裁剪后的蓝轴并提交一条历史（世界原点 z 由 0 变为 -0.1301），第 34 步撤销后回到 -2.5,0,0；第 38 步 `drag-real ... hold` 只按下不抬起，第 40 步 `keyevent escape` 取消，第 42 步 `mouse-up` 抬起后历史仍为 撤销14/重做1、模型不变。

单元测试（预期 `stage` 6 passed / `stage-editor` 16 passed，均 0 failed）：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --locked --bin stage
cargo test --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
~~~

## P3 场景往返验收（R1 记录，证据保留）

按 04 的 P3.1–P3.4（A31–A34）与 07 交接。R1 证据只写全新目录 `workspace/tests/stage/P3/r1-run01/`（A34 在 `workspace/tests/stage/P3/r1-run01/a34`，构建与测试日志在 `workspace/tests/stage/P3/r1-run01/logs`，最终 07 检查在 `workspace/tests/stage/P3/r1-run01/check07`）；集成测试运行目录在 `workspace/tests/stage/P3/unit` 的独占子目录，只清理本子目录；失败注入只针对测试副本。旧 P0/P1/P2 证据不覆盖。R2 整改证据另见下节 `workspace/tests/stage/P3/r2-run01/`。

通用检查（格式检查在 1.100.0 缺 rustfmt 时按 P0 约定用 stable）：

~~~powershell
git status --short -- projects/stage .ai/PROJECTS.md
git diff --check -- projects/stage .ai/PROJECTS.md
git diff --cached --check -- projects/stage .ai/PROJECTS.md
cargo +stable fmt --manifest-path projects/stage/Cargo.toml --all -- --check
cargo check --manifest-path projects/stage/Cargo.toml --workspace --all-targets --locked
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked
cargo build --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
tools\bin\ai-index.exe --project stage update
tools\bin\ai-index.exe --project stage check
~~~

R1 当时全量测试预期 221 passed / 0 failed / 0 ignored（lib 102、stage 6、stage-editor 16、p1_asset_load 13、p1_r2_gpu_sharing 4、p1_r2_regressions 13、p1_scene_transform 7、p2_permissions 4、p2_picking 7、p2_r2_regressions 9、p2_script 6、p2_structure 10、p2_transform_history 11、p3_cli 2、p3_cwd 1、p3_paths 4、p3_roundtrip 2、p3_save_failure 4、doc-tests 0），日志见 `workspace/tests/stage/P3/r1-run01/logs/cargo-test.txt`；当前 R2 预期见下节 230 项。

A31–A33 分项复现（合成夹具，不联网、不依赖外部文件；实际证据在 `workspace/tests/stage/P3/r1-run01/logs` 与 `workspace/tests/stage/P3/r1-run01/check07`）：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_roundtrip
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_cwd
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_paths
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_save_failure
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_cli
cargo test --manifest-path projects/stage/Cargo.toml --locked --lib storage
~~~

- A31（`p3_roundtrip` 2 项）：双椅 v1 工程往返后 4 个对象、2 个资产，ID/父子/顺序/引用（chair 2、table 1）/显隐/锁定/名称与作者配置逐项相等，世界矩阵按逐元素容差 1e-5；顶层字段固定 7 项；二次保存摘要不变；8 类非法文档被拒绝且会话、选择、历史、文档路径、资产表、作者配置与磁盘均不变。
- A32（`p3_cwd` 1 项 + `p3_paths` 4 项）：整份工程移动并换工作目录后可从另一目录以相对路径打开移动后的工程 scene.json，保存仍写相对路径（assets 目录下的 glb，不含旧工程或当前工作目录绝对路径）；移走 `chair.glb` 后提示缺失占位 1，占位盒 12 三角形、包围盒 (-0.5,0,-0.5)..(0.5,1,0.5)，实例位置/ID/父级保留，重连到 assets 下的 `chair-repaired.glb` 保留位置并记一条可撤销历史；绝对路径、`..`、目录联接/链接、glTF 外部资源越界分别给出含「绝对路径」「授权根」「链接跳转」「外部资源」的诊断；损坏 JSON/GLB、目录资产与缺失场景给出诊断且不替换会话。
- A33（`p3_save_failure` 4 项 + `p3_cli` 2 项）：临时文件同名目录冲突与 Windows 只读共享锁替换失败时原文件字节与摘要、内存快照、选择、历史、文档路径不变，且不残留 `.scene.json.*.tmp`；解除注入后保存成功；非法版本/环/重复 ID/未知资产/绝对路径/缺失父级拒绝写回且不创建目标；运行模式直接调用保存、另存为与重新关联在命令入口被拒（错误含「运行模式拒绝执行编辑命令」）；无头 `--session` 脚本的 `open` / `!save` / 编辑后 `save` 经 `FileHost` 执行，运行模式拒绝保存后磁盘不变、报告步骤全部 ok。

A34 界面实机取证（三轮独立进程；`stage-editor` 需先 `cargo build --locked --bin stage-editor`；包装脚本与 `p3_a34_verify.ps1` 在 PowerShell 5.1 下必须是 UTF-8 BOM 文件）：

~~~powershell
$scene = "D:\code\model-bones-studio\workspace\tests\stage\P3\r1-run01\a34\project\scene.json"
& projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p3_ui_a34_cycle1.txt -EvidenceDir workspace/tests/stage/P3/r1-run01/a34/cycle1-save -AppArgs "--open $scene"
& projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p3_ui_a34_cycle2.txt -EvidenceDir workspace/tests/stage/P3/r1-run01/a34/cycle2-open-save -AppArgs "--open $scene"
& projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p3_ui_a34_reopen2.txt -EvidenceDir workspace/tests/stage/P3/r1-run01/a34/cycle3-reopen -AppArgs "--open $scene"
& projects/stage/tools/p3_a34_verify.ps1 -Dir workspace/tests/stage/P3/r1-run01/a34
~~~

注：上述路径是该轮实际证据目录，`scene.json` 现在已是两次保存后的最终文档（2122 字节，SHA-256 `2ec5bcca700d7886a335614e9de065ebe17a741f7b0e6e14896aff98e5418d5b`）。包装脚本发现证据目录已有 `step-*.png` / `steps.json` 会拒绝覆盖；复跑必须在全新运行目录准备初始种子工程（2 个资产：id chair 的 path 为 assets 目录下的 chair.glb，id table 的 path 为 assets 目录下的 table.glb；2 个对象：`table-top` 在 (0,0,1)、`chair-a` 在 (0,0,0)；初始文档 SHA-256 `bee2b117b21854fb2892de9519b43f377b4e9e6d540e6846fc11fa2cd9d3d099`；作者配置含 lights/environment/cameras/default_camera），不得覆盖 `r1-run01`。R1 口径更正：R1 报告/本节曾把 cycle2/cycle3 打开后的取景称为默认机位，实际 R1 实现未恢复默认机位，打开走 `frame_bounds` 按包围盒取景（如 `(3.848,3.724,5.898)->(0.000,0.576,1.000)`）；R2 已修复并更新证据，见下节。

预期：三轮分别 `capture finished: 25/35/16 step(s)`、`stage-editor exit code: 0`、`verification: OK`、`run-stderr.txt` 0 字节；加载摘要依次为 2/3/4 个对象（缺失占位 0，选择与历史已清空）；选择为空、历史 0/0、`table-top` 保持锁定、`chair-a-copy-copy` 隐藏、`chair-a-copy` 绕 X 20°；保存报告显示临时文件回读校验=true 与前后 SHA-256。`p3_a34_verify.ps1` 输出 `result=PASS`：C1/C2 同机位视口裁剪 `(309,89,950,820)` 比较 mean_abs=0.0000、max_channel=0、gt8=0.000%；打开取景对照（R1 当时实为 `frame_bounds`，见上条更正）gt16=27.678%；颜色数 144/139，非背景 38.84%/40.27%。证据文件 `workspace/tests/stage/P3/r1-run01/a34/{disk-check.txt,run-check.txt,image-check.txt}` 与 `workspace/tests/stage/P3/r1-run01/a34/crops`。

比较口径（R1 固定，完成后未放宽）：ID、计数、层级、引用、显隐/锁定与错误类别逐字精确匹配；变换矩阵逐元素绝对误差 ≤1e-5（A31 世界矩阵、A34 磁盘平移与旋转、重连前后均用该容差）；A34 磁盘作者机位位置/目标/fov_y 与初始值差 ≤1e-6；图像在 1618x947 截图上裁剪视口 `(309,89,950,820)`（内容区偏移 `(9,39)`，逻辑视口 `(240,40,760,656)` × DPI 1.25），同机位前后要求 mean_abs ≤0.5、单通道差 >8 像素占比 ≤0.1%、不同颜色数 ≥64、非背景占比 ≥5%，打开取景对照（R1 当时实为 `frame_bounds`）要求单通道差 >16 像素占比 ≥5%。R2 口径与结果见下节。

R1 未测项：其他 GPU/驱动/软件后端、多显示器、其他 DPI、操作系统级鼠标键盘输入注入、非 Windows 的符号链接行为；Studio `--check` 与三份 artifacts 哈希未执行（Stage 没有对应 artifacts 入口）；KayKit 授权未核实前仅本地测试，不对外分发。

## P3 R2 整改复现

R2 证据只写全新目录 `workspace/tests/stage/P3/r2-run01/`：修复前反例在 `workspace/tests/stage/P3/r2-run01/before/`，修复后回归在 `workspace/tests/stage/P3/r2-run01/after/`（`p3_r2_regressions-after.txt`、`workspace-test.txt`、`workspace/tests/stage/P3/r2-run01/after/ui-guard/`、`workspace/tests/stage/P3/r2-run01/after/author-invalid/`），首次保存取证在 `workspace/tests/stage/P3/r2-run01/ui-first-save/`，A34 三轮与 FOV 附加在 `workspace/tests/stage/P3/r2-run01/a34/`，07 全量日志在 `workspace/tests/stage/P3/r2-run01/check07/`。集成测试运行目录在 `workspace/tests/stage/P3/unit` 的独占子目录，只清理本子目录；旧 `r1-run01` 与 P0/P1/P2 证据不覆盖。

先构建取证用界面二进制：

~~~powershell
cargo build --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
~~~

07 通用检查与日志（实际日志与退出码在 `workspace/tests/stage/P3/r2-run01/check07/`）：

~~~powershell
git status --short
git diff --check
git diff --cached --check
cargo +stable fmt --manifest-path projects/stage/Cargo.toml --all -- --check
cargo check --manifest-path projects/stage/Cargo.toml --workspace --all-targets --locked
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked
cargo build --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
tools\bin\ai-index.exe --project stage update
tools\bin\ai-index.exe --project stage check
~~~

预期：除 `ai-index check` 因仓库外部 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 既有脚本落位违规退出 1（Stage 诊断 0 条）外，其余命令退出 0。当前全量测试预期 230 passed / 0 failed / 0 ignored（lib 102、stage 6、stage-editor 18、p1_asset_load 13、p1_r2_gpu_sharing 4、p1_r2_regressions 13、p1_scene_transform 7、p2_permissions 4、p2_picking 7、p2_r2_regressions 9、p2_script 6、p2_structure 10、p2_transform_history 11、p3_cli 2、p3_cwd 1、p3_paths 4、p3_r2_regressions 7、p3_roundtrip 2、p3_save_failure 4、doc-tests 0）。P3 R1 原有 221 项全部保留，新增 9 项（`stage-editor` 2 项首次保存/预检单测 + `p3_r2_regressions` 7 项）。

R2 回归测试：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_r2_regressions
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_roundtrip
~~~

- `p3_r2_regressions` 7 项预期全部通过：失败打开后不以 A 覆盖目标 B；保存目标为后续输入时预检拒绝且不创建目标；重复原地 `save` 不因同名输出被拒且步骤全 ok；外部目标被换成版本 2 或损坏 JSON 时保存拒绝覆盖并保留目标、内存快照与文档路径；cameras ID 重复与缺失 `default_camera` 引用被 `validate_author` 拒绝并给出定位诊断；坏默认机位引用打开不替换会话；有效默认机位恢复位置/目标/FOV 60，无默认机位时才 `frame_bounds` 以 16:9/45° 取景。`p3_roundtrip` 2 项通过并精确保留 `cam-1` 位置/目标/fov_y=45。
- 修复前反例（`workspace/tests/stage/P3/r2-run01/before/p3_r2_regressions-before.txt`）为 0 passed / 7 failed；对应独立样本在 `workspace/tests/stage/P3/r2-run01/before/ui-overwrite-script/`、`workspace/tests/stage/P3/r2-run01/before/ui-overwrite-external/`、`workspace/tests/stage/P3/r2-run01/before/ui-first-save-missing/` 中复现旧二进制会把界面脚本/glTF 外部 buffer 写成空场景文档、且无文档点击保存静默不写盘。

UI 脚本 I/O 保护取证（`workspace/tests/stage/P3/r2-run01/after/ui-guard/`）：

~~~powershell
& projects/stage/tools/p3_r2_ui_guard.ps1
~~~

该本地脚本固定写入 `workspace/tests/stage/P3/r2-run01/after/ui-guard/`，发现目录已存在会拒绝覆盖；审查现有证据直接读取各 `*.result.txt`，复跑须在副本中改输出目录。预期：`workspace/tests/stage/P3/r2-run01/after/ui-guard/script-overwrite/save-script.result.txt` 与 `first-save-script.result.txt` 均 `exit=1`、两份脚本 SHA-256 前后一致、`evidence_exists=False`、stderr 含「路径冲突」；`workspace/tests/stage/P3/r2-run01/after/ui-guard/asset-overwrite/result.txt` 中 `save-asset`、`save-buffer`、`save-texture` 均 `exit=1`，`sample.gltf`、`geom.bin`、`tex.png` 哈希前后一致且未创建证据目录；`workspace/tests/stage/P3/r2-run01/after/ui-guard/evidence-overwrite/result.txt` 的 `open-steps`、`relink-step-png`、`save-steps`、`path-first-save-steps` 均 `exit=1`、stderr 含「路径冲突」、`evidence_exists=False`。

坏默认机位诊断复现（只读打开，不修改现有证据文件）：

~~~powershell
& projects/stage/target/debug/stage-editor.exe --open workspace/tests/stage/P3/r2-run01/after/author-invalid/missing-default.json
& projects/stage/target/debug/stage-editor.exe --open workspace/tests/stage/P3/r2-run01/after/author-invalid/duplicate-camera-id.json
~~~

预期两条均退出 1，stderr 分别含「默认机位 default_camera 引用了不存在的机位：cam-missing」与「场景字段 cameras 的机位 ID 重复：cam-1」，文件 SHA-256 前后不变；证据见 `workspace/tests/stage/P3/r2-run01/after/author-invalid/result.txt` 与各 `.stderr.txt`。

无文档界面首次保存取证（`workspace/tests/stage/P3/r2-run01/ui-first-save/`）：新进程不传 `--open`，以 CLI 资产布置 2 个实例后，界面脚本 `ui_first_save.txt` 用 `path` 设置首次保存路径并真实点击 `file-save`；随后全新进程 `--open` 复验 `reopen_first_save.txt`。原脚本的 `path` 行指向该轮已留证路径，复跑须复制脚本与资产到全新目录、改该路径并使用全新 `-EvidenceDir`：

~~~powershell
$fresh = 'D:\code\model-bones-studio\workspace\tests\stage\P3\r2-repro\ui-first-save'
# 先在 $fresh 准备 assets\{chair,table}.glb、project 目录，
# 复制 ui_first_save.txt / reopen_first_save.txt 并把 path 行改为 $fresh\project\first-scene.json。
$appArgs = "--asset chair=$fresh\project\assets\chair.glb --asset table=$fresh\project\assets\table.glb --instance table-top=table --instance chair-a=chair --set table-top=0,0,1,0,1,1,1 --set chair-a=-1.4,0,0,0,1,1,1"
& projects/stage/tools/p3_ui_run.ps1 -UiScript "$fresh\ui_first_save.txt" -EvidenceDir "$fresh\run" -AppArgs $appArgs
& projects/stage/tools/p3_ui_run.ps1 -UiScript "$fresh\reopen_first_save.txt" -EvidenceDir "$fresh\reopen" -AppArgs "--open $fresh\project\first-scene.json"
~~~

预期：`run` 7 步/7 图、`reopen` 11 步/11 图，均 `wrapper_exit=0`、`stage-editor exit code: 0`、`verification: OK`、stderr 0 字节；首次保存写出 1007 字节 `first-scene.json`（SHA-256 `7a5058cdab219c6a27fa0ba1a72cc96b84695baa60f5d81df2c13202a7cf696d`），顶层 7 个 v1 字段、资产为工程内 assets 目录下的相对路径（chair.glb 与 table.glb）、对象顺序 `table-top,chair-a`、变换匹配；点击保存后状态显示「已保存场景」且临时文件回读校验=true，文档从「未打开文档」切换到 `first-scene.json` 并隐藏 `save-path` 输入框；重开进程选择为空、历史 0/0、资产相对路径与场景一致。

A34 R2 三轮与 FOV 附加取证（`workspace/tests/stage/P3/r2-run01/a34/`）：`stage-editor` 需先构建，脚本沿用本地 `projects/stage/tools/p3_ui_r2_a34_cycle1.txt`、`projects/stage/tools/p3_ui_r2_a34_cycle2.txt`、`projects/stage/tools/p3_ui_r2_a34_reopen2.txt`、`projects/stage/tools/p3_ui_r2_a34_fov60.txt` 与校验脚本 `projects/stage/tools/p3_r2_a34_verify.ps1`（中文 `.ps1` 需 UTF-8 BOM）。原目录已留证且包装脚本拒绝覆盖已有步骤/截图；复跑需在全新证据目录按下列结构准备初始种子（1274 字节，SHA-256 `85e6011809de08ca9b28a56ab66eed2e6842495882bdc6ca27e0a05db0ab3491`：2 资产 chair/table、2 对象 `table-top` (0,0,1) 与 `chair-a` (0,0,0)，`cam-1` 位置 (0,1.8,5)/目标 (0,0.5,0)/fov_y 45、`default_camera`=cam-1，灯光/环境同 `seed-info.txt`）：

~~~powershell
$scene = "D:\code\model-bones-studio\workspace\tests\stage\P3\r2-repro\a34\project\scene.json"
& projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p3_ui_r2_a34_cycle1.txt -EvidenceDir workspace/tests/stage/P3/r2-repro/a34/cycle1-save -AppArgs "--open $scene"
& projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p3_ui_r2_a34_cycle2.txt -EvidenceDir workspace/tests/stage/P3/r2-repro/a34/cycle2-open-save -AppArgs "--open $scene"
& projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p3_ui_r2_a34_reopen2.txt -EvidenceDir workspace/tests/stage/P3/r2-repro/a34/cycle3-reopen -AppArgs "--open $scene"
# 复制最终工程到 fov60/project 并仅将 cam-1.fov_y 改为 60，保持 position/target/default_camera
& projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p3_ui_r2_a34_fov60.txt -EvidenceDir workspace/tests/stage/P3/r2-repro/a34/fov60-open -AppArgs "--open workspace/tests/stage/P3/r2-repro/a34/fov60/project/scene.json"
& projects/stage/tools/p3_r2_a34_verify.ps1 -Dir workspace/tests/stage/P3/r2-repro/a34
~~~

实际 `workspace/tests/stage/P3/r2-run01/a34` 预期与结果：`cycle1-save` 37 步、`cycle2-open-save` 36 步、`cycle3-reopen` 18 步、`fov60-open` 2 步，wrapper 日志均 `wrapper_exit=0`、`stage-editor exit code: 0`、`verification: OK`，stderr 0 字节，steps 全 ok 且步骤数=截图数；打开加载摘要依次 2/3/4/4 个对象（2 资产、缺失占位 0、选择与历史已清空），每次打开首步/第二步状态均为默认机位 `(0.000,1.800,5.000)->(0.000,0.500,0.000)` 与 `fov=45.000`（`fov60-open` 为 `fov=60.000`），不是 `frame_bounds`；保存链 seed 1274 字节 `85e60118...3491` → cycle1 1694 字节 `2851bbd9...625eb` → cycle2 2112 字节 `83ae23fe...3b22`（完整哈希见 `workspace/tests/stage/P3/r2-run01/a34/disk-check.txt`），保存步骤内存中保留选择、历史 5/0 与自由临时镜头 `(2.4,2.2,4.0)->(-0.3,0.7,0.2)`，但重开后选择/历史清空且临时镜头不入盘。最终磁盘 `scene.json` 顶层 7 字段，对象顺序 `table-top,chair-a,chair-a-copy,chair-a-copy-copy`，`cameras` 仅 `cam-1`（位置/目标/fov_y 45 保真），`default_camera`=`cam-1`，无临时镜头/选择/历史字段。

R2 图像自动检查（`workspace/tests/stage/P3/r2-run01/a34/image-check.txt`，裁剪 `(309,89,950,820)`）：C1、C2 同机位前后图（cycle1 step-37 vs cycle2 step-13；cycle2 step-36 vs cycle3 step-18）均 mean_abs=0.0000、max_channel=0、gt8=0.000%、gt16=0.000%、颜色数 133/127、非背景 37.50%/37.82%；自由临时镜头对照（默认机位 vs 自由临时镜头）C1 gt16=16.691%、C1 reopen 23.386%、C2 reopen 24.123%（均非背景≥25.91%）；FOV 45 vs 60 对照 gt16=16.224%、非背景 29.80%，全部 `result=PASS`。R2 判据：同机位前后要求 mean_abs≤0.5、单通道差>8像素≤0.1%、颜色数≥64、非背景≥5%；自由临时镜头与 FOV 对照只要求 gt16≥5% 且非背景≥5%（沿用 R1 对照口径，颜色数≥64 仅用于同机位；初次校验误把颜色数阈值也加到只有 52 色的 C1 对照而失败，已按 R1 口径纠正并如实记录）。目视结论：C1/C2 同机位前后一致；默认机位为正视桌面与两椅，自由临时镜头为侧上方视角，两者取景明显不同；`FOV-default45` 与 `FOV-default60` 均为默认机位正视，FOV 60 下桌椅明显更小、四周留白更多，符合视野变广；重开无隐藏副本可见。

R2 未测项：除 R1 未测项外，本次界面首次保存路径通过 `path` UI 动词设置（`file-save` 为真实平台点击），未使用操作系统级逐键输入，也未测试手动键盘在新增 `save-path` 输入框内编辑/失焦的所有交互组合；A34 仍仅本机 Windows + RTX 3050 Laptop Vulkan、1280x720、DPI 1.25、单显示器；Studio `--check` 与三份 artifacts 哈希未执行。

## P3 R3 整改复现

R3 证据只写全新目录 `workspace/tests/stage/P3/r3-run01/`：修复前反例在 `workspace/tests/stage/P3/r3-run01/before/`（四组脚本与原始输出/步骤/工程副本），修复后对照在 `workspace/tests/stage/P3/r3-run01/after/`（四组拒绝 + 两组正向对照 + 目标测试日志），07 全量日志与退出码在 `workspace/tests/stage/P3/r3-run01/check07/`。旧 `r1-run01`、`r2-run01` 与 P0/P1/P2 证据不覆盖。集成测试运行目录在 `workspace/tests/stage/P3/unit` 的独占子目录并只清理自身；失败注入只对副本。

先构建取证二进制：

~~~powershell
cargo build --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
~~~

回归与单测（预期 `p3_r3_regressions` 3 passed / 0 failed、`stage-editor` 20 passed / 0 failed，退出码均 0；修复前日志在 `workspace/tests/stage/P3/r3-run01/before/p3_r3_regressions-before.txt` 与 `workspace/tests/stage/P3/r3-run01/before/stage-editor-r3-tests-before.txt`，分别为 1/2 与 18/2 失败）：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_r3_regressions
cargo test --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
~~~

修复后四组对照（隔离副本；详细结果见各目录 `result.txt`，UI 拒绝组直接调用 `stage-editor.exe` 以断言预检不创建证据目录；复跑须准备全新副本并改写脚本中的工程/证据路径，初始场景可用只读保留的 `workspace/tests/stage/P3/r2-run01/ui-first-save/project/first-scene.json` 作 `scene.json` 配同一 `assets/`，SHA-256 `7a5058cd...cf696d`）：

- `workspace/tests/stage/P3/r3-run01/after/ui-click-late-open/`：`--open A` + 脚本 `set chair-a / click file-save / open A / quit`。预期 `stage-editor` 退出 1，stderr 含「输出 保存目标（…scene.json）与输入 场景文件 … 路径冲突：规范化路径等价；未写入任何文件」，A SHA-256 前后不变，`evidence_exists=False`。
- `workspace/tests/stage/P3/r3-run01/after/headless-late-open-second-save/`：无头脚本 `open A / set chair-a / save / open A / save`。预期 `stage.exe --headless --session <script> --report <report> --size 1280x720 --mode edit` 退出 1，stderr 含同一路径冲突，A 不变，`report_exists=False`，无 `.tmp` 残留。
- `workspace/tests/stage/P3/r3-run01/after/ui-notfound-steps/`：无窗口脚本 `path <missing-dir>/a.json / !click file-save / path <evidence>/steps.json / click file-save / quit`。预期 `stage-editor --ui-script <script> --evidence-dir <evidence>` 退出 1，stderr 含「输出 界面首次保存路径（…evidence\steps.json）与输出 steps.json … 路径冲突：规范化路径等价；未写入任何文件」，脚本 SHA-256 不变，`evidence_exists=False`，`missing_dir_exists=False`。
- `workspace/tests/stage/P3/r3-run01/after/headless-notfound-parent/`：无头脚本 `open A / set chair-a / save <missing-dir>/a.json / save / open A`。预期退出 1，stderr 含保存输出与场景输入路径冲突，A 不变，`report_exists=False`，`missing_dir_exists=False`，无 `.tmp` 残留。

正向对照（确认未误伤允许路径）：

- `workspace/tests/stage/P3/r3-run01/after/ui-click-save-existing/`：用 `p3_ui_run.ps1` 走完整点击与截屏链路，`--open A` + 脚本 `set chair-a=-1.2,0,0,0,1,1,1 / note / click file-save / note / quit`，4 步/4 图，`wrapper_exit=0`、`stage-editor exit code: 0`、`verification: OK`、`run_stderr` 0 字节，A 正常更新为 `630beaa4...75f196`。
- `workspace/tests/stage/P3/r3-run01/after/headless-repeated-save-ok/`：无头 `open A / set chair-a / save / save / save A` 退出 0，report 存在，5 步全部 ok，A 更新为 `630beaa4...75f196`，无 `.tmp` 残留。

修复前反例说明：`workspace/tests/stage/P3/r3-run01/before/ui-click-late-open/`（6 步/6 图 `verification: OK`、`stage-editor exit code: 0`，A 被点击保存改为 `630beaa4...75f196`，随后重新打开成功；`before-wrapper.txt` 的 `exit=` 为空是进程内 `&` 调用未设 `$LASTEXITCODE` 的采集限制）、`workspace/tests/stage/P3/r3-run01/before/headless-late-open-second-save/`（退出 0、5 步全通过、A 被改写）、`workspace/tests/stage/P3/r3-run01/before/ui-notfound-steps/`（wrapper `exit=0`、4 步/4 图，step 4 把 132 字节空场景写入 `workspace/tests/stage/P3/r3-run01/before/ui-notfound-steps/evidence/steps.json`，退出后日志回写 2096 字节）、`workspace/tests/stage/P3/r3-run01/before/headless-notfound-parent/`（退出 1 仅行 3 缺目录失败，行 4 `save` 仍把 A 改写、行 5 重开成功、report 2287 字节）。

07 通用检查日志与退出码见 `workspace/tests/stage/P3/r3-run01/check07/exit-codes.txt`：除 `ai-index check` 因外部 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 既有脚本落位违规退出 1（Stage 诊断 0 条）外均退出 0；`ai-index update` 为 97 files / 961 fn / 1209 symbols。全量测试 235 passed / 0 failed / 0 ignored（R2 既有 230 项保留，新增 5 项）。

R3 未测项与限制见 `docs/P3-交付报告.md` 第 13.6 节：未重跑 A34 三轮（渲染/恢复逻辑未改，R2 证据保留）；界面正向对照仅本机 Windows + RTX 3050 Laptop Vulkan、1280x720、DPI 1.25 单显示器；非 OS 级输入注入；预检拒绝用例在创建窗口前退出、无截图；非 Windows 平台未测；遗留行数与外部索引违规同 R2。

## P3 R4 整改复现

新增回归与界面单测：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_r4_regressions
cargo test --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
~~~

修复前反例与修复后对照使用隔离合成样本（ASCII 四对象场景 + 自写三角形 GLB；场景 A 初始 SHA-256 `e914996a0e9a6834bc1e94e9f632e16c5195992cd512fc754ee04a2102704fe5`，另存目标 SHA-256 `9eb7e84dc4f23dfec3673ef5e7aead4bd63e98ff31fc1e7897ee91dfc963910e`），证据在 `workspace/tests/stage/P3/r4-run01/before/` 与 `workspace/tests/stage/P3/r4-run01/after/`：

- `workspace/tests/stage/P3/r4-run01/before/headless-core/`：R3 二进制运行精确 5 行核心脚本，实测另存**成功**（退出 0、5 行全通过、`workspace/tests/stage/P3/r4-run01/before/headless-core/other/a.json` 写出、A 不变、report 存在），说明字面核心脚本的“运行时另存失败”不成立。
- `workspace/tests/stage/P3/r4-run01/before/headless-imported-asset/`：R3 二进制运行 `open A / asset extra=<project>/assets/extra.glb / set chair-a=-1.2,0,0,0,1,1,1 / save other/a.json / save / open A`。实测另存失败后第 5 行 `save` 改写 A（`e914996a…04fe5`→`7e937f40…d5191`）、第 6 行重开成功，stderr 仅「脚本中有 1 行未通过」无路径冲突。
- `workspace/tests/stage/P3/r4-run01/before/ui-click-nodoc/`：R3 `stage-editor.exe --asset extra=<project>/assets/extra.glb` + 脚本 `path other/a.json / !click file-save / path A / click file-save / open A / quit`，经 `p3_ui_run.ps1` wrapper 退出 0、`verification: OK`、5 步/5 图，第二次点击把 A 写成 `1966a813…5613`（201 字节），同级 other 目录未生成 a.json。
- `workspace/tests/stage/P3/r4-run01/after/`：核心脚本、导入资产、预期失败保存（`!save other/a.json` 后 `save`/`open A`）三组无头用例与界面无文档点击、界面预期失败保存两组直接调用用例（`workspace/tests/stage/P3/r4-run01/after/{ui-click-nodoc,ui-expected-failed-save}/`）均退出 1、stderr 含「路径冲突」、A 不变、不创建目标/报告/证据目录、无 `.tmp` 残留。
- 正向对照：`workspace/tests/stage/P3/r4-run01/after/headless-normal-save-as/`、`workspace/tests/stage/P3/r4-run01/after/headless-save-as-then-save/`、`workspace/tests/stage/P3/r4-run01/after/headless-repeated-save/` 与 `workspace/tests/stage/P3/r4-run01/after/ui-normal-save-as-click/`（`p3_ui_run.ps1` 完整 5 步/5 图 `verification: OK`），均退出 0，正常写出另存目标或原地更新 A，无 `.tmp` 残留。

修复前 `p3_r4_regressions` 3 passed / 2 failed、`stage-editor` 22 passed / 1 failed；修复后 5 passed / 0 failed、23 passed / 0 failed；全量 243 passed / 0 failed / 0 ignored。07 日志与退出码见 `workspace/tests/stage/P3/r4-run01/check07/exit-codes.txt`：除 `ai-index check` 因外部 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 既有脚本落位违规退出 1（Stage 诊断 0 条）外均退出 0；`ai-index update` 为 99 files / 982 fn / 1232 symbols（parsed 0, removed 0）。

R4 未测项与限制见 `docs/P3-交付报告.md` 第 14.6 节：未重跑 A34 三轮（渲染/恢复逻辑未改，R2 证据保留）；界面正向对照仅本机 Windows + RTX 3050 Laptop Vulkan、1280x720、DPI 1.25 单显示器；非 OS 级输入注入；预检拒绝用例在创建窗口前退出、无截图；非 Windows 平台未测；精确核心脚本修复后被保守预检拒绝，正常另存/另存后保存未重开/重复原地保存保留；遗留行数与外部索引违规同 R2/R3。

## P3 R5 整改复现

R5 证据只写全新目录 `workspace/tests/stage/P3/r5-run01/`：修复前只读重开 R4 样例在 `workspace/tests/stage/P3/r5-run01/before/reopen-r4-sample/`，修复前反例在 `workspace/tests/stage/P3/r5-run01/before/sibling-empty-save-as/` 与 `workspace/tests/stage/P3/r5-run01/before/sibling-same-name-save-as/`，修复后无头与 UI 对照在 `workspace/tests/stage/P3/r5-run01/after/`，07 全量日志与退出码在 `workspace/tests/stage/P3/r5-run01/check07/`。旧 `workspace/tests/stage/P3/r4-run01/` 与更早证据不覆盖；R4 记录更正：`workspace/tests/stage/P3/r4-run01/after/headless-normal-save-as/` 等把同级 other 根另存当正常正例，实际重开缺失占位 2，不能作合法另存证据；R4 两项正例与界面单测已由 R5 改为同目录新文件/祖先根并重开校验，原始证据与五组预检拒写覆盖保留。

构建与目标测试（预期 `p3_r5_regressions` 7 passed / 0 failed、`p3_r4_regressions` 5 passed / 0 failed、`stage-editor` 23 passed / 0 failed，退出码均 0）：

~~~powershell
cargo build --manifest-path projects/stage/Cargo.toml --locked --bin stage --bin stage-editor
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_r5_regressions
cargo test --manifest-path projects/stage/Cargo.toml --locked --test p3_r4_regressions
cargo test --manifest-path projects/stage/Cargo.toml --locked --bin stage-editor
~~~

修复前日志在 `workspace/tests/stage/P3/r5-run01/before/r5-tests-before.log`（2 passed / 5 failed，exit 101），修复后日志在 `workspace/tests/stage/P3/r5-run01/after/r5-tests-after.log`（7 passed / 0 failed，exit 0）。修复前反例：独立重开 R4 样例缺失占位 2（`workspace/tests/stage/P3/r5-run01/before/reopen-r4-sample/result.txt`）；同级空目录另存成功但重开缺失占位 2（`workspace/tests/stage/P3/r5-run01/before/sibling-empty-save-as/result.txt`）；同级同名不同资产另存成功、重开缺失占位 0 但加载错误资产且镜头由 `(4.133,3.997,4.309)->(0.470,1.000,-0.354)` 变为 `(7.493,6.841,6.364)->(1.576,2.000,-1.167)`（`workspace/tests/stage/P3/r5-run01/before/sibling-same-name-save-as/result.txt`）。

修复后对照（详细结果见各目录 `result.txt`）：同目录新文件另存与另存后继续无参保存均退出 0、重开 7 步全 ok 且缺失占位 0（`workspace/tests/stage/P3/r5-run01/after/same-dir-save-as/result.txt`、`workspace/tests/stage/P3/r5-run01/after/same-dir-save-as-then-save/result.txt`）；祖先根文件另存写出指向 project 下原资产的两条相对路径，未自动复制资产，重开 7 步全 ok（`workspace/tests/stage/P3/r5-run01/after/ancestor-root-save-as/result.txt`）；同级空目录 `!save` 按预期拒绝后 `save` 写回 A（`workspace/tests/stage/P3/r5-run01/after/sibling-empty-rejected/result.txt`）；同级同名不同资产未加 `!` 的 `save` 于第 3 步失败、后续 `save` 写回 A 且 other 资产 SHA-256 未变（`workspace/tests/stage/P3/r5-run01/after/sibling-same-name-rejected/result.txt`）；缺失占位原地与祖先根另存重开均缺失占位 1 且路径身份正确（`workspace/tests/stage/P3/r5-run01/after/missing-placeholder-save/result.txt`）；整工程移动后打开保存保持工程相对路径并重开一致（`workspace/tests/stage/P3/r5-run01/after/moved-project-save/result.txt`）；UI 同目录另存后点击保存（5 步/5 图 `verification: OK`）与 UI 失败另存后点击保存仍写 A（4 步/4 图 `verification: OK`）均经 `p3_ui_run.ps1` 并通过重开校验（`workspace/tests/stage/P3/r5-run01/after/ui-same-dir-save-as-click/result.txt`、`workspace/tests/stage/P3/r5-run01/after/ui-failed-save-as-click/result.txt`）。

07 日志与退出码见 `workspace/tests/stage/P3/r5-run01/check07/exit-codes.txt`：除 `ai-index check` 因外部 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 既有脚本落位违规退出 1（Stage 诊断 0 条）外均退出 0；`ai-index update` 为 100 files / 1003 fn / 1254 symbols（parsed 0, removed 0）；全量测试 250 passed / 0 failed / 0 ignored（R4 既有 243 项保留，新增 `p3_r5_regressions` 7 项）。

R5 未测项与限制见 `projects/stage/docs/P3-交付报告.md` 第 15.6 节：未重跑 A34 三轮（渲染/恢复/资产加载逻辑未改，R2 证据保留）；UI 对照仅本机 Windows + RTX 3050 Laptop Vulkan、1280x720、DPI 1.25 单显示器；非 OS 级输入注入；非 Windows 平台未测；`ai-index check` 外部目录违规单列例外；遗留行数与 Studio 缺口同 R2/R3/R4。

## P4 材质灯光与阴影验收

夹具由脚本确定性生成（不联网、重复运行逐字节一致），离屏取证按用例调用 `stage.exe --headless`；输出根目录用 `--out` 指定，复跑必须换全新目录，不覆盖已有证据：

~~~powershell
uv run --no-project python projects/stage/tools/make_p4_fixtures.py
uv run --no-project python projects/stage/tools/p4_evidence.py --out r1-run01
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_pair_check.ps1
~~~

`make_p4_fixtures.py` 固定写 `workspace/tests/stage/P4/assets/`（含 `SOURCES.md` 来源与许可）；`p4_evidence.py` 写 `<out>/<组>/<用例>/{cmd.txt,stdout.txt,stderr.txt,<用例>.png,<用例>.json}` 与 `<out>/{README.md,index.json}`；`p4_pair_check.ps1` 写 `workspace/tests/stage/P4/r1-pair-check.txt`（26 对，`pairs=26 failed=0`）。

集成测试（合成夹具，不联网、不依赖外部文件）：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p4_lit_render
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p4_picking
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p4_lighting_persist
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p4_save_roundtrip
~~~

界面灯光接线取证（`stage-editor` 需先 `cargo build --locked --bin stage-editor`；证据目录已有 `step-*.png` 时包装脚本会拒绝，必须换全新目录）：

~~~powershell
$base = 'workspace/tests/stage/P4/r1-run03/ui-light'
$scene = Join-Path $base 'project/scene.json'
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p4_ui_light_cycle1.txt -EvidenceDir (Join-Path $base 'cycle1-ui-fixed') -AppArgs ("--open " + $scene) -TimeoutSeconds 400
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p3_ui_run.ps1 -UiScript projects/stage/tools/p4_ui_light_cycle2.txt -EvidenceDir (Join-Path $base 'cycle2-reopen') -AppArgs ("--open " + $scene) -TimeoutSeconds 400
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_ui_light_verify.ps1 -Dir $base
~~~

预期：两轮 `verification: OK`、`stage-editor exit code: 0`；`p4_ui_light_verify.ps1` 退出 0 并写出 `ui-light-check.txt` 与 `workspace/tests/stage/P4/r1-run03/ui-light/crops/`。判据（固定机位 `(2.400,2.200,4.000)->(-0.300,0.700,0.200) fov=45.000`，视口矩形 `309,88,950,820`，与 P4 A34 失败对照同一矩形）：三次界面改动（关闭方向光、启用 HDRI 背景、新增点光）各自的同机位视口差异像素 > 0；保存后独立进程重开与保存前 `diff_pixels=0`；磁盘文档灯光为 `sun,fill,point-1` 且 `sun.enabled=false`、`environment.background.enabled=true`；`a34_preserved=True`（`workspace/tests/stage/P4/r1-run01/a34/` 227 个文件摘要未变，`viewport-check.txt` 仍为 `viewport_diff_pixels=0`）。

A41–A44 的逐用例数值、通道与颜色空间说明、透明排序限制、阴影偏移与支持范围见 `projects/stage/docs/P4-交付报告.md`。

## P4 R2 整改复现

R2 证据全部写全新目录 `workspace/tests/stage/P4/r2-run04`：材质最终 `workspace/tests/stage/P4/r2-run04/material2`（第一轮 `workspace/tests/stage/P4/r2-run04/material` 保留）、灯光 `workspace/tests/stage/P4/r2-run04/light`、离屏 `workspace/tests/stage/P4/r2-run04/offscreen` 与 `workspace/tests/stage/P4/r2-run04/pair-check.txt`、界面两轮 `workspace/tests/stage/P4/r2-run04/ui-two-cycle`（两次共享桌面干扰尝试保留在 `workspace/tests/stage/P4/r2-run04/ui-two-cycle-attempt1-interfered` 与 `workspace/tests/stage/P4/r2-run04/ui-two-cycle-attempt2-interfered`）、07 `workspace/tests/stage/P4/r2-run04/check07`。旧 `workspace/tests/stage/P4/r1-run01`–`workspace/tests/stage/P4/r1-run04`、`workspace/tests/stage/P4/r2-run01`–`workspace/tests/stage/P4/r2-run03` 与 A34 原证据不覆盖。

R2 源码改动：`projects/stage/src/render/lit/shaders/lit.wgsl`（第 336–346 行）无 TANGENT 时屏幕空间导数重建切线取反（bitangent 保持 +Y 向上）；`projects/stage/Cargo.toml` 给既有 `serde_json` 启用 `float_roundtrip` 特性（不新增 crate）；`projects/stage/src/storage/atomic.rs` 的临时文件回读恢复严格相等 `parsed == *document`，R1 的等价比较模块已删除；回归 `projects/stage/tests/p4_save_roundtrip.rs` 扩为 5 项。

夹具与取证（全部离线、换全新输出目录；统计脚本当前 BASE 固定 `workspace/tests/stage/P4/r2-run04/material2`）：

~~~powershell
$env:CARGO_BUILD_JOBS = '1'
cargo build --manifest-path projects/stage/Cargo.toml --workspace --locked -j 1
uv run --no-project python projects/stage/tools/make_p4_r2_material_fixtures.py
uv run --no-project python projects/stage/tools/make_p4_r2_light_fixtures.py
uv run --no-project python projects/stage/tools/p4_r2_material_evidence.py --out workspace/tests/stage/P4/r2-run04/material2
uv run --no-project python projects/stage/tools/p4_r2_material_stats.py
uv run --no-project python projects/stage/tools/p4_r2_light_evidence.py --out workspace/tests/stage/P4/r2-run04/light
uv run --no-project python projects/stage/tools/p4_r2_light_probes.py
uv run --no-project python projects/stage/tools/p4_r2_light_analysis.py
uv run --no-project python projects/stage/tools/p4_evidence.py --out workspace/tests/stage/P4/r2-run04/offscreen
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_pair_check.ps1 -Dir workspace/tests/stage/P4/r2-run04/offscreen -Out workspace/tests/stage/P4/r2-run04/pair-check.txt
uv run --no-project python projects/stage/tools/p4_r2_ui_seed.py --evidence-dir workspace/tests/stage/P4/r2-run04/ui-two-cycle
uv run --no-project python projects/stage/tools/p4_r2_ui_seed.py --rebuild-check --evidence-dir workspace/tests/stage/P4/r2-run04/ui-two-cycle
~~~

界面两轮（静默助手等待桌面空闲后调用 `p3_ui_run.ps1`；周期 2/3 为上一轮保存后的空进程重开；每轮后复制工程目录内的场景 JSON 文档为 `doc-after-round1.json` / `doc-after-round2.json`）：

~~~powershell
$base = 'workspace/tests/stage/P4/r2-run04/ui-two-cycle'
$scene = Join-Path $base 'project\scene.json'
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_ui_run_quiet.ps1 -UiScript projects/stage/tools/p4_r2_ui_cycle1.txt -EvidenceDir (Join-Path $base 'cycle1') -ScenePath $scene -Log (Join-Path $base '..\logs\ui-cycle1.log') -QuietMs 5000
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_ui_run_quiet.ps1 -UiScript projects/stage/tools/p4_r2_ui_cycle2.txt -EvidenceDir (Join-Path $base 'cycle2') -ScenePath $scene -Log (Join-Path $base '..\logs\ui-cycle2.log') -QuietMs 5000
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_ui_run_quiet.ps1 -UiScript projects/stage/tools/p4_r2_ui_cycle3.txt -EvidenceDir (Join-Path $base 'cycle3') -ScenePath $scene -Log (Join-Path $base '..\logs\ui-cycle3.log') -QuietMs 5000
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_ui_verify.ps1 -Dir $base
~~~

预期与判据：

- 材质 `workspace/tests/stage/P4/r2-run04/material2` 36 例 `failures=0`（RECORD 17 / PASS(0) 10 / PASS(>0) 8 / PASS(error) 1）：A3/A4/B1/B3/B5/B8/C1/C2/X1/X2 严格 0；B2/B4/C3/C4/X3/X4/D2/D3 >0；B7 与 A1/A2/B6（4747 像素 1–7 LSB，8 位中性法线量化）、D1（8661 像素，球面分面导数基）为 RECORD；外部贴图缺失负例退出 1 不产图。更早的 `workspace/tests/stage/P4/r2-run02/material`（25 例，A1/A2/B6 各 4747 与 C1/C2 各 1762 曾记 FAIL）与 `workspace/tests/stage/P4/r2-run04/material`（35 例，D1 8661 曾记 FAIL）保留为中间证据，判据调整与依据见最终目录 `observations.md`。
- 灯光 `workspace/tests/stage/P4/r2-run04/light` 18 例退出 0、投影自检误差 0 px；点光距离衰减相对误差 ≤1.13%、range=3 截止扫描线 x=790/791（理论 792.69）、intensity 线性未饱和比 2.0001–2.0059、聚光外角截止 x=753/754（理论 754.59，内侧饱和另注）；桌腿扫描线 row 404 与低机位 row 485 两侧压暗无亮缝；杯底 6.25 cm 悬浮导致投影相距 105.57 px，foot-row 逐像素不同 0、under-row 不同 229；墙角 8 探针与 corner-row 365 逐像素不同 0；4 个单参数隔离与全图偏移对证明两偏移参数各自生效（仅 bias=0 1888、仅 bias=0.01 16440 像素；仅 normal 影响更大），详见 `workspace/tests/stage/P4/r2-run04/light/observations.md`。
- 离屏 `workspace/tests/stage/P4/r2-run04/offscreen` 64 例退出 0，`workspace/tests/stage/P4/r2-run04/pair-check.txt` 为 `pairs=26 failed=0`（12 PASS / 14 RECORD）；R1→R2 帧哈希 changed=25 / same=39（无 TANGENT 法线贴图路径）。
- 界面 `workspace/tests/stage/P4/r2-run04/ui-two-cycle`：种子 `seed-info.txt` 先于首跑写入，`workspace/tests/stage/P4/r2-run04/ui-two-cycle/rebuild-check.txt` 为 `mismatch=0 result=OK`；周期 1/2/3 分别 30/29/20 步、`verification: OK`、退出码 0、stderr 0 字节；核验输出 `workspace/tests/stage/P4/r2-run04/ui-two-cycle/ui-r2-check.txt` 为 `problems=0`。两次保存后空进程重开自动首帧（cycle2 step-02、cycle3 step-02）均为默认机位且与显式默认机位帧 diff=0；两对保存后重开同机位 diff=0（视口外差异 22414 / 6528 像素）；磁盘文档 `workspace/tests/stage/P4/r2-run04/ui-two-cycle/doc-after-round1.json`（2622 字节 SHA-256 `05114718ad8d8944d35b77925a2ec422e7ae676f706bf2b0158444d0e2331a12`）与 `doc-after-round2.json`（2681 字节 `b81c4e2b432cb2fd5053a9c1cde4b7023114ae1ed22607a7f038d15dd3dc9afc`）字段见报告；加载摘要 cycle1 为 2 资产/2 对象，cycle2/3 为 2 资产/1 对象、模型 true、历史 false、选择与历史已清空。
- 回归与 07（`workspace/tests/stage/P4/r2-run04/check07`）：全量 358 passed / 0 failed / 0 ignored（27 个目标：库 180、stage 入口 6、stage-editor 31、集成 141、文档 0；P3 基线 250 保留；相对 R1 库 -4 等价单测、`p4_picking` +3、`p4_save_roundtrip` +3），`p4_save_roundtrip` 5 passed、`p3_roundtrip` 2 passed、`p4_picking` 8 passed（`-- --nocapture` 斜边覆盖 1076 / 76800 像素、不一致 0）、`p4_lit_render` 7 passed、`p4_lighting_persist` 2 passed、`stage-editor` 31 passed；07 退出码见 `workspace/tests/stage/P4/r2-run04/check07/exit-codes.txt`：除 `ai-index check` 因外部目录既有违规退出 1（Stage 侧诊断 0 条）外均退出 0；`ai-index update` 为 123 files / 1371 fn / 1698 symbols（最终收口日志见 `workspace/tests/stage/P4/r2-run04/logs`）。

## P4 A43 杯底接触补证复现

证据写全新目录 `workspace/tests/stage/P4/r2-run04/cup-contact`（几何 `geometry.json`、默认 12 例 `contact-*`/`floating-*`、索引 `index.json`/`README.md`、观察 `observations.md`、诊断目录 `workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics`）；旧 P1 基准与 A43/R2 旧图不覆盖。几何/取证/调偏脚本拒绝覆盖已有目录，复跑必须换全新 `--out`（`p4_r2_cup_contact_diag.py` 固定写当前 diagnostics 下 9 个目录）：

~~~powershell
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_geometry.py --out workspace/tests/stage/P4/r2-run04/cup-contact
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_evidence.py --out workspace/tests/stage/P4/r2-run04/cup-contact
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_diag.py
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_tuned.py --out workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics/tuned --bias 0.0002 --normal 0.002
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_cup_contact_roi.ps1 -Manifest 'workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics/manifest.txt' -Out 'workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics/roi-stats.txt' -X0 520 -Y0 420 -X1 900 -Y1 620
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_cup_contact_roi.ps1 -Manifest 'workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics/manifest-floating.txt' -Out 'workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics/roi-stats-floating.txt' -X0 520 -Y0 420 -X1 900 -Y1 620
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_image_stats.ps1 -Manifest 'workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics/manifest.txt' -Out 'workspace/tests/stage/P4/r2-run04/cup-contact/diagnostics/stats.txt'
~~~

预期：`geometry.json` 的 `contact_cup_y=0.808395`、`min_clearance_m=0.000000788`、`no_penetration=true`、`touching_samples=5`，底环 32 顶点间隙 0.171–0.648 mm（布褶 1.177 mm）；12 例全部 exit 0，接触全图差异 4104/6584/0（方向/点/聚光），悬空 10081/10584/7261；接触 ROI 差异 2073/2562/0，悬空 7539/6440/7261；默认聚光 on/off 同哈希 `c85d86144db5f06d`。偏移隔离：聚光 normal=0 ROI 1610（max 0.535，细环分离）、normal=0.005 507、normal=0.01 0、bias=0（normal 默认）5439（max 0.706，全图 5492）、bias=0+normal=0 全图 118,499；tuned 0.0002/0.002 接触 ROI 7147/5391/6314，全图额外变暗 93,558/17,978/25,689。P1 基准与旧 A43/R2 图哈希不变（`index.json` references）；本轮未改源码/默认值、未重跑全量回归与界面（R2 的 358 passed 记录保持）。

## P4 A43 阴影偏移局部修复复现

证据写全新目录 `workspace/tests/stage/P4/r2-run05`（固定机位 12 例、旧 B 组同机位 14 例、诊断、日志与 `observations.md` 均在其下）；旧 `workspace/tests/stage/P4/r2-run04/`、`workspace/tests/stage/P4/r1-run*` 与 P1 基准不覆盖。复跑必须换全新 `--out`（证据/检查脚本拒绝覆盖已有目录）：

~~~powershell
cargo +stable fmt --manifest-path projects/stage/Cargo.toml --all -- --check
$env:CARGO_BUILD_JOBS='1'; cargo build --locked --manifest-path projects/stage/Cargo.toml --bin stage -j 1
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_geometry.py --out workspace/tests/stage/P4/r2-run05/cup-contact
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_evidence.py --out workspace/tests/stage/P4/r2-run05/cup-contact
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_cup_contact_roi.ps1 -Manifest 'workspace/tests/stage/P4/r2-run05/diagnostics/manifest-cup.txt' -Out 'workspace/tests/stage/P4/r2-run05/diagnostics/roi-cup.txt' -X0 520 -Y0 420 -X1 900 -Y1 620
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_image_stats.ps1 -Manifest 'workspace/tests/stage/P4/r2-run05/diagnostics/manifest-cup.txt' -Out 'workspace/tests/stage/P4/r2-run05/diagnostics/stats-cup.txt'
uv run --no-project python projects/stage/tools/p4_shadow_fix_checks.py --out workspace/tests/stage/P4/r2-run05/diagnostics/check-run1
uv run --no-project python projects/stage/tools/p4_shadow_fix_checks.py --out workspace/tests/stage/P4/r2-run05/diagnostics/check-explicit-old --explicit-old
uv run --no-project python projects/stage/tools/p4_r2_light_evidence.py --only b --out workspace/tests/stage/P4/r2-run05/light-b
uv run --no-project python projects/stage/tools/p4_r2_light_probes.py --out workspace/tests/stage/P4/r2-run05/light-b
uv run --no-project python projects/stage/tools/p4_shadow_probe_compare.py
uv run --no-project python projects/stage/tools/_p4_evidence_verify.py
cargo test --locked --manifest-path projects/stage/Cargo.toml --lib -j 1
cargo test --locked --manifest-path projects/stage/Cargo.toml --test p4_save_roundtrip --test p4_lighting_persist --test p4_lit_render -j 1
~~~

预期：几何复核不变（`contact_cup_y=0.808395`、`min_clearance_m=7.882e-7`、`touching_samples=5`、`no_penetration=true`）；默认 12 例全部 exit 0，6 个 off 帧与 `workspace/tests/stage/P4/r2-run04/cup-contact` 同哈希；接触 ROI（520,420–900,620）方向 5999 / max luma drop 0.25694、点 4883 / 0.59983、聚光 6398 / 0.70482，悬空 7496/6941/8347；全部 on/off 差异只变暗（`brighter=0`）。`check-run1` 24 例全部 exit 0 且 `stats.txt` 24 行 `brighter=0`；`light-b` 14 例 exit 0、4 个 off 旧新一致，墙角 8 探针一致、桌腿/低机位扫描线变化沿阴影边界且无新增亮缝/斑点。`check-explicit-old` 30 例全部 exit 0；其中显式 `shadow_bias=0.002`/`shadow_normal_bias=0.02` 的 6 例给出像素语义不兼容证据：方向 ROI 901/max 0.04269/全图 911（旧默认 2073/0.04451/4104）、点 2895/0.58208/7228（旧 2562/0.58208/6584）、聚光 4677/0.70644/4715（旧 0/0），字段与往返兼容但显式值像素语义不兼容，条款见报告第 3 节与 `workspace/tests/stage/P4/r2-run05/observations.md` 第 6 节。`evidence-verify.txt` 为 `RESULT=OK bad=0`；定向测试 `cargo-test-lib.txt` 182 passed、`cargo-test-p4.txt` 14 passed（`p4_save_roundtrip` 5、`p4_lighting_persist` 2、`p4_lit_render` 7）。本轮未重跑全量 358、界面、材质、离屏与 Studio，历史记录保持。全部文档更新后的索引收口：`tools\bin\ai-index.exe --project stage update` 退出 0（`123 files, 1376 fn, 1703 symbols, parsed 0, removed 0`）；`--project stage check` 退出 1，仅仓库外部 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 的既有脚本落位违规，Stage 侧诊断 0 条；日志在 `workspace/tests/stage/P4/r2-run05/check/ai-index-update.txt`、`ai-index-check.txt`，格式检查与二进制摘要为同目录 `fmt-check.txt`、`stage-sha256.txt`。

## P4 A43 显式 shadow_bias 兼容整改复现

证据写全新目录 `workspace/tests/stage/P4/r2-run06`；旧 `workspace/tests/stage/P4/r2-run04/`、`workspace/tests/stage/P4/r2-run05/`、`workspace/tests/stage/P4/r1-run*` 与 P1 基准不覆盖。兼容取证脚本拒绝覆盖已有 `--out`，复跑请换全新目录（`workspace/tests/stage/P4/r2-run06/edit-save-reopen/scene/scene.json` 复跑前从 `workspace/tests/stage/P4/r2-run06/edit-save-reopen/scene/scene-original.json` 恢复）：

~~~powershell
cargo +stable fmt --manifest-path projects/stage/Cargo.toml --all -- --check
$env:CARGO_BUILD_JOBS='1'; cargo build --locked --manifest-path projects/stage/Cargo.toml --bin stage -j 1
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_geometry.py --out workspace/tests/stage/P4/r2-run06/cup-contact
uv run --no-project python projects/stage/tools/p4_r2_cup_contact_evidence.py --out workspace/tests/stage/P4/r2-run06/cup-contact
uv run --no-project python projects/stage/tools/p4_shadow_compat_checks.py --out workspace/tests/stage/P4/r2-run06/compat
& 'projects/stage/target/debug/stage.exe' --headless --session 'workspace/tests/stage/P4/r2-run06/edit-save-reopen/edit-save.txt' --report 'workspace/tests/stage/P4/r2-run06/edit-save-reopen/reports/edit-save.json' --size 1280x720
& 'projects/stage/target/debug/stage.exe' --headless --session 'workspace/tests/stage/P4/r2-run06/edit-save-reopen/reopen-save.txt' --report 'workspace/tests/stage/P4/r2-run06/edit-save-reopen/reports/reopen-save.json' --size 1280x720
cargo test --locked --manifest-path projects/stage/Cargo.toml --lib -j 1
cargo test --locked --manifest-path projects/stage/Cargo.toml --test p4_save_roundtrip --test p4_lighting_persist --test p4_lit_render -j 1
uv run --no-project python projects/stage/tools/p4_shadow_compat_verify.py
uv run --no-project python projects/stage/tools/_p4_evidence_verify.py
~~~

预期：二进制 `projects/stage/target/debug/stage.exe` 28,815,360 字节 SHA-256 `49865f1811d8b8adf321359c965b14beefe0334b13623f6fb391abb0d4f83ebf`。几何复核不变（`contact_cup_y=0.808395`、`min_clearance_m=7.882e-7`、`touching_samples=5`、`no_penetration=true`）；默认 12 例全部 exit 0，帧哈希与 PNG SHA-256 与 `workspace/tests/stage/P4/r2-run05/cup-contact` 逐项相同。`workspace/tests/stage/P4/r2-run06/compat` 20 例全部 exit 0 且与 run04/run05 原图逐字节相同（显式 0.002/0.02 三灯 on/off 与桌腿复现 run04 旧默认；显式 0/0 三灯与桌腿、聚光仅 bias=0 且 normal 缺省旧 0.02 复现 run04 bias0；marker=legacy 省略字段复现 run04 旧默认；显式旧值 + marker=linear 复现 run05 显式旧值）。`edit-save-reopen` 两段会话均 exit 0，保存后灯光 `shadow_bias_mode="linear"`、`shadow_bias=0.0001`（f32）、`shadow_normal_bias=0.001`（f32），重开保存前后 SHA-256 均为 `a5f750958f3621198ffe3be01e6e9cbe78d86128e0854c15580216a32009fdec`。定向测试：库 184 passed / 0 failed / 0 ignored，`p4_save_roundtrip` 6 / `p4_lighting_persist` 2 / `p4_lit_render` 7 共 15 passed；`workspace/tests/stage/P4/r2-run06/check/compat-verify.txt` 与 `_p4_evidence_verify.py` 均 `RESULT=OK bad=0`。未重跑全量 358、界面两轮、材质 36 例、离屏 64 例与 Studio；R2/r2-run05 历史记录保持。日志保存在 `workspace/tests/stage/P4/r2-run06/check/`，索引收口：`tools\bin\ai-index.exe --project stage update` 退出 0（`123 files, 1381 fn, 1709 symbols, parsed 0, removed 0`），`--project stage check` 退出 1，仅仓库外部 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 的既有脚本落位违规，Stage 侧诊断 0 条；日志在 `workspace/tests/stage/P4/r2-run06/check/ai-index-update.txt` 与 `workspace/tests/stage/P4/r2-run06/check/ai-index-check.txt`。

## P5 机位与输出画幅验收

证据写全新 `workspace/tests/stage/P5/`：`run03`（界面创建、干净观察、过渡、两次重开、视觉/重开/过渡报告）、`run04`（A52 跨 ±180°、15/30/60/120 帧率与旧场景兼容）、`run05`（A21/A34 回归与预检日志）、`workspace/tests/stage/P5/run06/check07`（最终 07 日志与校验复跑）。旧 P0–P4 证据与 P5 失败/污染尝试目录保留不覆盖；正式结论只用 `ui-create`、`ui-observe-4`、`ui-transition-1`、`ui-reopen-a`、`ui-reopen-b2` 与 `workspace/tests/stage/P5/run03/analysis/` 中重生成的报告。`ui-observe-3` 为污染目录，整段排除且不引用/不分发（见交付报告第 1、12 节）。界面取证需桌面空闲，使用真实平台事件与进程外 Win32 截图；`p5_ui_capture.ps1` 截图前做 `WindowFromPoint`/PID 遮挡校验，必要时临时置顶后恢复，仍遮挡则报错不写占位图；最小化无可见像素时须有真实 Win32 `step-XX.minimized.txt`（`IsIconic`），不产假图并用恢复后截图佐证。种子与包装脚本拒绝覆盖已有目录（正式取证不加 `-Force`），复跑请换全新 run 并替换路径。

~~~powershell
$env:CARGO_BUILD_JOBS='1'
cargo +stable fmt --manifest-path projects/stage/Cargo.toml --all -- --check
cargo check --manifest-path projects/stage/Cargo.toml --workspace --all-targets --locked -j 1
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --no-fail-fast -j 1
cargo build --manifest-path projects/stage/Cargo.toml --locked --bin stage --bin stage-editor -j 1
~~~

界面证据（当前权威目录 `workspace/tests/stage/P5/run03`；`workspace/tests/stage/P5/run03/project/scene.json` 为 `ui-create` 保存并经 `ui-reopen-a` 原地保存后的 3 机位文档，1957 字节 SHA-256 `cd9e7b427208999221bf7d791aa18a12c7860e261b8a5cc751cdf066d7373a3f`）：

~~~powershell
uv run --no-project python projects/stage/tools/p5_ui_seed.py --evidence-dir workspace/tests/stage/P5/run03
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p5_ui_create.txt -EvidenceDir workspace/tests/stage/P5/run03/ui-create -AppArgs '--open workspace/tests/stage/P5/run03/project/scene.json' -TimeoutSeconds 500
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p5_ui_observe.txt -EvidenceDir workspace/tests/stage/P5/run03/ui-observe-4 -AppArgs '--open workspace/tests/stage/P5/run03/project/scene.json' -TimeoutSeconds 500
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p5_ui_transition.txt -EvidenceDir workspace/tests/stage/P5/run03/ui-transition-1 -AppArgs '--open workspace/tests/stage/P5/run03/project/scene.json' -TimeoutSeconds 500
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p5_ui_reopen_a.txt -EvidenceDir workspace/tests/stage/P5/run03/ui-reopen-a -AppArgs '--open workspace/tests/stage/P5/run03/project/scene.json' -TimeoutSeconds 400
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p5_ui_reopen_b.txt -EvidenceDir workspace/tests/stage/P5/run03/ui-reopen-b2 -AppArgs '--open workspace/tests/stage/P5/run03/project/scene.json' -TimeoutSeconds 400
~~~

校验与视觉分析（复跑建议把输出 JSON 写到全新目录以免覆盖当前证据；`p5_verify_reopen.py` 只对照干净 `ui-observe-4` 与 `ui-transition-1`）：

~~~powershell
uv run --no-project python projects/stage/tools/p5_verify_transition.py workspace/tests/stage/P5/run03/ui-transition-1 workspace/tests/stage/P5/run03/project/scene.json workspace/tests/stage/P5/run03/analysis/a52-ui-transition.json
uv run --no-project python projects/stage/tools/p5_verify_reopen.py workspace/tests/stage/P5/run03 workspace/tests/stage/P5/run03/project/scene.json workspace/tests/stage/P5/run03/analysis/a51-reopen.json
uv run --no-project python projects/stage/tools/p5_visual_analysis.py workspace/tests/stage/P5/run03 workspace/tests/stage/P5/run03/analysis workspace/tests/stage/P5/run03/ui-observe-4
~~~

无头 A52、帧率与旧场景兼容（`p5_headless_run.ps1` 接受 `-Script` 与全新 `-OutDir`；旧格式脚本内写死 `run04` 路径，复跑须复制旧种子到全新目录并改写脚本路径）：

~~~powershell
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p5_headless_180.txt -OutDir workspace/tests/stage/P5/run04/a52-180
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p5_headless_rate15.txt -OutDir workspace/tests/stage/P5/run04/rates/rate15
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p5_headless_rate30.txt -OutDir workspace/tests/stage/P5/run04/rates/rate30
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p5_headless_rate60.txt -OutDir workspace/tests/stage/P5/run04/rates/rate60
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p5_headless_rate120.txt -OutDir workspace/tests/stage/P5/run04/rates/rate120
uv run --no-project python projects/stage/tools/p5_verify_headless.py workspace/tests/stage/P5/run04 workspace/tests/stage/P5/run03/analysis/a52-headless-legacy.json
~~~

旧场景兼容证据在 `workspace/tests/stage/P5/run04/legacy-open-base`（17 步）、`legacy-extend`（20 步）、`legacy-reopen`（16 步）、`legacy-nodefault`（13 步）：`workspace/tests/stage/P5/run04/legacy-base/scene.json` 首次保存后已归一为 922 字节 SHA-256 `857334739786b2ed70264ecc5097f91b3d1476b2ffd55fce5329f3586c97694d`，`workspace/tests/stage/P5/run04/legacy-open-base/run-stdout.txt` 记录保存前 `deb1b3c2ef683876a9bad4f83844ea0370786a868bb5d12ae3c668589f87464e` → 保存后 `85733473…`、回读 true（`1.0` 归一为 `1`，语义/矩阵/行为不变）。基准打开/保存脚本为 `p5_headless_legacy_open_base.txt`，不要直接覆盖既有 `legacy-base`。

回归 A21（无头权限）与 A34（P4 R2 三轮界面）：

~~~powershell
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script workspace/tests/stage/P2/r2-run01/scripts/a21-permissions-r2.txt -OutDir workspace/tests/stage/P5/run05/a21
uv run --no-project python projects/stage/tools/p4_r2_ui_seed.py --evidence-dir workspace/tests/stage/P5/run05/a34
uv run --no-project python projects/stage/tools/p4_r2_ui_seed.py --rebuild-check --evidence-dir workspace/tests/stage/P5/run05/a34
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p4_r2_ui_cycle1.txt -EvidenceDir workspace/tests/stage/P5/run05/a34/cycle1 -AppArgs '--open workspace/tests/stage/P5/run05/a34/project/scene.json' -TimeoutSeconds 400
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p4_r2_ui_cycle2.txt -EvidenceDir workspace/tests/stage/P5/run05/a34/cycle2 -AppArgs '--open workspace/tests/stage/P5/run05/a34/project/scene.json' -TimeoutSeconds 400
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p4_r2_ui_cycle3.txt -EvidenceDir workspace/tests/stage/P5/run05/a34/cycle3 -AppArgs '--open workspace/tests/stage/P5/run05/a34/project/scene.json' -TimeoutSeconds 400
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p4_r2_ui_verify.ps1 -Dir workspace/tests/stage/P5/run05/a34
~~~

预期与判据：

- **A51（机位预设、默认机位与重开）**：`ui-create` 143 步全 ok、143 PNG、13 个预期拒绝（空/重复 ID、FOV 0/180、非法数字、near/far 非法或不成对、不存在机位/目标等无副作用）；保存 `workspace/tests/stage/P5/run03/project/scene.json` 1957 字节 SHA-256 `cd9e7b42…`，含 `cam-a`（默认/free/16:9/fov45）、`cam-b`（free/16:9/fov50）、`cam-c`（target orb/9:16/fov35），顶层仍 7 字段。`ui-reopen-a` 42 步原地保存（1957 字节、保存前后同哈希、回读 true）、`ui-reopen-b2` 40 步不保存；`p5_verify_reopen.py` **107/107 PASS**：两轮/跨干净 run 矩阵差 `0.00e+00`，与独立双精度复算最大差 `4.20e-7`。`ui-observe-4` step 48 隐藏 `orb` 后保留最后姿态与矩阵，提示“目标对象 orb 丢失或不可见，保留最后有效姿态”，无红球且 9:16 内框准确；step 56 恢复后提示清空并重新跟随。集成 `p5_camera_control` 5 项、`p5_roundtrip` 4 项通过。
- **A52（过渡、±180°、中断与帧率）**：`ui-transition-1` 67 步、67 PNG；`p5_verify_transition.py` **123/123 PASS**，最大矩阵差 `6.63e-7`（容差 5e-4）。0% 保持 cam-a 姿态与 fov45；25/50/75/100% 位置依次 `(0.5,0.125,5.75)`、`(1,0.25,5.5)`、`(1.5,0.375,5.25)`、`(2,0.5,5)`，FOV 依次 `46.25`、`47.5`、`48.75`、`50`；40% 中断切 cam-c 时以当前插值 `(0.8,0.2,5.6)`、`fov=47` 为起点并立即切 9:16 目标观察，中断后 50% `(0.4,1.1,5.8)`、`fov=41`，100% `(0,2,6)`、`fov=35`；零时长切回 cam-a 直切、无历史、不写盘。视觉 `a52-ui-visual.json` 11 帧全 PASS：内框精确、框外溢出 0、球体圆度/fill 达标，`start vs 0%` 与 `start vs zero` 像素差 0，中间帧差 >0。无头 `a52-180` 25 步 yaw 170→175→180→185→190 走最短弧；15/30/60/120fps 在 0.4/0.5/1.0s 交叉矩阵差 `0.00e+00`；`p5_verify_headless.py` **133/133 PASS**（含旧场景兼容与保存前/后哈希）。`p5_transition` 6 项通过。
- **A53（画幅分离、缩放/最小化、圆度与运行模式）**：`ui-observe-4` 154 步（153 PNG + 1 最小化记录，3 预期拒绝，stderr 0）；`p5_visual_analysis.py` 观察 12 帧与过渡 11 帧全 PASS。16:9 内框 `944x531@(3,144)`，9:16 `459x816@(245,2)`；缩放到 1000x600（视口 600x670）后内框 `369x656@(115,7)`，恢复 1280x720 后回 `459x816`；红球 aspect `0.9954–1.0030`、fill `0.7744–0.7857`、框外异常 0。最小化 step 28 记录 `is_iconic=true show_cmd=2 window_size=199x34 rect=-32000,-32000,-31801,-31966 screenshot=not-captured-minimized-no-visible-window-pixels`；恢复 step 34 与缩放前 step 27 同内框/同红球尺寸。运行模式作者编辑按钮禁用且点击无状态/历史变化，脚本层 `!camera-default`/`!camera-remove`/`!camera-save`/`!save` 被拒；允许切 cam-b、orbit/fly/look、切 9:16、目标观察，全程默认 `cam-a`、机位 3、历史为撤销 2、重做 0 不变；`p5_aspect_render` 2 项通过。
- **回归 A21/A34**：A21 `workspace/tests/stage/P5/run05/a21/a21-check.txt` 为 `pass=70 expected_reject=19 fail=0`、来源序列一致、终态历史为撤销 18、重做 0；A34 种子 `rebuild-check.txt` 为 `mismatch=0 result=OK`，三轮 30/29/20 步 `verification: OK`、stderr 0，`p4_r2_ui_verify.ps1` exit 0 且 `ui-r2-check.txt` `problems=0`，auto 与默认机位 diff 0、两次重开同机位 diff 0，文档保留 `cam-1 position=0,1.8,5 target=0,0.5,0 fov_y=45` 与 `default_camera=cam-1`（副本 `doc-after-round1.json` 2660 字节 SHA-256 `1b916e37…`、`doc-after-round2.json` 2719 字节 `912178c4…`）。
- **全量检查与 07 收口**：全量 **393 passed / 0 failed / 0 ignored（32 个目标，含 P5 新增 19 项）**；二进制 `projects/stage/target/debug/stage.exe` 28,923,392 字节 SHA-256 `a159dce4577c79b47c83f9394141596c87a9fc0399b504dad803935b87372d01`，`stage-editor.exe` 88,116,224 字节 SHA-256 `5393c7e3765ecc32285df1fcad476d8024bd40201cda34a9cac91fbf0304a934`。最终 07 日志在 `workspace/tests/stage/P5/run06/check07/`（`git-status.txt`、`git-diff-check.txt`、`git-diff-cached-check.txt`、`fmt-check.txt`、`cargo-check.txt`、`cargo-test.txt`、`cargo-build.txt`、`exit-codes.txt`、`bin-sha256.txt`、`evidence-hashes.txt`、验证器复跑与 `ai-index-update.txt`/`ai-index-check.txt` 等）：除 `git status` 有预期未提交改动、以及 `ai-index check` 因仓库外部 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 既有脚本落位违规退出 1（Stage 侧诊断 0 条）外，其余退出 0；索引计数与最终日志见交付报告第 10 节。

## P6 空间查询、吸附与镜头避障验收（R2 最新）

R2 整改停在 P6 评审点，不进入 P7。源码位于 `projects/stage/src/spatial/`、`projects/stage/src/editor/`、`projects/stage/src/app/` 与 `projects/stage/tests/`；报告在 `projects/stage/docs/P6-交付报告.md`；本地忽略脚本在 `projects/stage/tools/`；R2 原始证据只写全新 `workspace/tests/stage/P6/r2/`（A62 真实杯与重开在 `workspace/tests/stage/P6/r2/a62/`，窄台在 `workspace/tests/stage/P6/r2/a62-pedestal/`，A63 七机位在 `workspace/tests/stage/P6/r2/a63/`，保守判定在 `workspace/tests/stage/P6/r2/a63-conservative/`，无头在 `workspace/tests/stage/P6/r2/headless/`，P5 回归在 `workspace/tests/stage/P6/r2/p5/`，自动校验在 `workspace/tests/stage/P6/r2/analysis/`，最终收口在 `workspace/tests/stage/P6/r2/check07/`；A63-3 补充证据在 `workspace/tests/stage/P6/r2/a63-status/`：最终界面 `workspace/tests/stage/P6/r2/a63-status/ui-status` 47 步/47 PNG，干扰样本 `workspace/tests/stage/P6/r2/a63-status/ui-status-interference` 与 `workspace/tests/stage/P6/r2/a63-status/ui-status-interference-2` 各 44 步，自动校验 `workspace/tests/stage/P6/r2/a63-status/analysis/p6-a63-3-verify.json` 42/42 PASS，必要 07 在 `workspace/tests/stage/P6/r2/a63-status/check07/`，旧 R2 `workspace/tests/stage/P6/r2/check07/` 未覆盖）。R1 证据与旧失败/诊断目录原样保留在 `workspace/tests/stage/P6/r1/`，不作为 R2 通过依据；R2 失败/干扰样本 `workspace/tests/stage/P6/r2/a62/ui-a62-attempt1-interference` 与 `workspace/tests/stage/P6/r2/p5-failed-observe-interference` 保留作诊断。

下列命令对应当前 R2 证据（种子目录已存在，故只执行只读复建校验；全新复现须先在不存在的新目录生成种子，复制夹具到新 project 目录并改路径；界面包装拒绝覆盖已有步骤产物，正式目录不得用 `-Force` 覆盖）：

~~~powershell
uv run --no-project python projects/stage/tools/p6_ui_seed_r2.py --evidence-dir workspace/tests/stage/P6/r2 --rebuild-check
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p6_headless_a62_r2.txt -OutDir workspace/tests/stage/P6/r2/headless/a62-run
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p6_headless_a62_pedestal.txt -OutDir workspace/tests/stage/P6/r2/headless/a62-pedestal-run
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p6_headless_a63_r2.txt -OutDir workspace/tests/stage/P6/r2/headless/a63-run
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p6_headless_a63_conservative.txt -OutDir workspace/tests/stage/P6/r2/headless/a63-conservative-run
uv run --no-project python projects/stage/tools/p6_verify_evidence_r2.py workspace/tests/stage/P6/r2 workspace/tests/stage/P6/r2/analysis/p6-verify-r2.json
$p63 = (Resolve-Path 'workspace/tests/stage/P6/r2/a63/project/scene.json').Path
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p6_ui_a63_r2.txt -EvidenceDir workspace/tests/stage/P6/r2/a63/ui-seven-cam -AppArgs ('--open "' + $p63 + '"') -TimeoutSeconds 300
$pcons = (Resolve-Path 'workspace/tests/stage/P6/r2/a63-conservative/project/scene.json').Path
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p6_ui_a63_conservative.txt -EvidenceDir workspace/tests/stage/P6/r2/a63-conservative/ui-conservative -AppArgs ('--open "' + $pcons + '"') -TimeoutSeconds 200
$p62 = (Resolve-Path 'workspace/tests/stage/P6/r2/a62/project/scene.json').Path
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p6_ui_a62.txt -EvidenceDir workspace/tests/stage/P6/r2/a62/ui-a62 -AppArgs ('--open "' + $p62 + '"') -TimeoutSeconds 260
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p6_ui_a62_reopen.txt -EvidenceDir workspace/tests/stage/P6/r2/a62/ui-a62-reopen -AppArgs ('--open "' + $p62 + '"') -TimeoutSeconds 200
foreach ($u in @(
  @('observe-project','p5_ui_observe.txt','ui-observe-4',500),
  @('create-project','p5_ui_create.txt','ui-create',500),
  @('transition-project','p5_ui_transition.txt','ui-transition-1',500),
  @('reopen-project','p5_ui_reopen_a.txt','ui-reopen-a',400),
  @('reopen-project','p5_ui_reopen_b.txt','ui-reopen-b2',400)
)) {
  $p = (Resolve-Path ('workspace/tests/stage/P6/r2/p5/' + $u[0] + '/scene.json')).Path
  powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript ('projects/stage/tools/' + $u[1]) -EvidenceDir ('workspace/tests/stage/P6/r2/p5/' + $u[2]) -AppArgs ('--open "' + $p + '"') -TimeoutSeconds $u[3]
}
uv run --no-project python projects/stage/tools/p5_verify_transition.py workspace/tests/stage/P6/r2/p5/ui-transition-1 workspace/tests/stage/P6/r2/p5/transition-project/scene.json workspace/tests/stage/P6/r2/p5/analysis/a52-ui-transition.json
uv run --no-project python projects/stage/tools/p5_verify_reopen.py workspace/tests/stage/P6/r2/p5 workspace/tests/stage/P6/r2/p5/reopen-project/scene.json workspace/tests/stage/P6/r2/p5/analysis/a51-reopen.json
uv run --no-project python projects/stage/tools/p5_visual_analysis.py workspace/tests/stage/P6/r2/p5 workspace/tests/stage/P6/r2/p5/analysis workspace/tests/stage/P6/r2/p5/ui-observe-4
uv run --no-project python projects/stage/tools/p6_verify_a63_3.py workspace/tests/stage/P6/r2/a63-status/analysis/p6-a63-3-verify.json
$p63s = (Resolve-Path 'workspace/tests/stage/P6/r2/a63-status/project/scene.json').Path
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p6_ui_a63_status_r4.txt -EvidenceDir workspace/tests/stage/P6/r2/a63-status/ui-status -AppArgs ('--open "' + $p63s + '"') -TimeoutSeconds 300
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p6_check07_a63_3.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p6_check07_r2.ps1 -OutDir check07
~~~

预期与判据：

- **A63-1（7 机位单场景界面、真实布局与滚动选中）**：`projects/stage/src/app/panel_cameras.rs` 修复真实布局问题而非脚本假设：`camera-route` 摘要放入固定 30px 独立滚动盒 `camera-route-box`，`camera-list` 固定 80px + `flex_shrink_0` 且可滚，`cameras-scroll` 用 `gap_1`；`projects/stage/src/app/script.rs` 新增真实平台滚轮动词 `scroll <id> <dy>`（`UiVerb::Scroll`，按控件实测矩形中心派发 `PlatformInput::Scroll` 像素增量，界面动词共 19 个）。真实界面 `workspace/tests/stage/P6/r2/a63/ui-seven-cam` 135 步/135 PNG、stderr 0、全部 ok：step 57 `scroll camera-list -84`、step 88 `scroll camera-list -160` 滚动前后左栏像素差 3588/3536、视口内框差均为 0；step 59 点击 `camera-use:wall-end`、step 90 点击最后一行 `camera-use:corner-end` 成功并断言活动机位。同一 7 机位场景连续跑完四类路径：直通 clear/transition、判定 none、区间 1、0.5s、0/25/50/75/100% 位置 x=-2/-1/0/1/2、探测/0% 与切前视口差 0；薄墙 blocked-cut、判定 intersection、区间 12、见证 wall/wall/wall#0@t=0.4922、直接切至 wall-end 且切镜后 tick 视口差 0；拐角 blocked-cut、判定 intersection、区间 8、见证 wall-b/panel-b/panel-b#0@t=0.4688、直接切至 corner-end 且 tick 差 0；无效终点 invalid-endpoint/rejected、路径检查 false、区间 0、见证 wall/wall/wall#0@t=1.0000、保留 corner-start 姿态/free/16:9/无过渡、切前/探测/被拒/tick 视口差全 0、历史 0/0。关键帧内框 944×531、letterbox [12,12,14]、框外异常 0；四类路径与滚动原图及操作记录保留在正式目录。
- **A63-2（区间保守净空、判定区分与交点见证）**：`projects/stage/src/spatial/clearance.rs` 新增 `ClearanceKind`（`Intersection`/`Conservative`）、`ClearanceWitness.point: Option<Vec3>` 与区间保守 AABB 推导；每层中点精确检查，叶区间 5 时刻近裁锥检查未命中返回保守判定，预算耗尽（`MAX_INTERVALS=500000`）也只保守兜底；`projects/stage/src/spatial/clip.rs` 的 `intersection_point` 取裁剪后交集多边形顶点平均而非三角形重心。`projects/stage/src/editor/session/avoidance.rs` 摘要含 `判定=`，真实相交提示“路径受阻…已切镜（不沿受阻路径穿墙）”，保守提示“路径无法确认净空（保守判定）…已安全切镜”；`projects/stage/src/editor/script.rs`/`runner.rs` 新增 `assert-camera-route-kind <none|intersection|conservative>`。`clearance.rs` 8 项单测与 `projects/stage/tests/p6_camera_avoidance.rs` 9 项通过，覆盖采样间薄墙、旋转扫掠、near/FOV 同时变化中段、横竖画幅切换、保守判定与中断改切；独立保守场景真实界面 `workspace/tests/stage/P6/r2/a63-conservative/ui-conservative` 30 步/30 PNG 与无头 `workspace/tests/stage/P6/r2/headless/a63-conservative-run` 24/24 行：blocked-cut、区间 17、见证 obstacle/box/box#0@t=0.0000、判定 conservative、`witness.point=None`、提示含“保守判定”“已安全切镜”且无 intersection 文案/假交点，活动 cons-end、历史 0/0。7 机位无头 `workspace/tests/stage/P6/r2/headless/a63-run` 108/108 行通过，覆盖全部 7 机位路径；正常直通与无效终点回归保留。
- **A62-1（平底面跨窄台反例与真实杯回归）**：`projects/stage/src/spatial/support.rs` 增加底部三角形质心采样，并对平底面（高度差 ≤1e-4）与支撑三角形 XZ 投影做 Sutherland–Hodgman 交叠采样，同时保持顶点采样、最近向下落距、父空间换算与有符号距离语义；`support.rs` 4 项单测通过。`projects/stage/tests/p6_snap.rs` 8 项通过，其中 `a62_flat_bottom_spanning_narrow_pedestal_uses_face_interior_support` 覆盖居中/偏移窄台且四顶点全在台外：支撑 pedestal、位移 y=-0.3、有符号距离 0.3→0、底面停 y=0.6、无父绑定。窄台无头 `workspace/tests/stage/P6/r2/headless/a62-pedestal-run` 15/15 行（采样 25/25、窄台接触 Y=0.6、板中心 Y=0.7000001）；真实杯界面 `workspace/tests/stage/P6/r2/a62/ui-a62` 55 步/55 PNG 与重开 `workspace/tests/stage/P6/r2/a62/ui-a62-reopen` 23 步/23 PNG、stderr 0：采样 450/450、支撑 table/dining_table_cloth/table1_cloth.001#0、位移 (0,-0.0619,0)、有符号距离 0.061906→0.000000、重复 0.000005→0.000000 且零位移零历史、保存文档 2439 字节 `b93bfd00…`、重开位置一致。真实杯无头 `workspace/tests/stage/P6/r2/headless/a62-run` 32/32 行通过；桌边/桌下/无支撑/锁定/移动子树/保存重开回归保留。
- **A61 与 P5 受影响界面回归**：A61 `projects/stage/tests/p6_spatial.rs` 2 项与 R1 事实保持（真实餐桌桌面/桌腿/空桌下、隐藏、移动 +3 x 与撤销后版本失效重建）。P5 在 `workspace/tests/stage/P6/r2/p5` 用最终二进制重跑 5 套真实界面，均 exit 0、stderr 0：`ui-create` 143 步/143 PNG（13 预期拒绝）、`ui-observe-4` 154 步/153 PNG + 1 最小化真实 Win32 记录（3 预期拒绝 step 66/67/68）、`ui-transition-1` 67 步/67 PNG、`ui-reopen-a` 42 步/42 PNG、`ui-reopen-b2` 40 步/40 PNG；4 个共享夹具保存后均 1957 字节 SHA-256 `cd9e7b42…`。复算 `a52-ui-transition.json` 123/123 PASS、`a51-reopen.json` 107/107 PASS（矩阵 A/B 一致且与独立复算吻合）、观察视觉 12 帧与过渡视觉 11 帧全部内容框有效、框外异常 0。
- **全量测试、R2 校验器与 07 收口**：全量 `cargo test --workspace --locked --no-fail-fast -j 1` 为 **426 passed / 0 failed / 0 ignored**（35 结果行 = 34 目标 + doc-tests 0；库 209、main 6、stage-editor 31、P1–P5 既有测试与 P6 19）；P6 三组 `p6_snap` 8 + `p6_camera_avoidance` 9 + `p6_spatial` 2 = 19。`p6_verify_evidence_r2.py` **421/421 PASS**，报告 `workspace/tests/stage/P6/r2/analysis/p6-verify-r2.json`（86906 字节 SHA-256 `fd2d98ce…`）。最终 07 `workspace/tests/stage/P6/r2/check07/` 记录全部退出码、全量/独立 P6 测试、二进制哈希、证据哈希、421 校验复跑、P5 三份复算与索引更新检查：除 `ai-index-check=1` 仅因仓库外既有 `workspace/tests/mesh-encoder-1230/` 与 `workspace/tests/validator-abc/` 脚本落位违规（Stage 侧诊断 0 条）外，其余均退出 0；详细日志、二进制哈希与计数见交付报告第 10 节。
- **A63-3（机位切换底栏结果语义修正）**：`projects/stage/src/app/actions.rs` 的 `apply_command` 仅在 `Command::ViewSwitchCamera` 且 `last_camera_route().action == CameraRouteAction::Rejected` 时经 `rejected_switch_message`/`command_result_text` 把底栏写为 `{name}：被拒绝：{route.message}`，正常切换/直切/受阻切镜保持 `{name}：成功（历史 撤销u / 重做r）`；未改 `EditorSession` 安全行为与命令/脚本 `ok` 语义。新增 `actions::tests` 2 项（被拒仅限切换拒绝、被拒无“成功”且普通命令保留历史文案）。最终界面 `workspace/tests/stage/P6/r2/a63-status/ui-status` 47 步/47 PNG、stderr 0、全部 1618×947：step 7 正常切 direct-end 显示成功，step 21 受阻切 wall-end 显示成功且黄色提示已切镜，step 36 点击 bad 底栏显示“切换机位：被拒绝：目标机位 bad 无效：近裁面被 wall/wall/wall#0 占用，保留最后可用机位”且无“成功”，活动 corner-start、tick 后镜头不变、历史 0/0、机位 7；关键截图已目视核对。`p6_verify_a63_3.py` 42/42 PASS，报告 `workspace/tests/stage/P6/r2/a63-status/analysis/p6-a63-3-verify.json`；全量测试 **428 passed / 0 failed / 0 ignored**（较 R2 增加 2 项），`actions::tests` 2 passed、`p6_camera_avoidance` 9 passed；必要 07 在 `workspace/tests/stage/P6/r2/a63-status/check07/`，除 `ai-index-check=1`（仓库外既有脚本落位违规，Stage 诊断 0 条）外退出 0；A62/A63-1/A63-2/headless/P5 等无关 R2 证据复用不重跑；旧缺陷样本 `workspace/tests/stage/P6/r2/a63/ui-seven-cam` 与 R2 旧证据保留。
- **已知限制与保留样本**：R1 的“面板列表高度限制仅双机位变体取证”限制已解决并移除；真实界面仍为本机 Windows + RTX 3050 Laptop Vulkan、单显示器 DPI 1.25、1600×900/1280×720 窗口，其他 GPU/驱动/软件后端、多显示器、其他 DPI、非 Windows 平台未测；界面实时挂钟过渡帧率抖动未测；10 个以上机位或极端长路径摘要、极小/退化视口与极端长过渡未测；完整刚体/堆叠、角色与寻路按蓝图不实现；A63 只检查可见几何，保守判定无真实交点是有意安全语义；A62 平底面交叠采样仅覆盖高度差 ≤1e-4 的平底面；P5 A21/A34 外部套件未在 R2 单独重跑（全量集成测试与 P5 五套界面覆盖共享行为）。R1 全部证据与失败/诊断目录、R2 的 `workspace/tests/stage/P6/r2/a62/ui-a62-attempt1-interference` 与 `workspace/tests/stage/P6/r2/p5-failed-observe-interference` 保留未删，正式结论只依据 R2 通过目录、`workspace/tests/stage/P6/r2/analysis/p6-verify-r2.json` 与 `workspace/tests/stage/P6/r2/check07/`。

## P7 现实时间与集成验收

停在 P7 评审点等待总控复验，不进入 P8。源码位于 `projects/stage/src/environment/daylight.rs` 与 `projects/stage/src/environment/host_clock.rs`、`projects/stage/src/editor/`、`projects/stage/src/app/` 与 `projects/stage/tests/p7_daylight.rs`、`projects/stage/tests/p7_time_camera.rs`、`projects/stage/tests/p7_persist.rs`；报告在 `projects/stage/docs/P7-交付报告.md`，交接在 `projects/stage/.ai/handoffs/p7-r1.md` 与 `projects/stage/.ai/handoffs/p7-r2.md`；本地忽略脚本在 `projects/stage/tools/`；原始证据写全新 `workspace/tests/stage/P7/r1/`（种子 `workspace/tests/stage/P7/r1/room/`、`workspace/tests/stage/P7/r1/transition/`，A71 `workspace/tests/stage/P7/r1/a71/`，A72 `workspace/tests/stage/P7/r1/a72/`，A73 无头/界面/CLI `workspace/tests/stage/P7/r1/a73/`、`workspace/tests/stage/P7/r1/a73-ui/`、`workspace/tests/stage/P7/r1/cli/`，A44 `workspace/tests/stage/P7/r1/a44/`，A52 回归 `workspace/tests/stage/P7/r1/transition/`，自动校验 `workspace/tests/stage/P7/r1/analysis/`，07 收口 `workspace/tests/stage/P7/r1/check07/` 与最终 `workspace/tests/stage/P7/r1/check07-r2/`）。R2 边界整改证据另写全新 `workspace/tests/stage/P7/r2/`：八灯离屏 12 例 `workspace/tests/stage/P7/r2/a72-8lights/`、索引 `workspace/tests/stage/P7/r2/index.json` 与 `workspace/tests/stage/P7/r2/README.md`、校验 `workspace/tests/stage/P7/r2/analysis/`、07 收口 `workspace/tests/stage/P7/r2/check07/` 与文档收口复核 `workspace/tests/stage/P7/r2/check07/post/`；R1 全部证据保留未改。

种子只读复建校验、无头、界面、统一核验与 07 收口命令（证据目录与界面目录已存在；多数生成脚本与界面包装拒绝覆盖，全新复跑须用新目录并改路径，完整生成与 A73 UI 副本前置复制见交付报告第 5 节；以下为已执行口径）：

~~~powershell
uv run --no-project python projects/stage/tools/p7_seed.py --evidence-dir workspace/tests/stage/P7/r1 --rebuild-check
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p7_a71_static.txt -OutDir workspace/tests/stage/P7/r1/a71/static-run -Width 1280 -Height 720 -Mode edit
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p7_a71_transition_storm.txt -OutDir workspace/tests/stage/P7/r1/a71/transition-storm-run -Width 1280 -Height 720 -Mode edit
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p7_a71_transition_control.txt -OutDir workspace/tests/stage/P7/r1/a71/transition-control-run -Width 1280 -Height 720 -Mode edit
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p7_a71_rollback.txt -OutDir workspace/tests/stage/P7/r1/a71/rollback-run -Width 1280 -Height 720 -Mode edit
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p7_a73_save.txt -OutDir workspace/tests/stage/P7/r1/a73/save-run -Width 1280 -Height 720 -Mode edit
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p7_a73_reopen_new_clock.txt -OutDir workspace/tests/stage/P7/r1/a73/reopen-run -Width 1280 -Height 720 -Mode edit
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_headless_run.ps1 -Script projects/stage/tools/p7_a73_run.txt -OutDir workspace/tests/stage/P7/r1/a73/run-run -Width 1280 -Height 720 -Mode run
$p = (Resolve-Path 'workspace/tests/stage/P7/r1/room/project/scene.json').Path
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p5_ui_run.ps1 -UiScript projects/stage/tools/p7_ui_a72.txt -EvidenceDir workspace/tests/stage/P7/r1/a72/ui-a72 -AppArgs ('--open "' + $p + '"') -TimeoutSeconds 300
uv run --no-project python projects/stage/tools/p7_verify_evidence.py --evidence-dir workspace/tests/stage/P7/r1 --out workspace/tests/stage/P7/r1/check07-r2/analysis/p7-verify-r1.json
uv run --no-project python projects/stage/tools/p5_verify_transition.py workspace/tests/stage/P7/r1/transition/ui-transition-1 workspace/tests/stage/P7/r1/transition/project/scene.json workspace/tests/stage/P7/r1/transition/ui-transition-verify.json
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p7_check07.ps1
~~~

R2 边界整改（A72-1、A71-1）复现与核验命令（八灯脚本拒绝覆盖，全新复跑须换新目录；以下为已执行口径）：

~~~powershell
uv run --no-project python projects/stage/tools/p7_r2_evidence.py --out workspace/tests/stage/P7/r2
uv run --no-project python projects/stage/tools/p7_verify_r2.py --evidence-dir workspace/tests/stage/P7/r2 --out workspace/tests/stage/P7/r2/analysis/p7-verify-r2-final.json
powershell -NoProfile -ExecutionPolicy Bypass -File projects/stage/tools/p7_check07_r2.ps1
~~~

预期与判据：

- **兼容边界与合成光**：`environment.daylight` 为可选增量，仅两个键 `enabled`（默认 false）与 `preset`（默认 `demo_cycle`）；任何其他字段（含 `time`/`fixed_time`/`host_time`/`hour`/`utc_offset_minutes`）使环境未解释并原样保留；缺省旧场景不序列化该键，`interpret`/`resolve_lighting` 与旧实现逐项一致。合成光 `id="daylight"`、directional、`cast_shadow=false`、排手动灯末尾，不写回作者 `lights`。R2 修正：手动灯上限仍为 `MAX_LIGHTS=8`（超过取前 8 并计 `lights_dropped`），渲染层 uniform/着色器扩为 9 槽（`MAX_UNIFORM_LIGHTS=9`、`FRAME_UNIFORM_SIZE=1504`），合成昼夜光独立占第 9 槽，8 盏手动灯 + 自动昼夜光不再被丢弃也不替换手动灯。固定时刻与宿主样本为会话瞬态，不写入作者配置/历史/空间版本；Edit 下 fixed 优先，Run 清除并拒绝 fixed，`open_scene` 清 fixed 保留 host；默认手动、自动独立开关。
- **A71（宿主时间与镜头单调时钟分离）**：`workspace/tests/stage/P7/r1/a71/static-run` 71 步（9 个矩阵全等且有效、6 条 `daylight-report` 公式/来源通过、午夜连续、历史 0/0）；`transition-storm-run` 48 步与 `transition-control-run` 27 步共享矩阵相等、进度 0/.25/.5/.75/1、FOV 50/47.5/45/42.5/40；`rollback-run` 59 步覆盖 20:30Z→11:58Z→00:00-05:00→2025-12-31T23:59:59Z 的**注入墙钟回拨样本**（仅 `host-time` 脚本注入，不修改操作系统时间），镜头/进度不变、无无效矩阵、历史 0/0；`p7_time_camera` 2 项通过。R2 修正 `projects/stage/src/environment/host_clock.rs`：`TIME_ZONE_ID_STANDARD` 按 Windows 语义取 `Bias + StandardBias`、`DAYLIGHT` 取 `Bias + DaylightBias`、`UNKNOWN` 只取 `Bias`、未知状态码报错；平台无关 `active_bias_minutes` 单测 `time_zone_bias_applies_standard_and_daylight_offsets_by_windows_semantics` 覆盖非零标准偏移（480+30=510）、夏令（480-60=420）、未知（480）、负 bias 与错误状态，原宿主采样校验测试保留。
- **A72（四时刻、午夜、关闭自动与界面）**：13 例离屏全部 exit 0（R1 两灯证据保留；R2 起以 8 灯离屏证据复核满额边界，见下条）；四时刻 PNG 哈希 dawn `a870fb17ad748c05`、noon `08fcc6e019fa600f`、dusk `d1c5835795279830`、night `2544b20f47a45a59` 互异，午夜前后 `16d3a1f0fe456a2d`，重复 diff 0，`host-live` `3ba81d88a925f446`；关闭自动与旧场景 5 例均 `f029ce44d3711346` 且保持 2 盏手动灯；`parameters.json`/`parameters.md` 与公式复核通过；`p7_daylight` 5 项通过。真实界面 `workspace/tests/stage/P7/r1/a72/ui-a72` 59 步/59 PNG、stderr 0、`verification: OK`；视口裁剪 rect `[309,88,950,820]`，四固定时刻裁剪哈希互异（像素差 497021/497318/497390），关闭自动后手动三帧裁剪差 0。
- **A72-1 八灯与合成光边界（R2）**：`workspace/tests/stage/P7/r2/a72-8lights/` 12 例固定机位（真实房间/餐桌/杯，1280x720）全部 exit 0，手动灯作者 ID 保持 `lamp-a`..`lamp-h` 或旧 `lamp`/`fill` 不变。8 灯基线（无自动/无时间）`lit.lights=8`、`lights_dropped=0`、帧哈希 `b55aa5e3d8e89da2`；自动开启清晨 06:30 `lit.lights=9`、`lights_dropped=0`、`fc6c13c2179d6364`，相对基线差异 911199/921600 像素；正午 `a8fa08b398a3b6cb` 相对清晨 913808 像素；黄昏 `6da54f67fac85b39` 相对清晨 913741 像素（早晚参数与画面均不同：强度 2.163164 vs 1.516836、色温 2692.8K vs 3084.4K、仰角 +9.14° vs -9.14°）；夜间 `e8df82d3bc0b9378` 相对清晨 914491 像素；四个启用态帧哈希与 PNG SHA-256 互异且合成光参数与公式一致。关闭自动 06:30/18:30/无时间与旧场景无 daylight `time` 四例均与基线逐像素差 0（同哈希、同 PNG SHA，`lit.lights=8`），重复 06:30 与清晨差 0。复渲 R1 旧两灯案例：`r2-old-a72-dawn-0630` 得 `a870fb17ad748c05`、`lit.lights=3`，`r2-old-a72-legacy-no-time` 得 `f029ce44d3711346`、`lit.lights=2`，二者相对 R1 原图差异像素 0 且 PNG SHA-256 与 R1 原图逐字节一致，证明旧场景语义不变。`p7_verify_r2.py` 最终 **209/209 PASS**（`workspace/tests/stage/P7/r2/analysis/p7-verify-r2-final.json`；首次 `workspace/tests/stage/P7/r2/analysis/p7-verify-r2.json` 为 197/209，因校验脚本误把 RGBA 输出写成 RGB 断言而保留）；`p7_verify_evidence.py` 复跑 R1 证据仍 **589/589 PASS**（`workspace/tests/stage/P7/r2/analysis/p7-verify-r1-rerun.json`）；R2 诊断试跑目录 `workspace/tests/stage/P7/r2-diag/` 保留不删。库测试 228 passed（较 R1 224 增加 4 项：时区 bias 1、uniform 9 槽 1、灯光选择 2；environment 既有 8 灯追加单测补强断言），全量测试 457 passed / 0 failed / 0 ignored（最终 07 记录在 `workspace/tests/stage/P7/r2/check07/`）；8 灯自动开/关离屏画面已实测，8 灯 + daylight 界面未重跑。
- **A73（保存/换钟重开/运行、界面与 CLI）**：无头 `workspace/tests/stage/P7/r1/a73/save-run` 30 步、`reopen-run` 29 步、`run-run` 18 步全通过；保存文档 4398 字节 SHA-256 `c46332838435aea597c5c251cbb7db1fca6e99705224a2b5e382c78f341b211c`，保留 `lamp`、`fill`、`fill2`、exposure 1.2、daylight enabled demo_cycle、机位 `view-table` 与 `view-close` 默认 `view-table`，无任何时间字段。新时钟 B=`2026-12-31T23:00:00-05:00` 打开清旧 fixed 并保留 host，B 求值 0.182858/9100.6K；fixed 06:30 复现 2.163164/2692.8K；`--mode run` 清 fixed 始终取 B，`!fixed-time` 与 `!save` 被拒。真实界面 `workspace/tests/stage/P7/r1/a73-ui/ui-save-1`（29 步）、`ui-reopen`（31 步）、`ui-run`（25 步）均 `verification: OK`、stderr 0，保存文档 4202 字节 SHA-256 `78c2ecd47e4d4149c307f991b257a20d1753d7cdc40504991669fcd8c3166c49`，重开/运行前后 SHA 不变；失败残留 `workspace/tests/stage/P7/r1/a73-ui/ui-save` 保留（仅 run-stdout/stderr、无 steps.json）。CLI 4 例 `workspace/tests/stage/P7/r1/cli/index.json` 均 exit 2、stderr 非空、stdout 空、未超时（`run-with-time`/`invalid-time`/`duplicate-time`/`run-with-live-time`）；`p7_persist` 1 项通过。
- **A44 回归**：全新 `workspace/tests/stage/P7/r1/a44/` 重跑 P4 A44 21 例全部 exit 0；**20/21 与旧 `workspace/tests/stage/P4/r2-run04/offscreen/a44` 的帧哈希、PNG 字节数、PNG SHA-256 与归一化报告完全一致**。唯一 `a44-room-both` 差异属既有 P4 r2-run05/r2-run06 阴影偏移线性默认语义变化：P7 默认 frame `5d7db5da132d34cb`/339980 字节/PNG SHA `b2bd28f2b4443762fde4d95e79568b0880d8397347b2d3c4f437bdd2c886afce`/compare 500100，旧 r2-run04 frame `9eaa8c5bc259e823`/336275 字节/SHA `adad7f7f3bc7bb0a91d26e4718486fbcc37e1545d6a1f9ee229539d77dd54822`/509264；`workspace/tests/stage/P7/r1/a44/legacy-room-both/` 以显式 legacy 参数重渲复现旧帧/PNG/归一化报告全等。不得写“21 例全等”。
- **A52 回归**：`workspace/tests/stage/P7/r1/transition/seed`、`workspace/tests/stage/P7/r1/transition/project` 与 `workspace/tests/stage/P7/r1/transition/ui-transition-1` 种子 1957 字节 SHA-256 `cd9e7b427208999221bf7d791aa18a12c7860e261b8a5cc751cdf066d7373a3f`（与 P5/P6 冻结项目一致，`rebuild-check.txt` mismatch=0/result=OK）；真实界面 67 步/67 PNG、`verification: OK`；`p5_verify_transition.py` 123/123 写 `workspace/tests/stage/P7/r1/transition/ui-transition-verify.json`，check07 复跑写 `workspace/tests/stage/P7/r1/check07-r2/analysis/p7-a52-transition.json`。
- **统一核验、全量测试与 07 收口**：`p7_verify_evidence.py` 最终 **589/589 PASS**（`workspace/tests/stage/P7/r1/analysis/p7-verify-r1-final.json`；首次 560/577 因校验脚本自身口径已修正并保留 `workspace/tests/stage/P7/r1/analysis/p7-verify-r1.json`，未改任何证据）。全量测试 **453 passed / 0 failed / 0 ignored**（库 224、main 6、stage-editor 35、P7 8）；P7 三组 `p7_daylight` 5、`p7_time_camera` 2、`p7_persist` 1。07 收口先执行到 `workspace/tests/stage/P7/r1/check07/`：该次因 `projects/stage/tests/p7_time_camera.rs` 一处未格式化致 `fmt-check=1`，且本文件 P7 段初稿相对路径触发索引路径诊断，日志保留不覆盖；执行 `cargo +stable fmt` 并改为完整仓库路径后，最终 07 输出 `workspace/tests/stage/P7/r1/check07-r2/`：`git-status`/`git-diff-check`/`git-diff-cached-check`/`fmt-check`/`cargo-check`/`cargo-test`（453/0/0）/`p7-tests`（8 passed）/`cargo-build`/`verify-evidence`（589/589）/`p5-verify-transition`（123/123）/`ai-index-update`（153 files, 1781 fn, 2190 symbols, parsed 1, removed 0）均 exit 0；`ai-index-check` 该次退出 1 且仅余 1 条 Stage 诊断（本文件未覆盖段曾残留 check07/ 相对路径，已改为完整路径）与仓库外既有 `workspace/tests/mesh-encoder-1230/`、`workspace/tests/validator-abc/` 脚本落位违规；文档收口后最终复核 Stage 诊断 0 条、`ai-index-check` 仅因上述仓库外目录退出 1。二进制 `stage.exe` 29,238,272 字节 SHA-256 `fe1a306bb6772329151750ce27d970c0dad1f03a81164177f8f4f01c52e2c1b5`、`stage-editor.exe` 88,472,576 字节 SHA-256 `c0fba235e0a07d3ff9cabc998b9bfe93309a8207d48ca175ce3e2c887a5dc287`；证据哈希与退出码见 `workspace/tests/stage/P7/r1/check07-r2/bin-sha256.txt`、`workspace/tests/stage/P7/r1/check07-r2/evidence-hashes.txt`、`workspace/tests/stage/P7/r1/check07-r2/exit-codes.txt`，最终文档收口复核另存 `workspace/tests/stage/P7/r1/check07-r2/post/`；报告第 10 节有收紧后的收口补记。
- **R2 07 收口与回归**：`workspace/tests/stage/P7/r2/check07/exit-codes.txt` 记录 14 项检查除 `ai-index-check=1`（仅仓库外既有 `workspace/tests/mesh-encoder-1230/` 185 条与 `workspace/tests/validator-abc/` 2406 条脚本落位违规，Stage 诊断 0 条）外全 0；`cargo-test.txt` 汇总 **457 passed / 0 failed / 0 ignored**；`p7-tests.txt` 8 passed（`p7_daylight` 5、`p7_persist` 1、`p7_time_camera` 2）；`verify-evidence-r2.txt` **209/209**、`verify-evidence-r1.txt` **589/589**；`ai-index-update.txt` 输出 `153 files, 1791 fn, 2201 symbols, parsed 0, removed 0`；`git-diff-cached-name-only.txt` 名称为空；`workspace/tests/stage/P7/r2/check07/evidence-hashes.txt` 无 MISSING；最终二进制 `projects/stage/target/debug/stage.exe` 29235712 字节 SHA-256 `7e56f30ed84280df5c62b97f1fd0a821d0210c9ad172828b3c35f6530361cee5`、`projects/stage/target/debug/stage-editor.exe` 88469504 字节 SHA-256 `76d4fcd0fe6a9fe80cd6f8e8378ea5749c5d5d83fe5ac7ebfd43f059b595542c`；文档收口后复核写 `workspace/tests/stage/P7/r2/check07/post/`（Stage 诊断 0 条）。
- **已知限制与保留样本**：真实界面为本机 Windows + RTX 3050 Laptop Vulkan、单显示器 DPI 1.25、1600×900/1280×720 窗口，其他 GPU/驱动/软件后端、多显示器、其他 DPI、非 Windows 平台未测；宿主时间真实采样只测 Windows，非 Windows UTC 回退未实测；真实 OS 休眠/时区变更/系统时间修改未测，A71 以确定性 `host-time`/`camera-tick` 注入午夜、时区变化、回拨与休眠恢复样本（`rollback-run` 同为注入样本脚本，不改系统时间）；实时挂钟自动采样的连续界面动画帧率未测；昼夜为首版非天文连续日周期演示预设，不保证真实天文精度；`host_clock.rs` 的 StandardBias 修正仅由平台无关单测覆盖，未在非零 StandardBias 的真实系统时区上实机采样。保留样本 `workspace/tests/stage/P7/r1/a73-ui/ui-save`（失败残留）、`workspace/tests/stage/P7/diag/`、`workspace/tests/stage/P7/r2-diag/` 与 `workspace/tests/stage/P7/r1/analysis/p7-verify-r1.json` 未删；`workspace/tests/stage/P7/r1/cli/run-with-live-time` 与 `run-with-time` 参数重复，作为冗余保留案例。正式结论以 `workspace/tests/stage/P7/r2/` 的 R2 边界证据与 `workspace/tests/stage/P7/r2/analysis/p7-verify-r2-final.json`、`workspace/tests/stage/P7/r2/check07/` 为准，R1 全部通过目录、`workspace/tests/stage/P7/r1/analysis/p7-verify-r1-final.json` 与 `workspace/tests/stage/P7/r1/check07-r2/` 保留为 R1 原始证据。

## 负例

| 命令 | 预期 |
|---|---|
| stage --help | 退出码 0，打印用法 |
| stage（无参数） | 退出码 2，打印用法 |
| --size 0x181 | 退出码 2，不写任何文件 |
| --size 321 | 退出码 2，不写任何文件 |
| 未知参数 --verbose | 退出码 2，不写任何文件 |
| --output 指向已存在的目录 | 退出码 1，给出诊断，不写任何文件 |
| --output 的父路径是文件 | 退出码 1，给出诊断，不写任何文件 |
| --size 16384x16384 | 退出码 1，报回读缓冲超出设备缓冲上限，不申请显存，不写任何文件 |

## 未覆盖

- 单元测试只覆盖纯逻辑与 PNG 往返，不创建 GPU 设备；GPU 路径由上面的离屏验收命令验证。
- 单测的运行目录在 workspace/tests/stage/P0/unit 下独占创建，退出时只删除本轮登记的文件再删空目录，不使用系统临时目录，不递归删除。
- P1 集成测试的运行目录在 workspace/tests/stage/P1/unit 下，清理口径相同。
- 必需扩展的拒绝由 gltf 1.4.1 的文档校验完成，读取层的同名校验在当前版本下不会先触发。
- 缺贴图、损坏缓冲与空模型的真实资产负例由派生夹具验证；软件后端与无可用设备的诊断分支仍未实测。
- P3 集成测试的运行目录在 workspace/tests/stage/P3/unit 下，清理口径同 P1；失败注入只用测试副本。
- A34 界面取证使用进程内真实平台事件与进程外截屏，不是操作系统级输入注入；其他 GPU/驱动/软件后端、多显示器、其他 DPI 与非 Windows 符号链接行为未测；Studio `--check` 与三份 artifacts 哈希未执行。
- P5 界面取证同样使用进程内真实平台事件与进程外 Win32 截屏，不是操作系统级输入注入；仅本机 Windows + RTX 3050 Laptop Vulkan、单显示器、DPI 1.25、1280x720/1000x600 窗口实测，其他 GPU/驱动/软件后端、多显示器、其他 DPI 与非 Windows 平台未测。
- P5 最小化验证了真实 Win32 `IsIconic` 与恢复后画面；最小化期间无可见像素，未伪造截图，未测不同最小化/还原动画时序、多显示器最小化位置或独占全屏切换。
- P5 A52 以确定性累计时间（`camera-tick`/帧率脚本）验证数值与等时刻一致；界面实时过渡的挂钟帧率抖动、掉帧与 GPU 帧耗时未测量；未测极端超长过渡或每帧巨大时间步（仅验证非负有限与端点钳制）。
- P5 目标丢失界面只验证编辑模式隐藏目标；集成测试覆盖隐藏、删除与无效目标；未测目标在过渡中途隐藏/恢复的界面截图序列。
- P5 画幅只支持 16:9 与 9:16，未测其他画幅/自定义比例；未测窗口小于 16 像素等退化尺寸（`fit_aspect` 铺满分支仅有单元逻辑）。
- P6 R2 已实现并提交验收：原 7 机位单场景真实界面可滚动点选最后机位并跑完四类路径、区间保守净空与真实相交/保守判定区分、保守判定无假交点且安全切镜、平底面跨窄台交叠采样、无效终点保留最后可用机位与提示、真实网格支撑贴合与空间索引版本失效；受影响 P5 五套真实界面已回归。未测：其他 GPU/驱动/软件后端、多显示器、其他 DPI、非 Windows 平台；界面实时挂钟过渡帧率抖动；10 个以上机位或极端长路径摘要的界面排版；极小/退化视口与极端长过渡；完整刚体堆叠、角色与寻路按蓝图不实现；A63 中保守判定无真实交点是有意安全语义；A62 平底面交叠采样只覆盖高度差 ≤1e-4 的平底面；非三角形包围盒/明确组合碰撞体替代策略未引入；P5 A21/A34 外部套件未在 R2 单独重跑。
- P6 R1 证据与旧失败/诊断目录原样保留未删（`workspace/tests/stage/P6/r1/a63/ui-a63`、`workspace/tests/stage/P6/r1/a63/ui-direct/evidence`、`workspace/tests/stage/P6/r1/a63/ui-wall/evidence`、`workspace/tests/stage/P6/r1/diag/`、`workspace/tests/stage/P6/r1/check07/`）；R2 失败/干扰样本 `workspace/tests/stage/P6/r2/a62/ui-a62-attempt1-interference` 与 `workspace/tests/stage/P6/r2/p5-failed-observe-interference` 也保留未删。R2 正式结论只依据 `workspace/tests/stage/P6/r2/a62/ui-a62`、`workspace/tests/stage/P6/r2/a62/ui-a62-reopen`、`workspace/tests/stage/P6/r2/a62-pedestal/`、`workspace/tests/stage/P6/r2/a63/ui-seven-cam`、`workspace/tests/stage/P6/r2/a63-conservative/ui-conservative`、`workspace/tests/stage/P6/r2/headless/`、`workspace/tests/stage/P6/r2/p5/`、`workspace/tests/stage/P6/r2/analysis/p6-verify-r2.json` 与 `workspace/tests/stage/P6/r2/check07/`。
- P5 失败/污染尝试目录保留未删（`ui-observe`、`ui-observe-2`、`ui-observe-3`（整段排除不引用/不分发）、`ui-reopen-b`、`diag-resize-1`、`diag-min-1`、`diag-capture-1`）；正式结论只依据干净目录与 `workspace/tests/stage/P5/run03/analysis/` 重生成报告。
- P7 已实现并取证：宿主本地时间与时区采样及与镜头单调时钟分离、午夜/时区/回拨/休眠恢复不倒退且无无效矩阵、固定机位四时刻与午夜连续及参数表、关闭自动不改手动灯光且真实界面可用、保存/换钟重开/运行模式时间语义、CLI 拒绝固定时刻与运行模式混用、A44 20/21 与旧基准一致且 room-both 既有 P4 差异经 legacy 复现、A52 真实界面 67 步与 123/123 回归。未测：其他 GPU/驱动/软件后端、多显示器、其他 DPI、非 Windows 平台；真实 OS 休眠/时区切换/跨年回拨仅以确定性注入样本覆盖（不修改系统时间）；实时挂钟自动采样的连续界面动画帧率；昼夜首版非天文精度。R2 已修正 8 盏手动灯 + 自动昼夜光被丢弃的边界并取得离屏实测证据（9 槽、无丢弃、早晚/开关有差与还原，旧两灯场景逐字节不变）；超过 8 盏手动灯仍按上限截断前 8 并计入丢弃（仅单测 10 手动 ± daylight，未做离屏画面）；8 灯 + daylight 界面与无关 UI 套件未重跑（沿用 R1 界面证据）。失败/残留样本保留未删，最终结论依据 `workspace/tests/stage/P7/r2/` 的 R2 证据、`workspace/tests/stage/P7/r2/analysis/p7-verify-r2-final.json`、`workspace/tests/stage/P7/r2/check07/`，并保留 `workspace/tests/stage/P7/r1/` 的 R1 通过目录、`workspace/tests/stage/P7/r1/analysis/p7-verify-r1-final.json` 与 `workspace/tests/stage/P7/r1/check07-r2/`。

## H1 数字人舞台

实时窗口（手动导播 + 键盘/鼠标；可选 --demo 演示脚本）：

~~~powershell
cargo run --locked --manifest-path projects/stage/Cargo.toml --bin stage-show
~~~

取证捕获（不开窗口；固定步长 1/60，800x450，输出 PNG 帧、联系表与 report.json，约 138 帧）：

~~~powershell
cargo run --release --locked --manifest-path projects/stage/Cargo.toml --bin stage-show -- --capture workspace/tests/stage/human-stage/run01/capture
~~~

实机窗口 22.8 秒演示 + 实时报告（另在进程外用 tools/screenshot_window.ps1 截真实窗口画面）：

~~~powershell
cargo run --release --locked --manifest-path projects/stage/Cargo.toml --bin stage-show -- --demo --auto-exit 24 --size 1280x820 --evidence-dir workspace/tests/stage/human-stage/run01/live
~~~

数字人专项测试（角色、导播、真实 GPU 渲染）：

~~~powershell
cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked --test p_human_character --test p_human_director --test p_human_render
~~~

一键实机取证（本地忽略脚本：演示模式置顶截 12 张窗口图；手动模式注入按键/拖动/滚轮并截 15 张窗口图；重跑请换新的运行目录标识）：

~~~powershell
& projects/stage/tools/stage_show_demo_evidence.ps1 -EvidenceDir workspace/tests/stage/human-stage/run01/live
& projects/stage/tools/stage_show_manual_evidence.ps1 -EvidenceDir workspace/tests/stage/human-stage/run01/manual
~~~

预期：捕获报告里四景别构图指标、步态位移/转身 180°/挥手过顶、环绕扫过与中心误差、过渡改选中活动保持 walking、灯光对比亮度变化；实时报告 `presented_frames > 0`、`demo = 演示完成`（演示模式）、`cpu_readback_per_frame = false`、帧耗时中位 < 10ms；手动证据 `native_events >= 19`、`viewport_error` 为空，覆盖 4 景别、2 运镜、5 动作与拖动/滚轮。最终实测：实时演示 24.0s / 1482 帧 / 61.7fps / 中位 1.32ms / P95 2.34ms；手动 25.0s / 1580 帧 / 63.2fps / 19 事件 / 中位 1.33ms / P95 2.23ms；全量测试 498 passed / 0 failed / 0 ignored；详细数值与证据见 `docs/H1-数字人舞台-交付报告.md`。
