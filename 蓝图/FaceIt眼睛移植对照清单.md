# FaceIt 眼睛移植对照清单（可执行）

> **当前阶段**：对照清单已整理，未开工。
> **范围**：把 FaceIt 眼睛闭合/注视影响链（眼球、eyes_other、眼睑及眼周皮肤、睫毛权重规则、控制驱动、眼区形态键槽位）按 FaceIt 机制移植到 `gpui_viewport_check` 运行时。身体骨骼不涉及；眉毛控制器/眉形态键不并入（只保留共享皮肤权重溢出）。
> 最后更新：2026-12-24 · 命中项目：`gpui_viewport_check` · 文档地图见 `蓝图/README.md`

---

## 0. 口径与已有底座

- 两侧共用 **FaceIt 72 个语义地标**：FaceIt `facial_landmarks_asymmetric` 72 顶点；本项目 `crates/model-core/src/face/faceit.rs` 的 `LANDMARK_COUNT = 72`，MediaPipe 478 → 72 已做。眼球中心不在 72 点里，走定位器 101/111（FaceIt locator；本项目用眼球包围盒中心，`face/rig_fit.rs` 已复刻）。
- 已同源的底座（不重做）：`assets/faceit/faceit_rig.json`（199 骨 / 90 DEF）、`face/rig_fit.rs`（72 点摆骨）、`face/faceit_weights.rs`（离线 90 DEF 权重）、`morphs/faceit-morphs.json`（52 个 ARKit 形态键）。
- 运行时 SHA 60 骨中的 `eye_l/r`、`lid_upper_l/r`、`lid_bands`、单骨 52°、睫毛 `smoothstep` 是**移植前占位**，不是目标口径。
- 源插件只读路径：`D:/blender/plugins/addons/FaceIt`（版本 2.3.62，本地 Blender 5.2.3 验证）。

## 1. 所需源数据与证据位置

| 源 | 路径 | 说明 |
|---|---|---|
| 骨架 | `assets/faceit/faceit_rig.json` | 199 骨、90 DEF、1 对相连骨；眼相关骨见 §2.1 |
| 控制骨网 | `D:/blender/plugins/addons/FaceIt/resources/FaceitControlRig.blend` | 66 骨，`ctrl_rig_version=1.7`；LIMIT_LOCATION 已用 Blender 5.2.3 无头读出 |
| 驱动字典 | `ctrl_rig/control_rig_data.py:187` `control_rig_drivers_dict`；`:174-186` `get_eye_2d_driver_dict` | 眼区 6 条开合 + 8 条注视（眉 5 条不纳入） |
| 驱动生成公式 | `ctrl_rig/control_rig_data.py:22-118` `get_driver_from_retarget_dictionary_fixed_slider_range` | 表达式模板与 amp 包装 |
| 2D 注视机制 | `ctrl_rig/control_rig_utils.py:171-258` `create_eye_lookat_driver_mechanics` | `c_lookat_mch`、SwitchLookAt、hide |
| 控制骨缩放 | `ctrl_rig/control_rig_generate_operators.py:149-160`、`:245-254` | `scale_factor` 与 LIMIT_LOCATION 缩放 |
| 绑定/权重规则 | `bind/bind_operators.py:33-43`（选项）、`:422-441`（睫毛与眼球）、`:554-593`（`smooth_selected_weights`） | |
| 顶点组定义 | `core/faceit_data.py:10-12` `FACEIT_VERTEX_GROUPS` | |
| 形态键顺序 | `core/arkit_shapes.py:1` `ARKIT.Data`；`assets/faceit/arkit_expressions_summary.json` | 52 形、表达式帧号 |
| 动作数据 | `assets/faceit/arkit_expressions.face` 的 `action`（89 通道，`eye.L/R`、`lid.B/T.*.001-.003` 的 location 曲线） | 52 帧烘焙输入，仅作参考 |
| 运行时对照 | `crates/model-core/src/rig/pose/controllers.rs:726`；`face/morph.rs`；`face/parts/bindings.rs:164`；`loader.rs` 眼睑带/睫毛段；`export.rs:207+` | 现行占位 |

## 2. 骨名对照

