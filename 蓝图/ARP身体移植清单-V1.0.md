# ARP 身体移植清单 V1.0

**状态：** 已定稿（2026-12-27 用户九项确认）· 阶段 0-1 验收通过，阶段 2 大部分完成，阶段 3 进行中（详见 [STATUS.md](../STATUS.md)）  
**目标：** 把本机 `D:/blender/plugins/addons/auto_rig_pro_master`（Auto-Rig Pro 3.78.46）的身体功能 1:1 移植进 Studio 的 Rust 层；头部继续由 FaceIt 移植独占。  
**口径：** 唯一行为基准是 ARP 原版源码 + 后台 Blender 5.2.3 LTS 实际求值；禁止自研替代、经验公式与角色特判；正式运行不依赖 Blender/Python/ARP。进度只看 [STATUS.md](../STATUS.md)。逐项执行清单见 [ARP 身体移植 TODO](ARP身体移植TODO.md)。

## 一、已确认的边界（9 条）

| # | 决定 |
|---|---|
| 1 | 导出骨架**完全按 ARP 骨名**；不兼容旧工程、不保留 SHA-Skeleton 60 骨适配。 |
| 2 | 首期只做**变形骨 + 蒙皮 + 导出**；控制器层（IK/FK、约束、自定义形状、Picker 等）延后。 |
| 3 | 保留 MediaPipe 自动检测（含 A/T 姿势识别）；不强制角色套模板姿势，而是把 MediaPipe 检测结果按 ARP 标记语义接入原版参考骨拟合，模板作为骨名/拓扑/参考基准。 |
| 4 | 可扩展、可推翻现有标注设置；目标是 MediaPipe 自动检测尽量代替人工操作。 |
| 5 | **Breast 纳入首期**；Kilt、Spline IK、Bendy Bones、手指 IK、三骨腿、Half Bones 等其余可选项二期。 |
| 6 | 蒙皮范围与 FaceIt 叠序按提议推进：ARP 只管身体骨与身体蒙皮；FaceIt 独占面部部件/形态键，最终联合验收。 |
| 7 | 原版调用的 Blender 算法先核对 FaceIt 移植已有实现，**复用已有算子，不重复编写**。 |
| 8 | 旧自研身体代码直接移除（不保留回退开关）；ARP 的头部相关辅助（含 `arp_bind_chin`）删除，头部最终完全复刻 FaceIt。 |
| 9 | Remap、GE 导出、Picker、Color、运行时工具等其余功能首期彻底出局（延后）；外部蒙皮引擎插件模式以后再议。 |

## 二、首期范围

**移植**
- 数据表与 human 模板；参考骨（Edit Reference、初始缩放、Match to Rig 的参考阶段）。
- MediaPipe 关键点 → ARP body marker 语义 → 原版参考骨拟合（Smart 的 BODY 部分 `_match_ref`/`_set_skeleton`）。
- 人体 Biped 变形骨：Spine、Neck、Head（`head.x`，供 FaceIt 挂接）、Arm 左右+五指、Leg 左右+五趾、Breast（按需添加）。按模板默认二次控制器生成的变形骨（如 stretch/twist 链）一并保留；具体变形骨集合以原版 Match to Rig 输出为准（模板中 `use_deform` 骨共 67 根）。
- 绑定：ARP 自带 `HEAT_MAP`、`PSEUDO_VOXELS` 引擎；Bind/Unbind、Selected Bones/Vertices、Apply Shape Keys、Preserve Volume、Scale Fix、Improve Twists/Hips/Heels、Twist 权重平滑/复制、顶点组更新。
- 导出：GLB 使用 ARP 变形骨名与蒙皮；Studio 导出器改新契约。

