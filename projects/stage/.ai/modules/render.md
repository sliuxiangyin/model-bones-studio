# 渲染层

首查 `src/render/scene_render.rs` 中的 `render_scene`。

| 文件 | 职责 |
|---|---|
| `src/render/mod.rs` | 渲染层模块声明与导出 |
| `src/render/device.rs` | 适配器、设备与队列创建，后端描述与软件后端标记 |
| `src/render/offscreen.rs` | 离屏目标、清屏与行对齐填充剥离，分配纹理前校验回读缓冲上限；`compose_frame_in_rect` 将内框帧居中贴入视口并填充 letterbox 背景色 |
| `src/render/readback.rs` | 读回缓冲的申请、拷贝、映射与填充剥离 |
| `src/render/gpu_asset.rs` | 资产上传：顶点缓冲（位置、法线、切线、UV 共 48 字节，缺法线按面积加权现算）、索引缓冲、材质贴图与资源统计口径（逻辑引用与物理分配分列）；记录图元是否带逐顶点切线 |
| `src/render/pipeline.rs` | P1 无光照场景管线：三组绑定、深度状态与 1×1 白色兜底纹理 |
| `src/render/scene_render.rs` | 场景绘制入口与分派：`RenderOptions`（反转顺序、清屏色、`lighting`、`sample_count`）与 `RenderStats`；没有灯光配置时完全走 P1 无光照路径，带灯光或环境配置时转交 `lit`；`LETTERBOX_COLOR` 与 `render_scene_in_viewport` 按 `PixelRect::fit_aspect` 内框栅格化并合成 letterbox（非场景清屏色） |
| `src/render/resources.rs` | 场景 GPU 资源登记：资产按已解码对象复用物理上传，光照路径的材质绑定组按物理分配惰性建立一次，环境纹理按已解码 HDRI 对象缓存（同一张图只预计算并上传一次） |
| `src/render/lit/mod.rs` | 光照路径编排：阴影通道 → 不透明与镂空 → 背景 → 混合透明 → 多重采样解析 → 读回；`select_active_lights` 先按 `max_lights`（夹在 1..=8）截断启用的手动灯并计 `lights_dropped`，再把启用的合成昼夜光追加到独立第 9 槽位（不占手动灯名额）；`LitStats` 逐项计数（实际参与照明的 `lights`、丢弃数、阴影灯与通道、环境、采样、混合/镂空/不透明绘制）；向阴影 map 槽位 uniform 传真实 near/far，并按 `LightFrame.shadow_bias_mode` 写入阴影模式 |
| `src/render/lit/descriptors.rs` | 管线描述：着色器模块、48 字节顶点布局与三条管线的状态（混合透明不写深度、阴影通道不剔除并带深度偏移、背景深度测试放在远裁剪面） |
| `src/render/lit/pipelines.rs` | 管线集合与默认资源：场景管线按「多重采样 × 混合 × 背面剔除 × 绕序」组合共 16 条，阴影一条，背景按采样数两条；材质、阴影与环境三套采样器，以及缺贴图时的 1×1 默认贴图（基础色/金属粗糙度/遮蔽/自发光为白，法线为 (128,128,255)） |
| `src/render/lit/layouts.rs` | 光照路径绑定组布局与构造：帧、每绘制项与阴影通道帧各一块 uniform，材质五张贴图加采样器，阴影两张深度数组加比较采样器与环境三张贴图加采样器合并在同一组，整帧只用四个绑定组 |
| `src/render/lit/uniforms.rs` | 帧与每绘制项的 uniform 字节布局（全部成员为 4 字节对齐的 vec4/mat4x4，与 WGSL 逐字段对应）；`MAX_UNIFORM_LIGHTS = MAX_MANUAL_LIGHTS(8) + 1 = 9`（8 手动灯 + 1 独立合成昼夜光），`FRAME_UNIFORM_SIZE = 208 + 9×144 = 1504`，`frame_bytes` 写满 9 槽（无灯槽补零）；`LightUniform.shadow_mode` 复用 `cone_shadow.w`（0 关闭 / 1 线性 / 2 旧 v1 NDC） |
| `src/render/lit/draw.rs` | 光照绘制列表：按快照展开实例、取出材质并决定管线状态；提交顺序先不透明与镂空（按实例顺序）再混合透明（按实例世界包围盒中心到相机距离由远到近，粒度是对象不是三角形） |
| `src/render/lit/shadow.rs` | 阴影分配与通道矩阵：方向光与聚光共用 4 张 1024 阴影贴图，点光最多 2 盏、每盏六个 512 面，近裁剪面 0.05 米；方向光按场景包围球取正交范围，`ShadowSlot::Map` 记录 near/far（方向 `radius*0.5..radius*3.5`、聚光 `0.05..range`）供线性深度偏移换算；超槽位的灯不投影但仍照明并计数 |
| `src/render/lit/env.rs` | 环境纹理上传：背景、漫反射辐照度与镜面预滤波 mip 链全部按 `Rgba16Float` 上传；没有环境图时用 1×1 黑色占位，着色器按标志位不采样 |
| `src/render/lit/shaders/lit.wgsl` | 光照片元着色（帧 uniform `lights: array<Light, 9>`，主循环按 `index < 9`）：金属度-粗糙度 PBR、三种灯与实时阴影（方向光/聚光 3×3 PCF，点光按主轴选面单次比较）、IBL 漫反射与镜面、曝光与色调映射，最后只做一次 sRGB 显示编码；材质贴图按 sRGB/线性通道分别解码，法线贴图在无 TANGENT 时用屏幕空间导数重建切线空间（切线对齐 +U、bitangent 保持 +Y 向上，含 w 手性符号）；`cone_shadow.w > 1.5`（旧 v1 显式/`legacy`）用旧 NDC 深度比较且不叠加坡度项，否则（缺省/marker=linear）在线性光空间深度范围生效（点/聚光经 `perspective_depth` 换算，另加 `shadow_slope` 与纹素尺度自动项，主循环按几何法线传 N·L）；两模式法线偏移均按世界空间米 |
| `src/render/lit/shaders/shadow.wgsl` | 阴影深度通道着色器：只写深度，不写颜色 |
| `src/render/lit/shaders/background.wgsl` | 背景着色器：全屏三角形画等距柱状 HDRI，深度测试在远裁剪面，不写深度；帧 uniform 灯光数组与 `lit.wgsl` 同步为 9 槽 |
| `tests/p1_r2_gpu_sharing.rs` | R2 GPU 回归：同一资源不同 ID 复用 GPU 上传、移除一个实例另一个仍可绘制、独立副本不合并，以及 CLI 场景输出成对提交与暂存失败保护 |
| `tests/p4_lit_render.rs` | P4 光照渲染回归：方向光与无光照路径不同、点光与聚光各用阴影槽位、逐灯关阴影、超限灯计数、4×MSAA 解析、混合与镂空材质绘制、环境背景与照明独立 |
| `tests/p5_aspect_render.rs` | A53 渲染：16:9/9:16 在多种窗口比例下圆形不拉伸；运行模式切换/观察机位不覆盖作者配置或默认机位 |
| `src/render/scene.wgsl` | P1 无光照基础色着色器（贴图与目标都是 Rgba8Unorm，不做 sRGB 转换） |

渲染层只读场景快照与资产数据，不改场景、不写盘。同一资产的多个实例共享同一批 GPU 资源。输出画幅只决定渲染内框与黑边，窗口/视口比例与场景清屏色分离；内框矩形由 `camera::PixelRect::fit_aspect` 提供，渲染层不写会话状态。

P7（A72）：渲染层不新增专用昼夜着色器或阴影逻辑；`FrameLighting.lights` 已包含环境层追加的合成方向光（`id="daylight"`、`cast_shadow=false`），按现有光照片元与 uniform 处理。R2 起 uniform/着色器扩为 9 槽：8 槽上限仍只约束手动灯（超过 8 盏的手动灯仍被丢弃并计入 `lights_dropped`），合成昼夜光单独占第 9 槽，因此恰好 8 盏手动灯 + 自动昼夜光时 `LitStats.lights=9`、`lights_dropped=0`，不替换也不挤掉手动灯；背景/照明/曝光/色调映射仍按原环境路径。
