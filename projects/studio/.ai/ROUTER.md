# 按问题选入口

独立绑定动作回放见 [ARP](modules/arp.md) 的 `arp_independent.rs`。多对象体素代理见 [ARP](modules/arp.md) 的 `joint_proxy`。原始刚性头骨随动查 `crates/model-core/src/loader/original.rs` 的 `rigid_head_sources` 和 `crates/model-core/src/arp/runtime.rs`。离线回读用本地 `arp_offline_check.py --studio`，下颌输入见 `detect_rig_detailed` 与 `export_pose_input`。
脊柱连续切换、LEGACY 手指组合、多对象顺序与高模骨热一致性见 [ARP](modules/arp.md) 的 `set_spine`、`BindScene` 和 `arp_heat_solver.cpp`。

三轴位移与自动拉伸组合见 [ARP](modules/arp.md) 的 `ARP_IK_GRID`。完整人形动作采样与 IK/FK 阶段顺序验证见 [ARP](modules/arp.md) 的 `arp_full_body_replay`。

上臂 Roll 和关节静止轴误差见 [ARP](modules/arp.md) 的 `aligned_x_roll`，射线命中见 [标注](modules/annotation.md) 的 `watertight_hit`。

Skin Validator 蒙皮质量检测从[标注](modules/annotation.md)右侧独立放大镜 `validator::drawer` 到[视口](modules/viewport.md)的 `crates/viewport-render/src/backend/validator.rs`，仅手动触发。

身体挂件选择与绑定见 [标注](modules/annotation.md) 的 `body_attachments::panel` 和 [ARP](modules/arp.md) 的 `attachments::resolve`、`body_source::bind_selected` 和 `attachments::stage`。

