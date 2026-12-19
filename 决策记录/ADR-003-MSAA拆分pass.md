# ADR-003：真 4x MSAA 采用"颜色/深度 4x + 部件编号图单采样"拆分 pass

- **日期：** 2026-12-16
- **状态：** 生效
- **关联：** `归档/视口GPU渲染优化方案.md` §5

## 背景

要真正开启 4x MSAA。障碍：mesh pass 原本同时写颜色 `scene` 与整数格式 `part_texture`（R32Uint）用作点击拾取；一个 render pass 的附件采样数必须一致，整数格式 MSAA + resolve 在 wgpu/Vulkan 上受限。overlay 遮挡又要求单采样深度。旧记录里"已开 MSAA"实为错误说法（实际只有 FXAA）。

## 备选

1. 超采样替代（2× 分辨率单采样 + 下采样）——无兼容问题但带宽 ×4
2. 拆分 pass：颜色+深度走 4x 并 resolve，部件图单独单采样 pass 再画一遍
3. 全链路 4x（颜色/深度/部件图全 MSAA，overlay 改采多采样深度）——收益最大风险最高

## 结论

选 2。颜色与深度用 `sample_count: 4` 并 resolve 回单采样 `scene`；`R32Uint` 部件编号图另起单采样 pass 绘制；overlay 遮挡仍读单采样深度；headless `render_raw` 路径不动。

## 后果

- 正面：拾取仍拿到精确整数 id，边缘画质从源头平滑；三份 artifacts 不受影响。
- 代价：几何多画一遍；需单独回归描边/骨架遮挡/FXAA 一致性。GUI 实机手感与帧时间仍待人工验收。
