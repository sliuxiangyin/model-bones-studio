# ARP 身体移植 TODO

未完成方案 · 状态只看 [STATUS.md](../STATUS.md) · 总计划 [TODO-实施计划.md](../TODO-实施计划.md) · 边界与源码清单 [ARP 身体移植清单 V1.0](ARP身体移植清单-V1.0.md)

**口径**：唯一行为基准是 ARP 3.78.46 原版源码（`D:/blender/plugins/addons/auto_rig_pro_master`）与后台 Blender 5.2.3 LTS 实际求值；1:1 移植，禁止自研替代、经验公式与角色特判；正式运行不依赖 Blender/Python/ARP。勾选框表示该条目整体对照验收通过，逐项证据与偏差记在 [STATUS.md](../STATUS.md)。

## 开发期对照约定

- 夹具脚本只放 `prototype/gpui_viewport_check/tools/arp_*.py`（本地不入库），夹具数据放 `assets/arp/*.json`；Rust 侧 `arp::*_fixture` 嵌入 JSON 与后台原版逐项对照。
- 每个函数段先在后台 Blender 用同输入跑原版生成快照，再写 Rust 1:1 移植与 `#[cfg(test)]` 对照；数值容差默认 `5e-4`，顶点/权重等按原版精度量级在条目内另定。
- 无法移植的 UI/控件/无限循环保护只做行为等价替代，并在源码注释与条目下注明偏差，不改数值结果。
- 新 Rust 模块同步 `prototype/gpui_viewport_check/.ai/modules/arp.md` 与 `prototype/gpui_viewport_check/.ai/ROUTER.md`；单文件 ≤400 行、函数 ≤60 行；改后跑 `cargo test --locked -p model-core --lib` 与 `ai-index update/check`。
- 剔除范围（首期不做）：全部面部/头部辅助骨与 `set_facial`、控制器层与 Picker、Kilt/Spline IK/Bendy Bones/手指 IK/旋转从缩放/三骨腿/Half Bones、Remap、GE 导出、VHDS/AAS。

## 阶段 1 · 数据、参考骨与自动标记（收尾）

- [x] **1.1 原版数据与模板快照** `tools/arp_reference.py` 提取 `assets/arp/human_template.json`（339 骨/67 变形骨/65 参考骨/23 集合 + `initial_dimensions`）与 `assets/arp/body_datas.json`（身体表 109 项，剔除 77 项面部表，源 sha256 固定）。
- [x] **1.2 骨骼数学** `arp::math`：Blender `vec_roll_to_mat3_normalized` / `ebone_roll_to_vector` / `signed_angle` 等 roll 与朝向数学。
- [x] **1.3 参考骨编辑语义** `arp::ref_rig`：EditBone 赋值（相连骨联动）、`align_bone_x_axis` / `align_bone_z_axis` / `calculate_roll`、模板链构建。
- [x] **1.4 `_match_ref` BODY 分支** `arp::match_ref` + `arp::match_ref_hand`（躯干/四肢/LEGACY 手指、`initial_scale`），夹具 `assets/arp/match_ref_fixture.json` 逐 339 骨对照（head/tail/roll/X/Z）。
- [x] **1.5 MediaPipe → ARP 标记** `arp::pose_markers::pose_to_markers`：Pose 33 点 + 双手 21 点 + FaceIt 下巴锚点 → 手动标记（`*_loc[_sym]`）与 LEGACY 手指 `*_auto`；缺失点省略不猜。
- [x] **1.6 `_auto_detect` BODY 分支** `arp::auto_detect`（`arms/feet/legs/spine`）：`smart_depth` 两路径、`foot_dir`/bank 脚朝向旋转、颈/脊柱/胸/头；手指 `*_auto` 透传，原版 LEGACY 手指网格探测不移植；夹具 `assets/arp/auto_detect_fixture.json` 对照 depth=true/false 各 34 标记。
- [ ] **1.7 接入应用检测管线**（二进制 crate `pose_detect`）：Pose 33 点与双手 21 点回投影到 SHA 空间 → `PoseInput` → `pose_to_markers` → `auto_detect` → `match_ref`；`smart_depth` 等开关可配置；`AutoDetectError` 映射为可读提示；A/T 姿势不改角色姿势直接拟合。
- [ ] **1.8 真实角色标定**（nren-12_preview、role-1 等）：对照 Blender 用同一 MediaPipe 关键点与网格跑 `_auto_detect`/`_match_ref` 的结果；标定 `neck_loc` 肩耳 0.55 与 `chin_loc` FaceIt 锚点的换算；记录遮挡/射线未命中/服装附件等边界；按需扩展 MediaPipe 标注设置（保留自动检测优先）。

