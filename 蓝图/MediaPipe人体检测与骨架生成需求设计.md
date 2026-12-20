# MediaPipe 人体检测与骨架生成需求设计

> **蓝图状态（2026-12-19）：** 本文为**未完成方案**，需求与设计已确认（见 §11 决策记录）。S0–S5 代码已实现（模块 `src/pose_detect/` + `src/app/auto_detect.rs`），命令行 `--detect-pose` / `--auto-detect` / `--auto-detect-face` 可无头验证；视口实机验收与 S6（规范修订）待完成。整体完成状态以 [STATUS.md](../STATUS.md) 为准。
>
> **一句话目标：** 导入的模型不保证是 T-Pose（可能是 A-Pose 或其他静立姿势），改用 MediaPipe 检测真实人体关节 → 深度回投影成 SHA 空间候选点 → 人工确认 → 生成**正确的身体骨架**；脸部沿用同一套"检测 → 标注 → 骨架"思路，把已有的 FaceIt 链路搬进视口。

## 1. 为什么要改

现在的身体骨架候选是**几何比例猜出来的**：`rig::landmarks::propose_t_pose_landmarks` 按 T-Pose 归一化比例摆点，横向位置靠包围盒宽度切，深度靠身体网格截面采样（`crates/model-core/src/rig/landmarks.rs`）。这套比例**只对接近 T-Pose 的模型成立**：A-Pose 模型的肘/腕实际更低更靠下，按 T-Pose 比例给出的候选会落在手臂外面。

规范里也写死了这一点（`规范/SHA-V1-骨架约定.md` §4）：V1 只支持中性 T-Pose，A-Pose 输入"先报告姿态不匹配，不猜测并自动摆正"。本方案就是解除这条限制——但**不是靠猜**，而是靠检测。

## 2. 现状盘点（已核实）

### 已有、应当复用

| 能力 | 位置 | 说明 |
|---|---|---|
| MediaPipe Pose FFI（完整） | `prototype/motion_capture/src/ffi.rs` | v0.10.35 ABI 绑定，pose/face/hand 三套齐全，带 compile-time assert。**本仓库已有可用实现，不必重写** |
| Pose 模型文件 | `prototype/motion_capture/runtime/models/pose_landmarker_lite.task` | 复制一份进本项目 `runtime/models/` 即可 |
| DLL 导出 | `runtime/mediapipe/libmediapipe.dll` | 实测导出 `MpPoseLandmarkerCreate` / `MpPoseLandmarkerDetectForVideo` / `MpPoseLandmarkerClose`；**没有** `MpPoseLandmarkerDetectForImage` → 必须用 **VIDEO 模式 + 单调时间戳**（motion_capture 已这么用） |
| 深度回投影 | `src/face/annotate.rs` 的 `backproject` | 1→2→4→8 px 递增搜索取最前表面，已在脸上实测通过（轮廓点不会掉进颅骨里） |
| 离屏渲染 | `src/face/shot.rs` | 用视口自己的 WGPU 管线出图 + 深度 + 相机矩阵，支持 `frame_center` / `frame_radius` / `yaw` / `pitch` → 改成全身取景即可复用 |
| 手部检测 | `src/hand/landmarker.rs` | 自己手写的 v0.10.35 hand 绑定（`mediapipe` crate 缺 hand） |
| 面部检测链路 | `src/face/annotate.rs` → `faceit_landmarks` → `rig_fit` → `faceit_weights` → `pose_bake` | **已跑通**，但只有 CLI 入口（`--faceit-landmarks` / `--faceit-rig` / `--faceit-bake`），视口里点不到 |
| 标注抽屉 | `src/app/annotations.rs` + `src/ui/annotation_window.rs` | 身体/面部点选、拖拽（身体平面+滚轮深度、面部皮肤吸附）、重置/丢弃、保存后全链重算 |
| 重算链 | `src/regen.rs::save_and_rebuild` | 保存标注 → 身体骨架+权重、面部 rig+权重+姿态表+形键 全链重算 |

### 缺口

