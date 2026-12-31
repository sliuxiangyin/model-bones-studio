# 标注与重算

身体挂件面板在 `src/ui/annotation_window/body_attachments.rs`，由 `annotation_content` 在工具栏下装配，挂件选择与部件改派分离。

首查 `src/app/annotations.rs` 中的 `annotation_state`。面骨预览由 `toggle_face_preview` 启动，`PreviewResult::publish` 校验模型和部件，`publish_face_preview` 比较面部工作点。切换只读缓存，部件编辑和撤销重做会清除失效结果。

下唇侧点单独存储。`crates/model-core/src/lip_sides.rs` 通过 `annotation::lip_sides` 加载 72 左、73 右，优先读取 `annotations/lip-sides.json`，其次用原标注签名匹配 `workspace/tests/lip-guides/<模型>/optional.json`，缺失时用 6 到 8、7 插值。`service.rs` 和 `src/face/annotation_overlay.rs` 共用加载与连线。`src/regen.rs` 仅侧点变化时跳过绑定重算。回归测试 `lip_sides_save_roundtrip` 仅使用全新 editor-* 副本。

点位拖动从 app 查起，覆盖层看后端，保存与重算看 regen。视口抽屉与原生裁切共用 drawer_rect。

| `src/app/detection_draft.rs` | 分组预览、单侧候选合并；changed_groups 双向对比保存基线，merge_face 区分仅补缺失和主动重识别。首次识别与模型打开共用 model-core 的 saved_face，binding_tabs.rs 的 install_saved_face 同步视口与基线。身体标注变更保存后由 src/regen.rs 调用 request_body_reload |
| `src/app/hand_editor.rs` | 单手取景会话（常驻 worker 复用渲染器）、框选和逐点补录 |
| `src/ui/hand_editor.rs` | 抽屉内局部图、框选及点位预览 |
| `src/ui/annotation_window/validator.rs` | 标注模式右侧独立放大镜抽屉，手动蒙皮质量检测、结果与预览恢复 |
| `src/ui/annotation_window/body_attachments.rs` | 身体操作面板，手动选择挂件与绑定方式 |
| `src/app/startup_groups.rs` | 启动时按工程标注分组判断是否补识别，保护异常数据和手指草稿 |
| `src/app/auto_detect.rs` | 启动补缺和抽屉内三项独立识别调度，`prepare_face_controls` 串联草稿识别、面骨和网格预览 |

