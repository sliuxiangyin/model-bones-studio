# 编辑层

首查 `src/editor/session/mod.rs` 中的 `apply`（`EditorSession::apply`）。

| 文件 | 职责 |
|---|---|
| `src/editor/mod.rs` | 编辑层模块声明与导出 |
| `src/editor/scene_file.rs` | 场景文件纯数据：`AuthorConfig`、`SceneAssetRecord`、`SceneContents`、`DefaultCamera`（默认机位位置/目标/FOV），编辑层不直接读写文件 |
| `src/editor/command.rs` | 编辑与观察命令枚举、命令分类与名称；P5 新增编辑命令 `AddCamera/SetCamera/RemoveCamera/SetDefaultCamera`（记历史）与观察命令 `ViewSwitchCamera/ViewAdvanceTransition/ViewSetObserveMode/ViewSetOutputAspect/ViewFly/ViewLook/ViewOrbit`（不记历史）；P6 新增编辑命令 `SnapToSupport`（贴合支撑，记历史，无支撑/已接触时不记）与观察命令 `ViewProbeCameraPath`（探测路径不改变相机与提示，不记历史）；命令是唯一改变模型的入口 |
| `src/editor/permission.rs` | 权限：运行模式只允许 View 与只读 Load，Edit 在执行入口被拒绝（含机位作者编辑与保存）；界面禁用按钮由同一入口兜底 |
| `src/editor/history.rs` | 历史：整场前后快照、前后资产表与前后选择；撤销后执行新命令会废弃旧重做分支 |
| `src/editor/hierarchy.rs` | 层级树行：按深度优先展开，供界面与测试共用 |
| `src/editor/transform_tool.rs` | 三轴变换事务：初值、预览、确认与取消；父节点有变换时把世界结果换回局部并拒绝不可表达的变换 |
| `src/editor/session/mod.rs` | 会话状态（含活动机位、观察模式、输出画幅、过渡与目标丢失提示、空间版本 `spatial_revision`、最近贴合 `last_snap`、最近机位路径 `last_camera_route`）、访问器、权限检查与命令分发；`apply` 是唯一改变模型的入口，成功 Edit/Load 且 `model_changed` 时递增 `spatial_revision`（撤销/重做也不回退）；按名字保存完整快照基线；保存当前文档路径与作者配置 |
| `src/editor/session/camera.rs` | 机位会话：作者机位增删改与默认机位写入 `author.cameras/default_camera`；`capture_camera_preset` 捕获当前姿态；`switch_camera` 委托 `avoidance::plan_switch`/`apply_switch_plan`，以当前 `CameraPose::from_camera` 为起点（预设时长优先，`DEFAULT_TRANSITION_SECS=0.5`，0 时长直切）；`probe_camera_path` 只写 `last_camera_route`；`advance_transition` 按 f64 累计秒数推进并支持中断续插；`set_observe_mode` / `set_output_aspect` / `refresh_target_observation` 跟随目标、丢失时保留最后有效姿态并提示；`render_rect` 返回输出内框 |
| `src/editor/session/snap.rs` | A62 贴合会话 `snap_to_support`：检查未锁定，构建带空间版本的索引，排除实例及整个子树，按父世界矩阵与变换后底部求最近有效支撑，报告命中来源/采样/局部位移/世界位移/杯底有符号距离前后值；无支撑或接触容差 `SNAP_CONTACT_TOLERANCE=1e-5` 内视为无操作（不改位置、不记历史、只更新最近贴合报告）；否则只改局部平移并记一条历史，保留显式父子关系不绑定 |
| `src/editor/session/avoidance.rs` | A63 机位路径规划与切换 `plan_switch` / `apply_switch_plan`：终点近裁锥被占用判 `InvalidEndpoint`（拒绝切换，保留最后可用机位/画幅/观察模式/过渡，只写提示与路径报告）；端点有效但路径受阻判 `BlockedCut`（明确切镜、不生成中间帧）；区分真实相交（提示“路径受阻…已切镜”）与保守判定（提示“路径无法确认净空（保守判定）…已安全切镜”，不伪造交点）；路径净空判 `Clear`（0 时长直切或正时长过渡）；`CameraRouteReport.certainty()` 与摘要 `判定=` 暴露判定，探测只更新路径报告 |
| `src/editor/session/structure.rs` | 结构命令：导入、创建、改父节点、分组（全部修改先落在草稿场景上，失败整体回滚）、复制（源自身或祖先锁定时拒绝）、删除、撤销与重做（同时恢复资产表） |
| `src/editor/session/transform.rs` | 变换事务命令：开始记录初值、预览、确认一条历史与取消恢复 |
| `src/editor/session/view.rs` | 观察命令：选择、镜头设置、环绕、取景与裁剪范围刷新；P5 下镜头改动取消当前过渡、目标模式同步跟随；不记历史 |
| `src/editor/session/project.rs` | 场景文件命令：打开（校验成功才替换会话，清空选择与历史；有有效默认机位时恢复其视角、FOV、画幅、观察模式、目标与显式裁剪，无默认机位才按包围盒取景）、保存（运行模式由 `apply` 拒绝；保存前校验机位作者配置闭合与场景一致，只校验内存与权限，写盘由宿主完成）、重新关联资产（保留位置、ID 与父级，记一条历史可撤销）与 `mark_saved` |
| `src/editor/script.rs` | 编辑脚本解析：命令、断言（含 `baseline`、`assert-baseline`、`assert-transform`、`assert-order`、`assert-asset-missing`、`assert-asset-path`、P6 `snap`、`assert-snap-supported/surface/gap`、`assert-camera-route/witness/kind`、`snapshot`）、`open` / `save` / `relink` 及其 `!` 预期拒绝与行首 `!` 前缀，供无头验收与界面步进共用；P5 机位动词与断言委托 `script_camera.rs` 分派 |
| `src/editor/script_camera.rs` | 机位脚本解析：`camera-save/update/switch/path/tick/mode/aspect/fly/look/default/remove/matrix` 与 `assert-camera-count/active/default/target/observe-mode/output-aspect/camera-warning/camera-route/camera-route-witness/camera`；直接映射命令的动词自动支持行首 `!` 预期拒绝，参数错误在解析期带行号拒绝 |
| `src/editor/script_time.rs` | P7 时间/自动昼夜脚本解析：`fixed-time <时间规格|live>`、`host-time <样本>`、`daylight-report`、`assert-fixed-time`、`assert-host-time`、`assert-effective-time`、`assert-daylight-enabled`、`assert-daylight-intensity <期望> <容差>`、`assert-daylight-kelvin`、`assert-daylight-direction <x,y,z> <容差>`；支持 `YYYY-MM-DDTHH:MM[:SS[.mmm]][Z|±HH:MM]` 与省略日期 `HH:MM[:SS[.mmm]][Z|±HH:MM]`，非法输入带行号拒绝；`fixed-time` 走命令入口（运行模式拒绝） |
| `src/editor/script_lighting.rs` | 灯光与环境脚本动词解析：`light-add` / `light-set` / `light-remove` / `env-set`，`key=value` 空白分隔、数组逗号分隔、布尔写 `true`/`false`，未给出的字段取场景层默认值，非法参数在解析期拒绝 |
| `src/editor/session/lighting.rs` | 灯光与环境编辑命令：新增、改写、删除与整段设置环境，只改被选中的条目，其余条目（含未解释条目）原样保留；入口校验、ID 不重复，改动记历史可撤销 |
| `src/editor/session/time.rs` | P7 会话时间状态：`TimeSource { Fixed, Host, Unset }`，`host_time`/`fixed_time` 瞬态字段不写作者配置、历史或空间版本；`set_host_time_sample` 校验样本且相同返回未变化；`set_fixed_time` 仅编辑模式允许（运行模式报错“运行模式不允许设置固定时刻”），不记历史；`effective_time_source/sample` 编辑模式固定优先、运行模式永不固定；进入运行模式或 `open_scene` 清 fixed，宿主样本保留 |
| `src/editor/runner.rs` | 脚本执行器：逐行执行并如实记录结果，不吞掉错误；`ScriptHost` 把 opening/saving/relinking 交给入口装配（`run_script_with_host`），默认 `UnsupportedHost` 直接报错；摘要追加文档、资产、对象顺序与镜头 `fov`，P5 追加 `camera-matrix` 及活动机位/观察模式/输出画幅/过渡/目标/提示状态，P6 追加最近贴合与镜头路径报告（含 `判定=`）及 `assert-snap-*`、`assert-camera-route/witness/kind` 校验；路径探测不改变状态 |
| `tests/p2_permissions.rs` | A21：运行模式拒绝全部写操作，快照、历史与选择不变，镜头与选择可用 |
| `tests/p2_transform_history.rs` | A23：拖动预览基于初值、确认一条历史、取消恢复、撤销重做、父变换换回局部与剪切拒绝 |
| `tests/p2_structure.rs` | A24：双椅独立编辑、复制子树、替换失败保护、删除子树撤销恢复与重做分支废弃 |
| `tests/p2_r2_regressions.rs` | R2 退回整改回归：分组失败整体回滚、资产表随撤销重做同步、锁定下复制被拒 |
| `tests/p2_common/mod.rs` | P2 集成测试共用夹具：合成资产、实例与会话构造 |
| `tests/p5_common/mod.rs` | P5 集成测试共用夹具：独占测试目录、合成三角面与圆形球体 GLB、工程会话夹具（运行目录在 `workspace/tests/stage/P5/unit`） |
| `tests/p2_script.rs` | 脚本解析与逐行执行：拒绝前缀、断言失败与报告内容 |
| `tests/p5_camera_control.rs` | A51/A53 会话与命令：机位增删改/默认/历史/作者 JSON；FOV/裁剪/旋转/目标校验无副作用；free/orbit/fixed/target 与目标丢失恢复；运行模式拒绝机位编辑且观察不写作者；16:9/9:16 内框与黑边拾取 |
| `tests/p5_transition.rs` | A52 过渡：0/25/50/75/100% 端点与线性 FOV；跨 ±180° 最短弧；零时长与中断从当前姿态继续；不同帧率等时刻一致；输入校验与无过渡 no-op；slerp 反向/近同向稳定 |
| `tests/p5_script.rs` | 机位脚本：CRUD/切换/tick/断言执行与畸形行带行号拒绝 |
| `tests/p6_common/mod.rs` | P6 集成测试共用夹具：独占测试目录与合成盒/薄墙资产 |
| `tests/p6_snap.rs` | A62 会话与夹具（8 项）：真实餐桌布贴合、有符号距离与历史、旋转缩放底部、桌边悬挑、桌下落地、隐藏支撑/目标、无支撑/锁定/移动子树排除、保存重开不再移动、平底面跨窄台且四顶点全在台外的质心/交叠采样反例（居中与偏移） |
| `tests/p6_camera_avoidance.rs` | A63 会话与脚本（9 项）：直通探测无副作用与平滑过渡、薄墙连续路径拦截明确切镜、拐角两端净空仍拦截、无效终点保留最后可用机位并提示、脚本动词解析与错误断言；R2 覆盖 near/FOV 同时变化中段、横竖画幅切换、保守判定安全切镜且无假交点、中断后从当前插值姿态改切 |
| `tests/p7_daylight.rs` | P7 A72（5 项）：合成光仅启用且有样本时追加末尾且不覆盖手动灯；旧场景/关闭/无样本保持旧求值；午夜连续、四时刻曲线单调与 `daylight-report`/断言；关闭自动后时间变化不改手动灯；时间脚本畸形行带行号拒绝；场景 CLI `--time` 与 daylight env 解析 |
| `tests/p7_time_camera.rs` | P7 A71（2 项）：注入午夜/时区变化/回拨/重复/休眠样本后静态镜头与矩阵不变且有限；过渡只随显式单调 delta 推进、注入不改变当前姿态/进度、进度与 FOV 单调、运行模式清固定并拒绝设置固定 |
| `tests/p7_persist.rs` | P7 A73（1 项，父子双进程）：保存后更换测试时钟在独立子进程重开保留作者灯光/环境/机位与 default_camera，环境仅 `enabled/preset`、无时间字段，旧固定时刻不恢复，运行模式取新宿主时间，文件字节在打开前后不变 |