1. **身体没有检测**：`--rough-scan` 只保存几何比例候选并启动手/脸检测（`src/cli.rs`），身体仍靠比例。
2. **没有姿态自检**：导入时不知道模型是 T 还是 A，没有"姿态不匹配"的报告。
3. **面部链路只能在 CLI 跑**，用户要在视口里手动敲命令。
4. 身体侧 car 字段里的 `source` 写死 `"geometry_t_pose"`（`crates/model-core/src/loader.rs`），无法区分来源。

## 3. 总体链路

```
导入 GLB
  └─ 离屏渲染：正面全身图（深度 + 相机矩阵）
      └─ MediaPipe PoseLandmarker（VIDEO 模式）→ 33 个 image-space landmark + 33 个 world landmark（米）
          └─ 深度回投影 → SHA 空间 3D 候选点
              └─ 映射到 SHA 26 个必需地标（中轴点插值补齐）
                  └─ 写入 body-landmarks.json（source = mediapipe_pose，confirmed = false）
                      └─ 视口标注抽屉：人工确认 / 拖拽 / 补点
                          └─ 保存 → regen::save_and_rebuild → 60 骨骨架 + 权重 → 姿态探针
```

脸部是同一套骨架的"脸部分支"，只是检测器换成 FaceLandmarker、映射换成 FaceIt 72 语义地标。

## 4. 身体检测设计

### 4.1 新增模块 `src/pose_detect/`

对齐现有 `src/face/` 的结构。**不叫 `src/pose/`**：crate 根已有 `pub use model_core::rig::pose;`（骨架姿态模块），同名会冲突。

| 文件 | 职责 |
|---|---|
| `src/pose_detect/shot.rs` | 全身离屏取景：正面、留边、分辨率、只画身体主体部件；复用 `face/shot.rs` 的管线 |
| `src/pose_detect/detect.rs` | PoseLandmarker 封装：VIDEO 模式 + 单调时间戳，输出 33 landmark（image + world + visibility） |
| `src/pose_detect/backproject.rs` | image-space landmark → SHA 空间 3D；复用 `face/annotate.rs` 的深度搜索策略 |
| `src/pose_detect/mapping.rs` | MediaPipe pose 索引 → SHA 地标 id 的映射表与中轴点构造 |
| `src/pose_detect/sanity.rs` | 人体合理性校验（见 4.5） |

### 4.2 坐标与深度策略

- **绝对位置以深度回投影为准**：MediaPipe 的 image-space 落点 + 本工程深度缓冲 = 真实表面点，与脸部已验证的做法一致。
- **MediaPipe world landmark 只作交叉校验**：它是"髋中心为原点、米制、以图像 y 为下"的先验姿态，尺度与本模型无关，只能用来判断骨段相对长度与前后关系。
- **关节中心点**：髋、肘、肩这类关节不在体表上。回投影命中的是体表，因此在候选点上沿体表法线**向内收缩**一小段（比例由局部体宽推出），或直接取该处前后左右邻近表面点的中位数。具体数值按实机调，不写死常量。

### 4.3 MediaPipe Pose 33 点 → SHA 26 地标

MediaPipe Pose 索引（官方定义，`left_*` = 被摄者左）：11/12 肩、13/14 肘、15/16 腕、17/18 小指、19/20 食指、21/22 拇指、23/24 髋、25/26 膝、27/28 踝、29/30 脚跟、31/32 脚尖、0 鼻、9/10 嘴角、7/8 耳。

| SHA 地标 | 来源 | 说明 |
|---|---|---|
| `shoulder_l/r` | 11/12 | 直接映射 |
| `elbow_l/r` | 13/14 | 直接映射 |
| `wrist_l/r` | 15/16 | 直接映射 |
| `hand_tip_l/r` | 17/18 与 19/20 | 食指与小鱼指点位的中点 |
| `hip_l/r` | 23/24 | 直接映射 |
| `knee_l/r` | 25/26 | 直接映射 |
| `ankle_l/r` | 27/28 | 直接映射 |
| `toe_l/r` | 31/32 | 脚尖索引 |
| `pelvis` | 23/24 中点 | |
| `spine_01` / `spine_02` / `chest` | 髋中点→肩中点按比例插值 | 比例待实机标定，先用 0.25 / 0.5 / 0.8 |
| `neck` | 肩中点→鼻点插值 | |
| `head` | 鼻点 + 头顶方向偏移 | 头顶高度从渲染图的头部剪影或面部地标推 |
| `root` | 双踝中点的地面投影 | 与现有约定一致：两脚之间地面上的非变形控制点 |
| `jaw` / `eye_l` / `eye_r` | **面部检测补齐** | Pose 没有下颌/眼，由 FaceLandmarker 结果填 |

