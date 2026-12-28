# ARP 真实样本原版对照报告

- 样本：`D:/code/model-bones-studio/assets/characters/role-1_export.glb`
- Rust 数据：`role1_export_real_sample_rust.json`（`--arp-rig --dump`）
- 原版环境：Blender 5.2.3 LTS + auto_rig_pro_master 3.78.46（`9fde75d41df1…`）
- 生成时间：2026-12-27 13:33:20 UTC
- 参数：smart_depth=False，fingers=True/5，spine=4/STRAIGHT，root_vertical=True，neck=1，twist=1，shoulders=STRAIGHT，breast=False
- 同一输入：手动标记 67 个（含 MediaPipe 手指标记），身体网格 26575 顶点 / 50568 三角形，网格高度 1.780129，rig_scale Rust 0.967834 / 原版 0.967834
- 手部来源：侧车 2 手
- 口径：手指标记（`*_auto`）由 MediaPipe 21 点生成并作为两侧共同输入；原版 LEGACY 网格粒子手指探测未参与对照（Studio 未移植）。Rust 变形骨父级按用户确认的解剖链重挂，父级差异单列，不计入几何判定。


## 自动标记对照（`*_auto`）

- 数量：Rust 84 · 原版 84 · 同名配对 84
- 最大分量差 2.384e-07 · 最大欧氏距离 2.599e-07（容差 0.0005）
- 原版缺失 0 个，原版多出 0 个，超容差 0 个

最大差异前 5 个（均在容差内）：
- `bot_empty_loc.l_auto`：2.384e-07
- `bot_empty_loc.r_auto`：2.384e-07
- `bank_left_loc.r_auto`：2.310e-07
- `bank_mid_loc.r_auto`：2.235e-07
- `bank_right_loc.r_auto`：2.161e-07

## 脚朝向 foot_dir

- 左：Rust [0.053037, -0.147173, 0.0] · 原版 [0.053037, -0.147173, 0.0] · 差 0.000e+00
- 右：Rust [-0.057188, -0.145949, 0.0] · 原版 [-0.057188, -0.145949, 0.0] · 差 1.490e-08

## 变形骨对照（`use_deform`）

- 数量：Rust 68 · 原版 68 · 同名配对 68
- 原版缺失 0 根，原版多出 0 根，超容差 2 根
- 最大偏差：head 1.773e-07 · tail 1.773e-07 · roll 7.313e-04 · X 轴 5.455e-04 · Z 轴 7.176e-04
- 容差：坐标/轴 0.0005，roll 0.001

| 骨 | head Δ | tail Δ | roll Δ | X 轴 Δ | Z 轴 Δ |
|---|---|---|---|---|---|
| `c_arm_twist_offset.l` | 3.725e-09 | 0.000e+00 | 7.313e-04 | 5.454e-04 | 7.176e-04 |
| `arm_stretch.l` | 0.000e+00 | 1.863e-09 | 7.313e-04 | 5.455e-04 | 7.175e-04 |

几何最大差异前 8 根（含仍在容差内）：
- `c_arm_twist_offset.l`：head 3.725e-09 · tail 0.000e+00 · roll 7.313e-04 · X 5.454e-04 · Z 7.176e-04
- `arm_stretch.l`：head 0.000e+00 · tail 1.863e-09 · roll 7.313e-04 · X 5.455e-04 · Z 7.175e-04
- `arm_stretch.r`：head 0.000e+00 · tail 1.863e-09 · roll 4.883e-04 · X 3.544e-04 · Z 4.847e-04
- `c_arm_twist_offset.r`：head 7.451e-09 · tail 0.000e+00 · roll 4.883e-04 · X 3.543e-04 · Z 4.847e-04
- `c_ring1_base.r`：head 0.000e+00 · tail 0.000e+00 · roll 1.229e-05 · X 9.120e-06 · Z 1.049e-05
- `c_thumb3.l`：head 1.192e-07 · tail 0.000e+00 · roll 7.629e-06 · X 6.139e-06 · Z 4.470e-06
- `c_thumb2.l`：head 0.000e+00 · tail 1.192e-07 · roll 5.484e-06 · X 5.871e-06 · Z 5.379e-06
- `c_ring3.l`：head 5.960e-08 · tail 0.000e+00 · roll 4.649e-06 · X 2.421e-07 · Z 2.414e-06

### 父级差异（解剖链重挂 vs 原版父级，预期差异）

- 父级一致 14 根，不同 54 根