编辑层只依赖场景层、资产 CPU 数据与空间查询，不直接操作 GPU，也不写盘；文件读写与界面属于宿主（`src/persist.rs` 的 `FileHost` 与 `src/session_run.rs`、`src/app/scripting.rs` 接入）。校验失败时不触碰场景、选择与历史；撤销与重做同时恢复场景与资产表，两者始终同步；打开场景命令仅在运行模式允许，保存与重新关联仍由 `apply` 做权限检查。运行模式的机位切换、观察模式、输出画幅、飞行/环绕等 View 命令只改会话运行态，不写作者配置或默认机位；机位作者编辑与保存仍受 Edit 权限限制。P6 的贴合支撑只修改目标实例局部平移并遵守锁定/隐藏、排除自身子树，不建立父子绑定；机位避障只读取当前场景快照与空间索引，不修改场景，探测与切换的区别仅由命令类型决定；路径受阻区分真实相交与保守判定，两者都安全切镜，保守判定无真实交点。P7 的 `ViewSetFixedTime` 属 View 命令（不记历史、不递增空间版本），时间样本与自动昼夜结果都不进入场景/作者/历史；`runner.rs` 执行 `host-time` 注入与 `daylight-report`/断言，状态摘要追加 `计时=`/`时间=`/`自动=`，`daylight-report` 在启用时输出 `自动=开 预设=… 时间=… 强度=… 色温=… 颜色=… 方向=… 仰角=…`、手动模式输出 `自动=关|未配置 时源=… 时间=…（手动光照）`；`script_lighting.rs` 的 `env-set` 支持 `daylight=true|false|none`。
