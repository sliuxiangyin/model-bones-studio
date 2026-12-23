# 按问题选入口

标注状态、分组待保存、主动重算和下唇侧点编辑见[标注与重算](modules/annotation.md) 的 `annotation_state`、`changed_groups`、`rebuild_binding`。下唇侧点试验 `lip_guides.py` 与下唇等开口实验见[形态键与修形](modules/morph.md) 的 `match_opening`、`five_review`（五点外缘）、`lip_eight.py`（八点动态约束）与 `matched_gpu`。

耳前支点选择见 `src/ui/panels.rs` 的 `pivot_picker`、`Preview::pivot_for`、`Pivot::set_range`（最大张口四档，`tools/jaw_range.py --pack-only`）、`Amplitude::load`、`Pivot::apply`、`pose_weights`、`set_auto_jaw_snapshot`（jawOpen 滑块与下颌控制器对照，离线 `tools/jaw_amplitude.py`）。FaceIt 张口皮肤预览见 [morph](modules/morph.md) 的 `Preview::load`、`Preview::append`、`jaw_preview::route` 和 `src/face/shot.rs` 的 `jaw_series`。下颌权重与嘴角口裂诊断见 [loader](modules/loader.md) 的 `jaw_asset_baseline`、`replay_faceit_jaw`、`heat_assets`（Bone Heat 与标注凸包，眼周对照见 `tools/jaw_rig_trial.py`）和 [face](modules/face.md) 的 `MouthSheet::build_guided`、`lip_guide::constrain`。

打开默认自动绑定查 `prepare_partition` 与 `request_binding`，权重下方入口查 `weight_window.rs`，主视口交互查 `partition_main.rs`，GPU 草稿与深度查 `partition_view.rs`，确认查 `partition_session.rs`，候选安装查 `install_candidate`。

分区轮廓漏涂查 `brush_seed`、`surface_vertex` 和 `brush_trace`，高清尺寸及抗锯齿查 `src/ui/partition_gpu.rs`，静止与移动围栏查 `motion_layer`。

新增或更改键位先查 [快捷键登记表](../../../规范/快捷键登记表-V1.0.md)。圆环移动预览与耗时看 `src/ui/partition_motion.rs`。分区拖动和视口外释放看 `src/ui/partition_drag.rs`，分区缩放事件日志看 `src/ui/partition_trace.rs`。分区涂抹性能看 `src/ui/partition_paint.rs` 和 `brush_trace`。围栏笔刷权限看 `crates/model-core/src/loader/fence.rs`，圆环方向和交互看 `src/ui/partition_ring.rs`，自动方向估计看 `crates/model-core/src/loader/ring_direction.rs`，截面贴合看 `crates/model-core/src/loader/ring_fit.rs`。

两阶段分区先看 `CoarseRegions`，手部取景看 `Session::shoot`，全身候选校验看 `checked_candidates`。

每行给出一个可查的定义。只读命中的地图。路径从原型目录算起。

| 地图 | 常见问题 | 首查符号 |
|---|---|---|
| [应用状态与输入](modules/app.md) | 手腕分区看 loader/regions/wrist.rs，身体区域显隐、独显和高亮看 region_eye、flash_region 与 ui/inspector/regions.rs，打开 GLB 看 open_model_picker，关闭后模式切换看 poll_model_dialog，撤销重做看 history_key，Ctrl + 左键权重涂抹与逐笔回滚看 weight_brush，Ctrl + S 保存看 weight_save 和 loader/painted，拖拽、滚轮先看 controls，原生子窗口漏事件再查 native_viewport | `viewport_mouse_up_at` |
| [GPUI](modules/ui.md) | 工程错误弹窗查 shell，顶栏和面板看 panels，树节点看 inspector，共用颜色看 palette | `top_bar` |
| [视口与着色器](modules/viewport.md) | 轴向正交与透视切换查 camera 和 app 的 set_view，画面异常从 draw 查起，资源绑定看 init，GLB 首帧查 `new_progressive`、后台查 `poll_background`、同步贴图查 `create_texture_resources` | `new_with_size` |
| [面部几何与闭眼](modules/face.md) | 检测未找到脸查 head_framing 和正式分区，闭眼留缝查 lid_contact 和 eyelid，周围皮肤旋转看 blink_rotation，阴影转 morph | `contact_guard` |
| [形态键与修形](modules/morph.md) | 拖拽从 app 地图的 controls 到 sculpt_pointer，检查渲染同步查 sync_sculpt，写盘查 save_batch | `sculpt_pointer` |
| [SHA](modules/skeleton.md) | 骨名与数量看 config，父子和轴向看 specs，生成异常对照 checks | `generate_draft_skeleton` |
| [蒙皮与权重](modules/skinning.md) | 绑定选择查 load_glb_with_binding，原始绑定查 original，模板迁移查 smplx（用 tools/convert_smplx.py 转换官方 NPZ，启动自动查找 assets/smplx/neutral.smplx.json），标注分区与 BodyPix 回投查 loader/regions 和 tools/bodypix，蒙皮检查与分区看 skinning、pose/body_probes，热图、主导骨、拉伸和顶点查询看 ui/inspector/skin 与 viewport，绑定缓存看 loader/binding_cache，P0 蒙皮基线与性能复测看 p0_baseline | `apply_face_weight_rules` |
| [姿态控制](modules/pose.md) | 交互查应用层，控制器定义和命中查领域层，画错查后端 | `controller_by_id` |
| [手部关节](modules/hand.md) | 检测失败看 landmarker，点落在表面看 hand_fit，握拳拉伸看 finger | `center_joints` |
| [人体姿态检测](modules/pose_detect.md) | 检测失败看 detect 与 FFI，取景看 shot，索引对应看 mapping | `detect_pose` |
| [标注与重算](modules/annotation.md) | 标注模式、草稿挂起与 Tab 看 app/modes，保存和取消留在原页看 app/annotations/session，自动绑定对象聚合看 app/parts，菜单看 topbar，单手框选看 hand_editor，自动校正、居中和贴肤看 correction，人工确认和分级复检看 app/correction 与 report，撤销看 app/history，保存失败看 regen/rollback，点位拖动从 app 查起，覆盖层看后端，保存与重算看 regen | `annotation_state` |
| [资源与模型](modules/loader.md) | 工作目录、GLB 关联和内容冲突查 project，资源路径查 runtime，加载查 loader，导出查 export | `export_glb` |
| [启动与检查](modules/cli.md) | 命令行开关查 cli，生成操作查 generate，检查结果查 pipeline 与 report | `main` |
