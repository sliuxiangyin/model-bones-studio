# 功能入口

| 地图 | 问题 | 首查符号 |
|---|---|---|
| [命令行与入口](modules/cli.md) | 无头参数解析、用法、退出码与二进制装配 | `parse_args` |
| [场景层](modules/scene.md) | 资产与实例登记、局部与世界变换、层级环、包围盒与快照 | `snapshot` |
| [资产层](modules/asset.md) | glTF 解码、节点与图元、材质与贴图、缓存与错误定位 | `load_asset` |
| [相机与取景](modules/camera.md) | 视图投影求值与按包围盒取景 | `frame_bounds` |
| [渲染层](modules/render.md) | 设备创建、离屏目标、清屏、读回、资产上传与场景绘制 | `render_scene` |
| [图像落盘与校验](modules/image.md) | PNG 编码、原子写入、独立解码与像素校验 | `check_pixels` |