## 阶段 2 · 变形骨生成（`_set_skeleton` 与 `auto_rig.py` 身体段）

每条先在后台 Blender 用模板骨架（`match_ref_fixture` 同输入）调原版函数，导出 armature 快照（骨名、parent、`use_connect`、`use_deform`、head/tail/roll/矩阵、bendy/twist 段数），Rust 逐骨对照。只生成变形骨与参考骨，控制器/自定义形状/主控约束不生成。

- [x] **2.1 骨架初始化与收尾** `auto_rig.py`：`_initialize_armature`(15014)、`_finalize_armature`(14872)、`edit_rig`(20698)、`init_arp_scale`(19205)、`refresh_rig_add`(6854) 的 BODY 变形骨路径（剔除面部、控制器与自定义形状段）。核对结论：这些函数只改层/集合可见性与顺序、镜像状态、Picker 状态、自定义形状对象增删与顶点、子物体挂骨、驱动清理、对象模式/选择/缩放、rig_add 对象与 `rig['arp_previous_secondaries']` 属性，不改任何变形骨的几何、父子或 `use_deform`；剔除控制器与自定义形状后无待移植内容。
- [x] **2.2 曲线工具** `lib/maths_geo.py`：`generate_nurbs_curve`(187)、`get_curve_length`(164)、`resample_curve`(100)，供 `_set_skeleton` 的 MODEL_FIT/ARCHED 脊柱用。已落位 `arp::curve`，`assets/arp/curve_fixture.json`（`tools/arp_curve_fixture.py`）逐点对照，容差 2e-4。
- [ ] **2.3 脊柱** `set_spine`(29705–30559) 变形骨段（含 `align_spine_master_bones` 29649、`update_spine_vgroups` 30559 的变形骨与扭旋组部分）；`count` 3–6、`bottom`、`grid_align`、`preserve_shape` 按原版；主控/反向/拉伸选项属控制器延后。
  - 进展（2026-12-27）：`arp::smart_skeleton::set_spine` 已完成 `count` 3–6、`preserve_shape`、参考骨链与 `spine_XX.x` 变形骨几何（取自统一网格拷取），`tip_children` 改挂与 `neck_ref` 联动逐骨对照；`assets/arp/spine_fixture.json` 10 组覆盖三形状×根竖直。未做：`bottom=True`、`align_spine_master_bones`、`update_spine_vgroups`、控制器/主控/反向/拉伸、骨属性与删多余骨（遇上界骨骼返回 `Unsupported`）。另落位 `arp::spine_align::align_spine_limbs`（`_align_spine_limbs` 默认 NONE 变形骨段：`root.x` 经 `c_root` 反向 z 对齐后拷贝、`spine_XX.x` 从参考骨重拷、NONE 分支 deform 开关；`assets/arp/spine_align_fixture.json` 5 组逐骨对照）。
