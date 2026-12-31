# 界面层

首查 `src/app/mod.rs` 中的 `run_from_args`。

| 文件 | 职责 |
|---|---|
| `src/app/mod.rs` | 界面模块声明、启动错误类型与 `run_from_args` |
| `src/app/cli.rs` | 启动参数解析、用法文本与取值校验，不打开窗口也不改场景；`--open <场景.json>` 与 `--asset` / `--instance` / `--parent` / `--set` 互斥 |
| `src/app/startup.rs` | 解码启动资产，生成导入、创建、父节点与变换命令；`--open` 生成打开场景命令与加载摘要；经共享 `ScriptIo` 把 `--open`、场景/资产外部依赖、界面脚本 `open`/`relink`/`save`、`path`、`click file-save`（已有文档按各可能文档分支走 `note_ui_click_save` 原地保存，仍含无文档分支时按首次保存路径登记并保留失败分支）及递归 `ExpectFail` 纳入预检；保护脚本、外部资源与证据输出，预检通过后才创建证据目录 |
| `src/app/startup/r4_tests.rs` | R4 界面预检单测：首次保存失败保留无文档分支不放过后续 `open` 同名场景、预期失败保存后继续保存/重开被拒、同目录正常另存后点击保存通过（R5 修正原跨根 other 正例） |
| `src/app/launch.rs` | 打开暗色 gpui-kit 窗口，标题与尺寸来自启动参数 |
| `src/app/editor.rs` | 编辑器状态（左栏页签、机位表单输入与待载入预设、过渡时长、视口物理尺寸）、布局矩形与 JSON 输出、离屏重绘、启动摘要行打印、首次保存路径输入状态、选中与手柄辅助、控件实测矩形与步骤日志 |
| `src/app/editor_fields.rs` | 九个数值输入框的创建与模型到字段同步；`resolve_field_change` 只替换文本变了的分量，未改分量保持模型值；`build_save_path_input` 创建无文档首次保存路径输入（默认 `scene.json`，回车保存） |
| `src/app/actions.rs` | 命令分发、数值提交（没有任何分量真正改动时不产生命令与历史）、复制、`save_scene`（有文档保存当前文档；无文档按首次保存路径输入显式保存并拒绝空路径）、快捷键、视口拾取、轴手柄拖动与环绕镜头；P5 下拾取与手柄按 `render_rect` 内框物理像素换算，机位面板动作委托 `camera_actions.rs`；P6 贴合按钮经 `Command::SnapToSupport` 执行并打印结果，无支撑不记历史；A63-3：`apply_command` 仅当 `ViewSwitchCamera` 且 `last_camera_route().action == CameraRouteAction::Rejected` 时经 `rejected_switch_message`/`command_result_text` 把底栏写为 `{name}：被拒绝：{route.message}`，正常/直切/受阻切镜仍写成功与历史，被拒 `last_error=false` 保持脚本 `ok=true` |
| `src/app/gizmo.rs` | 三轴手柄投影、视口裁剪（`clip_segment`）、视口内命中（`hit_axis_in_viewport`）与拖动增量数学及其单元测试 |
| `src/app/gpu.rs` | GPU 上下文与离屏帧渲染、像素格式转换（`frame_to_render_image`）；按 `RenderOptions.lighting` 传一帧灯光环境参数，HDRI 按会话文档路径与授权根解析并按 `Arc<HdrImage>` 缓存；经 `render_scene_in_viewport` 按当前输出画幅内框渲染并合成 letterbox |
| `src/app/script.rs` | 界面脚本动词解析：drag、drag-real（可带 hold）、mouse-up、key、keyevent、tool、space、field、focus、blur、type、click、scroll（控件实测矩形中心的真实平台滚轮，dy 负值向下）、path、typecam、minimize、restore、resize、quit 自解析（共 19 个 UI 动词），其余复用编辑层脚本（含机位动词与 `camera-matrix`） |
| `src/app/scripting.rs` | 脚本步进执行、ready/go 握手、真实平台事件派发（含 `scroll` 的 `PlatformInput::Scroll`/像素增量）、绘制后落账的步骤日志与 `steps.json`；`path` 设置首次保存路径输入框；经 `FileHost` 与 `run_script_with_host` 执行 `open` / `save` / `relink`；步骤输出含机位/观察模式/输出画幅/过渡/目标/提示与 `camera-matrix`，`minimize` 后经 `cx.spawn_in` 等待恢复事件并用 `advance_script` 继续步进 |
| `src/app/view.rs` | 根视图装配、按键分发与每帧脚本推进；左栏为列容器（场景/机位页签切换层级树与灯光面板、机位面板），视口与检查器几何不变；每帧同步机位表单并推进实时过渡 |
| `src/app/widgets.rs` | 语义色按钮（外层挂控件实测矩形探针）、分隔线、标题、弱化文本与矩形探针 |
| `src/app/panel_toolbar.rs` | 顶部工具条：文档路径/未打开文档、无文档时 `save-path` 首次保存路径输入框、`file-save` 保存按钮、模式、工具、空间与提示 |
| `src/app/panel_tree.rs` | 层级树：缩进、行、显隐与锁定标记；高度按 `flex_1` 与下方灯光面板分配 |
| `src/app/panel_viewport.rs` | 视口图像（含 letterbox 合成帧）、鼠标监听与三轴手柄叠加层（按当前内框与画布尺寸裁剪后再绘制，内缩半个最大线宽） |
| `src/app/panel_inspector.rs` | 检查器：对象信息（选中缺失资产时显示缺失原因）、数值变换输入（稳定 ID 与无障碍标签）、操作按钮（`act-duplicate`/`act-snap`/`act-delete`/`act-undo`/`act-redo`/`act-reframe`）与锁定或运行模式禁用提示；P6「贴合支撑」卡片 `snap-report` 展示最近一次贴合来源、采样命中、位移与杯底有符号距离，未执行时显示引导 |
| `src/app/panel_status.rs` | 底部状态栏：模式、选中、历史、视口像素、当前机位/观察模式/输出画幅与最近结果 |
| `src/app/camera_actions.rs` | 左栏页签切换（`LeftTab`）与机位表单状态：`CameraInputs` 创建/加载/校验/同步 `camera-id/target/fov/near/far-input`；新建/更新/删除/默认/清默认/切机位、过渡时长、观察模式、输出画幅、飞行/转向/环绕与实时过渡推进；所有改动经 `stage::editor` 命令 |
| `src/app/panel_cameras.rs` | 场景/机位页签条与机位面板：预设列表及 `camera-load/use/default:<id>` 按钮、作者编辑表单与 `camera-create/update/delete/default/clear`、观察模式 `cam-mode-{free,orbit,fixed,target}`、飞行/转向/环绕、画幅 `cam-aspect-16x9/9x16`、过渡 `cam-trans-0/05/1`、提示 `camera-warning`、P6 路径结果 `camera-route`（目标/状态/动作/路径检查/区间/时长/见证/判定/提示）与内框摘要；仅编辑模式启用作者编辑控件，运行模式仍可观察。R2 修复布局：路径摘要放入固定 30px 独立滚动盒 `camera-route-box`，机位列表 `camera-list` 固定 80px、`flex_shrink_0` 且可纵滚，外层 `cameras-scroll` 用 `gap_1`，长提示与 7 机位下可由真实滚轮选中列表全部机位且不挤出下部观察控件（取代原 `max_h(80)` 压缩限制） |
| `src/app/panel_lighting.rs` | 灯光与环境面板：逐灯开关、改写与删除，新增方向光/点光/聚光，环境背景与照明开关、曝光与色调映射；只对已解释条目生成可编辑控件，未解释条目只显示原因并原样保留；改动一律经 `Command::AddLight` / `SetLight` / `RemoveLight` / `SetEnvironment` |