### 2.1 FaceIt 眼骨（`faceit_rig.json` 内的 199 骨子集）

| 骨 | 父 | DEF | 说明 |
|---|---|---|---|
| `DEF-face` | — | 否 | 面部根，静止 |
| `master_eye.L` / `.R` | `DEF-face` | 否 | 眼球主控（左右镜像） |
| `MCH-eye.L` / `.R` | `master_eye.L/R` | 否 | 中间骨 |
| `DEF_eye.L` / `DEF_eye.R` | `MCH-eye.L/R` | 是 | 眼球变形骨；head 在眼球中心（模板 0.0399, 0.0253, 0.1464） |
| `MCH-eye.L.001` / `.R.001` | `master_eye.L/R` | 否 | 辅助 |
| `MCH-lid.T.L` 及 `.001`–`.003` | `master_eye.L` | 否 | 4 根，head 都在眼球中心，为上睑 4 段骨链的父 |
| `DEF-lid.T.L` 及 `.001`–`.003` | 对应的 `MCH-lid.T.L*` | 是 | **上睑 4 段**（head→tail 沿睑缘：外眦→内眦，L/R 镜像） |
| `MCH-lid.B.L` 及 `.001`–`.003` | `master_eye.L` | 否 | 下睑 4 段的父 |
| `DEF-lid.B.L` 及 `.001`–`.003` | 对应的 `MCH-lid.B.L*` | 是 | **下睑 4 段** |
| `eye.L` / `eye.R` / `eyes` / `MCH-eyes_parent` | meta 顶层 | 否 | 控制层引用，不参与蒙皮 |
| `DEF-brow.B/T.*`（16 根） | — | 是 | **不纳入**本节复刻 |

- 左右命名：`.L` = 角色左 = SHA +X；`.R` = SHA −X（`faceit_rig.json` 模板与 SHA 一致）。
- 命名坑：`bind/bind_operators.py` 的 `is_new_rigify` 分支把眼骨叫 `DEF-eye.L/R`；本仓库资产是旧绑定名 `DEF_eye.L/R`。实现时按实际 rig 判定，不写死两个名字并存。
- 合计：眼区 DEF = 2（眼球）+ 16（上下睑）= 18 根；辅助骨每侧 11 根（`master_eye` 1、`MCH-eye` 2、`MCH-lid.T` 4、`MCH-lid.B` 4），两侧共 22 根。

### 2.2 FaceIt 控制骨（`FaceitControlRig.blend`，66 骨，`ctrl_rig_version=1.7`）

| 控制骨 | 约束/通道 | 基础量程（乘以 `scale_factor` 后生效） | 作用 |
|---|---|---|---|
| `c_eyelid_upper.L` / `.R` | `LIMIT_LOCATION` 仅 Y | `[-1.5, 3.0]` | 正 = 闭眼（Blink），负 = 睁大（Wide） |
| `c_eyelid_lower.L` / `.R` | `LIMIT_LOCATION` 仅 Y | `[-1.0, 1.0]` | 眯眼（Squint） |
| `c_EyeLeft_slider2d` / `c_EyeRight_slider2d` | `LIMIT_LOCATION` XYZ | `X ±2.0, Y ±2.0, Z ±4.0` | 单眼 2D 注视滑块 |
| `c_LookAt2D_slider2d` | `LIMIT_LOCATION` XYZ | `X ±4.0, Y ±4.0, Z ±4.0` | 双眼共同 2D 注视滑块 |
| `c_SwitchLookAt_slider` | `LIMIT_LOCATION` Y | `[0.0, 4.0]` | 0 = lookat 目标模式；4 = 2D 滑块模式 |
| `c_lookat_mch.L` / `.R` | `DAMPED_TRACK` → `c_eye_lookat_target.L/R`（`TRACK_Y`）+ 旋转驱动 | — | 注视方向中间骨 |
| `c_eye_lookat`、`.L/.R`、`c_eye_lookat_target.L/R` | `hide` 驱动 | — | 场景 lookat 目标链 |
| `c_face_main` | — | — | 控制骨根 |
| （旧版 ≤1.3）`c_eye.L` / `.R` | `LOC_X/LOC_Y` | — | **本资产不用**，仅见 `control_rig_drivers_dict` 的基础字典 |