- [ ] **2.4 颈与头** `set_neck`(29339–29649)、`align_neck_master`(29334)、`_align_head_limbs`(19316–19490、19960–20025 的 subneck)；只保留 `head.x` 与颈/扭曲链，剔除 19490–19960 面部块。
  - 进展（2026-12-27）：`arp::neck::set_neck` 完成 `neck_count` 1–16（`twist=True` 路径）：`subneck_i_ref`、`subneck_twist_i.x` 几何/父子/连接吸附与 `neck_ref` 改挂末节，`assets/arp/neck_fixture.json` 6 组逐骨对照。`arp::head_align::align_head_limbs` 完成 `_align_head_limbs` 身体段：`c_neck`/`neck.x` 拷贝 `neck_ref`、`neck_twist_tar` 半长与位移、`c_head`/`head_scale_fix`/`head.x` 拷贝 `head_ref`、`neck_twist.x` 半长、`subneck_i_ref` → `c_subneck_i`/`subneck_twist_i`/`subneck_twist_tar_i`（`assets/arp/head_align_fixture.json` 2 组：1/3 段逐骨对照）。未做：`_align_head_limbs` 中面部块（剔除）、`align_neck_master`、无扭曲多段（返回 `Unsupported`）、`c_*`/`*_twist_tar` 控制器（仅在已存在时拷贝）、`neck_count` 骨属性（重复调用同数量时原版跳过几何重置的分支按总是更新处理，已注偏差）。
- [x] **2.5 四肢扭转** `set_arm_twist`(29136–29238)、`set_leg_twist`(29238–29334)：`twist_bones_amount`、`bbones_ease_out=None` 首期参数；保存 twist prev 权重组的副作用按 2.7/2.8 处理。已落位 `arp::twist`，`assets/arp/twist_fixture.json` 4 组（1–4 段，双腿双臂 ×2 侧共 18/26/34/42 骨）逐骨对照 head/tail/roll/轴/parent/connect/deform；非 bendy 分支（`arp_secondary_type != BENDY_BONES`）；`twist_bones_amount(_prev)` 属性、pose 约束与 bendy 分支未移植。
- [ ] **2.6 `_set_skeleton`**（`auto_rig_smart.py` 3180–3282）：调度 `set_spine/set_neck/set_leg_twist/set_arm_twist`；`arp_smart_spine_shape`（STRAIGHT/MODEL_FIT/ARCHED）、`arp_smart_root_vertical`、ARCHED+count=6 的骨尾比例、`arp_smart_shoulders_align`（STRAIGHT/TILTED/MODEL_FIT，TILTED 的自定义形状顶点改写属控制器延后，记录偏差；`align_bone_x_axis` 复用 `arp::ref_rig`）。
  - 进展（2026-12-27）：`arp::smart_skeleton::apply_set_skeleton` 已调度 `set_spine`、`set_neck`、`set_leg_twist`×2、`set_arm_twist`×2 并完成 STRAIGHT/MODEL_FIT/ARCHED、`root_vertical`、ARCHED+6，锁骨 STRAIGHT/MODEL_FIT（原版无修改分支，保持 `_match_ref` 拟合）/TILTED（收 90%、对齐 Y、head 上抬 10% 骨长、X 轴对齐 -Y、右 roll+π；TILTED 的 `c_shoulder` 自定义形状顶点偏移属控制器层未建）；由脊柱/颈部/扭转三组夹具覆盖，`assets/arp/spine_fixture.json` 扩为 12 组（新增 TILTED、MODEL_FIT 各一组）。
- [ ] **2.7 手臂与手指** `_align_arm_limbs`(15034–16235)、`set_arm_*`(25039–26181)、`set_fingers`(27733–28417) 的变形骨段（五指按 `arp_fingers_enable`；手指 IK/旋转从缩放/独立小指/`set_fingers_ik_angle` 二期）；`_update_limbs_vgroups`(16235)、`arm_update_vgroups`(16258)。
  - 进展（2026-12-27）：新增 `arp::arm_align::align_arm_limbs`（`_align_arm_limbs` 默认 `arp_secondary_type=NONE` 变形骨段：arm/forearm/shoulder/hand 几何与 roll、auto_ik_roll 切线 roll、roll 拷贝、手指变形骨拷贝、`set_arm_twist` 与 NONE 分支 deform 开关；`assets/arp/arm_align_fixture.json` 2 组 twist 1/2 逐骨对照）与 `arp::fingers::set_fingers`（`FingersEnable` 五种开关组合，关闭时按 ARP 骨名删除参考/控制/内部指骨；`assets/arp/fingers_fixture.json` 4 组对照）。未做：控制器/IK/FK/自定义形状/驱动、TWIST_BASED/ADDITIVE/BENDY_BONES 分支、独立小指/手指 IK/引导属性、`_update_limbs_vgroups`/`arm_update_vgroups`。