| 文件 | 职责 |
|---|---|
| `src/app/annotations.rs` | 标注选择、射线求交和状态同步 |
| `src/app/annotations/binding_tabs.rs` | 身体与面部标注页切换、草稿隔离、保存和取消范围 |
| `src/app/annotations/movement.rs` | G 移动选中点、左右配对、镜像坐标与滚轮共用写入 |
| `src/app/annotations/playback.rs` | `FacePlayer` 使用网格弱引用，`tick_face_clip` 按单调时钟推进，`seek_face_clip` 暂停并定位 |
| `src/app/annotations/control_pick.rs` | `nearest_axis` 最近轴拾取，`captured_axis` 限定同轴跨中点换向，`axis_sample` 透视修正 |
| `src/app/annotations/control_manage.rs` | 生成、更新、部件与集合、滑块编辑、FaceIt 与 Studio 模板分流和工程配置读写 |
| `src/app/annotations/control_editor.rs` | 控制轴投影、拖动取消恢复整份控制快照（无组合时恢复为空）、悬停检测、眼神与倍率编辑、当前组合及已保存轨道镜像、关键帧命令；`drag_face_axis` 优先作用于选中通道 |
| `src/app/annotations/control_store.rs` | 整段后台转换、进度、提交前取消、反解副本、原子替换与临时工程回归 |
| `src/app/annotations/face_preview.rs` | 预览后台任务、定位数据与过期结果检查，`adjust_face_control` 调整选中通道（否则当前姿态）与自动闭嘴 |
| `src/app/annotations/face_panel.rs` | 面部预览状态：`FacePanelTab`、`ExprCategory`、`CtrlGroup`、`open_face_panel` / `close_face_panel`、`select_face_expression`、`reset_face_controls`、`toggle_face_bones`、`select_face_channel`、`set_face_shape_weight`、`preview_channel_names` |
| `src/ui/annotation_window/face_preview.rs` | 共享 `axis_bar`（表情/控制器/形态键拖动共用）与形态键 Tab 底部 `timeline` / `key_editor` |
| `src/ui/annotation_window/face_panel/rig.rs` | 骨架 Tab：生成/重算预览、`显示骨骼`（`show_face_bones` 线框开关）、绑定诊断、部件状态 |
| `src/ui/annotation_window/face_panel/expr.rs` | 表情 Tab：动作集/分类/搜索、组合叠加、组合行点击选中通道、当前表情强度/倍率、自动闭嘴 |
| `src/ui/annotation_window/face_panel/ctrl.rs` | 控制器 Tab：分组、`归零`（复用 `reset_face_controls`）、当前活动控制器、动态滑块、眼神二维 pad、目标/跟踪/距离、自动闭嘴 |
| `src/ui/annotation_window/face_panel/shape.rs` | 形态键 Tab：真实键列表、权重轴、保存/读取网格、时间轴与关键帧控件 |
| `src/ui/annotation_window/face_panel.rs` | 独立「面部预览」抽屉：标题、四等宽 Tab、滚动内容、固定 footer；`effective_controls`、`section` / `note` / `accent_if` / `chip` / `search_box` 等共用件 |
| `crates/viewport-render/src/backend/face_preview.rs` | 变形骨姿态缓存与工作点校验，`active_control_name` / `effective_controls` 在无组合时兜底，`active_handle` 提供绘制和拖动共用的轴端点，`step_preview` 清理跨表情拖动 |
| `src/app/annotations/session.rs` | 保存更新基线、取消还原基线、显式退出与连续编辑回归 |
| `src/app/annotations/shape_batch.rs` | 显式批量生成：暂存临时文件，仅校验通过的完成结果可原子替换工程文件 |
| `src/ui/annotation_window.rs` | 标注模式浮层与三图标 rail（标注 / 面部预览 / 校正，展开共用 300px 槽位）、标注抽屉（自动识别、指骨绑定检查、自动绑定、保存取消）、`drawer_rect` 原生裁切 |
| `src/ui/annotation_window/correction.rs` | 校正分组、保护选项、确认与取消确认、分级定位列表 |
| `src/app/correction/report.rs` | 按点缓存、手掌和面部关联复检、分组结果合并、严重程度排序 |
| `src/regen/rollback.rs` | 事务快照、文件与备份恢复、修形和渲染重载、失败聚合回归 |
| `src/app/correction.rs` | 诊断、分组识别后校正、拖动辅助、草稿与撤销、真实网格测试 |
| `crates/model-core/src/correction.rs` | 尺度归一化、面部贴肤与唇眼保护 |
| `crates/model-core/src/correction/body.rs` | 躯干多截面、肩髋和肢体指链局部居中、四指掌面测厚与拇指独立截面 |
| `crates/model-core/src/correction/mesh.rs` | BVH 三角面近邻与截面求交，`watertight_hit` 支持 ARP 双面最近命中与热扩散正面遮挡 |
| `crates/model-core/src/correction/quality.rs` | 中轴顺序、折弯、重合与左右骨段差异 |
| `crates/model-core/src/correction/tests.rs` | 居中、贴肤、多层歧义与结构回归 |
| `src/ui/annotation_groups.rs` | 按对象计数与展示、来源选择、更换及解除，含 nren 主体单行回归 |
| `src/ui/face_locators.rs` | 面部特殊标注列表，选中闪烁和恢复自动 |
| `src/app/annotations/locators.rs` | 101/111 双眼、102 下颌、106/107 牙齿和可选 112 颈前点的视口标注派生与提交。复用部件草稿，独立于求解输入行 |
| `src/face/annotate.rs` | `head_framing` 以正式头部顶点取景，几何与标注依次重试，`anchors_from_frame` 使用命中帧回投影，`face_session` 在两个有界工作线程内按会话独立推理并后台释放检测器 |
| `src/regen.rs` | 先核验部件草稿对应模型，再备份、写入标注并重算，失败回滚 |
| `src/annotation_tests.rs` | 真实资源标注、GPU 与保存集成测试 |
| `crates/model-core/src/loader/hand_markers.rs` | 双手关节标注、手部缓存缺失时保留已编辑点 |
| `crates/model-core/src/annotation.rs` | 身体和面部统一可编辑标注数据 |
| `crates/viewport-render/src/backend/annotations.rs` | 标注点叠加与渲染端编辑状态，`push_control_widgets` 负责共享手柄的绘制与选中顺序 |