- **量程缩放**：`scale_factor = 72 点地标包围盒三轴均值 / 35.5974`（控制骨网原始 x 尺寸，`control_rig_generate_operators.py:152-154`），生成时把所有 `LIMIT_LOCATION` 的 min/max 乘以它（`:245-254`）。移植时 `s = scale_factor`，下文的 `s` 都指它。
- 滑块值域：所有控制骨只开 Y（或 X/Y），`LIMIT_LOCATION` 其余轴 `use_min/max=False`。

### 2.3 当前运行时（SHA 占位 → 移植后）

| 现行占位 | 移植目标 |
|---|---|
| `eye_l` / `eye_r`（SHA 控制骨，刚性挂眼球部件） | `DEF_eye.L/R`（FaceIt 骨，S3 已摆位），眼球 + `eyes_other` 100% |
| `lid_upper_l` / `lid_upper_r`（单根铰链骨，52°） | 每侧 8 根 `DEF-lid.T.*` / `DEF-lid.B.*` 骨链 |
| `lid_bands` 几何权重带（`loader.rs`） | FaceIt 权重规则/权重（§4.3） |
| 睫毛每顶点 `smoothstep(lid_z ± LASH_BLEND)` 混 `lid_upper↔head` | `faceit_eyelashes` 组 + 16 根 lid 骨清理/平滑扩展（§4.2） |
| `apply_face_controllers`：blink 0..1 → 52°；gaze 2D → ±30°/25°/20° | FaceIt 驱动公式（§3）：闭眼/睁大/眯眼 + 2D/lookat 注视 |
| `morphs/faceit-morphs.json` 52 形只在 blink 工具和导出用 | 眼区 14 槽位接运行时驱动（§5） |

> 运行时骨架接入方式（新增 FaceIt 眼骨子集、是否保留 SHA 占位骨、GLB 导出关节名）待定，见 §6。

## 3. 驱动公式（逐条）

### 3.1 通用模板

- 目标：形态键 `key_blocks["<name>"].value`，`driver.type = SCRIPTED`。
- 最终表达式：`(<expr>) * amp`；`amp` 是控制骨对象自定义属性 `rig["<name>"]`（amplify，默认 1）。
- `var` = 控制骨局部 `location` 指定轴（`LOCAL_SPACE` 的 `LOC_X` / `LOC_Y`）；`wrld` = `c_lookat_mch.L/R` 的 `rotation_euler[0]`（`ROT_X`）或 `[2]`（`ROT_Z`）。
- `range` 模板（`get_driver_from_retarget_dictionary_fixed_slider_range:93-108`，`overwrite_expression=True` 时套用）：
  - `pos` → `max(0, var / max)`
  - `neg` → `max(0, var / min)`（`min` 为负）
  - `all`, `main_dir=1` → `var / max`
  - `all`, `main_dir=-1` → `var / min`
  - `max`/`min` = 该控制骨 `LIMIT_LOCATION` 对应轴的上/下界（已乘 `s`）。
- 眼睑/眉毛驱动全部走这条模板；`eyeLook*` 的 2D 注视驱动在自己字典里有完整表达式，走 `overwrite_expression=False`，见 §3.3。

### 3.2 开合类（eyelids）：6 个眼部键（眉 5 个不纳入）

| 形态键 | 控制骨·通道 | range / dir | 展开公式（乘 `amp`） |
|---|---|---|---|
| `eyeBlinkLeft` | `c_eyelid_upper.L` `LOC_Y` | pos | `max(0, y / 3s)` |
| `eyeWideLeft` | `c_eyelid_upper.L` `LOC_Y` | neg | `max(0, y / (-1.5s))` |
| `eyeSquintLeft` | `c_eyelid_lower.L` `LOC_Y` | all / 1 | `y / 1s` |
| `eyeBlinkRight` | `c_eyelid_upper.R` `LOC_Y` | pos | `max(0, y / 3s)` |
| `eyeWideRight` | `c_eyelid_upper.R` `LOC_Y` | neg | `max(0, y / (-1.5s))` |
| `eyeSquintRight` | `c_eyelid_lower.R` `LOC_Y` | all / 1 | `y / 1s` |