**剔除**
- 全部头部/面部：Smart Facial、Facial Setup、面部标记、`set_facial`、眼/眉/眼睑/唇/下颌/舌/牙/颊/鼻/下巴/颅骨/耳、Blink Pose、Eyelids Borders、Facial Features、`bind_skin_eyeballs`/`enable_tongue_bones_only`/`enable_teeth_bones_only`、`arp_bind_chin`、Picker 面部部分。
- 非人体：Multi-Ped/四足、动物骨架预设、Tail、Ears、Wings/Feathers、Custom Limb、肌肉实验。
- ARP 自动标注：AI/网格自动探测、手动 marker UI、Smart FX。
- 首期控制器层：`c_*` 控制骨、约束、IK/FK 切换、自定义形状、层集合、Picker、Color Theme、`rig_functions.py` 运行时工具。
- 延后：Kilt、Spline IK、Bendy Bones、手指 IK、旋转从缩放、三骨腿、Half Bones、Remap（`auto_rig_remap.py`）、GE 导出（`auto_rig_ge.py`、`export_fbx*`）、偏好 UI、外部引擎 VHDS/AAS。

## 三、源码文件清单（按“剔除全部头部/面部”口径）

| ARP 源码 | 首期 | 保留移植内容 | 剔除/延后 |
|---|---|---|---|
| `src/auto_rig_datas.py` | 是（阶段 1，已提取） | 身体表 109 项：`fingers_*`、`arm_*`、`toes_*`、`leg_*`、`spine_*`、`neck_*`、`heads_dict`（仅 body head）/ `head_ref`/`head_deform`/`head_control`/`head_bones`、`breast_*`、`spline_ik_bones`、`layer_col_map*`、`bones_groups*` | 77 项面部表（`mouth_*`/`cheek_*`/`chin_*`/`nose_*`/`teeth_*`/`tongue_*`/`eye_*`/`eyelid_*`/`eyebrow_*`/`ear_*`/`skulls*`/`facial_*`） |
| `src/lib/*.py` | 是（按调用闭包） | `armature`、`bone_data`、`bone_edit`、`bone_pose`、`constraints`、`collections`、`mesh`、`objects`、`maths_geo`、`drivers`、`animation`、`version` 等被保留路径调用的工具 | 未调用部分 |
| `src/auto_rig.py` | 是（拆分） | 见下方函数段（阶段 2-3） | 面部函数段（见下方） |
| `src/auto_rig_smart.py` | 只取身体拟合 | `_match_ref` BODY 分支、`_set_skeleton`、身体 marker 语义/位置定义 | AI/自动检测、截图、Facial Setup、面部模式、marker 交互 UI |
| `src/rig_functions.py` | 延后（控制器层） | — | IK/FK Snap/Bake、Pole/Limb Lock、Reverse Spine、Layer Sets 等 |
| `src/auto_rig_remap.py` | 否 | — | 整套 Remap |
| `src/auto_rig_ge.py`、`src/export_fbx/`、`src/export_fbx_old/` | 否 | — | 整套游戏引擎导出；由 Studio 导出器承载 |
| `src/cs/*.py`（Kilt） | 否（二期） | — | — |
| `src/auto_rig_prefs.py` | 只取默认值 | 四肢默认 IK/FK、绑定前清理等默认参数 | 偏好界面/路径/安装 AI |
| `src/auto_rig_reset.py`、`picker.py`、`utils.py`、`auto_rig_datas_export.py`、`poses/*`、`G/`、`icons*/` | 否 | — | 图标/翻译/样例/拾取器/重置 |
| 资源 `armature_presets/human.blend` | 是（阶段 0-1，已提取） | 339 骨模板（65 参考骨 + 67 变形骨等）、自定义形状对象 | `misc_presets/*`、动物预设、`limb_presets/modules.blend`（Add Limb 模块，阶段 2 按需提取） |