ARP 身体移植数据表与 human 模板见 [arp](modules/arp.md) 的 `get`、`HumanTemplate::get`，MediaPipe→ARP 标记见 `pose_to_markers`，网格自动检测见 `auto_detect`，参考骨拟合见 `match_ref`，阶段 2 变形骨（曲线、编辑骨、`_set_skeleton`/`set_spine`、`set_neck`、四肢 `set_*_twist`、头颈对齐、手臂/腿部对齐与手指开关）见 `arp::curve`、`edit_rig`、`smart_skeleton`、`neck`、`twist`、`head_align`、`arm_align`、`leg_align`、`spine_align`、`fingers`、可选的 Breast 见 `breast::set_breast`，Smart 全链路编排（`_auto_detect` → `_match_ref` → `set_fingers` → `_set_skeleton` → 各 `_align_*` → 可选 Breast）入口是 `pipeline::run_pipeline`/`pipeline::build_rig`，变形骨输出契约（仅变形骨+解剖链父级）入口是 `deform_rig::DeformRig::from_edit`，阶段 3.2 HEAT_MAP 骨热核心（`bind_prepare` 变形骨/Improve Hips/Heels、`bbone_segments` 多段热源与 Split Parts）见 `bind_heat`（`prepare_heat_bind`/`heat_weights`/`bind_mesh_heat`/`improve_bound_weights`），Split Parts 的 Blender 边序/分离 join 顶点顺序见 `split_order::{blender_mesh_edges, loose_parts}`，B-Bone rest 样条段端点见 `bbone_spline::rest_segment_points`，阶段 3.1 对象级绑定（模型与重导出见 `bind_objects`，`add_armature_modifiers`/`bind_finalize`/`bind_parent` 见 `bind_actions`，`bind_set_collec`/`apply_scale_fix`/`restore_scale_fix`/`unbind_from_rig` 见 `bind_cleanup`，`bind_prepare` 与 HEAT_MAP 完整对象流程 `bind_to_rig` 见 `bind_flow`；对象/modifier/父级、代理骨交换、集合/缩放/解绑，夹具 `bind_objects_fixture`/`bind_flow_fixture`）阶段 3.3 PSEUDO_VOXELS SHARP 主路径入口见 `bind_voxels::bind_voxels`（共享算子：`remesh::remesh_sharp`、`poly_mesh::PolyMesh`、`poly_interp`、`tri_nearest::TriNearest`、`weight_transfer::transfer_vgroup_weights`（NEAREST/POLYINTERP_NEAREST，复用 `loader::selection_transfer::TransferGeometry`）、`mesh_ops::{vertex_group_clean, fix_missing_weights}`；VOXEL/Decimate 未移植）；阶段 3.4 权重后处理（扭旋映射/复制/平滑、顶点组转移与 `TwistInputs::from_rig` 段数适配，已接入 `body_export`/`bind_flow`）见 `weight_mesh`、`twist_weights`、`weight_improve`（`bind_improve_weights` 身体段）；阶段 3.5 导出契约（LoadedCharacter 地标/双手→pose_to_markers→auto_detect→build_rig→HEAT_MAP top4 蒙皮→`ARP Skeleton` GLB 导出，非身体部件旧 SHA 关节闭包，导出 mesh node 带 `extras.sourceNode` 供重读合并）入口是 `body_source::export_body`/`body_export::bind_body_export`，回读与夹具见 `crates/model-core/src/export/glb.rs`、`crates/model-core/src/export/skin.rs`、`crates/model-core/src/export/verify.rs`、`arp::export_fixture`/`arp::export_glb_fixture`；阶段 3.6 头部联合与界面/标注切 ARP（旧 SHA `head` 子树挂 ARP `head.x`、legacy 闭包在旧 head 停止且只收非零权骨、零权槽回落 legacy 首关节、回读跳过零权槽）见 `crates/model-core/src/export/skin.rs`/`glb.rs`/`verify.rs` 与 `export::head_joint_tests`，自动识别/界面/重算走 `arp::body_source::{BodyPreparation, BoundBody, bind_body, prepare_body_parts, prepare_body, prepare_from_pose, missing_required}`（`src/pose_detect/auto.rs` 校验失败明确报错不写回，viewport `service.rs::arp_body_panel` 写 `arp-body-rig-report.txt`/`arp-body-skin-report.txt`），运行时视口/控制器/权重刷/CLI `--check`/`--check-binding` 走 `arp::runtime::{attach_runtime_rig, run_runtime_check, run_runtime_check_loaded}`（ARP 变形骨拓扑序 + 旧骨闭包挂 `head.x`、legacy `deform=false`、GPU 关节容量 `RUNTIME_JOINT_CAPACITY=128`、控制器表/五指链切 ARP 骨名、报告 `arp-body-runtime-report.txt`，详见 [arp](modules/arp.md) 3.6 节与 `STATUS.md` 2026-12-29 运行时迁移节），`arp_bind_chin` 在 Rust 无实现仅注释/文档；1.7 应用检测接线（MediaPipe Pose 33 点/手部 21 点/下巴锚点回投影 → ARP 标记 → `auto_detect` → `build_rig` → 变形骨）入口是 `pose_detect::arp_rig::detect_rig`/`build_from_input`，命令行 `--arp-rig` 见 `pose_detect::arp_rig_cli::run`（`--dump <json>` 导出原版对照数据，`tools/arp_real_sample_compare.py` 在后台 Blender 跑原版并逐标记/逐骨对照）；清单与阶段看 [ARP 身体移植清单 V1.0](../../../蓝图/ARP身体移植清单-V1.0.md) 与 [ARP 身体移植 TODO](../../../蓝图/ARP身体移植TODO.md)。

