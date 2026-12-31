# 数字人舞台：导播、灯光、渲染与实时界面

首查 `src/show/director.rs` 中的 `update`、`src/show/render/mod.rs` 中的 `render_surface` 与 `src/show_ui/app.rs` 中的 `tick`。

| 文件 | 职责 |
|---|---|
| `src/show/mod.rs` | 导播、灯光、渲染、取证捕获模块声明与导出；`lib.rs` 中 `pub mod character` 与 `pub mod show` |
| `src/show/director.rs` | 四景别（特写按脸部居中约 0.55 头高、近景躯干约 0.72、全身头脚全入约 0.80、远景约 0.36）与两组独立运镜（跟随：人物朝向 + 22 度 3/4 构图、水平速度前馈、垂直 τ=0.45 滤步态；环绕：16°/s、切环绕从当前方位起步、中心随人并带前馈）；全部相机量连续指数平滑，无显式过渡状态机，过渡中改选从当前位置收敛；`nudge_azimuth/pitch/zoom` 手动微调；`FramingMetrics` 与投影工具 | 
| `src/show/lighting.rs` | `StageLighting` 可调聚光灯（开关/强度/外锥角/相对人物方位/俯仰/距离/颜色）与冷色补光（开关/强度/方位/俯仰/颜色）及环境光/背景/地面系数，`solve(center, heading_yaw)`（`heading_yaw` 为弧度，方位/俯仰为度，人物转向时主光/补光绕中心随之旋转）输出 `LightRig` 世界参数与阴影矩阵；`sanitize` 限幅 |
| `src/show/render/mod.rs` | 独立舞台渲染器：`ShowRenderer::new`（含着色器编译信息错误诊断）、`upload_character`（顶点/索引/材质/贴图上传）、`render_surface`（直接绘制交换链纹理并 present，4xMSAA resolve，统计编码提交/GPU 等待耗时）、`capture`（离屏单帧读回 RGBA8 写图，仅取证用）；阴影通道独立绑定组（帧 uniform + 蒙皮调色板），主通道三套管线（角色/地面/背景，支持 Rgba8Unorm 与 Bgra8Unorm）；常量 `SHADOW_MAP_SIZE=1024`、`SHOW_MSAA_SAMPLES=4`、`FRAME_UNIFORM_SIZE=352` |
| `src/show/render/show.wgsl` | 舞台着色器：GPU 蒙皮（128 关节 uniform 调色板）、聚光灯 9 点 PCF 阴影（透视除法后采样）、补光、ACES 近似色调映射与 sRGB 编码、1m/4m 抗锯齿地面网格与软光池、渐层背景与暗角 |
| `src/show/capture.rs` | 取证捕获（`stage-show --capture <dir>`）：固定步长 1/60 跑景别构图、步态序列、挥手序列、环绕、过渡中改选、灯光对比，写 PNG 帧、联系表（image 拼图）与 `report.json`（设备、角色、构图/动作/运动指标、逐帧记录、帧耗时统计） |
| `src/show_ui/mod.rs` | `stage-show` 二进制命令入口（`#[path]` 引入界面模块，不改库入口）：参数解析（实时窗口/取证捕获/--help）、启动错误与 `launch` 暗色 GPUI 窗口、捕获摘要打印、参数解析单测 |
| `src/show_ui/app.rs` | 实时界面状态与引擎 `Engine`：GPU 上下文/舞台渲染器/角色/动作/导播/灯光；8ms 定时唤醒（release 实机 60-64fps，中位帧耗时约 1.0–1.4ms）；`ViewportEvent` 处理鼠标拖动/滚轮/虚拟键；演示脚本 `DemoRunner`（22.8s 景别/运镜/动作/灯光时序，手动操作即接管）；实时报告 `live-report.json`（呈现帧数、帧耗时分布、每 0.25s 采样、状态） |
| `src/show_ui/native.rs` | Win32 `WS_CHILD` 子窗口 FFI（WndProc 转发鼠标拖动/滚轮/WM_KEYDOWN，吞右键菜单）与 `SurfaceHost`（`create_surface_unsafe` 从子窗口 HWND 建 wgpu 交换链，选 Rgba8Unorm/Bgra8Unorm，AutoVsync，直接 present） |
| `src/show_ui/view.rs` | GPUI 暗色外围控件：顶栏（景别/运镜/动作、演示与 FPS）、右侧可滚动控制面板（四景别、跟随/环绕与环绕速度/暂停/复位、五动作与复位人物、灯光开关与 8 项步进、状态与错误）、左侧视口测量画布（子窗口覆盖其上）；快捷键 1-4 / Q W / I G S T H / R |
| `src/bin/stage-show.rs` | 二进制入口：解析参数并运行，用法错误退出码 2，运行失败退出码 1 |
| `tests/p_human_director.rs` | 导播集成测试：四景别构图指标、跟随步态滤波与水平跟踪、环绕扫过与中心跟随、转身方位跟随、行走中切镜与过渡中改选不中断动作 |
| `tests/p_human_render.rs` | 真实 GPU 渲染测试：本机设备建管线、上传角色、四景别捕获非空白与构图、主光/补光/背景/动作响应、行走环绕构图 |


本地取证工具（不入库，位于 `projects/stage/tools/`）：`screenshot_window.ps1`（按主窗口矩形置顶截屏）、`stage_show_demo_evidence.ps1`（演示模式置顶截屏并汇总报告，交还原焦点）、`stage_show_manual_evidence.ps1`（按时间线向子窗口注入按键/拖动/滚轮并同步截屏）、`stage_show_input.ps1`（单次输入注入）。

实时呈现路径：GPUI 窗口内 `WS_CHILD` 子窗口由 wgpu `Surface` 直接绘制并 `Queue::present`，交互路径不读回整帧；CPU 读回只在 `--capture` 取证模式读单帧写 PNG。Windows 实机为 RTX 3050 Laptop（Vulkan，驱动 591.86），交换链 `Rgba8Unorm`。