**`auto_rig.py` 身体保留段（行号按 3.78.46 原文件）**
- 骨架初始化/完成：`_initialize_armature`(15014)、`_finalize_armature`(14872)、`edit_rig`(20698)、`init_arp_scale`(19205)、`refresh_rig_add`(6854)。
- 手臂/手指：`_align_arm_limbs`(15034–16235)、`set_arm_*`(25039–26181)、`set_fingers`(27733–28417)、`set_fingers_ik_angle`(28417)、`set_arm_twist`(29136–29238)。
- 腿/脚趾：`_align_leg_limbs`(16632–18027)、`set_leg_*`(24728–25391、26190–26967)、`set_three_bones_leg`(25190)、`set_leg_twist`(29238–29334)、`set_toes`(27035–27733)、`set_toes_pivot`(26967)。
- 躯干/颈/头：`_align_spine_limbs`(20068–20509)、`align_spine_master_bones`(29649)、`set_spine`(29705–30559)、`update_spine_vgroups`(30559)、`align_neck_master`(29334)、`set_neck`(29339–29649)、`_align_head_limbs` 仅 19316–19490（颈与头骨）和 19960–20025（subneck）。
- Breast：`set_breast`(20709)。
- 绑定与权重：`bind_prepare`(13954–14259，去面部辅助骨段)、`_bind_to_rig`(14323–14796，去眼球/舌/牙段)、`bind_finalize`、`_unbind_to_rig`、`bind_improve_weights`(13818)、`smooth_twist_weights`(13716)、`copy_twist_weights`(13801)、`get_transfer_twists_dict`(13606)、`_update_limbs_vgroups`(16235)、`arm_update_vgroups`(16258)、`leg_update_vgroups`(18027)、`remove_previous_twist_groups`(16330)、`create_twist_vgroups`(16337)、`add_armature_modifiers`(13464)、`bind_set_collec`(13588)、`restore_scale_fix`(14288)、`bind_parent`(14274)。

**`auto_rig.py` 明确剔除段**：`set_facial`(30812–33572)、`align_eyelid_masters`(33572–33613)、`set_ears`(33619)、`_align_ear_limbs`(20025–20068)、`set_eyetargets_distance`、`set_jaw_rotation_location`、`set_lips_roll_constraints`、`set_lips_soft_constraints`、`set_eyeb_soft_constraints`、`_set_eyelids_borders`、Blink Pose 系列、`_align_head_limbs` 的 19490–19960 面部块、`bind_skin_eyeballs`/`is_eyeball_objects`、`enable_tongue_bones_only`/`enable_teeth_bones_only`、Picker 面部构建与 `_screenshot_head_picker`、`set_kilt`/`set_spline_ik`/`set_bendy_bones`/`set_tail`（二期/剔除）。

## 四、移植顺序

| 阶段 | 内容 | 验收 |
|---|---|---|
| 0 基准与契约 | 固定 Blender 5.2.3 LTS + ARP 3.78.46；`tools/arp_reference.py` 提取模板与数据表到 `assets/arp/`；核对 FaceIt 已有 Blender 算子；定稿本文档。 | 提取 JSON 与源文件 sha256 一致；模板 339 骨/67 变形骨/65 参考骨；契约无歧义。 |
| 1 数据与参考骨 | Rust `arp::datas`、`arp::template`（已起步）；参考骨编辑、初始缩放；MediaPipe 关键点→body marker→ARP `_match_ref`/`_set_skeleton` 拟合。 | 数据表键与值对照原模块；参考骨位置/方向/roll 与后台 Blender 原版对照。 |
| 2 变形骨生成 | 按“脊柱→颈/头→手臂+手指→腿+脚趾→Breast”逐段移植 `_finalize/_align_*/set_*` 的变形骨部分；按原版参考骨输入生成 ARP 骨名与 rest 变换；变形骨父级关系按原版导出/烘焙结果核对。 | 逐骨名、父子、rest 矩阵与 Blender 原版对照。 |
| 3 蒙皮与导出 | 先 `HEAT_MAP`（复用 `selection_heat::auto_weights`；Split Parts/Optimize High Res/Data Transfer/清理），再 `PSEUDO_VOXELS`（Remesh/Decimate/热力/权重转移），再 Improve Twists/Hips/Heels 与 Unbind/顶点组更新；GLB 导出改 ARP 骨名；FaceIt 联合验收。 | 权重与变形后顶点对照原版；导出 GLB 回读；身体姿态下脸/眼/牙/舌跟随且无重复变形。 |
| 4+ 二期 | 控制器层（`rig_functions.py`）、Kilt/Spline/Bendy/手指 IK/3 骨腿/Half Bones、VHDS/AAS 插件接口、Remap/GE 等。 | 另行定稿。 |

## 五、可复用的 FaceIt 已移植 Blender 算子（阶段 3 前核对）