- 眉毛键（`browDownLeft/Right`、`browInnerUp`、`browOuterUpLeft/Right`）属眉区，**不纳入**；`c_brow_inner/outer` 量程 ±1.0、`c_eyebrow_mid` ±2.0 仅记录备查。
- `eyeSquint` 量程含负半轴（all），负值是否会反向形变取决于形态键 `slider_min`（FaceIt 1.6+ 会把 ARKit shape 的 min 设为 -1.0，见 `control_rig_generate_operators.py:99-110`）；移植时按 `clamp` 还是保留负值待定，见 §6。

### 3.3 注视类（`eyeLook*`）：两条互斥路径

**A. 旧控制骨路径（`ctrl_rig_version <= 1.3`，`c_eye.L/R`，仅历史参考）**

| 形态键 | 控制骨·通道 | range | 公式 |
|---|---|---|---|
| `eyeLookDownLeft` / `eyeLookUpLeft` | `c_eye.L` `LOC_Y` | neg / pos | `max(0, y/min_y)` / `max(0, y/max_y)` |
| `eyeLookInLeft` / `eyeLookOutLeft` | `c_eye.L` `LOC_X` | neg / pos | `max(0, x/min_x)` / `max(0, x/max_x)` |
| `eyeLookDownRight` / `eyeLookUpRight` | `c_eye.R` `LOC_Y` | neg / pos | 同上（右骨） |
| `eyeLookInRight` / `eyeLookOutRight` | `c_eye.R` `LOC_X` | **pos / neg** | `max(0, x/max_x)` / `max(0, x/min_x)` |

**B. 当前 2D/lookat 路径（`ctrl_rig_version > 1.3`，`get_eye_2d_driver_dict:177-186`，本资产 `1.7` 走这条）**

| 形态键 | `wrld` 变量 | 表达式（外层再 `* amp`） |
|---|---|---|
| `eyeLookUpLeft` | `c_lookat_mch.L` `ROT_X` | `max(0, min(amp, wrld))` |
| `eyeLookDownLeft` | `c_lookat_mch.L` `ROT_X` | `-min(0, max(-amp, wrld))` |
| `eyeLookInLeft` | `c_lookat_mch.L` `ROT_Z` | `-min(0, max(-amp, wrld))` |
| `eyeLookOutLeft` | `c_lookat_mch.L` `ROT_Z` | `max(0, min(amp, wrld))` |
| `eyeLookUpRight` | `c_lookat_mch.R` `ROT_X` | `max(0, min(amp, wrld))` |
| `eyeLookDownRight` | `c_lookat_mch.R` `ROT_X` | `-min(0, max(-amp, wrld))` |
| `eyeLookInRight` | `c_lookat_mch.R` `ROT_Z` | `max(0, min(amp, wrld))` |
| `eyeLookOutRight` | `c_lookat_mch.R` `ROT_Z` | `-min(0, max(-amp, wrld))` |

- 注意：字典里还给每键建了 `var` 变量（`c_LookAt2D_slider2d` 的 LOC_X/LOC_Y），但表达式**没有引用 `var`**——2D 滑块是通过 `c_lookat_mch` 旋转间接进入的（见 §3.4）。实现时不要误把 `var` 当直接输入。
- `wrld` 为弧度制 `rotation_euler[0]/[2]`；`amp` 默认 1 时表达式退化为 `max(0, min(1, wrld))` 类。

### 3.4 `c_lookat_mch` 旋转与切换（`control_rig_utils.py:171-258`）

设 `LookAt2D = c_LookAt2D_slider2d`（LOC_X/LOC_Y，界限 ±4s），`EyeS = c_EyeLeft_slider2d` 或 `c_EyeRight_slider2d`（±2s），`Switch = c_SwitchLookAt_slider`（Y 0..4s）：