> **左右必须实机校验一次并写死结论。** 正面取景时角色左（SHA +X）落在图像右侧，Pose 的 `left_*` 语义是"被摄者左"，因此映射方向为 MP left → SHA +X。但 MediaPipe 的 Face canonical mesh 存在已知的 X 镜像（现有 `src/face/annotate.rs` 已实测并对调了虹膜/眼环/眉索引），两个检测器的左右语义**不保证一致**。身体链路必须拿基准角色实跑一次确认，并把结论写进代码注释——不能靠推理代替实测。

### 4.4 姿态判定

检测结果同时给出**姿态类别**：由肩/肘/腕的高度与横向位置判断是 T-Pose（肘腕接近肩高）还是 A-Pose（肘腕低于肩）。
- T-Pose → 沿用现有行为（骨名、层级、权重规则全不变）。
- A-Pose → 骨架按检测出的实际姿势生成（bind pose = 模型实际姿势）。规范 §4 的"只支持 T-Pose"条款需要相应修订，**骨名与父子契约不变**。
- 其他静立姿势（手垂、叉腰）→ 同样按实际姿势生成，但必须过 4.5 的合理性校验；校验不过就报告"姿态不匹配，请人工标注"。

### 4.5 合理性校验（拒绝坏结果）

MediaPipe 的先验是"真实人体"，对二次元/风格化角色会误检（把裙摆当腿、把头发当头）。自动候选必须过这些检查，否则**整组拒绝**并保留原候选：

1. 肢体长度比例：上臂/前臂/大腿/小腿在合理区间（按世界 landmark 相对长度比）。
2. 骨架顺序单调：肩→肘→腕、髋→膝→踝在空间中不折返。
3. 左右对称一致性：两侧对应骨段长度差在容差内。
4. 轮廓贴合：回投影点必须落在体表附近（沿法线距离 ≤ 阈值），落空说明检测框错位。
5. 可见度门槛：visibility 低于阈值的点标为低置信度，交人工，不静默填值。

任一项不过 → 报"检测结果不可信"，提示改用人工标注，**不写入 sidecar**。

## 5. 脸部设计

脸部**不重做**，只做两件事：

1. **搬进视口**：新增「自动识别（面部）」按钮，串起已有的 `face_annotate` → `faceit_landmarks::map` → `rig_fit::place` → `faceit_weights` → `pose_bake`，产物与 CLI 完全一致（同样的 sidecar：`_faceit_landmarks.json` / `_faceit_rig.json` / `_faceit_weights.json` / `_faceit_pose_reanchored.json` / `_faceit_morphs.json`）。
2. **左/中轴点回填身体候选**：面部检测顺带给出下颌与两眼枢轴，正好补上 4.3 缺的 `jaw` / `eye_l` / `eye_r`，让身体与脸共用一套关节定义。

结果同样进标注抽屉人工确认，再走 `regen::save_and_rebuild` 全链重算。

## 6. 启动时的自动流程（D2）

### 6.1 触发时机

模型加载成功之后（视口启动加载内置角色、或在视口里打开另一个 GLB），**自动**跑一遍识别，不等用户点按钮：

```
模型加载完成
  └─ 探测：GLB 是否自带骨骼？
      ├─ 自带骨骼 → 报告"该模型自带 N 根骨"，默认仍走本工程识别流程（见 6.2），由用户决定是否改用导入骨骼
      └─ 无骨骼   → 直接进入识别流程
          └─ 后台线程执行，UI 不卡
              ├─ 阶段 1  全身取景（离屏渲染 + 深度）
              ├─ 阶段 2  Pose 检测（MediaPipe，VIDEO 模式）
              ├─ 阶段 3  回投影 + 映射 + 合理性校验 → 26 个身体候选点
              ├─ 阶段 4  头部取景 → Face 检测 → FaceIt 72 地标
              ├─ 阶段 5  面部骨网摆位 + 权重 + 姿态表
              ├─ 阶段 6  形态键烘焙（52 形）
              └─ 阶段 7  重建骨架与权重，写 sidecar
```

