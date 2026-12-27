# ARP

Auto-Rig Pro 3.78.46 身体移植（仅人体、剔除头部/面部；首期变形骨+蒙皮+导出）。清单与边界看 [ARP 身体移植清单 V1.0](../../../../蓝图/ARP身体移植清单-V1.0.md)，逐函数执行清单见 [ARP 身体移植 TODO](../../../../蓝图/ARP身体移植TODO.md)。

首查 `crates/model-core/src/arp/datas.rs` 中的 `get`（`BodyDatas::get`）。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/arp/mod.rs` | 模块入口 |
| `crates/model-core/src/arp/datas.rs` | 原版身体数据表 109 项（嵌入 `assets/arp/body_datas.json` 只读快照） |
| `crates/model-core/src/arp/template.rs` | human.blend 模板 339 骨快照（嵌入 `assets/arp/human_template.json`，含 `initial_dimensions`） |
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
| `crates/model-core/src/arp/edit_rig.rs` | 阶段 2 可变编辑骨 `EditRig`：`use_connect=True` 吸附父 tail、改 head/tail 联动相邻骨、`remove_bone`、`reference` 标记对应 Reference 集合 |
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
| `crates/model-core/src/arp/leg_align.rs` | `_align_leg_limbs` 默认 secondary=NONE 变形骨段：thigh/leg 及 twist/stretch、POS_Z+ACTIVE 参考骨 roll、foot/toes_01 对齐与 deform 开关、set_leg_twist |
| `crates/model-core/src/arp/leg_align_fixture.rs` | 与 `assets/arp/leg_align_fixture.json` 的腿部对齐夹具对照（twist 1/2） |
| `crates/model-core/src/arp/spine_align.rs` | `_align_spine_limbs` 默认 secondary=NONE 变形骨段：`root.x` 经 `c_root` 反向 z 对齐拷贝、`spine_XX.x` 从参考骨重拷与 NONE deform 开关 |
| `crates/model-core/src/arp/spine_align_fixture.rs` | 与 `assets/arp/spine_align_fixture.json` 的脊柱对齐夹具对照（3/4/6 段、MODEL_FIT/ARCHED） |

参考数据由仓库根 `prototype/gpui_viewport_check/tools/arp_reference.py`、`arp_match_ref_fixture.py`、`arp_auto_detect_fixture.py`、`arp_curve_fixture.py`、`arp_spine_fixture.py`、`arp_neck_fixture.py`、`arp_twist_fixture.py`、`arp_breast_fixture.py`、`arp_head_align_fixture.py`、`arp_arm_align_fixture.py`、`arp_fingers_fixture.py`、`arp_leg_align_fixture.py`、`arp_spine_align_fixture.py` 在后台 Blender 5.2.3 中生成到 `assets/arp/`；运行时不依赖 Blender。自动标记入口是 `pose_to_markers` → `auto_detect`，参考骨拟合入口是 `match_ref`，阶段 2 变形骨入口是 `smart_skeleton::apply_set_skeleton`（内部调用 `set_neck` 与 `set_arm_twist`/`set_leg_twist`），可选 Breast 入口是 `breast::set_breast`，头部/颈部对齐入口是 `head_align::align_head_limbs`，手臂/腿部对齐入口是 `arm_align::align_arm_limbs`/`leg_align::align_leg_limbs`，手指开关入口是 `fingers::set_fingers`，脊柱对齐入口是 `spine_align::align_spine_limbs`。