- `c_lookat_mch.<side>.rotation_euler[0]`（X）= `(LookAt2D.LOC_X / 4s + EyeS.LOC_X / 2s) * (1 - Switch.LOC_Y / 4s)`
- `c_lookat_mch.<side>.rotation_euler[2]`（Z）= `(LookAt2D.LOC_Y / 4s + EyeS.LOC_Y / 2s) * (1 - Switch.LOC_Y / 4s)`
- `DAMPED_TRACK`（→ `c_eye_lookat_target.<side>`，`TRACK_Y`）约束 `influence` = `1 - (1 - Switch.LOC_Y / 4s)^2`
- `c_eye_lookat` / `.L` / `.R` 的 `hide` = `round(1 - Switch.LOC_Y / 4s)`

语义：`Switch=0` → 头显世界 lookat 目标，`c_lookat_mch` 由 Damped Track 朝向目标、2D 滑块贡献为 0；`Switch=4` → lookat 链隐藏，2D 滑块（共同 + 单眼）全量控制。前后两模式线性交叉（旋转）× 二次（约束影响）。

### 3.5 与当前滑块值的换算口径

| FaceIt 控制 | 当前 `ControllerValues` | 换算 |
|---|---|---|
| `c_eyelid_upper.L/R` Y ∈ [−1.5s, 3s] | `blink_l/r` ∈ [0,1] | `blink = y / 3s`（0 → 1）；`wide = −y / 1.5s`（负半轴，0 → 1）。两通道需拆开 |
| `c_eyelid_lower.L/R` Y ∈ [−1s, 1s] | 无（缺失） | 需新增 `squint_l/r` ∈ [0,1]（或按 all 保留双向） |
| `c_LookAt2D_slider2d` X/Y ±4s + `c_EyeLeft/Right_slider2d` X/Y ±2s | `gaze_l/r` [yaw,pitch] ∈ [−1,1] | `gaze_yaw = (common_x / 4 + eye_x / 2)`；`gaze_pitch = (...)`；注意 `c_lookat_mch` 输出是 `rotation_euler`（弧度）再进 `eyeLook*` |
| `c_SwitchLookAt_slider` 0..4s | 无（缺失） | 需新增开关（lookat / 2D 模式），若移植 lookat |

## 4. 权重规则

### 4.1 眼球 + eyes_other（刚性 100%）

- 顶点组：`faceit_left_eyeball`、`faceit_right_eyeball`、`faceit_left_eyes_other`、`faceit_right_eyes_other`（`core/faceit_data.py:10`）。
- `bind/bind_operators.py:432-441`：`weight_eyes` 开启时把四组统一覆盖到 `DEF_eye.L`（含 left 字样）/ `DEF_eye.R`（含 right 字样），weight=1（`overwrite_faceit_group`）。
- 眼球支点：`rigging/pivot_manager.py:79-88` 优先 `*_eyeball`，否则 `*_eyes_other`；本项目 `relocate_eye_pivots` 已按眼球包围盒中心复刻，保留。
- 眼部股权重无衰减、无混合：四个组全部 100% 单骨。

### 4.2 睫毛（`faceit_eyelashes`）规则

`bind/bind_operators.py:33-43`（默认值）与 `:422-431`：

1. `clean_eyelashes_weights = True`：对带 `faceit_eyelashes` 组的对象，删除名称包含 `DEF` 且**不在 16 根 lid 骨清单**里的顶点组。
2. `smooth_expand_eyelashes = True`：调用 `smooth_selected_weights(objs, rig, filter_bone_names=16 根 lid 骨, factor=eyelashes_smooth_factor, steps=eyelashes_smooth_steps, expand=eyelashes_smooth_expand)`。
3. 默认参数：`eyelashes_smooth_factor = 0.5`、`eyelashes_smooth_steps = 2`、`eyelashes_smooth_expand = 1.0`。
4. 实际算子（`:554-593`）：Blender `WEIGHT_PAINT` 模式、骨骼选择模式 `'BONE_SELECT'`（仅选中 16 根 lid 骨）、`bpy.ops.object.vertex_group_smooth(group_select_mode='BONE_SELECT', factor=0.5, repeat=2, expand=1.0)`。
5. 16 根 `lid_bones` 清单（`:423`）：
   `DEF-lid.B.L`、`DEF-lid.B.L.001`、`DEF-lid.B.L.002`、`DEF-lid.B.L.003`、
   `DEF-lid.T.L`、`DEF-lid.T.L.001`、`DEF-lid.T.L.002`、`DEF-lid.T.L.003`、
   `DEF-lid.B.R`、`.001`–`.003`、`DEF-lid.T.R`、`.001`–`.003`。

