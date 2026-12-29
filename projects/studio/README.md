# GPUI + WGPU 真实人物模型视口原型

## 检查结论

已在当前 Windows 环境中从 GLB 读取项目真实人物模型的静态三角网格，并在 GPUI Kit 桌面窗口内由 WGPU 绘制。当前设备为 NVIDIA GeForce RTX 3050 Laptop GPU（Vulkan）。这证明真实几何数据可以进入原型视口；不代表绑定、动作或生产级显示效果已经通过。

## 资产

- 工作副本：`assets/characters/nren-12_working.blend`。原件 `D:\code\course\人物\nren-12.blend` 保持不变；二者创建时 SHA-256 一致。
- 视口输入：`assets/characters/nren-12_preview.glb`。从 Blender 5.2.3 LTS 导出，包含全部 16 个视口可见网格。
- 校验与导出记录：`assets/characters/nren-12.manifest.json`。

GLB 导出启用了 glTF Y-up 转换；目标运行时与最终坐标约定仍待确认。模型来源与授权也尚未记录。

## 已验证内容

- GPUI Kit 窗口、WGPU 设备和 GLB 网格加载/渲染可以协同工作。
- glTF 节点变换、顶点位置/法线/颜色、三角索引已载入；视口可旋转和缩放。
- 对 GLB 采用解析容器与二进制网格的加载路径；贴图单独解码，逐张缩放到 1024×1024 后堆叠成 `texture_2d_array`（层号 = GLB image 索引），shader 用 `TEXCOORD_0` 采样 base-color 图。8192² 源图不会整体进入显存。
- 640×640 的 WGPU 渲染与 readback 一次观测约 2–9 ms，受当前系统状态影响；不是帧率或端到端延迟基准。

## 尚未验证与限制

- 已解码 GLB 内嵌 base-color 贴图并在 WGPU 中采样：9 张贴图逐张解码到 1024×1024 后组成 `texture_2d_array`，顶点按 `TEXCOORD_0` 和贴图所在的 image 索引采样；无贴图部件回退到 `baseColorFactor`/顶点色。仅处理 base-color 贴图，法线/粗糙度/金属度等 PBR 通道仍未接入；导出资产没有骨架，仍只适合验证几何读取与视口集成。
- 原始人物在 Blender 中没有有效 Armature；有些网格虽有 Armature 修改器，但目标为空。
- 未验证拾取、对象分层选择、透明材质、纹理、蒙皮动画、变形、长时间运行或生产级 GPU 纹理共享。当前 WGPU→CPU readback→GPUI image 路径仍不是零拷贝。
- 视口相机初始角度仅用于让模型可见，左右和前向约定仍须基于目标运行时确认。

## 标注候选原型状态

已加入一个初始候选生成器：读取 GLB 中命名为 `3d人物头部模型` 的主体网格，将坐标转回 SHA 的 +Z-up 角色空间；按 T-Pose 高度比例提出 26 个身体/脸部参考点，再从局部网格截面估计部分深度，并在视口叠加左右着色的候选圆点。它是单样例的低置信度起点，不是通用人体识别，也不会自动确认或生成骨架。当前没有选择、拖动、补删、确认或持久化编辑能力；该项仍是下一步。

P1-1 已在此原型上叠加**草稿骨架**：候选点直接生成 SHA Skeleton 1.1 的 30 根骨骼（见下节），视口以 Bresenham 线段绘制骨链，左右蓝/粉、中轴琥珀、`root`/`eye` 控制骨灰色，并复用与候选点相同的深度遮挡规则（被几何挡住的线段画暗色）。检查器面板显示结构检查结果和与 Blender 参考骨架的偏差摘要。

