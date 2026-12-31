# 项目功能状态（唯一事实源）

## 2027-01-01 · ARP 左手 75% 与左脚 50% 交替操作对照

- nren 30 骨、Petite 68 骨和 Petite 30 骨各 8 帧。原版依次移动左手、归零位置、移动左脚、归零位置，再回到两个控制器分别复位长度。左手保持 75%，左脚保持 50%。Studio 在同一连续姿态中复验两处的控制目标、长度和影响值。MCP 核对采样轨迹。
- 身体和已选 Auto 挂件的 Vulkan LBS / DQ 均通过逐顶点 0.1 mm 门槛，三组峰差分别为 0.027760、0.008372、0.004842 mm。见各联合工程 `motion-alternate-ik/controls.txt`、`gpu-r2.log`。首跑编译漏导入 `Context`，补齐后通过。此轮验证求解和挂件，指定档位的实窗往返截图仍待稳定前台。

## 2027-01-01 · ARP 当前工作树双库与双角色回归

- `workspace/tests/arp-current-libs-r1` 的默认双库 415 项通过、88 项默认忽略、0 失败。另跑双角色各 239 帧 CPU LBS，nren / Petite 峰差 0.082962 / 0.045815 mm。MCP 核对两份 Blender 5.2.3 LTS 原版输入摘要及各 239 个原版顶点文件。Vulkan DQ 复用 `arp-resume-current-239` 的矩阵包，当前渲染库峰差 0.082715 / 0.045677 mm。均通过 0.1 mm。
- 指定手 75% / 脚 50% 的实窗往返改成同批操作后，仍在首次物理点击前触发前台守卫。隔离窗口已关闭。较早的 37.6% / 75% 档位记忆证据继续保留，指定组合待稳定前台复验。

## 2027-01-01 · Petite 左脚纯 IK 远距离拖动补验

- `workspace/tests/arp-ik-foot-reach-menu` 在纯 IK、自动拉伸 50% 下用实际鼠标竖拖 178 px，脚控制柄的窄区域上缘从 y=668 移至 y=846。切换 0%、100% 时，远端控制框像素边界均为 x=799–827、y=846–884，视口蒙皮像素出现差异。回到 50% 按 Alt+G，控制柄回到原位置并保留 50%。见 `foot-pixels.log`、各档截图及放大读数。
- 手脚 75% / 50% 往返的独立取证两次触发前台守卫，中止并关闭隔离窗口。两次都在左手已选中、首次尝试写入 75% 时失败，未取得成对截图。后续使用稳定前台重新核验，该项保留待验。

## 2027-01-01 · Petite 纯 IK 实窗远距离拖动

- `workspace/tests/arp-ik-reach-live-r1` 截图确认左手 0/25/50/75/100% 五档。首轮拖动取点遇到窗口尺寸变化，未得到有效远端对照。第二轮 `arp-ik-reach-live-r2` 按当前截图重新取点，纯 IK 左手实际横拖 234 px，控制柄边界从 x=868–903 到 x=1102–1137。原地切 75%、0%、100% 时边界一致，0% 与 100% 的视口变形有差异。Alt+G 后控制柄恢复 x=868–903，仍显示 75%。见 `pixel-check.log`、`reach0.png`、`reach100.png`、`reset.png`。
- 第二轮全部复位后，重新选择的手脚均显示 0%。`stretch-core.log` 的 `arp_stretch_on_loaded_character` 通过。切换阶段使用固定坐标，未得到手 75% 与脚 50% 往返的可靠成对截图，且尚无纯 IK 脚同样的远距离落点证据。此两项保留待验。

## 2027-01-01 · ARP 混合档 FK 长度与脚趾对 Auto 挂件的影响

- nren 30 骨、Petite 68 骨及 Petite 30 骨的 `motion-blend-fk-edit` 各 16 帧。Blender 5.2.3 LTS / ARP 3.78.46 与 Studio 在 50% 档分别写左右脚长度 0.94 / 1.19 和脚趾 XYZ，在 75% 档仅归零 FK 脚趾，随后经过纯 FK、纯 IK 和混合档，保留 IK 脚掌、脚趾和整体变换。MCP 核对采样的控制通道。Studio 使用面板相同的写入入口，核对混合比例和往返保留值。
- 三组共 48 帧的身体及已选 Auto 挂件全部通过 Vulkan 逐点对照。nren、Petite 68 骨及 Petite 30 骨的双模式峰差分别为 0.027262、0.009137、0.005455 mm，门槛 0.1 mm。相较未编辑的基线，原版挂件顶点变化峰值约 92.687、7.699、9.461 mm，确认采样覆盖实际挂件变形。Petite 68 骨的旧采样也通过。记录在各 `motion-blend-fk-edit/gpu.log` 及 Petite 68 骨的 `oracle-delta.log`、`legacy-gpu.log`。

## 2027-01-01 · ARP 近伸直膝盖的求解输入与迭代取证

- `workspace/tests/arp-hinge-input-r1` 采集近伸直 14 个脚样本在首轮极向补偿前的无拉伸 IK 输入。Blender MCP 核实采集前后的 28 帧输出矩阵与极向点逐项相同。大腿三轴自由，小腿锁 X/Y，两段不限角、刚度为 0。用实测骨段替代静止骨段后，膝点峰差仍为 0.548 mm，末端峰差 0.150 mm。首跑误用了骨表文件，摘要校验终止，改用同源 `poses.json` 后诊断完成。
- `workspace/tests/arp-hinge-input-12` 只将原版腿部无拉伸 IK 迭代上限由 500 降至 12。nren 右脚第 5 帧的膝点差增至 10.757 mm。两次诊断后暂停该难点。后续逐步对照原版 pole 初始旋转、三轴根段更新及 SDLS 停止条件。Studio 运行时及 0.1 mm 门槛无改动，11/28 帧超差继续登记。

## 2027-01-01 · Petite 空工程挂件与分类确认对照

- `workspace/tests/arp-petite-confirmation-matrix-r1` 使用同一 GLB、当前 Studio 和五个隔离工程。仅加既有 Auto SHARP 7 方案后，头发与 11 个衣裤材质块已实际绑定，挂件方案通过，原 17 个分类阻塞仍在。仅加既有手工分类，眉毛、睫毛、牙的 3 个阻塞消失，挂件方案为 skip。两者同时加载仍有 14 个阻塞。再换用既有标注后，双眼的 2 个阻塞消失，剩下头发和 11 个衣裤材质块。各组权重槽、`head.x` 姿态通过，分类总门槛均返回退出码 1。证据见 `results.json` 与各组 `binding.log`。
- 同一新检测标注的 `plan-only` 用当前 Vulkan 回读通过，154 组姿态、611,777 个带权重点，峰值漂移 0.000839 mm。该测试覆盖 Studio 运行时回读；原版逐点一致性使用既有联合采样单独证明。生产工程无写入，分类仍需按既有确认流程处理。
- 真实断网仍待验。本机 Windows Sandbox 功能查询需要管理员权限，`wsl --list --quiet` 未列出发行版。已有 AppContainer 空程序和 Studio 退出 5 的记录继续保留，本轮未变更主机网络。

## 2027-01-01 · nren 手脚混合档实窗补验

- `workspace/tests/arp-nren-live-menu-r1` 加载隔离的 nren 68 骨工程，从菜单进入姿态模式。左手和左脚均在 FK 48.9%、IK 自动拉伸 75% 下用实际鼠标竖直拖动 40 px，再按 Alt+G。手控制柄上缘 y=435 → 395 → 435，脚 y=760 → 721 → 760。两个通道的比例和自动拉伸值保持，IK 0%、FK 100% 与混合档往返通过。
- 左手 FK 长度修改后切回混合档保留。左脚在混合档修改 FK 长度和脚趾三轴，切过 IK 再回到 FK 时保留，独立归零脚趾后长度仍为 0.959。截图坐标及通道像素复核见 `pixel-check.log`。本次实窗覆盖 nren 左手、左脚。

## 2027-01-01 · ARP 混合档现场修改 FK 通道

- `workspace/tests/arp-fk-mixed-edit-r2` 用 Blender 5.2.3 LTS / ARP 3.78.46 对照 nren、Petite。先在 FK 100% 写初始值，在 50% 直接修改左右手脚长度至 0.94 / 1.19，并修改双脚脚趾 XYZ。随后在 75% 独立归零脚趾，切回 IK。保留缩放、滚脚、自动拉伸、重心移动与全局转身组合。Studio 使用面板的 FK 修改入口，逐档核对 IK 目标、骨骼及顶点。
- 双角色各 24 帧通过 CPU 骨骼及线性蒙皮，Vulkan LBS / DQ 峰差分别为 nren 0.040222 / 0.039883 mm、Petite 0.005015 / 0.004936 mm，均通过 0.1 mm。`source.log` 核对输入与 SHARP 8 原版权重摘要。首轮采样把切回 IK 时仍保存的 FK 控制骨也拿来断言矩阵完全相等，次轮改为单独核对 IK 目标，并保留原版回程全部矩阵及逐点门槛。旧 24 帧采样兼容通过，见 `legacy-capture.log`。

## 2027-01-01 · ARP FK 长度与脚趾面板

- Studio FK 面板接入手脚独立长度以及脚趾局部 XYZ 与归零。Blender 5.2.3 LTS 读取 ARP 3.78.46 的 `human.blend`，手 FK 长度范围 0.5–4.0，脚 FK 长度范围 0.1–4.0，默认 1.0。左右 FK 脚趾均使用 XYZ、三轴解锁。Studio 以相同长度范围显示，脚趾沿用姿态面板的角度滑条交互。
- `cargo check --locked -p studio` 和 `cargo build --locked -p studio` 通过。复用 `limb-blend-cog-turn` 原版数据，nren、Petite 各 24 帧通过 FK 长度与脚趾输入、切档、骨骼和线性蒙皮同源对照，见 `workspace/tests/arp-fk-channels-panel-r1`。
- `workspace/tests/arp-fk-panel-petite-r1` 用实际鼠标操作核验 FK 100%、48.9% 混合、IK 往返、左右脚长度独立，以及 FK 脚趾三轴和归零。左手最小值 0.500，右脚最小值 0.100。左脚三轴切回 FK 时保持，归零后长度保留 0.959。截图像素复核见 `pixel-check.log`。本次实窗用 Petite，nren 实窗仍待验。索引更新完成，索引检查仍报告既有测试依赖目录的脚本落位违规。

## 2027-01-01 · ARP 混合档重心与全局转身组合

- `limb-blend-cog-turn` 对照 Blender 5.2.3 LTS / ARP 3.78.46，重心移动和旋转叠加全局转身、0.8 / 1.15 倍缩放、部分自动拉伸及滚脚脚趾。MCP 核实两角色各 12 个中间档的原版 IK 目标相对仅按全局角度转动的参考点峰差 2.541e-7 m。Studio 两角色各 24 帧控制点、骨骼和两种 Vulkan 蒙皮均通过。顶点峰差 nren 0.040223 mm、Petite 0.005018 mm。证据为两角色该目录下 `native.log`、`cpu.log` 和 `gpu.log`。

## 2027-01-01 · ARP 重心动作叠加滚脚与缩放

- `limb-blend-cog-scale` 在重心移动与旋转、四肢连续混合上叠加左侧 0.8、右侧 1.15 倍全局缩放，脚部另有滚脚、侧倾及 IK/FK 脚趾。Blender MCP 核对两角色的原版 IK 目标保持固定。Studio 骨轴、控制点和两种蒙皮共 48 帧通过，Vulkan 顶点峰差 nren 0.040223 mm、Petite 0.005016 mm。Petite 首次回放早于原版采样结束，待采样完成后 `cpu-r2.log`、`gpu.log` 通过。

## 2027-01-01 · ARP 混合档重心移动与旋转

- `limb-blend-cog` 采样在 25%、50%、75% 混合档改变 `c_root_master.x` 的垂直位移与绕竖轴旋转，含 IK 长度 0.85、自动拉伸 37.5%、FK 长度 1.12。原版两角色四肢的 IK 控制点坐标在各中间档保持不动。Studio 按相同动作顺序回放，逐帧对照控制点、变形骨、CPU 线性及 Vulkan 两种蒙皮。
- nren、Petite 各 24 帧全通过，GPU 模型空间峰差分别为 0.035118 / 0.004007 mm。日志 `workspace/tests/arp10-replay-r2` 两角色 `limb-blend-cog/cpu.log` 与 `gpu.log`。覆盖单位全局缩放下的重心混合动作。

## 2027-01-01 · ARP 挂件混合档与滚脚组合

- `motion-blend-foot` 原版同输入采样覆盖 nren、Petite 68 骨及 Petite 30 骨，共 48 帧。组合动作包括 25%、50%、75% 混合档、IK 脚趾、脚掌滚动和侧倾、转身与整体缩放。Blender MCP 核对 5.2.3 LTS / ARP 3.78.46 和输入比例。
- Studio 走面板的 IK 编辑和混合入口。首次测试在离开 100% FK 时先编辑 IK，触发预期拒绝，随后将该帧顺序改为先切回 IK 再清脚掌和脚趾。`gpu-r2.log` 中三组身体及 Auto 挂件的 Vulkan 线性和保持体积均通过 0.1 mm，峰差分别为 0.027262 / 0.009138 / 0.005501 mm。

## 2027-01-01 · ARP 当前求解器至 GPU 的 239 帧回归

- `workspace/tests/arp-resume-current-239` 从当前 Studio 代码重新生成 nren、Petite 各 239 帧的关节矩阵、轴和权重行，逐顶点对照既有同源原版输出。CPU 线性峰差 0.082963 / 0.045815 mm，Vulkan 保持体积峰差 0.082715 / 0.045678 mm，均通过 0.1 mm。Petite 首次采集误继承前一个 GPU 的 `ARP_VOLUME_DIR`，清除后在 `petite-reopen-1230-r2` 新目录通过。保留 `cpu.log`、`gpu.log`，原版采样文件只读复用。

## 2027-01-01 · ARP 双角色 239 帧复验与 nren 实窗记录

- `workspace/tests/arp-resume-239` 下，当前 `arp_full_body_replay` 对 nren、Petite 各 239 帧线性蒙皮通过，峰差 0.082963 / 0.045815 mm。同轮用已有两套 239 帧矩阵包复验当前 Vulkan 保持体积着色器，峰差 0.083003 / 0.045634 mm，均通过 0.1 mm。保持体积本次复用已保存矩阵。
- `arp_ik_panel_check.py` 可用 `ARP_PANEL_MODEL=nren` 启动隔离副本，`arp10-nren-live-r1` 已载入 ARP 骨架。两次后续截图均遇到前台焦点丢失，未取得有效切档与拖动证据，已关闭隔离窗口。下次实窗验收从稳定前台开始，Petite 已有实窗证据保留。极限 DQ、近伸直膝盖和 SHARP 7 保留既有诊断和失败记录。

## 2026-12-31 · ARP 极限 DQ 共享边选面取证

- `arp_transfer_face_trace.py` 在隔离 Blender 代理上为共享边两侧角点各放一个诊断组，保留原衣物顶点顺序，使用同一 `POLYINTERP_NEAREST` 转移。`twist-dq-face-trace/sentinels-final.json` 直接读出原版在衣物局部顶点 20436 / 12006 分别选择 `[2359,2361,2582,2580]` / `[1019,1021,1137,1135]`，Studio 分别选择另一侧邻面。两边的正插值来自同一条边。
- `sentinels-reversed.json` 仅反转原版代理面序，第二个点换到 `[1128,1135,1137,1130]`，正插值保持不变；第一个点保持原面。无历史的 `BVHTree.FromPolygons` / `FromObject` 在第二点也与原版完整 Data Transfer 的选择不同。后续需对照 Data Transfer 使用的 BVH 构建、三角化与查询历史。当前只增加诊断，极限 DQ 验收未通过。

## 2026-12-31 · ARP 极限扭转 DQ 逐成员定位

- nren SHARP 6 衣服顶点 66299 / 57869 在 `foot_l-6` / `foot_r-6`（扭转 −3.14 rad、长度 0.85、自动拉伸 37.5%）复现保持体积超差 1.785 / 0.945 m。Studio CPU 与 GPU 一致。MCP 用同一批 Studio 权重和关节矩阵、仅按原版成员顺序回放，差降到约 0.000343 / 0.001422 mm。证据 `arp-joint-nren6-6mrba2b9/twist-dq-audit/gpu.log`。
- `twist-dq-source-trace/comparison.log` 验证两个顶点清理前的正权重顺序一致。Studio 多出零权成员，清理时交换了末尾扭转成员的位置。额外成员在原版源权重中只由 Studio 采样面的零插值系数顶点支持。小型三角形和四边形探针 `arp-dq-zero-probe` 证明原版在其他用例会保留零成员。已撤回统一跳过零成员的试验，原版夹具及极端帧也证实该试验不能通过。后续核对 Blender 最近面选择及共享边距离相等时的规则，保留原判。

## 2026-12-31 · SHARP 7 原版骨热连通块 A/B

- `arp-sharp7-stage-audit/island-ab-r2/proxy-island-ab.json` 用原版 `ARMATURE_AUTO`、同一骨架、同一代理坐标与面序重建四组隔离输入。全量 19,412 点复现骨热警告和权重全空。只移除 16 点块后，剩余 19,396 点仍全空。只移除 8 点块后，主网格 19,388 点成功赋权，16 点块仍为空。两个小块均移除后，主网格 19,388 点全覆盖。
- 8 点块是这组代理触发原版全局骨热失败的可重复条件。A/B 只在后台诊断副本执行，不进入 Studio 绑定。原始 SHARP 7 联合方案仍按失败处理。
- 同轮复跑 nren 与 Petite 各 239 帧身体线性蒙皮，峰差 0.082963 / 0.045815 mm，均通过 0.1 mm。证据为该审计目录的 `arp-audit-1229-239.log` 和 `petite-reopen-1230-239.log`。

## 2026-12-31 · ARP SHARP 7 混合绑定失效阶段确认

- `workspace/tests/arp-sharp7-stage-audit` 用既有 nren 混合输入重跑。Blender MCP 核对 Blender 5.2.3 LTS / ARP 3.78.46 与 Studio 的 SHARP 7 代理 19,412 点、21,162 面、42,324 三角形的坐标及顺序完全一致。原版在 `ARMATURE_AUTO` 骨热阶段报 `failed to find solution for one or more bones`，代理立即全空，随后 93,689 个原网格行全空。原版 `binding_error=false`，Studio 明确返回 SparseLU 失败且只保留草稿。
- Studio 热矩阵的连通块与代理拓扑一致，大小为 19,388、16、8。两个小块没有骨热源，起始点索引为 395 和 10916，均无全零行。证据见 `comparison-final.log`。缺热源是分解失败的线索，尚未在 Blender 原版内部追到具体矩阵块。生产绑定路径及判定未改。

## 2026-12-31 · ARP 挂件连续 IK/FK 混合回归

- 三组已确认挂件工程以 Blender 5.2.3 LTS / ARP 3.78.46 的原版联合权重采集 `motion-blend-trajectory`。四肢按 0%、25%、50%、75%、100%、0%、50%、0% 求值，含 FK 编辑、返回 IK、恢复混合角度、转身和 0.8–1.15 倍整体缩放。MCP 核对原版版本、比例序列和每组 32 个保持体积输出文件。
- Studio 走面板同一个 `set_arp_fk_influence` 入口，中间档继续检查 IK 目标。三组共 96 帧身体及 Auto 挂件通过 Vulkan 线性与保持体积的 0.1 mm 逐点阈值。nren、Petite 68 骨、Petite 30 骨峰差分别为 0.027262、0.009278、0.005549 mm。日志为前两组 `gpu.log`、末组 `gpu-r2.log`。Petite 68 骨原 32 帧 FK 端点回放复验通过。此轮覆盖既有绑定工程与动作，近伸直膝盖、SHARP 7 和真实断网另行跟踪。

## 2026-12-31 · ARP 挂件叠加脚趾、FK 与全局变换

- 三组已确认挂件工程 `arp-joint-nren6-6mrba2b9`、`arp-joint-petite-pksdqm2o`、`arp-joint-petite_raw-kfnnwfhy` 使用同源原版联合权重。回读检查合计 1,203,311 个运行时权重行，含材质重复顶点，成员一致，峰差 4.247e-6。
- Blender 5.2.3 LTS / ARP 3.78.46 新采样 `motion-toe-trajectory` 和 `motion-fk-trajectory`。每组 16 帧覆盖脚趾、滚脚、侧倾、转身和整体缩放，另 32 帧覆盖 FK 三段编辑、返回 IK、恢复 FK 和全局变换。三组合计 144 帧，实际身体与 Auto 挂件的 GPU 线性 / 保持体积全部通过 0.1 mm。nren、Petite 68 骨、Petite 30 骨的合并峰差分别为 0.058282、0.009965、0.084667 mm，详情见各采样目录 `gpu.log`。

## 2026-12-31 · ARP 独立进程及 SHARP 8 代理复验

- `workspace/tests/arp-offline-c437wbq4` 使用当前构建、全新工程、仅 System32 的 PATH 和三份本地检测资源。nren 与 Petite 均从 GLB 得到 67 手动标记、84 自动标记和 68 根变形骨，再独立完成 SHARP 8 身体绑定。Blender 5.2.3 LTS / ARP 3.78.46 用同一检测输出另算，两角色各 68 根编辑骨父级和连接零差异，116,104 个顶点的权重成员一致，归一化峰差 2.365e-6。
- `arp_offline_check.py` 加入代理网格面序、坐标、组名与每顶点成员顺序验证。nren 38,653 点 / 39,078 面，Petite 46,198 点 / 46,256 面，面序和组序一致，坐标峰差 2.385e-7，代理权重峰差 7.111e-7。两角色代理骨热专项通过。该环境证明受限 PATH 的独立运行，真实断网环境尚未验收。
- `nren6`、`petite`、`petite_raw` 挂件绑定、重开及 Vulkan 回读通过，共 414 组姿态，最大漂移 0.002458 mm。`nren7` 复现 SparseLU 失败，隔离工程只留草稿。此轮未重做原版挂件逐点采样。

## 2026-12-31 · ARP-10 近伸直膝盖求解分段定位

- nren 左右膝各 7 个近伸直样本，原版 3.78.46 / Blender 5.2.3 LTS 逐轮采集 `*_ik_nostr`、`*_ik`、目标和极向骨。MCP 核对同源数据，右脚第 5 帧的无拉伸膝骨与下游 IK 膝骨头点相差约 3e-8 骨架单位，补偿各轮目标保持不动。
- `hinge-gpu/solver-heads.log` 中 Studio 与原版 FK 的起点、膝点、末端峰差小于 0.004 mm，匹配完成后的膝点峰差约 0.650 mm。`hinge-solver-stages/studio-plane.log` 用原版静止骨段与目标距离运行 Studio 平面 IK，补偿前膝点峰差约 0.517 mm、末端平面峰差约 0.150 mm。这是诊断结果，平面求解与补偿尚未移植到该用例的精度；GPU 11/28 失败判定保持。

## 2026-12-31 · ARP-10 反向匹配中立复验与膝极向取证

- FK → IK 验证从与实窗相同的 `reset_arp_controls` 起步。双角色 `match-ik/neutral-match.log` 共 48 帧通过 Vulkan 线性、保持体积逐顶点对照，nren 原两帧手臂清零超差，峰值 0.094122 mm；Petite 峰值 0.004407 mm。阈值 0.1 mm。
- 近伸直样本 `hinge-gpu/neutral-match.log` 中 Petite 28 帧通过，nren 仍有 11/28 帧超差，最大 0.726096 mm。`hinge-constraint-trace/match.json` 保留每轮的两根 FK 控制骨、两根 IK 求解骨及极向骨的头尾，MCP 核对 28 帧最终矩阵与原采样一致。右脚第 2 至 6 帧各 6 轮。隔离的 `hinge-initial-pole` 仅跳过补偿，初次角度和端点保持一致，最终极向位置变化最大 1.544 mm，变形骨头位置变化最大 0.011556 mm。左脚与右脚第 1 帧原版均未触发补偿，也有超差。下一步定位几乎伸直时的基础 IK 求解，再复验补偿循环。

## 2026-12-31 · ARP-10 左脚混合档实窗回归

- Petite 隔离实窗使用新构建。左脚 FK 47.6% 下实际指针垂直上移 40 px，选中控制柄的橙色上缘从 y=668 到 627，Alt+G 恢复 y=668。分别在 IK 自动拉伸 0% 和 75% 下复现。归零保持 FK 47.6% 和当前拉伸档。随后点按 IK、FK 再回到混合档，显示 0%、100%、47.6%，切回时自动拉伸仍为 75%。证据 `workspace/tests/arp10-foot-live-r1` 的 `mixed.png`、`vertical.png`、`reset.png`、`stretch75.png`、`stretchdrag.png`、`stretchreset.png` 及端点截图。此处覆盖 Petite 左脚这一实窗样本。

## 2026-12-31 · ARP-10 中立姿态实窗与混合拖动

- 新构建 Studio 在隔离 Petite 实窗验证首次姿态和“复位全部”后的同一区域画面，RGB 各通道最大差 1 灰阶。左手 FK 47.6% 时，用实际指针拖动 50×−29 像素，橙色控制框两角随指针等量移动。Alt+G 后控制框回到初始坐标，混合比例维持。面板 IK/FK 按钮分别显示 0% 和 100%。截图在 `workspace/tests/arp10-neutral-live-r1`。
- 直接拖动换选肢体时，从命中的肢体读取 IK/FK 比例，以该肢体决定平移或旋转。Studio 构建与变更后的 `cargo check` 通过。脚部实窗未取得可判定的拖动证据，面板回放的四肢拖动与清位置仍保留原验证结果。

## 2026-12-31 · ARP-10 中立 IK 与缩放骨轴修复

- Blender MCP 核对 nren 未操作右上臂在原版中立 IK 下仍有约 4.197e-4 的轴变化。`limb-blend-roll-scale/axes-diagnostic.log` 对比同源静止骨轴差 5.929e-5、Studio 中立变化约 2.384e-7。原先姿态直接从绑定姿态开始，跳过了未操作四肢的约束求值。姿态模式首次进入和全部复位现在用现有四肢 IK 求值中立控制。
- `ARP_BLEND_EVALUATE_NEUTRAL=1` 使用同一 `reset_arp_controls` 入口。双角色默认、滚脚缩放、转身滚脚缩放共 144 帧全部通过 CPU 骨头尾、骨轴及 GPU 两种蒙皮。原先 nren 六帧超差组转身缩放下峰值骨轴约 6.971e-5，GPU 顶点峰差 0.040222 mm。Petite 对应 GPU 峰差 0.005015 mm。设定仍为骨轴 5e-4、顶点 0.1 mm。证据是各组 `neutral2.log` 与 `gpu-neutral.log`。Studio `cargo check` 通过，实窗首帧和归零仍待复核。

## 2026-12-31 · ARP-10 混合档全局转身回归

- 原版回放在 25%、50%、75% 切档之间改变 `c_traj` 绕 Z 角度，左右镜像 ±0.35 / ∓0.21 rad，最后回到 IK 和零角。组合包含独立脚趾、滚脚、侧倾及部分自动拉伸。Blender MCP 核对参考控制点随 `c_traj` 转动，Studio 回放逐档检查同一 IK 目标及骨骼和顶点。
- `limb-blend-turn` 两角色共 48 帧 CPU 骨头尾、骨轴及 Vulkan 两种蒙皮均通过。GPU 最大误差 nren 0.083280 mm、Petite 0.045864 mm。`limb-blend-turn-scale` 追加 0.8 / 1.15 倍缩放的另 48 帧均通过 GPU 两种蒙皮，峰差 0.095467 / 0.052803 mm。Petite CPU 全过，nren CPU 仍为右脚组 6 帧右上臂轴超差，保留原判。证据在两个采样目录的 CPU 及 GPU 日志。

## 2026-12-31 · ARP-10 混合档叠加滚脚、脚趾和整体缩放

- Blender MCP 复核原版 3.78.46 与 Blender 5.2.3 LTS 的两角色新增样本。左侧整体缩放 0.8、右侧 1.15，脚掌滚动和侧倾、IK/FK 各自脚趾、IK 长度 0.85、自动拉伸 37.5%、FK 长度 1.12 一起回放。两角色共 48 帧通过 Vulkan 两种蒙皮的 0.1 mm 逐点门槛，nren 线性 / 保持体积峰差 0.095368 / 0.094992 mm，Petite 0.052604 / 0.052437 mm。证据 `limb-blend-roll-scale/gpu-panel.log`。
- CPU 骨轴门槛保留 5e-4。Petite 24 帧全过，nren 右脚组 6 帧仍因未操作的 `arm_stretch.r` 失败，峰差 5.326e-4。单位缩放对照 `limb-blend-roll-unit/panel2.log` 中同骨峰差 4.632e-4，24 帧全过。两组的差值比约为 1.15，后续应核对该骨原始轴生成和中立约束的数值差。当前组合整体未验收。
- `limb-blend-reset/panel-reset.log` 双角色四肢在 FK 50% 先移动 IK 再清位置，对照原版 IK 位移为零的控制点及 68 根变形骨头点，8 组通过，骨头点峰差 0.089339 mm。Studio 同时断言保留 FK 角度、混合比例、IK 拉伸及脚掌脚趾输入。实窗 Alt+G 和指针验收仍待完成。

## 2026-12-31 · ARP-10 连续 IK/FK 面板接入

- 手脚面板加 FK 比例滑条，四肢各自保留 IK 目标、FK 角度和混合比例。中间档的 FK 滑条与 R 编辑 FK，IK 拉伸、脚掌和脚趾控件走独立 IK 控制，G 或移动手柄更新 IK 目标。Alt+G 清 IK 位置，关节归零和 Alt+R 清当前 FK 角度。姿态匹配按钮在两个端点提供。
- `ARP_LIMB_BLEND_PANEL=1` 使用面板的控制状态入口复算双角色默认及带拉伸样本。96 帧 CPU 和 Vulkan 线性 / 保持体积均通过 0.1 mm，最大顶点差 0.082960 mm。另验证四肢 50% 时移动 IK 目标，保留本侧 FK 角度和另一侧比例。证据 `limb-blend-native-r2` 和 `limb-blend-stretch-native` 下 `panel-final.log`、`gpu-panel.log`。
- Petite 实窗 `workspace/tests/arp10-blend-panel-r5` 验证滑条显示 47.6%、视口旋转后比例保持、关节归零。实窗 IK 目标拖动、Alt+G 与端点往返仍待验证，窗口自动化有前台焦点干扰。脚掌滚动、全局缩放等混合组合仍待原版对照。索引更新通过，检查仍受已有脚本落位问题影响。

## 2026-12-31 · ARP-10 连续 IK/FK 核心入口与 Vulkan 回放

- `PoseState::solve_arp_limb_blend` 进入常规构建，接受独立 IK/FK 控制数据，分别求解两链并按原版有序约束合成。对同一姿态对象按 0%、100%、25%、50%、75%、0% 连续求解，在重算前清除上次求值的段长缩放，避免将它混入旋转基底。双角色默认长度和带拉伸共 96 帧 CPU 回放通过，0%、25%、50%、75% 的 IK 控制点与输入差小于 0.1 mm。
- `arp_limb_blend_gpu` 使用连续切档生成的关节矩阵、运行时身体权重、Vulkan 着色器和 Blender 5.2.3 LTS / ARP 3.78.46 的同输入逐顶点数据。双角色共 96 帧通过 0.1 mm。nren 线性 / 保持体积峰差 0.082960 / 0.082708 mm，Petite 0.045839 / 0.045699 mm。证据为各组合的 `sequence6.log` 和 `gpu-sequence.log`。面板状态、拖动与复位、更多组合动作尚未验收。

## 2026-12-31 · ARP-10 连续 IK/FK 求解与线性蒙皮回放

- 后台 Blender 逐条恢复约束，对照带拉伸的四肢中间档，双角色 216 步复制约束和 84 步变形骨 `STRETCH_TO`，矩阵分量峰差分别为 1.014e-6 和 9.984e-7。MCP 核对 `forearm` 未连接，`locFK` 影响手的父级位置，`leg` 连接到父骨，其位置由父骨带动。前臂变形骨起点取 `c_stretch_arm`，与供手继承的 `forearm` 位置分别求值。
- Studio 测试入口 `arp_limb_blend_replay` 用独立 IK 和 FK 控制重新求解。nren 与 Petite 的默认长度和带拉伸组合各 24 帧，共 96 帧通过 68 骨头尾、轴分量与原版线性蒙皮全部身体顶点对照。带拉伸输入为 IK 0.85、自动拉伸 0.375、FK 1.12。nren / Petite 线性峰差 0.082967 / 0.045815 mm。证据在 `arp10-replay-r2` 对应角色的 `limb-blend-native-r2` 和 `limb-blend-stretch-native`。返回 IK 样本核对的是同输入下的端点求值，实窗状态往返待验。
- 双角色各 239 帧线性回归通过。连续混合仍只在测试入口运行，待接入控件、拖动与复位，并做 GPU 保持体积和更多组合验收。

## 2026-12-31 · ARP-10 膝盖补偿与 IK/FK 中间档原版对照

- nren 膝盖近伸直时，原版右膝 `foot_r-2` 至 `foot_r-6` 各做 6 次极向补偿。`arp10-replay-r2/arp-audit-1229/hinge-gpu` 中 `before.log`、`trace1.log` 都有 12/28 帧超过 0.1 mm。试验按变形骨端点计算角度，只触发 3 帧，最大保持体积误差由 0.723 降到 0.708 mm。原版由 FK 框架骨与 IK 求解骨的端点读角度，下一步逐轮对齐这些端点和极向父空间。已撤回试验运行时代码，保留输入、原版数据和失败日志。Petite 28 帧通过，常规反向匹配仍为双角色 46/48 帧通过。
- 原版四肢 `ik_fk_switch` 双角色 25%、50%、75% 共 24 个中间姿势，另取两端及返回 IK。`arp10-replay-r2` 各角色 `limb-blend-parent/blend.json` 记录驱动、约束顺序和评估矩阵。MCP 核对 50% 档主要 IK 旋转仍为 100%，FK 约束叠加 50%，手脚末端的 `locIK` 另用 50%。手继承混合后的前臂，脚继承 FK 小腿，末端位置从父级计算的基准向 IK 骨尾混合，24 组最大差 0.00051 mm。直接混合两端骨矩阵，nren / Petite 最大骨端点偏差为 189.215 / 81.657 mm。Studio 连续混合仍待实现及逐顶点验收。
- `limb-blend-native` 补采双角色各 24 帧原版线性和保持体积逐顶点数据。核验各 48 个姿势文件大小、输入与 SHARP 8 权重哈希、返回 IK 与初始 IK 的顶点文件逐字节一致。双库 415 通过、85 忽略。索引更新通过，检查仍报 `workspace/tests/mesh-encoder-1230` 与 `workspace/tests/validator-abc` 的已有脚本落位问题。

## 2026-12-31 · ARP-10 双向姿势匹配 GPU 复核

- IK 匹配到 FK，`workspace/tests/arp10-replay-r2` 两角色 `match-gpu/run.log` 各 24 帧，MCP 核实新采原版矩阵与 `snap-length.json` 一致。Vulkan 线性和保持体积逐顶点均通过 0.1 mm，最大 0.082960 mm。另验证切回 IK 的目标位置。
- FK 面板新增“匹配到 IK”。按当前肘膝重建极向目标，保存到手臂或脚部父空间，复制长度、清零脚掌滚动和侧倾，保留 FK 脚趾旋转。`workspace/tests/arp10-match-ik-r1/steps.png` 实窗左小腿 35.1° 匹配，脚掌 0.158 / -0.158 归零。
- 反向匹配 `match-ik/run.log` 两组 48 帧中 46 帧通过。nren `hand_l-5` 和 `hand_r-1` 超差，最大线性 0.207566 mm、保持体积 0.213272 mm。`match-pole/native.log` 复查该角色 24 帧未触发原版补偿循环，尚未覆盖需要补偿的分支。未放宽阈值。常规双库 368+47 通过、85 忽略，Studio 构建通过。连续混合及整体移植仍未验收。

## 2026-12-31 · ARP-10 四肢从 IK 匹配到 FK

- IK 面板新增“匹配到 FK”，普通切换仍恢复已保存的 FK 通道。默认两段肢体从 IK 求出三段局部旋转、肘膝 Z 轴、FK 长度和脚趾补偿。Petite 窗口 `workspace/tests/arp10-match-fk-r1/verified.png` 左手弯肘、匹配后前臂 -86.3°、返回 IK。返回时手臂截图每通道最大差 1 灰阶。
- 两角色后台调用 ARP `fk_to_ik_arm` 与 `fk_to_ik_leg`，MCP 核对原版局部矩阵首段包含均匀缩放。`workspace/tests/arp10-replay-r2` 各角色 `snap-length.json` 与 `snap-r3.log`，共 48 组，含脚掌滚动与脚趾、手动长度、部分与完全自动拉伸。三段局部矩阵峰差 7.806e-5、长度差 1.789e-6、68 骨位置差 3.625e-5（骨架局部）、轴分量差 4.085e-4 以内。同轮各 239 帧 LBS 通过，常规双库 368+47 通过、85 忽略。新增匹配样本未另跑 GPU 逐点对照，反向匹配和连续混合未完成。

## 2026-12-31 · ARP-10 FK 多轴与全局缩放

- 原版 Blender 5.2.3 LTS、ARP 3.78.46 两角色四肢各 8 帧，三段局部 XYZ、转身、比例 0.8 / 1.15 / 0.9 / 1、返回 IK 后再进 FK。修复前 0.8 倍下两角色 `foot_l-1` 无法切换，手臂也有毫米级偏差。现在 `solve_arp_limb` 在单位比例下计算骨轴与跟踪，再恢复全局比例。`fk_joint_rotation_is_independent_of_root_scale` 比较两种操作顺序。
- `workspace/tests/arp10-replay-r2` 各角色 `fk-trajectory2` 下 `before.log`、`after.log`、`regression.log`。64 帧 Vulkan 逐顶点对照通过，nren / Petite 线性峰差 0.095573 / 0.052771 mm，保持体积 0.095327 / 0.052639 mm 以内。各 239 帧 LBS 回归通过。仅验收两端切换和指定组合，连续混合、姿势匹配尚未完成。

## 2026-12-31 · ARP-10 四肢 IK/FK 端点切换

- 默认人形四肢各自保存三段 FK 局部 XYZ 欧拉角和全局控制骨空间下的 IK 目标与朝向。手脚面板提供 IK/FK 两端、关节段选择、±180° 三轴滑块与单关节归零。切换保留两套通道，未实现连续混合或自动匹配姿势。`workspace/tests/arp10-fk-panel-r1/steps.png` 左上臂 35.1° 和前臂 49.1° 实窗切换回读，前臂归零后仍保留上臂角度。副本未启用衣袖绑定。
- Blender MCP 核对默认 IK 和 FK XYZ，`workspace/tests/arp10-replay-r2` 两角色 `fk-return.log` 各 239 帧原版 LBS 通过，模型空间峰差 0.082963 / 0.045815 mm 以内。模式样本中 FK 与 IK 返回使用新接口。另对各 8 组脚部组合检查滚动、侧倾、脚趾与全部骨矩阵往返。Studio 构建通过，双库 414 通过、85 默认忽略。尚未涵盖全部 FK 多轴、根缩放组合和交互，整体未验收。

## 2026-12-31 · ARP-10 全局缩放与脚部组合

- Blender MCP 核对默认 `c_traj` 静止轴为 (-X,-Y,Z)，原点与骨盆分离。Studio 全局旋转、缩放、根控制框及复位使用该支点，独立保留重心位移。手脚目标和脚掌支点按整体缩放换算，避免重复施加比例。
- `workspace/tests/arp10-replay-r2` 两角色 `trajectory/final.log` 各 16 帧，缩放 1、0.8、1.15、0.9、1，绕 Z 转身、滚动侧倾、抬脚、脚趾三轴及复位。Vulkan 线性峰差 0.095573 / 0.052840 mm，保持体积 0.095327 / 0.052707 mm 以内。`trajectory/regression.log` 各 239 帧线性回归通过。默认双库 367+47 通过、85 默认忽略。Studio 编译检查通过。此轮未覆盖任意缩放、跨屏交互或先前极限 DQ 失败帧。

## 2026-12-31 · ARP-10 脚趾 IK 三轴与独立复位

- 原版 `c_toes_ik.l/r` XYZ 三轴均未锁定。Studio 脚 IK 面板按侧保存脚趾局部欧拉角，显示范围 ±180° 为界面选择。脚掌复位保留脚趾角度，脚趾归零保留滚动与侧倾。Petite 实窗 `workspace/tests/arp10-toe-panel-r1/verified.png` 可见两组独立复位。
- `workspace/tests/arp10-replay-r2` 的两个角色各 `toe-panel.log` 239 帧通过，含原 2 个抬趾、4 个含脚趾旋转的组合改走交互接口。另用原版 Blender 修改器采两侧各 8 帧的 X/Y/Z、三轴、滚动侧倾、拖动及复位，MCP 核实新采样。`toe-gpu/run.log` 中 nren / Petite 线性峰差 0.082960 / 0.045839 mm、保持体积峰差 0.082708 / 0.045699 mm 以内。双库 413 通过、85 默认忽略，Studio 构建通过。连续根缩放及极限大腿 DQ 等仍待处理。

## 2026-12-31 · ARP-10 脚掌滚动与侧倾

- 拟合时生成左右脚四个支点，经运行时摘要、初次加载、重开、重算与视口发布进入 `RigBind`。脚 IK 面板提供滚动 X、侧倾 Z 和脚掌复位，两个滑块界面范围均为 ±1，侧倾范围是 Studio 的界面选择。实际支点取原版模板约束和当前拟合骨架。控制目标独立于滚动后脚踝，后续拖动沿用当前滚动参数。
- `workspace/tests/arp10-foot-panel-r1/controls.png`、`zero.png` 实窗左脚 0.167 / 0.113，切到右脚均为零，切回左脚保留设置，拖动后脚掌复位保留目标。MCP 核对原版左右脚采样。`arp10-replay-r2/arp-audit-1229/foot-combo-panel.log` 和 `petite-reopen-1230/foot-combo-panel2.log` 各 239 帧 LBS 通过，模型空间峰差 0.082963 / 0.045815 mm 以内。脚部 8 个滚动和侧倾样本、4 个不带脚趾旋转的组合走新接口，另 2 个脚趾和 4 个带脚趾组合仍走底层接口。Petite 首次组合复测遇工程锁，使用独立副本通过。常规双库 413 通过、85 默认忽略。整体未验收。

## 2026-12-31 · ARP-10 手脚 IK 中断回滚

- `workspace/tests/arp10-interrupt-before/compare.png` 复现系统取消后无按键移动仍带动左手。窗口失活、原生视口失焦、取消模式或丢失捕获时，`interrupt_pose_drag` 只撤销未提交的鼠标拖动并清理指针状态。正常松开先按最终坐标提交，随后捕获丢失不会撤销已提交姿态。
- Studio 构建通过。Petite 隔离窗口 `workspace/tests/arp10-interrupt-r1/verify5.log` 左手、左脚各 5 项通过。模拟系统取消、捕获丢失、失焦、右键取消后再发送无按键移动和松开，检查控制框和参数区域恢复。正常提交核对最终位置误差不超过 2 px。`compare.png` 各行依次是起点、拖动、取消。仅验证本机子窗口消息，未覆盖跨屏物理鼠标。

## 2026-12-31 · ARP-10 重开骨轴与原版编辑骨复核

- `workspace/tests/arp-portable-dk2gnymx/Petite-01-game/reopen-r1/rust.log` 的 `c_pinky2.r` 在缩放后重新相减求方向时未通过新增的 1e-5 内部一致性检查。运行时改为沿用拟合时的骨架局部静止轴，按骨名顺序核对后随骨架拓扑重排。导出契约未改。
- 同目录 `sample` 和 `Petite-01-game` 各自 `reopen-r2/comparison.json` 已通过后台 Blender 5.2.3 LTS 原版 ARP 3.78.46 复验。MCP 核实同源，自动标记各 84 个，最大分量差 5.067e-7，脚向差 2.981e-8 以内。68 根变形骨对应的编辑骨直接父级及连接标志各零差异，端点差 1.193e-7、轴差 1.463e-4、滚转差 1.506e-4 以内。精简运行时父级另与 Rust 重新拟合的解剖链比较，未验证最终导出。
- `workspace/tests/arp10-local-axis` 两角色各 239 帧，线性峰差 0.082963 / 0.045815 mm，Vulkan 保持体积 0.082716 / 0.045678 mm 以内。`arp-twist-ztz6j11b` 三组普通挂件各 24 帧通过。极限 DQ 仍 6 帧失败，最高 1.784776 m。常规双库 366 + 47 通过、85 忽略。独立断网及整体验收未完成。

## 2026-12-31 · ARP-10 最终落点复验与 DQ 缩放实验回退

- 更正旧记录：`arp10-ik-panel-r6` 为修复前对照，半程移动后直接释放会停在中点。重新构建 Studio 后在 `workspace/tests/arp10-ik-panel-r7` 通过独立视口子窗口测试左手 (886,484) → (1006,424)、左脚 (813,689) → (933,629)。每次释放到相同终点，分别发 10 次或前 5 次移动。`full.png` 与 `half.png`、`legfull.png` 与 `leghalf.png` 两对控制框区域各 300×240 像素完全相同。`compare.png` 每行依次为起点、完整、半程。限本机子窗口消息，不覆盖跨屏物理鼠标。
- 额外将对角缩放乘到完整变形矩阵输入的实验使普通挂件 DQ 也出现超差，见 `workspace/tests/arp-twist-1myrdylb`。已撤销实验。完整矩阵本身含缩放，不能从缺少独立 scale 字段推断丢失缩放。`arp-twist-9go_cob4` 复跑三组普通挂件各 24 帧恢复通过，极限扭转 LBS 220/220、DQ 214/220，六帧失败原因尚未完全确定。视口库 47 通过、23 忽略，Studio 构建通过。

## 2026-12-31 · Blender DQ 分解路径对照

- 对照 Blender 5.2.3 `mat4_to_dquat` 源码和 `orthogonalize_m4(tmp, 1)`，Studio 修正了 evaluated matrix 正交性判断及 Y 轴正交化分支。常规 GPU 回归未退化，极限大腿 DQ 失败仍复现，nren SHARP 6 / Petite SHARP 7 / 无标注 Petite 均在 `-3.14` 帧超差，最大仍 1.784776 m。证据新目录 `workspace/tests/arp-twist-rjncy6x8`，旧失败目录保留。
- Blender 官方实现还包含完整 `mat4_to_dquat` 的 `baseRS = mat * basemat`、尺度分解、对象空间矩阵和 DQ 平移项。当前失败已缩小到这条完整矩阵组合或骨架求值差异，暂不继续猜测。

## 2026-12-31 · ARP-10 极限扭转诊断结论

- 失败集中在 DQ 半球选择，LBS 同帧通过。固定原版骨矩阵、权重和目标，单变量改动成员顺序可复现或消除同一顶点的 0.7944357 m 偏差，但完整原版重绑后仍有部分 Petite / 挂件失败，不能据此改生产算法。失败帧都是大腿扭转约 -3.14、长度 0.85、自动拉伸 0.375。失败证据和超差部件见 `workspace/tests/arp-twist-27wmr1fg/*twist-gpu.log`。
- 已保留完整原版重绑和保序修复两轮结果。nren 首轮保序身体 DQ 降到 0.083005 mm，联合挂件在极限腿扭转仍有衣物超差。没有放宽阈值、角色特判或将失败记为通过。

## 2026-12-31 · ARP-10 IK 拖动最终落点

- 原生视口是独立 `ModelBonesStudioViewport` 子窗口。测试脚本改为向子窗口发送鼠标消息，Petite 隔离窗口 `workspace/tests/arp10-ik-panel-r6/compare.png` 核对 IK 控制框和手腕位置。应用在 `WM_MOUSEUP` 到达时再次用最终坐标求解，再确认 modal，避免最后一段移动没有 `WM_MOUSEMOVE` 时丢失。
- r6 半程测试复现了释放时丢失最后一段位移，修复后结果见上方 r7。核心 366 项通过，viewport 47 项通过，Studio `cargo build --locked -p studio` 通过。极限大腿 DQ 扭转失败单独保留。

## 2026-12-31 · ARP-10 扭转 GPU 逐顶点复验，保持体积仍有失败

- `workspace/tests/arp-twist-_vt79fzc` 首轮五组 DQ 均超差。后台原版只对 4 项以内的权重降序，MCP 比较 `arp10-replay-r2/arp-audit-1229/twist-order-probe` 和 `twist-gpu`，在 `foot_r-6` 同一顶点 29553 复现 0.7944357 m 峰差，LBS 同帧无超差。`pack_skin` 现将被降序改变的三、四骨行另存原成员顺序供预览，编辑与导出四槽保持降序，求解缓存版本更新。检查报告单列保序行。
- `arp-twist-27wmr1fg` 五组各 44 帧，LBS 220 帧均通过 0.1 mm，DQ 214 帧通过。nren SHARP 8 DQ 峰差降为 0.083005 mm 以内。Petite SHARP 8 右腿 1 点超差 0.102113 m。三组联合绑定另用原版拟合后直接重绑复验，见各自 `twist-native/run.log`，nren 6 主衣左右腿各 16 / 4 点超差，峰差 1.784776 m。Petite 7 短裤右腿 10 点，无标注 Petite 7 短裤左右腿 35 / 70 点超差，含多材质重复块。所有失败均在 -3.14 弧度、长度 0.85、自动拉伸 0.375，保留失败。旧三组 24 帧挂件两种模式均通过。双库常规 366 + 47 通过，85 忽略，专项另计。

## 2026-12-31 · ARP-10 上臂与大腿扭转面板

- 选中手或脚 IK 后可调同侧上臂或大腿扭转，原版 human 模板范围 -6 至 6，默认 0。肩部 `arm_twist` 与 `c_arm_twist_offset` 的局部 Y 偏移分别保存。归零只改当前属性，复位全部清空两侧。Petite 副本 `workspace/tests/arp10-ik-panel-r5/twist-steps.png` 实测左手 2.036、右手 0、左腿 -1.765，左手扭转归零保留 50% 拉伸和左腿设置。
- Blender MCP 核实 `workspace/tests/arp10-replay-r2` 两份 `twist.json` 输入同源，四肢各 11 帧、目标不动。原版 3.78.46 与 Blender 5.2.3 LTS 在长度 0.85、自动拉伸 0.375 下覆盖正负扭转、两端与复位。两套 `twist.log` 共 5984 组变形骨矩阵通过既有位置和轴阈值。同轮双角色各 239 帧 LBS 模型空间峰差 0.083248 / 0.045680 mm 以内。新增扭转帧仅比矩阵和目标，未对其另采 GPU 顶点。整体未验收。

## 2026-12-31 · ARP 挂件绑定与部件分类分开报告

- `--check` 和 `--check-binding` 从本次实际加载的方案列出挂件、模式与分类状态。保留分类阻塞规则。MCP 核对三组 Auto 对象与原版记录一致。`workspace/tests/arp-joint-petite-pksdqm2o` 有 12 个已绑定部件仍待分类确认。`arp-joint-petite_raw-kfnnwfhy` 的 17 项中 12 个已有挂件绑定，其余为双眼、眉、睫毛、牙。`arp-portable-dk2gnymx/Petite-01-game` 没有挂件方案，17 项仍阻塞。证据见各自 `binding-status.log`。
- 本次方案失败时视口仍可使用旧权重，检查结果保留失败。`arp-joint-nren6-tzsevary/failed7.log` 实测 SHARP 7 SparseLU 失败，实际恢复 6，分类、权重、头部跟随通过，挂件方案 FAIL，独立检查退出 1。确认文件仍为 7，上次有效文件仍为 6。未解决 7 求解失败。
- 两个全新工程 `arp-joint-nren6-avbq9cuc`、`arp-joint-petite-6itf76xr` 的 `recovery.log` 覆盖无历史、正常确认、恢复旧方案和重新确认，均通过。核心库 365 通过，62 默认忽略，Studio 编译检查通过。断网、分类确认和整体移植验收仍待处理。

## 2026-12-31 · ARP-10 空工程双手重开与扩展权重

- `workspace/tests/arp-portable-fl8kza3q` 的 nren 旧 `--bake-hands` 两侧均失败，`--check-binding` 仍可通过 30 骨身体检查。默认手部模型现仅对未命中侧复用 ARP 手背特写和已有渲染器。`arp-portable-7k3r60k7`、`arp-portable-dk2gnymx` 两次空工程实测，nren 恢复双侧各 21 点，Petite 原路径成功。两者跨进程重读均为双手、68 根变形骨。GLB 字节未变化，未执行 FaceIt 写回与最终导出。
- `arp-portable-7k3r60k7` 的 `sample/oracle/audit.json`、`Petite-01-game/oracle/audit.json` 对照应用实际缓存和后台原版同标注 SHARP 8。45863 / 70241 行分别含 5044 / 7063 扩展行，归一化峰差 5.819e-6 / 1.596e-6 以内，非零骨组差异 0。MCP 核实双手、骨数及缓存行数。
- `--check`、`--check-binding` 增加完整扩展行的索引、重复关节、正权与归一化检查。上述最后一批主体及三组 `arp-joint-*` 的 `full-check.log` 权重均通过，三组挂件扩展行分别为 16076 / 104658 / 122817。核心库 365 通过、61 忽略。索引脚本落位仍受其他目录影响。
- nren 空工程六步通过。Petite 的两种程序共三个检查入口均因 17 个待确认部件退出 1，权重和 head.x 项通过，保留整体失败。仅限制资源根和 PATH，未证明净机或网络隔离，独立运行未整体验收。

## 2026-12-31 · ARP-07 / 10 挂件原生动态顶点对照

- 复用下节三组原版 Auto 权重。后台 Blender 5.2.3 LTS 运行 ARP 3.78.46 原版骨架拟合、手指开关与约束，原生 Armature 修改器分别采集线性蒙皮和保持体积。Studio 使用各自绑定与 IK 求解，在 Vulkan 上回读投影前坐标。每组左右手脚各 6 帧，含三轴位移及长度与自动拉伸组合。按静止顶点顺序检查各材质副本。
- nren 6、Petite 7、无标注 Petite 7 各 47826、499570、469570 个运行时挂件顶点。LBS 峰差 0.046766 / 0.015576 / 0.073606 mm 以内，保持体积峰差 0.046828 / 0.015819 / 0.073639 mm 以内，均小于 0.1 mm。证据见下节三组目录的 `motion2.log` 和 `motion2/run.log`。首轮 `motion1` 中两组缺手指标注的样本由骨名断言拦截，原采样工具跳过 `set_fingers`，第二轮三组均调用原版函数后骨名集合一致。
- 限于这些 Auto 挂件、固定标记和四肢采样。目标点由原版控制器静止矩阵与输入位移计算，两端共享目标。未验证任意输入、碰撞消除或 Surface / Rigid 与原版等价，混合 SHARP 7 和断网环境维持原判。

## 2026-12-31 · ARP-07 / 10 自动挂件完整权重与重开回读

- 原版 ARP 3.78.46 后台 Blender 5.2.3 LTS 同源网格、编辑骨、分辨率和对象顺序。nren SHARP 6（主衣及两袖口）、Petite SHARP 7（头发、短裤、上衣）、无标注 Petite SHARP 7（短裤、上衣），含身体各 93689、183101、153101 行。全部非空，归一化非零骨组无差异，逐权重均在 1e-5 内。对照只含 Auto，Surface 和 Rigid 是独立扩展。
- Studio 独立加载确认方案，按部件检查重复材质顶点及骨名映射。三组运行时 93689 / 569811 / 539811 行，其中超过四骨 20698 / 110774 / 127432 行。峰差分别 7.153e-7、4.247e-6、8.047e-7 以内。GPU 回读各 130 / 154 / 130 姿态，非主体加权点 CPU 与 GPU 峰差 2.943e-6 m 以内。该回读未直接比较 Blender 动作顶点。
- 证据在 `workspace/tests/arp-joint-nren6-6mrba2b9`、`arp-joint-petite-pksdqm2o`、`arp-joint-petite_raw-kfnnwfhy` 的 `audit.json`、`blender.log`、`gpu.log`、前两组 `runtime2.log` 与末组 `runtime3.log`。nren 混合 SHARP 7 原失败保留，整体未验收。

## 2026-12-31 · ARP-10 手脚 IK 长度与自动拉伸滑块

- 原版 human 模板 `stretch_length` 范围 0.1 至 4、默认 1，`auto_stretch` 范围 0 至 1、默认 0。Studio 选中手脚 IK 后支持分别调节、仅复位长度及五档快捷切换。Petite 隔离窗口 `workspace/tests/arp10-ik-panel-r4/repeat.png`、`reset.png` 核对左手 1.212 与 37.6%，仅复位长度、切换左脚 75%、返回左手、全部复位。首次跨批选中项变化另列待查。
- 后台 Blender 5.2.3 LTS 与 ARP 3.78.46 新采 nren 和 Petite，MCP 核对两份输入哈希、各四肢固定目标、每肢 11 帧各 68 骨。`workspace/tests/arp10-replay-r2` 两角色 `channels.json`、`channels.log` 共 5984 组矩阵通过，含长度 0.1、4，0.375 影响值及连续调节。位置 <1e-4、轴分量 <1e-3，同轮 239 帧 LBS 各通过。未覆盖任意参数组合。Studio 构建通过，默认双库 364+47 通过、61+22 忽略，专项另跑。索引检查仍受其他测试目录脚本落位影响。整体验收未完成。

## 2026-12-31 · ARP-10 手脚 IK 控制器位置与面板回归

- Blender MCP 核实 5.2.3 LTS 和启用的 ARP 3.78.46，读取已有原版采样复核手脚 IK 控制器与变形骨位置。部分拉伸下二者分离。Studio 布局、命中及拖动起点改用实际控制目标。重置位置或旋转独立求解，保留拉伸设置。
- `workspace/tests/arp10-replay-r2` 中 nren、Petite 各 239 帧。`controls.log` 含每角色 60 组非 FK 模式原版控制器位置断言，局部误差 <1e-4，LBS 模型空间峰差 0.083248 / 0.045680 mm。`gpu.log` 为本次控制框布局修正前重算的 Vulkan DQS 0.083002 / 0.045633 mm。原版参考来自 `arp10-blend`。
- `workspace/tests/arp10-ik-panel-r3` 的 `steps.png`、`comparison.png` 为 Petite 实窗。左手 5 档、左脚 50% 后切回左手 75%、复位全部恢复 0%。拖动后手框在 75%、0%、100% 下边缘相差至多 1 px，脚框 0%、100% 边界相同。模拟鼠标落点另查，未证明真实指针全程重合。原版全部模式与独立运行尚未整体验收。

## 2026-12-31 · ARP-10 自动拉伸影响值

- `workspace/tests/arp10-blend` 两角色各 239 帧，其中 48 帧改测 25%、50%、75%。模型空间 nren / Petite 的 LBS 峰差 0.083248 / 0.045680 mm，Vulkan DQS 0.083002 / 0.045633 mm。面板接入前默认双库 406 通过。运行时支持连续影响值，手脚 IK 面板提供五档，Studio `cargo check` 通过，尚未交互点测。整体未验收。

## 2026-12-31 · ARP-10 三轴位移和模型空间保持体积

- `workspace/tests/arp10-ik3d` 双角色每套 239 帧，新增四肢各 4 组三轴位移 × 3 种长度（0.85、1、1.2），原 191 帧另测通过。每角色 16 根 IK 及 nostr 骨均未开启角度限位，远端锁 X/Y。Rust 检查关节配置、模式顺序及输入。仅证明默认模板的已采样组合，不涵盖手动开启限位或任意输入。
- `scaled/grid.log`、`scaled/gpu.log` 按 nren、Petite 顺序，模型空间 LBS 峰差 0.083248、0.045680 mm，保持体积 CPU 0.083002、0.045590 mm，Vulkan 0.083002、0.045633 mm。均小于 0.1 mm。保持体积以 Blender 原生局部顶点乘已核实的均匀缩放。默认双库 405 通过，最终 OpenVDB 双库 408 通过，见 `final-libs.log` 与 `final-vdb.log`。
- `mixed7-check/binding-result.json` 原版混合 SHARP 7 代理 19412 点，插件 binding_error 为 false 但两次均 93689/93689 行空。`workspace/tests/arp-offline-ho9j_ji1` Rust SparseLU 失败无确认写入，三组其他挂件回读通过。失败保护与绑定成功分开记录。
- AppContainer 默认、独立控制台、无继承句柄三组启动仍退出 5，最小无控制台程序在外部返回预期 42。无断网通过证据。ARP-05 原判不变。3.6 联合写回及旧实现移除、3.7 最终导出未执行，整体未验收。索引更新成功，检查受 `workspace/tests/validator-abc` 和 `workspace/tests/mesh-encoder-1230` 脚本落位影响。

## 2026-12-31 · ARP-10 上臂滚转和自动拉伸

- 对照 ARP Smart 上肢深度、Blender normalize_vn_vn 和轴角矩阵运算顺序。nren 左臂两次对齐点积与原版一致。默认人形追加自动拉伸二次求解，在弯曲平面内处理转动和两段 Y 向伸缩。原版模板第二次 IK 仅右腿有极向目标。仅覆盖已测默认人形，未证明通用三维关节限制或任意拉伸输入等价。
- `workspace/tests/arp10-hand10` 各 191 帧原生 LBS 模型空间峰差 nren 0.083248 mm、Petite 0.045680 mm。新增模型空间 <0.1 mm 断言，保留原局部断言。保持体积 Vulkan 自算矩阵局部峰差 0.021768 / 0.050443 mm。默认双库 404、OpenVDB 407 通过。
- `workspace/tests/arp-offline-o2g2_hnu` 两角色编辑骨各 68 条连接与父级零差异，SHARP 8 归一化峰差 2.341e-6 以内，成员一致，代理零差异，三组挂件回读通过。nren7 仍分解失败。断网及最终导出未验收，历史 HEAT_MAP 保留原判。

## 2026-12-31 · ARP-10 同次检测与编辑骨对照

- `arp_ik.rs` 对照 IK_QPositionTask 补齐双铰链目标限幅，五组原版坐标通过。nren 191 帧 LBS 模型空间峰差更新为 0.316108 mm，局部峰差 8.290672e-5。默认双库 402、OpenVDB 405 项通过。
- Petite 旧参考 1249 个归一化超差保留。网格及设置相同，右手 `pinky_phal_2.r_auto` 不同。原失败权重与重采参考、后续同次采集均通过。nren / Petite 45863 / 70241 顶点，107720 / 156750 成员，归一化峰差 2.246e-6 / 2.330e-6 以内，无成员差异。38653 / 46198 个 SHARP 代理顶点热求解峰差 0。
- 原版同源各 84 标记、脚向、68 骨端点与轴均在夹具阈值内。精简层级对编辑骨各 54 条父级差异保留。同层级 EditRig 对 Blender 编辑骨各 68 个直接父级及连接状态零差异。不能推断导出层级通过。证据 `workspace/tests/arp10-paired`、`arp-offline-_izy4h8h`、`arp-offline-bgqbpuef`、`arp-offline-2l9m5bdf`。
- 三组挂件 GPU 通过，混合 nren7 SparseLU 失败无确认写入。AppContainer 下最小 Rust 程序及 Studio 均退出 5，无断网通过证据。ARP-05 历史 HEAT_MAP 原判保留，3.6 联合写回、旧代码移除及 3.7 最终导出未执行，整体未验收。

## 2026-12-31 · ARP-05 / 10 独立绑定与原生网格回放

- `workspace/tests/arp05-joint` 使用动作夹具对应的两份 dump.json 重新采集 SHARP 8，每角色 68 骨、191 帧。nren、Petite 归一化权重峰差 7.838011e-6、3.2782555e-6。Blender 5.2.3 LTS 原生骨架修改器与 Rust 各用各自权重和动作，LBS 骨架局部峰差 9.031346e-5、7.405752e-5，满足既有 1e-4。模型空间分别 0.344349、0.066994 mm，不能宣称模型空间均小于 0.1 mm。
- 保持体积完整回放首次暴露拉伸旋转分离错误。原版矩阵下 GPU 峰差 0.437248、0.160484 mm。`volume.rs` 依 Blender `mat4_to_dquat`、`orthogonalize_m4(tmp, 1)` 按静止骨轴分离拉伸，修正后局部峰差 0.001856、0.002211 mm 以内，自算矩阵 GPU 峰差 0.090636、0.074377 mm 以内，GPU 与 CPU 最大差 0.000837 mm 以内。两角色 17 和 191 帧四轮均通过。默认双库 401、OpenVDB 双库 404 通过，工作区全目标检查通过。`workspace/tests/arp-offline-0hlcp8l4` 两项体素和 nren6、petite、petite_raw 挂件 GPU 回读通过，nren7 SparseLU 失败且未写入确认方案。
- ARP-05 历史 HEAT_MAP 4143/45863 不追查不改判。3.6 删除及联合写回、3.7 最终导出未执行，整体验收仍未通过。

## 2026-12-31 · Stage P6 R2+A63-3 复验通过、P6 放行与 P7 派工

**Stage P6 R2+A63-3 复验通过，P6 放行，Stage 进入 P7（现实时间与集成）。** 总控独立复跑全量 428 passed / 0 failed / 0 ignored，stable fmt、`cargo check --workspace --all-targets --locked` 与差异检查通过；R2 自动校验 421/421 PASS，A63-3 补验 42/42 PASS；A61–A63 与受影响 P5 五套真实界面回归结论保留。派工 P7 R1（A71–A73）：A71 采样宿主本地时间与时区并与镜头单调时钟分离，注入午夜前后、时区变化、系统时间回拨、休眠恢复，镜头不倒退且不产生无效矩阵；A72 固定机位清晨/正午/黄昏/夜间四张图与参数表，验证午夜连续，关闭自动后时间变化不改变手动灯光，实际界面可用；A73 保存后更换测试时钟重开保留作者设置，运行模式取当前时间且旧固定时刻不恢复，开发固定时刻可复现且不带入运行，复验 A44 与 A52，提交 P7 报告、交接、07 检查记录与未测项。首版使用非天文连续日周期演示预设 `demo_cycle`，默认手动、自动独立开关；兼容边界只增加可选环境配置 `daylight`，缺省旧场景保持手动原效果且不改旧字段语义，不持久化固定或现实采样时刻，不覆盖手动灯参数，超出先报总控。写域限 `projects/stage/` 的 environment、宿主时钟适配、相关界面/渲染/命令/脚本/测试/文档/项目 `.ai/` 与根 `STATUS.md`/`TODO-实施计划.md` 的 Stage 同步；证据只用全新 `workspace/tests/stage/P7/`；脚本只放 `projects/stage/tools/`；不新增运行时依赖、不覆盖旧证据、不建分支/worktree、不改 git 索引与 `.gitignore`、不清理 `target/`。执行方停在 P7 评审点等待总控复验，不进入 P8；本轮 P7 结论待复验后另记，其他线现状不变。

## 2026-12-31 · Stage P5 R1 复验通过、P5 放行与 P6 派工

**Stage P5 R1 复验通过，P5 放行，派工 P6**　P5（观看者控制镜头，A51–A53 与 A21/A34 回归）复验通过并放行，Stage 进入 P6（摆放可信，镜头避障）。派工 P6.1–P6.3：世界包围盒粗筛后精查目标几何或明确配置组合碰撞体，变换后使旧查询失效，A61 同时检查桌面、桌腿和空桌下（桌下射线不应命中虚构实体盒）；放置时排除正在移动物体及子树，沿落下方向找最近有效支撑面，按变换后底部求位移并换算回父空间，无命中不改变已确认位置，A62 检查旋转缩放物体、桌边、桌下、隐藏物体、撤销和重开，记录杯底与桌面有符号距离；镜头路径考虑近裁面占用和薄墙、检查连续路径而不能只测起终点，受阻时采用可验证安全路径或明确切镜，终点无效保留最后可用机位并提示，A63 对照直通、薄墙、拐角及无效终点的序列帧和路径查询结果。写域限 `projects/stage/`（含 tests/docs/.ai/报告/交接）与根 `STATUS.md`/`TODO-实施计划.md` 的 Stage 同步；证据只用全新 `workspace/tests/stage/P6/`；脚本只放 `projects/stage/tools/`；不新增运行时依赖、不覆盖旧证据、不建分支或改 git 索引、不清理 `target/`；保留显式父子关系，不自动把杯子绑定到桌子，不实现角色、寻路或完整刚体；镜头受阻采用明确切镜，不实现绕行寻路。执行方停在 P6 评审点等待总控复验，不进入 P7；本轮 P6 结论待复验后另记，其他线现状不变。

## 2026-12-31 · Stage P4 R2 复验通过、P4 放行与 P5 派工

**Stage P4 R2 复验通过，P4 放行，派工 P5**　P4 R2 复验通过并放行，Stage 进入 P5（观看者控制镜头）。派工 P5.1–P5.3：自由飞行/轨道/固定/目标观察、三处机位与默认机位保存、FOV/near/far 校验与 A51 重开投影/视图矩阵对照及目标丢失保留最后有效姿态提示；以当前实际姿态插值位置/FOV 与旋转四元数最短弧、中途换机位从当前插值姿态继续、零时长直切及 A52 0/25/50/75/100% 与跨 ±180°/中断/不同帧率等时刻一致；窗口比例与输出画幅分离、16:9/9:16/缩放/最小化恢复、A53 圆形不拉伸与运行模式观察不覆盖作者配置/默认机位，回归 A21、A34，无遮挡路径与穿墙归 P6。写域限 `projects/stage/` 与 `.ai`；证据只用全新 `workspace/tests/stage/P5/`；脚本只放 `projects/stage/tools/`；不新增运行时依赖、不覆盖旧证据、不建分支或改 git 索引。执行方停在 P5 评审点等待复验，不进入 P6；本轮 P5 结论待复验后另记，其他线现状不变。

## 2026-12-31 · Stage P4 R1 复验退回与 P4 R2 局部整改

**Stage P3 R5 通过结论保留；P4 R1 复验退回，P4 R2 局部整改中，不进入 P5。** 总控保留 P4 R1 已验收部分（全量 356 通过、五张原窗裁剪匹配、三次变化 34622/773287/2988、重开差 0）。整改三项：P4-R1-01 用最终二进制与新目录可复建种子完整跑两轮界面布置与灯光改动保存退出重开；P4-R1-02 修正保存回读校验并补零附近与重复保存回归；P4-R1-03 补齐缺图默认、线性通道、手性、灯光单位与衰减、实际偏移设置及接触与漏光具体位置观察，并明确拾取与可见性差异。执行方停在 P4 评审点待复验；其他线现状不变。

## 2026-12-31 · Stage P3 R5 复验通过、P3 放行与 P4 派工

**P3 R5 复验通过，P3 放行，进入 P4。** 总控独立复跑全量测试 250 passed / 0 failed / 0 ignored，stable fmt、`cargo check --workspace --all-targets --locked` 与差异检查通过；R5 另存新根按资产身份重算引用，跨根无法表达时写入前拒绝且不切换当前文档，避免误用同名资产，正例重开两资产零缺失；R2 完整 A34 两对同机位图无差异；`ai-index check` 外部目录违规单列为例外。P4 派工：执行 AI 兼本批集成人，按 [Stage 入口](蓝图/Stage/README.md)、01、[02](蓝图/Stage/02-架构与数据.md)、05 中 P4 与 [07](蓝图/Stage/07-验收与交接.md) 执行，停在 P4 评审点，不进入 P5。写域为 `projects/stage/` 的 render、asset、environment 及对应灯光面板、场景描述、storage、入口装配、必要测试工具与交接导航；允许向后兼容的 v1 `lights`/`environment` 扩展，保持旧文件及原机位语义，字段单位、默认值与验证写清。先保留 P1 原始画面基准，固定机位、分辨率、时间、曝光与采样，每次只改一项。完成 A41 同网格金属/布料粗糙度/法线方向/自发光固定镜头离屏对照与通道、颜色空间说明；A42 玻璃前后遮挡、镂空叶片、双面背面、斜边抗锯齿与拾取验证，说明透明排序限制；A43 方向光、点光、聚光分别可控，逐灯开关和阴影对照覆盖桌腿、杯底、墙角，记录偏移、漏光与支持范围；A44 HDRI 背景与照明独立、IBL 漫反射和镜面、曝光色调映射、粗糙度阶梯与环境旋转对照，灯光环境保存后重跑 A31 与 A34 两轮独立进程重开；按 07 记录既有 250 项与新增回归、实际结果和未测范围，提交交付报告。资料及证据隔离到 `workspace/tests/stage/P4/` 新目录，样本记录来源许可。冻结契约冲突、额外依赖或跨域需求按 01、07 提请总控。写域外不改 Studio、蓝图、规范或其他线；使用现有主目录，不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`、不覆盖旧证据。

## 2026-12-31 · Stage P3 R4 复验退回与 P3 R5 派工

**P3 R4 复验：243 passed / 0 failed / 0 ignored 与五组预检拒写覆盖接受，P3-R1-01-c 关闭；A31/A32 另存新根资产身份缺陷退回 R5，未放行 P4。** 总控独立复跑 R4 全量测试与 07 检查通过；但用独立进程只读重开 R4 正常另存样例 `workspace/tests/stage/P3/r4-run01/after/headless-normal-save-as/other/a.json` 确认 2 个资产均为缺失占位（`assets/chair.glb`、`assets/table.glb` 相对 other 根不存在，`other/assets` 不存在），原工程 A 与样例均未改动。根因：`persist::build_document` 对打开场景资产无条件复用旧相对路径，另存到新授权根后未按新根重算，导致新进程重开丢资源或误用同名不同资产。R5 派工：仅在原写域 `projects/stage` 局部整改；已加载资产在新根下能用合法相对路径表达时按资产身份重算，无法表达时写入前明确拒绝且不切换当前文档；不自动复制资产、不放宽越界限制；保留缺失占位与整工程移动语义；正常另存正例选同目录新文件或能覆盖源资产的合法新根并重开验证非占位、路径身份与对象变换一致，补同级空目录与同名不同资产反例；同步修正 R4 把跨根写出当正常另存的测试与报告，保留 `r4-run01` 原始记录与预检拒写覆盖；回归 UI、无头、另存后继续保存与原地重复保存。证据只写全新目录 `workspace/tests/stage/P3/r5-run01/`（保留全部旧证据），按 07 更新报告、交接、VALIDATION 与导航，根状态与计划仅追加本次退回与派工。写域、依赖与 Git 约束不变（不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`、不动 Studio/蓝图/规范/其他开发线）；停在 P3 评审点，不进入 P4。

## 2026-12-31 · Stage P3 R3 复验退回与 P3 R4 派工

**P3 R3 复验：P3-R1-01 其余项通过；P3-R1-01-c 缺一类失败证据退回 R4，未放行 P4。** 总控复跑 P3 R3 全量测试 235 passed / 0 failed / 0 ignored，stable fmt、`cargo check --workspace --all-targets --locked` 与 `git diff --check` 通过。退回项 P3-R1-01-c：需先实测 `open project/scene.json → set chair-a=-1.2,0,0,0,1,1,1 → save other/a.json → save → open project/scene.json` 是否存在“预检假定另存成功切换当前文档、运行时另存失败保留原文档却漏保护后续输入/输出”的缺口，并覆盖界面预期失败后继续（`!save` 或 `!click file-save` 后继续 `save`/`open`）与无头路径；要求不能假定路径可解析等于保存成功，需安全覆盖保存失败后保留原文档或无文档分支，不能只加资产根特判；保留正常另存、重复原地保存与既往证据。R4 派工：仅在原写域 `projects/stage` 局部整改，先以当前 R3 二进制在隔离副本用新建合成样本实测修复前反例，补回归测试与修复后对照，按 07 更新全新目录 `workspace/tests/stage/P3/r4-run01/` 证据（保留 `r3-run01` 及更早证据）、报告、交接与导航；根状态与计划仅追加本次退回与派工。写域、既有依赖限制与 Git 约束不变（不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`、不动 Studio/蓝图/规范/其他开发线）；停在 P3 评审点，不进入 P4。
## 2026-12-31 · Stage P3 R2 复验退回与 P3 R3 派工

**P3 R2 复验：P3-R1-02、03 接受并保留证据；P3-R1-01 退回 R3，未放行 P4。** 总控复跑 P3 R2 全量测试 230 passed / 0 failed / 0 ignored，stable fmt、`cargo check --workspace --all-targets --locked` 与 `git diff --check` 通过。退回的 P3-R1-01 三项：已有文档时界面 `click file-save` 未按当前文档原地保存纳入共享预检，点击保存后重新 `open` 同名场景被放行并被改写；原地保存豁免按路径追溯，同路径第二次保存会豁免首次保存之后重新 `open` 的同名输入；首次保存目标父目录缺失的 `NotFound` 被当作可更新目标，失败保存仍把目标记为当前文档，后续保存/点击绕过取证输出冲突（`evidence/steps.json` 被写入场景）。R3 派工：仅在原写域 `projects/stage` 局部整改，修复上述时序豁免、已有文档点击保存收集与父目录缺失判定；补回归测试并先实测反例，修复前反例与修复后对照均用隔离副本；按 07 更新全新目录 `workspace/tests/stage/P3/r3-run01/` 证据（保留 `r2-run01` 与更早证据）、报告、交接与导航；根状态与计划仅追加本次退回与派工。写域、依赖与 Git 约束不变（不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`、不动 Studio/蓝图/规范/其他开发线）；停在 P3 评审点，不进入 P4。
## 2026-12-31 · Stage P3 R1 复验退回与 P3 R2 派工

**总控 P3 R1 复验退回，按 P3 R2 局部整改，未放行 P4。** 派工要点：P3-R1-01 `session_run` 与脚本 I/O 预检仅豁免成功打开的当前文档原地保存；保存保护目标磁盘已有未知版本（不支持版本/损坏/未知目标不得覆盖）；界面脚本 open/relink/save 与无文档首次保存路径保护脚本、资产主文件、声明外部 buffer/贴图、报告与界面证据输出。P3-R1-02 `validate_author` 校验机位 ID 唯一与 `default_camera` 引用闭合；打开按有效默认机位恢复视角与 FOV、无默认机位才 `frame_bounds`；错误引用给出诊断且不替换现有会话；修正报告把 R1 cycle3 `frame_bounds` 误称默认机位的表述，并用同机位与自由临时镜头对照证据重做 A34。P3-R1-03 新建无文档场景的界面首次保存路径及操作/重开证据。各项提供修复前反例与修复后回归，按 07 更新全新目录 `workspace/tests/stage/P3/r2-run01/` 证据（保留 `r1-run01`）、报告、交接与导航；根状态与计划仅追加本次退回与派工。写域、既有依赖限制与 Git 约束不变；证据不覆盖旧目录，失败注入只对副本；停在 P3 评审点，不进入 P4。

## 2026-12-31 · ARP-10 检测直连 SHARP 8 完整权重复验

- 原版参考在 `workspace/tests/arp10-full`，独立运行在 `workspace/tests/arp-offline-uxl526f1`。两次网格、手动标记、设置、缩放一致。Blender 5.2.3 + ARP 3.78.46 使用同一组 MediaPipe 手指标记独立建骨、绑定，不覆盖 LEGACY 粒子检测。
- 首轮发现骨组顺序不一致，按原版参考父级更新肩、臂、颈控制骨并重建编辑顺序。膝深度恢复 Python 双精度中间值。nren 仍有 11 个原始权重超差顶点。复用 Blender 代理三角形与骨段定位到 211 个代理顶点超差。按 `meshlaplacian.cc` 独立判钝角，极小三角形余切截断不再影响面积分配，先累加 H。38653 点代理诊断原始和归一化峰差均 0。身体缓存改为 `arp-voxel-v4-spine-angle`。
- 最终 68 组顺序和成员集合一致，264466 个非零成员。nren 45863 点原始/归一化峰差 2.00421e-6 / 2.24559e-6，Petite 70241 点 2.08617e-6 / 2.32973e-6。两套数值均无超 1e-5 顶点。同位置重复组 nren 7295 组内部一致，Petite 14150 组中两对有微差，原版同样为 2904/54608、6315/57653。
- 两角色各 191 帧严格回放通过。另用相同历史 Blender 矩阵隔离完整权重差，LBS 共 22175864 顶点帧，nren 和 Petite 位置峰差分别 2.451e-7、2.103e-8 m。该项未重新求解动作。三组挂件 GPU 回读峰差 2.917e-6 m 以内。默认两库 400 通过、82 忽略，OpenVDB 403 通过、84 忽略，全目标检查通过。索引更新成功，检查仍有其他两处目录 2591 条脚本落位违规。
- ARP-10 整体仍未验收。nren7 分解失败保护通过，绑定未通过。保留 ARP-05 暂停的 HEAT_MAP 原判，未执行最终导出、面部联合写回或旧实现删除。限制 PATH 不等同于网络隔离。

## 2026-12-31 · ARP-07 至 10 原版分支及离线回归

- ARP-09 对象级 `bind_to_rig` 已接入 SHARP 和 VOXEL。三对象深度 6 的原版代理分别为 11372 和 41991 点。对象入口及 `bind_object_weights` 都按同一夹具比较 486 个顶点的完整权重。默认两库 352+45 通过、82 忽略，OpenVDB 两库 354+45 通过、84 忽略。两套离线全目标检查通过，单独重跑大网格 Decimate 通过。未据此验收非单位对象变换和所有选区组合。
- ARP-10 见 `workspace/tests/arp-offline-tdu78g41`。限制 PATH、无初始缓存，测试程序旁复制三个原生 DLL。nren6、Petite 带标注及无标注通过重开、撤选与 GPU 回读。130/154/130 个姿态的 CPU/GPU 峰差分别为 2.423e-6、7.346e-7、7.362e-7 m 以内。nren7 仍为 SparseLU 失败且未写确认方案。测试撤选恢复无方案深度。无标注的 Mixamo 源网格仅在原始逐点刚性头骨权重完整且当前为根骨占位时接至 ARP 头骨，这是导入兼容处理。独立测试不覆盖最终导出、完整 MediaPipe 流程或正式分发。
- 后续补测 ARP-09 两种体素各三组原版选区（选点、选骨、两者同时开启）均通过，完整权重容差 1e-5。非活动对象非均匀缩放并平移后以世界坐标输入，SHARP 6 代理 16987 点，两条路径都通过。OpenVDB 最新工作区库测试 357+45 通过，84 忽略。默认配置单独复验三组 SHARP 选区通过。上述结论不外推到任意局部坐标变换或其他平台的原生库分发。
- 身体命令行缺少下巴锚点时复用预览的下颌地标。`workspace/tests/arp-rig-cli-ads1db7q` 两样本分别对照 84 个自动标记和 68 根变形骨，几何均通过，端点最大差 3.725e-9。共同输入含 MediaPipe 手指标记，未比较原版粒子检测，解剖链父级差异另列。`workspace/tests/arp-offline-ikfvsriy` 仅附原生库与身体、手部检测模型，两个样本标记和骨数据与前者严格相等。默认配置 `workspace/tests/arp-offline-206x790c` 和原生配置三组 GPU 回读结论相同。两模型每个 191 帧专项已复验通过。
- ARP-09 首期蒙皮参数待办已完成。ARP-10 尚未整体验收。`workspace/tests/arp-offline-lfowqfeq` 的 `offline_detect_to_skin` 以本次 MediaPipe 标记生成编辑骨并直接运行 SHARP 8，nren 45863、Petite 70241 个身体顶点均有正权重，68 组，有限且非负。此项检查覆盖率，不代替 Blender 完整权重对照。独立进程限制 PATH 和资源根，MediaPipe Clearcut 报连接失败 12002，检测及求解仍完成，不代表无网络请求。原版 3.7 HEAT_MAP 偏差继续按 ARP-05 暂停，最终导出、FaceIt 写回及旧实现移除均未执行。
- Studio 索引更新后 `check` 剩余 `workspace/tests/mesh-encoder-1230` 185 条和 `workspace/tests/validator-abc` 2406 条脚本落位违规，未改动其他任务文件。

- ARP-07 挂件随动与失败恢复已复验。Petite 154 姿态、nren 混合及恢复各 130 姿态，非主体加权点 GPU/CPU 最大差 2.423e-6 m 以内。原版同样存在肩部权重跳变，173° 前举局部拉伸 17.07 倍，未消除穿插。
- ARP-08 多段颈部五步切换、双侧 FK 脚趾六种开关和左右不对称 84 变形骨生成通过原版夹具。另有四组脊柱 3–6 段、不同颈肩、扭转与手指组合（90/105/61/84 根变形骨）通过。`group_update.rs` 覆盖 secondary NONE 的脊柱组重命名、左臂右腿扭转 1↔2 组和权重更新，输入为世界空间姿态骨。三指异常确认为探针多传食指与中指标记。按 LEGACY 实际检测命名采集 1/2/3 指与 STRAIGHT、MODEL_FIT 肩部六组，37/43/51 根变形骨均通过。脊柱连续 6→4→4→5→3 含 grid_align、preserve_shape、bottom 及肩颈改挂通过，删除父骨时按 Blender 清除连接。四肢独立 1–4 段连续四步，受检骨数量 18→30→30→30→18，移除控制骨父级缺失豁免后六项 pipeline_fixture 均通过。ARP-08 首期人形参数样本验收完成，未纳入高级 BENDY 或控制器外观。
- ARP-09 HEAT_MAP 选中骨、选中顶点及组合通过。组合含 Split Parts、三项 Improve 和阈值等号。超阈值三角网格按原版 Decimate 比例 0.2 折叠并回传。规则与扰动两组 320 面均减至 64 面，坐标峰差 0。另以默认阈值 70000 验证 81920→16384 面，代理 8194 点，逐点误差小于 1e-6，三角形顺序一致，原始 40962 点、67 组权重通过 1e-5。尚未涵盖任意多边形及所有边界拓扑。可选 OpenVDB 构建支持单位缩放 VOXEL 小网格，3/7/9 三档 32208 点逐点峰差 0、面序一致。合成身体 162 点、67 组，37312 点代理，完整权重峰差 1.267e-7 以内。超过 70000 面后两种引擎共用 `voxel_merge.rs`。VOXEL 90070 面五轮合并至 55112 面，逐轮计数、最终坐标和面序一致。另一合成身体 103670 面七轮合并至 53446 面，最终权重峰差 9.686e-8 以内。三对象 HEAT_MAP 按视图层顺序绑定，父级、活动对象、顶点组和权重通过。三对象 SHARP 6 原版合并次序为活动对象在前，486 点、960 面，11372 个代理点，三对象各 67 组回传通过。原生库部署另验。默认构建未启用 OpenVDB。
- SHARP 深度 8 从 141310 面合并至 40911 点、66695 面，拓扑含三角化通过。修正 B-Bone 静止递推与插值，保护 DualCon 共享表。单独串行求解仍有 2/8 次超差。Blender 5.2.3 同输入绑定于本机逻辑核 0 和 18 时，骨段和拓扑一致，顶点 33 的 foot.r 相差 0.00046289。Studio 身体专用 Eigen 在 Windows 混合核上统一采用性能核缓存布局，六个逻辑核解指纹相同，对固定原版样本权重峰差 1.013279e-6。缓存键 `arp-voxel-v3-rest-merge-lu`。该结论仅覆盖本机与已测样本。
- ARP-10 进行中。仅保留系统和 OpenVDB、TBB 目录的 PATH 下直接运行测试程序，双角色严格动作和 Petite 挂件 GPU 回读通过。该测试不排除绝对路径调用，未证明净机首开全流程。3.7 历史超差保留，不能判定整个移植通过。

## 2026-12-31 · ARP-05 / 06 原版 Sharp 完整权重与单指归因

Blender 5.2.3 原版重绑，nren 深度 8、Petite 深度 7。归一化全权重最大差 7.851e-6、1.885e-6 以内，15905、29979 个重复位置顶点均通过 1e-5。nren 使用独立原版 68 根变形骨端点与 Roll 复测同样通过。固定原版动作矩阵，39 帧线性蒙皮的权重引起峰差分别 0.000203、0.000211 mm 以内。原版与 Studio 邻指筛查均为 nren 119 对、7.737448 mm，Petite 514 对、16.179857 mm。nren 45572 和 28435 各 7 个邻域含自身，靠近小指第二节，原版无名指权重合计约 87.97%、69.56%。几何筛查不代替人工分区。ARP-06 完成，局部实验保持关闭。ARP-05 中 3.7 HEAT_MAP 仍按既有不追查约定保留 4143/45863 超差，不能以 Sharp 通过替代。

## 2026-12-31 · ARP-02 至 04 默认人形采样验收

Petite、nren 各 191 帧（十组 149 帧及四肢 IK 42 帧），68 根变形骨。自算轴线性蒙皮最大差分别为左脚 auto 第 42098 点 0.074283 mm、左手第 5 帧第 43822 点 0.090324 mm。切换峰值为左脚 return 0.001730 mm、左手 reverse_ik 0.067530 mm。两角色 17 帧 dq1231 的 CPU/GPU 保持体积重新回读通过。加载 nren 的控制器位置最大差 0.088280 mm，轴向量 0.000894 以内。核心库 337 通过、57 忽略，专项另跑。以上验收覆盖默认输入下驱动与约束的变形结果，未逐通道验收全部辅助骨、控制器外观或独立绑定。原版 134 条驱动中 36 条无效均为 custom_shape_scale。

## 2026-12-31 · ARP-01 静止轴复验通过，ARP-02 动态覆盖核查中

当前 Studio 自算轴回放取代下方 Petite 左臂第 5、10 帧仍超差的旧结论。Petite 左手组顶点最大差 0.001134 mm，全组最大 0.074283 mm。nren 左手组及全组最大 0.090324 mm。均低于 0.1 mm。使用已有原版采样，没有替换静止轴。核心库常规 336 通过、56 忽略，另跑两角色专项均通过。17 帧复合动作与 24 帧切换通过不代表覆盖全部控制器、约束或独立绑定。

## 2026-12-31 · 独立蒙皮检测入口与局部择优

标注模式右侧第四枚放大镜打开手动检测抽屉，已移出身体绑定。Petite 副本实测点击、154 姿态报告与关闭。分区域选择仅在隔离测试中运行，袖片八圈 270 顶点、522 面。123 姿态筛选联合优化，31 个留出姿态通过，历史相交 59→62 面、急折 14→15 边，回退原权重。未接入正式修复。

## 2026-12-31 · ARP 新骨架保持体积与单指牵连对照

默认权重下两角色各 17 帧，共 1,973,768 顶点帧。Studio 矩阵对 Blender 保持体积输出最大差（CPU / GPU，mm）为 Petite 0.002087 / 0.002117，nren 0.052856 / 0.052830。GPU 与 CPU 差低于 0.000722 mm。仅验证投影前位置。

单指弯曲减复位，按静止第二指节几何筛点，原版动作矩阵配 Studio 线性蒙皮。其他指位移超过 1 mm 的顶点动作对，Petite 深度 7 默认到局部实验 514 → 0，峰值 16.179857 → 0.086036 mm。nren 深度 8 为 119 → 2，峰值 7.737448 → 8.833109 mm。诊断范围不等于人工分区，1 mm 只用于筛查。局部绑定保持默认关闭。核心 336 通过、56 忽略。

## 2026-12-31 · 手动蒙皮质量检测增加穿插与急折

已绑定衣物及待分类挂件与身体做严格三角面横穿检测，排除静止已相交的挂件面。网格内共享索引且仅有两邻面的边，静止法线夹角 <60°、动作后 >150° 记为疑似急折。报告支持峰值姿态预览，红色仍只标边长与面积超限。Petite 154 姿态耗时 6.68 秒，其中 CPU 专项 5.81 秒，12 个待分类网格含头发，静止相交 2907 面。上衣 #13 新增穿插峰值 400 面，急折峰值 51 边。无自动运行、修复或写回。未验桌面点击。

## 2026-12-31 · Petite 衣物补全与肩部相交隔离对照

仅测试编译。固定 154 姿态，240 面肩部静止横穿均为零。A/B/C/D 发生横穿的姿态 10/4/5/5，去重面 166/124/120/120，历史姿态相交面 59/0/0/0。329 条静止相邻法线夹角小于 60° 的内部边中，变形后超过 150° 的边为 21/1/3/3。严格横穿不覆盖完全埋入、共面接触及帧间碰撞。C/D 同快照，D 按论文混合能量补全，上衣和短裤分别新增/消除 1406/1883、486/517 个报警面。短裤截负前最低 -0.518，肩部无额外改善，不启用默认替换。

## 2026-12-31 · Stage P2 R3 复验通过与 P3 R1 派工

**P2 R3 通过，放行 P3 A31–A34。** GPT 用 cargo +1.100.0 check/test --locked 复跑 203/0/0，stable fmt、diff/cached 通过；外部文件冲突拒写，ui-r3-final 蓝轴越界 156 到 0，拖动撤销与取消回到 14/1，证据 workspace/tests/stage/P2/r3-run01/；索引外部错误 Stage 0，Studio --check 与三份 artifacts 哈希未测。本轮派工为 P3 R1（A31–A34），写域为 projects/stage 的 storage/、资产定位、编辑器打开保存命令、必要入口装配、测试、验证工具、导航和交接报告，证据写入全新目录 workspace/tests/stage/P3/r1-run01/，停在 P3 评审点，不进入 P4。详见 [实施计划](TODO-实施计划.md) 的 Stage P3 派工单。

## 2026-12-31 · Stage P2 R2 总控复验退回与 P2 R3 派工

**总控 P2 R2 复验退回，按 P2 R3 局部整改，未放行 P3。** 派工要点：P2-R2-01 `src/session_run.rs` 的 preflight 只收集脚本与 ImportAsset 主文件，遗漏 glTF 外部 buffer 与图片，而 run 在脚本失败时也会 write_atomic 写报告，`--report` 指向外部 bin 或贴图会覆盖输入，违反 P1-R1-01；要求对齐 `main.rs` 的 declared_external_inputs 与文件身份预检，并检查 UI 取证输出 steps.json 等是否有同类问题并保护。P2-R2-02 `r2-run01/ui-final/step-28.png` 蓝轴从视口左缘 x309 溢出绘到层级面板 x239，要求把三轴叠加裁剪到视口，补同位置截图与边缘拾取验证。补跑 drag-real 验证实际拖动与取消，保留 UI 退出码。各项只用全新可丢弃样本复现，保留前后摘要，成功/失败、硬链接及正常报告回归；按 07 重跑，旧证据不覆盖。更新交接报告及 STATUS、TODO 仅追加本次退回与派工。此前写域及 Git 约束不变，停在 P2 评审点。

## 2026-12-31 · Stage P2 R1 总控退回与 P2 R2 派工

**总控退回 P2 R1，按 P2 R2 处理，未放行 P3。** 派工要点：P2-R1-01 group 先新增组改父级再分解世界矩阵，非均匀缩放父节点下旋转子节点会产生剪切，失败可能留下组和错误父级，要求多成员中途失败也完全原子（矩阵、层级、选择、历史均不变）；P2-R1-02 导入后 undo 只恢复 Scene 不恢复 session.assets，导致同 ID 再导入失败，要求补撤销、重做、换源重导入与重做分支废弃，保证两处资产表一致；P2-R1-03 duplicate 缺少锁定检查，禁止在锁定父级下通过复制子节点新增成员，与 UI 对齐；P2-R1-04 九项显示值四位小数全量回写导致失焦未改也可能改变其他分量并产生历史，且四元数点积阈值会吞掉 0.1 度旋转，要求只改输入分量、未改失焦无历史、小角度可提交；P2-R1-05 补 A21 同批命令双模式与完整快照检查、实际 UI 事件派发层验证（可用框架事件测试，不操控用户桌面），确认截图步骤与断言吻合及进程退出码。各项提供修复前反例与修复后回归；重跑 07 含 cached diff 与 P0/P1 回归，明确 Stage 对应检查入口与 artifacts 缺口，不改 Studio；修正报告第 10 节危险整文件 checkout（会抹掉 P1 未提交改动），写明按差异保留、不实际执行。总控裁定：固定版本 gpui-kit、语义轴色与固定尺寸本轮接受，快捷键保留非键盘入口。保留原样本与证据，写域和 Git 约束不变，根状态与计划仅追加总控 R1 退回及 R2 派工，停在评审点。

## 2026-12-31 · Stage P1 总控复核 R2

**P1 R2 通过，放行 P2 A21–A24。** GPT 复跑 `cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked` 117/0/0。`workspace/tests/stage/P1/review0252/` 中 321x181 清屏退出 0，nested.png 与 nested.png/report.json 冲突退出 1 且无残留。A13 追加 another=同源椅子，第三实例移除后 5 逻辑 4 物理 8/8/4，与 review0113/base.png 差 0 像素；独立副本 9/9/5。索引检查退出 1 仅外部 2591 条，Stage 0，单列例外。无 GPU 未测，KayKit 限本地。本轮派工为 P2 R1（A21–A24），写域为 Stage 的 editor、app、基础 spatial、必要场景命令与入口装配、测试、导航与报告，证据写入全新目录 `workspace/tests/stage/P2/`，停在 P2 评审点。详见 [实施计划](TODO-实施计划.md) 的 Stage P2 派工单。

## 2026-12-31 · Stage P1 总控复核 R1

**退回修改，暂不放行 P2。** A11–A14 标准样例复现，96/96 测试通过。新增复验证实输出可覆盖输入模型、报告可覆盖图片，且同路径不同 ID 重复上传 GPU。详见 [实施计划](TODO-实施计划.md) 的 Stage P1 R2 整改单。P0 结论不变。

## 2026-12-30 · Stage P0 总控复核 R2

**P0 通过，放行 P1 静态多模型同屏。** 本条取代下方 R1 的停止决定。三项整改复验通过，29/29 测试通过。仓库索引 check 仍因非 Stage 测试目录退出 1，本轮单列例外，未将该命令记为成功。P1 范围和复验证据见 [实施计划](TODO-实施计划.md) 的 Stage P0 R2 条目。

## 2026-12-30 · Stage P0 总控复核 R1

**退回修改，P1 未放行。** A01 依赖调查通过。A02 独立编译与 CLI 正常，索引更新成功，仓库级脚本检查受 Stage 外测试目录阻塞。A03 Vulkan 清屏全图通过，临时文件冲突复现数据丢失。整改及复测见 [实施计划](TODO-实施计划.md) 的 Stage P0 R1。

## 2026-12-30 · Petite 绑定策略 A/B/C 隔离对照

相同网格、154 组固定姿态和历史矩阵。A 全联合、B 头发刚性跟头、C 头发刚性跟头且衣物 Surface。上衣 35191–35192 峰值分别为 17.07、1.06、1.01 倍，固定五环 240 面拉伸报警 31/0/0，压缩报警 60/215/206，任一指标报警 75/215/206。身体、上衣、短裤合计报警 35196/35713/34715 面。B、C 均增加局部压缩，未切换默认策略。刚性头发零报警不能验证跟随自然或不穿插。Epic 尚未实施。

## 2026-12-30 · 袖片多顶点联合求解实验

仅隔离测试。Petite 袖片 428 组邻域三轮搜索，123 姿态求解后目标边峰值 15.28 倍，31 留出姿态新增 5 次报警。154 姿态全部参与求解后峰值 15.13 倍，独立历史姿态仍有 8.50 倍并新增 1 次报警。两组均回退，未写正式权重。测试验证候选打包后逐点变形与求解一致。

## 2026-12-30 · 袖片局部修复隔离实验

仅测试编译，未接入界面或绑定。Petite 目标边 35191–35192 在 154 姿态的最大拉伸从 17.07 倍降至局部平滑 5.98、调和重建 1.56，但分别新增 622、1392 个面×姿态×指标报警。逐组限制方案调整 24 点，峰值 16.45 倍，新增 0、消除 22，历史姿态仍有 9.26 倍。尚无可接受的自动修复方案，保留原始权重。

## 2026-12-30 · Skin Validator 权重诊断

右侧手动检测在每个报警面的边长拉伸和压缩峰值姿态回放，按网格去重，按类展示变形最严重的一条边及预览。检查单骨权重差 ≥ 25 个百分点、近直线三点按边长插值偏差 ≥ 15 个百分点，以及孤立远骨试除后形变减轻的疑似串扰。只读启发式筛查，不覆盖仅面积报警、连续大片串扰或所有动作的每条边。Petite 上衣 35191–35192 命中突变和衰减，左臂前举 173° 拉伸 17.07 倍。未启用自动修复。

## 2026-12-30 · Skin Validator 手动检测第一版

标注抽屉的身体绑定页可手动检测当前绑定。使用基础网格、完整 ARP 权重及笔刷覆盖，逐姿态测三角面边长与面积双向倍率，按部件和指标列出峰值并临时预览。GPU 计算配合敏感面 CPU 复核，失败回退多线程 CPU。未接入绑定流程，不写权重。阈值报警只提示形变风险，尚未覆盖碰撞、接缝、串扰、翻面和体积专项诊断。Petite 154 个测试姿态，历史矩阵另测同一袖片边 9.67 倍。

## 2026-12-31 · Petite 左肘两帧超差解决，双角色独立回放通过

Studio 自生成骨架与原版动作对照，Petite 左手 11 帧最大顶点差 0.001134 mm，原第 5、10 帧已过 0.1 mm 验收线。nren 左手最大差由 0.046213 增至 0.090324 mm，仍达标，后续关注。两角色各 97 帧专项均通过。model-core 常规测试 336 通过、56 忽略。此次未重新验收 GPU 保持体积和最终视觉效果。

## 2026-12-31 · ARP 极向平面与静止轴隔离

默认双段 IK 已按根骨静止 X 轴投影保留弯曲平面偏角。核心常规测试 334 通过，56 忽略。nren 独立回放通过。Petite 使用原版静止轴的诊断回放通过，左手组最大 0.001034 mm。Studio 自算轴第 5、10 帧顶点 26964 仍为 0.103935、0.101983 mm，较前次略增，未通过 0.1 mm。继续核对 arm_ref 的 Roll 生成。

## 2026-12-30 · Petite FK 切换与模式组通过，左臂 IK 两帧仍超差

ARP normalized 改用共享长度倒数相乘。Petite 自算轴切换组 24 帧最大 0.086887 mm，模式组 16 帧最大 0.086757 mm，nren 全回放通过。左臂 IK 5/10 帧最大 0.103721/0.101572 mm，原阈值 0.1 mm。更正顶点 26964 的影响骨，按骨索引查表为 forearm_stretch.l 51% 与 arm_stretch.l 49%。原版第 5 帧肘点偏离目标极向平面约 0.093 mm，需对照极向角和上臂静止轴。单独的左侧叉积归一化仍有浮点舍入差，不能视为逐位一致。

## 2026-12-30 · Petite 跨模型动作回放归因（未通过）

修正回放使用固定角色控制器坐标的问题。Petite 默认静止轴下，左手 FK 切换点 40428 仍差 0.101020 mm，模式组最大 0.101123 mm。独立诊断 `arp_reference_axes_replay` 仅替换变形骨静止轴，保留 Studio 骨端点、权重与动作求值，切换组最大降到 0.087293 mm。左手 IK 第 5、10 帧顶点 26964 在两种条件下均超 0.1 mm，默认轴最大 0.104208 mm，右手和双脚逐肢组通过。未更改运行时或验收阈值。

## 2026-12-30 · ARP 保持体积 GPU 逐点回读（阶段 4 部分）

nren-12_preview 的 dq17 基准在 RTX 3050 Laptop Vulkan 上通过。计算入口调用原 character.wgsl 的 fetch_vertex 和 pose_vertex，形态键置零，按测试数据重建顶点与权重缓冲。普通槽位 699,890 点次，扩展行 79,781 点次。相对 Blender 网格，使用原版矩阵最大差 0.001422 mm，Studio 矩阵最大差 0.044247 mm，GPU 与 CPU 最大差 0.000610 mm 以内。未覆盖实际工程缓冲上传、光栅化、法线和非零形态键。只新增回归测试。

Petite-01-game 使用工程已加载的身体和手部标注重建，70,241 点含 4,677 扩展行，17 帧 GPU 原矩阵、Studio 矩阵、GPU 对 CPU 最大差依次为 0.002107、0.096033、0.000727 mm 以内，专项通过。另测线性蒙皮 switch/hand_l/fk 在 40428 顶点达 0.10102021 mm，单骨 c_ring3.l 权重 1，超过 0.1 mm，后续帧未验收。role-1 隔离副本自动标记找不到双脚，尚未进入 GPU 验收。

## 2026-12-30 · ARP 保持体积逐点对照（阶段 4 部分）

nren-12_preview 全身连续 17 帧，每帧 45,863 个身体顶点，含 4,693 行超过四项影响。Blender 5.2.3 原版 ARP 骨架挂载同点同权重的 Armature 保持体积修改器，读取求值后坐标。视口 CPU `JointsUniform::position` 使用 Blender 矩阵最大误差 0.001393 mm，使用 Studio 自算矩阵最大误差 0.044255 mm，分别通过 0.01 和 0.1 mm 阈值。未验证 GPU 直接输出、非均匀缩放、独立生成权重或跨模型。未改运行时算法。

## 2026-12-30 · ARP 连续复合姿态（阶段 4 部分）

nren-12_preview 17 帧转身下蹲、双臂抬起旋腕、双手抓握、抬左脚与双腿扭转往返通过。68 根变形骨、45,863 个身体顶点逐帧对照，最大位置差 0.04191 mm，旋转矩阵元素差 0.000415，同权重线性蒙皮顶点差 0.04417 mm 以内。8 对往返帧 Rust 骨位置漂移最大 0.000505 mm。仅扩充采样与测试，未修改运行时。仍需独立验证 Blender 保持体积实际网格与跨模型动作。

## 2026-12-30 · ARP 非零扭转切换与拇指多轴（阶段 4 部分）

nren-12_preview 连续 IK/FK 端点切换 24 帧及双侧拇指外展、轴转、对掌、捏合姿态与复位 10 帧均通过原版对照。每帧 68 骨和 45,863 个同权重线性蒙皮顶点，最大顶点差分别 0.07497 mm、0.02175 mm。切换沿用已有求值器，新增逐指节 XYZ 求值并接入现有对掌滑杆，保留原角度映射。未验证中间混合值、自动姿态匹配、指尖实际接触、跨模型或双四元数形变。

## 2026-12-30 · ARP 默认四肢扭转（阶段 4 部分）

核心求值接入肩部 arm_twist、上臂偏移骨局部 Y 旋转和大腿 thigh_twist。nren-12_preview 双侧上肢 14 组、下肢 10 组原版 IK 对照通过，包括手腕旋前旋后、抬臂耸肩、抬腿转脚、反向和复位。68 骨及 45,863 个同权重线性蒙皮顶点，最大骨位置差 0.04438 mm，旋转元素差 0.000409 以内，顶点差 0.04591 mm。新增通道尚无独立视口输入，未验证非零偏移下 FK 切换、跨模型和双四元数形变。

## 2026-12-30 · ARP 默认五指局部 X 求值（阶段 4 部分）

左右手逐节 FK、bend_all、fingers_grasp 和首节 X 缩放驱动在 nren-12_preview 上通过 22 帧原版对照。68 骨与 45,863 个同权重线性蒙皮顶点的最大骨位置差 0.02016 mm、旋转矩阵元素差 0.000409 以内、顶点差 0.02175 mm。现有弯曲滑杆通过完整指链的 FK 路径，保留原角度映射、拇指对掌和残缺链处理。附加驱动尚无独立界面，未验收多轴对掌、跨模型、双四元数和邻指权重牵连。

## 2026-12-30 · ARP 视口保持体积与身体标注保存

移除身体页手动重算按钮，身体标注改动保存后仍自动更新。ARP 视口和离屏渲染默认双四元数蒙皮，拾取和笔刷同步，GLB 导出不变。Blender 5.2.3 双骨等权扭转平移与 Rust 对照在 1e-5 内。Petite 抬臂同权重 GPU 对照有 15921 像素不同，尚未验收真实角色逐点和非均匀缩放。旧 petite_arm_gpu 指定基线 5669 与新隔离副本 3478 不符，保留原断言。

2026-12-30　局部手部实验仍默认关闭。使用 Studio 控制器矩阵离线复算，nren 双手五指满弯异常边在线性蒙皮下 98 → 5，按保体积着色器公式 127 → 5。剩余 5 条均与拇指单弯重合。右食指旧模拟新增边在四档控制器屈曲下未复现。尚未验收 GPU 实际画面，虎口平滑未采用。

2026-12-30　ARP 局部手部绑定处于实验阶段，默认关闭。全身深度 8 时可用 `MBS_LOCAL_HAND_BIND=1` 按侧筛查，局部深度 7 仅重分配四根长指的权重。nren-12_preview 固定角度模拟握拳异常边合计 80 → 11，右食指单弯 1 → 2，role-1 未触发。尚需真实动作与跨拓扑验收。

## 2026-12-30 · 独立手部裁切求解（仅离线）

两模型按正式手部分区加前臂缓冲裁切、封口，Blender SHARP 局部 6/7 骨热及回传，按腕部渐变合并。nren-12_preview 整手局部 7 双手算子合计 1.245 秒，单弯中指超两倍边 332→0，五指同时弯曲 80→19。role-1 五指同时弯曲仍为 0。两模型拇指关节点绕数约 1，拇指单弯仍有拉伸。候选末节邻指权重 P95 超 5% 在这四手区分出 nren 双手。正式 Rust 未接入，未验收真实动作、导出四槽和跨模型阈值。

## 2026-12-30 · 深度 9 和 Blender 对照（仅实验）

正式版继续沿用原策略。nren-12_preview 深度 9 异常指尖邻指均重降至三位小数 0，模拟弯曲两倍以上拉伸边由 80 降到 19，最大倍率 11.844 降至 2.789。role-1 两档均无超两倍边。全身体素耗时约增加到 6 倍。Blender 原生算子复现上述趋势，未跑完整插件。仅混合四长指的离线试验剩 10 条，最大 6.897 倍，仍需独立验证手部局部求解和拇指。未改正式绑定、工程配置和标注。

## 2026-12-30 · 深度 8 骨热并行和指间牵连

大网格 ARP 骨热共享只读 SparseLU 分解，按独立右端项最多四路求解，FaceIt 的允许 QR 路径保持串行。两模型三轮无缓存重绑数据与串行版一致。离线线性蒙皮弯曲压力测试发现 nren-12_preview 仍有明显邻指牵连，右手无名指末端 40 点平均 72.1% 权重来自中指。掌外截取原网格四根长指各自分离，深度 8 SHARP 代理左侧仅两片、右侧一片。待进一步区分骨热和回传影响，未改绑定深度或修权重。尚未完成真实动作目视验收。

## 2026-12-30 · ARP 指骨权重覆盖

双手齐全且无已保存绑定方案时，视口和导出使用 SHARP 深度 8。其余无方案模型沿用 7，已有方案尊重原深度。role-1 和 nren-12_preview 的旧缓存副本重算后四手均 15/15，标注和骨架不变。首次升级耗时约 9 秒，重开约 1.6–2.4 秒。覆盖数不代表动作质量，nren 左小指中节仍需屈伸验收。

## 2026-12-30 · 首次面部标注同步

首次自动识别回读正式地标，独立更新面部视口与保存基线。身体重载保留面部草稿，手动面部预览不改身体点。缺失检查按 72 个基础索引去重，读取错误与缺失分开。Studio 调试 90 项、核心库 328 项通过，Petite-01-game 隔离副本重复读取 72+2 点一致。未做实际窗口首次导入交互验收。

## 2026-12-30 · GUI 打开性能与 GPU 底色复用

同设备同尺寸相同有序像素共用只读底色数组及 mip，最后使用者释放后不保留强引用。可写网格、光照与绑定组独立。面部取景重试保持会话内同一检测器，两个工作线程后台释放。Console 性能项覆盖预识别、初始绑定、渲染接单至首帧、后台贴图、面部、手指与 ARP 更新。role-1 实测复用，nren-12_preview 主视口和离屏分辨率不同未复用。两模型手指有效骨不足提示仍需排查。

## 2026-12-30 · 工程贴图缓存

同步取景与渐进加载已接入工程 cache/textures，按图像索引和尺寸分槽，校验原图、格式、算法版本、尺寸与 RGBA8 像素。512、1024、2048 三档分别保留最多 64、32、16 个槽，超限直接解码。损坏或写入失败回退原路径。两模型 CLI 同输入结果一致。未验证 GUI 端到端耗时，已有标注时连续重识别的坐标变化可独立复现。

## 2026-12-30 · 打开模型补识别与底部 Console

Studio 打开 GLB 时按工程数据补识别，缺失身体标注先离屏取景再装配 ARP，已有身体文件仍由加载器严格校验。面部和手指按组处理，异常数据保留并报告。ARP 体素权重缓存按拟合骨架、分区、联合网格和求解参数校验。状态栏右侧显示任务，点击展开全宽 Console，支持高度调整、收起、异常过滤、跟随与复制。时间轴仅保留在交互原型中。原生拖动与切换模型连续操作待人工验收。

## 2026-12-30 · ARP 默认脚 IK 组合回放

`solve_arp_foot_ik` 接收脚 IK 局部位移、旋转、滚转游标与脚趾旋转，膝极点跟随滚转前的父控制骨。nren-12_preview 隔离工程 `pose-foot-combos.json` 双侧 8 组通过（抬腿侧翻、下蹲踮脚、转身抬脚、抬腿前掌与脚趾联动）。68 骨、45,863 顶点同权重回放，按骨架空间最大位置差 0.00002627、矩阵元素差 0.00075129、顶点差 0.00002757；旧 10/6 组通过。未接视口滚转游标，未验其他模型及 roll-break。

## 2026-12-30 · ARP 脊柱控制器映射修复

Studio 控制器表原先将 `spine_01` 和 `spine_02` 的驱动骨分别错误映射为后续脊柱骨，导致腰部与背部控制混入胸部链。现已按 Blender ARP 默认三节变形骨修正为 `spine_01.x`、`spine_02.x`、`spine_03.x`，并新增控制器表回归断言。`model-core` 完整调试测试通过，未编译 Release。该修复只校正控制器映射，尚未完成原版姿态依赖、约束栈和连续交互的全量对照。

头颈与肩部联动已用 Blender ARP 原版新增 12 组姿态采样覆盖，包括左右看、低头、抬头、侧倾、颈部三轴旋转、左右肩旋转、上身组合及转身抬臂。使用同一 nren 隔离工程回放时，68 根 ARP 变形骨与 45,863 个身体顶点通过原有矩阵和逐顶点阈值，最大骨头位置差 0.02196 mm、旋转矩阵元素差 0.000762、顶点差 0.02480 mm。Studio 控制器表补齐 `neck`、`shoulder_l`、`shoulder_r` 三个入口，控制器总数由 27 增至 30。已加静止骨位置预检，旧 pose-modes.json 四组动作也通过。连续视口交互和其他模型仍待验收。脚部控制复核已纠正输入入口。ARP 的脚跟滚转与脚掌侧摆由 `c_foot_roll_cursor` 的局部位移驱动，`foot_roll` 自身旋转不会直接驱动变形骨。`foot_bank_01/02` 使用局部 Z 位移到局部 Y 旋转的 TRANSFORM + LIMIT_ROTATION，`foot_heel` 等控制再联动 `foot_ik` 的 COPY_LOCATION、TRACK_TO 和 LOCKED_TRACK，脚趾由 `c_toes_ik` 驱动。

## 2026-12-30 · ARP 脚部默认 IK 求值专项

`arp_foot.rs` 已实现四支点顺序求值、脚趾独立旋转并复用脚踝追踪。膝盖极点跟随游标上游的 `c_foot_ik`。nren 配套工程 `pose-foot-ten.json` 双侧正反侧翻、脚跟、前掌和脚趾十组与旧 `pose-foot-cursor2.json` 六组分别通过四支点、68 骨和 45,863 顶点比较。按原版尺度最大位置差 0.02017 mm、旋转元素差 0.000736 以内、相同权重顶点差 0.02177 mm。

脚部支点参数已改由 Studio 按 ARP 原版 `_set_transform_constraints`（`auto_rig.py` 8619-8698）与 `auto_rig_datas_export.py` 参数表从 `build_rig` 的骨架自动生成（`arp/foot_roll.rs`），不再从 Blender 采样复制。逐行核对补齐了原版 `align_feet` 中三根 bank/heel 支点骨从 `*_ref` 拷贝几何（17005-17007）和 `align_toes` 中 `toes_end` 支点骨对齐（17042-17047）。新增 `arp_foot_roll_params_match_blender` 逐值对照四支点中心、轴、位移范围、旋转输出、限制与外推标志，误差 < 1e-4；十组与旧六组脚部动作、全部上身与躯干回放均改用 Studio 自生成参数并通过。仅验证脚 IK 主控中立、默认无 roll-break；视口游标、组合控制及其他模型待接入或验证。

## 2026-12-30 · nren 体素联合绑定超时

旧混合测试 Sharp 7 重建 19412 点，Blender 原版返回 93689 行空权重。Studio SparseLU 失败后进入额外 SparseQR，ARP 现按原版返回分解错误，保留其他面部调用行为。分段骨按 Blender WEIGHT_ADD 限幅。工程方案 `voxel_resolution` 支持 6/7/8，旧方案默认 7，不自动降级。Sharp 6 混合测试联合部分 93689 点最大差 6.58e-7，完整流程 4.63 秒。正式标注副本衣鞋全自动 101214 点最大差 1.79e-6，原版 Sharp 7 在该配置主衣有 540 个空权重点。nren 已放置全自动 Sharp 6 草稿，未确认。未新增界面控件。

## 2026-12-30 · Petite 整链与衣物相交复核

`petite_pose_sweep` 导出七组姿态的控制目标及蒙皮矩阵。Blender 侧保留模板连接，使用参考骨及完整 `arp.match_to_rig`，单独调用四肢对齐函数的旧采样有右肘、右膝静止偏差，不用于整链验收。68 根变形骨、153101 个身体及衣物顶点按两端独立权重和矩阵进行归一化线性蒙皮回放，最大差约 0.01227 mm。短裤与身体七组均无相交，上衣对身体相交三角形对数两端均为静止 0、水平 190、斜举 620、过顶 2445、前伸 1136、屈肘 640、下蹲 875。斜举和过顶的集合对称差分别为 4 和 2 对。不可据数量推断可见面积。结果在 `workspace/tests/petite-arm-1229/chains-1230/audit.json`。未改正式姿态行为。

## 2026-12-30 · 合并牙齿跟随及手腕原版对照

无兼容原始蒙皮时，已确认的合并牙齿按现有局部分区复用头骨与下颌绑定。Petite 骨盆平移后 83,691 个口腔顶点相对头部最大误差 0.000134 mm 以内。五视角下蹲牙齿脱离消失。此处仅为身体骨架下的挂接，未移植 ARP 面部专用牙骨。Blender 5.2.3 原版 ARP 对齐 Petite 后，以 Studio 双手五组平移目标复测，手腕最大位置差 0.00568 mm，双方手掌世界朝向均保持不变。

## 2026-12-30 · ARP 身体与 Auto 衣物联合体素绑定

身体和 Auto 挂件共用 Sharp 7 体素代理。各衣物分别从清理后的代理回传，最近点等距时保留本对象上次命中。Petite-01-game 与 Blender 原版 ARP 同骨架对照，身体、短裤、上衣共 153,101 顶点，四项截断前最大权重绝对差分别为 1.64e-6、2.50e-7、9.55e-7 以内，均低于 1e-4。GPU 使用完整权重，水平抬臂左右肩最大边增量 8.927/9.541 mm，面部最大位移约 0.000127 mm。当前验证仅覆盖该方案和动作，其他视角穿插待复核。GLB 导出仍为四项。

## 2026-12-29 · ARP 身体单独绑定基线（挂件部分已由上节取代）

视口与导出身体共用 Sharp 类型 1、分辨率 7，未启用额外合缝和微小面自动 Scale Fix。挂件 Auto 仍用 HEAT_MAP。修复 dualcon 高位符号与凹四边形切分。Petite-01-game 同输入同骨架对照 Blender 5.2.3 ARP，10,237 体素点，70,241 身体点四项截断前权重最大绝对差 0.00002763。复用同一双侧抬臂矩阵，完整权重左右肩最大边增量 8.01/8.03 mm，现有四项格式 9.04/15.46 mm。身体视口已接入完整权重，Petite 4,627 个扩展行（最多 9 项），双肩实测 8.0104/8.0261 mm。GPU 普通、权重及拉伸预览、拾取和统计使用完整行。笔刷改动的顶点用编辑后的四项，撤销至原始槽恢复完整行。GLB 导出与衣物仍使用四项。nren 完整权重 62 帧同权重矩阵回放通过。Petite 上衣 Auto 抬臂仍可见腋下穿插，未作全角色或全参数一致性承诺。

## 2026-12-29 · 标注顶部双页与分页保存（覆盖下方旧版交互）

身体绑定管理身体、双手、身体部件与 ARP 重算。面部绑定管理面部、特殊标注与面部部件。切页保留草稿，底部保存、取消和仅识别缺失按页执行，身体部件不再单独确认。仅改衣鞋走局部更新，面部部件刷新不调用身体重算，涉及身体主体范围变化时中止提示。两页共享撤销栈，保存或取消会重置撤销历史。应用 87 通过、20 忽略，隔离模型 --check 通过。截图见 workspace/tests/arp-tabs-scope-01/{body,face}.png。双页交替编辑与部件改派仍需完整实机交互验收。

## 2026-12-29 · ARP 四肢 FK 与拉伸求解（阶段 4 部分）

核心库新增 IK/FK 两端求值、自动拉伸开关和长度倍率。nren `pose-modes.json` 四肢各验证 FK、返回 IK、超范围自动拉伸、固定长度 1.12，新增 16 帧 1088 组骨矩阵，最大同权重顶点偏差 0.00007487 骨架局部单位。尚无视口开关，未验证中间混合、无跳变切换、躯干与 FK 组合或跨模型。

## 2026-12-29 · ARP 骨盆主控与胸部联动（阶段 4 部分）

COG 对应 c_root_master.x，按 root.x 尾端旋转，移动后重解四肢，root 整体移动独立复位。nren 后台原版 `pose-body.json` 新增下蹲、转身、胸旋、组合 4 帧，272 组变形骨矩阵及 183,452 个同权重身体顶点样本通过，新增动作最大顶点误差 0.00006397 骨架局部单位。尚缺连续组合、非默认缩放、跨模型及交互目视验收。

## 2026-12-29 · ARP 默认四肢 IK 平移与旋转（阶段 4 部分）

视口手脚平移和旋转触发双段求解，脚 IK 局部旋转按水平控制轴计算。肩部旋转后重新求解原手部目标。nren-12_preview 77 关节，Blender 5.2.3 + 原版 ARP 采样 42 帧（28 平移、12 旋转、2 抬肩转腕），210 组变形骨对照通过。同权重 1,926,246 个身体顶点样本最大偏差 0.00008963 骨架局部单位。夹具 `assets/arp/ik_translation_fixture.json`。眼牙独显转头 GPU 回归通过。尚未验收独立权重、跨模型、完整躯干联动、IK/FK、自动拉伸及交互目视效果。

## 2026-12-29 · ARP 3.8 标注部件双 Tab 与即时绑定

标注工具下方按身体／面部切换，面部复用原组件，特殊标注独立保留。身体按源节点勾选，支持展开分片、半选、混合方式、搜索变形骨，不再默认填头骨。确认走 BindAttachments，临时角色验证后仅更新所选和撤选部件的关节、权重，不重置表情预览。隔离样本 5 件 55,351 顶点即时求解与重开一致，未选及清空回归通过。已截图，尚未逐项实测 UI 点击和 GPU 动态随动。全工作区回归遇到 bind_voxels_fixture 三角形越界及两个库文档测试报错，未调整判定。

## 2026-12-29 · ARP 3.8 首批运行时挂件与阶段 4.1 依赖采样（部分）

- 标注工具栏下新增身体操作面板，按已有 Cloth/Shoe 自动预选，未知对象无需分类。单独保存草稿及确认方案，重开生效。运行时仅对选中挂件应用逐部件 HEAT_MAP、身体表面插值或刚性挂接。保留上次可用方案。当前按节点名与 primitive 标识，重复键拒绝应用。尚未对照原版多对象顺序、实时重绑、动作观感或界面截图，不改 FaceIt 及最终导出行为。
- 隔离 `workspace/tests/arp-attachment-02` 的 nren 副本，ARP 67 项通过，另单跑真实模型测试通过。两鞋分别用刚性指定测试骨和表面传递，衣服与双袖用自动绑定，逐顶点验证未选对象不变、撤选后恢复。测试骨仅用于检测写入。清空选择后的 studio-check --check、Studio 构建、索引检查通过，根目录三份报告哈希保持一致。
- `projects/studio/tools/arp_pose_dependencies.py` 使用隔离 dump，生成 `workspace/tests/arp-audit-1229/pose-deps.json`。原版对齐后、绑定前 344 骨、68 变形骨、262 条约束、134 个驱动器。36 个 custom_shape_scale 驱动器被标为无效。尚未完成求值依赖闭包、动态矩阵及逐帧验收，继续使用既有动作控制器。

## 2026-12-29 · ARP 身体移植 3.6 运行时视口/控制器/权重刷/CLI 切 ARP（3.6 删除待确认，3.7 保持未勾选）

- **运行时骨架（新增 `crates/model-core/src/arp/runtime.rs`）**：`attach_runtime_rig` 复用 `body_source::bind_body`（新增 `BoundBody { export, preparation }`，`export_body` 委托它）得到 ARP 变形骨与 HEAT_MAP top4 权重；ARP 骨按父先子后拓扑重排（`DeformRig::from_edit` 原始顺序里 `foot.l` 在 `leg_stretch.l` 前，`compute_joint_matrices` 与 GPU 上传需拓扑序），`root.x` 固定下标 0；非身体部件非零权槽引用的旧 SHA 骨按旧下标升序追加为 legacy 闭包（零权槽忽略，祖先爬到旧 `head` 停止，旧 `head` 挂 ARP `head.x`，全部 `deform=false` 使权重刷只允许 ARP 变形骨）；主体 GPU 顶点槽与 `SkinWeights` 调色板同步重映射，正常骨 `root.x=0`。容量从 60 扩到 `RUNTIME_JOINT_CAPACITY = 128`（`config.rs`、`character.wgsl`、`bone_octa.wgsl`、`JointsUniform`、`PoseState::rest` 共 27 个文件同步），`config.rs` 保留 60 骨 `BoneName`/`JOINT_COUNT` 作为 FaceIt/legacy/导出冻结契约。
- **加载入口**：`viewport-render/src/backend/init.rs::build_snapshot`（capture 快照保留加载后的旧骨架供面部/手部检测，之后挂运行时骨架）、`backend/reload.rs::install_candidate`（覆盖同步/后台重载）、`backend/annotations.rs::reload_body`（改用 `rebuild_body_binding` + `attach_runtime_rig`，失败报“ARP 身体骨架重算失败：…”）；根断言改为 ARP `root.x` 且无父级。
- **姿态控制器（`rig/pose/controllers.rs`）**：`CONTROLLERS`/`FINGER_BONES` 切 ARP 骨名：root→`root.x`、cog→`spine_01.x`、spine_01→`spine_02.x`、spine_02/chest→`spine_03.x`（ARP 默认 4 段参数实际输出 `spine_01..03.x` 三根脊柱变形骨）、head→`head.x`、hand_l/r→`hand.l/.r`（IK 链 `arm_stretch`/`forearm_stretch`/`hand`）、foot_l/r→`foot.l/.r`（IK 链 `thigh_stretch`/`leg_stretch`/`foot`）、五指链 `{f}1/c_{f}2/c_{f}3.{l,r}`（拇指 `thumb1/c_thumb2/c_thumb3`）；面部 7 控制器保留 legacy `jaw/eye_*/lid_upper_*/brow_*`（现为 `head.x` 子树）；`focus_controller_group`、app `pose_controls/pointer/keyboard/startup` 的锚点/平移/缩放骨架名同步 ARP；`finger.rs::opposition_sign` 先查 ARP 指骨再回退旧名。控制器与 `layout_projects_body_and_face_sets` 等 5 项测试改 ARP 夹具，数量不变。
- **权威检查切 ARP（`--check` / `--check-binding`）**：`cli.rs` 移除旧 `pipeline::run_headless_checks`，改 `arp::runtime::run_runtime_check` 并写 `arp-body-runtime-report.txt`；`binding_cli.rs` 改用同一次加载的 `run_runtime_check_loaded`；检查项为旧骨闭包/ARP 骨数、`missing`、pending、权重槽有限/[0,1]/归一化/下标/零和、以及 CPU LBS 绕 `head.x` 局部 X 40° 的姿态验证（非身体头部件分区与主体头权重顶点必须等于单次 `J_head.x` 刚体变换（误差 < 1e-5）且平均位移 > 1e-3·height，头子树之外的颈/躯干/四肢位移 < 1e-5）。
- **真实模型实跑（`nren-12_preview.glb`，离线）**：`studio.exe --input assets/characters/nren-12_preview.glb --check` 退出 0；无手部侧车时 ARP 变形骨 30 根 + legacy 9 根（root/head/jaw/eye_l/eye_r/lid_upper_l/lid_upper_r/brow_l/brow_r）= 39 / 128，主体 45863 顶点，权重和最大偏差 2.4e-7，顶点槽 176487 个零越界/零和。`head.x`（下标 21）40°：眼睛 1138 点 平均 0.37482 / 最大误差 2e-6、上牙 4479 点 0.25529 / 1e-6、下牙 4951 点 0.24057 / 1e-6、舌头 1186 点 0.20053 / 2e-6、面部其余头部件 63519 点 0.69145 / 1e-6、非身体头部件合计 75273 点 0.62332 / 2e-6、主体头权重顶点 17973 点 0.32207 / 2e-6、颈部/躯干/四肢 23619 点最大位移 0.00000（< 1e-5）。`--check-binding` 同模型同结果退出 0。`role-1_export.glb --check` 在 ARP 自动标记阶段报既有错误“Could not find the feet,are they on the ground?”（非运行时回归）。报告产物 `projects/studio/artifacts/arp-body-runtime-report.txt`。
- **回归测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **316 通过 / 0 失败 / 44 忽略**（与基线一致，未新增 `#[test]`）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过 / 0 失败 / 99 过滤**；`cargo check --locked --workspace --all-targets` 退出 0。构建时 `projects/studio/target/debug/studio.exe` 被占用，实跑产物为 Cargo 写出的 `projects/studio/target/debug/build/studio/a0b68ff38bb69f7e/out/studio.exe`（未杀占用进程）。
- **未验证/边界**：未启动 GPU 窗口做交互目视（无显示环境）；运行时视口骨架叠加/控制器交互与权重刷仅编译 + 单测 + CPU LBS 检查验证，未逐帧出图；`--check` 的无手部侧车模型只验证 30 骨，带五指（68 骨）的运行时骨架由导出夹具 + 结构逻辑保证但本轮未在 CLI 跑出 68 骨；3.3 VOXEL/Decimate、`set_toes` 五趾链、独立服装/附件绑定、Blender 内 ARP 骨动画变形未验证。
- **未执行删除**：按约定本轮不删除任何文件；旧自研身体代码与头部辅助删除清单仍在 `蓝图/ARP身体移植TODO.md` 3.6 下待用户逐项确认，故 TODO 3.6 保持未勾选。未触碰 git 索引/提交，未改 `.gitignore`。
- **3.7 口径更新（仍部分通过、未勾选）**：剩余 149 个唯一位置差异是上游骨架骨端点与原版 1 ulp 差异导致的已知数值边界、不再追；按 1e-5 判定仍为 4143/45863 超差（重复位置 3994 已解释不追 + 唯一位置 149 已知数值边界不再追），不放宽容差、不改判定口径，故 3.7 保持未勾选。

## 2026-12-29 · ARP 身体移植 3.7 返工第二轮（Blender BVH 叶剔除修复，仍部分通过未勾选）

- **修复（已定位并修复 1625 髋部差）**：`crates/model-core/src/correction/mesh.rs` 的 `front_occluded` 新增 `LeafCull`，按 Blender 5.2.3 `meshlaplacian.cc::heat_ray_source_visible` → `BLI_bvhtree_ray_cast`（默认 `BVH_RAYCAST_WATERTIGHT`）→ `fast_ray_nearest_hit` 的精确 f32 顺序复刻叶子 AABB 剔除：叶子 bbox 为三角形 min/max 再按 `FLT_EPSILON` 外扩，方向分量 `|dot|<FLT_EPSILON` 时 `idot=FLT_MAX`；当射线沿轴向（z 分量=0）且三角形 bbox 的 z 上界恰等于射线起点 z（`+FLT_EPSILON` 因舍入丢失）时 `t2z=0`，与 `t1y>0` 的分离判定把三角形 637 在回调前剔除。1625 块 v214（orig 24995）到 root.x 的水平射线正落此退化边界：Blender 判可见（源 root.x），旧暴力 watertight 判遮挡（无源）；修复后该块 122 个超差顶点全部归零（旧 max 1.3283e-4）。`LeafCull` 仅作用于 `front_occluded`，父节点剪枝与逐三角形叶级判定在可见性布尔上等价（父剪枝蕴含子叶剪枝）。
- **离线端到端与回归（通过）**：移除 `jaw_heat.rs` 的临时 `ARP_HEAT_DEBUG` 转储后重建（`cargo build` 因既有 studio.exe 占用返回 101，实际产物 `projects/studio/target/debug/build/studio/a0b68ff38bb69f7e/out/studio.exe` 已更新），`e2e_run14` 全新空工作目录、离线 `PATH=C:\Windows\System32;C:\Windows` 退出 0、25.3 s，10 项 `checks` 全 true，变形骨 68 / 手动标记 67 / 自动标记 84 / 身体顶点 45863 / 导出 77765452 字节（`projects/studio/artifacts/e2e_run14_{report,dump}.json`、`e2e_run14.glb`、`e2e_run14_out.log`）。新增回归单测 `correction::mesh::tests::front_occluded_skips_leaf_at_axis_aligned_degenerate_edge`。
- **原版对照（同一 run14 输入重跑，通过）**：后台 Blender 5.2.3 LTS + ARP 3.78.46 `tools/arp_e2e_compare.py` 重跑并覆盖 `assets/arp/nren12_e2e_skin_{blender,compare}.json`、`nren12_e2e_skin_report.md`、`nren12_e2e_weight_diff.json`：自动标记 84 配对最大差 1.445e-6、脚朝向 1.431e-6、68 变形骨 head/tail 3.781e-7 / roll 4.880e-4 / 轴 4.759e-4，超容差 0（父级差异 54 为既有解剖链重挂预期）；GLB rest 77 关节（ARP 68 + legacy 9）68 骨配对最大位置差 1.769e-6、最大轴向差 4.765e-4，超容差 0。
- **逐顶点/逐权重（未通过，数字更新）**：top4 归一化后最大权重差 **1.000000**（顶点 118），超 1e-5 顶点 **4143/45863**（旧 4449），关节集合不一致 **2975**（旧 2999）。
  - 重复位置（**已解释、不追**）：7295 组/15905 顶点，GLB 7295/7295 组内完全一致；重复位置超差 **3994**（旧 4032）/ 关节不一致 **2973**（旧 2997）；`orig_row_matches_some_glb_member_groups=4997/7295`。根因仍是原版 split 副本保留 rig 父级与 Armature modifier，`data_transfer` 用 `DEG_get_evaluated` 评估坐标（静止姿态往返 f32 漂移最多 9.5367431640625e-07，42227/45863 顶点非零，2674/7295 重复组评估后不再等距）按漂移模长最小打破 NEAREST 等距平局。复现需在 Studio 侧 bit 级模拟 Blender 姿态/求逆/求值坐标与 data_transfer tie-break，成本高且仅改变重复组选源；经评估记“已解释、不追”，不放宽容差、不改判定标准。
  - 唯一位置（**已知数值边界、不再追**：149 超差 / 2 关节不一致 / 最大差 0.07258822705393714，旧 417；1625 块已清零）：分布 1774 块 142 点（max 0.07258822705393714，左手食指 `c_index2.l`/`c_index3.l`）、2074 块 6 点（max 3.1497e-5，右手食指）、9 块 1 点（orig 34492，max 1.0491e-5，foot.l/toes_01.l）。**根因已定位到上游骨架骨端点 1 ulp/1e-7 级差异**：用 Blender 原版骨端点（probe `head_local`/`tail_local` + 法线）复算骨热，2074/1774 原始解与 Blender 差 max 5.960464477539063e-08、超 1e-5 为 0；用 Rust 调试骨端点复算 2074 差 max 3.4374e-4 / 104 超差、1774 差 max 0.07256066799163818 / 420 超差。1774 的 11 个子源翻转顶点（Blender 有 Rust 无 v263/266/272/411/427/876/1097；Rust 有 Blender 无 v276/412/1012/1020）均由自三角形在 t≈±0 的 watertight 边界随 1 ulp 骨端点翻转；2074 6 点同源；9 块源集合与 Blender 一致，仅 `best` 距离随 1 ulp 骨端点变化使 H 相对差约 4e-5、权重差约 1e-5（probe 端点模型 0 超差）。当前原版对照中 Rust 自动标记最大差 1.445e-6、骨 head/tail 最大差 3.781e-7（均在 5e-4 容差内），要让这 149 点清零需把标记→`_match_ref`→`_set_skeleton`→`_align_*`→rig 缩放整链做到与 Blender ARP f32 位级一致；本轮未改上游管线，记为「已知数值边界、不再追」（不放宽容差、不改判定口径）。
- **影响面**：接缝同位置组内权重统一；重复位置组选源仍可能与原版不同；手指最大权重偏差约 7.26%（1774 块 `c_index2.l`/`c_index3.l`）；1625 髋部差异已消除。重复位置 3994 已解释不追、唯一位置 149 是已知数值边界不再追；按 1e-5 判定 4143/45863 仍超差，不放宽容差、不改判定口径，3.7 保持未勾选。
- **回归测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **316 通过 / 0 失败 / 44 忽略**（基线 315 + 新增 1 项）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过 / 0 失败 / 99 过滤**，退出码均 0。
- **未验证/边界**：3.6 运行时视口迁移与旧代码删除不在本轮；3.3 VOXEL/Decimate 与 `set_toes` 五趾链未动；独立服装/附件绑定、形态键全量、Blender 内 ARP 骨动画变形、其他 `--arp-rig` 参数矩阵未验证。
- **3.7 验收结论**：**部分通过（未勾选）**——离线端到端链路、原版标记/脚朝向/变形骨/GLB rest、Split Parts 组内合并通过；逐顶点/逐权重按 1e-5 判定仍 4143/45863 超差（重复位置评估漂移选源 3994 已解释不追 + 唯一位置上游 1-ulp 骨端点 149 为已知数值边界、不再追），不放宽容差、不改判定口径 => 3.7 暂不勾选。


## 2026-12-29 · ARP 身体移植 3.7 端到端验收返工（Split Parts 合并修复，仍部分通过未勾选）

- **离线端到端链路（通过）**：`--arp-e2e` 全新空工作目录、离线 `PATH=C:\Windows\System32;C:\Windows`（无 Blender/Python/ARP）从 `nren-12_preview.glb` 跑通 GLB 导入 → MediaPipe 身体/面部/手部检测 → 写回三份侧车 → 标记 → 网格自动检测细化 → 参考骨 → 变形骨 → HEAT_MAP 蒙皮 → 预览报告（intermediate_preview_bones=30）→ GLB 导出 + 回读；清理调试代码并重建后重跑 `e2e_run8` 退出 0、23.3 s，报告手动标记 67 / 自动标记 84 / 变形骨 68、77 关节（ARP 68 + legacy 9）、GLB body 45863 顶点权重归一化最大和偏差 1.788e-7、10 项 `checks` 全 true（`projects/studio/artifacts/e2e_run8_report.json`、`e2e_run8_dump.json`、`e2e_run8.glb`、`e2e_run8_work/`；`e2e_run6` 为同结果原版对照输入）。退出挂起修复：`hand/landmarker.rs` 增 `clear_detector()`，`main.rs` 在 `cli::run()` 后显式清理 TLS 中的 `HandLandmarker`。
- **原版对照（同一 run6 `--arp-e2e --dump` 输入，后台 Blender 5.2.3 LTS + ARP 3.78.46，`tools/arp_e2e_compare.py`）**：已重跑并覆盖 `assets/arp/nren12_e2e_skin_{blender,compare}.json`、`nren12_e2e_skin_report.md`、`nren12_e2e_weight_diff.json`（~187 s）。自动标记 84 配对最大差 1.445e-6、脚朝向 1.431e-6、68 变形骨 head/tail 3.781e-7 / roll 4.880e-4 / 轴 4.759e-4，超容差 0（父级差异 54 为既有解剖链重挂预期）；GLB rest 77 关节（ARP 68 + legacy 9）68 骨配对最大位置差 1.769e-6、最大轴向差 4.765e-4，超容差 0——以上均通过。
- **Split Parts 返工（已修复合并语义）**：新增 `arp::split_order`（`blender_mesh_edges` 复刻 Blender 5.2 `mesh_calc_edges` 按 `v_low` 低位分桶/面角首次出现，`loose_parts` 复刻 `separate(LOOSE)` 的 BMesh 边 DFS 分组与 join 顶点序；2 项单测）；`arp/bind_heat.rs::bind_mesh_heat(split=true)` 改为逐块骨热 → 按 join 顶点顺序拼源 `VGroupMesh` → `transfer_vgroup_weights(..., VertMapping::Nearest)` 写回（`weight_transfer.rs` 的 [0,1] 裁剪与原版 `data_transfer` 一致）；模块与函数注释已同步。新增 `loader/heat_solver.cpp` 仅在 `SparseLU` 分解失败时回退同最小二乘 `Eigen::SparseQR`（Blender 顶点序下第 310 块 3 顶点/1 三角形触发；正常路径仍 SparseLU，不改容差）。
- **逐顶点/逐权重（未通过）**：top4 归一化后最大权重差 **1.000000**（顶点 118，槽位最大差 0.657838），超 1e-5 顶点 **4449/45863**（旧 4546），关节集合不一致 **2999**（旧 3093）。
  - 重复位置（4032 超差 / 2997 关节不一致）：45863 顶点含 7295 个同坐标组/15905 顶点，返工后 GLB **7295/7295 组内完全一致**（`glb_group_different_groups=0`，旧 3620 组不同），`orig_row_matches_some_glb_member_groups=4952/7295`。剩余重复位置差异根因：原版 `split_objects` 把副本自身也 `parent_set(ARMATURE_AUTO)`，join 后副本 `body.001` 仍保留 rig 父级与 Armature modifier；`data_transfer` 取 `DEG_get_evaluated` 的评估坐标，静止姿态 `chan_mat=pose_mat*invert(arm_mat)` 与 armature 世界矩阵往返 f32 漂移最多 **9.5367431640625e-07**（42227/45863 顶点非零；2674/7295 重复组评估后不再等距），NEAREST 按漂移模长最小打破等距平局。用 `actual_probe_pre_transfer.json` 评估坐标重算同款 BVH 对真实 improve 前权重 **45863/45863 一致（bad=0）**；用局部坐标则 9659/45863 不符。另 `data_transfer` 将 >1 权重裁到 1（唯一位置 29958/29958 与 clamp 后副本行精确一致，bad_clamp=0）。未复刻 Blender 评估浮点漂移，故重复位置仍超差。
  - 唯一位置（417 超差 / 2 关节不一致 / 最大差 **0.07258822705393714**）：416/417 在分段骨热即与真实副本行差 >1e-5（3583 个唯一顶点有差异，max 0.0725607，经 improve 与 top4 归一化后保留 417），分布：1774 块 175 点（max 0.072588，左手食指 `c_index2.l`/`c_index3.l`）、2074 块 119 点（max 0.006227，右手食指 `c_index2.r`/`c_index3.r`）、1625 块 122 点（max 1.329e-4，髋部 root/`c_thigh_b`/thigh_twist 小差）、9 块 1 点（1.049e-5，foot/toes）；手指块骨热在食指处偏移的根因尚未完全定位，如实保留为未闭环。
- **影响面**：接缝同位置组内权重已统一，不再出现组内不一致；但重复位置组选取的源顶点仍可能与原版不同，骨骼动画表现会有差异；手指权重最大偏差约 7.26%。不改容差、不改判定标准，3.7 保持未勾选。既有 `bind_heat_fixture`/`export_verify.json` 无需修改且全部通过（split 用例仍无同位置重复顶点）。
- **回归测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **315 通过 / 0 失败 / 44 忽略**（新增 `split_order` 2 项，基线 313）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过 / 0 失败 / 99 过滤**，退出码均 0。
- **未验证/边界**：3.6 运行时视口迁移与旧代码删除不在本轮；3.3 VOXEL/Decimate 与 `set_toes` 五趾链未动；独立服装/附件绑定、形态键全量、Blender 内 ARP 骨动画变形、其他 `--arp-rig` 参数矩阵未验证；`--bake-hands` 干净目录无手部侧车时 exit 1 为既有现象。
- **3.7 验收结论**：**部分通过（未勾选）**——离线端到端链路、原版标记/脚朝向/变形骨/GLB rest、Split Parts 组内合并通过；逐顶点/逐权重仍 4449/45863 超 1e-5（重复位置评估漂移选源 + 手部骨热 417），待进一步处理后再验收。

## 2026-12-29 · ARP 身体移植 3.6 FaceIt 头部联合与界面/标注切 ARP（部分通过，未整体勾选）

- **头部联合（通过）**：
  - `export/skin.rs`：`legacy_closure` 只收集非身体部件顶点中 `weights[slot] != 0` 的旧骨（忽略 4 槽零权填充引用），祖先闭包爬到旧 `head` 即停止；`plan` 强制把旧 `head` 的父级设为 ARP `head.x`（缺 `head.x` 报错“ARP 骨架缺少 head.x，无法挂接头部”），旧 `head` 及面部子骨的 rest 世界矩阵与 inverseBind 保持不变，local 由 `worlds[parent]⁻¹ * world` 推导。
  - `export/glb.rs`：非身体顶点零权槽若旧骨未纳入 legacy 闭包（如 padding 旧 `root`）回落到第一根 legacy 关节（`plan.arp_count`）；非零权旧骨未映射仍报错“部件 … 引用了未纳入皮肤的旧骨 …”。`export/verify.rs` 重新回读时跳过零权槽旧骨名校验，非身体权重逐槽相等检查不变。
  - 可复现测试 `export/head_joint_tests.rs`（`export.rs` 注册）：合成旧 SHA 12 骨 + ARP 4 骨、身体 3 顶点 + 脸（head 0.75/jaw 0.25）/双眼/上下牙/舌非身体部件，回读 GLB 断言 report `arpBoneCount=4`/`legacyBoneCount=4`/`boneCount=8`、旧 `root/pelvis/spine_01/spine_02/chest/neck` 不进入 joints、旧 `head` 父级为 `head.x`、旧 `head` rest 世界矩阵与 inverseBind 不变、身体/非身体关节与权重不串；绕 `head.x` 施加 0.7rad 旋转做 LBS，断言身体头壳、脸、双眼、上下牙、舌均跟随一次旋转、颈部不动、头颈 0.6/0.4 混合正确且与二次旋转可区分；`missing_head_x_is_an_error` 校验缺 `head.x` 立即报错。
- **界面与标注切 ARP（无回退开关）**：
  - `model-core/src/arp/body_source.rs`：新增 `BodyPreparation`（手动/自动标记数、变形骨数/骨名、缺失必需骨、`passed()`/`summary_lines()`/`report()`）与 `prepare_body_parts`/`prepare_body`/`prepare_from_pose`（不跑 HEAT_MAP）；`auto_detect`/`build_rig` 失败带“ARP 自动标记失败/ARP 骨架生成失败”明确错误；`export_body` 复用同一 `run_pipeline` 后再 `bind_body_export`。
  - `pose_detect/auto.rs`：进度 6 阶段（新增“ARP 标记与骨架校验”“写回标注”），最终候选点 + 手部侧车 + 下巴（FaceIt `chin_center`→`chin_bottom`→标注 `jaw`）组装 `PoseInput`（`hand_tip_l/r` 同时写 INDEX/PINKY，与导出口径一致）→ `prepare_from_pose`；缺必需骨 `bail!("ARP 骨架缺少导出必需骨：…")`、自动标记/骨架失败直接上抛，失败不写回；`DetectOutcome` 增加 `arp_bones`。
  - 应用侧 `app/auto_detect.rs`/`app/detection_draft.rs` 成功/失败文案改为 ARP：“身体识别完成 · ARP 变形骨 N 根 · 请核对并保存”“身体识别失败（ARP）：…”“身体已识别 · ARP 变形骨 N 根 · 保留人工点”“身体 N 点 · ARP 变形骨 N 根”“身体待处理（ARP）：…”，有蒙皮时状态“模型含 N 组蒙皮 · 当前蒙皮 ARP Skeleton”。
  - `viewport-render/src/service.rs`：移除 `evaluate_draft_rig`/`evaluate_skinning` 调用与旧 `p1-1/p1-2` 摘要，新增 `arp_body_panel`（`prepare_body_parts` + 摘要/蒙皮契约行/报告）；启动、模型切换与 `ReloadBody` 统一写 `rig_summary`/`skin_summary` 并落盘 `arp-body-rig-report.txt`/`arp-body-skin-report.txt`；`ReloadBody` 的 ARP 校验失败返回“ARP 身体骨架重算失败：…”且不发布新 rig/不重置笔刷；`GpuRenderer` 新增 `hands` 并在初始化/切换/重算同步。
  - 界面文案：`ui/inspector.rs` 改“当前蒙皮 · ARP Skeleton”、图例“ARP 身体标记（自动识别后核对）”、卡片“骨架 · ARP / 蒙皮 · ARP”与“姿态探针 · 表情 5”；`ui/annotation_window.rs` 身体自动识别按钮改“ARP 自动识别（身体）”、重算按钮改“重算 ARP 骨架与蒙皮”及 ARP 提示。
- **对现有导出的影响（对照）**：
  - 非身体部件（脸/眼/牙/舌等）仍只引用旧 SHA 骨，但旧 `head` 子树改挂 ARP `head.x`，不再把旧 `neck/chest/spine_*/pelvis/root` 追加为 legacy joints；其它非身体部件（衣物等）若引用旧躯干骨，其旧躯干闭包仍按原链保留。
  - 合成夹具对照（`head_joint_tests` 场景）：旧闭包为 `root/pelvis/spine_01/spine_02/chest/neck + head/jaw/eye_l/eye_r` 共 10 根 legacy joints（`boneCount=14`）；3.6 后 `legacyBoneCount=4`、`boneCount=8`。导出报告 `legacyBoneCount`/`boneCount` 相应减小，旧 `head` rest 世界矩阵/inverseBind 不变，非身体权重与形态键导出行为不变。
  - 真实样本回归 `all_presets_glb_roundtrip`、`blink_normals_round_trip_as_glb_endpoint_deltas`、`source_targets::tests::preserves_existing_and_rejects_collision` 继续通过；缺 ARP 必需骨仍由 `missingBones` 与 `export_checked` 拦截，缺 `head.x` 明确报错。
- **边界与未完成（3.6 未整体勾选）**：
  - 本轮按要求**未执行任何删除**；旧自研身体代码与 `arp_bind_chin` 等头部辅助的删除清单写在 `蓝图/ARP身体移植TODO.md` 3.6 下，待用户逐项确认。核对：`arp_bind_chin` 在 Rust 无实现/符号，仅文档与 `arp/weight_improve.rs:4` 注释（`arp/match_ref.rs:4` 仅提 `arp_chin_loc` 省略）。
  - 运行时视口仍未切 ARP 骨架：`config.rs` 60 骨 `BoneName`/`JOINT_COUNT`、`viewport-render` 姿态/控制器/骨架叠加/权重画刷、旧 `loader::rebuild_body_binding` 与 FaceIt 经典求值、`export/skin.rs` 非身体 legacy 闭包仍依赖旧 SHA `DraftSkeleton`/`SkinWeights`；CLI `--check`/`--check-binding` 仍调用旧 `pipeline.rs` 检查。3.3 VOXEL/Decimate 缺口与 `set_toes` 五趾链未动。
- **测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **313 通过，0 失败，44 忽略**（基线 311 + 新增 `head_joint_tests` 2 项；`head_joint` 过滤单独实跑 2/0）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过，0 失败，99 过滤**。
- **3.6 验收结论**：**部分通过**——`head.x` 挂接与无重复变形有可复现测试、界面/自动识别/重算/报告已切 ARP 且失败明确报错；旧自研身体代码删除清单已产出但未执行（需用户确认），运行时视口旧 60 骨骨架未切换 => TODO 3.6 保持未勾选。

## 2026-12-29 · ARP 身体移植 3.1 绑定流程补齐与 3.4 权重后处理验收

- **环境更新**：本机可用后台 Blender 5.2.3 LTS（`D:/Program Files/Blender Foundation/Blender 5.0/blender.exe`）与原版 ARP 3.78.46，已重新生成 `assets/arp/bind_objects_fixture.json`（14→22 用例）与 `assets/arp/bind_heat_fixture.json`（5 用例新增 `scene`/`state`）。
- **3.1 绑定流程（部分通过，未整体勾选）**：
  - `arp::bind_objects` 扩展对象/modifier/集合/顶点组/代理字段（`location`/`scale`/`use_mirror_topology`/`vertex_groups`/`particle_system_vertex_groups`/`is_proxy`/`library`、`BindModifier.vertex_group`、`BindCollection`、`BindSecondary`、`BindPrefs.remove_existing_arm_mods`/`remove_existing_vgroups`、`BindState.scale_fixed_objects`/`scale_ratio=20`/`smooth_twists`/`secondary`）；`add_armature_modifiers`/`bind_finalize`/`bind_parent` 拆至 `arp::bind_actions`，`bind_parent` 重新父级或 VHDS 清父级后按世界矩阵同步局部 `location`/`scale`（对象夹具验证原父级 anchor 缩放场景）。
  - 新增 `arp::bind_cleanup`：`bind_set_collec`（待蒙皮对象追加到 rig 所在 `*_rig` 子集合的父集合）、`apply_scale_fix`/`restore_scale_fix`（location/scale 乘 `scale_ratio` 与逆缩放、非 rig/rig_add 先清父级保持世界矩阵）、`unbind_from_rig`（对应 `_unbind_to_rig`：按选中 Mesh 顺序 `set_active`、移除 ARMATURE modifier、保留 locked 与 modifier/粒子/节点组 INPUT_ATTRIBUTE 引用的组、通用组或 rig-add 虚拟组清理、full_unbind/selected 分支、清父级保持世界矩阵）。
  - 新增 `arp::bind_flow`：`BindOptions`（ARP 首期默认 Preserve Volume/Improve Twists/Hips/Heels/Split Parts=true，Apply Shape Keys/Scale Fix/Selected Bones/Selected Vertices/Optimize High Res=false）、`BindMesh`/`BindPrepared`/`BindOutcome`、`bind_prepare`（非面部 body 路径：选中 Mesh 收集、代理/库骨架 `*_local` 本地化与 state 切换、rig_add 查找并显示、pose REST、镜像拓扑关闭、绑定/改善开关、HEAT_MAP 变形骨准备）、`bind_to_rig`（HEAT_MAP 默认对象流程：bind_prepare → 可选 Scale Fix → 逐对象 bind_mesh_heat(split_parts)+improve_bound_weights+add_armature_modifiers → bind_set_collec → bind_finalize → restore_scale_fix → bind_parent）。非默认 Apply Shape Keys/Selected Bones/Selected Vertices/Optimize High Res 与非 HEAT_MAP 引擎返回明确错误，不静默跳过。
  - `bind_heat::prepare_heat_bind` 已按要求关闭 `Picker` 骨 deform；`bind_flow_fixture` 6 项通过：5 个 Blender 热绑定用例的组顺序/逐顶点权重（1e-5）、skin 父级与 `parent_inverse`/世界矩阵、modifier 属性（rig/preserve/editmode/on_cage）、active/选择、集合追加与 state/outcome 字段，另含代理准备、未实现选项报错与 Scale Fix 往返；`bind_objects_fixture` 22 用例（modifier/parenting/finalize/sequence/set_collec/restore_scale_fix/unbind 5 分支）全部通过；`bind_objects_fixture.py` 与 `bind_heat_fixture.py` 已扩展并实跑后台 Blender 5.2.3。
  - 未完成/未验证：`_bind_to_rig` 粒子系统临时皮肤分支（14378–14394）未实现；`bind_prepare` 代理/库分支仅 Rust 单测，无后台 Blender 对照夹具；`apply_scale_fix` 无原版夹具（仅与 restore_scale_fix 往返测试）；`_unbind_to_rig` 的粒子系统/节点组 INPUT_ATTRIBUTE 保留组与 selected_bones 分支无夹具数据；面部/眼睑/唇/眼球/舌/牙与 `arp_bind_chin` 头部细化按首期范围排除；Apply Shape Keys/Selected Bones/Selected Vertices/Optimize High Res/PSEUDO_VOXELS 对象级流程未实现（显式报错）。=> 3.1 部分通过，TODO 保持未勾选。
- **3.4 权重后处理（通过）**：
  - 新增 `TwistInputs::from_rig(&EditRig)`，按 `c_arm_twist_offset.l/r`/`arm_twist_N` 与 `thigh_twist.l/r`/`thigh_twist_N` 推导臂/腿扭旋段数；`arp::body_export` 移除固定 amount=1 的 `default_twist_inputs()` 改为调用该适配器，`bind_flow::bind_to_rig` 同样用 `from_rig` 驱动 `improve_bound_weights`。
  - `bind_flow_fixture` 校验 `TwistInputs::from_rig` 在 pipeline 5 组骨架（twist_count 1/2/3）下两侧段数，并核对 `bind_to_rig` 输出的 `smooth_twists`/`improve_hips`/`improve_heels` 与夹具一致；`BindOptions::default()` 断言首期默认值；既有 `twist_weights_fixture`（twist_count 1/2/3、OPERATOR/RAW、use_previous、`bind_improve_weights` 身体段）与 `bind_heat_fixture`（Improve Hips/Heels/Twists 开关与 Split Parts）全部继续通过。
  - 对现有导出的影响：当前生产管线默认 twist_count=1，`from_rig` 生成与旧固定输入等价的 `.l/.r` amount=1（无 previous、非 twist_based），`export_fixture`/`export_glb_fixture`/GLB 往返全部通过，导出契约、骨名单、形态键与权重结果不变；当骨架 twist_count>1 时导出将按真实段数执行权重改善（修复旧固定 amount=1 的缺口）。`bind_to_rig` 对象级流程为独立 API，尚未接入 Studio 生产导出（导出仍走 `body_source::export_body` → `body_export::bind_body_export` 现有函数链）。
  - 未实现/排除：非默认 Apply Shape Keys/Selected Bones/Selected Vertices/Optimize High Res 显式报错；`arp_bind_chin` 头部细化/面部眼睑属首期范围外；`copy_vgroup` 的 OPERATOR 走 RAW 等价路径（既有夹具验证数值与组序一致）。=> 3.4 验收通过。
- **测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **311 通过，0 失败，44 忽略**（基线 305 + 新增 `bind_flow_fixture` 6 项）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过，0 失败，99 过滤**。

## 2026-12-29 · ARP 身体移植 3.5 导出契约（Studio GLB 导出切 ARP 骨架与 HEAT_MAP 蒙皮；验收通过）

- **导出契约落地（正式运行不依赖 Blender/Python/ARP，无 ARP 侧车也无需回退开关）**：
  - `arp::body_source::export_body`：由已加载角色的 `LoadedCharacter::landmarks`、`hands`（缺失时由 `FINGER_CHAINS` 地标组装 21 点）与 FaceIt 下巴锚点（`chin_center` 优先、`chin_bottom` 次之、再回退 SHA `jaw`）构造 `PoseInput` → `pose_to_markers`（缺 `hand_tip_loc` 用 `hand_tip_l/r` 补齐）→ `auto_detect(smart_depth=false)` → `build_rig`（生产默认：spine 4 段/Straight、root_vertical、neck 1、twist 1、肩 Straight、breast false；仅当两侧手部均存在时启用 5 指，否则关闭手指）→ `bind_body_export(BodyExportOptions::default())`。
  - `arp::body_export::{BodyExport, BodyBone, BodyExportOptions, bind_body_export, SKIN_NAME, REQUIRED}`：在 `prepare_heat_bind` 前用 `DeformRig::from_edit` 取 67/68 根变形骨（不含临时 `c_thigh_b`/`foot_heel_h`），骨 rest 按 `rig_scale` 缩放到 SHA 世界空间并携带 `vec_roll_to_mat3` 轴矩阵；蒙皮走 `prepare_heat_bind → bind_mesh_heat(split_parts) → improve_bound_weights(smooth_twists)`（Improve Twists/Hips/Heels=true，`split_parts=true` 为默认，因真实多连通主体在 `split=false` 时热扩散分解失败）；逐顶点按权重降序（并列按骨下标）取 top4 归一化，空权重回退 `root.x`=1；`missing` 列出 12 根必需核心骨（root.x/spine_01.x/neck.x/head.x/shoulder.l/r/hand.l/r/foot.l/r/toes_01.l/r）缺失项。
  - `export::{glb, skin}`：skin 名 `ARP Skeleton`，`skin.skeleton` 指向 `root.x`，ARP 骨节点带 `extras.deform=true`；rest 节点世界矩阵 = Blender 轴基（Rx(-90°)）· T(head) · W(roll)，`inverseBindMatrices = world⁻¹`；身体部件 JOINTS_0/WEIGHTS_0 仅引用 ARP 骨（<`arpBoneCount`）；非身体部件保留旧 SHA 关节引用与权重，经旧骨及其祖先闭包（按旧下标升序）追加为 legacy joints 并校验名字不与 ARP 冲突；report 为 `boneCount`（=ARP+legacy 总 joints）、`arpBoneCount`、`legacyBoneCount`、`skinName`、`missingBones` 及原有形态键/待确认字段；`export_checked` 骨架检查改为 `missingBones==[] && arpBoneCount>0`（移除 60 骨硬编码，不保留 SHA-Skeleton 60 骨适配）。
  - 导出 mesh node 新增 `extras.sourceNode` 指回原节点；`loader::select_body`/`append_node`（`loader/scene_nodes.rs`）按该标记合并同源拆分节点，重新加载导出的多图元主体（nren-12_preview 原节点含 2 个 primitive）时不再只选中其中一半。
- **夹具与回读校验**：
  - `assets/arp/export_verify.json`：67 骨 rest/父子、162 顶点 top4 关节与权重、合成形态键页；来源为 Blender 夹具 `pipeline_fixture.json pipe_default` 的变形骨 rest（×rig_scale≈0.978638）与 `bind_heat_fixture.json heat_improve` 的 HEAT 权重 top4 归一化，经 Studio 导出契约计算。
  - `arp::export_fixture::export_verify_matches_blender_fixtures`：逐骨对照 pipeline 夹具（head/tail 2.5e-4、roll 1.2e-3、轴 6e-4）与 JSON（2e-5）；逐顶点 top4 权重对照 heat_improve（1e-5）与 JSON（2e-5）；检查 67 组名均在导出骨中、权重降序归一化、无缺失骨。
  - `arp::export_glb_fixture::export_glb_roundtrip_matches_verify_fixture`：用契约 + 合成形态键页写出 body-only GLB，gltf 独立回读核对 skin 名/骨数/骨序/父子/`extras.deform`/`skin.skeleton=root.x`/rest 世界矩阵与逆绑定（1e-4）/JOINTS_0 与 WEIGHTS_0（对照 JSON 与契约）/形态键 targetNames 顺序与 delta。
  - `export::verify::roundtrip` 改为新契约：逐部件 POSITION 一致、`world * inverseBind ≈ I`（≤2e-4）、身体权重和 1/非负/仅引用 ARP 骨、非身体权重与旧骨名一致、形态键目标名与位移 ≤1e-5；材质/贴图/原二进制前缀保持检查保留。`annotated_shapes_roundtrip`（ignored，需隔离工程与全量 Classic bake）已适配但未实跑。
- **真实样本**：nren-12_preview 主体 45863 顶点/713 连通块，`split_parts=false` 时 `face_heat_solve` 返回分解失败，默认 `split_parts=true` 后 `all_presets_glb_roundtrip`、`blink_normals_round_trip_as_glb_endpoint_deltas` 通过；导出 GLB 经 loader 重新加载可选中完整 body（合并 21720 + 24143 顶点两段）并再次导出通过（`source_targets::tests::preserves_existing_and_rejects_collision`）。
- **对现有非 ARP 工程的影响**：
  - 导出 GLB 不再写 `SHA Skeleton` 60 骨，skin 固定为 `ARP Skeleton`（ARP 骨名/父子/rest + 非身体部件引用到的旧 SHA 骨闭包）。按旧 60 骨名单/固定骨数消费的下游需要改读 ARP 骨名或 skin joints；无回退开关。
  - 不要求 ARP 侧车：导出标记直接取工程 `body-landmarks.json`（没有时用加载器自动地标）与手部侧车；双手不完整时骨手关闭（不伪造关节）。若标记或主体网格无法完成 `auto_detect`（缺关键标记、主体选择失败、射线失败等），导出将报“ARP 自动标记失败/ARP 身体蒙皮失败”，不再用旧 SHA 骨架静默导出。
  - 面部/FaceIt 与形态键导出行为保持：非身体部件权重与旧 SHA 关节名不变（legacy 闭包保留），形态键目标名称顺序与位移计算不变；FaceIt 与 `head.x` 联合仍留 3.6。
  - 导出 GLB 再导入 Studio 时，loader 会因未知 SHA 骨名跳过导入蒙皮并重建草稿骨架；新增 `extras.sourceNode` 合并保证主体几何完整。
- **测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **305 通过，0 失败，44 忽略**（3.3 基线 303 + 新增 `export_fixture`/`export_glb_fixture` 2 项）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过，0 失败，99 过滤**。
- **验收结论（3.5 验收通过，剩余未验证项）**：导出契约、GLB 回读校验、夹具对照与真实样本导出/重读均通过；未验证项：本机无 Blender/Python，未做后台原版 Blender 的 GLB 导出逐通道对照（`export_verify.json` 由 Blender 夹具 rest/HEAT 数据经 Studio 契约计算，形态键为合成页），完整工程形态键导出实跑（`annotated_shapes_roundtrip` ignored），导出 ARP 骨在 Blender/引擎中的实际动画变形（3.6/3.7），身体绑定仍用 HEAT_MAP `heat_improve` 语义而未接 PSEUDO_VOXELS 选项。

## 2026-12-29 · ARP 身体移植 3.3 PSEUDO_VOXELS（SHARP 主路径 + 共享网格/权重算子；3.3 部分验收，未整体通过）

- **已落地纯 Rust 算子（3.1/3.2/3.3 共用，正式路径不依赖 Blender/Python/ARP）**：
  - `arp::poly_mesh::PolyMesh` + `arp::remesh::remesh_sharp`/`SharpRemeshOptions::arp(resolution)`：vendored Blender 5.2.3 `intern/dualcon` C++ FFI，SHARP 参数 depth=resolution、scale=0.95、threshold=0.82、flood_fill=true、hermite_num=1.0，输入三角化与输出面序 1:1。
  - `arp::poly_interp`：`interp_weights_poly_v3`（mean-value）、`closest_on_tri_to_point` 等 f32 逐式移植；`arp::tri_nearest::TriNearest`：AABB 树最近三角形（面三角化、最近点、所属面），供 POLYINTERP_NEAREST 使用。
  - `arp::weight_transfer::transfer_vgroup_weights`：OBJECT_OT_data_transfer VGROUP_WEIGHTS，`layers_select_src='ALL'`、`layers_select_dst='NAME'`、`use_create=true`、`use_delete=false`、`mix_mode=CDT_MIX_TRANSFER`、`mix_factor=1`；`VertMapping::Nearest`（复用 `loader::selection_transfer::TransferGeometry` 的 BVH）与 `VertMapping::PolyInterpNearest`（最近面 + 整面 mean-value 插值）；组创建顺序=已有组保留+源组顺序补缺，成员更新/追加按 `vgroups_datatransfer_interp` 降序累加 + clamp + `BKE_defvert_add_index_notest`（无源成员不新建、已有成员写 0）。
  - `arp::mesh_ops`：`vertex_group_clean(limit, keep_single)` 按 `vgroup_parray_remove_zero` 逆序 `<=` 末尾 swap 删除；`fix_missing_weights(edges)` 复刻 `_bind_to_rig` 两遍 fix_verts（按边表顺序复制首个有权邻居全部组、孤立顶点保持空、省略 6 秒超时保护）；`edges_from_faces` 仅作缺少 Blender 边序时的后备（不保证与 `mesh.edges` 顺序一致）。
- **PSEUDO_VOXELS 引擎（`arp::bind_voxels::bind_voxels`）**：按 auto_rig.py 14417–14743 实现 type='1' SHARP 全流程：原网格复制→体素化无组→SHARP Remesh 与尺寸误差 >0.04 的三次修正循环（scale 0.9、`use_remove_disconnected=False`，最终放弃仍用最后一次结果）→体素网格 `bind_mesh_heat(split=false)` + `improve_bound_weights`（Improve Twists/Hips/Heels）→清理前 voxelized 权重以 POLYINTERP_NEAREST 回传原 skin→对原 skin 与仍选中的 voxelized 都执行 `vertex_group_clean(limit=0.01)`（ARP `set_active_object` 不反选副作用）→原 skin `fix_missing_weights(skin_edges)`。返回 `BindVoxelsResult` 含最终 skin、`skin_pre_fix`、`voxelized_pre_clean`、清理后 `voxelized`/`voxelized_faces`、`RemeshInfo`（迭代数/scale/flood_fill/valid/原始与输出尺寸）与 `fixed_vertices`。显式要求 skin 顶点/面/边输入，以保留 Blender 边序；type='2'（VOXEL/OpenVDB）返回明确未移植错误。
- **夹具与对照**：新增后台脚本 `projects/studio/tools/arp_bind_voxels_fixture.py` → `assets/arp/bind_voxels_fixture.json`（Blender 5.2.3 LTS + ARP 3.78.46）：主用例 `vox_sharp`（162 顶点/320 三角形 skin，SHARP res=3，improve_twists/hips/heels=true，最终 skin 162v/320 三角形/480 边/67 组；voxelized 136v/134 全四边形/67 组；清理前成员 877、清理后 596；pre_fix 与最终一致、无空权顶点、fix_verts 计数 0），`data_transfer_cases` 3 组（NEAREST、POLYINTERP_NEAREST、带已有组/extra 组的 NAME 映射与成员顺序），`clean_cases` 1 组（`<=` 边界与末尾 swap 顺序），`fix_cases` 1 组（两遍级联修复 3 顶点、孤立顶点保持空）。`arp::bind_voxels_fixture` 4 项测试逐项通过：`bind_voxels_matches_blender_fixture`（体素坐标/面序、清理前后组顺序与逐顶点成员顺序/权重、最终 skin、pre_fix、rig 71 变形骨 head/tail/段数）、`data_transfer_matches_blender_fixture`、`vertex_group_clean_matches_blender_fixture`、`fix_missing_weights_matches_blender_fixture`；权重/坐标容差 1e-5，骨端点 2e-4。
- **附带修正的顶点组语义（精确成员顺序夹具暴露）**：`weight_mesh::copy_vgroup` 由“所有顶点补 0 成员”改为仅复制源组已有成员（对应 Blender `vgroup_duplicate`/`vertex_group_copy`）；`VGroupMesh::remove_group` 由保序 retain 改为逐顶点 `BKE_defvert_remove_group` 末尾 swap 删除并把 >def_nr 的组索引减一。既有 `bind_heat_fixture`、`twist_weights_fixture` 等全部继续通过。
- **测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **303 通过，0 失败，44 忽略**（基线 299 + 新增 4）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过，0 失败，99 过滤**。临时集成测试 `crates/model-core/tests/probe_remesh.rs` 已移入回收站。
- **验收结论（3.3 未完全通过）**：已验收 PSEUDO_VOXELS type='1' SHARP 单对象主路径和 3.1/3.2/3.3 共用算子（Remesh SHARP、Data Transfer NEAREST/POLYINTERP_NEAREST、vertex_group_clean、fix_verts）；未完成/未验收：Remesh VOXEL（OpenVDB `meshToLevelSet`/`volumeToMesh` 未移植，type='2' 返回错误）、Decimate（`bmesh_decimate_collapse.cc` 未移植，仅 HEAT_MAP optimize_highres 用）、type='2' 面数 >70000 的 `remove_doubles` 循环、n-gon 三角化与 Blender `calc_loop_triangles` 的边/对角线细节未单独夹具验证（当前夹具为三角形/四边形）、Blender `mesh.edges` 顺序仅通过显式输入夹具保留（`edges_from_faces` 仅后备）、多对象 PSEUDO_VOXELS join 顺序与分离/合并对象级顺序未覆盖。因此 `蓝图/ARP身体移植TODO.md` 的 3.3 保持未勾选，待上述缺口补齐后再整体验收。

## 2026-12-29 · ARP 身体移植 1.8 真实角色标定（阶段 1 验收收尾）

- **轴向精度收口（保持 f32 1:1，不升 f64）**：原版 Blender mathutils 本身 f32，`z_axis·new_x→1` 时 `acos(dot)` 条件数约 `1/√(2(1-dot))`，f32 一个 ulp 的轴差即放大成 3–4e-4 rad roll 差；轴向分量是同一 roll 旋转后的单位向量，分量差 ≤ `2|sin(Δroll/2)| ≤ |Δroll|`，真实样本观测 7–8e-4 属精度底噪。容差口径定为：**位置 / 自动标记 / 脚朝向 5e-4，roll 与骨骼轴向分量 1e-3**（`projects/studio/tools/arp_real_sample_compare.py` 的 `TOL_ROLL`/`TOL_AXIS`，报告新增「容差口径」段），依据写入 `arp/ref_rig.rs::align_bone_x_axis`/`align_bone_z_axis` 注释。
- **`neck_loc` / `chin_loc` 标定**：
  - 依据：探针 `projects/studio/tools/arp_ai_marker_probe.py` 用后台 Blender 5.2.3 LTS 按 `_screenshot_char` 同参数取景并调用原版 AI `Guess Markers`（inference 1.22），在三份真实样本的 front 视图测得 ARP AI 自身的 `neck` 位于其 `shoulder→chin` 的 **0.308 / 0.281 / 0.389**（nren-12_preview / role-1_export / role-1，中位 0.308；侧视 0.316 / 0.259 / 0.261），取 **30%**。
  - `arp::pose_markers` 新增 `NECK_SHOULDER_TO_CHIN = 0.30`：`neck_loc` 取肩中点 → FaceIt 下巴锚点 30% 的 x/z，y 保留肩中点（默认 `smart_depth=false` 时原版会用射线重取深度）；缺 `chin` 才回退旧肩耳 0.55（`NECK_SHOULDER_TO_HEAD`，原 `pose_detect/candidates.rs` 语义）。旧 0.55 在 nren-12 上使 `neck_loc.z=5.7027` 高于 `chin_loc.z=5.5465`，原版 `head_height = chin + (chin - neck) * 0.2` 会落到下巴以下。
  - `arp_rig_media.rs::load_chin` 改为 **`chin_center` 优先、缺少回退 `chin_bottom`**（三样本 ARP AI `chin` 比 `chin_bottom` 高 0.006–0.040，`chin_center` 残差更小且一致）。
  - 实测残差（世界 z，米；新 `neck_loc` / `chin_loc` vs ARP AI 关键点）：nren-12_preview 5.3914 / 5.5681 vs 5.3435 / 5.5870（+0.048 / −0.019）；role-1_export 1.4646 / 1.5749 vs 1.4786 / 1.5649（−0.014 / +0.010）；role-1 1.3380 / 1.4309 vs 1.3591 / 1.4387（−0.021 / −0.008）。三样本新 `neck_loc` 均低于 `chin_loc` 且落在颈部截面内。
  - `arp_rig.rs` 拆出 `build_from_manual_markers`（`build_from_input` 先 `pose_to_markers` 再委托），`arp_rig_tests.rs` 夹具全链测试改走手动标记入口（原夹具手动标记不满足新 neck 换算）；`auto_detect_fixture.rs` 新增 `auto_detect_reports_ray_miss_outside_mesh`（`neck_loc` 在网格外、`smart_depth=false` → `AutoDetectError::Aborted("Could not find the neck,marker out of mesh?")`）。
- **真实样本原版对照（最终 dump，同输入、同一后台原版链路）**：

| 样本 / 分支 | 自动标记同名/最大差 | 脚朝向 | 变形骨 | head/tail 最大差 | roll 最大差 | 轴最大差 | 严格判定 |
|---|---|---|---|---|---|---|---|
| nren-12 默认 | 84 / 2.891e-6 | 4.768e-7 | 68 | 1.937e-7 | 8.310e-4 | 7.812e-4 | 通过 |
| nren-12 `--smart-depth on` | 84 / 2.980e-6 | 4.768e-7 | 68 | 1.788e-7 | 7.249e-4 | 7.237e-4 | 通过 |
| role-1_export 默认 | 84 / 2.384e-7 | 1.490e-8 | 68 | 1.773e-7 | 7.313e-4 | 7.176e-4 | 通过 |
| nren-12 `--breast on` | 84 / 2.891e-6 | 4.768e-7 | 72 | 1.937e-7 | 8.310e-4 | 7.812e-4 | 通过 |
| role-1_export `--breast on` | 84 / 2.384e-7 | 1.490e-8 | 72 | 1.773e-7 | 7.313e-4 | 7.176e-4 | 通过 |
| role-1.glb 默认（无手部侧车） | 59 / 4.768e-7 | 1.788e-7 | 68 | 19 根左手手指骨差常量（见下） | 3.818e-4 | 3.797e-4 | 标记/脚朝向/roll/轴与 49 根骨通过，19 根受对照代理边界影响 |

  父级一致/不同：默认样本 14/54、breast 样本 14/58（解剖链重挂预期差异）。产物：`assets/arp/{nren12,role1_export,role1,nren12_smartdepth,nren12_breast,role1_export_breast}_real_sample_{rust,blender,compare}.json` 与对应 `*_report.md`。
- **边界记录**：
  - 遮挡 / 缺标记 / 射线未命中：`auto_detect_reports_missing_required_marker`（缺 `hand_loc` 报可读错误）与 `auto_detect_reports_ray_miss_outside_mesh`（`neck_loc` 超出身体网格、`smart_depth=false`）通过；真实样本 role-1.glb 无手部侧车、左手特写检测失败（「未检出完整手部，请重新框选」）、右手特写成功，输出 42 手动 / 59 自动标记，`.l` 侧省略 25 个 `*_auto` 手指标记不猜（骨架仍生成 68 根变形骨）。
  - role-1.glb 左手缺失标记分支：原版 `_match_ref` 走 `translate_fingers`（`bpy.ops.transform.translate` GLOBAL 平移 `finger_bones`）；对照脚本后台没有 UI 编辑上下文，`_TransformProxy.translate` 为 no-op，故原版侧 19 根左手手指骨停在模板原位，Rust 与之一致地按原版同式 `hand.tail - index1_base.head` 平移。核验：19 根超差骨的 Rust − 原版 head 平移向量恒为 (0.0070, −0.2105, −0.1385)（骨间离散 <1e-5），等于 `hand.l.tail (0.580473, −0.203701, 1.036216) − human.blend index1_base_ref.l.head (0.573474, 0.006757, 1.174707)`；roll/轴与 Rust 一致（≤5e-6）。该分支除该代理边界外无其他偏差，报告已注明。
  - 服装附件：三样本的对照输入均为 Studio 载入的身体网格 `body_mesh`（nren-12 45863 顶点/74293 三角形，role-1 与 role-1_export 26575 顶点/50568 三角形，含随主网格附着的内容）；独立服装/附件对象的绑定与蒙皮不在 1.8 身体骨架对照范围，未验证。
- **测试实跑**：`cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib` → **299 通过，0 失败，44 忽略**（日志 `workspace/arp-core-test3.log`），`arp::*_fixture` 全部通过（含 `auto_detect_fixture` 5 项、`match_ref_fixture` 2 项、`arm/leg/spine/head_align`、`smart_skeleton`、`neck`、`twist`、`breast_fixture`、`pipeline_fixture`、`deform_rig_fixture`、`bind_heat_fixture`、`bind_objects_fixture`、`twist_weights_fixture` 等）；`cargo test --locked --manifest-path projects/studio/Cargo.toml -p studio --bin studio arp_rig` → **5 通过，0 失败，99 过滤**（`workspace/arp-studio-test3.log`）。
- **骨热测试「通过 / 失败 1 项」矛盾澄清**：2026-12-28 FaceIt 条目里「核心库 295 通过、43 忽略、ARP 身体骨热独立测试失败 1 项，未改 ARP」是当时会话的旧快照，与现状不符；当前代码下 `arp::bind_heat_fixture::bind_heat_matches_blender_fixture`（5 用例）通过，model-core 299 通过 0 失败 44 忽略，无骨热失败项。`arp/mod.rs` 中 `mod bind_heat_fixture;` 缺 `#[cfg(test)]` 只在普通构建产生 unused 警告，不影响测试结果；本轮未改骨热实现与 `mod.rs`。
- **1.8 验收结论**：已完成——三份真实样本（默认、smart_depth、role-1 无侧车）与两个 `--breast on` 分支补齐对照；轴向分量在 1e-3 容差口径下全部通过（旧 5e-4 下仅 2 根臂骨轴分量超差的精度边界已定性与量化）；`neck_loc`/`chin_loc` 换算完成并记录依据；遮挡/射线未命中/缺失手指标记/服装附件边界记录在案。阶段 1 全部条目（1.1–1.8）验收通过；剩余：阶段 2 部分条目收尾与阶段 3。

## 2026-12-28 · ARP 身体移植 3.1 对象级绑定（modifier / parenting / bind_finalize）

- 新增 `arp::bind_objects` 纯 Rust 对象层（`BindObject`/`BindModifier`/`BindScene`/`BindState`/`BindPrefs`），移植 `add_armature_modifiers`、`bind_finalize`、`bind_parent`。`add_armature_modifiers` 覆盖 `remove_current` 移除全部 ARMATURE、`rig`/`rig_add` 创建与空目标补写、`rig` 新建写 preserve/editmode/on_cage、`rig`/`rig_add`/MIRROR 上限 50 次上移（MIRROR 在变更中的列表上迭代，多个 MIRROR 相对顺序反转）。`bind_finalize` 覆盖 `rig_add` 隐藏、代理骨架删除并把 modifier 指向 `rig_original`、删除代理骨时清除引用后再回填空目标、清空选择/激活 rig/`pose_position='POSE'`。`bind_parent` 覆盖偏好 `parent_bound_objects`（默认 true）的 `parent_set(OBJECT, keep_transform)`：夹具确认先写 `parent_inverse = inv(rig.matrix_world)` 再写回旧世界矩阵；关闭时仅 VHDS 清父级保持世界矩阵。
- 夹具 `assets/arp/bind_objects_fixture.json` 14 用例（7 modifier、3 parenting、2 bind_finalize、2 含代理骨的串联流程），`arp::bind_objects_fixture` 全部通过（对象/顺序/属性精确，矩阵容差 1e-4）。验证：`cargo test --locked -p model-core --lib` 298 通过 0 失败 44 忽略；`cargo test --locked -p studio --bin studio arp_rig` 5 通过。未做：`bind_set_collec`、`restore_scale_fix`、`_unbind_to_rig` 与 `_bind_to_rig` 其余每对象流程（optimize highres / apply shape keys / data transfer / scale fix / selected verts / selected bones）；3.1 仍未勾选。

## 2026-12-28 · 标注选择、面部编号与对称移动

普通点击只选中，按住 G 移动鼠标，无需左键，松开 G 确认。对称按钮改用左键按下切换和显式高亮。视口测试 81 通过、20 忽略。面部基础点显示 #1–#72。分区按钮后增加标注对称开关，默认关闭，按模型 X=0 镜像配对点。标注测试 22 通过、8 忽略。隔离工作目录 --check 骨架镜像与姿态探针未通过，根 artifacts 三份哈希不变。实窗截图黑屏，交互与保存重开尚待实窗验证。

## 2026-12-28 · ARP 身体移植 3.2 HEAT_MAP Split Parts 与 bbone rest 样条

- 定位并修复多连通块 `heat_split_parts` 约 7.8e-5 差异：根因是多段骨段端点采用线性等分，与 Blender `BKE_pchan_bbone_spline_setup({pchan,bone}, *arm, true, false, bbone_array)` 不一致（ARP 模板 `thigh_twist.l/r`、`leg_twist.l/r`、`spine_02.x` 为 ease=0、无手柄、scale=1，`equalize_cubic_bezier` 32 段折线等弧长使段端点相对线性等分偏移约 1.8e-4 骨长）。新增 `arp::bbone_spline` 逐行移植 rest 姿态 bbone 参数/手柄/分段样条与正差贝塞尔（`rest_segment_points`，含 `HandleType`、`BboneProps`），`prepare_heat_bind` 计算 `bbone_points` 供 `expand_sources` 按段展开；模板快照补充每骨 `bbone` 属性（ease/curve/scale/handle）。三骨复算峰值从 7.83e-5 降至 1.19e-7。
- `arp::bind_heat::bind_mesh_heat` 实现 `split=true` 的 Split Parts：按 `mesh.separate(type='LOOSE')` 连通块逐块独立骨热，再按原顶点索引写回（等价原版 join 后 `data_transfer NEAREST`）；单连通块与未拆分权重一致。
- 夹具 `assets/arp/bind_heat_fixture.json` 扩为 5 用例：`heat_only`、`heat_improve`、`heat_split_single`、`heat_split_parts`（两连通块 84 顶点/160 三角形）、`heat_split_improve`；`arp::bind_heat_fixture` 全部通过（组顺序、逐顶点权重 1e-5）。验证：`cargo test --locked -p model-core --lib` 296 通过 0 失败 43 忽略；`cargo test --locked -p studio --bin studio arp_rig` 5 通过。未做：`_bind_to_rig` 其他对象级步骤（optimize highres / apply shape keys / data transfer / preserve volume / scale fix / selected verts/selected bones / armature modifier 与 parenting）、`bind_finalize` 等与 PSEUDO_VOXELS/导出/界面。

## 2026-12-28 · FaceIt 动态约束对照

眼睑跟随距离按 mathutils 单精度平方、双精度累加和求比，唇部局部 X 旋转按兼容 XYZ 欧拉相加并还原缩放。role-1、role-1_export、nren-12_preview 自主适配骨架，回放原版 53 帧 basis 与属性，30,581 个姿态矩阵最大元素误差 3.576279e-7，骨头位置差零，约束参数相同。nren 应用中性姿态后 DEF-lid.B.L.003 静止矩阵仍有微差。四套形态键覆盖合计 940/940，峰值 0.007812079 mm。桌面 check 通过。核心库 295 通过、43 忽略、ARP 身体骨热独立测试失败 1 项，未改 ARP。未更新测试程序。

## 2026-12-28 · FaceIt 定位器、标注输入与矩阵对照

部件面板增加下颌、上下牙、左右眼 XYZ 微调，复用部件保存，双眼共同恢复。1 号改显示为下颌骨定位点。106/107 先取世界空间边界中点再转换，并列深度取首点。三模型默认双模式 758/758，Petite-01 手动 TRANSFER 130/130，role-1_export AUTO ARKit 52/52。72+2 输入检查名称和侧别，验证重排后各槽位。三样本全骨静止和父空间矩阵差值为零，未等同所有动态矩阵或自动标注位置正确。

核心库 294、桌面 77 项通过，GLB 回读通过。隔离调试版 workspace/tests/faceit-1228-ui/studio.exe 自检仍有镜像、颈部问题，探针 15/17，三份基线不变。按既有约定暂停实窗自动测试。仍需实窗重开与视觉验收、非默认高级选项、不同来源拓扑、动态矩阵及实际标注空间对照。

## 2026-12-28 · FaceIt 次级网格权重默认值与缓存

Blender smart_bind RNA 确认默认 AUTO。新工程、缺省字段及核心库默认统一为 AUTO，显式选择保留。含睫毛、眉毛或面部毛发的旧形态键页缺少模式信息，须重新生成。共用生成入口复测 AUTO、TRANSFER 各 379/379，峰值 0.0078121 mm。核心库常规 293 通过，Rust 1.100.0 桌面 check 通过。未发布新版，其他高级选项仍待核对。

## 2026-12-28 · 三模型默认支点双模式严格回归通过

- 对齐眼睑 XYZ 复制旋转前乘、按父空间最终骨长定位约束目标、按 Blender heat_limit_weight 顺序计算小权重。nren-12_preview 分组 A2F 下 16 根眼睑变形骨四阶段、应用后静止矩阵及两侧睫毛最近点索引一致。两根上睑控制骨仍有极小姿态矩阵差异，未宣称所有中间值逐位一致。
- 逐顶点 0.01 mm 门槛，AUTO、TRANSFER 各 379/379。Petite-01 各 130 项峰值 0.0009933 mm，role-1 各 119 项峰值 0.0007635 mm（无舌组），nren-12_preview 各 130 项峰值 0.0078121 mm。另测 Petite-01 手动 102 TRANSFER 130/130，峰值 0.0021433 mm。常规 292 通过，桌面 check 通过。未发布可执行文件，未覆盖全部定位器操作及高级参数。

## 2026-12-28 · 108 舌骨定位修复后复测（眼睑修复前）

- 108 先在世界坐标取舌头中点再转换。nren-12_preview 三舌骨静止矩阵、1186 个求值坐标一致，接缝错配归零。三模型默认支点 AUTO 379/379，TRANSFER 353/379，0.01 mm 门槛不变。Petite-01 和 role-1 均无回退，nren-12_preview 分别 130/130 和 104/130。
- TRANSFER 剩余 ARKit 15、A2F 11 项睫毛超差，峰值 0.9791382 mm。A2F 的 DEF-lid.B.L.002、DEF-lid.T.L.003、DEF-lid.T.R.003 静止矩阵旋转部分有差异，平移相同。原版静止矩阵回放 16 通道一致，仅换原版通道即消除 4 + 436 个索引差异，权重单独回放无改善。常规测试 291 通过，专项仍未通过。

## 2026-12-28 · FaceIt 默认支点三模型 AUTO / TRANSFER 全分组回归（修复前）

- `grouped_eye_roundtrip` 增加焊接皮肤和口腔分区映射检查。0.01 mm 门槛下，Petite-01 两种模式均 130/130，role-1 均 119/119（无舌头，FaceIt 四个分组的 11 个舌形均静止，Studio 不生成，单独计为不适用）。nren-12_preview AUTO 117/130，TRANSFER 91/130。常规 291 通过，跨模型专项未通过。
- nren 的舌头权重三个阶段均在 1e-5 内。原版静止矩阵回放三个舌骨通道精确一致，独立静止矩阵存在微差，32 个源点坐标不同、6 个传递权重超差，舌形峰值 1.617368 mm。TRANSFER 睫毛另有 0.979138 mm 偏差。仅新增测试与原版采集能力，生产求解未改。

## 2026-12-28 · FaceIt A5/A6 Petite-01 TRANSFER 双支点回归

- Blender 5.2.3 LTS + FaceIt 2.3.62，默认支点 `petite-1227` 与手动 102 下移 10 mm 的隔离实验 `petite-manual-1228` 各 130/130 通过。八个网格逐顶点门槛 0.01 mm，峰值分别 0.000993 和 0.002143 mm。结果见 `workspace/tests/faceit-p0/` 两组快照下的 `scratch/*.grouped.transfer/errors-mm.json`。覆盖此前同一手动样本的 103/130 结果。
- `classic_hull.rs`、`bullet_hull.cpp` 及 `vendor/bullet/LinearMath` 接入 Blender 上游 Bullet 凸包、合面及最近面法线。手动组 38 点、72 个有向三角面和主选区一致。`classic_bind.rs` 对齐 BKE_defvert_normalize_ex 先算比例再乘权重，睫毛峰值 0.000534 mm。
- model-core 常规 291 通过、43 忽略，桌面 cargo check 通过。仍需其他模型、AUTO、骨热中间数据与操作界面验收。未发布新桌面版本。

## 2026-12-27 · ARP 身体移植 3.2 HEAT_MAP 骨热绑定核心

- 复用 FaceIt 骨热：`loader/selection_heat.rs` 拆出 `solve_columns`（原始列解，不筛选/不 remap）与 `auto_raw_columns`（不缩放坐标），`solve_signed` 保持原行为；`loader/jaw_heat.rs` 增加 `auto_heat_columns` 返回每展开骨段一列 f32 原始解。
- 新增 `arp::bind_heat`：`prepare_heat_bind` 复刻 `bind_prepare` 变形骨（Improve Hips 启用两侧 `c_thigh_b.side` 变形、遇已 deform 整体关闭；Improve Heels 新建 `foot_heel_h.side`，head=foot.head/tail=heel_ref.head；骨段乘 `rig_scale` 转世界坐标）；`heat_weights` 按 Blender `armature_skinning.cc` 展开 `bbone_segments>1` 变形骨为多段热源（模板 5 骨 `thigh_twist.l/r`、`leg_twist.l/r`、`spine_02.x` 各 5 段，按 bone list 倒序入列），单段骨写 `heat_limit_weight`，多段骨正解 f32 累加且末段仅按 `heat_limit_weight(sum)<=0` 丢弃、保留未 remap 总和；`improve_bound_weights` 接 `weight_improve::improve_weights`。
- 模板快照 `assets/arp/human_template.json` 由 `tools/arp_reference.py` 重新生成并新增每骨 `bbone_segments`；`TemplateBone`/`EditBone` 增字段（`create_bone` 默认 1）。`leg_align.rs` 补 17240–17298：无 `thigh_b_ref` 时 `c_thigh_b` 由 `thigh_ref` 派生（head=`thigh_fk.head - dir/7`、tail=thigh head）并拷贝 `thigh_ref.roll`，供 Improve Hips 提升为变形骨。
- 新增后台脚本 `projects/studio/tools/arp_bind_heat_fixture.py` 与夹具 `assets/arp/bind_heat_fixture.json`（162 顶点/320 三角形合成身体网格，`heat_only`/`heat_improve` 两用例）；新增 `arp::bind_heat_fixture` 对照通过：变形骨顺序、head/tail（≤2e-4）、组顺序与逐顶点权重（容差 1e-5），`heat_improve` 含 `improve_weights` hips/heels/twists。
- 验证：`cargo test --locked -p model-core --lib` 287 通过 0 失败 41 忽略（`arp` 49 项）。未做：`_bind_to_rig` 对象级流程（split parts / optimize highres / apply shape keys / data transfer / preserve volume / scale fix / selected verts / selected bones / armature modifier 与 parenting）、`bind_finalize`/`bind_set_collec`/`bind_parent`/`restore_scale_fix`/`_unbind_to_rig`、PSEUDO_VOXELS（3.3）、GLB 导出（3.5）、FaceIt 联合与旧代码移除（3.6）、实窗。

## 2026-12-27 · ARP 1.8 扩展对照（role-1_export、nren-12 smart_depth）

- 同一对照脚本与口径扩展到第二真实样本 `role-1_export.glb`（26575 顶点/50568 三角形，侧车 2 手）与 `nren-12_preview.glb` 的 `--smart-depth on` 分支：`_auto_detect` → `_match_ref` → `_set_skeleton` → `_align_arm/leg/spine/head_limbs` 全链路。
- `role-1_export`（默认 `smart_depth=false`）：84/84 自动标记同名，最大分量差 2.384e-7；`foot_dir` 最大差 1.490e-8；68/68 变形骨同名，head/tail 最大差 1.773e-7，roll 最大差 7.313e-4（容差 1e-3），仅左侧 `arm_stretch.l`/`c_arm_twist_offset.l` 轴向分量 7.176e-4 超 5e-4（原版 `arm_ref.r` `z_axis·new_x=0.999999982` 的 f32 `acos` 精度边界）；父级一致 14 / 不同 54（解剖链重挂预期）。
- `nren-12` `smart_depth=true`：84/84 自动标记同名，最大分量差 2.980e-6；`foot_dir` 最大差 4.768e-7；68/68 变形骨同名，head/tail 最大差 1.788e-7，roll 最大差 7.249e-4，仅右侧 `arm_stretch.r`/`c_arm_twist_offset.r` 轴向分量 7.237e-4 超 5e-4（同精度边界，`z_axis·new_x=0.999999921`）；父级一致 14 / 不同 54。
- 结论：三次对照（nren 默认、nren `smart_depth=true`、role-1_export）结果一致——标记/脚朝向/位置/roll/拓扑均在容差内，唯一超差项为右/左臂 2 根骨的轴向分量（f32 `acos` 放大，roll 差仍 <1e-3），未改算法；严格「坐标/轴 5e-4 + roll 1e-3」判定仍为未通过（仅该 2 根骨）。
- 产物：`assets/arp/role1_export_real_sample_{rust,blender,compare}.json`、`role1_export_real_sample_report.md`、`assets/arp/nren12_smartdepth_real_sample_{rust,blender,compare}.json`、`nren12_smartdepth_real_sample_report.md`。`cargo test --locked -p studio --bin studio arp_rig` 5 通过 0 失败。未验证：`--breast on` 等其余参数分支、`role-1.glb`（无手部侧车）、`neck_loc` 肩耳 0.55 与 `chin_loc` 换算标定、遮挡/射线未命中/服装附件边界；界面与标注切 ARP（3.6）；未在实窗验证。

## 2026-12-27 · ARP 1.8 真实样本原版对照（nren-12）

- 为 `--arp-rig` 增加 `--dump <json>` 导出（`src/pose_detect/arp_rig_dump.rs`，`detect_rig_detailed` 保留输入与网格）：Pose/手部/下巴输入、手动/自动标记、`body_mesh` 顶点与三角形、`foot_dir`、变形骨 rest。新增开发脚本 `projects/studio/tools/arp_real_sample_compare.py`，读同一份 dump 在后台 Blender 5.2.3 LTS + ARP 3.78.46 上跑 `_auto_detect` → `_match_ref` → `_set_skeleton` → `_align_arm/leg/spine/head_limbs`（口径：手指标记由 MediaPipe 21 点提供并作为两侧共同输入，原版 LEGACY 网格粒子手指探测不参与对照；Rust 父级按确认的解剖链重挂单列）。
- 对照结果（`nren-12_preview.glb`，默认参数 `smart_depth=false` / 4 脊柱 STRAIGHT / 颈 1 / 扭转 1 / 五指）：84 个 `*_auto` 标记全部同名，最大分量差 2.891e-6；`foot_dir` 最大差 4.768e-7；68 根变形骨全部同名，head/tail 最大差 1.937e-7，roll 最大差 8.310e-4（容差 1e-3）；仅 `arm_stretch.r`、`c_arm_twist_offset.r` 轴向分量 7.812e-4 超 5e-4 轴容差——原版 `arm_ref.r` 的 `align_bone_x_axis` 中 `z_axis·new_x=0.999999936`（1-dot≈6.4e-8），`acos(dot)` 条件数把 f32 误差放大到 ~3e-4 rad，判为数值精度边界（差 0.0476°），非拓扑或位置差异；父级 54 根不同为解剖链重挂预期。
- 产物：`assets/arp/nren12_real_sample_rust.json`、`nren12_real_sample_blender.json`、`nren12_real_sample_compare.json`、`nren12_real_sample_report.md`。验证：`cargo test --locked -p studio --bin studio arp_rig` 5 通过 0 失败；真实样本 `--arp-rig` 默认运行与 `--dump` 运行退出码 0。未验证：role-1/role-1_export 等其他样本、`smart_depth=true`/`breast`/其他参数分支、`neck_loc` 肩耳 0.55 与 `chin_loc` 换算标定、遮挡/射线未命中/服装附件边界；界面与标注切 ARP（3.6）；未在实窗验证。

## 2026-12-27 · ARP 身体移植 1.7 应用检测接线

- 二进制 crate `pose_detect` 新增 `arp_rig` / `arp_rig_media` / `arp_rig_cli`：全身离屏取景 → MediaPipe Pose 33 点与手部 21 点回投影到 SHA 空间（手部优先 `*_hand_joints.json` 侧车，缺失侧按需调用手部特写检测，保持未经指骨居中校正的原始回投影点；下巴取 FaceIt 侧车的 `chin_bottom`，回退 `chin_center`）→ `PoseInput` → `pose_to_markers` → `auto_detect`（`smart_depth` 可配）→ `build_rig` → `DeformRig`。只读运行，不改模型/标注/绑定，保持 A/T 姿势直接拟合。
- `ArpRigSettings` 可配 `smart_depth`、手指开关/检测数、脊柱 3–6 段与三形状、`root_vertical`、颈/扭转段数、锁骨三对齐、Breast；默认值对齐 ARP Smart（`smart_depth=false`、4 脊柱、1 颈、1 扭转、STRAIGHT/STRAIGHT、五指、无 Breast）。`auto_detect_hint`/`pipeline_hint` 把 `AutoDetectError`、`MatchRefError`、`SkeletonError` 映射为中文可读提示。`--arp-rig` 命令行入口（`--model` 及上述开关）可无头验证。
- 验证：`cargo test --locked -p studio --bin studio arp_rig` 5 通过 0 失败（设置默认值、合成帧回投影与可见度提示、错误提示、`assets/arp/auto_detect_fixture.json` 网格 + `pose_to_markers` → `auto_detect` → `build_rig` 全链路逐标记（≤5e-4）/29 骨、CLI 参数校验）；真实样本 `nren-12_preview.glb` 运行 `--arp-rig`（默认 `smart_depth=false` 与 `--smart-depth on` 两次）均退出 0，67 手动标记 / 84 自动标记 / 68 根变形骨，手部来源侧车 2 手。未验证：真实样本逐骨/逐标记与原版 Blender 对照及 `neck_loc`/`chin_loc` 标定（1.8）、界面与标注切到 ARP 流程（3.6）；未在实窗验证。

## 2026-12-27 面部部件绑定（手测阶段）

八类折叠组，眼球和牙齿提供自动、合并、独立模式。附件默认跟随面部皮肤（TRANSFER），可选 AUTO，统一一键生成。对象、连通区域、三角面和单顶点指定保存在部件文件中。局部拾取使用静止几何。合并牙齿由用户标出一侧后可指定剩余顶点，未分清时不按高度猜测。Untitled-game 内存合并头部与睫毛，79,745 顶点保存重读后与独立网格一致。直接连皮的边界、实窗与新增附件原版专项尚待验收。

## 2026-12-28 FaceIt 2.3.62 一致性审计（未通过）

- 原版非对称摆骨表的 72 个基础项和 14 个特殊项按顺序逐组核对 head/tail/all，四套 .face 与本地原版逐字节一致。尚未验收自动标注语义和全部可选参数。
- FaceOptions 增加可选 jaw_pivot、manual_eyes、upper_locator、lower_locator，沿用模型坐标。手动 102 不改变 109，1 仍定位 DEF-jaw 和 jaw。已接入生成和缓存校验，界面未接独立定位器。上下牙覆盖有单元测试，眼球与牙齿手动分支待原版实测。
- 2026-12-28 A5/A6 最新复测（Blender 5.2.3 LTS，FaceIt 2.3.62，Petite-01 同一手动支点 TRANSFER 样本）。0.01 mm 全网格筛查通过 103/130，ARKit 11、A2F 10、Tongue 0、Phonemes 6 超差。皮肤 19 项，峰值 0.182098 mm。睫毛 8 项，峰值 0.039682 mm。原版清理后权重回放 9504 点扩展逐项 f32 相等，独立生成仍在上游微差后出现分支偏移。皮肤凸包 38 点成员一致，固定表面仅切换一条四边形对角线，Blender 最近面判定复现 16081→16089 的全部 8 点差异。待移植原版合面、三角化及最近面判定，骨热原始误差另查。以下是改前基线。
- Petite-01 TRANSFER 隔离对照，手动 102 下移 10 mm 仅作测试。四套共 130 条，按 0.01 mm 筛查，ARKit 18/52、A2F 14/46、Tongue 0/11、Phonemes 6/21 超差，集中于皮肤和睫毛。默认 ARKit 皮肤峰值 0.18497 mm，手动 0.18210 mm。优先比对皮肤 19273、15030 及睫毛 6274、7182 在原版绑定各阶段的源权重、传递和平滑。禁止用调整支点替代误差排查。

## 2026-12-27 FaceIt 独立眉毛与睫毛（前一版）

独立图元按 FaceIt AUTO 或显式 TRANSFER 绑定。Untitled-game 的 AUTO 睫毛和原版一样静止，TRANSFER 下 ARKit 编解码后睫毛最大误差 5.887e-6，眉毛 4.236e-7。另三模型重采样后眼部与眉毛 ARKit 通过 1e-5。ARKit 和 Audio2Face 当前页整片附件无位移时提示。未覆盖同图元局部分组、刚性区域、左右眼附属分组、完整手工分类和实窗验收。

## 2026-12-27 · ARP 身体移植定稿与阶段 0-1 起步

- 用户九项确认后定稿 [ARP 身体移植清单 V1.0](蓝图/ARP身体移植清单-V1.0.md)：只做人体，导出完全用 ARP 骨名，不兼容旧工程；首期变形骨+蒙皮+导出（含 Breast），控制器层与 Kilt/Spline/Bendy/手指 IK/三骨腿/Half Bones 二期；MediaPipe 保留并适配 ARP 参考骨拟合；FaceIt 独占面部，删除 `arp_bind_chin` 等头部辅助；旧自研身体代码直接移除。
- 阶段 0：后台 Blender 5.2.3 LTS 可启用原版 ARP 3.78.46。新增 `projects/studio/tools/arp_reference.py`，提取 `assets/arp/human_template.json`（human.blend：339 骨、67 变形骨、65 参考骨、23 骨集合）与 `assets/arp/body_datas.json`（身体表 109 项，剔除 77 项面部表，源 sha256 `e67b1a062ec10455ca7fbc8c7b5bc83af2951f9474023287898644417bfb4f76`）。已核对可复用 FaceIt 算子：`loader/selection_heat.rs`+`heat_solver.cpp`（Bone Heat）、`face/armature_inverse.rs`、`face/constraint_pose.rs`、`loader/selection_transfer.rs`。
- 阶段 1 参考骨拟合落地：新增 `crates/model-core/src/arp/{math,ref_rig,body_markers,match_ref,match_ref_hand}.rs`，逐行移植 Blender 骨骼 roll 数学与 `auto_rig_smart._match_ref` 的 BODY 分支（左右两侧直接拟合、无镜像 hack、LEGACY 手指语义、`fac=1` 初始缩放）；`tools/arp_match_ref_fixture.py` 在后台 Blender 5.2.3 跑原版 `_match_ref` 生成 `assets/arp/match_ref_fixture.json`（339 骨 head/tail/roll/X 轴/Z 轴）。`match_ref_fixture` 逐骨对照通过（容差 5e-4），`cargo test --locked -p model-core --lib` 256 通过 0 失败 40 忽略（`arp` 21 项）。`human_template.json` 增加 `initial_dimensions`（模板初始 Z 尺寸 1.8392913）。
- 阶段 1 收尾（MediaPipe 适配与网格自动检测）：新增 `arp/pose_markers.rs`（MediaPipe Pose 33 点 + 双手 21 点 → ARP 手动标记与 LEGACY 手指 `*_auto`；`neck_loc` 沿用 Studio 既有肩耳 0.55 比例，`chin_loc` 取 FaceIt 下巴锚点，待实机标定）与 `arp/auto_detect.rs`（`_auto_detect` BODY 分支，`smart_depth` 两路径、`foot_dir`/bank 脚朝向旋转、颈/脊柱/胸/头；剔除原版 LEGACY 手指网格探测，手指 `*_auto` 原样透传，死循环处加有限 guard）。`tools/arp_auto_detect_fixture.py` 用方块人形网格（184 顶点/324 三角，脚标记偏离脚中心）在后台 Blender 5.2.3 运行原版生成 `assets/arp/auto_detect_fixture.json`（depth=true/false 各 34 个标记），Rust 逐标记与 `foot_dir` 对照最大误差在 5e-4 内；`cargo test --locked -p model-core --lib` 263 通过 0 失败 40 忽略（`arp` 28 项）。
- 阶段 2 起步（2026-12-27）：新增 `arp/curve.rs`（`generate_nurbs_curve`/`get_curve_length`/`resample_curve`，`assets/arp/curve_fixture.json` 逐点对照）、`arp/edit_rig.rs`（可变编辑骨：`use_connect` 吸附父 tail、改 head/tail 联动相邻骨、`remove_bone`）、`arp/smart_skeleton.rs`（`_set_skeleton` + `set_spine` 参考骨/变形骨几何：3–6 段、STRAIGHT/MODEL_FIT/ARCHED、`root_vertical`、ARCHED+6 比例、`preserve_shape`、锁骨 STRAIGHT）、`arp/neck.rs`（`set_neck` 1–16 段 `subneck_i_ref`/`subneck_twist_i` 与 `neck_ref` 挂接）、`arp/twist.rs`（`set_arm_twist`/`set_leg_twist` 1–N 段几何与 `*_twist_2..N` 增删）。后台 Blender 夹具 `assets/arp/{spine_fixture,neck_fixture,twist_fixture}.json`：脊柱 10 组、颈部 6 组（1/2/3/4/5/16）、扭转 4 组（1–4），Rust 逐骨对照 head/tail/roll/X/Z/parent/connect/deform（容差 2e-4/5e-4），`cargo test --locked -p model-core --lib arp` 38 通过 0 失败。新增 `arp/breast.rs`（`set_breast`：`breast_0{1,2}_ref` 参考骨与 `c_breast_0{1,2}` 变形骨，几何取自末节脊柱参考骨并支持 `c_traj` 回退；禁用时删除），`assets/arp/breast_fixture.json` 3 组（脊柱 3/4 段、启用后禁用）逐骨对照通过。新增 `arp/head_align.rs`（`_align_head_limbs` 身体段：`neck_ref`/`head_ref` 拷贝到 `neck.x`/`head.x`/`neck_twist.x`/`head_scale_fix.x`、`subneck_i_ref` 拷贝到 `subneck_twist_i.x`、`*_twist_tar` 半长与位移，剔除面部块），`assets/arp/head_align_fixture.json` 2 组（neck 1/3 段）逐骨对照通过。新增 `arp/arm_align.rs`（`_align_arm_limbs` 默认 NONE 变形骨段，`assets/arp/arm_align_fixture.json` 2 组 twist 1/2 逐骨对照）、`arp/fingers.rs`（`set_fingers` 五种开关组合，`assets/arp/fingers_fixture.json` 4 组对照）、`arp/leg_align.rs`（`_align_leg_limbs` 默认 NONE 变形骨段含 POS_Z+ACTIVE 参考骨 roll，`assets/arp/leg_align_fixture.json` 2 组 twist 1/2 逐骨对照）。新增 `arp/spine_align.rs`（`_align_spine_limbs` 默认 NONE 变形骨段：`root.x` 经 `c_root` 反向 z 对齐后拷贝、`spine_XX.x` 从参考骨重拷、NONE 分支 deform 开关，`assets/arp/spine_align_fixture.json` 5 组逐骨对照）；`arp::smart_skeleton` 补齐锁骨 `MODEL_FIT`（原版无修改分支）与 `TILTED`（无控制器自定义形状顶点偏移），`assets/arp/spine_fixture.json` 扩为 12 组逐骨对照。新增 `arp::pipeline`（`run_pipeline`/`build_rig`）按原版顺序编排 `_auto_detect` → `_match_ref` → `set_fingers` → `_set_skeleton` → `_align_arm/leg/spine/head_limbs` → 可选 `set_breast`，`EditRig::from_ref` 承接拟合结果；后台夹具 `tools/arp_pipeline_fixture.py` 生成 `assets/arp/pipeline_fixture.json` 5 组（67/81/88/59/29 根 `use_deform` 骨，含 `fingers_to_detect=4` 与 `fingers_enable=False`；原版 1–3 在 LEGACY 下 `_match_ref` 自身 KeyError 不纳入），`arp::pipeline_fixture` 逐骨对照 head/tail/roll/轴/connect/deform 与父级通过（`spine_03+`、`subneck_twist_i` 的控制器父级首期留空）。新增 `arp::deform_rig::DeformRig::from_edit` 变形骨输出契约（只保留 `use_deform` 骨与 ARP 骨名/rest 矩阵；按用户确认的解剖链重挂父级：脊柱→颈→头、肩→上臂各段→手→手指、髋→大腿各段→小腿各段→脚→脚趾、胸→乳腺、扭曲骨按连续分段串联，未命中回退最近变形骨祖先），`arp::deform_rig_fixture` 复用 pipeline 5 组夹具验证骨集/rest/父级/无环/几何连续通过。`cargo test --locked -p model-core --lib arp` 46 通过 0 失败（2026-12-27 复核）。控制器/mch 骨（`c_subneck_*`、`c_neck_master`、`*_twist_tar`、`c_spine_*`）不建模；原版骨自定义属性（`neck_count`、`twist_bones_amount(_prev)`、`spine_count`）未建模。
- 阶段 3.4 权重后处理（2026-12-27）：新增 `arp::weight_mesh`（`VGroupMesh` 复刻 Blender 顶点组 add/remove 与成员顺序、`bone_side`/`bone_base_name`、`transfer_weight_verts`、`copy_vgroup`）与 `arp::twist_weights`（`get_transfer_twists_dict` 含 `use_previous`、`copy_twist_weights`、`smooth_twist_weights` 全部分支、`create_twist_vgroups`、`remove_previous_twist_groups`，首期 `secondary=NONE`）。后台夹具 `tools/arp_twist_weights_fixture.py` → `assets/arp/twist_weights_fixture.json`（twist_count 1/2/3 合成权重网格，OPERATOR/RAW 两路径与 hips/heels 同款转移，逐顶点权重与组顺序对照通过，容差 1e-5）。新增 `arp::weight_improve::improve_weights`（`bind_improve_weights` 身体段：Improve Hips `c_thigh_b.side`→`root.x`、Improve Heels `foot_heel_h`→`foot.side` 与临时组清理，随后 `smooth_twists` 复制+平滑；面部/眼睑与 `arp_bind_chin` 下巴细化剔除），夹具增 `improve_test` 用原版 `bind_improve_weights` 对照通过。`cargo test --locked -p model-core --lib arp` 48 通过 0 失败，全量 lib 286 通过 0 失败 41 忽略（2026-12-27 复核）。
- 未做/未验证：阶段 2 剩余 `_align_arm_limbs`/`_align_leg_limbs` 控制器与权重更新段、`set_toes` 五趾链、`set_arm_*`/`set_leg_*` 其余控制器段、`_initialize_armature`/`_finalize_armature`/`edit_rig`、锁骨 MODEL_FIT/TILTED、`set_spine` `bottom`/主控/反向/拉伸/权重更新组、`_align_head_limbs` 面部以外剩余控制器段、`align_neck_master`/`align_spine_master_bones`、锁骨 TILTED 的 `c_shoulder` 自定义形状顶点偏移；2.10 输出契约已落位（GLB 导出映射留阶段 3.5）；2.1 已核对无变形骨改动；`pose_to_markers`/`auto_detect` 尚未接入二进制 crate 的 `pose_detect` 管线（含双手 21 点回投影），`neck_loc`/`chin_loc` 换算待在真实角色样本上标定；阶段 3 蒙皮与导出未动；未跑整个工作区测试套件；未在实窗验证。

## 2026-12-27 · FaceIt 眼球分组与预览

已移除 eyeLook 固定角度驱动，保留身体眼骨。共用及独立眼球按左右组计算原版上下极点中点并烘焙。三份当前标注样本 ARKit 眼球保存重读对照通过，最大误差 7.99e-7。已有眼部数据需重新生成。未做实窗穿模验收，未覆盖眼球和皮肤焊在同一图元的情况。

## 2026-12-27 · 手部特写单手分区裁剪与自动识别优先

- 手部特写所有取景统一按正式身体分区标签裁剪目标侧手部与腕缝短前臂袖口，其它身体部位不再进入离屏图；取景腕点、掌心和指链贴合点优先取分区标签，未标注手部才回退 Pose 或几何。自动识别同样优先用分区取景裁剪，失败且未提供外部定位时才运行全身 Pose 复核。
- 手部特写打开不再执行全身手部定位，一次打开只创建一个后台 worker 复用离屏渲染器与模型快照；翻面、旋转和重新定位不再重载模型。手指组「手动框选」改为自动失败后的兜底入口。
- 验证：`model-core` 的 `hand_region` 单测通过；`Untitled-game.glb` 实测左右手特写采样前景像素 `far=0`，首帧取景 859 ms、同会话第二次 163 ms（调试构建另含首次模型加载约 45 s）；`two_stage_hands` 在 nren-12_preview 与 role-1_export 通过。桌面实窗手测与整套 `--check` 未跑。

## 2026-12-27 · FaceIt 四套表情与真实眼部全网格逐顶点验收通过

- Blender 5.2.3 + FaceIt 2.3.62 原版独立采样，Rust 自主拟合、绑定和烘焙。按每套各一次中性和全部峰值姿态，共对照 12,317,904 个顶点位置，欧氏距离达到 `1e-5` 的点次为 0。Audio2Face 46 键峰值 `5.236e-6`、Tongue 11 键 `1.516e-6`、Phonemes 21 键 `2.901e-6`、ARKit 52 键 `5.714e-6`（向上取整）。
- `nren-12_preview` 含全部 8 个部件，双眼球 1,138 点峰值 `9.62e-7`，两片睫毛 5,634 点峰值 `1.491e-6`。其中 2,844 点一片在原版自动绑定后无变形权重，原版和 Rust 均静止，保留异常，不补权。`role-1` 与 `role-1_export` 对照头壳和上下牙，缺舌跳过 Tongue。此项验证动作峰值，不替代视觉手测。已有工程须重新生成形态键才应用修复。

## 2026-12-26 · FaceIt 三模型自主蒙皮和 ARKit 逐顶点精度通过

- 按 Blender 5.2 的编辑骨定向、父空间静止矩阵、对象缩放顺序与 Eigen 单精度矩阵分解对齐。模板编辑滚转角取自拟合前的共用 FaceitRig，运行时不读取模型快照。舌骨范围按插件 Python 浮点顺序写回。
- `nren-12_preview`、`role-1`、`role-1_export` 最终头部权重峰值依次为 `6.87e-8`、`1.96e-6`、`3.76e-6`，超差顶点均为 0。ARKit 52 键加中性姿态的头部轨迹峰值依次为 `2.61e-6`、`7.58e-7`、`5.44e-7`。有舌模型舌部峰值 `1.50e-6`，最近邻差异 0。
- 17 次专项检查通过，工作区常规 338 通过、0 失败、78 忽略。保持 `1e-5`。眼球和睫毛为运动探针，未对照真实全网格。Audio2Face、Tongue 独立表情集、Phonemes 尚需原版逐顶点验收。旧工程包仍按原数据恢复，需重新生成才能使用新版算法。

## 2026-12-26 · 形态键工程重开与取消生成

`ModelBonesStudio-2101.exe` 与原手测版同目录。模型加载、标注和预览几何就绪后自动尝试恢复工程包，保留手动恢复。生成可在计算阶段之间取消，主线程接收结果时再次拦截，取消不提交标注和形态键。移除旧分套文件读写。常规 338 通过、78 忽略，覆盖取消已排队结果、备份失败及原包保留。单独运行 `reopen_saved_shape_batch`，当前 stretch-130 和 stretch-119 工程在新进程解码成功，文件内容未变，早期 round130 校验不匹配。未实窗验证自动触发与画面，未做断电测试。身体、独立打包、效果与精度后置。

## 2026-12-26 · FaceIt 手测版

`projects/studio/FaceIt-Preview-1226/ModelBonesStudio.exe` 用 Rust 1.100 dev 编译，依赖项目内现有资源。命令行 `--glb-info` 已读取默认模型，退出码 0。面部面板保留形态键和骨架页，隐藏控制器及旧表情入口，移除形态键页时间轴、人工修形和重复导出占位。选择变化后需重新生成或恢复才能导出。工作区常规测试 338 通过、77 忽略。未实窗手测。原版精度专项继续保留 1e-5 验收，暂不阻塞手测。

## 2026-12-26 · Blender 五阶段矩阵与双侧下唇隔离

`faceit_reference.py --snapshot-parts --lip-stages` 在已有 placement 快照基础上采集三个模型的右下唇及输入骨矩阵。恢复后与原版基线一致。`classic_lip_constraint_stages` 五阶段均在 1e-5 内。nren-12_preview 起点在两次位置复制后仍相同，旋转、缩放复制后 Z 差依次为 -4.77e-7、-9.54e-7。另两模型在约束前已有微差。

`classic_heat_stages` 仍失败。原版静止骨架输入下，nren-12_preview 有 19 个顶点热源成员不同，右侧 DEF-lip.B.R.001 涉及 17 个，左侧 DEF-lip.B.L.001 涉及 2 个。`classic_lip_heat_isolation` 仅用于诊断，在测试中将这两根换回原版姿态后成员差异归零，但三个模型仍分别有 160、137、66 个顶点原始热权重超差。后续需核对相邻上下唇骨和父空间变换。核心常规 231 通过、37 忽略，本轮未改生产求值。

## 2026-12-26 · 右下唇逐约束验证

`classic_lip_constraint_stages` 通过，三模型 MCH-jaw_master.001 和 lip.B 起点与原版一致，未验证父骨旋转缩放。nren-12_preview 的右下唇起点在 Rust 四个约束前后不变，原版快照仅有最终值。按 Blender 单精度 Eigen SVD 替换极分解，以及联合局部空间完整转换的两轮试验均使权重退步，已撤回并复测恢复原峰值。核心库 231 通过、36 忽略。还需要原版约束中间矩阵对照。

## 2026-12-26 · 原版静止骨架输入下的中性端点

`classic_neutral_endpoints` 单独对比原版 pose。nren-12_preview、role-1、role-1_export 的骨头位置分别有 43、20、35 处浮点差异，峰值 9.537907e-7、2.4030288e-7、2.3854224e-7，均出现在右下唇 lip.B.R.001 及其变形骨。骨尾也均在 1e-5 内。按 Blender 第一行展开三阶行列式后，左上眼睑局部静止矩阵仍为 1.0788441e-5，三模型最终权重峰值未下降。model-core 常规 231 通过、35 忽略。下一步逐约束对照右下唇的父变换及两次位置复制。

## 2026-12-26 · 中性姿态与拉伸标定分阶段验证

按 Blender 5.2 `stretchto_evaluate` 对齐继承 Y 缩放、PLANE_X 归一化、VOLUME_XZ 体积计算和缩放顺序。烘焙标记 FCSHAPE4。常规离线 338 通过、74 忽略，130 / 119 键导出零空键，位移分量差 0，叠加最大距离差 2.299e-6。

`classic_heat_stages` 使用原版 pose / applied 端点时三模型热源集合无变化，骨段误差 0。用参考静止骨架与约束自行求中性姿态，nren-12_preview 仍有 19 个热源集合改变。完整自主拟合 nren-12_preview、role-1、role-1_export 最终头部权重峰值 0.15204941、0.00107473、4.88298e-5，三模型各三项专项测试仍失败。仅调整旋转和缩放的局部空间往返使两个 role 模型退步，已撤回。继续核对父空间和约束求值，阈值不变。

## 2026-12-26 · Bone Heat 原版求解器对齐与下唇定位

`model-core` 通过 C++17 静态编译 Blender 5.2 锁定的 Eigen 8a1083e，采用双精度 SparseLU 求解 MᵀM 与 Mᵀb，并对齐三角形面积运算顺序。缓存头升级到 FCSHAPE3，旧包需要重新生成。离线工作区 337 通过、0 失败、73 忽略。真实 130 / 119 键回读均无空键，合计 8,198,125 个位移最大分量差 0，姿态叠加最大距离差 2.299e-6。

按 nren-12_preview、role-1、role-1_export 顺序，使用 Blender 骨段的 classic_reference_heat_only 峰值为 1.86e-9、2.98e-8、1.86e-9。改用自主拟合骨段后，顶点坐标差均为 0，但 classic_raw_heat 和 classic_head_weights 共六项仍超差。最终头部峰值 0.152049、0.00107755、4.8873e-5。热源骨组变化顶点 20、0、0。nren 顶点 1909 从单根 DEF-lip.B.R.001 变为另含 DEF-chin.R 与 DEF-cheek.B.R，另两模型峰值顶点 4814、7451 的热源强度存在偏差。下一步追查拟合、应用姿态及缩放后的骨段坐标。保留 1e-5 验收线。

## 2026-12-26 · 原键保护、组合姿态及独立热扩散对照

源 GLB 形态键保留与同名冲突中止已通过二次导出测试。限制 PATH 只包含 Windows 系统目录后，核心测试程序从已有标注生成并回读 130 / 119 键，均无空键，导出位移误差为零。尚未在干净机器验收完整应用与自动标注。

`export/verify.rs` 重建 GLB 骨架，胸、颈、头旋转叠加多套表情，与程序内蒙皮对照。两组分别有 27719 / 26533 个顶点同时受影响，最大距离误差 2.298646e-6。

`classic_reference_heat_only` 固定 Blender 顶点和骨段，三模型原始热权重峰值依次为 nren-12_preview 6.25849e-7、role-1 1.16527e-5、role-1_export 4.96507e-5。后两者 DEF-jaw 超差，分别涉及 2153 / 7749 个超差顶点。仅改 area_tri_v3 叉积顺序得到 5.96e-8 / 1.32024e-5 / 5.22435e-5，已撤回。继续核对 Blender meshlaplacian.cc 的最小二乘求解与当前直接消元差异。静止骨架左上眼睑局部矩阵峰值 1.0788441e-5，最终变形尚未验收。

## 2026-12-26 · 工程包与导出逐顶点核验

`nren-12_preview` 的 130 键和取消舌部指定的 119 键两组共比较 8,198,125 个顶点位移，最大分量误差 0。基础位置、关节、蒙皮、材质、贴图和目标名称顺序通过。此结果只核验工程包至 GLB 数据一致性。原版变形精度、已有形态键的保留、身体姿态叠加与干净离线环境仍待验收。

## 2026-12-26 · 舌部可选

无舌部定位时跳过 Tongue，保留其他预设原有通道。只选舌部时跳过生成，不覆盖原包。`nren-12_preview` 隔离工程保留与取消舌部指定分别通过 130 和 119 键 GLB 回读，均无空键。`role-1` 和 `role-1_export` 均读回 119 键，导出仍受 60 骨检查限制，前者 28 骨缺眉骨和指骨，后者 58 骨缺眉骨。未改变身体骨架契约。

## 2026-12-26 · 四套真实烘焙回读

`nren-12_preview` 隔离副本通过真实生成、工程包重读和 GLB 回读。130 键均有有限非零位移，默认权重归零，单皮肤 60 骨。睫毛清理后允许空权重保留原位。`role-1` 与 `role-1_export` 缺少舌头指定，四套联测未通过。原版逐点 1e-5 和实窗效果仍待验收。

## 2026-12-26 · 睫毛接入与多套 GLB 导出

正式生成将独立 Lash 图元交给 ClassicMesh::Eyelashes 和原有 bind_lashes，校验局部三角形、部件区间、已指定口腔图元完整性与睫毛拓扑。未分侧眼球和未区分上下的牙齿不参与。形态键页新增导出 GLB，输出到原模型同目录，重名编号；要求已保存、选择一致和身体 60 骨齐全。导出和预览共用工程包解析，按追加顺序写入有效图元，默认权重为零，不输出内部 neutral 或面部骨架。命令行未找到包时仍可输出身体草稿。旧 JSON 不再作为正式导出输入。单内嵌缓冲、内嵌贴图、无图元扩展限制仍在。调试构建通过，334 通过、0 失败、71 忽略。130 键回读使用真实模型网格和合成位移，未验证真实生成包全流程、实窗、跨模型精度与干净环境。

## 2026-12-26 · 形态键跨套组合与原版烘焙修正

生成包预览按追加后的唯一键名直接调权重，切页保留其他套的数值，临时 GPU 槽叠加其他页相对位移，全部归零清除组合。组合不写入工程，恢复时回到中性。按 FaceIt `bake/bake_shapekeys_operators.py` 扣除求值静止位移，并在两键共存时从 `mouthClose` 扣除 `jawOpen`。网格缓存改为 `FCSHAPE2`，旧包需重新生成。调试构建通过，331 通过、0 失败、71 忽略。新增合成数据测试覆盖相对位移、稀疏缺项、重名和临时槽。未做实窗或真实模型逐顶点验收，尚不能判定 1e-5 达标。

## 2026-12-26 · 停用旧固定 52 键流程

普通面部标注保存和自动识别不再触发固定 52 键烘焙或八点嘴型重算。身体及部件保存仍按需重载。模型操作和面部绑定入口转至形态键页，页脚仅保存标注。正式生成仅使用勾选集和工程包，旧 `--faceit-bake` 明确退出，不兼容、不回退，不删除已有文件。ARKit 52 项仍可单选或多选。调试构建通过，工作区 329 通过、0 失败、71 忽略。真实模型标注保存保护测试属于忽略项，未运行实窗。

## 2026-12-26 · 形态键多选生成与工程包

形态键页已接入四套按勾选顺序生成、逐套进度、分套预览、归零和聚焦。生成使用共享拟合逐套编码，校验后联动保存面部标注与 `face-shapes-selected.bin`，替换前备份，不提交身体草稿。进入形态键页且模型已加载、无预览时尝试恢复，也可手动恢复。切页归零，保留待生成的选择。普通标注保存仍有旧 52 键路径，单套临时预览与工程包独立。尚未实现跨套同时混合，睫毛与未分侧眼球未纳入，精度与统一 GLB 导出未验收。

调试构建通过，工作区 329 通过、0 失败、71 忽略。早期实窗尝试未确认生成文件，按用户要求暂停自动实窗测试，后续由用户手测。既有应用自检 15/17，索引检查仍有路径、脚本及 contact_guard 问题。

## 2026-12-26 · 多选预设追加与分套烘焙（第一阶段第 3 项，部分完成）

四份嵌入资源与本机 FaceIt 2.3.62 `resources/expressions` 的 JSON 内容一致。独立调用 `core/detection_manager.py` 的 `get_expression_name_double_entries` 验证 15 种非空组合。ARKit 后追加 Tongue 时保留 `tongueOut` 和 `tongueOut.001`，反序则后者归 ARKit。四套共 130 个追加名称，不含中性槽。此规则仅用于表情列表，不能推断已有 GLB 重名键的处理。

`ExpressionBatch::plan` 和 `PreviewGeometry::bake_sets` 共用一次骨架拟合并分套生成网格，单套入口复用。工作区 327 通过、0 失败、71 忽略。组合测试覆盖命名、顺序和非法选择，未验收真实模型多套位移、跨套同时预览或原版完整追加动画。多选界面、正式保存重开及部件变更重算仍待接入。

## 2026-12-26 · 形态键工程恢复与标注校验（第一阶段第 1 项，部分完成）

面部或下唇侧点修改保存前复用预览工作点校验。请求网格预览时优先校验工程中当前集合的形态键，读取失败只临时重算，手动读取仍显示错误。工作区 326 通过、0 失败、71 忽略，新增恢复分支测试。尚未实窗重开验收。正式保存末端仍走旧 52 键链路，部件单独修改尚未触发完整面部重算，未完成多选与原版精度验收。

## 2026-12-26 · FaceIt 范围调整（14:26 确认，功能仍部分完成）

以[形态键生成专项 TODO](蓝图/Blender-FaceIt-迁移TODO.md)顶部为准。四套预设支持多选是目标。已有单套预览、控制器和轨道测试不能证明多选生成、正式保存重开或导出可用。下一步统一标注保存和预览计算，按原版逐项验收绑定和形态键。不再把控制器、动画轨道或面部骨架合并列为交付前置。最终 GLB 保留 SHA 身体骨架和蒙皮，面部用形态键，排除 FaceIt 生成骨架及控制器。以下按历史时间保留旧范围和证据。

## 2026-12-26 · [FaceIt 专项](蓝图/Blender-FaceIt-迁移TODO.md) A03、A11、A14 实窗预览（部分完成）

- 控制器页新增“准备控制器预览”和“聚焦面部”。无有效面部点时调用原生 MediaPipe 草稿识别，已有有效点直接使用，随后生成面骨、避开抽屉取景、烘焙网格。关闭抽屉或模型不匹配时阻止后续自动串联。未自动提交标注和正式形态键资产。
- nren-12_preview 空工程用实窗预览入口触发同一准备方法。实窗消息拖动 mouthPucker、mouthRollLower，修复右键未取消控制轴和滑块编辑时提示换行造成布局偏移。归零、Esc、右键的口部截图区均无超过 5 灰阶的像素差。包含叠加层，不能代替逐顶点验证。实窗测试使用外部 Python 驱动，应用路径为 Rust 与原生识别库。MediaPipe Clearcut 连接失败未阻止推理，仍需核查离线发行配置。
- 调试构建成功，工作区 323 通过、71 忽略。自检左右镜像语义、neck_turn 仍失败，探针 15/17。输入 GLB 和三份仓库报告哈希未变。

## 2026-12-26 · [FaceIt 独立制作流程](蓝图/Blender-FaceIt-迁移TODO.md) A01、A11、A13（部分完成）

第一阶段以新 GLB 在无 Blender/Python 环境中导入、自动标注、工具调整、默认动作与形态键控制、工程保存重开为准；独立 GLB 导出后移，待面部与身体骨架融合后统一导出。高级表情创建、形态键手工编辑延后。当前未完成独立交付。

- A01 修复 GUI 解析 `--input` 后被默认模型覆盖和对象树标题固定。双隔离实窗无需 role-1_export 即打开 nren-12_preview，标题一致。控制器页仍提示先生成面部骨架，拖动与网格联动未验收。
- A11 原版 FaceIt 后台读取 Rust 模板，52 个同名标准通道及两个自定义滑块的目标列表一致，再导出由 Rust 回读。区域需写 `Other`，原版加载将 0.5 倍率重置为 1。Studio 保留自定义倍率和区域，按名称合并。标准重映射、非单位标准倍率和对象绑定暂拒绝。多目标倍率不一致或非 ARKit 仍保存 Studio 模板。未验证 Blender 实际驱动效果。
- A13 开发期权重轨道仅支持当前 v3，必须包含控制分配和对象清单。四套预设验证旧版拒绝时输入、反解文件和备份不变。`bake_object_curves` 支持写入逐部件覆盖曲线和序列化回读，反解按 1e-5 检查共享控制器冲突，报告帧、部件和通道。GPUI 整段双向转换已接后台任务和页脚进度，提交前允许取消。四套动作集在磁盘测试中取消后原轨道与备份保持不变。工作区 324 通过、71 忽略，构建通过。实窗只验证空闲页脚，长动画点击取消待测。后续已接入 `target_mask`，保存关键帧时记录部件开关，帧间保持前一键状态，播放与反烘焙恢复。v3 输出开关引起的部件差异曲线。工作区 325 通过、71 忽略，真实 GPU 回读验证主体屏蔽及恢复。任意独立强度曲线的界面采集、播放和实窗多部件操作仍待验收。
- 工作区 322 通过、71 忽略，调试构建通过。隔离自检仍有左右镜像语义和 neck_turn 问题，探针 15/17。实窗启动也会写报告，必须同时隔离资源根和工作目录。首次输出已另存并恢复三份报告基线。

## 2026-12-26 · [FaceIt 专项](蓝图/Blender-FaceIt-迁移TODO.md) C03～C06（部分完成）

- 1.7 控制骨三模型共 234 根，前轮原版对照骨头、骨尾、Roll、静止旋转最大误差分别为 4.78e-7、4.92e-7、0、7.30e-7。编辑骨矩阵另有 1.56e-5 差异。可选 Child Of、Stretch 仅有基础运算，尚未完成运行时跟随。
- 三维主从目标支持非对称眼距、独立偏移、镜像与关键帧，拖动保留按下点。配置按工程及动作集保存，支持驱动开关、部件屏蔽、集合和自定义滑块。正向、双向滑块分别使用原版参考骨生成父骨、控制骨、文字骨。尚缺原版模板互操作、文字绘制、完整实窗操作验收。
- 本轮工作区 320 通过、71 忽略，16 项专项、GPU 回读及调试构建通过。四套控制轨道重开后字节不变。隔离自检仍有左右语义与姿态探针失败（15/17），原三份报告内容不变。

## 2026-12-25 · [FaceIt 专项](蓝图/Blender-FaceIt-迁移TODO.md) C01/C02 共享手柄与跨中点换向（部分完成）

- 组合模式保留 52 个 ARKit 方向通道，34 个驱动骨各绘制一份控件，中心按真实局部位移计算。三维跟踪开启时模板测试共 1542 条边，眼神目标只绘制一对。拖动时仅允许同骨同轴反向通道接管。尚缺文字、分组和实窗鼠标、高 DPI 验收。
- 工作区 315 通过、71 忽略，调试构建、三模型几何及 GPU 离屏回读通过。隔离副本 `--check` 左右骨架语义、姿态探针失败（15/17），未使用原工程数据。未修改身体求值与检查阈值。
- 本轮开始时三份报告已与上轮自检前 SHA256 一致，含权重报告 0d251539。备份与隔离自检输出分置 `workspace/tests/faceit-c02-wff146yz/` 和其 `isolated/artifacts/`，复核原报告未变化。

## 2026-12-25 · [FaceIt 专项](蓝图/Blender-FaceIt-迁移TODO.md) C01 多通道控制轴（部分完成）

- 组合预览按网格通道显示轻量轴，当前轴附完整线框。悬停、按下共用最近轴判定，同距优先当前轴。拖动复用透视修正。完整多线框、重叠轴切换、实窗鼠标与取消仍需验收。
- 工作区 313 通过、71 忽略。三模型拾取轴与线框端点一致，GPU 离屏验证 52 通道、切换及隐藏恢复。应用 `--check` 失败，包含对称性、下巴权重与姿态探针，未判定原因。自检改写三份报告，骨架和探针按运行前摘要恢复，权重报告与 Git 索引一致但未找到运行前 0d251539 开头的副本。后续自检须先单独备份报告并隔离输出。

## 2026-12-25 · 面部控制器视口交互与骨架/归零按钮接线（部分完成）

- 控制器视口交互（UI-06）：新增选中/悬停控制通道（`control_selected` / `control_hover`），`active_control_name` 优先选中通道并在无效时回退当前姿态标签，`effective_controls` 在未开启组合时按当前姿态构造快照，使中性或未叠组合时视口手柄仍可命中与拖动；手柄按原型着色：绿常态 / 蓝悬停 / 金选中活动轴。拖动记录 `control_drag: Option<(String, Option<Controls>)>`，Esc / 右键取消后恢复原快照（原为无组合则清空）；面板 `Gain/Axis/AutoClose` 与强度 ± 作用于选中通道或当前姿态。
- 已接真实后端的按钮：骨架 Tab「显示骨骼」切换 `show_face_bones`（仅显隐变形骨线框，不影响标注点）；表情 Tab「当前组合」行点击选中通道（`select_face_channel`），控制器 Tab「当前控制器」与面板轴跟随选中通道一致，「归零」复用 `reset_face_controls`（有可复位状态才启用）；`preview_channel_names` 改用 `ExpressionSet::channel_names()`。其余未迁移后端按钮保持禁用并带 tooltip。
- 开发预览：`face-preview-*-live` 改为先出骨架预览，落地后按 `preview_mesh_pending` 续烘表情网格；截图脚本增加 `-Arguments` 以用 `--input` 指定已有面部工程数据的模型。
- 验证：`cargo +1.100.0 check --workspace --locked --tests` 与调试构建通过；`cargo +1.100.0 test --workspace --locked` 312 通过、0 失败、71 忽略（新增 `active_control_tracks_selection_and_effective_controls`、`hiding_face_bones_drops_the_preview_wireframe_only`、`channel_names_put_neutral_first`）。实窗截图核对 `face-preview-{ctrl,expr,shape}-live` 面板数据与实时网格（控制器页显示 78 骨、动态滑块与中性提示）。`ai-index update` 解析 12 个文件；`check` 仍报既有 3 项断引用（`AGENTS.md`、`.ai/PROJECTS.md`、`projects/ui-design/faceit-ui.js`）。未做：实际鼠标逐项交互（拖动手柄 / Esc 取消 / 点击组合行 / 显示骨骼开关的实窗点击）、骨架结构分组与骨骼分类、控制器生成/更新、自定义控制器模板、形态键管理/人工修形、独立 GLB 导出、表情管理弹窗。

## 2026-12-25 · 面部预览抽屉与标注抽屉裁剪（部分完成）

- 按 `projects/ui-design/` FaceIt-UI 原型实现 UI-01/02：标注模式右侧 rail 为三枚图标（标注 Crosshair / 面部预览 Eye / 校正 SlidersHorizontal，26×28，自 152px 起算 84px），展开共用 300px 槽位；新增独立「面部预览」面板（标题 + 关闭、四等宽药丸 Tab：骨架 / 表情 / 控制器 / 形态键、固定 footer 恢复中性 / 保存），并新增 `src/app/annotations/face_panel.rs` 状态与 `src/ui/annotation_window/face_panel*.rs` 视图。未迁移后端的面板按钮全部 `disabled(true)` 并带 tooltip，不伪造 toast。
- 标注抽屉已裁剪：移除面部预览旧控件、骨架/表情时间轴，仅保留自动识别（重算骨架与权重、仅识别缺失、身体/面部/手指行）、指骨绑定检查（左/右真实 15/15）与自动绑定（主体/眼球/牙齿/舌头真实部件组）及底部取消 / 保存；旧共享轴条、时间轴与关键帧按钮留在 `face_preview.rs` 供形态键 Tab 使用。
- 真实数据接入：表情库按四套 `.face` 动作集（52/46/21/11）列出真实预设名，支持动作集/分类 chip、搜索框、选中预览、组合叠加（`Controls`）、倍率与自动闭嘴；控制器 Tab 用嵌入 `ControlRig` 读取 78 骨与动态滑块、眼神二维 pad、三维跟踪、目标位置/距离；形态键 Tab 使用 `shape_asset` 保存/读取网格、`set_face_shape_weight` 调整权重并复用播放/关键帧界面。`DragKind` 新增 `Shape` / `Slider(&'static str)` 并复用 `drag_face_axis`，不重复实现骨架/权重算法。
- 开发预览入口原先生成期调用 `open_annotations` 时被 `model_open_rx` 守卫挡回，改为在 `maybe_start_auto_detect`（模型加载且标注就绪后）统一展开；`tools/capture-face-check.ps1` 改为进程 DPI 感知并截完整主屏（避免虚拟化缩放只截到左上角）。已截图核对 1500×830 窗口下四个 Tab、折叠 rail（三图标）、标注抽屉与 footer 布局；`face-preview-rig-live` 成功生成骨架预览并启用形态键 Tab 按钮，`ctrl-live` 因该模型缺少有效头壳/面骨按预期显示后端错误提示（非 UI 回归）。
- 验证：`cargo +1.100.0 test --workspace --locked` 309 通过、0 失败、71 忽略（含新增 `face_panel` 2 项与 `annotation_window` 3 项，分别验证分类/分组与 rail 几何）；`cargo +1.100.0 check` 与 `--bin studio` 调试构建通过（仅既有未用代码警告）。未做：实际鼠标/键盘逐项交互验收（点击表情行、拖动轴条、搜索框输入、滚动、Esc 取消）、形态键组合的实时网格叠加验证、未迁移按钮对应的 UI-03+ 后端、时间轴/曲线编辑器。

## 2026-12-25 · FaceIt 面部控制器 UI 交互原型（按其当前界面重做，待确认）

- 上一版原型自造左侧对象树与顶栏，与 Studio 实际界面不符，已全部丢弃重写。重写严格对照用户提供的 1917×1023 标注模式截图与 `shell.rs` / `panels.rs` / `annotation_window.rs` / `inspector.rs` / `palette.rs`：36px 菜单栏（Model Bones Studio / File Edit View Rig Help）、32px 工具栏（模型 chip / 标注模式 / 固定视角 / 标准光照 / 分区 / pipeline 文本）、视口 + 280px 检查器（视角 → 模型操作 → 对象/骨骼/区域胶囊 Tab → 关节点候选 → 骨架 SHA 1.2 → 蒙皮 → 姿态）、26px 状态栏。
- 图标条位于视口右缘 152px、26×28，扩展为标注 / 面部预览（新增）/ 校正三枚；面部预览为 300px 同位置抽屉，四 Tab：骨架 / 表情 / 控制器 / 形态键；标注抽屉移出全部面部预览与形态键内容，仅留自动识别、指骨绑定检查、自动绑定、取消·保存。四套动作 52/46/21/11 真实预设名可搜索/分类/组合/镜像；控制器线框可拖动并与右侧面板联动，Esc 取消回快照；视口底部时间轴可展开/收起/播放/切曲线；8 个弹窗含任务进度自动推进。CSS 颜色与尺寸已语义化到 `palette.rs` token；仅原型页面外壳（proto-*、overview、pill）保留独立色值。
- 验证：`node --check` JS 与四页内联脚本通过，相对资源无缺失；无头 Chrome 截图核对 01 / 06 两页布局与当前界面一致。未修改任何 GPUI/Rust 源码，未运行 cargo。等待用户确认 7 项设计点（见总览页第 5 节）后再进入 GPUI 实现。

## 2026-12-25 · 三维眼神、ARKit 镜像及驱动倍率（部分完成）

- 组合面板支持当前控制量镜像、已保存轨道另存 `face-mirror-Arkit.json` 和按当前帧读取副本。倍率滑块 0～200%，关键帧缺省 1 倍，局部输入与倍率分别线性插值后执行驱动。
- 归一化三维目标、深度和切换强度进入关键帧及目标线框。复用 `track_y`，给定原版目标向量后五档双眼旋转通过 1e-5。三模型检查线框有限及存在，未验收原版目标父子空间、独立目标拖动或窗口交互。
- Rust 1.100.0 工作区检查、调试构建通过，306 通过、0 失败、71 默认忽略。含原版样本和三模型的专项 11 通过，1248 个驱动样本峰值 5.96e-8。RTX 3050 离屏检查双次镜像和五档跟踪归零恢复通过。任意倍率反解、顶点修形镜像仍待开发。

## 2026-12-25 · 双眼二维主控与表情时间轴（部分完成）

- 用户暂缓重定向及文件、实时动捕。继续面部绑定、表情制作、Control Rig、工程和导出。
- 二维主控与单眼偏移按轴求和后限幅，三维滑块修正局部 X/Y 映射。关闭跟踪的一组 Blender 机制骨 X/Z 实测与预期差约 2.98e-6。三维目标跟踪、完整约束链未验收。
- 组合预览支持已保存控制轨道按 30 fps 整数帧播放、暂停、定位及关键帧跳转、移动、复制。未验收窗口交互与曲线编辑。反解保留可表示的眼神权重，不还原原始主控和单眼的分配。
- 控制专项 8 通过，工作区 303 通过、0 失败、71 默认忽略，调试构建成功。

## 2026-12-25 · Control Rig 动态滑块（部分完成）

- 66 骨静态模板按原版顺序扩展为 78 骨。四组全范围滑块的父骨、控制骨和文字骨头部位置及层级通过未缩放模板对照。活动控件绘制父框和滑钮，文字曲线、所有控件同时显示、眼神机制和实际窗口交互待验。
- ARKit 四滑块支持 −1 到 1，独立预设仍为 0 到 1。控制专项 7 项通过，工作区 301 通过、0 失败、71 忽略，调试构建和 nren GPU 正负权重、归零回读通过。三模型检查覆盖 78 骨数量与活动轴有效性，未逐骨验证拟合精度。

## 2026-12-25 · 经典控制轨道与形态键网格（部分完成）

- 四套经典动作共 130 个预设条目。接入活动控制器线框、三维轴拖动、下颌和眼神二维面板、关键帧快照滑块。实际窗口交互、全部控制骨约束与动态滑块布局待验。
- 工程分开保存控制关键帧、每整数帧权重、标准范围反解副本和形态键 CSR 顶点位移。当前同步读写，单次最多 10000 帧。尚缺任意曲线、非默认倍率反解、独立人工修形编辑和新版 Rigify 动作。
- 工作区 300 通过、0 失败、71 忽略，调试构建成功。临时工程重开、隔离和损坏保护通过。三份模型快照的可用表情集 CSR 往返相等，舌部仅 nren。GPU 组合与退出专项通过，尚未验证落盘后从窗口重载的实际渲染。

## 2026-12-25 · Control Rig 1.7 驱动与组合预览（部分完成）

Rust 读取通用 66 骨层级、静止矩阵和限位，按 52 个表情的共享轴、眼神局部旋转、倍率和自动闭嘴计算组合网格。四个动态滑块借用参考骨限位。网格预览可按 10% 调整、保留组合及清空，组合时隐藏单项骨架。工作区 295 通过、0 失败、70 忽略，调试构建通过。随后增加的公式专项连同两项单测共 3 项通过，原版生成表达式在 1248 个受控输入下峰值 5.96e-8。独立 nren GPU 回读叠加微笑、稳定帧、恢复中性及退出通过。尚未人工验收 GPUI；公式对照不含真实控件贴合、眼球机制骨求值、形态键限幅或双向烘焙。组合仅预览，未持久化。保持全量迁移优先，jawOpen 外观问题留待集中验收。

## 2026-12-25 · Studio 真实网格表情预览（部分完成）

标注抽屉在骨架预览后提供“计算权重并预览网格”。Rust 从工作点和已加载几何调用 `ClassicBinding::fit`、`bake_parts` 与 `MorphRuntime::build`，临时合并头壳、已指定牙舌和明确左右眼球的顶点区间。渲染器单独绑定预览数据，颜色和拾取通道同步使用，快速换模刷新部件定位。切换姿态只传权重，返回骨架时释放网格预览。未接入正式保存、导出和新表情法线重算。

调试程序构建成功，默认测试 293 通过、70 忽略、0 失败。三模型网格组装、连续局部动作与根骨专项共 9 项通过。真实 nren 模型在 RTX 3050 Laptop 以 1024×1024 离屏回读，消除骨段叠加后 jawOpen 改变 391847 像素，归零及退出分别与对应基线逐字节一致。未手工操作 GPUI 窗口。真实 nren 睫毛图元起点 59836 存在眼睑权重未覆盖，保留严格拒绝逻辑，本次预览排除睫毛及未分侧眼球。明确左右眼球尚缺独立实测。原有下唇、舌头、矩阵精度问题未关闭。

## 2026-12-25 · Studio 面部骨架和 ARKit 姿态预览（部分完成）

标注抽屉可从 74 个面部工作点与已加载部件生成只读预览。后台复用经典骨架和动作求值，缓存中性和 52 个 ARKit 姿态，支持前后循环、恢复中性和隐藏。发布前检查模型路径、定位数据实例、待保存部件和面部工作点。面部改点或部件变更后清除预览，身体点编辑保留预览。预览不保存草稿、不改网格或原始 GLB。

调试程序构建成功。工作区默认测试 293 通过、0 失败、68 忽略，另显式运行 `studio_preview_poses` 和 `snapshot_lip_migration` 均通过。两个 role 各 87 根变形骨，nren 90 根，各 53 个姿态。核对了动作顺序、下唇草稿、张嘴运动、异常输入、缓存切换与叠加实例。未实窗验收，未覆盖网格轨迹及原有精度超差，未切换正式绑定。索引更新后仍有两处仓库级路径问题。

## 2026-12-25 · 局部约束与跟踪轴复验（部分完成）

`constraint_axes.rs` 分离父变换的位置乘法、阻尼跟踪和拉伸。局部约束复用四阶逆，按骨在单帧内缓存。试用按 Y 轴缩放修正拉伸标定后 nren 舌头最近邻差异由 193 增至 373，恢复原拉伸处理后回到 193，轨迹峰值 0.004608916。拉伸标定与上游继承缩放仍需隔离核对。

按 nren、role-1_export、role-1 顺序，权重超差顶点 1790、142、246，峰值 0.15204896、4.88675e-5、0.00107755。两个 role 的峰值较前一轮略升。53 帧头壳轨迹峰值 0.005515145、7.652367e-7、7.458225e-6。三模型根骨初值及十轮平滑零差异，1566 帧局部动作通过。应用后静止矩阵峰值 3.683567e-5、2.0340085e-5、2.8455257e-4，动态矩阵与原始自动权重仍超差。Studio 编译通过，核心库 200 通过、28 忽略，隔离专项 11 通过、15 失败。正式流程未切换。

## 2026-12-25 · 父空间骨段与自动权重复用（部分完成）

`parent_segment` 按 Blender `armature_finalize_restpose` 使用存储的父骨尾端、四阶逆的线性部分，分别转换首尾点。静止骨架与中性骨长共用该函数。头壳与舌头共用 `selection_heat::auto_weights`，沿用原有 `heat_rows`、`source` 和 `solve_signed`。八点嘴型 `solve` 与缓存未改。合并前后三模型权重峰值、超差数及 53 帧头壳峰值一致。

nren 原始热扩散超差点 7678 → 1808，最终权重超差点 2848 → 1790，下唇 1909 峰值仍为 0.15204916。舌头自主源点偏差 5.43484e-7，命中差异 340 → 193，轨迹 0.005633723 → 0.004608916（tongueOut，1078）。头壳峰值按 nren、role-1_export、role-1 顺序为 0.005515146、7.759186e-7、7.411044e-6。三模型根骨十轮零差异，1566 帧局部动作通过。逐骨权重、应用后静止和动态矩阵仍超差。Studio 检查通过，核心库 198 通过、28 忽略。未切换正式流程。

## 2026-12-25 · 静止修改器与舌头源点隔离复验（部分完成）

Blender 5.2.3 的构建配置固定 Eigen commit `8a1083e9bf41b91fdea6546681f806154efdc25a`。新增 `face/armature_inverse.rs`，按该版本 Eigen `InverseSize4.h` 的 2×2 分块顺序计算单精度 4×4 静止矩阵逆，并接入 `PoseGraph::classic_bind_modifier`。用 Blender 参考静止骨架核对 `DEF-tongue`、`DEF-tongue.001`、`DEF-tongue.002`，三个通道矩阵逐项峰值均为 0。核心库现为 198 通过、0 失败、28 默认忽略，Studio `cargo check --locked` 通过，仅有既有未使用代码警告。

新增 `selection_transfer::evaluate_source` 和 `tongue_source_hits`。原始局部坐标转换、参考骨架源点和最近邻结果与 Blender 一致，参考源点峰值为 0 且命中差异为 0。使用 Rust 自主骨架时源点峰值 `9.88684e-7`，但 340 个最近邻结果不同，说明舌头 `0.005633723` 轨迹误差主要来自自主骨段求值导致的重合点选择差异，尚未修复。头壳 nren 下唇顶点 1909 的自主权重峰值仍为 `0.15204916`，role 两模型分别为 `4.64776e-5` 和 `0.00107761`。原始热扩散、根骨十轮平滑、连续局部动作的既有结果保持不变，正式流程仍未切换。


## 2026-12-25 · Smart Bind 根骨分阶段复验（取代下方同日初测）

Blender 5.2.3 LTS / FaceIt 2.3.62 实测收缩、扩张只作用于活动的标注凸包，头壳保留连通区。经典路径以双精度判断支撑面，按参考机 Blender 大网格八分区建边顺序累计。三模型 DEF-face 初值与 10 轮平滑逐点差异均为 0。仅覆盖样本的最终选区与根骨平滑，尚未验证所有拓扑的最近面判断。核心库 196 通过，24 默认忽略。

| 模型 | 自主头壳轨迹峰值 | 权重峰值 | 权重超差顶点 |
|---|---:|---:|---:|
| nren-12_preview | 0.0055150357 | 0.15204919 | 2848 |
| role-1_export | 8.082614e-7 | 4.7020653e-5 | 161 |
| role-1 | 7.409208e-6 | 0.0010775761 | 323 |

两个 role 模型 53 帧批量轨迹通过，均无舌头。三模型逐骨权重峰值均在下唇，未过 1e-5。nren 的舌头峰值仍为 0.005633723。继续核对下唇原始热扩散与重合点转移。未切换正式流程。

## 2026-12-25 · 经典多图元烘焙与眼部绑定（部分完成）

`ClassicBinding::bake_parts` 共享一次姿态求值，支持单头壳、独立眼球、睫毛与牙舌，保留图元内顶点顺序。睫毛从全局平滑前的头壳转移，仅留 16 根眼睑骨。修正等大连通区域的保留规则，三模型峰值未变。核心库 195 项通过、23 项默认忽略，Studio 编译通过。

三模型各 53 帧，自主权重下图元标识、形名顺序、顶点数量及牙齿轨迹通过。头壳轨迹峰值依次为 nren-12_preview 0.009186677（jawOpen，3821）、role-1_export 0.0033927078（mouthClose，7564）、role-1 0.0016950658（jawOpen，7626）。nren 舌头 tongueOut 顶点 1141 偏差 0.005633723。三模型 `classic_head_weights` 和 `classic_batch_tracks` 均未通过 1e-5 门槛。睫毛仅测眼睑三角形，双眼仅测 nren 支点构造的刚性三角形。真实眼部网格、持久化与正式预览待验收，未切换八点嘴型。

隔离诊断（快照几何，未使用热扩散和修改器）：role-1_export 顶点 7564 在凸包内，选择处理后根骨初值 1，10 轮后 0.768983，全局平滑后 0.765791，原版最终 0.679071。role-1 顶点 6219 最终 0.450796 对 0.508704，nren 顶点 3821 最终 0.613082 对 0.524266。需采集原版凸包、选择和逐步平滑结果才能判定首个分歧。

## 2026-12-25 · 经典头壳 Smart Bind 与自主修改器（部分完成）

`ClassicBinding::fit` 组装应用后骨架、变形骨表及中性修改器，提供头壳、口腔、独立眼球接口。头壳首次使用自主权重与原版逐顶点对照。按 nren-12_preview、role-1_export、role-1 排列，峰值 0.152049、0.086688、0.058045，分别有 4334、1023、1544 个顶点未达 1e-5。此前 159 帧头壳顶点通过仅针对参考权重。三模型牙齿权重误差 0，轨迹峰值 9.831e-7。nren 舌头非重合顶点权重峰值 5.246e-6，重合点 0.937073，tongueOut 轨迹峰值 0.005634，缩放还原未解决。独立眼球仅验证接口与缺骨处理。核心 191 通过、22 忽略，另跑三模型调色板通过，Studio 编译通过。未接入正式流程。

## 2026-12-25 · 经典 FaceitRig 应用中性姿态（部分完成）

`ClassicConstraints::fit_applied` 按端点与姿态扭转角还原编辑骨，按父骨尾重建层级并重算眼睑跟随。局部复制位置返回姿态空间后混合，蒙皮矩阵乘积用双精度。三模型顺序为 nren-12_preview、role-1_export、role-1。使用参考权重及经典动作、Rust 自主骨架的头壳 159 帧顶点峰值分别为 4.3481e-6、7.4066e-7、1.1120e-6。只在测试中替换中性端点时，重建静止矩阵峰值 ≤ 6.64e-6。

自主应用后静止矩阵（含父空间）峰值 3.7671e-5、3.6687e-5、2.8438e-4，动态矩阵峰值 1.1635e-4、2.0272e-4、1.4349e-3。三组均未达到 1e-5，role-1 动态峰值从 1.2836e-3 上升。继续追踪短唇骨中性端点和拉伸长度。核心 190 通过、20 忽略，Studio 编译通过。未接入正式流程，完整头部绑定待验。

## 2026-12-25 · 经典 FaceitRig 中性约束标定（部分完成）

`ClassicConstraints::fit` 从 Studio 快照原始 72 点、部件与固定模板生成应用前约束图。`assets/faceit/classic_constraints.json` 从 FaceIt 2.3.62 经典模板提取，保存目标关系、顺序、骨头或骨尾选择、影响量和两个默认驱动属性，不含角色矩阵及拉伸长度。开发专项使用，分发条件待核查。按依赖顺序标定中性目标距离，三模型 257 + 249 + 249 条约束逐项对照通过，距离峰值 5.364418e-7，应用中性姿态后骨段峰值 9.927182e-7。nren 舌头最终权重峰值 7.4505806e-7，轨迹 1.433322e-6。三份牙齿、参考绑定头壳 159 帧及模板矩阵回归通过。核心 188 通过、19 忽略，Studio 编译通过。

口腔专项的摆骨输入不再读取 placement-v2，仍用原版修改器矩阵和应用姿态后的动态骨架。真实动态矩阵上次超差，本次未重测。未切换正式流程。

## 2026-12-25 · 经典 FaceitRig 应用前静止矩阵（部分完成）

`place_classic_rest` 用现有模板 matrix_local 恢复滚转角，保留缩放前方向，按余因子逆缩放并处理父空间近负 Y 骨轴。三份隔离样本共 577 根骨，应用前静止矩阵峰值 8.404255e-6，父空间矩阵峰值 9.000301e-6，中性姿态后端点距离峰值 9.703219e-7，均低于 1e-5。口腔专项改用自主应用前矩阵，nren 最终舌权重峰值由 7.4505806e-7 增至 2.682209e-6，53 帧轨迹峰值 1.433322e-6，转移前仍有 4 点超差。三份牙齿权重零差，参考绑定头壳 159 帧回归通过。核心 187 通过、19 忽略，Studio 编译检查通过。

约束栈、驱动属性、绑定修改器矩阵、应用后的动态求值骨架仍来自采集。真实动态矩阵上次检查超差，本次未重测。未切换正式生成或预览。

## 2026-12-24 · 经典 FaceitRig 编辑态与应用中性姿态（部分完成）

`place_classic_edit` 使用已确认的非对称 72 点、眼球支点与指定口腔图元，在经典模板局部空间摆骨，再应用尺寸缩放。三份隔离样本仍使用原有点号输入，编辑态 199 + 189 + 189 根骨头尾最大距离 9.536761e-7。`classic_bind_segments` 在父空间计算骨长，复用 PoseGraph 应用中性姿态，577 根绑定骨段的最大距离 9.537907e-7。COPY_TRANSFORMS 引入极分解和双精度四元数转矩阵，保留轴间拉伸。

口腔专项已移除最终骨段文件输入，nren 最终舌权重峰值 7.4505806e-7、53 帧轨迹峰值 1.433322e-6。转移前仍有 4 点超差。三份牙齿与参考权重头壳 159 帧通过，头壳峰值 7.2872967e-6。经典模板矩阵通过。三个实际拟合骨架的表情矩阵专项仍失败，峰值依次为 9.280443e-5、1.3923645e-4、3.4862757e-4。核心 186 通过、18 忽略，Studio 编译检查通过。

应用中性姿态仍使用采集的应用前静止矩阵、父空间、约束与驱动输入，转移仍使用采集的修改器矩阵。未接入正式生成和预览。以下牙舌数据为改用 Rust 骨段前的阶段记录。

## 2026-12-24 · 经典 FaceIt 牙舌权重和独立图元烘焙（部分完成）

`oral_bake.rs` 复用 MouthPart 和全调色板，三份 Blender 拟合骨架按原版 ARKit 53 帧分别核对。上下牙各绑定一根骨，六个图元权重误差为零，上牙顶点不动，下牙顶点距离峰值 5.331722e-7。仅 nren-12_preview 有舌头样本。修正 Copy Transforms 小角度插值后，原版权重下舌头顶点误差从 1.8858573e-5 降到 1.4775649e-6。三份头壳烘焙仍通过。以下一节模型顺序，约束后矩阵峰值更新为 9.286404e-5、1.3840199e-4、3.4865737e-4，仍未通过 1e-5。

Rust 三骨舌头在 nren-12_preview 隔离样本通过最终权重和 53 帧轨迹专项。原先按静止位置取首项时重合点权重峰值 0.52227825，轨迹峰值 0.0053098896。现用百倍绑定空间、逐面单精度带符号系数、正面射线遮挡、两轮选中组扩张、一轮全局平滑、线性骨架修改器及求值网格 BVH 最近邻转移。普通点和重合点最终权重峰值分别为 6.2584877e-7 和 7.1525574e-7，轨迹峰值 1.4775649e-6。单独以原版求值坐标与转移前权重核对 1186 行，峰值 2.22e-16。

边界仍在。舌头自动权重及转移前各有 4 点超过 1e-5，峰值分别为 1.8596649e-5 和 1.1086464e-5。实际骨段、转移时对象和骨骼通道矩阵来自 Blender 夹具，Rust 计算权重、修改器顶点和查询位置。两份 role 只覆盖牙齿。三模型牙齿和使用参考绑定的头壳 159 帧回归通过。真实骨架矩阵仍待对齐，正式生成和预览未切换。核心 184 通过、17 忽略，Studio 编译检查通过。

## 2026-12-24 · 经典 ARKit 局部动作与头壳烘焙（部分完成）

`classic_action.rs` 从原版 `.face` 构造静止与 52 个表情峰值的局部控制矩阵，含锁嘴、左右眨眼及上睑复制位置补偿。`constraint_bake.rs` 将 `PoseGraph` 的完整变形骨矩阵按绑定骨名传给 `PoseTable` 与 `bake_with_palette`。三份隔离样本均使用 Blender 拟合骨架、约束参数和绑定权重，旧标注点序，关闭眼部自动缩放。实测局部位置键除程序化上睑外与未缩放预设一致，尚未覆盖 AUTO/GLOBAL 的一般行为。未切换正式生成和预览。

| 样本 | 局部矩阵峰值 | 约束后矩阵峰值（超差骨数） | 烘焙顶点距离峰值（模型单位） |
|---|---:|---:|---:|
| nren-12_preview | 5.894108e-7 | 1.2034178e-4（20） | 6.5943855e-6 |
| role-1_export | 9.657742e-8 | 1.3875961e-4（33） | 7.9302333e-7 |
| role-1 | 1.1920929e-7 | 3.4864247e-4（38） | 1.067527e-6 |

采集局部矩阵和 Rust 读取动作两组烘焙均通过，每组对照 3,529,588 个顶点帧。独立约束矩阵检查仍失败，阈值保持 1e-5。旋转与缩放保持骨头位置后，role-1 的最大误差从 5.6022406e-4 降至 3.4864247e-4。jawLeft 左下唇短骨两端相对偏差除以静止长度为 3.48643e-4。用 Blender 端点单独验证 9,381 组目标在骨头的拉伸 Y 轴，偏差不超过 6.96e-7。继续定位上游位置与横向尺度偏差。模板四帧通过，核心 180 通过、15 忽略，Studio 编译检查通过。独立摆骨、权重、多对象烘焙和正式验收仍待完成。

## 2026-12-24 · 经典 FaceitRig 模板求值工程检查

`face/constraint_pose.rs` 已实现完整继承下的父子矩阵、依赖排序、顺序约束、SUM 属性驱动和蒙皮矩阵输出。`tools/faceit_constraint_probe.py -- <FaceIt> --expanded --full` 在独立后台采集静止模板与 4 组人工姿态。`workspace/tests/faceit-p0/copy-1e3173cbdb925d8b.json` 记录 199 骨、257 条未静音约束（另 1 条静音）、10 条驱动曲线对应的 5 个不同属性路径。Rust 仅输入静止结构、局部 basis 和属性，逐元素核对 796 个姿态矩阵，最大绝对误差 5.5022538e-6，工程阈值 1e-5。已修正眼睑 LOCAL_WITH_PARENT 的矩阵乘序。专项 3 通过，核心 179 通过、14 忽略，Studio 编译检查通过。索引检查仍有三项旧错误。

限经典模板实际使用的参数组合，未验证拟合模型、剪切与反向退化、弯曲骨分段、独立控制器和新版 Rigify。尚未接入正式生成、烘焙或预览，不计 P7 验收。

## 2026-12-24 · 标注模式部件复用与原版多对象采集

`src/app/parts.rs` 已支持部件指定与保存。`src/cli.rs` 的摆骨定位器下沉到 `loader/mouth.rs`，共用解析后的眼球中心、上下牙及舌头图元，`loader/jaw_frames.rs` 隔离采集与 `tools/faceit_reference.py --snapshot-parts` 读取同一来源。原始头壳参考保留。`samples-t2y0zxiq` 三份新 `.parts.classic.npz` 各 53 帧。`nren-12_preview` 有双眼中心、上下牙和舌头，原版生成 199 骨。两份 role 独立测试目录只有上下牙，眼部用标注虹膜输入，原版生成 189 骨，未验证正式工程的手动绑定。三份 jawOpen 均为上牙静止、下牙移动，nren 舌头有运动。尚未验证 Rust 等效求值和眼球网格运动。42 项输入摘要一致，专项通过，核心 177 通过、13 忽略，Studio 编译检查通过。

## 2026-12-24 · FaceIt 全量移植开发基准与 Rust 输入层

本轮固定本机汉化 FaceIt 2.3.62、Blender 5.2.3 LTS（e13b728c6880）、Rigify 0.6.10、Python 3.13.13、NumPy 2.3.4。后两项仅用于开发采集。未切换 Studio 求值流程。以下文件在本机 `workspace/tests/faceit-p0/`，采集脚本在视口项目 `tools/`。

- `faceit_inventory.py` 两次取得相同的 `versions-fb44e1e33a4ae1c4.json`。FaceIt 139 文件 SHA-256 汇总 `520ba664263cbafed602db1655a4417e7234df14f64d91a2ec70b9944f32f035`，Rigify 88 文件 `34ffcd8ede42a5c4ca7502c070b34f8eb8c7b78fb2d35703af12dcffa760ac23`，Studio 9 项参考资源 `82bb68c7ebdf1d7d840e1733869c0fe866d893aa76442a0d6b58936241f02f54`。清单含 4 个 blend、8 个动作和 4 个重定向预设。插件声明 GPL-3.0-or-later，单独模板与预设分发仍待核查，未新增产品内置资源。
- `matrix-891cb7b9d6063fc3.json` 记录 F01～F12 候选证据。后台注册 175 个操作、33 个面板、3 个菜单、16 个属性组、12 个列表和 1 个偏好类。模板有 199 根 FaceitRig 骨和 66 根控制器骨，合计 306 条约束、10 条驱动。注册表未覆盖全部交互条件、快捷键和动态生成结果，不能据此计算完成率。
- `faceit_samples.py` 建立 `samples-t2y0zxiq`，42 个输入文件与开发工程摘要一致。`loader/jaw_frames.rs` 隔离测试提取头壳，`faceit_reference.py` 按未转换 v1 点序执行经典摆骨、Smart Bind 和 ARKit 导入，关闭眼部自动缩放。三份 `.classic.npz` 各含 53 帧、控制骨基础矩阵、变形矩阵、权重和顶点，jawOpen 都在 180 帧。`role-1_export`、`role-1`、`nren-12_preview` 焊接后顶点数分别为 25286、25286、16024，顶点度分布摘要前缀分别为 `a213f33f4500`、`f0f8fb60f2ad`、`9ed91e8e0c67`。同源两个 role 的拓扑不同。原版删去未分组的牙舌骨并跳过舌部曲线，仅支持外部皮肤基准。没有读取或合并 Release 工作目录。
- `face/landmark_layout.rs` 复用原有 `rig_fit::FaceItAssets`，从模板坐标建立 41 点到 72 点索引和左右镜像，验证全部点、偏移中线与无效输入。`face/expression_file.rs` 按文件顺序建立十帧间隔表情时间表，8 份预设读写验证通过，保留重复 mouth_lock 键。尚未接入控制骨动画求值。`pose_bake` 的导出矩阵与 `jaw_native` 的跟随分解只作已有实现记录，不能作为约束等效证据。

- `face/landmark_migration.rs` 的 `Source::preview_lip_migration` 仅借用旧输入，旧 73/72 对应新 7/8，旧 8/7 对应新 12/13。保留原始记录及旧 12/13，拒绝重复转换。三个快照的 72 个输出位置和输入摘要均已核验。未发布到工程，尚未验证完整原版输入及几何效果。6 个专项测试通过，`model-core --lib` 176 通过、0 失败、12 忽略。索引更新完成，检查仍有历史两条路径错误与 `contact_guard` 过期条目。

## 2026-12-24 · 标注保存到 Rust 嘴型刷新

保存面部点或 72/73 下唇侧点后，`regen::save_and_rebuild` 已直接调用 `jaw_package::Source::generate`，按当前 GLB 和三项标注生成 `morphs/jaw-native.json`，校验期间输入未变化后原子发布。普通面部改动继续重建 52 个形态键，单改侧点保留已有形态键。`StudioSculpt::install_jaw` 和 `sync_sculpt` 立即替换内存预览，形态名不变时也刷新共享支点。临时工程双模型连续测试通过，注入重载失败可回滚，未使用 Blender/Python。原版 FaceIt 生成工具保留为历史 CLI 路径。

## 2026-12-24 · Studio 双来源预览与独立包

role-1_export、nren-12_preview 已安装按正式签名匹配的 Rust 候选，默认仍为原版。独立工程可将带标注摘要的 `jaw_bind --native` 输出放在 `morphs/jaw-native.json`，有效时优先读取，无需原版预览。双模型四档及原版共 150 帧，独立模式另 30 帧与原生切换模式一致。140% 外观仍有差异，GUI 点击、首次导入自动生成及控制骨等效未验收。nren 全身检查两模式均失败。

## 2026-12-24 · Rust 独立张嘴候选

`jaw_bind --native` 由 GLB、标注、模板骨架与姿态表直接生成完整稀疏蒙皮、九支点、四档各三姿态及八点校正。无需运行 Blender 或 Python。采用模板变形骨跟随和残差近似，未等效实现控制骨约束。双模型选中 9 号，140% 档口周平均误差为嘴宽的 3.37% 和 2.22%。输出为独立候选 JSON，未接入 Studio 默认重建，未通过 GPU 外观验收。

## 2026-12-24 · Rust 唇部局部位移场试验

新增 `face::lip_field::weighted_delta`，将参考唇骨的静止/张嘴矩阵差与顶点组权重折叠为纯 Rust 局部位移场，并加入 2 个单元测试。真实资产试验表明，直接把该参考场叠加到当前 SHA 下颌结果会使误差上升：role-1 全模型均值由 `0.00101990` 变为 `0.00109169`，nren 由 `0.00875271` 变为 `0.01129603`，因此没有接入正式求值链。当前结论是参考唇骨矩阵还需要完成坐标空间、绑定矩阵和与 SHA 下颌结果的分解后才能使用。正式预览包、GLB 和权重未改动。

## 2026-12-24 · Rust 独立下颌姿态入口

`rig::pose::state` 新增 `jaw_pose`，把已求得的弧度和髁突平移转换为当前 SHA 骨架的 `PoseState`，后续直接复用 `compute_joint_matrices` 与 `cpu_skin`。已进一步新增 `skin_jaw` 和 `jaw_translation_at_head`，直接把姿态、当前 SHA 骨头位置、关节矩阵和稀疏权重串到 CPU 顶点输出。真实头壳资产级对照已跑通。零平移基线 role-1_export 平均误差 0.00217、P95 0.02306，nren-12_preview 平均误差 0.01298、P95 0.06078。将 FaceIt delta 作用到当前 SHA jaw head 后补偿，误差降为 role-1_export 平均 0.00102、P95 0.00752，nren-12_preview 平均 0.00875、P95 0.04999。直接复制 FaceIt 参考矩阵平移会混合参考空间，已排除。口周分区统计显示剩余误差集中在嘴部。role-1_export 口周平均 0.00788、P95 0.02507，nren-12_preview 口周平均 0.02233、P95 0.06882。尚未宣称 FaceIt 约束已完全等效，下一步优先接入下唇和嘴角控制骨，再处理 nren 的口周权重。

## 2026-12-24 · Rust 姿态表下颌角接口

`face::pose_bake::PoseTable` 新增 `expression` 和 `jaw_open_angle`，统一从 `jawOpen` 的 `DEF-jaw.rot3` 读取弧度并校验有限值。校准层仍独立负责支点和幅度，实际控制骨约束与蒙皮采样继续分层验证。

## 2026-12-24 · Rust 下颌校准与下唇匹配

开发重建通过 `jaw_calibrate` 调用 `jaw_calibration`。双模型耳前九支点坐标与原版一致，给定原版候选位移均选 9 号。role-1_export 四档三段的幅度反求、下唇五控制器增益与等开口迭代已由 Rust 执行，Blender 回采角度和位移与原版一致。`jaw_transform` 仅验证了刚体近似。控制骨插值、约束、实际皮肤采样仍由 Blender 执行，Python 仍负责口裂测量和封包。同头壳同支点参考下 GPU 15 帧逐像素一致。从 GLB 全新重建时头壳坐标与恢复版存在微差，12 帧未达到逐像素一致。正式权重、已部署包和牙舌功能未切换。

## 2026-12-24 · Rust 外部张嘴移植首轮

`model-core` 的 `jaw_heat::bind` 支持从拟合骨架、焊接网格、72 点生成完整稀疏热扩散权重。`jaw_bind` 双模型独立求权重，保留深度过滤时 nren 口周外误差仍高，未切换正式权重。`lip_eight::Correction` 已接入本机重建脚本的八点计算，role-1_export 同基底 12 姿态逐顶点对齐，15 帧 GPU 与恢复包一致。支点、动作与下唇协同仍依赖 Blender，八点包装与验收仍依赖本机脚本。未更换已部署包。

## 2026-12-24 · 牙舌联动与舌头自运动（未验收）

范围为用户确认的「联动 + 舌头自运动（完整）」。代码骨架已落地并编译通过：口腔部件几何提取（`loader/mouth.rs`）、`--export-mouth-parts` 导出、口腔刚体跟随段与多区间 CSR 写入（`face/jaw_preview.rs`）、幅度档 factors（`face/jaw_range.rs`）、运行时接线（`backend/sculpt.rs`）。尚未把口腔数据放到已部署目录，运行时未验证牙舌位移，参考侧补齐牙舌与 11 个舌表情未开工，形态键槽位仍为 64（未扩容）。role-1 第 9 号支点参考对不上导致其口腔数据暂缺；nren 数据可用。已冻结的 role-1 外部皮肤预览与其签名链文件未改动。详见 [蓝图：牙舌联动与舌头自运动方案](蓝图/牙舌联动与舌头自运动方案.md)。

## 2026-12-24 · 八点动态约束多模型开发预览

本机 Studio 开发工作目录按工程索引读取模型，生成时导出当前头壳、投影缺失的下唇侧点并保留人工点，调用本地 Blender、FaceIt 和 Python 求值。运行包位于 `workspace/tests/jaw-preview`。面部特写显示加载状态。依赖本机工具和完整头面标注，未完成独立 Rust 移植。`role-1_export` 当前包 `a4d5fa5015091c01`，`role-1` 为 `a55c9be84ae7e58f`，`nren-12_preview` 为 `1aa1bb67f8de366e`。三模型下颌控制器各 15 帧与各自滑杆回读一致。仅验收外部皮肤，未验收混合表情和牙舌。原冻结包仍作对照。

## 2026-12-23 · role-1 八点动态约束定稿

已将八点约束包签名 `4ef0c7ee81237c24` 设为 `workspace/tests/jaw-preview` 的 role-1 默认预览，偏好为 9:140。上一版签名 `90a1844258b555d3` 已备份。默认、控制器和显式 140% 路径回读逐像素通过，四档各三段重新生成成功。实现与参数记录在 `规范/八点动态嘴型约束定稿-V1.0.md`。仅冻结 role-1 外部皮肤预览，其他模型与混合表情仍未验证。

## 2026-12-23 · role-1 八点动态约束对照

八点修正只在隔离副本。140% 满幅嘴角水平跨度由静止嘴宽的 96.58% 降至 71.88%，中央口裂 54.19%→54.20%，嘴角边长 P95 2.43→2.20。默认仍为 90a1844258b555d3。未验证其他模型、厚度及自交。

## 2026-12-23 · role-1 张嘴外部皮肤预览定稿

已安装 role-1_export 预览 90a1844258b555d3，9 号支点，默认 140%，四档采用两侧协同 46/100/10 + 0/70/25。正式预览回读副本 15 帧与定稿一致。仅该角色的预烘焙预览，原始 GLB、绑定、导出与其他角色不变。侧点单独变化不自动重烘焙。仍有中段嘴角拉伸，未做桌面拖动或混合表情验收。

## 2026-12-23 · P1 五点外缘筛选（role-1 隔离试验）

28 组 FaceIt 动作组合以五点位置筛选。140% 满幅相对原手工侧点协同，两侧协同内缘弧深 9.80%→10.26%，两侧点相对椭圆高度残差 3.79%→3.61%，相对静止的深度差变化 1.14%→1.25%。中段嘴角 P95 略增。仅作候选，未改正式视口或权重，未做跨模型与六表情复测。

## 2026-12-23 · P1 下唇侧点自适应过渡（隔离验证）

已修复 `projects/studio/tools/faceit_reference.py` 中断编辑遗留的单一 `half` 引用，循环现在按 72/73 号手工侧点为每个顶点读取左右半宽。以 `workspace/tests/jaw-ui/direct/lip-manual-rvtelwgp` 为隔离基准运行 FaceIt 2.3.62、Blender 5.2.3 后，读取到左右半宽 `0.28738577 / 0.27481511`，自动支点仍为 9，338 个顶点进入左右过渡。三段等开口匹配的下颌角为 `4.749° / 9.245° / 13.452°`，唇部协同未改变 `DEF-jaw`。本方案仍只存在隔离试验输出，未接入正式权重、默认视口或导出流程。FaceIt 对缺少牙齿和舌头顶点组的警告属于本次外部皮肤专测范围内的预期提示。

## 2026-12-23 · P1 下唇侧点编辑

视口与标注截图接入 72+2，双模型候选按签名部署。两个模型 74 点 GPU 截图、独立保存回读及 8 项张嘴回归通过。尚未实测桌面鼠标操作。扩展点不参与绑定与形变。

## 2026-12-23 · P1 可选下唇侧点

仅在隔离目录生成未确认的 72/73 号贴图候选。相同自然三次样条下 role-1 与 nren 的轮廓估计误差均下降，但 nren 五点折线更贴合。未改变 FaceIt 标注契约、蒙皮或视口，未验证新增点驱动效果。

## 2026-12-23 · P1 下唇等开口 GPU 对照

140% 档双模型三阶段匹配，三方案各三视角五输入，共 90 帧。role-1 下唇内缘加深、相对后缩减小，32% 过渡只小幅改善中央轮廓。nren 仍有明显后缩及尖形外缘。新增唇厚代理显示两模型的唇部协同都会改变投影厚度，当前测量还不是语义唇红边界，不能据此宣称唇厚保持。兼容性探针覆盖 mouthPucker、mouthShrugLower、mouthLowerDownLeft/Right、mouthSmileLeft/Right。32% 权重带只改变 DEF-lip.B.L/R，未改变 DEF-jaw 矩阵，最大位移幅度差 role-1 约 0.00005、nren 约 0.00016 个 Blender 单位。唇红外缘语义边界仍未可靠提取，投影唇厚代理不作为验收指标。仅隔离包，未部署、未冻结。

## 2026-12-23 · P1 下唇权重过渡（仅隔离对照）

FaceIt 下唇内缘中段主要由 DEF-lip.B.L/R 共同驱动。固定 C 方案矩阵和两骨总权重，role-1 的 32% 半宽试验在 140% 档将半程抬升从 42.26% 降到 36.76%，弧深基本保留，nren 变化较小。尚未接入视口或修改正式权重，未验证其他表情。

## 2026-12-23 · P1 下唇中央与两侧分组（隔离对照）

固定 9 号，双模型四档各 38 组。role-1 的 45/90/30 相比 45/45/45 在近等开口下加深弧度且减轻嘴角拉伸，但曲线中央形状变化很小。nren 仍后缩。保留原视口与正式数据，待检查下唇两侧过渡与厚度。

## 2026-12-23 · P1 下唇内缘弧度（隔离对照）

两模型四档各 20 组，固定 9 号和每档 DEF-jaw。role-1 聚唇动作只取下唇和嘴角通道可加深下唇弧度，双侧下拉单独使用略变平。近等开口下中央仍偏尖，nren 改善有限，尚未写入应用。内缘测量仅覆盖中央区段，外缘未精确提取。

## 2026-12-23 · P1 最大张口四档面板（待桌面交互验收）

两模型自动 9 号可选 100/120/140/160%，默认 100%。按模型与快照签名保存，缺少扩展包时保留原预览。8 项专项通过，隔离工程 120 张 GPU 图与对应参考逐像素一致。未更改正式形态或导出。

## 2026-12-23 · P1 最大张口四档对照（隔离实验）

固定 9 号支点，两模型均可通过 FaceIt 姿态求值达到现有开口增量的 120%、140%、160%。扩大后下唇后缩、嘴角拉伸与颏下法线大幅偏转面数均上升。保留当前 100% 默认，role-1 可对照 120%，nren 暂不扩大。未冻结算法。

## 2026-12-23 · P1 统一 FaceIt 预览输入（待桌面交互验收）

下颌控制器归零时由 jawOpen 滑块驱动同一预览，控制器有输入时优先，避免叠加。保留正式形态和原骨骼模式。7 项专项通过，双模型自动 9 号在工程副本的三视角五档共 30 对 GPU 图逐像素一致。未调整满幅或导出数据。

## 2026-12-23 · P1 自动幅度预览（双模型，待交互验收）

离线按原开口高度筛选九点，保留手动偏好。两个模型均匹配 9 号。FaceIt 控制骨求值 1/3 与 2/3 两个中间形态，Rust 分段混合。半开口后缩减少约 12%，满幅与原 9 号侧面像素一致，nren 仍后缩。正式工作区 6 项张嘴专项通过，含双模型七档逐顶点对照和六种槽位容量。槽位不足时隐藏不可用的自动幅度选择。未集成任意新模型的自动烘焙。

## 2026-12-23 · P1 关节标注对照（自动替换未采用）

FaceIt 原版 24.11° 满幅下双侧耳前候选增加开口、相对后缩与嘴角拉伸。只改 role-1 的 25 号会扩大左右深度差。已按最新人工 1/20/24 和骨架重建该角色 V4 与九点预览，十组 GPU 侧视验证，不改正式标注。旧选择因快照签名更新不继承。

## 2026-12-23 · P1 耳前九点支点预览（待交互验收）

两个测试模型的姿态面板增加耳前九点选择、恢复上一版和保存支点。默认仍为 V4，选择按快照签名保存。十八组预烘焙位移与原版导出逐点一致，已出 GPU 侧视图。未实现任意拖动或新模型自动烘焙。GUI 点击和持久化待实测。全量检查仍为 25/28 探针。

## 2026-12-23 · P1 张口支点 V4（双模型预览，待验收）

role-1_export 和 nren-12_preview 已启用 FaceIt Jaw Pivot 深度候选，身体 head 只提供深度，保留 24/25 中点横向与高度。离线插值原版控制骨局部姿态并匹配原版开口，运行时线性混合单槽。V3、V4 各 4 项专项测试通过。GPU 五档仍有大张口后缩，尤其 nren。未覆盖正式标注、绑定与形态，未冻结通用算法。

## 2026-12-23 · P1 FaceIt 直接回放 V3（历史基准）

撤回三槽、自算下颌轨迹与下牙联动。此前 CPU 预转场景坐标导致前突，着色器要求 SHA 位移。下方旧记录的坐标修复及内壁归因作废。两个测试模型的预览使用 FaceIt 2.3.62、最终 72 点、Smart Bind、ARKIT jawOpen 第 180 帧减中性帧，单槽线性混合。4 项测试通过，GPU 三视角五档仍见大幅后缩及嘴角拉伸。支点对照未启用，未冻结正式算法。全量 role 检查骨架、权重、探针未通过（25/28）。

## 2026-12-23 · P1 下颌连续运动 V2（已撤回）

取代下方平移试验。V2 使用热扩散跟随系数、关节中点与嘴角横轴，三槽连续计算旋转和滑动。已确认下牙与皮肤共用轨迹。双模型五档 WGPU 斜视出图，满幅嘴角 P95 均低于 1.8 倍。三份根报告均已核实与原哈希一致。随后修正头壳和下牙刚性位移混用 SHA / 场景坐标的问题，增加刚性距离单测并通过。口部特写仍显示口腔内壁缺口，已确认是口腔内壁覆盖未建模，保留为独立待办。预览仍依赖离线样本，GUI 拖动、穿插和颏下外观待验收，未冻结正式算法。

## 2026-12-23 · P1-下颌轨迹候选与下牙刚性预览

在现有隐藏 `__studio_heat_jaw_v1` 槽上加入按模型嘴宽和上下唇标注归一化的下颌轨迹候选。下颌后移按下唇至下巴区域衰减，垂直张口幅度同步增加，未改正式骨架、手绘权重或原始 GLB。`StudioSculpt::load` 现在为已确认的 `TeethLower` 独立图元追加同一隐藏槽的刚性位移，仍保留缺少确认时的安全回退。预览模块新增刚性图元单测，`jaw_preview` 2 passed，`viewport-render` check 通过，桌面程序已重新构建，并用 WGPU 生成 role-1_export 候选图。该轨迹仍是实验候选，尚未冻结，也未完成 GUI 五档和牙齿穿插验收。

## 2026-12-23 · P1-视口 jawOpen 热扩散预览接入

新增 `model-core::face::jaw_preview` 与渲染线程预览槽。加载 `workspace/tests/jaw-preview/<model>.json`，校验标注、骨架 SHA256、焊接映射和静止网格后，追加 `__studio_heat_jaw_v1` CSR 形态槽。姿态面板显示“张嘴 · 热扩散预览 / 原骨骼”切换。热扩散模式只接受现有纯 Jaw 旋转加平移，清零原 `jawOpen` 形态权重并把 Jaw 骨姿态转为候选形态权重，避免双重驱动。缺少或校验失败时保留原路径。model-core 两项预览测试通过，viewport-render 包检查通过。使用项目指定 Rust 1.100 后桌面 debug 构建成功。双模型在独立副本用 --morph-pose __studio_heat_jaw_v1 经 WGPU 出图。样本用 Rust 热权重与 FaceIt 参考矩阵离线烘焙，未验证 GUI 拖动与切换，尚无牙舌联动。role-1_export --check 缺眉骨，58/60，探针 25/28。三份报告中权重和探针已恢复原哈希，骨架报告仍为本次副本输出。

## 2026-12-23 · P1 眼周骨位与凸包一致性试验

Rust 测试候选让凸包沿用被拒绝的自动眼睑和眼角点对应的拟合骨端，跳过人工编辑和确认点。nren-12_preview 原基准口周外误差 6.583% → 3.381%，统一眼周回退的独立对照基准 8.126% → 0.548%，仍有 102 个口周外顶点误差超过嘴宽 20%。role-1_export 未变。仅验证满幅 jawOpen 皮肤，未接入正式绑定。

## 2026-12-22 · 分区域权重选型 · 头部第一阶段进行中

- P1 新增仅测试的 Rust Bone Heat 近似与 72 点凸包。固定 FaceIt 原版 jawOpen 姿态后，两模型口周平均误差降至嘴宽的 0.494% 和 0.353%。nren-12_preview 口周外误差从 4.298% 升至 6.583%，须复核眼角、颞部标注与拟合骨段。尚未替换正式权重生成或 SHA 控制器。

已建立[分区域选型规范](规范/分区域蒙皮权重算法规范-V1.0.md)和两模型隔离诊断基线。已接入 FaceIt 6–9 号点筛选口裂端点，双模型隔离复测中 role-1_export 异常端片被排除，nren-12 保留原切片。末次限制与实际拉伸关系待验证。已完成两模型口周皮肤五档对照及原版 FaceIt 权重与矩阵的 Rust 数值回放。已交叉验证权重与姿态，原版数据经 Rust 烘焙器生成隔离 jawOpen 候选，另有独立嘴角位移平滑实验。原版样本未含牙舌，独立求权、姿态求值及整脸验收未完成，未更换或冻结求解算法。

## 2026-12-22 · V1.6 局部标注

- 标注抽屉支持按身体、面部、左手、右手补缺失组，手指展开后可单侧重试。保留手工待补点和已确认点，预览需保存。仅当面部和手部同时缺失时并行预览，启动写盘仍串行。
- 手部离屏渲染与定位共用加载快照，同侧腕部附近保留前臂深度。单侧优先局部定位，失败再尝试全身定位。低置信度肩、肘、腕、膝、踝用对应交界辅助，保留弱点提示。
- nren-12_preview 和 role-1_export 单侧及双侧均检出完整关节点。双手标注副本的 `--check` 指骨 30 根齐全，镜像检查和姿态探针仍未全过（26/28）。坐标重复性不代表解剖精度。

**2026-12-22 正式分区 V1.5**　首次自动识别写入工程 `segmentation/manifest.json`，已有正式记录直接复用。编辑确认检查修订并备份，旧版人工记录兼容。初步骨架只用于生成首份标签。正式骨架、区域显示、手腕提示及蒙皮约束复用相同标签，原皮模式不改导入权重。面部使用离屏渲染器同一份静止头部顶点取景，未命中时重试几何及标注取景。双模型分区重开专项和 nren 面部绑定复现通过。仍用完整重绑，跨任务修订检查、局部重算、受影响人工点逐项提示待完善。[验证方法](TODO-实施计划.md)

**2026-12-22 身体分区 V1.4**　默认自动加载与绑定，已有有效人工分区优先。顶部切换分色，右侧权重工具下方展开分区抽屉。共用主视口、相机、深度、对象树及区域显隐。编辑时以静止网格显示草稿和围栏。自动绑定失败时保留独立原网格恢复预览。重算前备份权重。逐项人工骨架冲突合并和备份一键恢复尚未实现。

**2026-12-22 旧离屏分区视口（现仅恢复和专项）**　已接入按 DPI 调整分辨率、2×2 超采样、独立拾取深度、离散分色和矢量围栏。笔心在背景时可从笔圈内可见主体起笔。实模专项通过，待同视角桌面复核。分区仍按顶点保存，大三角形上的边界可能呈折线。

### 2026-12-21 镜像围栏与双侧选区

只拾取一个主环，镜像开启且位于单侧肢体时显示半透明副环，跨中线的腰环保持单环单斜面。镜像时配对选中，按模型顶点侧别写标签。S 加左拖在任意视口位置按距离拉环，身体起点松手贴合，空白起点保留悬空环。G 移动预览局部截面，成功贴合才限制笔刷，取消替换恢复旧环。实模腰部 15° 与双腿验证通过，整窗帧率未测。

### 2026-12-21 分区涂抹性能

拖动时使用屏幕和三维空间索引、深度缓存、局部三角形着色及增量计数，收笔后由 WGPU 校正。整窗实际帧率尚未测量，首次建索引和收笔整帧仍有开销。

### 2026-12-21 单围栏与区域笔刷

已用临时单围栏取代分割操作。仅 S + 左键拖动创建或替换，X 移除选中围栏，镜像共用尺寸。笔刷独立开关，左键按当前分区写标签。无围栏可自由覆盖已有分区。有围栏时按选中区域可见身体顶点占多数的一侧逐点裁剪，平票或空区用起笔侧，镜像沿用同一方向。开启笔刷后环线上也能起笔，关闭笔刷后可点选围栏。下方分割环记录为旧版。

### 2026-12-21 分割环编辑

已支持固定方向截面贴合、加粗拾取、G 移动后直接 R 倾斜、顶部输入角度和视图点选区域联动。闭合轮廓按单个可见身体网格求取，跨网格拼接和非标准姿态实模仍待验证。

### 2026-12-21 人工分区工作区首版

Studio 启动与换模在完整绑定前检查 `segmentation/manifest.json`，新模型、草稿或分区签名失效时进入全窗口 WGPU 离屏工作区。支持按 primitive 勾选多个身体网格、独显、站姿比例填充未分区、椭圆环局部拓扑截断、镜像、按连通块赋区、区域笔刷和撤销恢复。区域页可重新进入。确认记录优先于骨架自动标签，CLI 无记录时仍沿用旧自动流程。两模型验证草稿与确认标签回读。尚缺合并网格内按顶点排除服饰、自动布环、复杂姿态和非对称拓扑的全面验收。候选颜色仅供人工复核。

### 2026-12-21 视口分区着色

光照下拉右侧新增「分区」，显示检查器的精分区标签，镜像部位同色。双模型 GPU 测试验证开关改变颜色、保持拾取、关闭后还原原图。此开关只用于诊断，不调整分界。

### 2026-12-21 方案 C 两阶段人体分区（首轮接入）

已新增骨架前粗分区 `CoarseRegions`，读取主体网格、可选 BodyPix 12 视角票和真实拓扑，提供同侧手部局部遮罩与腕掌粗定位。全身候选复核和最终精分区复用粗分区证据，精分区仍由标注骨架、几何和腕截面决定，蒙皮权重不参与分区。新版隔离实测已确认 role-1_export 左右手各 21 点。双模型长测中止，nren-12_preview 的双手通过记录来自旧版基线，新版待复测。
### 2026-12-21 身体分区与手腕边界

手腕分区不再引用蒙皮混合范围，按腕点、前臂轴和局部截面判定。两个有身体标注的模型通过腕部标签检查。未标注模型仍受关节定位质量影响。规则见[身体分区与蒙皮权重规范](规范/身体分区与蒙皮权重规范-V1.0.md)。

### 2026-12-21 检查器身体区域

编辑模式在对象、骨骼旁新增区域页，按实际标签显示最多 15 区。支持逐区与整组显隐、右键或 Shift + 左键点击眼睛独显与恢复、点击可见区域名称高亮 1 秒。对象显隐独立叠加，隐藏区域不参与视口拾取和权重涂抹、擦除。状态仅在当前模型会话内保留。双模型 GPU 拾取回归通过，独立模型检查仍有镜像和手指拉伸超限。

### 2026-12-21 视口工程目录

开发版默认使用仓库 `workspace/`，编辑数据按 GLB 规范化路径隔离，不迁移旧数据。检测到同路径文件内容变化时停止加载并提示，工作目录错误使用 AlertDialog。双模型手绘权重往返、形态键重建与修形备份已通过隔离实模测试。暂不提供设置界面或 GLB 原位写回。空工程无头检查仍有镜像语义和姿态探针失败，详见 [执行记录](TODO-实施计划.md)。

**状态基准：** 2026-12-20
**文档性质：** 本项目所有「已完成 / 部分完成 / 未开始」判定的唯一权威来源。
**覆盖范围：** 当前只覆盖 studio。其余原型尚未单独建档，判定时不要套用本表。

> **阅读约定：** 想知道任何功能做到哪一步，只看本文件。产品需求基线见 [产品需求、模型规范与开发实施计划.md](规范/产品需求、模型规范与开发实施计划.md)（冻结），执行过程与历史证据见 [TODO-实施计划.md](TODO-实施计划.md)，各方案的未决技术项见对应的方案文档。上述文档不再复制本文件的状态表，只链接到此处。

> **文档地图：** 冻结契约见 [规范/](规范/README.md)，未完成方案见 [蓝图/](蓝图/README.md)，历史过程见 [归档/](归档/README.md)，决策理由见 [决策记录/](决策记录/README.md)，整体索引见 [README.md](README.md)。

更新规则：功能状态变化 → 只改本文件并刷新顶部「状态基准」日期；需要交代过程时再更新 TODO，但 TODO 不写状态结论。

---

## A. 第一版功能范围（对应产品需求第十一章）

| 功能组 | 状态 | 说明 |
|---|---|---|
| 项目与模型导入 | 【已完成】 | 支持 `--input <角色.glb>`、`--preflight`、歧义时 `--body-node <节点编号>`；基准角色、主体改名副本和 CesiumMan 预检通过。现阶段按单个主体节点识别，几何候选按 T-pose 估算。视口内可运行时切换到任意 `.glb`（见下方「视口内打开任意 GLB」） |
| 身体绑定 | 【已完成】 | 草稿骨架 → 简化权重 → GPU 蒙皮与姿态操控 → 姿态语义回归闭环打通（P1-1~P1-4）；2026-12-17 修复腿部权重越界：`LegBands` 约束后 `thigh/shin/foot/toe` 对侧最大权重 0、大腿中段 `thigh_*` 权重 1.0，`--check` 新增左右腿隔离断言，p1-4 新增髋/膝对侧零漂移断言；头颈接缝/肘膝折叠、拇指对掌穿插保留为 warning（掌指权重悬崖已于 2026-12-18 修复） |
| 面部基础功能 | 【部分完成】 | 眼球/上下牙/舌头刚性跟随、下颌开合、眨眼/张嘴/眉动接口与生成能力、面部自动标注、面部骨与权重规则均完成；FaceIt 路线 D 的 S1–S5 已打通，基准模型头壳已烘焙 52 个形态键（51 个有位移，`tongueOut` 为空），GPU 运行时与 52 形滑杆可用；左右闭眼已支持法线增量，仍缺鼠标拖拽修形、其他形态的法线增量与 `tongueOut`；2026-12-18 修复下颌权重越界（后脑勺/颈后/上胸口被下颌主导），见下方「蒙皮权重下颌隔离」；2026-12-19 修复视口内「自动识别（面部）」烘焙形态键失败（视口形态键来源过期不再判失败、文件改名遇占用自动重试、失败时状态栏先报根因），role-1_export.glb 已生成 52 形态键 sidecar |
| 衣物与附属部件 | 【部分完成】 | 头发跟随头部、刚性饰品绑定完成；衣物/鞋子 ×5 部件因置信度不足保持 PENDING，未自动绑定 |
| 测试与导出 | 【部分完成】 | Studio 内已有姿态探针与形态键出图；命令行 `--export-glb <新路径>` 可写出 60 骨、蒙皮、52 个形态键（`POSITION` target + `mesh.extras.targetNames`）及内嵌 draft/complete 缺项报告，基准角色通过 Blender 5.2.3 回读（60 骨、17 个蒙皮图元、52 键，`tongueOut` 空）。左右闭眼已输出头壳 `NORMAL`，仍缺其他形态法线、显式权重归零 / 正式发布配置与团结引擎实机验证；衣鞋 5 部件待确认 |

## B. 扩展与高级能力（对应产品需求 11.2 / 11.3）

| 功能 | 状态 | 说明 |
|---|---|---|
| 人体分区与上肢隔离 | 【部分完成】 | 求解前从标注骨架生成顶点区域，可选读取 BodyPix 12 视角票，求解后过滤非相邻上肢影响。三角色左右前臂转动对照通过。原始绑定不改写。新模型离线推理、分区可视编辑尚未形成完整视口流程。权重笔刷 2026-12-21 支持选中变形骨后 Ctrl + 左键涂抹或擦除、右键取消、清除确认、力度/衰减/大小与热图。面板独占 Ctrl + Z 和 Ctrl + Shift + Z，按笔保留 100 步，换骨与收起保留，成功换模型或重绑时清空。2026-12-21 面板底部改为固定「关闭 / 保存」操作栏：保存写模型旁的 .weights.json，已移除「保存并导出」（不再另存 GLB）。同日修复笔刷圆圈成椭圆：参考帧（1280×1280）被面板横向拉伸，圆圈与命中范围都按面板宽高比还原，屏幕上为正圆，笔刷大小按屏幕像素计。涂抹结果尚未写回 GLB。 |
| 蒙皮来源与手部随动 | 【部分完成】 | 2026-12-20 新增 auto、original、smplx、adaptive。兼容 SHA 的独立 GLB 已用两个本地角色做权重往返。自适应求解先保护手部再约束腿部，role-1_export 双手指骨周围 3,211 个顶点通过抬臂检查。SMPL-X Neutral 已通过三角色 CPU 真实迁移与自动发现测试。模板结合目标手腿区域约束及躯干混合，三角色下颌、下巴与腿部隔离通过。nren-12_preview 全部通过，两个 role-1 缺眉骨，原版缺指骨，导出版右拇指对掌净空不足。未做视口目检和任意外部骨架重定向。 |
| 手指骨骼 | 【部分完成】 | SHA Skeleton 1.2，每手 15 指骨。2026-12-19 视口改用尺度自适应手背正视取景、同帧回投与指序校验。无缓存副本实测：nren-12_preview 双手 30/30 指骨有权重，握拳左右均有顶点位移；role-1_export 左手 15/15，右手小指点缺有效深度，拒绝该侧并提示框选。此结果更新此前基于旧手部缓存的判断，不代表任意并指模型均能自动绑定。 |
| 基准测试动作 | 【部分完成】 | 9 个局部轴探针已 Studio 化并做方向断言；腕/踝单关节、组合动作、局部变形质量检查待补 |
| 关节标注确认闭环 | 【部分完成】 | [标注](蓝图/模型标注优化需求设计.md) 通过模式下拉或 Tab 循环进入（编辑 → 姿态 → 标注）；× 收起为罗盘下方的标注和校正双图标，切换模式直接保留内存草稿，不弹二次确认。标注与检查器共用规范 1.1 字号和颜色。身体、面部、手指分开重识别和显隐。支持单手特写框选、全身粗定位、翻面、旋转、从零补点与待补草稿。手动识别先预览、保存重算、取消丢弃。保存成功或取消后留在标注模式，保留当前抽屉页和分组显隐，以最后保存结果为新基线。2026-12-20 增加身体和指链居中、面部贴肤、异常检查和拖动辅助，默认保护手动点；nren-12_preview、role-1_export 躯干四点通过重复校正检查，不可靠点需人工核对。四指按掌面测厚、拇指单独求截面；支持红橙黄分级、局部复检、分组保留、人工确认与取消、标注及识别草稿联合撤销和回滚失败报告。GPU 保存和重开测试通过；2026-12-20 追加：点击校正「检测结果」任意一条记录，视口内对应标注点以亮白外圈呼吸闪烁定位（2 秒 4 次、外圈最大放大到 2 倍、点本身保持可见、结束后保留选中高亮、重复点击重新开始、切换点位立即停止上一个），自动显示所属分组，不改相机、标注数据与确认状态，红/橙/黄三种记录都支持；渲染库单测与 GPU 实测通过，桌面实机点击验收待补。实机点击、高 DPI、并指纠偏和一般关节点补删确认仍待验收。 |
| 绑定质量记录 | 【部分完成】 | [P0 双模型基线](归档/P0-蒙皮权重与动作基线-20261220.md)：2026-12-20 当前距离求解器已测两角色权重、15 个动作、耗时与进程工作集；旧检查固定坐标与第一槽统计不可直接当质量分。[P1 复测](projects/studio/artifacts/p1-checks-20261220/samples.json) 已接入权重、主导骨、拉伸、Ctrl 点选和本地绑定缓存。按骨段选区并区分零影响、仅次级影响、无样本。默认求解器未切换，桌面交互验收及人工修正成本系统化统计待补 |
| MediaPipe 人体检测与骨架生成 | 【部分完成】 | 2026-12-19 起：用 MediaPipe Pose 取代 T-Pose 几何比例来生成身体关节候选，支持 A-Pose 等静立姿势。已落地：v0.10.35 PoseLandmarker FFI（`src/pose_detect/mediapipe_ffi.rs`）、全身离屏取景、深度回投影、SHA 26 点候选构造（含中轴插值与 root 落地）、5 条合理性校验（不过则整组拒绝）、`source=mediapipe_pose` 写回 body sidecar 且**保留人工拖过的点**、视口标注抽屉身体、面部、手指三个独立识别入口、加载后按组补缺（自带蒙皮按绑定策略处理并显示实际来源，跳过自动补点）、底部状态栏右端分阶段进度、面部 FaceIt 链路进视口（与 CLI 共用 `regen::rebuild_face_chain`）。命令行 `--detect-pose` / `--auto-detect` / `--auto-detect-face` 可无头验证。基线角色实测：33 个 landmark 全部检出（可见度 0.64–1.00），产出 23 个候选点、校验通过、左右语义实测确认（MP left → SHA +X）。2026-12-19 追加：面部检测把 jaw / eye_l / eye_r 回填进身体候选（`source=mediapipe_face`，实测左右对称 +X/−X 正确）；导出模型适配（部件英文命名 `HG_Eyes`/`HG_TeethUpper` 纳入分类先验、头身合并成一张网格时按 body 标注的 head/neck 定位头部取景、双眼合一部件用标注分侧、缺舌头等部件时重锚定容忍缺骨），在 `role-1_export.glb`（仅 4 个网格、无蒙皮）上无头实测：`--auto-detect` 更新 23 点且保留人工点 2 个，`--auto-detect-face` 跑通 72 地标 → 面部骨网 → 52 形态键全链（6 个眼形未校准，如实标注）。`规范/SHA-V1-骨架约定.md` §4 参考姿势条款已改为「支持检测确认的静立姿势」。2026-12-19 追加：手部烘焙改为 MediaPipe 定位（Pose 定位掌心 + 正对掌面的机位 + HandLandmarker 21 点 + 深度回投影），单轮 58 秒（原「4 视角 × 2 手 × 每次重建渲染器」约 10 分钟）；机位由网格手掌主轴推出，落地用骨段比例偏差与指链贴合度两个客观指标挑。已知限制：该模型四指并拢，MediaPipe 分不出四指，15 根指骨拿不到顶点权重。未做：视口实机验收。方案见 [蓝图](蓝图/MediaPipe人体检测与骨架生成需求设计.md) |
| AI 辅助诊断 | 【未开始】 | 第一版不依赖 AI，未引入 |
| 长发/饰品动态模拟 | 【未开始】 | 明确不支持，仅刚性跟随 |
| 高精度面部变形 / 形态键 | 【部分完成】 | 路线 D（FaceIt 骨网烘焙）S1–S5 已完成：S2 72 地标 17/40/15，S3 199 骨摆位 + 90 DEF 骨权重，S4 全量 52 形烘焙（51 形有位移，`tongueOut` 0 顶点），S5 GPU CSR morph + 52 形滑杆（对象树右键编辑）；S6 导出已写出 `targetNames` 与 `POSITION` delta。未做：鼠标拖拽修形、闭眼以外形态的法线增量、`tongueOut` 空键修复、8 激活上限 / 互斥策略 |
| 形态键鼠标拖拽修形 | 【未开始】 | P2-5 重要需求（抓取表面、局部平滑衰减、影响半径、撤销、保存重开）；当前只有滑杆 + 复位 |
| 形态键组合与分工策略 | 【未开始】 | 8 激活上限 / 互斥 / clamp；`jaw` 骨 ↔ `jawOpen`、眼球骨 ↔ `eyeLook*` 的分工配置与双计校验（数据层已全量导出，用法交调用方） |
| 复杂服装模拟 / 高级权重编辑 | 【部分完成】 | 权重笔刷已进入编辑模式（见上行）；复杂服装模拟未开始 |

## C. 实施阶段（对应产品需求第十二章）

| 阶段 | 状态 |
|---|---|
| 阶段 1 确定标准与验收基线 | 【已完成】 |
| 阶段 2 模型导入与规范检查 | 【已完成】 |
| 阶段 3 标准骨骼与主体自动蒙皮 | 【已完成】 |
| 阶段 4 面部基础绑定 | 【部分完成】（骨骼与形态键 S1–S5 可用；鼠标拖拽修形、其他形态的法线增量、空键待做） |
| 阶段 5 衣物、头发与饰品绑定 | 【部分完成】（头发/刚性饰品完成；衣鞋 5 部件未绑定） |
| 阶段 6 完整测试与标准导出 | 【部分完成】基准角色导出和 Blender 回读通过；缺闭眼之外的法线增量、正式发布配置、团结引擎实机验证，空键与衣鞋绑定缺项仍在 |
| 阶段 7 稳定性与批量处理 | 【未开始】 |

## D. 支撑性技术工作

| 项目 | 状态 | 说明 |
|---|---|---|
| GLB 加载优化 | 【部分完成】 | [加载蓝图](蓝图/GLB渐进加载与缓存方案.md)：分段基准、底色层紧凑映射、按组定尺寸、解码限并发、复用解析结果、材质预览按需补偿。S2：启动与切换先显示可交互实体，首次绘制后后台解码贴图、加载形态键；后续打开替代旧请求，旧结果隔离。三模型原生首帧中位数 787 / 899 / 1064 ms，未达独立启动 500 ms 目标。骨架求解仍先于首帧；混合尺寸仍共用数组，磁盘缓存和 GPU 缩放未落地。 |
| 代码重构（阶段 0/1） | 【已完成】 | 常量/报告收拢、渲染层与 UI 分层拆分，数值与 artifacts 不变；阶段 2/3 未做 |
| 视口 GPU 直连（阶段 A/B/C/D） | 【已完成】 | crate 拆分、wgpu 子窗口 swapchain；原生子窗口支持多矩形挖洞（`set_overlay_cutouts`），右上角三轴罗盘改由 GPUI 在挖洞内绘制（真实字体、hover 高亮，投影仍用 `render::gizmo` 共享数学），wgpu 侧不再绘制罗盘；`cargo check` 与 gizmo 单测通过，GUI 实机验收待做 |
| 视口内打开任意 GLB | 【已完成】 | 2026-12-19：顶栏「场景」下拉与左侧「场景」面板的「打开其它 GLB…」在 Windows 通过独立 Windows PowerShell 进程弹出系统文件选择框，可跨盘选取 `.glb`；取消保留当前模型，选框失败回退应用内路径框和列表。载入走工作线程 → `RenderCommand::LoadModel` → 渲染线程在**同一 GPU device** 上重建顶点/索引缓冲、贴图数组与 mip 链、BlendShape CSR 表与骨架叠加源表并清空全部帧缓存，swapchain 与 device 不动；换模型后重置撤销历史、显隐集合、选中项、姿态与标注基线，形态键/标注 sidecar 随新文件走。旧版进程内 Win32 通用对话框在本机曾崩溃（`GetOpenFileNameW` 内部 STATUS_ACCESS_VIOLATION，所有变体均复现），已弃用并移除 `src/app/file_dialog.rs`。2026-12-19 修「模型加载线程异常终止」误报：工作线程发完结果即退出、通道随之断开，旧逻辑把断开当成崩溃并覆盖了成功提示，现改为「收到结果即正常结束、无结果才算异常」，并用 `catch_unwind` 把真 panic 的原文带进错误信息；非二进制 GLB（缺 BIN 数据块）现在给出「不是可加载的二进制 GLB」的明确提示 |
| 视口 GPU 渲染优化（P0/P1/P2/P3） | 【已完成】 | 组件拾取零回读、姿态与 overlay 缓存、overlay 投影 GPU 化、真 4x MSAA（颜色/深度 4x 解析，部件编号图保持单采样）；GUI 实机手感与帧时间仍待人工验收 |
| 运行时分发 | 【已完成】 | MediaPipe DLL/模型随包、exe 相对路径解析、关闭联网下载 |
| 检查器对象树 | 【已完成】 | 「对象」卡改为可展开树：GLB 根 → 部件（眼睛显隐保留）→ 形态键 → 全部形态键 + 搜索框；滑块不再常驻，右键「编辑」在行下方内联展开；旧「场景集合」列表与底部 BlendShape 卡并入本卡。`cargo check --locked` 通过，GUI 截图确认待补 |
| 检查器对象/骨骼 Tab 合并 | 【已完成】 | 「对象」「骨骼列表」两张卡片合并为一张胶囊（Pill）Tab 卡片（对象｜骨骼，计数上 Tab：对象数；骨数·控制数），卡片顺序 视角 → Tab → 关节点候选 → 骨架 → 蒙皮 → 姿态；Tab 选择存 `StudioPrototype.inspector_tab`，两个列表各自保留 `scene_scroll` / `bone_scroll`，姿态模式不渲染该卡。`cargo check / test / --check` 通过；对象/骨骼两态截图已确认，实机点击切换与滚动保持待人工确认 |
| 蒙皮权重腿部隔离 | 【已完成】 | 2026-12-17：`rig/skinning.rs` 新增 `LegBands`（平滑后投影，按髋/膝/踝/趾分带重算，左右腿仅裆部过渡）；`p1-2` 左右腿隔离通过（对侧最大 0、中段 `thigh` 1.0），`p1-4` 左右髋/膝隔离零漂移；详细记录见 `artifacts/蒙皮权重问题汇总-2026-12-17.md` |
| 蒙皮权重下颌隔离 | 【已完成】 | 2026-12-18：通用求解器把每根变形骨当一条线段做最近距离衰减，下颌骨段（髁突 → 下巴）穿过颅骨内部，而 `head` 骨从颅底向前上方长、不覆盖后脑勺，于是后脑勺顶点离下颌线段更近——实测头壳 21720 个顶点里 12880 个被 `jaw` 主导（59%），上胸口另有 447 个顶点带 0.18–0.20 的下颌权重。新增 `loader/weights.rs::apply_jaw_region_gate`：用髁突平面（深度后界）、下巴骨点（高度下界）、实测口裂缝线（高度上界）三条几何边界收回下颌势力范围，边界随角色身高缩放并写进 `SkinWeights::jaw_region` 供 `--check` 复核（`jaw stays inside the mandible region` / `chin follows the jaw`，另加 `loader/jaw_tests.rs` 单测）。结果：下颌主导 28.1%→6.0%，张嘴 20° 时后脑勺位移 0.082→0、颈后 0.033→0、上胸口 0.003→0，下巴与下唇位移不变；权重数据格式、骨架、导出与 FaceIt 离线烘焙路径均未改动 |
| 唇角收口 · 角点权重弧 | 【部分完成】 | 2026-12-19：嘴角割裂（唇角被拉成竖条）追到两个源头并各修一半。**标注层**：FaceIt 唇链的汇合点（`mouth_side`）原来按「嘴角 → 脸颊轮廓点 50/280」混出来，落在脸颊高处（比嘴角外 0.057、高 0.046），上下唇链在那里方向相反——实测角点夹角 13°，而 FaceIt 原生几何同处只有 1.1°（两段几乎共线）；新增 `faceit.rs::apply_lip_corner_convergence`：汇合点改为沿下唇缘方向从嘴角外推（0.08×嘴宽），轮廓回到模型自己的唇形（角点夹角实测 43°）；规则幂等（只依赖嘴角与下唇中心），**旧 sidecar 直接读也生效**，人工改过（`edited`）的点不受影响；sidecar 文件与格式不变（`position` 存收口值、`auto_position` 存原始检测值）。**网格层**：`shell/mouth.rs::jaw_weight` 里角点不再是 0/1 硬跳变——离缝端点越近越往颅骨侧收（角点当铰链），下颌权重沿唇缘平缓爬升；`CORNER_RADIUS`/`CORNER_HALF_WIDTH` 由绝对 0.03 改为**按检出缝宽的比例**（0.2×缝宽，本资产 0.0304 与原值等价，换资产自动跟着嘴宽走）。张嘴 20° 指标不变（唇缝开口 0.0112→0.0722、下唇下沉 -0.0610、上唇移动 0），`--check` 28/28 通过，导出仍 60 骨 / 52 形键 / 同名。**未消**：那条竖直撕裂与权重无关（硬切 / 0.5 弧 / 铰链三种角点方案、过渡带 0.2→0.45 倍缝宽，像素都不变），静息状态同一位置就是锐角——是基础网格的唇角形状被张口拉成竖条，需网格级修复（嘴角切开并弧化，见《眼口网格修复工具需求设计》）。**核对工具**：新增 `--face-annotation` 离线出图——复刻视口的标注叠加（72 个面部地标点 + `face_connections()` 连线 + 区域配色 + 被网格挡住的点压暗），`--rig` 额外叠 FaceIt 骨网，`--whole-head` 出整脸；用来直接看角点那一段的形状（收口后 `mouth_side` 已基本落在嘴角上，与颊链成一段弧） |
| 左右闭眼形态键 | 【已完成】 | 2026-12-18 按眼球中心与眼角连线求旋转，锁定眼角和睑缘接触，限制皮肤过伸，睫毛随局部弧线转动。视口提供中间帧、动态法线与局部底色接缝保护，标准 GLB 写出闭眼终态位置和头壳法线。nren-12 眼周三角形最大面积倍率由左 10.35、右 10.69 降至 3.00、3.00。真实模型及合成网格测试见 `blink_compare`、`blink_gpu`、`blink_model` 与 `face/blink_rotation.rs`。对照图见 `projects/studio/artifacts/blink-rotation-comparison.png`。 |
| 蒙皮权重手部修复 | 【已完成】 | 2026-12-18 二次修复。`loader/hand_fit.rs` 按指骨局部截面估算关节中心，`loader/weights.rs` 在焊接网格上按多源最短路径和骨轴距离分配手指权重，按骨长及实测半径处理指根与大鱼际。`nren-12` 单独屈食指时最大边长倍数从左 9.78 / 右 8.96 降至 1.51 / 1.47，点指时食指尖平均位移均为 0.00000，掌指硬接缝均为 0。新增左右控制器拉伸回归及近接指管、镜像、缩放、拆点、缺骨和截面歧义测试。真实资产仅测过该模型 |
| 姿态模式 · 控制器 | 【已完成】 | 2026-12-18：姿态模式默认隐藏 60 骨，改显 Blender 式人体控制器（root 椭圆、骨盆/腰/背/胸/头环、双手/双脚 IK 框）、面部特写 7 控制器（下颌/眼/上睑/眉）与手部特写 10 控制器（左右手各 5 指，沿三节指骨折线显示）；R/G/S 模态 + X/Y/Z 轴锁 + 数字输入 + Enter/左键确认 + Esc/右键取消 + Alt+R/G/S 清除 + 1/2/3 全身/面部/手部（3 再按切换左右，滚轮放大到面部/手部自动切换控制器）+ Gizmo；手指复用 P2-7 探针映射（四指屈曲 0..1 = 55°/65°/50° 握拳，拇指对掌 0..1 = 40° 外展 + 55° 横摆 + 10° 屈曲；拖拽上下=屈曲/对掌，拇指左右=屈曲），编辑写入现有 `PoseState`，GPU 蒙皮/探针/GLB 导出不变；`cargo test -p model-core` 50 通过（含手指映射/手部布局与焦点 2 个新单测），全身/面部/左右手实机截图已确认，键鼠交互与拇指符号/对掌方向待人工验收 |
| 视口灯光预设（ShadingMode） | 【已完成】 | 2026-12-19：顶栏太阳图标按钮（`ui/panels.rs::light_menu_control`，下拉菜单锚在视口面板右上角）给出三个预设——标准光照 / 材质预览 / 平光·无光照。判别值 `ShadingMode::Standard=0 / MaterialPreview=1 / Flat=2`（`crates/viewport-render/src/camera.rs`）与 WGSL 的 `camera.shading_mode.x` 一一对应；着色分支写在 `character.wgsl` 的 `shade()`（片元阶段）：材质预览为环境光 0.82 + 主光/前补光两瓣柔光，平光只出材质色完全不参与光照，标准光照保持原半球光照公式（headless artifacts 字节不变）。`CameraUniform` 增 `shading_mode: vec4<f32>`（Rust 侧 `backend.rs`，buffer 80 字节），渲染线程按 `camera_changed` 或 `shading_changed` 才重传 uniform；无头快照（`render_raw`）固定 Standard。选中的预设写 `%APPDATA%\model-bones-studio\shading-mode.txt`（缺 APPDATA 时退 LOCALAPPDATA、`~/.config`、临时目录），打包版不写进源码目录，重启后恢复。**坑**：片元阶段要读 `camera.shading_mode`，相机绑定组 group(0) binding(0) 的可见性必须含 `ShaderStages::FRAGMENT`——只给 VERTEX/COMPUTE 会在建管线时被 wgpu 校验拒绝、渲染线程 panic（2026-12-19 已修，`backend/init.rs`）。`cargo build` 通过、无头 `--face-shot` 与 GUI 启动均不再崩溃；三档观感的实机对比截图待人工验收。**同日修贴图尺寸越界**：base-color 贴图数组从 2048 提到 4096 后与设备能力冲突——`backend/init.rs` 仍用 `wgpu::Limits::downlevel_defaults()`（`max_texture_dimension_2d` 上限 2048），创建 `character-preview-base-color-array` 时被 wgpu 校验拒绝，渲染线程 panic、启动即崩。改为：设备按适配器真实能力申请（`adapter.limits()` 的贴图维度上限），贴图边长由 `runtime::fit_texture_size` 收敛到设备能力（向下取 2 的幂），解码与 GPU 贴图数组共用同一个运行时边长；不支持 4096 的设备自动降到 2048 而不是崩，启动时打印适配器名、贴图上限与实际边长 |
| 部件类别确认（标注抽屉 + sidecar） | 【部分完成】 | 标注面板仅主体、眼球（左眼/右眼）、牙齿（上牙/下牙）、舌头，未匹配对象留在场景树。自动绑定按 GLB 节点分组、计数和操作，同名节点独立；nren-12_preview 主体 1 项、2 个分段。手工分侧和主体重选纳入保存事务，共享眼球按枢轴逐顶点分区，未确认部件不驱动相应规则。分类与改派有单测，role-1_export 上下牙已实测自动绑定 head / jaw 且逐顶点权重正确，真实界面改派仍待验收。 |
| 面部权重规则越界修复 | 【已完成】 | 2026-12-19：给部件分类加英文先验后，`HG_TeethLower` 被认成下牙，`apply_face_weight_rules` 第一次在导出模型上跑起来——而它按 `body_ranges.first()` 遍历整具身体、头高也按全身算，于是 role-1 的 26575 个顶点里 7499 个被 `jaw` 主导、其中 5467 个在下巴以下（整片躯干跟着下巴转）。修法：新增 `loader/weights.rs::head_region_floor`——独立头壳存在时行为不变；头身合并成一张网格时用 body 标注的 `neck` 点（检测值）圈出头部，规则只在颈线以上生效，头高也按头部算。回归测试 `loader::jaw_tests::merged_head_body_keeps_jaw_off_the_torso` 钉住"颈部以下没有 jaw 主导的顶点"，`cargo test -p model-core` 67 passed / 0 failed。**未处理**：同一份 `--check` 报告里 `hand_l/hand_r/toe_l/toe_r` 仍然 influences no vertex；求解器仍是欧氏距离反幂衰减，遮挡处会串权重 |

## E. 当前未决项（下一步清单）

按优先级排列；详细执行记录与证据在 [TODO-实施计划.md](TODO-实施计划.md)。

| 优先级 | 未决项 | 归属 |
|---|---|---|
| P0 | 导出与发布收口：其余形态键的法线增量（GPU / GLB）、显式权重归零与正式发布配置、团结引擎实机导入；`tongueOut` 空键与衣鞋 5 部件 PENDING | P3 / 阶段 6 |
| P0 | 形态键鼠标直接拖拽修形（抓取、平滑衰减、影响半径、撤销、保存重开）；当前只有滑杆 + 复位 | P2-5 |
| P1 | 衣物 ×3 / 鞋 ×2 类别人工确认后按权重跨躯干/足部绑定（当前 PENDING） | P2 / 阶段 5 |
| P1 | 人工标注与确认闭环：72 地标微调、关节候选补删与确认、部件显隐、唇缘可视化与部件归属确认；恢复确认门槛（拖动与保存重开已完成） | P1 延后项 / P2 |
| P1 | 基准测试动作补全：腕/踝单关节、组合动作、局部变形质量检查 | P1 延后项 |
| P2 | 形态键组合策略：8 激活上限 / 互斥 / clamp、`jaw` 骨 ↔ `jawOpen` 与眼球骨 ↔ `eyeLook*` 分工配置 | P2-5 / P3 |
| P2 | 左拇指对掌时仍有少量疑似穿掌顶点，需复核手部交互和其他真实角色 | P2-7 |
| P2 | 变形质量 warning 修正：头颈大角度低头开缝、肘部折叠偏硬（腿部左右越界已于 2026-12-17 修复） | 主体绑定 |
| P3 | 权重求解器换扩散（热 / 体素）求解器：2026-12-19 评估后**后置**，保留 `WeightSolver` trait 作替换点；评估数据与改动量见 [TODO-实施计划.md](TODO-实施计划.md) | 主体绑定 |
| P3 | 代码重构阶段 2/3（trait 落位、状态机、annotations.rs 死代码合并） | 代码重构方案 |
| P3 | 视口阶段 E 全链回归与 GUI 实机验收（hover/点击选中/状态栏 `(surface)`/帧时间/跨 DPI） | 阶段实施方案 |
| P3 | Blender 侧 SHA 1.2（60 骨）尚未重建 | 资产 |
| P4 | 资产来源/授权补录、目标物理身高确认、P4 基准测试集扩充 | 资产 / P4 |

## F. 证据索引

| 证据 | 位置 |
|---|---|
| 骨架/权重/姿态/手指/面部无头回归报告 | `projects/studio/artifacts/*.txt` |
| 视口 4x MSAA + GPU 投影截图 | `projects/studio/artifacts/viewport_msaa_check.png` |
| 姿态模式控制器实机截图 | `projects/studio/artifacts/pose-controller-body.png`、`pose-controller-face.png`、`pose-controller-hand.png`、`pose-controller-hand-r.png` |
| 视窗角落罗盘截图 | `projects/studio/artifacts/viewport_gizmo_check.png` |
| 视口内 GLB 选择器截图 | `projects/studio/artifacts/model-picker-check.png` |
| 面部姿态出图 | `assets/characters/face_probe_out/face_pose/` |
| 手指姿态出图 | `assets/characters/hand_probe_out/finger_pose/` |
| 蒙皮权重问题与腿部隔离修复记录 | `artifacts/蒙皮权重问题汇总-2026-12-17.md`（症状与根因见原文；修复后 p1-2 / p1-4 报告为 2026-12-17 18:06 / 18:00） |
| 导出 GLB（修复后） | `projects/studio/artifacts/nren-12-sha-legs.glb` |
| 历史决策理由 | [决策记录/](决策记录/README.md) |
