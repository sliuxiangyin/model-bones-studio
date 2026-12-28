# ARP

Auto-Rig Pro 3.78.46 身体移植（仅人体、剔除头部/面部；首期变形骨+蒙皮+导出）。清单与边界看 [ARP 身体移植清单 V1.0](../../../../蓝图/ARP身体移植清单-V1.0.md)，逐函数执行清单见 [ARP 身体移植 TODO](../../../../蓝图/ARP身体移植TODO.md)。

首查 `crates/model-core/src/arp/datas.rs` 中的 `get`（`BodyDatas::get`）。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/arp/mod.rs` | 模块入口 |
| `crates/model-core/src/arp/datas.rs` | 原版身体数据表 109 项（嵌入 `assets/arp/body_datas.json` 只读快照） |
| `crates/model-core/src/arp/template.rs` | human.blend 模板 339 骨快照（嵌入 `assets/arp/human_template.json`，含 `initial_dimensions`、每骨 `bbone_segments` 与 `bbone` 属性） |
| `crates/model-core/src/arp/math.rs` | Blender 骨骼 roll 与朝向数学（`vec_roll_to_mat3_normalized`、`ebone_roll_to_vector`、`signed_angle`） |
| `crates/model-core/src/arp/ref_rig.rs` | 可变参考骨：EditBone 赋值语义（相连骨联动）、`align_bone_x_axis`/`align_bone_z_axis`、`calculate_roll` 切线/全局/光标 |
| `crates/model-core/src/arp/body_markers.rs` | `_match_ref` 读取的 `*_auto` 标记世界坐标集合（`BodyMarkers`） |
| `crates/model-core/src/arp/match_ref.rs` | `_match_ref` BODY 分支（躯干、腿脚、手臂、`initial_scale`） |
| `crates/model-core/src/arp/match_ref_hand.rs` | `_match_ref` 手掌与手指段（LEGACY 手指语义） |
| `crates/model-core/src/arp/match_ref_fixture.rs` | 与后台 Blender 原版夹具 `assets/arp/match_ref_fixture.json` 的逐骨对照测试 |
| `crates/model-core/src/arp/pose_markers.rs` | MediaPipe Pose 33 点与双手 21 点 → ARP 手动标记（`*_loc[_sym]`）与 LEGACY 手指 `*_auto`（`pose_to_markers`；`neck_loc` 用 Studio 既有肩耳 0.55 比例，`chin_loc` 取 FaceIt 下巴锚点，待实机标定） |
| `crates/model-core/src/arp/auto_detect.rs` | `_auto_detect` BODY 分支入口：网格包围盒、射线（复用 `correction::mesh::Mesh::line`）、容差与旋转数学，`auto_detect`/`AutoDetectInput`/`AutoDetectOutput`/`AutoDetectError`；手指 `*_auto` 只透传 |
| `crates/model-core/src/arp/auto_detect/arms.rs` | 手臂段（腕/肩/肘/手标记与无肘标记时的肘部网格细调） |
| `crates/model-core/src/arp/auto_detect/feet.rs` | 脚段（踝、脚朝向 `foot_dir`、bank 三点、脚趾） |
| `crates/model-core/src/arp/auto_detect/legs.rs` | 根/左右腿/膝/脚底弯折标记 |
| `crates/model-core/src/arp/auto_detect/spine.rs` | 颈、脊柱、胸、头标记 |
| `crates/model-core/src/arp/auto_detect_fixture.rs` | 与后台 Blender 原版夹具 `assets/arp/auto_detect_fixture.json` 的对照测试（smart_depth true/false，脚朝向旋转） |
| `crates/model-core/src/arp/curve.rs` | ARP 曲线工具：`generate_nurbs_curve`/`get_curve_length`/`resample_curve`（f64 节点基函数、原版重采样怪癖）与 `curve_fixture` 逐点对照 |
| `crates/model-core/src/arp/curve_fixture.rs` | 与后台 Blender 原版 `assets/arp/curve_fixture.json` 的曲线逐点对照（容差 2e-4） |
| `crates/model-core/src/arp/edit_rig.rs` | 阶段 2 可变编辑骨 `EditRig`：`use_connect=True` 吸附父 tail、改 head/tail 联动相邻骨、`remove_bone`、`reference` 标记对应 Reference 集合；`bbone` 存 Blender B-Bone 属性（新建骨用默认值） |
| `crates/model-core/src/arp/smart_skeleton.rs` | `_set_skeleton` 与 `set_spine` 参考骨/变形骨几何：`apply_set_skeleton`（脊柱 3–6 段 × 三形状、root_vertical、ARCHED+6、锁骨 STRAIGHT/MODEL_FIT/TILTED），串联 `set_neck` 与 `set_leg/arm_twist` |
| `crates/model-core/src/arp/neck.rs` | `set_neck`（`neck_count` 1–16，twist=True）：`subneck_i_ref` 参考骨、`subneck_twist_i.x` 变形骨与 `neck_ref` 改挂末节；控制器与骨属性不建模 |
| `crates/model-core/src/arp/twist.rs` | `set_arm_twist`/`set_leg_twist`（1–N 段非 bendy）：`*_stretch`/`*_twist` 端点、`*_twist_2..N` 增删与 `c_arm_twist_offset` 尾端 |
| `crates/model-core/src/arp/smart_skeleton_fixture.rs` | 与 `assets/arp/spine_fixture.json` 的脊柱参数矩阵与锁骨对齐对照（12 组，容差 2e-4/5e-4） |
| `crates/model-core/src/arp/neck_fixture.rs` | 与 `assets/arp/neck_fixture.json` 的颈部参数矩阵对照（6 组，1–16 段） |
| `crates/model-core/src/arp/twist_fixture.rs` | 与 `assets/arp/twist_fixture.json` 的四肢扭转矩阵对照（4 组，1–4 段） |
| `crates/model-core/src/arp/breast.rs` | `set_breast`：`breast_0{1,2}_ref` 参考骨与 `c_breast_0{1,2}` 变形骨（末节脊柱参考骨推导，`c_traj` 回退，禁用删除） |
| `crates/model-core/src/arp/breast_fixture.rs` | 与 `assets/arp/breast_fixture.json` 的 Breast 夹具对照（脊柱 3/4 段、启用后禁用） |
| `crates/model-core/src/arp/head_align.rs` | `_align_head_limbs` 身体段：`neck_ref`/`head_ref` 拷贝到 `neck.x`/`head.x`/`neck_twist.x`/`head_scale_fix.x`，`subneck_i_ref` 拷贝到 `subneck_twist_i.x`，`*_twist_tar` 半长与位移 |
| `crates/model-core/src/arp/head_align_fixture.rs` | 与 `assets/arp/head_align_fixture.json` 的头部对齐夹具对照（neck 1/3 段） |
| `crates/model-core/src/arp/arm_align.rs` | `_align_arm_limbs` 默认 secondary=NONE 变形骨段：手臂/前臂/肩/手几何与 roll、auto_ik_roll 切线 roll、手指变形骨拷贝与 NONE 分支 deform 开关 |
| `crates/model-core/src/arp/arm_align_fixture.rs` | 与 `assets/arp/arm_align_fixture.json` 的手臂对齐夹具对照（twist 1/2） |
| `crates/model-core/src/arp/fingers.rs` | `set_fingers` 手指开关（`FingersEnable` 五种组合）：关闭时按 ARP 骨名删除参考/控制/内部指骨；独立小指与手指 IK 未建模 |
| `crates/model-core/src/arp/fingers_fixture.rs` | 与 `assets/arp/fingers_fixture.json` 的手指开关夹具对照（4 组） |
| `crates/model-core/src/arp/leg_align.rs` | `_align_leg_limbs` 默认 secondary=NONE 变形骨段：thigh/leg 及 twist/stretch、POS_Z+ACTIVE 参考骨 roll、foot/toes_01 对齐与 deform 开关、set_leg_twist；`c_thigh_b` 由 thigh_ref 派生（Improve Hips 用） |
| `crates/model-core/src/arp/leg_align_fixture.rs` | 与 `assets/arp/leg_align_fixture.json` 的腿部对齐夹具对照（twist 1/2） |
| `crates/model-core/src/arp/spine_align.rs` | `_align_spine_limbs` 默认 secondary=NONE 变形骨段：`root.x` 经 `c_root` 反向 z 对齐拷贝、`spine_XX.x` 从参考骨重拷与 NONE deform 开关 |
| `crates/model-core/src/arp/spine_align_fixture.rs` | 与 `assets/arp/spine_align_fixture.json` 的脊柱对齐夹具对照（3/4/6 段、MODEL_FIT/ARCHED） |
| `crates/model-core/src/arp/pipeline.rs` | Smart 身体全链路编排 `run_pipeline`/`build_rig`：`_auto_detect` → `_match_ref` → `set_fingers` → `_set_skeleton` → `_align_arm/leg/spine/head_limbs` → 可选 `set_breast`（默认 `secondary=NONE`） |
| `crates/model-core/src/arp/pipeline_fixture.rs` | 与 `assets/arp/pipeline_fixture.json` 的全链路变形骨夹具对照（5 组参数，含 4 指/关闭手指，67/81/88/59/29 根 `use_deform` 骨） |
| `crates/model-core/src/arp/deform_rig.rs` | 阶段 2.10 变形骨输出契约 `DeformRig::from_edit`：仅 `use_deform` 骨、ARP 骨名与 rest（head/tail/roll、`matrix`/`x_axis`/`z_axis`），父级按解剖链重挂（脊柱/颈/头、肩/臂/手/手指、髋/腿/脚/趾、乳腺、扭曲骨按段串联，未命中回退最近变形骨祖先） |
| `crates/model-core/src/arp/deform_rig_fixture.rs` | 变形骨输出契约测试：复用 pipeline 5 组夹具验证骨集/rest/父级/无环/几何连续 |
| `crates/model-core/src/arp/weight_mesh.rs` | Blender 顶点组语义 `VGroupMesh`（add/remove/成员顺序）、`bone_side`/`bone_base_name`、`transfer_weight_verts`、`copy_vgroup` |
| `crates/model-core/src/arp/twist_weights.rs` | 阶段 3.4 权重后处理：`get_transfer_twists_dict`（含 `use_previous`）、`copy_twist_weights`、`smooth_twist_weights`、`create_twist_vgroups`、`remove_previous_twist_groups`（首期 secondary=NONE） |
| `crates/model-core/src/arp/weight_improve.rs` | `bind_improve_weights` 身体段 `improve_weights`：Improve Hips/Heels 转移与临时组清理、`smooth_twists` 复制+平滑（面部/下巴细化剔除，首期 secondary=NONE） |
| `crates/model-core/src/arp/bbone_spline.rs` | 阶段 3.2 Blender rest 姿态 B-Bone 样条段端点：`BboneProps`/`HandleType`、`rest_segment_points`（参数/手柄/`BKE_pchan_bbone_spline_compute(for_deform=false)`、`equalize_cubic_bezier`/`evaluate_cubic_bezier`/`forward_diff_bezier`） |
| `crates/model-core/src/arp/bind_heat.rs` | 阶段 3.2 HEAT_MAP 绑定核心：`prepare_heat_bind`（`bind_prepare` 变形骨：Improve Hips `c_thigh_b`/Heels `foot_heel_h`，计算多段骨 `bbone_points`）、`heat_weights`（`bbone_segments` 多段热源按样条端点展开与 Blender 组权重合成）、`bind_mesh_heat`（`split=true` Split Parts：`loose_parts` 逐连通块独立骨热并按原索引写回）、`improve_bound_weights` |
| `crates/model-core/src/arp/bind_heat_fixture.rs` | 与 `assets/arp/bind_heat_fixture.json` 的 HEAT_MAP 绑定夹具对照（5 用例：`heat_only`/`heat_improve`/`heat_split_single`/`heat_split_parts`/`heat_split_improve`，逐变形骨 head/tail、组顺序与逐顶点权重 1e-5） |
| `crates/model-core/src/arp/bind_objects.rs` | 阶段 3.1 对象级绑定（`BindObject`/`BindModifier`/`BindScene`/`BindState`/`BindPrefs`）：`add_armature_modifiers`（rig/rig_add modifier 创建、preserve/editmode/on_cage、MIRROR 上移与 remove_current）、`bind_finalize`（隐藏 rig_add、代理骨架删除与 object=None 回填、选择/active、pose_position POSE）、`bind_parent`（parent_bound_objects 的 keep_transform 与 VHDS 清父级） |
| `crates/model-core/src/arp/bind_objects_fixture.rs` | 与 `assets/arp/bind_objects_fixture.json` 的对象级绑定夹具对照（14 用例：modifier 顺序/属性、bind_finalize 代理骨、parenting 矩阵与串联流程，矩阵 1e-4） |
| `crates/model-core/src/arp/twist_weights_fixture.rs` | 与 `assets/arp/twist_weights_fixture.json` 的权重后处理夹具对照（twist_count 1/2/3，OPERATOR/RAW，逐顶点权重与组顺序，含 `bind_improve_weights` 身体段，容差 1e-5） |

参考数据由仓库根 `projects/studio/tools/arp_reference.py`、`arp_match_ref_fixture.py`、`arp_auto_detect_fixture.py`、`arp_curve_fixture.py`、`arp_spine_fixture.py`、`arp_neck_fixture.py`、`arp_twist_fixture.py`、`arp_breast_fixture.py`、`arp_head_align_fixture.py`、`arp_arm_align_fixture.py`、`arp_fingers_fixture.py`、`arp_leg_align_fixture.py`、`arp_spine_align_fixture.py`、`arp_pipeline_fixture.py`、`arp_twist_weights_fixture.py`、`arp_bind_heat_fixture.py`、`arp_bind_objects_fixture.py` 在后台 Blender 5.2.3 中生成到 `assets/arp/`；运行时不依赖 Blender。自动标记入口是 `pose_to_markers` → `auto_detect`，参考骨拟合入口是 `match_ref`，阶段 2 变形骨入口是 `smart_skeleton::apply_set_skeleton`（内部调用 `set_neck` 与 `set_arm_twist`/`set_leg_twist`），可选 Breast 入口是 `breast::set_breast`，头部/颈部对齐入口是 `head_align::align_head_limbs`，手臂/腿部对齐入口是 `arm_align::align_arm_limbs`/`leg_align::align_leg_limbs`，手指开关入口是 `fingers::set_fingers`，脊柱对齐入口是 `spine_align::align_spine_limbs`，Smart 全链路编排入口是 `pipeline::run_pipeline`/`pipeline::build_rig`，变形骨输出契约入口是 `deform_rig::DeformRig::from_edit`，权重后处理入口是 `twist_weights::get_transfer_twists_dict`/`copy_twist_weights`/`smooth_twist_weights`（顶点组工具见 `weight_mesh`），改善权重入口是 `weight_improve::improve_weights`，B-Bone rest 样条段端点入口是 `bbone_spline::rest_segment_points`，HEAT_MAP 骨热绑定入口是 `bind_heat::prepare_heat_bind`/`heat_weights`/`bind_mesh_heat`/`improve_bound_weights`，对象级绑定入口是 `bind_objects::add_armature_modifiers`/`bind_finalize`/`bind_parent`（`BindScene`/`BindState`）。

1.7 应用检测接线（二进制 crate `pose_detect`）：`src/pose_detect/arp_rig.rs` 的 `detect_rig`/`build_from_input` 把 MediaPipe Pose 33 点、双手 21 点与 FaceIt 下巴锚点经 `pose_to_markers` → `auto_detect` → `pipeline::build_rig` → `DeformRig::from_edit` 串成全链路，设置入口 `ArpRigSettings`，命令行 `--arp-rig` 见 `pose_detect/arp_rig_cli.rs`，细节看 [pose_detect](pose_detect.md)。真实样本原版对照：`--arp-rig --dump <json>` 导出同一输入，`tools/arp_real_sample_compare.py` 在后台 Blender 5.2.3 LTS 跑原版 `_auto_detect` → `_match_ref` → `_set_skeleton` → `_align_*` 并逐标记/逐骨对照（手指标记作为两侧共同输入，原版 LEGACY 手指网格探测不参与；报告写 `assets/arp/nren12_real_sample_*`，另含 `role1_export_real_sample_*` 与 `nren12_smartdepth_real_sample_*`）。