骨名是冻结的下游契约：完整 30 根清单见 [SHA-V1 骨架约定 §5.1](../../规范/SHA-V1-骨架约定.md#51-冻结骨名表下游调用契约)。代码统一走 `src/config.rs` 的 `BoneName` 枚举（`BoneName::ALL` / `DEFORM` / `CONTROL` / `parse()`），新增模块不得再写骨名字面量；改名或增删骨骼必须先升 SHA-Skeleton 版本。

### 身体与衣物/头发的点位核对

候选坐标目前只从上述主体身体网格的顶点生成；衣服、头发和附件没有作为候选定位输入。对当前 Blender 场景按同一比例公式复算后，多数身体点离身体表面较近（约 0–0.08 个源场景单位），因此不能据此说它们被算法放到了衣服或头发网格上。这个距离检查只是近邻核对，不等于人工确认点位正确。`root` 是两脚之间、地面上的非变形控制点，不应按“离身体表面远”判错；它应单独按双脚支撑中点和地面高度验收。

另一个容易误判的原因是候选点可能位于身体内部（关节中心本来就不一定在表面）。视口现已读回深度缓冲：被几何遮挡的候选显示为银色环和暗色中心；没有被遮挡的候选保留左右/中轴颜色。这样点仍可在 X-Ray 下检查，同时能看出前方有模型表面，不再伪装成落在衣物表面。部件显隐、点选和人工修正仍待实现。颈部等处衣服可能比身体表面更近，界面要区分“关节中心在身体内部/衣物覆盖区域”与“点位误落到衣物网格”。

## 下一阶段：骨架与蒙皮管道

按 2026-12-14 优先级重排，下一阶段先打通端到端管道，标注确认闭环延后：

1. ~~从现有 26 个候选点在 Studio 内生成草稿骨架~~（已完成，见上节与下节回归入口）
2. 主体网格简化自动权重：最近骨段 + 衰减 + 平滑；求解器隔离在接口后，后续可替换为扩散求解。
3. WGPU 顶点蒙皮与姿态操控：骨骼拾取、拖动旋转、复位；九个探针动作做成预设并加方向断言。

头颈开缝、肘膝折叠等动作问题继续作为 warning，不挡流程；「未确认候选不能生成正式骨架」门槛在标注闭环回归后恢复。重排记录见[TODO 实施计划](../../TODO-实施计划.md)，标注数据约定见[关节候选与人工标注流程](../../蓝图/P1-关节候选标注流程.md)。

### P1-3 / P1-4 蒙皮与姿态

`src/pose.rs` 定义 `PoseState`（每骨局部三轴角，XYZ 欧拉）、`RigBind`（bind/局部矩阵）、关节矩阵求解 `J_i = W_i · B_i⁻¹` 与 CPU LBS；`character.wgsl` 在 GPU 上执行同样的 4 影响 LBS（SHA 空间计算，GLB 场景空间进出转换）。`--check` 运行 9 个语义探针 + 3 组镜像断言（`artifacts/p1-4-probe-report.txt`）。

视口操作：左键点击选中骨骼（高亮）· Alt+左键拖动绕局部 X 旋转（Alt+Shift=Y、Alt+Ctrl=Z）· R 复位选中骨、Shift+R 全部复位 · 左侧「POSE PROBES」九个按钮一键摆姿。骨架线和候选点随姿态移动。中立姿态下所有关节矩阵为 identity，渲染与静态模型一致。

### P1-1 草稿骨架回归入口

无头模式运行结构检查和 Blender 参考对比，不需要 GPU/窗口，可作为 CI 式回归：

```powershell
cargo run --locked -- --check
```

输出 8 项结构检查（必需骨骼/层级/左右镜像/可达 root/非零长度/轴正交右手系/变形骨数量/bind 一致性）和逐骨偏差表，报告落盘到 `artifacts/p1-1-draft-rig-report.txt`，结构检查失败时退出码为 1。参考骨架数据由 `assets/characters/p1_dump_rig_v1.py` 从 Blender v1 文件导出（`nren-12_p1_rig_v1_sha_axes.json`）；骨架变动后需重新导出。

### P1-2 简化自动权重

`src/rig/skinning.rs` 在加载时对主体网格求解权重：每顶点对变形骨段做 inverse-square 距离衰减，再做 2 轮邻接平滑，取前 4 影响归一化。当前有 55 根变形骨（含 P2-6 的 `brow_l/r` 与 30 根指骨）；眉骨求解器权重会被清除，改由头壳眉周衰减带提供。求解器在 `WeightSolver` trait 后，后续可替换为扩散求解而不改调用方。检查器面板显示权重摘要（`SKIN · P1-2` 分区）。`--check` 运行 20 项权重检查（含眉周皮肤跟随与下颌影响域）并落盘 `artifacts/p1-2-weights-report.txt`。关节变形质量仍延后处理。

**下颌影响域闸门（`loader/weights.rs::apply_jaw_region_gate`）：** 通用求解器把每根变形骨当成一条线段，下颌的骨段（髁突 → 下巴）正好穿过颅骨内部，而 `head` 骨从颅底向前上方长、并不覆盖后脑勺——后脑勺的顶点离下颌线段比离 `head` 线段更近，于是整个后脑勺、耳后、颈后、上胸口都被判给 `jaw`（实测头壳 21720 个顶点里 12880 个被下颌主导，占 59%）。闸门用三条几何边界把下颌的势力范围收回到下颌骨自己的地盘：**深度后界** = 髁突平面、**高度下界** = 下巴骨点、**高度上界** = 实测口裂缝线。边界随角色身高缩放，写进 `SkinWeights::jaw_region`，`--check` 用同一组边界复核（`jaw stays inside the mandible region` / `chin follows the jaw`）。实测下颌主导比例由 28.1% 降到 6.0%，张嘴 20° 时后脑勺、颈后、上胸口位移由 0.082 / 0.033 / 0.003 降到 0。

### P2-7 手指骨骼（SHA 1.2，60 骨）

每只手 15 根指骨（拇指 3 + 四指各 3），掌骨仍是 `hand_l/r`；1.2 相对 1.1 的变形骨 23 → 53（P2-6 又把眉骨升为变形骨，当前总数 55）。关节位置不靠猜：先把两只手渲染成**手背**图（实测只有这一侧稳定检出），用随包的 MediaPipe 手部 landmarker 取 21 点，再深度回投影到 SHA 空间，写进 sidecar，`load_glb` 读它建骨、解权重。四个视角全部评估后按置信度择优，并用 world landmarks 做尺度无关交叉校验。

```powershell
# 1. 烘焙关节（渲染手背图 → 检测 → 回投影 → 写 sidecar）
cargo run --locked -- --bake-hands
# 2. 只看 sidecar 内容（不重新检测）
cargo run --locked -- --show-hands
# 3. 出四组姿态图（open / fist / point / opposition，左右各一）
cargo run --locked -- --finger-pose --out ..\..\assets\characters\hand_probe_out\finger_pose
# 4. 定位拉伸最严重的三角形（配 --kind point --left/--right）
cargo run --locked -- --stretch --kind point --left
```

- sidecar 落在模型旁边：`<模型名>_hand_joints.json`，内含顶点量化签名。网格改动或换模型后签名失效，程序会**不加指骨**并在报告里明说，而不是编造关节；此时重跑 `--bake-hands` 即可。
- 权重不是纯距离渗透：掌骨主导的顶点只挂手掌骨（掌心保持刚性），指骨主导的顶点放行自己那条链，邻链只有在距离 2 倍以内时才参与（指间织带折中而不被扯成薄楔），正则项按手指尺度 `0.0005·H`。
- `--check` 里新增四类手指探针（握拳收拢 ≥25%、掌心位移 ≤0.01、点指只动食指、对掌拇指↔小指收拢），当前 20/20 pass。
- 已知限制：点指姿态在食指与中指根部有一片薄翻边，来自资产本身指间那层很薄的 web 面片（静息和只动拇指的对掌姿态从侧视角同样可见），不是权重错；改拓扑或加形态键才能消掉。

## 视口操作

- **自由视角（默认）**：左键拖动旋转；`Shift` + 左键拖动平移；滚轮以鼠标所在位置为中心缩放（`app.rs::zoom`：缩放比例同时作用于 pan，并按光标的 NDC 偏移把视线目标移向光标，光标下的点在屏幕上保持不动）。放大后若模型显示不全，用 `Shift` + 左键把视口拖到头部等目标区域。
- **固定视角**：点击右上角带锁图标的「固定视角」按钮切换。启用后：
  - 普通左键拖动**不再旋转**，只能 `Shift` + 左键平移与滚轮缩放；
  - 小键盘 `8` / `2` / `4` / `6` 分别切到前（`−Y`）/ 后（`+Y`）/ 左（`+X`）/ 右（`−X`）四个正交视图，主键盘数字键同样可用；
  - 小键盘 `7` / `9` 分别切到顶（`+Z`）/ 底（`−Z`）两个正交视图，主键盘数字键同样可用；六个正交视角均为精确轴向，不会出现任意俯仰角。
- **右上角轴罗盘**：随相机朝向实时更新，X 红、Y 绿、Z 蓝；点击轴向端点（含 Z 轴顶/底）可直接吸附到该方向的正交视图。实心圆点表示轴指向观察者，空心圆环表示背向观察者。

罗盘采用与 WGPU 渲染器完全相同的相机基向量计算，因此屏幕上的轴向与主视口一致。GPUI 把内联 SVG 当作单色 alpha 遮罩渲染，罗盘按颜色拆成多个叠放图层。

形态键生成与眼睑闭合校准的操作步骤见 [操作/形态键生成与眼睑闭合校准.md](操作/形态键生成与眼睑闭合校准.md)。

## 运行

在本目录运行：

```powershell
cargo run --locked
```

项目固定 Rust 1.100.0。资源由 `crates/model-core/src/runtime.rs` 按 exe 相对路径解析：发布包从 exe 同级的 `runtime/` 与 `assets/` 读取；源码运行时自动向上查找工作区，不需要 `CARGO_MANIFEST_DIR`。

### 无界面检查（headless）

只跑 `--check` / `--check-binding` 时用独立的 `studio-check`：它只依赖 `model-core`（约 66 个 crate），不编译、不链接 gpui / wgpu / MediaPipe。

```powershell
cargo run --locked -p studio-check -- --input artifacts/e2e_run1.glb --check
```

参数与 `studio` 的检查路径一致（支持 `--body-node`、`--binding`、`--smplx-template`、`--check-binding`），报告同样写入 `artifacts/arp-body-runtime-report.txt`。原 `cargo run --locked -- --input ... --check` 保留不变。

### 编译加速

构建配置集中在 `Cargo.toml` 与 `.cargo/config.toml`，改依赖后首次全量编译会变慢，日常增量不受影响。

- `.cargo/config.toml` 为 `x86_64-pc-windows-msvc` 设置 `linker = "rust-lld"`，用工具链自带的 rust-lld 替换 `link.exe`（不能用 rustflags 的 `-C link-arg=-fuse-ld=lld`，那会被 link.exe 以 LNK4044 忽略）。修改链接器配置会触发一次全量重编。
- `[profile.dev.package."*"] opt-level = 2`（原为 3），仅 `image/png/fdeflate/miniz_oxide/flate2/zune-jpeg/zune-core` 维持 3，保住 8K 贴图解码速度。`model-core` 与 `viewport-render` 保持 2，本包保持 opt-level 0 + `line-tables-only`。
- `crates/model-core/build.rs` 在三个线程里并行编译 bullet hull、Eigen heat_solver、dualcon 三个 C++ 库（`cc` 仍为串行单文件）。
- `[profile.release]` 使用 `codegen-units = 64`、`strip = "symbols"`、`debug = 0`、`lto = false`，缩短发布构建；实测全量 release 7m21s，产物约 55 MB（较旧配置 53.9 MB 略增约 2%）。需要极致运行性能时再把 `codegen-units` 调回 16。
- 看瓶颈用 `cargo build --locked --timings`，报告在 `target/cargo-timings/`。`cargo check`、`cargo test -p model-core --lib` 的链接成本更低，适合内循环。

2026-12-29 本机（20 逻辑核）实测：改一行源码后的增量 `cargo build --locked` 从约 28 s 降到约 12 s；全量冷编译从 30m05s（opt3 + 串行 C++）降到 10m24s（opt2），`build.rs` 并行后构建脚本本身约 30 s。不同负载下波动较大，以 `--timings` 为准。另建议把 `target/` 加入 Windows Defender 排除项，并可在本机使用 `sccache`（`RUSTC_WRAPPER=sccache`）缓存跨 worktree 的依赖编译。

### 源码导航

首次使用请看 [AI 代码导航使用指南](../../.minimax/skills/project-code-navigator/README.md)，内含新窗口提示词、任务交接示例和 PowerShell 查询命令。

从 [AI 工作入口](AGENTS.md) 或 [按功能查文件](.ai/ROUTER.md) 开始。主窗口状态在 [app](.ai/modules/app.md)，具体事件按功能拆分到多个 impl，界面装配与控件见 [ui](.ai/modules/ui.md)。跨库别名和着色器选择见 [架构边界](.ai/ARCHITECTURE.md)。

首次使用与缓存检查见 [索引和验证](.ai/VALIDATION.md)。继续未完成的任务见 [交接说明](.ai/HANDOFF.md)。

## 随 exe 分发

MediaPipe 的 `download` feature 已关闭，程序不会联网下载原生库。分发目录按下面的结构组织：

```text
studio.exe
runtime/mediapipe/libmediapipe.dll
runtime/models/face_landmarker.task
assets/characters/nren-12_preview.glb
assets/characters/nren-12_p1_rig_v1_sha_axes.json
```

构建后可在本目录执行：

```powershell
New-Item -ItemType Directory -Force -Path "target/release/runtime/mediapipe","target/release/runtime/models","target/release/assets/characters" | Out-Null
Copy-Item "runtime/mediapipe/libmediapipe.dll" "target/release/runtime/mediapipe/"
Copy-Item "runtime/models/face_landmarker.task" "target/release/runtime/models/"
Copy-Item "../../assets/characters/nren-12_preview.glb" "target/release/assets/characters/"
Copy-Item "../../assets/characters/nren-12_p1_rig_v1_sha_axes.json" "target/release/assets/characters/"
```

`--annotate-face` 会在首次加载前把 `MEDIAPIPE_LIB` 指向 `runtime/mediapipe/libmediapipe.dll`；手动设置 `MEDIAPIPE_LIB` 或从外部指定 `MODEL_BONES_STUDIO_ROOT` 可覆盖默认布局。缺少随包 DLL 时命令直接报错，不会静默回退到网络下载。

## 截图

- `artifacts/nren-12-glb-in-studio.png`：真实人物 GLB 经 WGPU 显示在 GPUI 窗口中的截图。