阶段 3.7 离线端到端验收与 GLB 导出入口是 `pose_detect::arp_e2e::run`（`--input <glb> --arp-e2e --out <glb> [--report <json>] [--dump <json>]`，单离屏 `GpuRenderer` 串起 MediaPipe 身体/面部/手部检测、ARP 标记/自动检测/变形骨/蒙皮预览/GLB 导出与回读检查，报告字段见 `pose_detect::arp_e2e_report`；`main.rs` 返回前显式调用 `hand::landmarker::clear_detector()` 清理手部 MediaPipe TLS 检测器避免退出挂起）；后台原版同输入对照见 `tools/arp_e2e_compare.py`，权重差异归因见 `tools/arp_e2e_weight_diff.py`。本地报告放在工作目录内 tests 下的 arp 子目录，assets 仅存放静态输入。3.7 当前部分通过：离线链路与标记/脚朝向/变形骨/GLB rest 通过；`bind_mesh_heat(split=true)` 已按 split 顺序 + `data_transfer NEAREST` 合并（7295 组同位置组内全一致），`correction::mesh::front_occluded` 复刻 Blender `BLI_bvhtree_ray_cast` 叶子 AABB 剔除（`fast_ray_nearest_hit` 退化轴对齐边界）使 1625 髋部 122 个超差清零；逐权重仍 4143/45863 超 1e-5（最大差 1.0，关节集合不一致 2975）：重复位置 3994 来自原版 `data_transfer` 用评估后 Armature 浮点漂移打破等距平局（已解释、不追）；唯一位置 149 为已知数值边界、不再追（最大 0.072588，1774 左手食指 142 + 2074 右手食指 6 + 9 块 1，根因上游骨架骨端点 1 ulp 差异；不放宽容差、不改判定口径，3.7 保持未勾选），详见 [arp](modules/arp.md) 的 3.7 节。

标注按住 G 移动鼠标与对称联动见 `src/app/annotations/movement.rs`，右下角编号见 `src/ui/annotation_label.rs`。

[标注](modules/annotation.md) 从 `annotation_state` 进入，面部特殊标注见 `src/app/annotations/locators.rs` 和 `src/ui/face_locators.rs`。

眼球穿模、合并双眼和 eyeLook 查 [资源与模型](modules/loader.md) 及 [面部几何](modules/face.md)。

合并牙弓和舌体自动分组见 [loader](modules/loader.md) 的 `dental.rs`，发片透明度和顶点着色见 [viewport](modules/viewport.md) 的 `material_sample`。

FaceIt 皮肤选区、睫毛传递及平滑回放见 [loader](modules/loader.md) 的 `audit_weights` 和 `replay_lash_expansion`。

可选张嘴增强从 [face](modules/face.md) 的 `enhance_jaw` 和 [loader](modules/loader.md) 的 `apply_jaw_line` 进入。

FaceIt 四套表情和眼部全网格对照见 [face](modules/face.md) 的 `classic_full_mesh_tracks`，GLB 采样和自动蒙皮见 [loader](modules/loader.md)。

形态键包多选、生成、恢复与分套切换见 `src/app/annotations/shape_batch.rs` 和 `src/ui/annotation_window/face_panel/shape.rs`。

四套预设多选、追加命名与单套网格分批查 `ExpressionBatch::plan`、`PreviewGeometry::bake_sets` 和[面部地图](modules/face.md)。

面部标注保存前校验查 `regen::save_and_rebuild` 和 `validate_face_draft`。工程形态键恢复与临时重算查 `face_preview::shape_path`、`restore_or_bake` 和[面部地图](modules/face.md)。

控制器页准备预览和实窗 `face-preview-ctrl-live` 共用 `prepare_face_controls` → `poll_auto_detect`（无有效面部点时）→ `request_face_preview` → `poll_annotation_job`。聚焦与抽屉避让查 `frame_face_controls` 和 `face_view_width`。

模板互操作查 `RigConfig::import_template` 和 `export_template`。整段转换查 `start_track` → `convert_with` → `ControlClip::bake_targets` / `inverse_targets`，`TrackJob` 处理取消与提交互斥，开发期权重轨道只读写当前 v3，旧版提示从已保存关键帧重新烘焙。逐帧目标开关查 `Controls::target_mask`、`ControlClip::insert` 和 `expression_gpu_restore`。部件覆盖曲线查 `bake_object_curves`，共享控制器冲突查 `validate_objects`。

控制器配置由 `edit_rig` → `apply_rig` → `RigConfig::validate` → `store::replace` 保存，预览重建时 `load_config`。滑块骨见 `slider_bones`，目标屏蔽见 `mask_controls`，主从眼神位移见 `bind_gaze` → `eye_direction`，视口拖动见 `gaze_step`。

表情时间轴由 `timeline` → `toggle_face_clip` → `tick_face_clip` / `seek_face_clip` → `ControlClip::sample`，移帧和复制见 `relocate`。双眼主控见 `set_gaze_pad`，三维目标见 `set_look_at` → `ControlRig::eye_rotation` → `track_y`。`ClipAction::Mirror` 调用 `Controls::mirrored`，整段镜像见 `edit_saved_clip` → `ControlClip::mirrored`。