- [ ] **2.8 腿与脚趾** `_align_leg_limbs`(16632–18027)、`set_leg_*`(24728–25391、26190–26967)、`set_toes`(27035–27733) 的五趾变形骨段（三骨腿、toes IK/FK、`rot_from_scale`、足底 pivot 控制器二期）；`leg_update_vgroups`(18027)、`remove_previous_twist_groups`(16330)、`create_twist_vgroups`(16337)。
  - 进展（2026-12-27）：新增 `arp::leg_align::align_leg_limbs`（`_align_leg_limbs` 默认 `arp_secondary_type=NONE` 变形骨段：thigh/leg 及 twist/stretch 初始几何、auto_ik_roll 的 POS_Z + ACTIVE 参考骨 roll、roll 拷贝、foot 拷贝、toes_01 对齐与变形开关、`set_leg_twist`、NONE 分支 deform 开关；`assets/arp/leg_align_fixture.json` 2 组 twist 1/2 逐骨对照）。未做：`set_toes` 五趾链、三骨腿、toes IK/FK、足底 pivot 控制器、半骨与 `leg_update_vgroups`/`remove_previous_twist_groups`/`create_twist_vgroups`。
- [x] **2.9 Breast** `set_breast`(20709)：首期纳入，按参考骨与 `breast_01/02_loc_auto` 标记生成。已落位 `arp::breast::set_breast`（几何取自末节脊柱参考骨，回退 `c_traj`；启用创建 `breast_0{1,2}_ref` 参考骨与 `c_breast_0{1,2}` 变形骨，禁用删除），`assets/arp/breast_fixture.json` 3 组（脊柱 3/4 段、启用后禁用）逐骨对照 head/tail/roll/轴/parent/connect/deform；控制器颜色/自定义形状/代理层切换未建模。
- [ ] **2.10 变形骨输出契约**：按 ARP 骨名/父子/rest 矩阵/roll/`use_deform` 产出独立 armature 数据，供阶段 3 蒙皮与导出；冻结首期默认参数组合（拓扑以模板 67 根 `use_deform` 为基准）。
- [ ] **2.11 参数矩阵夹具**：`arp_smart_spine_count`(3/4/5/6)、`arp_smart_spine_shape`(三枚举)、`arp_smart_neck_count`、`arp_smart_twist_count`、`arp_smart_root_vertical`、`arp_smart_shoulders_align`、`arp_fingers_enable`、`set_toes` 开关、`set_breast` 开关各跑原版夹具并对照。

## 阶段 3 · 蒙皮与导出

- [ ] **3.1 绑定流程** `bind_prepare`(13954–14259)、`bind_finalize`(14259)、`_bind_to_rig`(14323–14796，去眼球/舌/牙面部段)、`add_armature_modifiers`(13464)、`bind_parent`(14274)、`bind_set_collec`(13588)、`restore_scale_fix`(14288)、`_unbind_to_rig(13606 附近)`；沿用 2.7/2.8 的顶点组创建/更新与清理。
- [ ] **3.2 HEAT_MAP 引擎**：核对并复用 `crates/model-core/src/loader/selection_heat.rs` + `loader/heat_solver.cpp`（Blender 5.2.3 Bone Heat）；补齐 ARP 的 Split Parts / Optimize High Res / Data Transfer / 清理与权重归一化，按原版样本逐顶点对照。
- [ ] **3.3 PSEUDO_VOXELS 引擎**：按 Blender 5.2.3 补齐 Remesh（SHARP/VOXEL）/ Decimate / Data Transfer（NEAREST + POLYINTERP_NEAREST，复用 `loader/selection_transfer.rs` 并扩展）/ `vertex_group_clean` / Mesh Separate-Join 顺序；外部 VHDS/AAS 不移植。
- [ ] **3.4 权重后处理** `bind_improve_weights`(13818)（Improve Twists/Hips/Heels）、`smooth_twist_weights`(13716)、`copy_twist_weights`(13801)、`get_transfer_twists_dict`(13606)；Apply Shape Keys、Preserve Volume、Scale Fix、Selected Bones/Vertices 等绑定选项按首期默认值。
- [ ] **3.5 导出契约**：Studio GLB 导出器改为 ARP 骨名与蒙皮（不保留 SHA-Skeleton 60 骨适配）；回读 GLB 核对骨名/父子/rest/权重/形态键与目标名称顺序。
- [ ] **3.6 FaceIt 联合与旧代码移除**：`head.x` 挂接头部，身体姿态下脸/眼/牙/舌跟随且无重复变形；删除旧自研身体代码与 `arp_bind_chin` 等头部辅助；界面与标注切到 ARP 流程（无回退开关）。
- [ ] **3.7 端到端验收**：干净离线环境（无 Blender/Python/ARP）从 GLB 导入 → MediaPipe 自动检测 → 标记 → 自动检测网格细化 → 参考骨 → 变形骨 → 蒙皮 → 预览 → GLB 导出；与后台原版逐顶点/逐权重/逐骨对照。

