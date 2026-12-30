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
