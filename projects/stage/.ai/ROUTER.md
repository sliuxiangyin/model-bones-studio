# 功能入口

| 地图 | 问题 | 首查符号 |
|---|---|---|
| [命令行与入口](modules/cli.md) | 无头参数解析、用法、退出码、脚本 I/O 预检（首次原地保存前豁免、父目录缺失判定、保存成功/失败分支的保守覆盖）、`--time` 开发固定时刻与 daylight 报告/二进制装配 | `parse_args` |
| [场景层](modules/scene.md) | 资产与实例登记、局部与世界变换、层级环、包围盒与快照、灯光/相机/可选 daylight 作者描述解释与保留 | `snapshot` |
| [场景文件与存储](modules/storage.md) | v1 场景读写、机位预设与默认机位校验、路径授权、缺失占位、目标覆盖保护、原子保存与严格回读、另存新根资产相对路径重算/拒绝与重新关联 | `open_scene` |
| [编辑层](modules/editor.md) | 命令、权限、历史、选择、变换事务、机位增删改与默认机位、观察模式/过渡/目标丢失、贴合支撑与镜头避障路径/保守判定/切镜、默认机位恢复、瞬态宿主/固定时间与自动昼夜脚本 | `apply` |
| [界面层](modules/app.md) | 窗口、左栏场景/机位页签与机位面板（列表/摘要滚动布局与真实滚轮）、灯光/自动昼夜面板与宿主时钟采样、贴合支撑按钮与报告、首次保存路径与已有文档点击保存预检、输入与步进取证 | `run_from_args` |
| [空间查询](modules/spatial.md) | 世界三角形索引、射线与遮挡拾取、支撑面贴合（含平底面交叠采样）、近裁净空与保守区间/连续路径/交点见证、视口坐标换算 | `SpatialIndex` |
| [资产层](modules/asset.md) | glTF 解码、节点与图元、材质与贴图、缓存与错误定位 | `load_asset` |
| [环境层](modules/environment.md) | HDRI 解码、图像照明预计算、宿主本地时间采样（Windows Bias/StandardBias/DaylightBias 语义）与自动昼夜演示曲线、一帧灯光环境参数求值（含可选合成日光及独立第 9 槽位） | `resolve_lighting` |
| [相机与取景](modules/camera.md) | 机位预设解析/校验与 JSON 保留、姿态与最短弧插值、输出画幅矩形、视图投影求值与按包围盒取景 | `CameraPreset` |
| [渲染层](modules/render.md) | 设备创建、离屏目标、清屏、读回、letterbox 合成、资产上传、场景绘制与光照材质/阴影路径（9 槽灯光 uniform：8 手动 + 1 合成昼夜光） | `render_scene` |
| [图像落盘与校验](modules/image.md) | PNG 编码、原子写入、独立解码与像素校验 | `check_pixels` |
| [数字人角色](modules/character.md) | 带骨骼 GLB 读取与蒙皮、人形骨骼角色识别/覆盖表、片段采样与调色板、待机/走/停/转身/挥手动作状态机、角色摘要与替换接口 | `load_with_options`（`CharacterAsset`） |
| [数字人舞台](modules/show.md) | 四景别与跟随/环绕导播、可调聚光灯/补光、GPU 蒙皮舞台渲染器与阴影、Win32 子窗口 wgpu 直接呈现、`stage-show` 界面/演示脚本/取证捕获与实时报告 | `update`、`render_surface`、`tick` |