## 阶段 4+ · 二期（不在首期交付）

- 控制器层：`c_*` 控制骨、约束、IK/FK 切换、自定义形状、层集合、Picker、Color Theme、`rig_functions.py` 运行时工具。
- Kilt、Spline IK、Bendy Bones、手指 IK、旋转从缩放、三骨腿、Half Bones。
- 外部蒙皮引擎插件模式（VHDS/AAS）、Remap、GE 导出、偏好 UI、`auto_rig_prefs.py` 路径与 AI 下载等。

## 夹具与验收资产索引

| 资产 | 用途 | 状态 |
|---|---|---|
| `assets/arp/human_template.json` / `body_datas.json` | 阶段 0 数据快照 | 已有 |
| `assets/arp/match_ref_fixture.json` | 阶段 1.4 参考骨逐骨对照 | 已有 |
| `assets/arp/auto_detect_fixture.json` | 阶段 1.6 自动检测（depth true/false） | 已有 |
| `assets/arp/curve_fixture.json` | 阶段 2.2 曲线逐点对照 | 已有 |
| `assets/arp/spine_fixture.json` | 阶段 2.3/2.6 脊柱参数矩阵 + 锁骨对齐（12 组） | 已有 |
| `assets/arp/neck_fixture.json` | 阶段 2.4/2.6 颈部参数矩阵（6 组） | 已有 |
| `assets/arp/twist_fixture.json` | 阶段 2.5/2.6 四肢扭转矩阵（4 组） | 已有 |
| `assets/arp/breast_fixture.json` | 阶段 2.9 Breast 开关与脊柱段数（3 组） | 已有 |
| `assets/arp/set_skeleton_fixture.json` | 早期默认参数单例（未层转换，诊断用） | 已有 |
| `assets/arp/deform_rig_fixture.json` | 阶段 2.1–2.10 变形骨 armature | 待建 |
| `assets/arp/bind_heat_fixture.json` / `bind_voxels_fixture.json` | 阶段 3.2/3.3 权重与变形 | 待建 |
| `assets/arp/export_verify.json` | 阶段 3.5/3.7 GLB 回读与联合验收 | 待建 |

## 推进顺序

1. 1.7 → 1.8（应用接线与真实样本标定）；2.2 → 2.1 → 2.3 → 2.4 → 2.5 → 2.6 → 2.7 → 2.8 → 2.9 → 2.10 → 2.11（阶段 2 按脊柱→颈/头→四肢扭转→手臂手指→腿脚趾→Breast 顺序）；3.1 → 3.2 → 3.3 → 3.4 → 3.5 → 3.6 → 3.7。
2. 阶段 2 的 2.2/2.1/2.3–2.6 可先于 1.7 开始（两者互不阻塞）；每个条目完成后更新 [STATUS.md](../STATUS.md) 与 [TODO-实施计划.md](../TODO-实施计划.md)。