### 6.2 自带骨骼怎么处理

当前导入器**不读 GLB 自带骨骼**：`loader.rs` 没有解析 glTF 的 `skins`，永远自己生成草稿骨架和权重（`规范/SHA-V1-骨架约定.md` §1 记录"原模型无 Armature 和主体权重"是既有前提）。

本方案新增探测：解析 glTF JSON 块里的 `skins` 数组。探测到自带骨骼时**不自动接管**，而是：

- 在场景面板列出"导入骨骼（N 根）"并提示"与本工程 SHA 60 骨命名不同，未自动采用"；
- 默认仍按识别流程生成 SHA 骨架，保证下游契约一致（导出、姿态探针、FaceIt 全部按 SHA 走）；
- 后续若要支持"直接用导入骨骼"，单独立项——那会牵动骨名映射契约，不塞进本次范围。

### 6.3 进度显示

落点是**底部状态栏右端**（`ui/panels.rs::status_bar` 现有 `model_note` 位置），加一项独立的进度元素：

| 阶段 | 显示 |
|---|---|
| 1 | `识别中 1/7 · 全身取景`
| 2 | `识别中 2/7 · 人体检测`
| 3 | `识别中 3/7 · 关节回投影`
| 4 | `识别中 4/7 · 面部检测`
| 5 | `识别中 5/7 · 面部骨网`
| 6 | `识别中 6/7 · 形态键烘焙`
| 7 | `识别中 7/7 · 重建骨架与权重` |

完成给一行结论（例：`识别完成 · 身体 60 骨 / 面部 199 骨 / 52 形键`），失败给一行原因（例：`未检测到人体，请用标注抽屉手动标注`）。进度经 mpsc 通道回报 UI 线程，**不复用** `RenderCommand`（那是给渲染线程的），参考 `src/app/model_open.rs` 的 `ModelOpenEvent` 模式。

### 6.4 取景设备

离屏取景用 `src/face/shot.rs` 同款做法：后台线程自建一个 `GpuRenderer::new_with_size`（独立 WGPU device），一次建好、连拍全身与头部两帧。不去抢视口渲染线程的 device——渲染线程在跑交互帧，抢 device 会引入同步风险。

代价是多一次 device 创建（几百毫秒），换来主线程完全不卡。

## 7. 数据契约变更

| 文件 | 变更 |
|---|---|
| `<stem>.body-landmarks.json` | `source` 取值新增 `mediapipe_pose`（现为 `geometry_t_pose`）；新增可选字段 `visibility`（检测可见度）与 `view`（取景朝向），用于回溯"这组点是怎么来的" |
| `rig::landmarks::LandmarkCandidate` | 新增 `source` 字段；`auto_position` 语义不变（仍是"恢复自动值"的基线） |
| `<stem>_faceit_landmarks.json` | 格式不变（FaceIt 72 语义点已有版本化文档） |

**覆盖策略（已确认）**：这里说的"手工拖过的点"不是动作，指的是标注抽屉里那 26 个身体候选点（肩/肘/腕/髋/膝/踝…）。检测偶尔会偏，用户可以把它拖正；拖过的点在数据里记为 `edited=true`。

重新识别会用新检测结果重填这些点。已定：**手工拉正过的点不被新结果盖掉**，只刷新没动过的点——重复识别不白干。实现上就是把 `edited=true` 的点原样跳过。

## 8. 实施切片

| 切片 | 内容 | 产出 |
|---|---|---|
| S0 ✅ | 资源与 FFI：复制 `pose_landmarker_lite.task`；在本项目内新写 `src/pose_detect/mediapipe_ffi.rs`（v0.10.35 ABI，带 compile-time assert，不动 motion_capture） | 本项目能跑通一次 pose 检测 |
| S1 | `src/pose/shot.rs` 全身离屏取景 + `detect.rs` 检测，命令行 `--detect-pose` 先验证 | 正面图 + 33 点 JSON |
| S2 ✅ | `backproject.rs` + `mapping.rs` + `sanity.rs`，产出 SHA 候选点（含中轴插值与 root 落地） | `--detect-pose` 写出 body sidecar（**未做**：sidecar 落盘与「保留人工点」策略在 S3 一起做） |
| S3 | 视口入口：「自动识别（身体）」按钮 → 写入候选 → 标注抽屉高亮低置信度点 | 视口内可一键识别 |
| S4 ✅ | 面部链路搬进视口：`regen::rebuild_face_chain` 从 `save_and_rebuild` 抽成公共函数，视口按钮与命令行共用；产物与 CLI 一致（72 地标 → 199 骨 rig → 90 DEF 骨权重 → 52 形键）。jaw/eye 回填身体候选仍待做 |
| S5 | 加载后自动流程：`skins` 探测 → 无骨骼则自动识别 → 阶段进度回报 UI（状态栏右端） | 打开任意 GLB 自动出骨架 |
| S6 | 规范修订：§4 参考姿势条款；STATUS.md / TODO 更新 | 文档闭环 |

