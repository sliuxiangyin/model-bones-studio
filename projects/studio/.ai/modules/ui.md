# GPUI

工程错误经 `StudioPrototype.project_alert` 交给 `src/ui/shell.rs` 的 `open_alert_dialog`。`src/ui/gizmo.rs` 的 `viewport_overlay_cutouts` 在弹窗/菜单/抽屉打开时让原生子窗口避开 GPUI 层；右上角坐标轴由 wgpu 叠加层绘制。

顶栏和面板先看 panels，树节点看 inspector，共用颜色看 palette。点击生效问题转 app。

首查 `src/ui/panels.rs` 中的 `top_bar`。

| 文件 | 职责 |
|---|---|
| `src/ui/annotation_label.rs` | 底栏选中标注的中英文名称与角色左右侧 |
| `src/ui/mod.rs` | 界面子模块入口 |
| `src/ui/shell.rs` | 主窗口 Render 装配与布局 |
| `src/ui/bottom.rs` | 全宽底部 Console、分隔条、任务状态、性能计时、过滤与复制。隔离测试同时设置 `MBS_LOAD_PROFILE=1` 和 `MBS_PROFILE_OPEN_ONCE=1` 可在任务结束后自动退出 |
| `src/ui/partition.rs` | 身体分区工作区状态、投影、重绘和识别，面板入口转发到 partition/panel.rs，围栏与平移查 partition/interaction.rs |
| `src/ui/partition/history.rs` | 分区撤销、重做和历史上限，独立于绘制及拾取 |
| `src/ui/partition/panel.rs` | 分区面板与预览控件组装 |
| `src/ui/partition/preview.rs` | 分区预览控件与交互绑定 |
| `src/ui/partition/interaction.rs` | 围栏手势、笔画与指针事件 |
| `src/ui/partition/camera_tests.rs` | 分区相机、笔刷与围栏回归测试 |
| `src/ui/partition_main.rs` | `sync_partition_view` 对齐主相机与拾取深度，`partition_pointer` 分发工具操作，`close_partition` 还原显示 |
| `src/ui/partition_session.rs` | `for_edit` 初始化草稿，`press_key` 和 `release_key` 统一双端键盘，`action` 与 `prompt` 确认重算、放弃和重识别 |
| `src/ui/partition_motion.rs` | G/R 按帧合并移动、后台截面预览、过期结果过滤和耗时统计 |
| `src/ui/partition_drag.rs` | 分区围栏与平移的窗口移动监听、视口外释放、失焦取消和悬停回归 |
| `src/ui/partition_trace.rs` | 分区 S 加左拖诊断，工作目录 logs/partition-s.log，记录事件、轴向和绘制半径 |
| `src/ui/partition_ring.rs` | 主环拾取、副环淡入淡出、悬空与贴合动画、G 移动方向预览、自动方向开关、R 与角度输入锁定、X 删除 |
| `src/ui/partition_paint.rs` | `flash_pixels` 只改显示副本，起笔恢复原色。`brush_seed` 在笔圈内查找可见主体，`surface_vertex` 按邻接面补判轮廓，`resize_grid` 使投影缓存失效。复用围栏权限，局部分色保留轮廓透明度 |
| `src/ui/partition_gpu.rs` | `resolution` 按 DPI 设定网格，`Preview::draw` 离散分色、2×2 超采样并独立读取中心深度。`physical_grid` 和 `discrete_boundary` 验证尺寸及颜色边界 |
| `src/ui/panels.rs` | 顶栏三模式弹出菜单、面板、视口和状态栏 |
| `src/ui/panels/lighting.rs` | 光照菜单和选项 |
| `src/ui/panels/pose.rs` | 姿态控制面板 |
| `src/ui/panels/pose/fk.rs` | 四肢 IK/FK 切换、FK 关节段选择、局部 XYZ 编辑和归零 |
| `src/ui/pose_window.rs` | 姿态抽屉与原生视口裁切 |
| `src/ui/weight_window.rs` | 权重涂抹抽屉与坐标轴下方的涂抹、身体分区、重新计算绑定按钮，力度/衰减/笔刷大小滑杆（初值随笔刷参数重建）、逐笔撤销恢复计数、清除确认与提示，底部固定「关闭 / 保存」操作栏 |
| `src/ui/inspector/regions.rs` | 检查器区域列表，复用对象树行、滚动容器和显隐按钮 |
| `src/ui/inspector/skin.rs` | 骨骼页蒙皮诊断、图例、Ctrl 单击顶点查询与影响骨跳转 |
| `src/ui/inspector.rs` | 检查器卡片、树行和对象层级展示 |
| `src/ui/inspector/bones.rs` | 骨骼行和骨骼标签页 |
| `src/ui/inspector/objects.rs` | 对象行和形态键编辑面板 |
| `src/ui/model_picker.rs` | 视口内的 GLB 文件选择面板 |
| `src/ui/widgets.rs` | 共用面板标题与区块标题、显隐图标、报告行和公共卡片 |
| `src/ui/palette.rs` | 检查器与标注共用字号、主题色和视口背景色 |
| `src/ui/compass.rs` | 检查器正交视角按钮 |
| `src/ui/gizmo.rs` | 原生视口 overlay 裁切（模式/灯光菜单与抽屉），坐标轴改由 backend/gizmo_overlay.rs 绘制 |
