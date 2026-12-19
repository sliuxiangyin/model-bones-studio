# 视口与着色器

画面异常从 draw 查起，资源绑定看 init。拾取比对 camera 和 pick，原生窗口事件转 app。

首查 `crates/viewport-render/src/backend/init.rs` 中的 `new_with_size`。

| 文件 | 职责 |
|---|---|
| `crates/viewport-render/src/lib.rs` | 渲染库导出与领域别名 |
| `crates/viewport-render/src/backend.rs` | GPU 上下文、资源状态和后端子模块入口 |
| `crates/viewport-render/src/backend/init.rs` | 设备、管线、纹理和着色器绑定 |
| `crates/viewport-render/src/backend/resources.rs` | 贴图数组、形态键表与骨架叠加行的共享构建 |
| `crates/viewport-render/src/backend/reload.rs` | 同一 GPU 设备上换模型的资源重建 |
| `crates/viewport-render/src/backend/draw.rs` | 交互帧绘制、叠加实例和呈现 |
| `crates/viewport-render/src/backend/raw.rs` | 离屏原始帧读取 |
| `crates/viewport-render/src/backend/surface.rs` | 子窗口表面配置、缩放与取帧 |
| `crates/viewport-render/src/service.rs` | 渲染线程、命令、帧消息与共享骨架 |
| `crates/viewport-render/src/camera.rs` | 相机矩阵和屏幕投影 |
| `crates/viewport-render/src/gizmo.rs` | 方向轴布局、缩放与命中几何 |
| `crates/viewport-render/src/overlay.rs` | 骨骼和地标的叠加颜色与锚点 |
| `crates/viewport-render/src/character.wgsl` | 实际人物顶点蒙皮、形态键与像素着色，按 init 引用定位 |
| `crates/viewport-render/src/post.wgsl` | 后处理与 FXAA 抗锯齿 |
| `crates/viewport-render/src/overlay_compute.wgsl` | GPU 叠加投影计算 |
| `crates/viewport-render/src/pick.wgsl` | 组件 ID 掩码采样与拾取 |
| `crates/viewport-render/src/mip.wgsl` | 贴图降采样 |
| `crates/viewport-render/src/viewport.wgsl` | 旋转预览着色器，当前 init 未直接引用 |