| 算子 | 位置 | 用途 |
|---|---|---|
| Blender `meshlaplacian.cc` ARMATURE_AUTO（Bone Heat）| `crates/model-core/src/loader/selection_heat.rs` + `loader/heat_solver.cpp`（Eigen 5.2 锁定版本） | `HEAT_MAP` 与 `PSEUDO_VOXELS` 的蒙皮核心 |
| Eigen `EIG_invert_m4_m4` 等价 | `crates/model-core/src/face/armature_inverse.rs` | 静止矩阵求逆 |
| Blender 约束求值框架 | `face/constraint_pose.rs`、`face/classic_constraints.rs` | 阶段 4 控制器层复用，首期不需要 |
| NEAREST 权重转移 | `loader/selection_transfer.rs` | ARP 用 `data_transfer`（NEAREST / POLYINTERP_NEAREST）；插值变体需在阶段 3 扩展并对照 |

尚未移植、阶段 3 需按 Blender 5.2.3 行为补齐并对照：Remesh（SHARP/VOXEL）、Decimate、Data Transfer 的 POLYINTERP_NEAREST、vertex_group_clean、Mesh Separate/Join 顺序。

## 六、FaceIt 与 MediaPipe 边界

- **FaceIt**：面部骨、权重、约束、形态键全部保持 FaceIt 现有移植；ARP 只提供 `head.x` 作为头部锚点，不建任何面部骨/控制器。移除 `arp_bind_chin` 与 ARP 头部辅助骨。联合验收：身体姿态下脸/眼/牙/舌由头部骨跟随，不与 ARP 蒙皮重复变形。
- **MediaPipe**：保留现有自动检测与标注；关键点按 ARP body marker 语义映射后走原版参考骨拟合（A/T 姿势都按检测结果贴合，不强制改角色姿势）。可扩展标注点以适配 ARP 所需 marker。

## 七、已落地文件

- `assets/arp/body_datas.json`：身体数据表 109 项（头部仅 body head）。
- `assets/arp/human_template.json`：human 模板快照。
- `projects/studio/tools/arp_reference.py`：后台 Blender 提取脚本（`-- template|datas`）；模板 JSON 含 `initial_dimensions`。
- `projects/studio/tools/arp_match_ref_fixture.py`：后台 Blender 运行原版 `_match_ref`（BODY、无镜像、LEGACY 手指）生成 `assets/arp/match_ref_fixture.json`。
- `projects/studio/crates/model-core/src/arp/`：`datas`/`template` 只读数据；`math`（Blender roll 数学逐行移植）、`ref_rig`（EditBone 赋值语义）、`body_markers`（`*_auto` 标记集合）、`match_ref`+`match_ref_hand`（`_match_ref` BODY 分支，左右各自拟合、LEGACY 手指、`fac=1` 初始缩放）、`match_ref_fixture`（对齐原版夹具的逐骨对照测试）。

**阶段 1 已验证 / 待办**
- 已验证：`match_ref` 后 339 骨的 head/tail/roll/X 轴/Z 轴与后台 Blender 原版夹具一致（容差 5e-4）；初始缩放 = `body.dimensions[2] / 1.8392913`（human.blend 打开的模板包围盒 Z，含自定义形状与约束）。
- 待办：MediaPipe 关键点与网格查询 → `*_auto` 标记（`BodyMarkers` 键表见 `match_ref.rs`，缺键即原版 `None` 分支）已在 Rust 侧落地为 `pose_markers` + `auto_detect`，剩余应用管线接入与真实样本标定（见 TODO 1.7/1.8）；`_set_skeleton` 属阶段 2（调用 `set_spine/set_neck/set_leg_twist/set_arm_twist`，见 TODO 2.6）。
- 偏离说明：Studio 无控制器/自定义形状，初始缩放用 human.blend 快照常量；左右两侧按各自标记直接拟合（不使用 Blender 的 `use_mirror_x` mirror hack）；`auto_rig.set_fingers` 属阶段 2，阶段 1 只记录其开关语义；`chin_loc`/`arp_chin_loc`/`arp_chin_pos_vec` 面部用途省略。