形态键网格读写由 `shape_asset` → `transfer_shapes` → `encode_shapes` / `decode_shapes` → `publish_preview_mesh`。

四套预设由 `ExpressionSet` → `preview_set` / `bake_set`。动态滑块由 `generate_sliders` 创建，`ControlRig::set_fraction` 将拖动位置映射到控制量。控制器由 `ControlLayout::fit` → `active_handle` → `control_pointer`（组合轴枚举见 `control_axes`，按骨合并线框见 `attach_widgets`，最近轴拾取见 `nearest_axis`，跨中点换向见 `opposite_axis` → `captured_axis`），无组合时 `effective_controls` 兜底，选中/悬停通道为 `control_selected` / `control_hover`，面板拖动见 `drag_face_axis`。轨道由 `edit_control_key` → `ControlClip::sample` / `read`，批量转换见 `control_store.rs` → `bake_track` / `inverse_track`。

组合表情从 `mixer` → `adjust_face_control` → `ControlRig::weight` → `sync_expression_mesh`，见 face、annotation、viewport 地图。

面部骨架只读预览从 `annotation_content` → `toggle_face_preview` → `preview_deform_bones` → `publish_face_preview`，表情切换见 `step_preview`。入口文件见下方标注与重算地图。网格预览由 `PreviewGeometry::bake` → `publish_preview_mesh` → `sync_expression_mesh` → `interactive_morph_group`，参见 loader 与 viewport 地图。

面部预览独立抽屉（UI-01/02）从 `open_annotations` / `open_face_panel` → `face_panel::panel` 按 `FacePanelTab` 分派 `rig` / `expr` / `ctrl` / `shape`；选择表情见 `select_face_expression`，恢复中性 / 控制器归零见 `reset_face_controls`，骨架线框显隐见 `toggle_face_bones`（`show_face_bones`），组合行选中通道见 `select_face_channel`，形态键权重轴与 ± 按钮见 `set_face_shape_weight` / `DragKind::Shape`，控制器滑块与眼神轴见 `DragKind::{Slider, Gaze, Tracking, Target, Depth, AutoClose}` / `drag_face_axis`。标注抽屉只剩自动识别、`correction::finger_binding` 与 `annotation_groups::part_groups`。开发预览：`STUDIO_UI_PREVIEW=annotation|annotation-rail|face-preview-{rig,expr,ctrl,shape}[-live]`，统一在 `maybe_start_auto_detect` 等模型与标注状态就绪后展开（`-live` 先出骨架预览，落地后由 `preview_mesh_pending` 续烘网格；`tools/capture-face-check.ps1` 截图）。

标注保存后的嘴型刷新见 `regen::save_and_rebuild` → `generate::jaw_update` → `jaw_package::Source::generate` → `StudioSculpt::install_jaw` → `sync_sculpt`。

闭眼接触查 `contact_guard`，独立导出查 `export_glb`。经典 FaceIt 编辑态摆骨与应用中性姿态见 [face](modules/face.md) 的 `place_classic_edit`、`place_classic_rest`、`ClassicConstraints::fit`、`classic_bind_segments`、`ClassicConstraints::fit_applied`。头壳与独立部件共用 `ClassicBinding::fit`，多图元共用表情表见 `ClassicBinding::bake_parts`，主网格热扩散与睫毛转移见 [loader](modules/loader.md) 的 `prepare_head`、`bind_lashes`。根骨选区与平滑对照见 `classic_root_stages`，父空间端点见 `parent_segment`，姿态位置与方向见 `apply_parent`、`track_y` 和 `stretch`，头壳与舌头自动权重见 `auto_weights`，原始热扩散对照见 `classic_raw_heat`，静止修改器见 `reference_rest_channels`，连续动作见 `classic_local_frames` 和 `classic_timeline_tracks`。

经典 FaceIt 牙舌绑定（`bind_oral`、`BindModifier`）、动作文件、眨眼、骨架求值与全调色板烘焙见 [face](modules/face.md) 的 `classic_local_peaks`、`PoseGraph` 和 `pose_table`。

