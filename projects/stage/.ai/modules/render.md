# 渲染层

首查 `src/render/scene_render.rs` 中的 `render_scene`。

| 文件 | 职责 |
|---|---|
| `src/render/mod.rs` | 渲染层模块声明与导出 |
| `src/render/device.rs` | 适配器、设备与队列创建，后端描述与软件后端标记 |
| `src/render/offscreen.rs` | 离屏目标、清屏与行对齐填充剥离，分配纹理前校验回读缓冲上限 |
| `src/render/readback.rs` | 读回缓冲的申请、拷贝、映射与填充剥离 |
| `src/render/gpu_asset.rs` | 资产上传：顶点缓冲、索引缓冲、基础色纹理与资源统计口径（逻辑引用与物理分配分列） |
| `src/render/pipeline.rs` | 场景管线：三组绑定、深度状态与 1×1 白色兜底纹理 |
| `src/render/scene_render.rs` | 场景绘制：按已解码资产复用 GPU 上传、按快照展开绘制列表、反转顺序、深度测试绘制与读回 |
| `tests/p1_r2_gpu_sharing.rs` | R2 回归：同一资源不同 ID 复用 GPU 上传、移除一个实例另一个仍可绘制、独立副本不合并 |
| `src/render/scene.wgsl` | 无光照基础色着色器 |

渲染层只读场景快照与资产数据，不改场景、不写盘。同一资产的多个实例共享同一批 GPU 资源。