- 语义要点：睫毛没有任何独立动画；闭眼/睁大/眯眼的全部位移来自上述 16 根眼睑骨权重 + 眼睑骨姿态（§3 驱动值 → 骨架姿态；FaceIt 的骨架姿态由控制骨→约束/形态键完成）。移植实现 `vertex_group_smooth` 时要按 Blender 算法（邻接顶点平均 + expand 边界扩散）核对，不能沿用现行 z 轴 `smoothstep`。

### 4.3 眼睑/眼周皮肤

- FaceIt 没有针对眼睑皮肤的专用 `faceit_*` 组规则；来自主网格的自动权重 / 智能权重 / 数据传递，再叠加规则（眉毛另有规则，不在本节）。
- 本项目 `face/faceit_weights.rs` 已用同一通用求解器（反平方距离 + 邻接平滑 + top-4）算过 FaceIt 90 DEF 骨权重，但只用于**离线形态键烘焙**；移植运行时蒙皮时要先核对它和 Blender 自动权重在 16 根 lid 骨上的差异（见 §6）。
- 现行 `loader.rs` 的 `lid_bands`（上睑带）、`lower_weight`（下睑正权给上睑铰链骨）是占位，移植口径下由 FaceIt 眼睑骨链的权重取代。

### 4.4 眉毛（范围外）

- `DEF-brow.B.L/R`（4+4）与 `DEF-brow.T.L/R`（4+4）共 16 根，不并入眼睛复刻。
- 共享皮肤：眼睑权重在眶上缘/眉下缘的溢出由同一套主网格权重自然保留，验收时确认与 FaceIt 同输入下一致即可。

## 5. 形态键槽位（52 形中的眼区 14 槽：0–13）

槽位顺序 = FaceIt ARKit 顺序 = 本项目 sidecar `morphs/faceit-morphs.json` 的 `shapes` 顺序（已核对一致）；运行时 `MorphRuntime` 以 `names` 下标为槽位，`MORPH_WEIGHT_SLOTS = 64`。

| 槽位 | 名称 | FaceIt 表达式帧 | 类别 |
|---|---|---|---|
| 0 | `eyeBlinkLeft` | 10 | 开合（§3.2） |
| 1 | `eyeLookDownLeft` | 20 | 注视（§3.3） |
| 2 | `eyeLookInLeft` | 30 | 注视 |
| 3 | `eyeLookOutLeft` | 40 | 注视 |
| 4 | `eyeLookUpLeft` | 50 | 注视 |
| 5 | `eyeSquintLeft` | 60 | 开合 |
| 6 | `eyeWideLeft` | 70 | 开合 |
| 7 | `eyeBlinkRight` | 80 | 开合 |
| 8 | `eyeLookDownRight` | 90 | 注视 |
| 9 | `eyeLookInRight` | 100 | 注视 |
| 10 | `eyeLookOutRight` | 110 | 注视 |
| 11 | `eyeLookUpRight` | 120 | 注视 |
| 12 | `eyeSquintRight` | 130 | 开合 |
| 13 | `eyeWideRight` | 140 | 开合 |

- 槽位 14–51 为颌/口/鼻/颊/眉/舌，不在本节。
- 当前 sidecar 实测（`blink-export` 样例）：`eyeBlinkLeft` 823 顶点 / max 0.1046；`eyeLook*` 约 1142 顶点 / 0.024–0.025；`eyeSquint` 1414 / 0.0286；`eyeWide` 1225 / 0.0272。**各模型按自身 sidecar 为准**，不得写死。
- 现在的使用点：`viewport-render/src/backend/blink.rs`、`blink_compare.rs`（blink 工具/对照）、`export.rs:207+`（导出 GLB targets；`eyeLook*` 目标当前用 `pose::gaze` 骨旋转烘焙成 delta）。姿势模式的眼睛**不读**这 14 槽。
- 另：`face/eyelid.rs` + `blink_rotation.rs` 已有针对 `eyeBlink`/`eyeLookDown`/`eyeSquint`/`cheekSquint` 的 Rim 接触求解器（烘焙侧校准），属既有资产，不改其口径。

