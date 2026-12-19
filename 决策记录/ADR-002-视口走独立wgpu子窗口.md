# ADR-002：视口走独立 wgpu 子窗口，而非把外部纹理塞进 GPUI

- **日期：** 2026-12-15
- **状态：** 生效
- **关联：** `归档/视口GPU渲染优化方案.md`、TODO「阶段实施方案」

## 背景

视口原为「wgpu 离屏渲染 → readback → CPU 像素 → GPUI RenderImage」，每帧有 CPU 像素往返。目标是去掉往返、真正用 GPU。需要决定渲染结果如何呈现到 UI。

## 备选

1. 把 wgpu 外部纹理直接交给 GPUI 显示
2. 独立 wgpu 原生子窗口直接 present
3. 维持 readback 现状

## 结论

选 2。上游调研：GPUI 0.3.0 / gpui-kit 1.0.0 未提供稳定外部纹理接口（gpui #1666/#3168/#4007 均 `not_planned`，Zed #60572/#64849 无合入实现）；打快照补丁会绑死版本。因此改走独立 wgpu 子窗口，Windows 用自建 HWND 复用 gpui 消息泵。

## 后果

- 正面：颜色输出零回读，状态栏显示 `(surface)`；渲染核心 crate 不依赖 gpui-kit。
- 代价：输入翻译、DPI/坐标映射、拾取闭环、窗口生命周期都要在新宿主落地点；罗盘/按钮当初因此移到右侧面板（后来又以 wgpu overlay 方式叠加回视窗角落）。
- 保留回退：`MODEL_BONES_STUDIO_NATIVE_VIEWPORT=0` 可切回 readback 路径。