Rust 张嘴移植见 [face](modules/face.md) 的 `jaw_bind --native`、`jaw_range::independent`、`Pivot::set_native`、`jaw_native::Inputs::generate`、`place_reference_points`、`jaw_calibration`、`jaw_geometry`、`jaw_calibrate`、`lip_eight` 与 [loader](modules/loader.md) 的 `jaw_heat::bind`。原版矩阵下的权重比较与独立运动求解分开验收。

标注状态、分组待保存、主动重算和下唇侧点编辑见[标注与重算](modules/annotation.md) 的 `annotation_state`、`changed_groups`、`rebuild_binding`。下唇侧点试验 `lip_guides.py` 与下唇等开口实验见[形态键与修形](modules/morph.md) 的 `sculpt_pointer`、`match_opening`、`five_review`（五点外缘）、`lip_eight.py`（八点动态约束）与 `matched_gpu`。

耳前支点选择见 `src/ui/panels.rs` 的 `pivot_picker`、`Preview::pivot_for`、`Pivot::set_range`（最大张口四档，`tools/jaw_range.py --pack-only`）、`Amplitude::load`、`Pivot::apply`、`pose_weights`、`set_auto_jaw_snapshot`（jawOpen 滑块与下颌控制器对照，离线 `tools/jaw_amplitude.py`）。FaceIt 张口皮肤预览见 [morph](modules/morph.md) 的 `Preview::load`、`Preview::append`、`jaw_preview::route` 和 `src/face/shot.rs` 的 `jaw_series`。下颌权重与嘴角口裂诊断见 [loader](modules/loader.md) 的 `jaw_asset_baseline`、`replay_faceit_jaw`、`heat_assets`（Bone Heat 与标注凸包，眼周对照见 `tools/jaw_rig_trial.py`）和 [face](modules/face.md) 的 `MouthSheet::build_guided`、`lip_guide::constrain`。

底部 Console 与高度同步见 [UI](modules/ui.md) 的 `bottom.rs`、`sync_image_rect`，自动补识别见 [标注](modules/annotation.md) 的 `startup_groups`，体素缓存见 [ARP](modules/arp.md) 的 `binding_store`，局部手部串权重实验查 `body_export::refine_hand_weights`。

打开默认自动绑定查 `prepare_partition` 与 `request_binding`，权重下方入口查 `weight_window.rs`，主视口交互查 `partition_main.rs`，GPU 草稿与深度查 `partition_view.rs`，确认查 `partition_session.rs`，候选安装查 `install_candidate`。

打开时的身体分区回退与独立重算查[应用状态](modules/app.md)的 `poll_model_open`、`recalculate_binding`，旧手绘骨序恢复查[加载](modules/loader.md)的 `painted::remap`。
分区轮廓漏涂查 `brush_seed`、`surface_vertex` 和 `brush_trace`，高清尺寸及抗锯齿查 `src/ui/partition_gpu.rs`，静止与移动围栏查 `motion_layer`。

新增或更改键位先查 [快捷键登记表](../../../规范/快捷键登记表-V1.0.md)。圆环移动预览与耗时看 `src/ui/partition_motion.rs`。分区拖动和视口外释放看 `src/ui/partition_drag.rs`，分区缩放事件日志看 `src/ui/partition_trace.rs`。分区涂抹性能看 `src/ui/partition_paint.rs` 和 `brush_trace`。围栏笔刷权限看 `crates/model-core/src/loader/fence.rs`，圆环方向和交互看 `src/ui/partition_ring.rs`，自动方向估计看 `crates/model-core/src/loader/ring_direction.rs`，截面贴合看 `crates/model-core/src/loader/ring_fit.rs`。

两阶段分区先看 `CoarseRegions`，手部取景看 `Session::shoot`，全身候选校验看 `checked_candidates`。

每行给出一个可查的定义。只读命中的地图。路径从原型目录算起。