界面层只做窗口、输入与面板装配，场景逻辑、命令、权限与历史全部来自 `stage::editor`，场景文件 I/O 来自 `stage::persist`；颜色只用 gpui-kit 语义色 token，间距按 4px 阶梯。界面步进取证由 `tools/p2_ui_run.ps1` 与 `tools/p2_ui_capture.ps1`（P3 A34 用 `tools/p3_ui_run.ps1` 与 `tools/p3_ui_capture.ps1`；P5/P6 机位、画幅、贴合与避障用 `tools/p5_ui_run.ps1` 与 `tools/p5_ui_capture.ps1`，P6 另用 `tools/p6_ui_*.txt`、`tools/p6_verify_evidence.py`；R2 另用 `tools/p6_ui_seed_r2.py`、`tools/p6_verify_evidence_r2.py` 与 `tools/p6_check07_r2.ps1`；A63-3 另用 `tools/p6_ui_a63_status_r4.txt`、`tools/p6_verify_a63_3.py` 与 `tools/p6_check07_a63_3.ps1`，均只留本地）在进程外截屏；截图前做 `WindowFromPoint`/PID 遮挡校验，必要时临时置顶后恢复，仍遮挡则报错不写占位图；最小化步骤要求真实 `step-XX.minimized.txt`（Win32 `IsIconic`）且不产假图，恢复后继续步进。窗口矩形截图含 Windows 非客户阴影边，像素分析只取 `client_offset` 后的客户区与 `render_rect` 内框。

`focus`、`blur`、`type`、`keyevent`、`click`、`scroll`、`drag-real`、`mouse-up` 派发 GPUI 平台事件，走真实命中测试与事件派发链路；`scroll` 以控件实测矩形中心派发 `PlatformInput::Scroll`；`drag-real ... hold` 只按下并移动、不抬起，用来在拖动途中插入 Esc 取消；这些步骤必须在本视图没有被更新的时机执行，因此每一步都经 `Window::defer` 排到当前效果循环末尾。步骤结果在绘制完成后、写 `step-XX.ready` 之前落账，保证 `steps.json` 与同一步的截图描述同一时刻。

P7（现实时间与集成）：`src/app/cli.rs` 新增 `--time <ISO|HH:MM>` 开发固定时刻（仅 `--mode edit`，与 `--mode run` 同用、重复或非法值均报错退出 2，不写入场景）；`src/app/editor.rs` 在启动时采样一次 `host_local_time` 注入会话并保留 `host_clock_error`；`src/app/actions.rs` 的 `sample_host_clock` 仅样本变化时递增重绘版本、失败只记录错误文本不影响镜头/手动灯，`ensure_host_clock_tick` 仅在无界面脚本、自动开启、无固定时刻时以单调 1 秒定时唤醒（与镜头过渡 `Instant` 计时独立），`src/app/view.rs` 每帧调用；`src/app/panel_lighting.rs` 灯光面板追加“自动昼夜”区：`daylight-auto` 独立开关、`daylight-live` 实时源、`daylight-fixed-0630/1200/1830/2300` 快捷固定（以 `effective.or(host).or(fixed)` 样本的本地日期/时区构造）、时源/时间/强度/色温/仰角/颜色/方向显示、关闭时提示手动光照有效、宿主时钟错误红字；编辑控件仅在编辑模式启用，运行模式只读显示。界面脚本模式由显式 `host-time` 驱动，启动样本与运行模式仍生效。P7 本地工具：`p7_ui_a72.txt`、`p7_ui_a73_{save,reopen,run}.txt`、`p7_probe_lighting.txt`、`p7_copy_project.py`。