| 骨 | Rust（解剖链） | 原版 |
|---|---|---|
| `arm_stretch.l` | c_arm_twist_offset.l | c_traj |
| `arm_stretch.r` | c_arm_twist_offset.r | c_traj |
| `c_arm_twist_offset.l` | shoulder.l | arm_twist.l |
| `c_arm_twist_offset.r` | shoulder.r | arm_twist.r |
| `c_index2.l` | index1.l | index2_rot.l |
| `c_index2.r` | index1.r | index2_rot.r |
| `c_index3.l` | c_index2.l | index3_rot.l |
| `c_index3.r` | c_index2.r | index3_rot.r |
| `c_middle2.l` | middle1.l | middle2_rot.l |
| `c_middle2.r` | middle1.r | middle2_rot.r |
| `c_middle3.l` | c_middle2.l | middle3_rot.l |
| `c_middle3.r` | c_middle2.r | middle3_rot.r |
| `c_pinky2.l` | pinky1.l | pinky2_rot.l |
| `c_pinky2.r` | pinky1.r | pinky2_rot.r |
| `c_pinky3.l` | c_pinky2.l | pinky3_rot.l |
| `c_pinky3.r` | c_pinky2.r | pinky3_rot.r |
| `c_ring2.l` | ring1.l | ring2_rot.l |
| `c_ring2.r` | ring1.r | ring2_rot.r |
| `c_ring3.l` | c_ring2.l | ring3_rot.l |
| `c_ring3.r` | c_ring2.r | ring3_rot.r |
| `c_thumb2.l` | thumb1.l | thumb2_rot.l |
| `c_thumb2.r` | thumb1.r | thumb2_rot.r |
| `c_thumb3.l` | c_thumb2.l | thumb3_rot.l |
| `c_thumb3.r` | c_thumb2.r | thumb3_rot.r |
| `foot.l` | leg_twist.l | leg_fk.l |
| `foot.r` | leg_twist.r | leg_fk.r |
| `forearm_stretch.l` | arm_stretch.l | c_traj |
| `forearm_stretch.r` | arm_stretch.r | c_traj |
| `hand.l` | forearm_twist.l | forearm.l |
| `hand.r` | forearm_twist.r | forearm.r |
| `head.x` | neck.x | c_head.x |
| `index1.l` | c_index1_base.l | c_index1.l |
| `index1.r` | c_index1_base.r | c_index1.r |
| `leg_stretch.l` | thigh_stretch.l | c_traj |
| `leg_stretch.r` | thigh_stretch.r | c_traj |
| `middle1.l` | c_middle1_base.l | c_middle1.l |
| `middle1.r` | c_middle1_base.r | c_middle1.r |
| `neck.x` | spine_03.x | c_neck.x |
| `pinky1.l` | c_pinky1_base.l | c_pinky1.l |
| `pinky1.r` | c_pinky1_base.r | c_pinky1.r |
| `ring1.l` | c_ring1_base.l | c_ring1.l |
| `ring1.r` | c_ring1_base.r | c_ring1.r |
| `root.x` | None | c_root.x |
| `shoulder.l` | spine_03.x | c_shoulder.l |
| `shoulder.r` | spine_03.x | c_shoulder.r |
| `spine_01.x` | root.x | c_spine_01.x |
| `spine_02.x` | spine_01.x | c_spine_02.x |
| `spine_03.x` | spine_02.x | c_spine_03.x |
| `thigh_stretch.l` | thigh_twist.l | c_traj |
| `thigh_stretch.r` | thigh_twist.r | c_traj |
| `thigh_twist.l` | root.x | c_thigh_b.l |
| `thigh_twist.r` | root.x | c_thigh_b.r |
| `thumb1.l` | hand.l | c_thumb1.l |
| `thumb1.r` | hand.r | c_thumb1.r |

## 精度边界（轴向分量超容差）

- 原版 `_match_ref` 后 `arm_ref.r` 的 `align_bone_x_axis`：`z_axis·new_x` = 0.999999982（1-dot ≈ 1.77e-08，cross_len=0.860558）。
- 该点 `acos(dot)` 条件数约 1/√(2(1-dot))，f32 一个 ulp 的轴差即被放大到 ~3e-4 rad；观测到的 roll 差 7.313e-04 rad（≈0.0419°）属同数量级精度底噪，位置与拓扑一致。
- roll 差仍在 roll 容差 1e-3 内；轴向分量由 roll 旋转得到，分量差随 roll 差放大。若需把轴分量压到 5e-4 以下，需要把该段 roll/轴运算从 f32 提升到 f64（后续优化项，需回归全部夹具）。

## 结论

- 自动标记：通过（84/84，最大差 2.384e-07，超容差 0）
- 脚朝向：通过（最大差 1.490e-08）
- 变形骨位置（head/tail）：通过（最大差 1.773e-07）
- 变形骨 roll（容差 1e-3）：通过（最大差 7.313e-04）
- 变形骨轴向分量（容差 5e-4）：存在差异（最大差 7.176e-04，超容差 2 根）
- 骨架拓扑（骨名/数量）：通过（68/68）
- 坐标/轴 5e-4 + roll 1e-3 严格判定：未通过（超差 2 根骨均在轴向分量，位置/roll/标记/脚朝向见上）