| 地图 | 常见问题 | 首查符号 |
|---|---|---|
| [应用状态与输入](modules/app.md) | 手腕分区看 loader/regions/wrist.rs，身体区域显隐、独显和高亮看 region_eye、flash_region 与 ui/inspector/regions.rs，打开 GLB 看 open_model_picker，关闭后模式切换看 poll_model_dialog，撤销重做看 history_key，Ctrl + 左键权重涂抹与逐笔回滚看 weight_brush，Ctrl + S 保存看 weight_save 和 loader/painted，拖拽、滚轮先看 controls，原生子窗口漏事件再查 native_viewport | `viewport_mouse_up_at` |
| [GPUI](modules/ui.md) | 工程错误弹窗查 shell，顶栏和面板看 panels，树节点看 inspector，共用颜色看 palette | `top_bar` |
| [视口与着色器](modules/viewport.md) | 轴向正交与透视切换查 camera 和 app 的 set_view，画面异常从 draw 查起，资源绑定看 init，GLB 首帧查 `new_progressive`、后台查 `poll_background`、同步贴图查 `create_texture_resources`、工程贴图缓存查 `texture_cache` 和 `cached_layers`，GPU 底色复用查 `shared_color::acquire` ，FXAA 后中文文字/半透明浮层查 `set_overlay_text`、backend/text.rs 与 text_panel.wgsl，右上角坐标轴浮层查 `set_view_gizmo`、backend/gizmo_overlay.rs 与 gizmo_overlay.wgsl | `new_with_size` |
| [面部几何与闭眼](modules/face.md) | 检测未找到脸查 head_framing 和正式分区，闭眼留缝查 lid_contact 和 eyelid，周围皮肤旋转看 blink_rotation，阴影转 morph | `contact_guard` |
| [形态键与修形](modules/morph.md) | 拖拽从 app 地图的 controls 到 sculpt_pointer，检查渲染同步查 sync_sculpt，写盘查 save_batch | `sculpt_pointer` |
| [SHA](modules/skeleton.md) | 骨名与数量看 config，父子和轴向看 specs，生成异常对照 checks | `generate_draft_skeleton` |
| [蒙皮与权重](modules/skinning.md) | 绑定选择查 load_glb_with_binding，原始绑定查 original，模板迁移查 smplx（用 tools/convert_smplx.py 转换官方 NPZ，启动自动查找 assets/smplx/neutral.smplx.json），标注分区与 BodyPix 回投查 loader/regions 和 tools/bodypix，蒙皮检查与分区看 skinning、pose/body_probes，热图、主导骨、拉伸和顶点查询看 ui/inspector/skin 与 viewport，绑定缓存看 loader/binding_cache，P0 蒙皮基线与性能复测看 p0_baseline | `apply_face_weight_rules` |
| [姿态控制](modules/pose.md) | 交互和 FK 长度、脚趾滑条查应用层与面板，控制器定义、ARP 指节多轴求值、四肢极向平面、扭转切换和命中查领域层，画错查后端 | `controller_by_id` |
| [手部关节](modules/hand.md) | 检测失败看 landmarker，点落在表面看 hand_fit，握拳拉伸看 finger | `center_joints` |
| [人体姿态检测](modules/pose_detect.md) | 检测失败看 detect 与 FFI，取景看 shot，索引对应看 mapping | `detect_pose` |
| [标注与重算](modules/annotation.md) | 标注模式、草稿挂起与 Tab 看 app/modes，保存和取消留在原页看 app/annotations/session，自动绑定对象聚合看 app/parts，菜单看 topbar，单手框选看 hand_editor，自动校正、居中和贴肤看 correction，人工确认和分级复检看 app/correction 与 report，撤销看 app/history，保存失败看 regen/rollback，点位拖动从 app 查起，覆盖层看后端，保存与重算看 regen | `annotation_state` |
| [资源与模型](modules/loader.md) | 工作目录、GLB 关联和内容冲突查 project，资源路径查 runtime，加载查 loader，导出查 export | `export_glb` |
| [启动与检查](modules/cli.md) | 命令行优先级查 cli.rs，具体开关查 src/cli/ 下各组 dispatch，生成操作查 generate，`--check`/`--check-binding` 结果查 `arp::runtime::run_runtime_check` 与 report（旧 `pipeline.rs` 检查已不由 CLI 调用） | `main` |