## 6. 可执行清单

### P0 参考冻结（开干前）
- [ ] 用本地 Blender 5.2.3 + FaceIt 2.3.62 对当前模型跑一次参考求值：控制骨定值 → 骨架矩阵 + 52 个 shape key 值 + 顶点位置；至少覆盖 `c_eyelid_upper` 0 / 满、`c_eyelid_lower` 0 / 满、`c_LookAt2D_slider2d` 四角 + 单眼滑块四角、`c_SwitchLookAt_slider` 0/4；存参考 JSON。

### P1 骨架与权重
- [ ] 运行时接入 FaceIt 眼骨子集（`DEF_eye.L/R`、16 根 `DEF-lid.*`、其 MCH 父）到 GPU 蒙皮关节表；替换 SHA `eye_l/r`、`lid_upper_l/r` 占位（是否保留旧名见 §7）。
- [ ] 眼球 + `eyes_other`：按部件/顶点组 100% 绑 `DEF_eye.L/R`（替换 `face/parts/bindings.rs:164` 的 `eye_l/r`）。
- [ ] 眼睑皮肤：用 FaceIt 权重口径替换 `lid_bands` / `lower_weight`。
- [ ] 睫毛：按 `faceit_eyelashes` 组实现“清除非 16 根 lid 骨 DEF 组 + `vertex_group_smooth(factor 0.5, repeat 2, expand 1.0)` 仅 16 骨”；核对 Blender 平滑语义。

### P2 控制与驱动
- [ ] `ControllerValues` 扩展：`blink_l/r`、`wide_l/r`、`squint_l/r`、2D 注视（`c_LookAt2D_slider2d` + 单眼滑块）与 `SwitchLookAt`（若移植 lookat）。
- [ ] 实现 §3.2（闭眼/睁大/眯眼）、§3.3B（`eyeLook*` 8 键）、§3.4（`c_lookat_mch` 与切换）驱动；`amp` 乘子保留。
- [ ] 滑块量程按 `s = mean(72 地标包围盒三轴) / 35.5974` 计算，不写死 1.5/3.0/1.0/±2/±4。
- [ ] 驱动不再直接写死骨角（52°、±30°、25°/20°）。

### P3 形态键
- [ ] 眼区 14 个可动槽位（0–13）接运行时权重驱动，沿用 `MorphRuntime` CSR（64 槽）。
- [ ] 导出层：重做 `eyeLook*` 目标，不再依赖 `pose::gaze` 近似；避免与眼球骨旋转双计。

### P4 验收
- [ ] 同模型、同输入与 FaceIt 参考逐顶点/逐 key 数值对照（多档，max/P95），并出截图。
- [ ] 跨模型（`role-1_export`、`nren-12_preview`）。
- [ ] 回归：不改变已有嘴型/牙齿/舌头的冻结资产与签名链。

## 7. 未决项（需确认）

1. 注视是否同时移植 **lookat 目标模式**（`c_eye_lookat` 链 + Damped Track）还是只做 **2D 滑块模式**；FaceIt 默认 `Switch=0`（目标模式），2D 是备用。
2. 运行时骨架接入：`DEF_eye` / `DEF-lid.*` 入运行时后，SHA 的 `eye_l/r`、`lid_upper_l/r` 是退役还是保留兼容；GLB 导出关节名是否允许变化。
3. 眼睑权重来源：直接用本项目 `faceit_weights.rs` 离线权重，还是重新按 Blender 自动权重采样（二者在 16 根 lid 骨上的差异未核过）。
4. `eyeSquint` 的负半轴（`all` 量程）是否 clamp 到 0；FaceIt 把 ARKit shape 的 `slider_min` 设为 −1，负值会反向形变。
5. 旧绑定名（`DEF_eye.L`）与新 rigify 名（`DEF-eye.L`）的判定条件，按实际 rig 资产为准。
6. `s` 的 72 点尺寸均值：FaceIt 用 `facial_landmarks` 网格（平面遮罩）三轴 dimensions 均值；本项目 sidecar 是 3D 表面点，“三轴包围盒均值”是否等价需在参考求值里对一遍。