## 9. 验收标准

1. **A-Pose 模型**：导入 → 自动识别 → 确认 → 生成 60 骨骨架；肩/肘/腕落在实际手臂上（对比渲染图目视 + `--check` 姿态探针通过）。
2. **T-Pose 基准角色不回退**：现有 60 骨、28/28 姿态探针、`--check` 断言仍全过；产出的骨架与当前版本在容差内一致。
3. **检测失败有话说**：风格化角色检不出人体时，界面明确报"未检测到人体，请手动标注"，sidecar 不被写坏，已有的手工标注不丢。
4. **可重复**：同一模型同一算法版本重复识别，候选点稳定（抖动在容差内）。
5. **脸部不回归**：基准角色 FaceIt 链路仍产出 199 骨 rig + 90 DEF 骨权重 + 52 形键（`tongueOut` 仍为空是已知项，不在本次范围）。
6. **重新识别不抹人工点**：手工拖过的点重新识别后仍在原位。
7. **加载即自动**：打开一个无骨骼的 A-Pose GLB，UI 不卡，状态栏右端依次显示 7 个阶段，最终给出结论行；换成自带 `skins` 的 GLB 时报告"自带 N 根骨，未自动采用"。
8. **失败不破坏**：检测失败时状态栏给出原因，已存在的 body sidecar 与手工标注原样保留。

## 10. 风险

| 风险 | 应对 |
|---|---|
| 风格化角色 MediaPipe 检不出或误检 | 合理性校验 + 明确降级到人工标注，不静默出坏结果 |
| DLL 无 `DetectForImage` | 用 VIDEO 模式 + 单调时间戳（与 motion_capture 一致） |
| 左右语义在 Pose / Face 两套检测器间不一致 | 实机各校验一次，结论写进代码注释 |
| 单视角遮挡（手举过头、交叉腿） | 低可见度点不填值，交给人工 |
| 关节中心不是体表点 | 法线内缩 / 邻域中位数，数值实机标定 |
| 改 `规范/` 的冻结契约 | 只改"支持的绑定姿势"条款，骨名与父子关系不动，并写明版本 |

## 11. 决策记录（已确认）

| # | 决策 | 说明 |
|---|---|---|
| D1 | MediaPipe Pose 的 FFI 绑定**在本项目内新写一份**，不动 `motion_capture` | 沿用本项目已有做法（`src/hand/landmarker.rs` 自己绑 hand）；跨界风险最小，代价是两份 ABI 绑定并存，后续若要统一再走[代码重构方案](代码重构方案.md) |
| D2 | 触发入口 = **视口内按钮 + 加载 GLB 时自动执行** | 见 §6：加载完成后先探测模型是否自带骨骼，没有就自动跑识别，底部状态栏右端显示分阶段进度 |
| D3 | 重新识别时**保留用户手工拖过的点**，只刷新未编辑点的 `auto_position` 与置信度 | 见 §7。重复识别不抹掉人工劳动 |

## 12. 待确认项

只有一条：**重新识别时，用户在标注抽屉里手工拖过的关节点，要不要被新检测结果覆盖。**

这不是"动作修改"——指的是标注抽屉里那 26 个身体候选点（肩/肘/腕/髋/膝/踝等）。检测偶尔会偏，用户可以拖动把它拉正，这个"拉正过的点"就是人工点。

- 方案甲（建议）：**保留人工点**，只刷新没动过的点。重复识别不白干。
- 方案乙：全部覆盖。识别结果始终是唯一真相，人工改动会被清掉。
