# 数字人自动化制作工具 TODO 实施计划

本轮按用户调整后的优先级，先完成 FaceIt 联合验收，再移除旧身体实现。优先核对身体姿态叠加表情、眼牙舌随动和单次头部变换；迁移仍在调用的旧绑定入口及捕捉依赖后，再删旧实现。算法边界项沿用已有记录，最终 GLB 导出验收保留冻结。

ARP 难点每轮最多做两次有新证据支撑的尝试。仍超差时记录输入、误差、影响和下一步，切到独立待办。当前暂存极限 DQ 共享边、近伸直膝盖、原版 SHARP 7 骨热失败。验收阈值沿用原口径。

- [ ] 极限扭转 DQ 共享边最近面。`arp_joint_motion.py` 用 `ARP_TRACE_DQ=1`、`ARP_NATIVE_REBIND=1`、`ARP_TWIST_CHANNELS=1` 采样，Studio 用 `ARP_TRACE_TRANSFER_DIR` 记录采样面。`arp_transfer_face_trace.py -- <transfer-trace.json> <input.json> <新输出.json> <samples-38623.json> 20436 12006` 对照原版支持角点；加 `ARP_TRACE_REVERSE_FACES=1` 复现面序敏感。以完整原版 Data Transfer 为准，保留 0.1 mm 与既有零成员夹具。

- [x] 四肢 IK/FK 端点和局部角度记忆。沿用 `arp10-blend` 双角色 239 帧与独立 SHARP 8 权重执行 `arp_full_body_replay`，检查 `mode_cases` 和 `foot_combos`。实窗选左手 FK，修改上臂和前臂，切回 IK 后返回 FK、单关节归零。证据 `arp10-fk-panel-r1` 与 `arp10-replay-r2` 各角色 `fk-return.log`。
- [x] FK 多轴与全局变换。沿用双角色 SHARP 8 身体采样，`arp_joint_motion.py` 设 `ARP_FK_CHANNELS=1` 和 `ARP_TRAJECTORY=1`，关闭扭转与脚趾专项。`attachment_native_motion` 使用同名开关及 `ARP_ATTACHMENT_MOTION` 指向 `fk-trajectory2`，每侧 8 帧包含切回 IK 与恢复 FK 角度。
- [x] 从 IK 匹配到 FK。后台 Blender 执行 `projects/studio/tools/arp_snap_reference.py -- <同源 dump.json> <新 snap-length.json>`，设置 `ARP_SNAP_CAPTURE` 指向该文件，叠加双角色 239 帧独立 SHARP 8 参数执行 `arp_full_body_replay`。`snap-r2.log` 漏算 FK 第一段局部矩阵的均匀缩放，`snap-r3.log` 比较完整局部矩阵、长度和 68 骨。
- [x] IK 匹配到 FK 的 GPU 顶点。后台 Blender 运行 `arp_snap_reference.py`，设 `ARP_REPLAY_SHARP8` 为同源权重，输出至新目录的 `match.json`。Studio 在对应副本设 `ARP_ATTACHMENT_MOTION` 为采样目录、`ARP_MATCH_FK=1`，执行 `cargo test --locked -p viewport-render --lib attachment_native_motion -- --ignored --nocapture`。两角色 `match-gpu` 各 24 帧通过。
- [x] FK 匹配到 IK 常规回放。采样和回放用 `ARP_MATCH_IK=1`。双角色 `match-ik/neutral-match.log` 各 24 帧通过，中立 IK 求值补齐后 `hand_l-5`、`hand_r-1` 顶点在 0.1 mm 内。近伸直和补偿分支见下一条。
- [ ] 补齐近伸直的反向匹配。采样用 `arp_snap_reference.py` 设置 `ARP_MATCH_IK=1`、`ARP_HINGES='-.17 -.16 -.155 -.15 -.145 -.14 -.13'` 和 `ARP_TRACE_POLE=1`。先用 `ARP_POSE_CAPTURE`、`ARP_HINGE_STAGES` 运行 `arp_hinge_plane_diagnostic -- --ignored --nocapture`，对照同输入下 Blender 原版三维无拉伸 IK 与当前平面求解在近奇异位置的差异。再核实 nren `foot_r-2` 至 `foot_r-6` 的极向角和 6 次循环。GPU 复验加同源权重，保持 0.1 mm。
  - 输入采样追加 `ARP_TRACE_NOSTR_INPUT=1`，使用同源 `arp05-joint/arp-audit-1229/poses.json`。实际骨段长度未消除差异。`ARP_NOSTR_ITERATIONS=12` 只用于原版诊断，保留 `arp-hinge-input-r1`、`arp-hinge-input-12`。下一次从原版 pole 初始变换、三轴更新和迭代停止取证，当前不改验收结论。
- [ ] 完成 IK/FK 连续混合验收。已接入比例滑条和独立编辑状态。后台运行 `projects/studio/tools/arp_limb_blend_probe.py -- <同源 dump.json> <新目录/blend.json>`，设置 `ARP_REPLAY_SHARP8` 采集原版顶点、`ARP_BLEND_STACK=1` 复查约束、`ARP_BLEND_STRETCH=1` 采集组合。Studio 设 `ARP_LIMB_BLEND_CAPTURE` 为 `blend.json`、`ARP_LIMB_BLEND_PALETTES` 为采样目录下的全新子目录、`ARP_LIMB_BLEND_PANEL=1`，执行 `cargo test --locked -p model-core --lib arp_limb_blend_replay -- --ignored --nocapture`。再设 `ARP_LIMB_BLEND_GPU` 为采样目录，运行 `cargo test --locked -p viewport-render --lib arp_limb_blend_gpu -- --ignored --nocapture`。补实窗 IK 拖动、Alt+G、端点往返，以及全局缩放和脚掌滚动组合，沿用 0.1 mm。
- [x] FK 长度与脚趾面板及 Petite 实窗验收。手、脚长度分别按原版模板的 0.5–4.0 和 0.1–4.0 调节。覆盖 FK 100%、48.9% 混合档、IK 往返、左右脚独立、脚趾三轴及归零。求解复用 `change_arp_fk_length` 和 `change_arp_fk_toes`，双角色原版混合采样通过，实窗证据见 `workspace/tests/arp-fk-panel-petite-r1`。
- [x] nren 左手、左脚实窗补验。原焦点丢失记录保留在 `arp10-nren-live-r1`，从模式菜单进入的新隔离实窗通过混合档 IK 拖动、Alt+G、端点往返、FK 长度和脚趾三轴归零。证据 `workspace/tests/arp-nren-live-menu-r1`。
- [x] 修复混合缩放下的 nren 骨轴差。`limb-blend-roll-scale` 右脚 1.15 倍组的 6 帧超差来自未操作四肢遗漏中立求值。复验在面板回放上加 `ARP_BLEND_EVALUATE_NEUTRAL=1`，默认、滚脚缩放及转身滚脚缩放两角色共 144 帧通过原骨轴与逐顶点门槛。
- [x] 双角色连续切档叠加全局转身。采样加 `ARP_BLEND_YAW=1`，GPU 逐点回放 `limb-blend-turn` 和 `limb-blend-turn-scale`，并检查每档 IK 控制目标。转身本身的单位缩放组全过，放大组骨轴差沿用上一条跟踪。
- [x] 双角色混合档重心移动与旋转。采样设 `ARP_BLEND_COG=1`、`ARP_BLEND_STRETCH=1`，回放加 `ARP_BLEND_EVALUATE_NEUTRAL=1`。两角色 `limb-blend-cog` 各 24 帧通过，IK 目标与原版对照。
- [x] 混合档重心叠加缩放、滚脚及脚趾。采样另加 `ARP_BLEND_SCALE=1`、`ARP_BLEND_ROLL=1`，两角色 `limb-blend-cog-scale` 各 24 帧通过。
- [x] 混合档重心与全局转身同时变化。在上组开关基础上加 `ARP_BLEND_YAW=1`，两角色 `limb-blend-cog-turn` 各 24 帧通过，逐档检查同源 IK 目标。
- [x] 混合档直接编辑 FK 长度和脚趾。沿用重心、转身、缩放、滚脚和自动拉伸组合，原版采样另设 `ARP_BLEND_EDIT_FK=1`。双角色各 24 帧通过 CPU 与 Vulkan 原版对照。50% 调节长度和脚趾，75% 单独归零脚趾，记录 IK 目标及回程。证据 `workspace/tests/arp-fk-mixed-edit-r2`。
- [x] Petite 左手、左脚混合档的实窗拖动、Alt+G 和两个端点，另验中立姿态全部复位。证据 `arp10-neutral-live-r1` 和 `arp10-foot-live-r1`。左脚在自动拉伸 0% 和 75% 检查拖动与归零，往返保留 75%。

- [x] ARP-10 默认脚掌滚动和侧倾。使用双角色 239 帧 `arp_full_body_replay`，检查滚动后目标、后续拖动及复位。实窗选脚 IK，切侧、组合调节、拖动及脚掌复位见 `workspace/tests/arp10-foot-panel-r1`。
- [x] 接入 `c_toes_ik` 三轴和独立归零。双角色 239 帧回放中原 6 个脚趾样本改走交互路径。后台 `arp_joint_motion.py` 设置 `ARP_TOE_CHANNELS=1` 和 `ARP_REPLAY_SHARP8` 原版权重，用 `arp10-blend` 角色目录和新采样目录。Studio 设置 `ARP_TOE_CHANNELS=1` 及 `ARP_ATTACHMENT_MOTION` 指向采样目录，用匹配的隔离工程运行 `cargo test --locked -p viewport-render --lib attachment_native_motion -- --ignored --nocapture`。与扭转专项分开运行。
- [x] 核对连续滚动、转身与根缩放组合。按上方脚趾流程在采样和回放两端都加 `ARP_TRAJECTORY=1`。对照 `trajectory/controls.txt` 的缩放及绕 Z 旋转，验证控制器原点和手脚目标、两种蒙皮逐顶点差异。复位与非零重心见 `trajectory_composes_about_origin_after_cog_motion`。

- [x] ARP-10 鼠标拖动被打断时回滚。`ARP_PANEL_CASE` 指向新测试目录名，使用 `arp_ik_panel_check.py` 的 `start` 启动隔离窗口，进入姿态面板选左手后执行 `after interruptions`，核对两侧测试对象各四种取消与一次正常提交，最后执行 `exit close`。窗口布局按 1920 像素宽主屏，脚部测量范围覆盖整个移动路径。验证记录 `arp10-interrupt-r1/verify5.log`。

- [x] ARP-10 空工程重开骨架。对 `workspace/tests/arp-portable-dk2gnymx` 两个角色目录分别设 `MODEL_BONES_STUDIO_WORKDIR` 与副本 `MODEL_BONES_TEST_MODEL`。在各新子目录设置 `ARP_REOPEN_RIG=<目录>/rig.json`、`ARP_POSE_DUMP=<目录>/input.json`，运行 `cargo test --locked -p model-core --lib dump_saved_pose_input -- --ignored --nocapture`，随后后台 Blender `-b --factory-startup --python-exit-code 1 --python projects/studio/tools/arp_reopen_rig.py -- <目录>`。比对原版编辑骨父级与连接、运行时轴和端点，精简父级仅与重新拟合的解剖链核对。保留 `reopen-r1` 的内部轴差异，复验见 `reopen-r2`。

- [ ] 继续极限 DQ。按 Blender `mat4_to_dquat(DualQuat*, basemat, mat)` 完整实现采样 `baseRS`、scale、R、S、trans，再逐骨和逐顶点比 `workspace/tests/arp-twist-rjncy6x8` 的失败帧。当前只完成 `orthogonalize_m4(axis=1)` 路径，失败保留，不改阈值。

- [ ] 极限扭转 DQ 继续单独处理。先复刻 Blender 5.2.3 `mat4_to_dquat` 逐骨分解与 `add_weighted_dq_dq` 半球条件，比较 `character.wgsl` / `volume.rs` 与原版点积、四元数和 dual 部分。保持 `workspace/tests/arp-twist-27wmr1fg` 失败证据，不改阈值和角色规则。

- [x] ARP-10 IK 拖动最终落点。原生 child HWND 类名 `ModelBonesStudioViewport`，测试用 `FindWindowExW` 将坐标映射后发送 `WM_LBUTTON*`。`pose_pointer_up(position)` 在确认前调用 `image_pixels` 和 `apply_pose_modal_at(point, true)`。修复前 `workspace/tests/arp10-ik-panel-r6/compare.png`，修复后 `arp10-ik-panel-r7/compare.png`。用 `arp_ik_panel_check.py` 的 `native:` 和 `release:` 两种序列，保持相同的按下和释放坐标。

- [ ] ARP-10 近半圈大腿 DQ 方向差异单独处理。`workspace/tests/arp-twist-27wmr1fg` 各 `*-twist-gpu.log` 有超差数量、峰值部件、运行时及原版索引。Petite SHARP 8 `foot_r-6` 运行时 57079、原版 27079，五骨顺序已一致。nren 6 `foot_l-6` 原版 66299。后续分别固定原版权重、原版矩阵，核对 `mat4_to_dquat` 和逐项累加点积；不得按帧或模型修正。`arp-twist-ukodu1x9` 是保序后首轮，首次失败保留在 `arp-twist-_vt79fzc`。
- 复测用本地 `projects/studio/tools/arp_joint_motion.py` 后台开启 `ARP_TWIST_CHANNELS=1`，SHARP 8 另设 `ARP_REPLAY_SHARP8` 为 `arp05-joint` 同源原版权重；联合绑定设 `ARP_NATIVE_REBIND=1` 重新拟合并绑定。`arp_twist_gpu.py` 跑两套身体及三组联合的 `twist-gpu` 和旧 `motion2`，另设 `ARP_ATTACHMENT_MOTION=<联合目录>/twist-native` 跑 `cargo test --locked -p viewport-render --lib attachment_native_motion -- --ignored --nocapture`。`ARP_TEST_SORT` 仅用于原版单变量诊断，正式采样不设置。

- [x] ARP-10 手脚 IK 扭转与归零。后台 Blender 设 `ARP_TWIST_CHANNELS=1` 调用下方 `arp_stretch_channels.py` 同源采样流程，输出新文件 `twist.json`。将 `ARP_STRETCH_CAPTURE` 指向该文件运行 `arp_full_body_replay`。核实每侧 11 帧、每帧 twist 属性与 68 根变形骨、端点目标及原 239 帧。窗口分别调手脚、换侧、扭转归零和全部复位。

- [x] ARP-07 / 10 区分实际挂件、分类待确认和失败恢复。新隔离工程仅放 `body-binding-draft.json`，设置 `MODEL_BONES_TEST_MODEL` 和 `MODEL_BONES_STUDIO_WORKDIR`，运行 `cargo test --locked -p model-core --lib failed_plan_reports_actual_binding -- --ignored --nocapture`。另在隔离 nren 副本中保留上次有效混合 SHARP 6、确认文件改为相同选择的 7，`studio-check --input <副本> --check-binding` 应列出实际 Auto SHARP 6、挂件方案 FAIL、退出 1。分类未确认时仍按原验收规则处理。

- [x] ARP-10 空工程身体链路复测。用 `projects/studio/tools/arp_portable_check.py` 将 Studio、studio-check 和 MediaPipe DLL、人体与手部 task 放到新目录。依次执行 `--auto-detect`、`--bake-hands`、`--show-hands`、两个程序的 `--check-binding` 与 Studio `--check`。检查 `results.json`、双手回读、68 骨及运行时报告。另设 `ARP_BLENDER`，对各新角色目录运行 `projects/studio/tools/arp_portable_reference.py <角色目录>`，由保存的标注生成原版参考，按骨名比较应用缓存完整权重。不要将同名测试项目并发打开。
- [ ] Petite 空工程分类确认。`arp-petite-confirmation-matrix-r1` 五组对照已复现并分开验证门槛。身体挂件方案单独通过并回读 154 组姿态；新标注叠加已有手工分类后剩双眼、头发及 11 个衣裤块，既有标注对照仅剩头发及 11 个衣裤块。确认流程属既有分类入口，未执行自动确认或调整验收判定。断网隔离退出 5 仍另列。

- [x] ARP-07 / 10 挂件全权重。设置 `ARP_BLENDER` 为 Blender 5.2.3 LTS 路径，运行本地 `projects/studio/tools/arp_joint_audit.py`，分别传 `nren6`、`petite`、`petite_raw`。从 `workspace/tests/arp-offline-ho9j_ji1` 复制输入及确认方案至新目录。后台原版 `arp_petite_compare.py` 使用 input.json 的 resolution。每组将 `MODEL_BONES_STUDIO_WORKDIR` 设为新目录、`MODEL_BONES_TEST_MODEL` 设为副本 GLB、`ARP_ATTACHMENT_REFERENCE` 指向 `combined.json`。在 Studio 依次运行 `cargo test --locked -p model-core --lib audit_selected_plan -- --ignored --nocapture` 和 `cargo test --locked -p viewport-render --lib attachment_pose_readback -- --ignored --nocapture`。同工程串行以免争用工程锁。
- [x] 挂件动态对照。逐个沿用上述工程与 GLB，设置 `ARP_ATTACHMENT_MOTION=1` 和 `ARP_POSE_DUMP=<隔离工程>/motion-input.json`，运行 `cargo test --locked -p model-core --lib dump_saved_pose_input -- --ignored --nocapture`。后台 Blender `-b --factory-startup --python-exit-code 1 --python projects/studio/tools/arp_joint_motion.py -- <隔离工程> <新采样目录>`。将 `ARP_ATTACHMENT_MOTION` 改为新采样目录绝对路径，运行 `cargo test --locked -p viewport-render --lib attachment_native_motion -- --ignored --nocapture`。按对象名及静止坐标映射完整材质块，检查 24 帧各两种蒙皮。原版脚本仅在后台进程启用原生 `set_fingers`，无手指标注时应得到 30 骨，有完整手指标注时为 68 骨。
- [x] 挂件叠加脚趾、FK 和全局变换。沿用三组原版联合权重，加 `ARP_TRAJECTORY=1` 并分别设 `ARP_TOE_CHANNELS=1` 或 `ARP_FK_CHANNELS=1`。按 `motion-toe-trajectory`、`motion-fk-trajectory` 采样与回放，核对身体及 Auto 挂件全部运行时顶点，三组合计 144 帧通过。
- [x] 挂件连续 IK/FK。采样和回放都设 `ARP_FK_BLEND=1`、`ARP_FK_CHANNELS=1`、`ARP_TRAJECTORY=1`。三组 `motion-blend-trajectory` 各 32 帧通过两种蒙皮逐点回放，中间档核对 IK 控制点，0% 返回与 FK 恢复均纳入同一序列。
- [x] 挂件混合档叠加脚掌和脚趾。沿用连续 IK/FK 的开关，再设 `ARP_BLEND_FOOT=1`。三组 `motion-blend-foot` 各 16 帧通过；离开 100% FK 后先切 IK 再编辑 IK 通道，保持面板行为。
- [x] 挂件混合档修改 FK 长度及脚趾。上组采样与回放同时追加 `ARP_BLEND_EDIT_FK=1`，覆盖 50% 编辑、75% 独立归零和 IK/FK 往返，三组 `motion-blend-fk-edit` 各 16 帧通过。原版挂件相对基线确有变形，原阈值不变。
- [x] 左手 75% 和左脚 50% 交替操作。原版 `arp_joint_motion.py` 及 Studio `attachment_native_motion` 均只开启 `ARP_ALTERNATE_IK=1`，三组 `motion-alternate-ik` 各 8 帧同时对照目标、通道和全顶点。实窗取证继续沿用已有待办。

- [x] ARP-10 长度与自动拉伸双滑块。用 Blender `-b --factory-startup --python-exit-code 1 --python projects/studio/tools/arp_stretch_channels.py -- <同源 dump.json> <新 channels.json>`。沿用下文 `arp_full_body_replay` 的 SHARP 8 与 `arp10-blend` 239 帧参数，增设 `ARP_STRETCH_CAPTURE` 指向新文件，查 `ARP stretch: 44 frames x 68 bones, mismatches []` 和整套回放结果。两次单独切换的窗口截图见 `arp10-ik-panel-r4/repeat.png` 及 `reset.png`。
- [ ] ARP-10 首次窗口切换复查。`arp10-ik-panel-r4/panel.png` 左手选中，跨进程重新激活窗口后 `length.png` 左脚选中。自动化使用最小化、还原和 PostMessage，连续同批操作未复现。后续独立核查焦点与真实指针事件，不据此判定滑块串值。

- [ ] ARP-10 指针落点复核。`workspace/tests/arp10-ik-panel-r3` 的 Petite 左手窗口消息 (895,525) → (1010,490)，控制框约 (1099,556)，左脚 (816,748) → (925,771) 后框约 (1097,556)。两次均用 PostMessage，未同步物理鼠标。需区分消息注入、DPI 与实际鼠标取点，检查 `apply_pose_modal_at` 与 `world_per_px`。保留切档及复位验收，单独验证指针跟随。
  - 已补 Petite 左手真实物理横拖及 75/0/100% 保持目标，`arp-ik-reach-live-r2/pixel-check.log` 显示控制柄精确移动 234 px、Alt+G 恢复。`arp-ik-foot-reach-menu/foot-pixels.log` 补纯 IK 左脚实体竖拖 178 px，切 50/0/100% 保持目标，Alt+G 恢复。手脚档位往返两次前台守卫中止，另记待验。

- [ ] ARP-10 手脚 IK 自动拉伸面板交互验收。隔离 Petite 副本切至姿态模式，展开姿态抽屉，左手逐档切换再设为 75%，左脚设为 50%，回到左手检查独立记忆。拖到臂长以外切换 75% / 0% / 100%，比对控制框和腕部，再复位全部。位置与旋转独立重置用 `arp_stretch_on_loaded_character` 复核。`workspace/tests/arp10-ik-panel-r2` 的 `steps.png` 与 `drag.png` 为修复控制框前截图。该副本 `skin/body-binding.json` 的 selected 为空，未绑定衣袖随动不在本例验收范围内。
- 原版核对使用 Blender MCP 读取 `arp10-blend` 的 `poses.json`，比 `c_hand_ik`、`c_foot_ik` 与 `hand`、`foot` 各自的矩阵平移，控制器与变形骨须分开对照。双角色复测目录 `workspace/tests/arp10-replay-r2`。生成新 DQ 输入时只设 `ARP_DQ_CAPTURE` 和 `ARP_DQ_AXES` 并保留 native，运行 GPU 测试时再设置 `ARP_VOLUME_DIR`，同时写入会报文件已存在。首次失败保留在 `arp10-ik-panel-r1`。
- 复杂差异先登记同源输入、复现步骤、峰值、影响与后续项，保持原阈值。混合 SHARP 7 两端失败、断网隔离退出 5 及历史 HEAT_MAP 超差按原记录单列。未经验证不改判。

## ARP-10 三轴自动拉伸和联合空权重复验（2026-12-31）

沿用 `workspace/tests/arp05-joint` 两角色的 dump 和 SHARP 8 权重。在空目录中使用 `ARP_IK_GRID=1`、`ARP_NATIVE_LBS` 调用 `projects/studio/tools/arp_pose_dependencies.py`，保持体积另开目录设置 `ARP_NATIVE_DQ=1`。采样文件同级放同源 dump.json。按下文独立绑定流程执行 `arp_full_body_replay` 和 `arp_volume_gpu_sequence`，后者也设 `ARP_IK_GRID=1`。逐项核验 16 骨轴锁定、角度限位开关、64 组模式、全部 239 帧。旧 191 帧另跑。证据在 `workspace/tests/arp10-ik3d` 各角色的 `axes-check.log`、`legacy-check.log`、`scaled/grid.log`、`scaled/gpu.log`。239 帧的 points.bin 在三个计数后另写 f32 模型缩放，使用 `scaled` 子目录。先验证 world 为均匀缩放，再对原版与 CPU、GPU 的缩放后顶点逐一检查 <0.1 mm。旧 17、191 帧格式不变。

混合方案先比对模型字节及除分辨率外的选择项，再用 `dump_bind_input` 采集输入。Blender 后台运行 `arp_petite_compare.py -- <新隔离目录> <插件目录> PSEUDO_VOXELS`，核对 `mixed7-check/binding-result.json` 与 `combined.json`。空行全覆盖时保留脚本失败及 Rust 的未确认状态，不得记为绑定成功。

骨热分段诊断时，Blender 设 `ARP_PROXY_BEFORE_HEAT=1`，Studio 测试将同名变量设为新输出目录，并另设 `ARP_VOXEL_DUMP` 绕开权重缓存。用 `arp_proxy_heat_audit.py <原版前> <原版后> <Studio 代理> <Studio 矩阵行>` 检查同一代理及无热源块。原版 19,412 个代理行在骨热后已全空，Studio 16 和 8 顶点块无热源，继续保留失败判定。

原版连通块 A/B 另设 `ARP_PROXY_ISLAND_AB=1`，只在后台诊断副本各自重新运行 `ARMATURE_AUTO`。核对 `proxy-island-ab.json` 后仍以原输入的失败退出为准。`island-ab-r2` 证明 8 点块触发原版全局失败，16 点块仍不产生权重。

## ARP-10 上臂与自动拉伸复验（2026-12-31）

`ARP_TRACE_DEPTH=1` 配合 `arp_real_sample_compare.py` 采集 Smart 射线边界，`ARP_TRACE_ROLL=1` 配合 `arp_pose_dependencies.py` 与 Rust 测试对照两次对齐点积。`repeated_x_alignment_matches_blender_edit_bone` 和 `stretch_realigns_the_nostr_tip_before_solving` 固定原版回归。`arp_full_body_replay` 指定 `ARP_NATIVE_FRAMES` 后同步核对模型与局部空间。原生 LBS 与 DQS 回放应分别使用对应修改器输出，轴与动作须重新采集。证据见 `workspace/tests/arp10-hand10`。

## ARP-10 同次检测对照（2026-12-31）

开发机设置 `ARP_BLENDER` 为 Blender 可执行文件绝对路径，运行 `python projects/studio/tools/arp_offline_check.py --studio --paired`。独立 Rust 测试用 `ARP_CAPTURE_PAIR=1` 在新测试目录保存同一次检测的 `sharp-input.json`、`sharp-actual.json` 和代理。退出后才由开发脚本调用 Blender 生成 `paired.json`，再分别运行 `compare_captured_sharp` 和 `sharp_proxy_heat_reference`。原始和归一化误差均须 ≤1e-5，组序和成员完全一致。`ARP_REFERENCE_DIR` 仍可额外检查旧参考，失败保留。单独的 CLI rig.json 来自另一轮检测，不能直接当作同源输入。此流程不证明已断网。

## 2026-12-31 · ARP 独立绑定逐帧对照

`workspace/tests/arp05-joint` 中两套输入分别取自 `arp-audit-1229/dump.json` 和 `petite-reopen-1230/pose-dq/dump.json`。原版后台先用 `projects/studio/tools/arp_detect_sharp_reference.py` 生成 SHARP 8 权重。再用 `arp_pose_dependencies.py`，`ARP_NATIVE_LBS` 指向原版权重，输出至独立目录的 poses.json，旁边放同源 dump.json。保持体积另开空目录并加 `ARP_NATIVE_DQ=1`。不要与重新检测得到的不同标记混用。

按原隔离工程及模型运行 `arp_full_body_replay`，设 `ARP_REPLAY_SHARP8` 为原版权重、`ARP_POSE_CAPTURE` 为同源 poses.json。LBS 用 `ARP_NATIVE_FRAMES` 指向 native 子目录。保持体积另用 `ARP_DQ_CAPTURE` 指向含 native 的新目录，同时设 `ARP_DQ_AXES` 为该目录下尚不存在的 axes.bin，随后 `ARP_VOLUME_DIR` 指向该目录，`ARP_DQ_FULL=1` 运行 `arp_volume_gpu_sequence`。比较四槽与扩展行，保留原测试的局部空间阈值及独立的模型空间读数。17 帧旧夹具现在也需 axes.bin，重新采样自动生成。复测旧数据请用 `workspace/tests/arp05-joint` 下各角色 `short` 副本，按旧 weights.json 骨名重排同源 Rust 轴。

## 2026-12-31 · Stage P6 R2+A63-3 复验通过、P6 放行与 P7 派工

**Stage P6 R2+A63-3 复验通过、P6 放行与 P7 派工**　Stage 进入 P7 R1（现实时间与集成）。派工内容：A71 采样宿主本地时间与时区并与镜头单调时钟分离，注入午夜前后、时区变化、系统时间回拨、休眠恢复，镜头不倒退且不产生无效矩阵；A72 固定机位清晨/正午/黄昏/夜间四张图与参数表，验证午夜连续，关闭自动后时间变化不改变手动灯光，真实界面可用；A73 保存后更换测试时钟重开保留作者设置，运行模式取当前时间且旧固定时刻不恢复，开发固定时刻可复现且不带入运行；复验 A44 与 A52。首版使用非天文连续日周期演示预设 `demo_cycle`，默认手动，自动为独立开关；兼容边界只增加可选环境字段 `daylight`，缺省旧场景保持手动原效果且不改旧字段语义，不持久化固定或现实采样时刻，不覆盖手动灯参数。写域限 `projects/stage/`（含 tests/docs/.ai/报告/交接）与根 STATUS/TODO 同步；证据只用全新 `workspace/tests/stage/P7/`；脚本只放 `projects/stage/tools/`；不新增运行时依赖、不覆盖旧证据、不建分支/改 git 索引/清理 target；超出写域或需求先报总控。交付报告、交接、VALIDATION/ROUTER/modules 与 07 日志齐备后停在 P7 评审点待复验，不进入 P8。其他线现状不变。

## 2026-12-31 · Stage P5 R1 复验通过、P5 放行与 P6 派工

**Stage P5 R1 复验通过、P5 放行与 P6 派工**　Stage 进入 P6 R1（摆放可信，镜头避障）。派工内容：P6.1 世界包围盒粗筛加目标几何/明确组合碰撞体精查，变换后旧查询失效，A61 同时检查桌面、桌腿与空桌下，桌下射线不命中虚构实体盒；P6.2 放置时排除正在移动物体及子树，沿落下方向取最近有效支撑面，按变换后底部求位移并回父空间，无命中不改已确认位置，A62 检查旋转缩放物体、桌边、桌下、隐藏物体、撤销和重开，记录杯底与桌面有符号距离；P6.3 镜头路径考虑近裁面占用和薄墙并检查连续路径，不只测起终点，受阻采用可验证安全路径或明确切镜，终点无效保留最后可用机位并提示，A63 对照直通、薄墙、拐角及无效终点的序列帧和路径查询结果。写域限 `projects/stage/`（含 tests/docs/.ai/报告/交接）与根 STATUS/TODO 同步；证据只用全新 `workspace/tests/stage/P6/`；脚本只放 `projects/stage/tools/`；不新增运行时依赖、不覆盖旧证据、不建分支/改 git 索引/清理 target，保留显式父子关系不自动绑定，不实现角色、寻路或完整刚体，不实现绕行寻路。交付报告、交接、VALIDATION/ROUTER/modules 与 07 日志齐备后停在 P6 评审点待复验，不进入 P7。其他线现状不变。

## 2026-12-31 · Stage P4 R2 复验通过、P4 放行与 P5 派工

**Stage P4 R2 复验通过、P4 放行与 P5 派工**　Stage 进入 P5 R1（观看者控制镜头）。派工内容：P5.1 自由飞行/轨道/固定/目标观察，三处机位与默认机位创建/编辑/删除/保存，FOV∈(0,180)/near>0/far>near 校验，A51 空进程重开后投影/视图矩阵对照与目标丢失保留最后有效姿态并提示；P5.2 以当前实际姿态插值位置和 FOV、旋转四元数最短弧，中途换机位以当前插值结果为起点，零时长直切，A52 提交 0/25/50/75/100% 帧与数值并验证端点、跨 ±180°、中断及不同帧率等时刻一致；P5.3 窗口比例与输出画幅分离，验证 16:9/9:16、缩放、最小化恢复，A53 圆形不拉伸、运行模式可观察且不覆盖作者配置或默认机位，回归 A21、A34，无遮挡路径/穿墙归 P6。写域限 `projects/stage/`（含 tests/docs/.ai/报告/交接）与根 STATUS/TODO 同步；证据只用全新 `workspace/tests/stage/P5/`；脚本只放 `projects/stage/tools/`；不新增运行时依赖、不覆盖旧证据；交付报告、交接、VALIDATION/ROUTER/modules 与 07 日志齐备后停在 P5 评审点待复验，不进入 P6。其他线现状不变。

## 2026-12-31 · Stage P4 R1 复验退回与 P4 R2 局部整改

**Stage P3 R5 通过保留，P4 整改中**　总控保留 P4 R1 已验收部分，退回三项局部整改：P4-R1-01 两轮界面布置与灯光改动保存退出重开（最终二进制、新目录可复建种子、保留初始副本与事先确定摘要、内容断言不放宽）；P4-R1-02 保存回读校验修正（优先 serde_json 现版本 `float_roundtrip` 恢复严格比较并核实兼容，否则可靠限制真实 ULP，补零附近与重复保存回归）；P4-R1-03 补齐缺图默认、线性通道、手性、灯光单位与衰减、实际偏移设置与接触漏光具体位置观察，明确拾取与可见性差异。执行方停在 P4 评审点，不进入 P5；其他线现状不变。

## 2026-12-31 · Stage P3 R5 复验通过、P3 放行与 P4 派工

**P3 R5 复验通过**　总控独立复跑全量测试 250 passed / 0 failed / 0 ignored，stable fmt、`cargo check --workspace --all-targets --locked` 与 `git diff --check` 通过；R5 另存新根按资产身份重算引用、跨根无法表达时拒绝且不切换当前文档，正例重开两资产零缺失，R2 完整 A34 两对同机位图无差异；`ai-index check` 外部目录违规单列。P3 放行，进入 P4。

**P4 派工**　执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)、[01 协作规则](蓝图/Stage/01-协作规则.md)、[02 架构与数据](蓝图/Stage/02-架构与数据.md)、[05 画面与空间](蓝图/Stage/05-P4-P6.md) 中 P4 与 [07 验收与交接](蓝图/Stage/07-验收与交接.md)。写域为 `projects/stage/` 的 render、asset、environment 及对应灯光面板、场景描述、storage、入口装配、必要测试工具与交接导航；允许向后兼容的 v1 `lights`/`environment` 扩展，保持旧文件及原机位语义，字段单位、默认值与验证写清。先保留 P1 原始画面基准，固定机位、分辨率、时间、曝光与采样，每次只改一项。须完成：A41 同网格金属、布料粗糙度、法线方向、自发光的固定镜头离屏对照与通道、颜色空间说明；A42 玻璃前后遮挡、镂空叶片、双面背面、斜边抗锯齿及拾取验证，说明透明排序限制；A43 方向光、点光、聚光可分别控制，逐灯开关和阴影对照覆盖桌腿、杯底和墙角，记录偏移、漏光和支持范围；A44 HDRI 背景与照明独立、IBL 漫反射和镜面、曝光色调映射、粗糙度阶梯与环境旋转对照，灯光环境保存后重跑 A31 与 A34 两轮独立进程重开；按 07 记录既有 250 项与新增回归、实际结果和未测范围，提交交付报告并停在 P4 评审点，不进入 P5。资料及证据按规范隔离到 `workspace/tests/stage/P4/` 新目录，样本记录来源许可。冻结契约冲突、额外依赖或跨域需求按 01、07 提请总控；使用现有主目录，不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`、不覆盖旧证据，不改 Studio、蓝图、规范或其他线。

## 2026-12-31 · Stage P3 R4 复验退回与 P3 R5 派工

**P3 R5 派工**　P3 R4 复验中 243 passed / 0 failed / 0 ignored 与五组预检拒写覆盖接受、P3-R1-01-c 关闭，但 A31/A32 发现真实缺陷退回局部整改，停在 P3 评审点，不进入 P4。执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)、[P3 场景保存](蓝图/Stage/04-P2-P3.md)、[02 场景文件基线](蓝图/Stage/02-架构与数据.md) 与 [07 验收与交接](蓝图/Stage/07-验收与交接.md)。退回问题：打开场景资产在 `persist::build_document` 无条件沿用旧 `relative_path`，另存到新根（R4 样例 `workspace/tests/stage/P3/r4-run01/after/headless-normal-save-as/other/a.json` 写 `assets/chair.glb`/`assets/table.glb`，实际两文件只在 `project/assets`）后新进程重开丢资源（缺失占位）或误用同名不同资产。整改要求：先以独立进程只读重开该样例确认；已加载资产在新根下能用合法相对路径表达时按资产身份重算，无法表达时写入前明确拒绝且不切换当前文档；不自动复制资产、不放宽越界限制；保留缺失占位与整工程移动语义；正常另存正例选同目录新文件或能覆盖源资产的合法新根，并重开检查资源非占位、路径对应原资产、对象变换一致；补同级空目录与同名不同资产反例；同步修正 R4 把跨根写出当正常另存的测试与报告，保留 `workspace/tests/stage/P3/r4-run01/` 原始记录和五组预检拒写覆盖；回归 UI、无头、另存后继续保存和原地重复保存。须以当前 R4 二进制在隔离副本用新建合成样本实测修复前反例，新增回归测试修复前失败、修复后通过，按 07 记录退出码、比较口径、自动检查与未测项。证据只写全新目录 `workspace/tests/stage/P3/r5-run01/`（`before/`、`after/`、`check07/`），旧证据不覆盖；测试运行目录在 `workspace/tests/stage/P3/unit` 独占子目录并只清理自己；失败注入只对副本。写域限原写域 `projects/stage` 的存储路径、持久化桥接、测试、验证工具、导航、报告与交接；依赖仍只既有 serde 1.0.230（derive）与 serde_json 1.0.157，不新增其他依赖；不动 Studio、蓝图、规范与其他开发线；不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`。更新交付报告、交接、VALIDATION 与模块地图；根状态与计划仅追加本次退回与派工，不写本轮结论。

## 2026-12-31 · Stage P3 R3 复验退回与 P3 R4 派工

**P3 R4 派工**　P3 R3 复验中 P3-R1-01-c 缺失败证据退回局部整改，停在 P3 评审点，不进入 P4。执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)、[P3 场景保存](蓝图/Stage/04-P2-P3.md)、[02 场景文件基线](蓝图/Stage/02-架构与数据.md) 与 [07 验收与交接](蓝图/Stage/07-验收与交接.md)。退回要点：先实测核心脚本 `open project/scene.json → set chair-a=-1.2,0,0,0,1,1,1 → save other/a.json → save → open project/scene.json` 与界面预期失败后继续（`!save`/`!click file-save` 后继续 `save`/`open`）及无头路径是否漏保护当前文档 A；若漏保护须修根因，不能假定路径可解析等于保存成功，要安全覆盖保存失败后保留原文档或无文档分支，不能只加资产根特判；同时保留正常另存、重复原地保存与既往证据。须用当前 R3 二进制在隔离副本以新建合成样本实测修复前反例，新增回归测试修复前失败、修复后通过，并提供修复后 UI 与无头命令对照和正向对照；按 07 记录退出码、固定比较口径、自动检查与未测项。证据只写全新目录 `workspace/tests/stage/P3/r4-run01/`（`before/`、`after/`、`check07/`），旧 `r3-run01`、`r2-run01`、`r1-run01` 与 P0/P1/P2 证据不覆盖；测试运行目录在 `workspace/tests/stage/P3/unit` 独占子目录并只清理自己；失败注入只对副本。写域限原写域 `projects/stage` 的共享脚本预检、界面启动预检、测试、验证工具、导航、报告与交接；依赖仍只既有 serde 1.0.230（derive）与 serde_json 1.0.157，不新增其他依赖；不动 Studio、蓝图、规范与其他开发线；不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`。更新交付报告、交接、VALIDATION 与模块地图；根状态与计划仅追加本次退回与派工，不写本轮结论。
## 2026-12-31 · Stage P3 R2 复验退回与 P3 R3 派工

**P3 R3 派工**　P3 R2 复验中 P3-R1-02、03 接受，P3-R1-01 退回局部整改，停在 P3 评审点，不进入 P4。执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)、[P3 场景保存](蓝图/Stage/04-P2-P3.md)、[02 场景文件基线](蓝图/Stage/02-架构与数据.md) 与 [07 验收与交接](蓝图/Stage/07-验收与交接.md)。退回问题三项：一、已有文档时界面 `click file-save` 必须按当前文档原地保存纳入共享 `ScriptIo` 预检，点击保存后脚本重新 `open` 同名场景必须在写入前拒绝；二、原地保存豁免只对首次原地保存之前登记的成功打开当前文档本体生效，同路径第二次保存不得追溯豁免后续同名 `open` 输入，重复原地保存仍须通过；三、保存目标父目录缺失时 `NotFound` 不得视为可更新文档，失败首次保存不得把目标记为当前文档，后续保存或点击不得绕过脚本/资产/证据输出冲突（含 `steps.json`）。各项须以当前 R2 二进制在隔离副本实测修复前反例，新增回归测试修复前失败、修复后通过，并提供修复后 UI 点击/无头命令对照与正向对照；按 07 记录退出码、固定比较口径、自动检查与未测项。证据只写全新目录 `workspace/tests/stage/P3/r3-run01/`（`before/`、`after/`、`check07/`），旧 `r2-run01`、`r1-run01` 与 P0/P1/P2 证据不覆盖；单测运行目录在 `workspace/tests/stage/P3/unit` 独占子目录并只清理自己；失败注入只对副本。写域限原写域 `projects/stage` 的共享脚本预检、界面启动预检、测试、验证工具、导航、报告与交接；依赖仍只既有 serde 1.0.230（derive）与 serde_json 1.0.157，不新增其他依赖；不动 Studio、蓝图、规范与其他开发线；不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`。更新交付报告、交接、VALIDATION 与模块地图；根状态与计划仅追加本次退回与派工，不写本轮结论。
## 2026-12-31 · Stage P3 R1 复验退回与 P3 R2 派工

**P3 R2 派工**　P3 R1 复验退回局部整改，停在 P3 评审点，不进入 P4。执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)、[P3 场景保存](蓝图/Stage/04-P2-P3.md)、[02 场景文件基线](蓝图/Stage/02-架构与数据.md) 与 [07 验收与交接](蓝图/Stage/07-验收与交接.md)。P3-R1-01：`session_run` 与脚本 I/O 预检仅豁免成功打开的当前文档原地保存；保存保护目标磁盘已有未知版本（不支持版本、损坏或未知目标不得被覆盖）；界面脚本 open/relink/save 与无文档首次保存路径保护脚本、资产主文件/声明外部 buffer 与贴图、报告和界面证据输出。P3-R1-02：`validate_author` 校验 cameras ID 唯一与 `default_camera` 引用闭合；打开场景按有效默认机位恢复视角与 FOV，仅无默认机位才 `frame_bounds`；错误引用给出诊断且不替换现有会话；修正报告中将 R1 cycle3 取景误称为默认机位的表述，重新用同机位与自由临时镜头对照证据验证 A34。P3-R1-03：新建无文档场景的界面首次保存路径及真实点击操作、磁盘与新进程重开证据。各项须提供修复前反例与修复后回归/保护证据（脚本、资产外部资源与证据输出均不得覆盖；与后续输入同名目标不得创建或覆盖）；按 07 记录退出码、固定比较口径、自动检查、目视结论与未测项，不看完结果放宽判据。证据只写全新目录 `workspace/tests/stage/P3/r2-run01/`，旧 `r1-run01` 与 P0/P1/P2 证据不覆盖；单测运行目录在 `workspace/tests/stage/P3/unit` 独占子目录并只清理自己；失败注入只对副本。写域为 `projects/stage` 的 storage/、资产定位、编辑器打开/保存/重关联命令、必要入口装配、测试、验证工具、导航与交接报告；依赖仍只既有 serde 1.0.230（derive）与 serde_json 1.0.157，不新增其他依赖；不动 Studio、蓝图、规范与其他开发线；不建分支/worktree、不改 git 索引、不提交推送、不改 `.gitignore`、不清理 `target/`。更新交付报告、交接、VALIDATION 与模块地图；根状态与计划仅追加本次退回与派工，不写本轮结论。

## 2026-12-31 · 检测直连 SHARP 8 完整权重对照

- 在 `workspace/tests` 的独立副本运行 `arp_offline_check.py --studio` 生成 `rig-<模型名>/rig.json`。开发期 Blender 后台按 `-b --factory-startup --python-exit-code 1 -P projects/studio/tools/arp_detect_sharp_reference.py -- <rig.json> <独立目录>/<模型名>.json` 重建原版骨架及绑定。使用性能核，保持 MediaPipe 手指标记为共同输入。输出路径必须未占用。
- 设置 `ARP_REFERENCE_DIR` 为上述独立目录再运行 `arp_offline_check.py --studio`。复核两次 mesh、manual_markers、settings 相同，严格比较 68 组顺序、成员存在性和每顶点全部原始、归一化权重（均 ≤1e-5）。测试输出见 `rig-*-offline_detect_to_skin.log`。
- 定位代理阶段时 `ARP_SHARP_STAGES` 指向采样 JSON，运行 Studio 二进制测试 `sharp_proxy_heat_reference -- --ignored --nocapture`，使用同名 `.bones.json`、`.mesh.json`、`.tris.json`、`.heat.json`。该诊断不替代检测直连验收。

## 2026-12-31 · ARP 参数与独立库验证

- 本地 `projects/studio/tools/arp_vertex_selection_probe.py` 分别加 `--sharp` 与 `--voxel`，采集三组掩码后用 `check_voxel_masks` 对照。多对象探针追加 `--transform --sharp` 校验非活动对象世界坐标。离线工具加 `--studio` 使用隔离资源验证命令行与 `offline_detect_to_skin`，`arp_real_sample_compare.py` 只读同输入对照，不执行含面部写回或导出的命令。
- 后台运行 `projects/studio/tools/arp_multi_bind_probe.py`，分别使用 `--sharp`、`--voxel` 加隔离输出目录。用 `multi_sharp_matches_blender_transfer_order`、`multi_voxel_matches_blender_transfer_order` 比较对象流程与打包前的权重、组序和代理点数。另核对对象父级与活动对象。
- `projects/studio/tools/arp_decimate_probe.py` 默认、`--regular` 和 `--large` 分别采集扰动、规则和大网格。设置 `ARP_DECIMATE_LARGE` 后显式执行忽略项 `large_decimate_matches_blender`。
- `python projects/studio/tools/arp_offline_check.py` 在 `workspace/tests` 新建副本，仅向 Rust 测试进程开放系统 PATH。设置 `ARP_OPENVDB_ROOT` 时随程序复制 OpenVDB 和 TBB 三个 DLL。区分 nren7 失败保护和成功绑定。撤选按最初无方案时的双手状态恢复深度，逐项比较四槽与完整权重。

Blender 后台使用 `arp_pipeline_fixture.py -- --reduced-digits <隔离目录>`、`arp_spine_switch_probe.py -- <隔离目录>`、`arp_multi_bind_probe.py -- <隔离目录>`。重放 `legacy_digits_match_blender_pipeline`、`spine_switch_matches_blender`、`multi_heat_matches_blender_view_layer_order`，核对六组手指、五步脊柱和 skin_body → z_outer → a_inner。原版多对象顺序取自 `auto_rig.py:13957`。用 `arp_twist_switch_probe.py -- <隔离目录>` 生成左右臂腿四轮独立切换夹具，执行 `twist_switch_matches_blender`。

`arp_vdb_probe.py -- --sharp <隔离目录>` 采集深度 8。`ARP_SHARP_TOPOLOGY` 指向 sharp-topology.json 后单独执行 `sharp_topology_matches_blender -- --ignored`。`sharp_reference_sources` 仅用于诊断。独立验收用 `sharp_high_binding_matches_blender`。测试子进程分别限定逻辑核 0、2、10、12、16、18，六次峰差 1.013279e-6。原版分核采样在 `workspace/tests/arp-goal-1231-0226/blender-core-{0,18}`，核对 sharp-bones、sharp-topology、sharp-14594 和 sharp-high-bind。双库命令 `cargo test --locked --offline --manifest-path projects/studio/Cargo.toml -p model-core -p viewport-render --lib`，另执行 `cargo check --locked --offline --manifest-path projects/studio/Cargo.toml --workspace --all-targets`。

`arp_toe_pipeline_probe.py` 在输出目录参数前加 `--matrix`，独立目录采集四组脚趾组合。`arp_group_update_probe.py` 采集姿态骨世界坐标、显式零成员和组顺序，重放 `group_updates_match_blender`。`arp_vdb_probe.py` 分别加 `--large` 与 `--high-bind`，前者用 ARP_VDB_LARGE 指向 vdb-large.json，执行 `merge_matches_blender -- --ignored` 对照五轮计数、33768 个坐标和 55112 个面。后者走 `voxel_binding_matches_blender` 第二例，对照七轮合并后 35166 个代理点、53446 个面及原网格全部权重。

`projects/studio/tools/` 下 `arp_neck_switch_probe.py`、`arp_toe_switch_probe.py`、`arp_toe_pipeline_probe.py` 对照颈部连续切换、脚趾开关和整套生成。用 Blender 后台 `--factory-startup --python-exit-code 1 -P` 分别执行 `arp_vertex_selection_probe.py`、`arp_vdb_probe.py`，末尾 `--` 后给 `workspace/tests/arp-goal-1231-0226` 绝对路径。组合选区 160 面等于阈值，84 个顶点。独立 VOXEL 合成身体保留全部 67 组，权重最大差 1.2665987e-7。

开发依赖来自官方 blender 和 lib-windows_x64 的 v5.2.3 标签，提交分别为 e13b728c6880 和 60d6e96b9175。设置 ARP_OPENVDB_ROOT 为隔离目录下 blender-libs 绝对路径，PATH 加入其 openvdb/bin 和 tbb/bin，ARP_VDB_CAPTURE 指向隔离目录下 vdb.json。以 `cargo test --locked --offline --manifest-path projects/studio/Cargo.toml -p model-core --lib` 分别追加 `voxel_matches_blender -- --ignored --nocapture`、`voxel_binding_matches_blender -- --nocapture`。核对执行数为 1，禁止将未启用后端时的 0 项当作通过。

## 2026-12-31 · ARP-02 至 07 默认动作与绑定

沿用下节两套输入，完整验收使用 `arp_full_body_replay`。对两份 dq1231 分别设 ARP_VOLUME_DIR 并运行 viewport-render 的 `arp_volume_sequence` 和 `arp_volume_gpu_sequence`。P0 测试中不得以部分输入回放代替完整测试。

`workspace/tests/arp-goal-1231-0226` 为 nren 输入，reference 为原版端点与 Roll 对照，petite 为第二模型。用 `dump_bind_input`、Blender 后台 `arp_bind_timing.py` 和 `arp_binding_motion_compare.py` 对照归一化完整权重、位置重复点、17 帧复合和 22 帧手指。原版和 Studio 共用动作矩阵隔离权重影响。Sharp 7 混合衣鞋失败后仅对测试草稿另设 Sharp 6 复验。保留 3.7 原结论。

## 2026-12-31 · ARP-01 / 02 自算轴回放

在 workspace/tests 下分别用 petite-reopen-1230 的 Petite-01-game.glb、pose-dq/poses.json 与 arp-audit-1229 的 nren-12_preview.glb、pose-sequence.json。每组设置 MODEL_BONES_STUDIO_WORKDIR、MODEL_BONES_TEST_MODEL 和 ARP_POSE_CAPTURE，不设 ARP_VOLUME_DIR，运行 `cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib arp_ik_vertex_replay -- --ignored --nocapture`。两组 17 帧序列顶点最大差依次 0.001368、0.052865 mm，24 帧切换为 0.001730、0.067530 mm。下一轮逐项核查控制器与原版采样覆盖及最差帧。

## 2026-12-31 · 袖片择优复现

在 validator-abc 隔离工程依次对 A、B、C 运行 petite_strategies，设置 STUDIO_REGION_EXPORT=1，C 另开 STUDIO_TEST_INPAINT=1 同时生成 D。清除两个实验变量后，仅在 A 设置 STUDIO_REGION_SELECT=1 重跑。核对指纹、八圈渐变边界及独立历史动作。实验严重压缩统计边长缩至 1/4 或面积缩至 1/6，面板阈值未改。后续补充边界逐面退化检查和多区域验证。

## 2026-12-31 · 衣物补全隔离回归

沿用 ABC 的 A 组固定矩阵和面集合。工作目录指向 validator-abc/C，设置 STUDIO_TEST_INPAINT=1 跑 petite_strategies 忽略测试，同进程先 C 后 D。需本地 projects/studio/tools/validator_inpaint.py 及 validator-abc/deps 的 NumPy、SciPy、libigl。后续定位短裤负值、上衣新增报警，扩展穿插深度和跨模型复核。

## 2026-12-31 ARP 单指牵连复核

- [x] 新骨架双角色 CPU/GPU 保持体积复验，局部手部绑定与默认权重单指动作对照。
- [ ] 检查 nren 无名指弯曲时左右小指附近的导出采样点 45572 / 28435，核对网格连通和实际归属，再评估峰值回退。补指根、末节、掌侧及握拳变形检查。实验继续关闭。

## 2026-12-31 ARP 两次对轴复验

用 `ARP_TRACE_ROLL` 对照原版模板、首次匹配和编辑骨重算。双面最近射线与统一逆缩放恢复 Petite 肩肘腕输入，模板 `arm_ref.l` 原值为 0.3444432318210602，七位小数快照损失一个浮点刻度。`aligned_x_roll` 保留单精度乘积、双精度累加与逐次单精度写回。`arp_ik_vertex_replay` 两角色均通过。接下来核对 nren 左手余量及更新后保持体积路径。

## 2026-12-31 ARP 左肘静止轴复核

使用同一份 Petite 输入分别运行 `arp_reference_axes_replay` 与 `arp_ik_vertex_replay`，对比左手组最大误差 0.001034 与 0.103935 mm。下一步从参考骨头尾坐标开始，逐步对照 Blender 的切线 Roll、轴矩阵及 `align_bone_x_axis` 两次方向评分。单换双精度累加会引入 nren 和导出夹具回归，已撤回。复测须包括两个角色、骨架生成与导出。

## 2026-12-31 · Stage P2 R3 复验与 P3 派工

**P2 R3 复验通过，放行 P3 A31–A34。** GPT 用 cargo +1.100.0 check/test --locked 复跑 203/0/0，stable fmt、diff/cached 通过；外部文件冲突拒写，ui-r3-final 蓝轴越界 156 到 0，拖动撤销与取消回到 14/1，证据 `workspace/tests/stage/P2/r3-run01/`；索引外部错误 Stage 0，Studio `--check` 与三份 artifacts 哈希未测。

**P3 R1 派工**　执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)。按 [P3 场景保存](蓝图/Stage/04-P2-P3.md) 与 [02 场景文件基线](蓝图/Stage/02-架构与数据.md) 执行 A31–A34（P3.1–P3.4），停在 P3 评审点，不进入 P4。写域为 `projects/stage` 的 `storage/`、资产定位、编辑器打开/保存/重新关联命令、必要入口装配、测试、验证工具、导航和交接报告；允许新增直接依赖 `serde = "1.0.230"`（derive）与 `serde_json = "1.0.157"`，未新增其他依赖。证据写入全新目录 `workspace/tests/stage/P3/r1-run01/`，单测在 `workspace/tests/stage/P3/unit` 独占子目录，失败注入只针对测试副本，不覆盖真实工程、源模型和旧证据。A31 双椅 v1 往返，ID、父子、顺序、引用、显隐、锁定逐项相等，矩阵按逐元素容差 ≤1e-5；A32 工程路径相对化，移动整份测试工程后换工作目录仍可打开，缺失主资产生成占位并可重新关联（保留位置与 ID），绝对越界、链接越界和损坏输入给出诊断；A33 记录原文件前后摘要与内存快照，模拟写失败/替换失败、非法版本、循环父级、未知资产 ID，失败不破坏已有内容，运行模式调用保存也被拒；A34 从 UI 布置后保存、退出进程、从空进程重开并重复一次，提供两次加载摘要与同机位前后图，选择、历史和临时镜头不写入，复核同时检查磁盘文件和新进程结果。按 07 记录退出码、声明固定比较口径、给出自动检查与目视结论并明确未测项，不得看完结果放宽判据。更新报告、交接与导航；根状态与计划只追加总控已定事实与本次派工，不写本轮功能结论。保留 P1/P2 未提交改动与证据，不建分支、不动 git 索引、不提交推送、不清理 `target/`，不动 Studio 与其他开发线目录。

## 2026-12-31 · Stage P2 R2 总控复验退回与 P2 R3 派工

**P2 R3 派工**　GPT P2 R2 复验退回局部整改，P2 R3 仅修以下问题并回归，不进 P3。f714d53 工作区，GPT 用 cargo +1.100.0 check/test --locked 190/0/0，stable fmt、两项 diff check 通过，原 P2-R1-01..05 基本修复。新阻断 P2-R2-01：src/session_run.rs preflight 仅收集脚本、ImportAsset 主文件，遗漏 glTF 外部 buffer/图片，而 run 在脚本失败时也会 write_atomic 写报告。若 --report 指向外部 bin/贴图，会覆盖输入，违反 P1-R1-01。对齐 main.rs 的 declared_external_inputs 和文件身份预检，检查 UI 取证输出 steps.json 等是否有同类问题并保护。只用全新可丢弃样本复现，保留前后摘要，成功/失败、硬链接及正常报告回归。P2-R2-02：r2-run01/ui-final/step-28.png 蓝轴从视口左缘 x309 溢出绘到层级面板 x239，请将三轴叠加裁剪到视口，补同位置截图和边缘拾取验证。补跑 drag-real 验证实际拖动和取消，保留 UI 退出码。按07重跑、旧证据不覆盖。更新交接报告及 STATUS、TODO 仅追加本次退回与派工。此前写域及 Git 约束不变，停在 P2 评审点。

## 2026-12-31 · Stage P2 R1 总控退回与 P2 R2 派工

**P2 R2 派工**　总控退回 P2 R1，未放行 P3，按 P2 R2 处理。执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)。逐项修复 P2-R1-01 至 P2-R1-05：group 分组失败必须完全原子（矩阵、层级、选择、历史均不变，含多成员中途失败）；导入后 undo / redo 必须同步 session.assets 与 Scene，覆盖撤销、重做、换源重导入与重做分支废弃；duplicate 必须做锁定检查，禁止在锁定父级下通过复制子节点新增成员；数值输入只改被输入的分量，未改失焦不产生历史，0.1 度小角度可提交；补 A21 同批命令双模式与完整快照检查、实际 UI 事件派发层验证（可用框架事件测试，不操控用户桌面），确认截图步骤与断言吻合及进程退出码。各项提供修复前反例与修复后回归。重跑 07 通用检查含 cached diff 与 P0/P1 回归，明确 Stage 对应检查入口与 artifacts 缺口，不改 Studio。修正 P2 报告第 10 节危险整文件 checkout 口径（会抹掉 P1 未提交改动），写明按差异保留、不实际执行。总控裁定：固定版本 gpui-kit、语义轴色与固定尺寸本轮接受，快捷键保留非键盘入口。保留原样本与证据，写域和 Git 约束不变；根状态与计划仅追加总控 R1 退回及 R2 派工。停在 P2 评审点，不进入 P3。

## 2026-12-31 · Stage P1 R2 复验与 P2 派工

P1 R2 复验通过，放行 P2 A21–A24。GPT 复跑 `cargo test --manifest-path projects/stage/Cargo.toml --workspace --locked` 117/0/0。`workspace/tests/stage/P1/review0252/` 中 321x181 清屏退出 0；nested.png 与 nested.png/report.json 冲突退出 1 且无残留。A13 追加 another=同源椅子，第三实例移除后 5 逻辑 4 物理 8/8/4，与 review0113/base.png 差 0 像素；独立副本 9/9/5。索引检查退出 1 仅外部 2591 条，Stage 0，单列例外。无 GPU 未测，KayKit 限本地。

**P2 R1 派工**　执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)。按 [P2.1–P2.4](蓝图/Stage/04-P2-P3.md) 执行 A21–A24。写域为 `projects/stage` 的 editor、app、基础 spatial、必要场景命令与入口装配、测试、导航与报告，证据写入全新目录 `workspace/tests/stage/P2/`。允许为蓝图指定 UI 接入必要兼容依赖并记录版本与用途；跨项目依赖或冻结接口变动先报总控。禁止只隐藏按钮宣称权限完成，禁止用跳过或占位替代验收。保留 P0/P1 证据与既有测试，未测项明确。停在 P2 评审点，不进入 P3。

## 2026-12-31 · Stage P1 R1 总控复验与 P1 R2 整改单

对照 [P1 交付报告](projects/stage/docs/P1-交付报告.md)。基线 7f824f1 加未跟踪 Stage，P0 副本摘要一致。复验证据 `workspace/tests/stage/P1/review0113/`。按报告 A13 命令改用新目录，父绕 Y 90°、子平移 (1,2,0) 得世界 (1,2,-1)，空场景正常。4 个正例、3 个负例退出码符合预期。4 资产 5 实例，8 套顶点及索引缓冲，4 纹理。反序和损坏重载相对 base.png 均差 0 像素。椅 B 移至 (1.5,0,-1) 及移除分别差 25629、17568 像素，椅 A 位置不变。P0 全图 58101 像素一致。stable 格式、锁定构建、96/96 测试、差异检查通过。索引更新 27 文件 353 函数 453 符号，check 退出 1，validator-abc 2406、mesh-encoder-1230 185，Stage 无诊断。外部问题继续单列。

**只派 P1 R2**。写域为 Stage CLI、main、资产输入路径记录、场景 GPU 资源及统计、相关测试、导航和报告。先留起点副本，使用独立新测试目录，禁止覆盖真实输入、上轮证据或修改其他项目。不得进入 P2。

1. P1-R1-01（阻塞）`src/main.rs` 第 78、118、166 行及其他写入入口。仅用一次性副本复现，`--headless --size 320x180 --asset test=<副本.glb> --instance obj=test --output <副本.glb>` 退出 0，glTF 文件头变 PNG。另测 `--headless --size 32x18 --output overlap.png --report overlap.png` 退出 0，结果只有 JSON。所有写入前统一检查输出两两冲突及与输入的冲突，覆盖资产、重载、inspect、compare、外部 bin 和贴图。按实际文件身份及规范化路径处理等价写法和未创建的输出。冲突明确非零退出，任何原文件字节不变，不先写其他输出。补 CLI 成功和失败回归。
2. P1-R1-02 `src/render/scene_render.rs` 的 SceneResources::insert 每 ID 调用 upload_asset。基于 A13 追加 `--asset another=<同一 chair-a.glb> --instance third=another`，顶点和索引缓冲各从 8 增至 9，纹理从 4 增至 5，多占 4194304 字节。保持逻辑 ID 独立，对同一已解码资源复用 GPU 上传，分开报告逻辑引用和物理分配。相同文件两个 ID 应保持 8/8/4，移除一个后另一个可绘制。不同路径的独立副本不能按内容合并。补回归。
3. 修正报告摘要与第 10、11 节索引口径矛盾。删除授权如有请注明实际来源，本窗口未签发该批准。不动其他目录。复跑 A11–A14、P0、07 并交付 P1-R2 报告，附差异、退出码、图像及资源统计。KayKit 授权未核实前仅本地测试，不随交付对外分发。

## 2026-12-30 · Stage P0 R2 复验与 P1 派工

对照 [R2 报告](projects/stage/docs/P0-R2-交付报告.md) 和 [07](蓝图/Stage/07-验收与交接.md)。基线 `7f824f1` 加未跟踪 Stage，无法仅凭 Git 回溯 R1 全量差异。复验点按路径排序依次拼接 `projects/stage/` 下 Cargo.lock、Cargo.toml、rust-toolchain.toml、src/*.rs、src/render/*.rs 共 10 个文件原始字节，SHA-256 为 `3d69548cdb14e950bb6b792eb13fb873640b15cd31b5da3715b109f718e917bd`。

- R1-01 复跑原冲突命令，`workspace/tests/stage/P0/review2358/` 中预置 `.collision.png.tmp` 仍为 `review-only`，目标图 3×3 正常，无本次临时残留。独占冲突、并发、写失败、替换失败用例通过。测试辅助函数 `write_atomic_with_token` 建议收为模块私有，后续产品代码只调用 `write_atomic`。
- R1-02 核对单测根 `workspace/tests/stage/P0/unit`、独占建目录、仅清理登记文件与空目录，预占目录保护用例通过。R1-03 核对先检查再创建纹理，768/767 字节边界通过。真实 16384×16384 需求 1073741824 字节超过设备上限 268435456，退出 1，无输出。
- A01–A03 重查四个直接依赖。stable 格式替代、锁定构建、29/29 测试、Git 差异检查通过。按 P0.3 命令改用 `review2358/clear.png`，RTX 3050 Laptop Vulkan，独立解码全部 58101 像素一致。参数与路径错误分别返回 2、1。索引更新 7 文件 66 函数 85 符号。check 退出 1 的 185 行诊断均属 `workspace/tests/mesh-encoder-1230/`，总控单列外部问题，不授权清理或跳过下轮检查。无 GPU 环境未测。

**P1 派工**　执行 AI 兼本批集成人，先读 [Stage 入口](蓝图/Stage/README.md)，本条取代首次 P0 派工。仅按 [P1.1–P1.4](蓝图/Stage/03-P0-P1.md) 执行 A11–A14。允许写 Stage 的 scene、asset、render、基础 camera、lib/main/cli 接线、测试、相关导航与报告。集成人可为 gltf、glam 及必要图像解码 feature 调整本项目清单和锁文件，记录版本依据。先保存可回溯的本轮起点副本至独立测试目录，不覆盖已有工作。使用真实房间、桌子、杯子和两把同源椅子，提交资源计数、移动和移除对照、反转绘制顺序和损坏输入回归。复跑 P0 和 07。样本不全须列明，禁止改 Studio、提前做 P2 或清理他人数据。停在 P1 复核点。

## 2026-12-30 · Stage P0 R1 复验与 R2 整改单

基线 `7f824f1` 加当前未跟踪 Stage，入口见 [任务卡](蓝图/Stage/03-P0-P1.md)。按 [07](蓝图/Stage/07-验收与交接.md) 重跑。1.100.0 缺 rustfmt，替用 `cargo +stable fmt` 通过。锁定构建、19/19 测试、帮助和差异检查通过。按 P0.3 命令将输出改到 `workspace/tests/stage/P0/review2341/clear.png`，RTX 3050 Laptop Vulkan 每行 1536 → 1284 字节。Pillow 独立解码 321×181 全部 58101 像素为 RGBA(51,102,204,255)。零宽退出 2，目录和文件作为父路径退出 1。索引更新 7 文件 44 函数 62 符号，check 退出 1，本轮 185 行诊断均指向 `workspace/tests/mesh-encoder-1230/`，总控跟进，执行方不得修改该目录。

R2 只修以下 P0 项，写域限 `projects/stage/src/image_io.rs`、`projects/stage/src/render/offscreen.rs`、相关测试与 Stage 导航和报告。保留现有证据，使用 `workspace/tests/stage/P0/` 下全新运行目录。

1. R1-01，`write_atomic` 第 92–98 行。复现时在全新测试目录独占创建 `.collision.png.tmp` 写入 `review-only`，用 `--headless --size 3x3 --output <该目录>/collision.png`。退出 0 但原标记文件消失。改为同目录独占创建本次临时文件，失败只清理自己创建的文件。覆盖同名冲突、并发写、部分写入和替换失败，验证标记字节不变、旧目标在失败时不变、无本次半成品。
2. R1-02，`image_io.rs` 第 206–213 行。测试使用系统临时目录加 PID，结束直接递归删除。改用指定测试根下独占创建的运行目录，不复用或递归清理来源未确认的目录。验证预置同名目录内无关文件不变。
3. R1-03，`OffscreenTarget::create` 第 116–136 行。静态审查发现未校验回读缓冲上限。在分配纹理之前检查对齐后行宽乘高度与设备 `max_buffer_size`，超限返回带上下文错误。以模拟小上限测恰好等于及超限，不申请巨量显存。

复跑 A01–A03 和 07。回报新增用例、原有用例、输出图与真实退出码。不得进入 P1，不改 Studio 或其他测试数据。

## 2026-12-30 · Petite A/B/C 绑定策略对照

设置 `MODEL_BONES_TEST_MODEL=D:/code/course/Petite-01-game.glb`，`MODEL_BONES_STUDIO_WORKDIR` 依次指向 `workspace/tests/validator-abc` 下 A、B、C 独立目录，分别运行 `cargo test --locked -p viewport-render --lib petite_strategies -- --ignored --nocapture`。使用相同标注及深度 7。A 全 Auto，B 仅头发刚性跟头，C 头发同 B、全部衣物 Surface。先跑 A 固定矩阵、五环面索引和报警掩码。逐面统计 154 个姿态中至少一次边长或面积报警，按同一面去重，不含碰撞和美观判断。

## 2026-12-30 · 邻域联合求解回归

沿用下方实验命令。joint 每五个姿态留一个做验证，joint_all 使用全部 154 个姿态，两者另测历史矩阵。拒绝任何新增报警、原报警加剧超过 5% 或目标峰值与历史拉伸未同时改善的候选。保留求解时的归一化权重，禁止二次归一化改变临界判定。后续优先比较分离绑定对袖片原始权重的影响。

## 2026-12-30 · 袖片修复实验复现

按下方 Petite 对照设置隔离环境，另设 `STUDIO_TEST_REPAIR=1` 运行 `petite_validator`。对已知边五环内 113 顶点、240 面进行 4 步平滑、80 步调和重建和逐组步长限制。位置和原权重完全相同的同名网格重复点联动。按面、姿态和四项指标分别统计新增、消除、原报警加剧超过 5% 的次数，历史矩阵单独评估。后续尝试邻域联合求解并验证穿插，未达标前不写回。

## 2026-12-30 · Skin Validator 诊断回归

`petite_validator` 从后台报告验证上衣 35191–35192 权重突变 45.68 个百分点、三点衰减异常及对应预览姿态。常规测试覆盖不等距平滑渐变、孤立远骨、父子骨与邻域影响。下一步用不同拓扑的人工确认样例验证误报率、大片串扰和阈值，保留手动入口。

## 2026-12-30 · Skin Validator 对照

用 `MODEL_BONES_STUDIO_WORKDIR` 指向 `workspace/tests/skin-validator-1230`，`MODEL_BONES_TEST_MODEL` 指向 Petite-01-game.glb，运行 `cargo test --locked -p viewport-render --lib petite_validator -- --ignored --nocapture`。历史矩阵用同级 `shoulder-2030/mat.txt`。逐面四项峰值对照和逐项报警判定分开验证。488583 面、1954332 项，差异超过 1% × max(1, CPU 值) 为 0，峰值姿态无需完全相同。复核高亮截图、不同拓扑阈值与未覆盖动作。

## 2026-12-30 · Petite 左手偏差分项验证

- 使用 `petite-reopen-1230/pose-dq/poses.json` 分别运行 `arp_ik_vertex_replay` 与 `arp_reference_axes_replay`。后者仅供归因，禁止输出 Studio 体积基准。可设置 `ARP_TRACE_FRAME=switch/hand_l/fk` 查看左侧骨链。
- 共享长度倒数修正后，Petite FK 与模式组通过。`ARP_TRACE_ROLL=1` 可采集原版对齐前后值，`ARP_TRACE_FRAME=hand_l/5` 可查看逐骨差值。左侧 mathutils 归一化仍有舍入差，单改点积或叉积精度均有回归，已撤回这两项实验。
- 继续对照 Blender 极向角和上臂轴，核查左手第 5、10 帧肘部平面偏差。更正 26964 为上臂与前臂混合点，权重清单须按显式骨索引查询。

## 2026-12-30 · ARP GPU 保持体积回读

复用下方 ARP_VOLUME_DIR，执行 `cargo test --manifest-path projects/studio/Cargo.toml -p viewport-render --lib backend::volume -- --include-ignored --nocapture`。需要硬件 GPU。`volume_gpu.rs` 仅测试编译，按 17 帧双矩阵回读投影前位置。普通与扩展行各自检查 Blender 原矩阵 0.01 mm、Studio 矩阵 0.1 mm、GPU 对 CPU 0.01 mm。nren 四项专项通过。

Petite 复现使用 `workspace/tests/petite-reopen-1230` 为工作目录，模型 `Petite-01-game.glb`，ARP_VOLUME_DIR 为其 `pose-dq` 子目录。新增 `dump_saved_pose_input` 从加载的工程生成 ARP_POSE_DUMP，避免单独运行 --arp-rig 时缺少下巴锚点。现有 `pose-dq/poses.json` 可用于 ARP_POSE_CAPTURE，复查左手 FK 时取消 ARP_VOLUME_DIR 避免重新创建文件。先核对左臂到无名指末节的绑定轴和 FK 矩阵，不放宽阈值。role-1 需核对足部标注与身体网格。

## 2026-12-30 · ARP 双四元数逐点回归

保留 `workspace/tests/arp-audit-1229/dq17`。设 `ARP_VOLUME_DIR` 为其绝对路径，执行 `cargo test --manifest-path projects/studio/Cargo.toml -p viewport-render --lib arp_volume_sequence -- --ignored --nocapture`。重采时改用 tests 下新建的空目录，沿用下方模型和 pose-sequence.json 跑核心库 arp_ik_vertex_replay 导出 weights.json 和 studio.bin，再在同一环境运行 Blender arp_pose_dependencies.py，输入 dump.json，输出新目录里的 capture.json，得到 points.bin 和 17 帧原版坐标及矩阵。已通过 CPU 两组对照。下一步复用该数据检查 GPU 输出及跨模型。

## 2026-12-30 · ARP 连续复合动作回放

`ARP_POSE_CAPTURE` 使用 `workspace/tests/arp-audit-1229/pose-sequence.json`，执行 `arp_ik_vertex_replay`。同一 PoseState 连续输入 17 帧，重心按相邻帧差值更新，四肢按原版 IK 控制目标重新求解。8 对往返矩阵单独比对。新增 17 帧和此前 80 帧均通过，核心库 332 通过、54 忽略。下一步以 Blender Armature 保持体积输出网格验证双四元数蒙皮。

## 2026-12-30 · ARP 带扭转切换及拇指多轴

使用下方原版采样脚本与隔离工程，ARP_POSE_CAPTURE 设为 `workspace/tests/arp-audit-1229/pose-switch-thumb.json`。每肢按 IK、FK、返回 IK、反向 FK、反向 IK、复位顺序回放，切换时不重新写入未变的扭转属性，不清空姿态。双侧拇指用局部 Rx Ry Rz 测三节控制和 bend_all 叠加。原版回放通过，核心库 332 通过、54 忽略。下一步可验证多控制器连续组合与双四元数形变。

## 2026-12-30 · ARP 四肢扭转对照

沿用下节采样流程，ARP_POSE_CAPTURE 指向 `workspace/tests/arp-audit-1229/pose-limb-twist.json`。原版肩部属性由 arm_twist_twk 局部 Y 在跟踪后复制，偏移子骨同轴。大腿属性由 c_thigh_b 驱动并保留 SWING_Y。单独调上臂属性与偏移时核对其他变形骨不动，再按连续状态回放 24 组四肢与 22 组手指，各帧按原阈值检查全身。下一轮可增加非零扭转与 FK 切换组合。

## 2026-12-30 · ARP 五指驱动对照

用 `projects/studio/tools/arp_pose_dependencies.py` 对 `workspace/tests/arp-audit-1229/dump.json` 后台采样。设置 MODEL_BONES_STUDIO_WORKDIR 为同目录，MODEL_BONES_TEST_MODEL 指向其中 nren-12_preview.glb，ARP_POSE_CAPTURE 指向 pose-finger-drivers.json，运行 `arp_ik_vertex_replay` 忽略测试。左右各五指单弯、握拳、整手抓握、单指联动、缩放、组合及复位，共 22 帧。按原 1e-4、1e-3、1e-4 阈值核对位置、矩阵和顶点。核心库 331 通过，54 忽略，另外单跑原版回放通过。后续补多轴对掌及多模型对照。

## 2026-12-30 · 保持体积复核

以 Blender 5.2.3 骨架修改器两骨等权、Z 轴相差 2.4 弧度、平移 (3,-2,1) 为基准，单位 X 点开启后为 (3.362358,-1.067961,1)。视口库 volume_arm_gpu 同姿态切换调色板，对照及 UI 截图见 workspace/tests/volume-1230。后续用原绑定方案复测 petite_arm_gpu，补充多模型连续姿态与缩放对照。

2026-12-30　`hand_controller_matrices` 导出运行时 ARP 控制器矩阵。`arp_controller_audit.py` 对照五指单弯、同时弯曲和对掌四档，两个模型的基线和实验矩阵相同。nren 旧模拟新增边 28112–28113 在控制器下未超标。重点复查右侧 28614–28615 和左侧 44436–44438 的拇指与食指掌骨权重、关节轴。`arp_web_probe.py` 离线约束梯度系数 2 可使线性五指满弯异常边 5 → 0，但对掌 15 → 20，未接入。后续联合约束对掌、单弯和五指弯曲，核对 GPU 输出。

2026-12-30　局部手部实验在 `workspace/tests/rust-local-1921` 对照同版全身及局部缓存。使用 `finger_motion_audit.py` 的固定角度 LBS，统计手区原长大于中指长度 0.5% 且拉伸超过两倍的边。nren 双手按拇指至小指、握拳顺序为 8/1/332/669/407/80 → 8/2/0/8/8/11。复查右食指新增异常边，验证更多手型的筛查阈值，保留腕部与非手区域权重不变检查。

## 局部手部候选 · 2026-12-30

- 本地 `projects/studio/tools/arp_local_hands.py`、`arp_local_compare.py`、`arp_hand_review.py` 依次执行裁切求解、合并评估和投影，输入 `workspace/tests/finger-par-1840-1`，输出 `workspace/tests/local-hands-1902`。裁切脚本第三参数为 Blender 路径。仅适用于已核实非零标签顺序的这批样本。关节绕数近 1 不保证居中或旋转轴正确。
- nren 全身 8 / 整手局部 6 / 整手局部 7，双手单弯中指超两倍边 332/3/0，单弯拇指 8/18/17，五指联动 80/24/19。局部 7 拇指单弯最大倍率 2.75，原版 6.37。腕部保护区权重差 0。下一步隔离验证真实拇指轴、四槽导出和腕部动作，再评估 Rust 候选实现。

## 深度 9 实验 · 2026-12-30

- `workspace/tests/finger-depth9-1853` 无缓存临时测试构建，已撤掉深度覆盖。nren / role 体素顶点 153657 / 185971，耗时 10.556 / 13.275 秒。两模型骨架与深度 8 一致。
- 本机 ARP `src/auto_rig.py` 14474–14478、14701–14705、34446，SHARP 全局深度 3–12 默认 7，最近多边形插值后 0.01 清理，绑定路径未发现手指专项分离。`arp_finger_depth_probe.py` 用 Blender 原生算子回传，`finger_motion_audit.py` 第三个参数可传 Blender 行 JSON 或高精度缓存。归一化指骨逐顶点最大绝对差 0.01124，nren 深度 9 两点超过 0.01。未跑完整插件。
- nren 双手超过两倍的边，深度 8 为 5/75，9 为 12/7，四长指混合为 5/5。混合只是全身两档结果后处理，未解决开销。下一步隔离验证局部手部求解，检查拇指位置、应力峰值、腕部连续性及真实动作。

## 深度 8 绑定与手指动作 · 2026-12-30

- `dump_bind_input` 加 `ARP_BIND_PROFILE=1`，使用无缓存工程，避免阶段 JSON 序列化影响。role-1 / nren-12_preview 体素绑定串行 3.927 / 3.401 秒，并行空闲两轮 2.094–2.168 / 1.800–1.833 秒。编译负载下 5.609 / 3.458 秒。三轮解析缓存全部字段一致。
- 本地 `projects/studio/tools/finger_motion_audit.py` 依次输入绑定网格 JSON、ARP 缓存，可选传入含 stages.json、out.json 的代理目录。四长指 55/75/45 度，拇指 30/35/30 度。全指弯曲后超过两倍长度的边，role-1 左右均 0，nren 左 5 右 75。后续对照分指网格与回传映射，不将模拟姿势当作真实动作验收。

## 指骨覆盖对照 · 2026-12-30

- 固定骨架和网格，Studio 与 Blender 5.2.3 原生 SHARP + ARMATURE_AUTO 在深度 7 均为 role-1 左右 9/9、nren 左右 9/10，深度 8 均为 15/15（每手满分 15）。仅比较骨热阶段计数，未跑完整插件逐顶点对照。隔离数据见 workspace/tests/finger-stages-1800 和 finger-final-1815。
- Release 工作区 462 通过，两模型 --check 通过。待验证 nren 左小指中节（四槽峰值 0.441，主导 5 顶点）屈伸、邻指牵连和全身形变。

## GUI 打开对照 · 2026-12-30

- 隔离工程 workspace/tests/gpu-open-1710、1732、1735（同前缀），Release --input，MBS_LOAD_PROFILE=1 与 MBS_PROFILE_OPEN_ONCE=1。面部后台释放前 nren-12_preview / role-1 首开 69.582 / 53.216 秒，改后编译并发时 30.323 / 34.584 秒，空闲复测 17.385 / 6.235 秒，重开 1.352 / 0.968 秒。首帧区间含初始加载，不能和加载计时相加。
- 六份标注字节一致，两个 --check 通过。Release 工作区 461 通过、99 忽略，单独运行 GPU 共享和释放测试通过。Debug 全量链接 LNK1104。指骨有效数左/右为 9/10、9/9，满值各 15。后续排查手指覆盖与不同分辨率重复解码。

## 工程贴图缓存对照 · 2026-12-30

- Release `--auto-detect --input`，在 workspace/tests/tex-comp-1706-* 固定索引和工程元数据，初始无标注。nren-12_preview 首次写缓存 12.525s，命中 5.233/2.732s，role-1 首次 3.593s，命中 4.108/2.242s。机器负载浮动，不能承诺首次提速。命中贴图阶段分别 122–221ms、184–252ms。两模型合计约 92 MiB。
- 同输入首次结果与旧版逐字节一致。第二轮与第一轮有坐标差异，但第二轮不可写与命中两组逐字节一致。另查重识别时已有数据对取景的影响。工作区测试 460 通过、98 忽略、0 失败。

## 打开模型与 Console · 2026-12-30

隔离工程使用 `workspace/tests/console-1230` 与 `workspace/tests/console-1230-cold`。核对 nren-12_preview 与 role-1 的身体检测、ARP 权重槽和头部跟随，冷启动检查首次取景、控制台进度、错误与重复打开。role-1 仅有身体标注时 HG_Eyes.001 分类待确认，禁止放宽检查。调试窗口用 `STUDIO_UI_PREVIEW=console` 展开底部面板。后续交互验收覆盖上下拖动、双击复位、点击日志和换模型。

## ARP 身体挂件与默认人形动作 · 2026-12-29

按[阶段 3.8 与阶段 4](蓝图/ARP身体移植TODO.md)实施。先核实选择边界及原版依赖，再对照绑定与动态求值。识别失败可手选，无需分类。冻结 FaceIt 功能、操作和数据，暂不涉及最终导出。

## ARP 身体移植 3.1 · 对象级绑定 · 2026-12-28

新增 `arp::bind_objects`（`BindObject`/`BindModifier`/`BindScene`/`BindState`/`BindPrefs`）：`add_armature_modifiers` 逐行移植 `remove_current`、`rig_add`/`rig` 创建与空 object 补写、`rig` 新建 `use_deform_preserve_volume`/editmode/on_cage、按 50 次上限将 `rig`/`rig_add`/MIRROR 移到栈顶；`bind_finalize` 移植 `rig_add` 隐藏、代理骨架删除与空目标回填 `rig_original`、清空选择/激活 rig/pose_position；`bind_parent` 移植 `parent_bound_objects` 的 `parent_set(OBJECT, keep_transform)` 与关闭时 VHDS 清父级。后台夹具 `projects/studio/tools/arp_bind_objects_fixture.py` 生成 `assets/arp/bind_objects_fixture.json`（14 用例：modifier 顺序与属性、finalize 代理骨、parenting 矩阵、串联流程），`arp::bind_objects_fixture` 全部通过（矩阵容差 1e-4）；夹具确认 Blender 的 `parent_set` 将 `parent_inverse` 设为 `inv(rig.matrix_world)` 并保持旧世界矩阵，删除代理骨会清空其他对象 modifier.object 引用。验证：`model-core` 298 通过 0 失败 44 忽略；`studio arp_rig` 5 通过。未做：`bind_set_collec`、`restore_scale_fix`、`_unbind_to_rig` 与其余每对象绑定步。

## 2026-12-28 标注防误拖与对称验收

分别点选身体和面部，检查普通左拖不改点、按住 G 移动鼠标无需左键且松 G 确认、面部首尾显示 #1 与 #72。开关对称后分别从两侧拖动，核对滚轮、Esc、单步撤销和保存重开。详见[状态](STATUS.md)。

## ARP 身体移植 3.2 · Split Parts 与 bbone rest 样条 · 2026-12-28

新增 `arp::bbone_spline`（Blender `armature.cc` rest 参数/手柄/`BKE_pchan_bbone_spline_compute(for_deform=false)`、`equalize_cubic_bezier`/`evaluate_cubic_bezier` 与 `curve.cc` `BKE_curve_forward_diff_bezier`、`cubic_tangent_factor_circle_v3` 的逐行移植），返回多段骨被 `armature_skinning.cc` 使用的段端点；`prepare_heat_bind` 增 `bbone_points`（乘 `rig_scale`），`expand_sources` 改按样条端点展开。`human_template.json` 每骨补 `bbone` 属性（ease/curve/scale/scale_easing/handle 类型与自定义手柄），`TemplateBone`/`EditBone` 增字段（`create_bone` 用 Blender EditBone 默认值）。`bind_mesh_heat` 接 `split=true` 的 Split Parts（`loose_parts` 连通块逐块独立骨热后按原索引写回）。`arp_bind_heat_fixture.py`/`bind_heat_fixture.json` 扩为 5 用例（`heat_only`/`heat_improve`/`heat_split_single`/`heat_split_parts`/`heat_split_improve`），`loader/jaw_heat.rs` 的 `source()` 距离改为 Blender f32 运算顺序 `len / (0.5 * (cosine + 1.001))`（`solve_signed` 回归不变）。验证：`cargo test --locked -p model-core --lib` 296 通过 0 失败 43 忽略；`cargo test --locked -p studio --bin studio arp_rig` 5 通过。未做：`_bind_to_rig` 其余对象级流程与 Split Parts 后的 optimize highres/data transfer/preserve volume/scale fix/selected verts/selected bones/armature modifier/parenting 等，以及 `bind_finalize`/`bind_set_collec`/`bind_parent`/`restore_scale_fix`/`_unbind_to_rig`、PSEUDO_VOXELS（3.3）、导出/界面。

## FaceIt 动态约束核对 · 2026-12-28

`compare_copy_stack` 同时设置 FACEIT_SNAPSHOT 为 samples-t2y0zxiq、FACEIT_APPLIED_MODEL 为模型名、FACEIT_COPY_PROBE 为 faceit-p0 下对应完整文件。role-1 用 copy-3e60be0250268d23.json、role-1_export 用 copy-0b5fb4b3b65d1af9.json、nren-12_preview 用 copy-513ab066f27ea28b.json。旧快照缺 parent_rest，单列诊断。后续核对 nren 应用中性姿态后的下睑末段、更多独立模型与人工标注，保留实窗暂停约定。

## FaceIt 绑定与定位核对 · 2026-12-28

对照原版 `bind_operators.py` 与 smart_bind RNA，缩放 100、主体平滑 (0.5,10,0.1)、睫毛 (0.5,2,1)、整体 (0.5,1,0)。主体智能权重后传递、睫毛清理及扩展，再整体平滑。核对 `selection_heat.rs`、`classic_bind.rs`、`selection_smooth.rs`、`jaw_heat.rs`。默认参数一致不代表任意非默认值可调。`classic_rest_matrices` 使用 `samples-t2y0zxiq`。`grouped_eye_roundtrip` 检查 72 槽重排和逐一清空 74 个输入名的拒绝路径。手测从部件面板调整单个轴、保存重开、重新生成、组合预览及导出后复核，保留原始 GLB。

## FaceIt 次级网格默认值 · 2026-12-28

用 `bpy.ops.faceit.smart_bind.get_rna_type().properties['weight_secondary_method'].default` 核实 AUTO。`grouped_eye_roundtrip` 在捕获几何前设置模型选项，通过桌面共用的 `map_baked_sets` 对照三模型、双模式和四套表情。继续核查缩放、主体边界、整体及睫毛平滑各参数与原版有效调用。

## FaceIt 跨模型偏差追踪 · 2026-12-28

108、眼睑变形骨及小权重重映射已修复。默认双模式 758/758，另测手动支点 TRANSFER 130/130。后续核查独立定位器、72 点空间语义、其他骨骼中间值与高级选项。保留 `samples-attachments-1227` 下 nren-12_preview 眼睑逐阶段对照。`MBS_TRACE_LIDS=1` 配合 A2F TRANSFER 采集，Rust `MBS_AUDIT_BIND=1` 检查 LID DELTA 及 REPLAY。`MBS_ORAL_STAGES_ONLY=1` 配合原版 `--snapshot-parts --oral-bind` 及 Rust `FACEIT_STAGE_PREFIX` 分离静止矩阵、求值坐标、权重传递三种回放。TRANSFER 独立核查两侧睫毛。保留重合缝点，不加模型专属索引或容差。

## FaceIt A5/A6 分阶段回归 · 2026-12-28

使用 Petite-01 隔离快照、TRANSFER 和 A2F，在 `MBS_TRACE_LIDS=1` 下采集原版凸包三角面、选区和权重。以 `MBS_AUDIT_BIND=1` 对照 503、522、541、552 和睫毛 422、432、smooth。原版输入回放 `replay_lash_expansion` 与独立求解 `grouped_eye_roundtrip` 分开验收。已核对 Petite-01 的凸包有向三角面、最近面选区和眼睑权重归一化顺序。下一步按相同方式验证其他拓扑、AUTO 绑定以及中间骨热列解，禁止按样本顶点号修正。

## ARP 身体移植 3.2 · HEAT_MAP 骨热核心（bind_prepare + bbone 多段）· 2026-12-27

`loader/selection_heat.rs` 拆出 `solve_columns`/`auto_raw_columns`（原始列解、不缩放坐标，`solve_signed` 行为不变），`loader/jaw_heat.rs` 增 `auto_heat_columns`。新增 `arp::bind_heat`：`prepare_heat_bind` 复刻 `bind_prepare` 变形骨（Improve Hips `c_thigh_b.side` 启用变形/已 deform 关闭，Improve Heels 新建 `foot_heel_h.side`，骨段按 `rig_scale` 转世界），`heat_weights` 按 Blender `armature_skinning.cc` 展开 `bbone_segments>1` 多段热源（模板 5 骨各 5 段，倒序入列）并合成组权重（单段 `heat_limit_weight`；多段正解 f32 累加、末段仅按 `heat_limit_weight(sum)<=0` 删除且保留未 remap 总和），`improve_bound_weights` 接 `weight_improve::improve_weights`。模板 `assets/arp/human_template.json` 重新生成（每骨 `bbone_segments`），`TemplateBone`/`EditBone` 增字段；`leg_align.rs` 补 `c_thigh_b` 由 `thigh_ref` 派生几何与 roll（17240–17298）。后台夹具 `tools/arp_bind_heat_fixture.py` → `assets/arp/bind_heat_fixture.json`（`heat_only`/`heat_improve`），`arp::bind_heat_fixture` 逐变形骨 head/tail、组顺序与逐顶点权重（1e-5）对照通过；`cargo test --locked -p model-core --lib` 287 通过 0 失败 41 忽略（`arp` 49 项）。未做：`_bind_to_rig` 每对象流程与 Split Parts/Optimize High Res/Data Transfer/Apply Shape Keys/Preserve Volume/Scale Fix/Selected Verts/Selected Bones/armature modifier/parenting、`bind_finalize`/`bind_set_collec`/`bind_parent`/`restore_scale_fix`/`_unbind_to_rig`、PSEUDO_VOXELS（3.3）与导出/界面（3.5/3.6）。

## ARP 身体移植 1.8 · 真实样本对照扩展（role-1_export、nren-12 smart_depth）· 2026-12-27

沿用 `tools/arp_real_sample_compare.py` 与同一口径（手指标记由 MediaPipe 21 点作为两侧共同输入，原版 LEGACY 网格手指探测不参与，Rust 父级差异单列）完成另两次对照：`role-1_export.glb` 默认参数（67 手动 / 84 自动 / 68 变形骨，最大标记差 2.384e-7，`foot_dir` 1.490e-8，head/tail 1.773e-7，roll 7.313e-4，仅左侧两臂骨轴向分量 7.176e-4 超 5e-4）与 `nren-12_preview.glb` `--smart-depth on`（84 自动标记最大差 2.980e-6，`foot_dir` 4.768e-7，head/tail 1.788e-7，roll 7.249e-4，仅右侧两臂骨轴向分量 7.237e-4 超 5e-4）；两者父级一致 14 / 不同 54，精度边界均为原版 `arm_ref.r` `align_bone_x_axis` 在 `dot≈1` 处的 f32 `acos` 放大。产物：`assets/arp/role1_export_real_sample_{rust,blender,compare}.json`、`role1_export_real_sample_report.md`、`assets/arp/nren12_smartdepth_real_sample_{rust,blender,compare}.json`、`nren12_smartdepth_real_sample_report.md`。结论与 nren 默认一致：除该 2 根骨轴向分量外全部在容差内；严格判定仍未通过。未验证：`--breast on`、无手部侧车的 `role-1.glb`、`neck_loc`/`chin_loc` 标定、遮挡边界与实窗。

## ARP 身体移植 1.8 · 真实样本原版对照（nren-12）· 2026-12-27

`--arp-rig` 增加 `--dump <json>`（新增 `pose_detect/arp_rig_dump.rs`，`detect_rig_detailed` 保留输入与网格；`arp_rig_cli.rs` 解析路径），新增开发脚本 `tools/arp_real_sample_compare.py`：读同一 dump 在后台 Blender 5.2.3 LTS + ARP 3.78.46 上构建 `body_mesh`（45863 顶点/74293 三角形）与 67 个手动标记（含 MediaPipe 手指标记），跑 `_auto_detect`（期间跳过原版 LEGACY 手指粒子探测，手指标记保持为两侧共同输入）→ `_match_ref` → `_set_skeleton` → `_align_arm/leg/spine/head_limbs`，写出原版数据、对比 JSON 与 Markdown 报告。结果（`nren-12_preview.glb`，默认参数）：84 个自动标记同名，最大分量差 2.891e-6；`foot_dir` 最大差 4.768e-7；68 根变形骨同名，head/tail 最大差 1.937e-7，roll 最大差 8.310e-4（<1e-3），仅 `arm_stretch.r`/`c_arm_twist_offset.r` 轴向分量 7.812e-4 超 5e-4 轴容差，诊断为原版 `arm_ref.r` 的 `align_bone_x_axis` 在 `dot=0.999999936` 处 `acos` 的 f32 条件数放大（非拓扑/位置差异），父级 54 根差异为解剖链重挂预期。产物在 `assets/arp/nren12_real_sample_{rust,blender,compare}.json` 与 `nren12_real_sample_report.md`。`cargo test --locked -p studio --bin studio arp_rig` 5 通过 0 失败。未验证：其他真实样本、其他参数组合、`neck_loc`/`chin_loc` 标定、遮挡/射线未命中边界及实窗。

## ARP 身体移植 1.7 · 应用检测接线 · 2026-12-27

新增二进制 crate `pose_detect` 的 `arp_rig.rs`（`ArpRigSettings`/`ArpRigOptions`/`ArpRigOutcome`、`detect_rig`/`build_from_input`、`auto_detect_hint`/`pipeline_hint`、`format_report`）、`arp_rig_media.rs`（Pose 33 点深度回投影与低可见度记录、双手 21 点优先手部侧车/缺失侧按需特写检测、FaceIt 下巴锚点）、`arp_rig_cli.rs`（`--arp-rig` 及 `--smart-depth`/`--spine-count`/`--spine-shape`/`--shoulders-align`/`--neck-count`/`--twist-count`/`--root-vertical`/`--breast`/`--fingers`/`--fingers-to-detect`/`--hands`/`--model`）与 `arp_rig_tests.rs`，`src/cli.rs` 接入 `--arp-rig`。管线为取景 → MediaPipe → `PoseInput` → `pose_to_markers` → `auto_detect` → `build_rig` → `DeformRig::from_edit`，只读运行，A/T 姿势直接拟合。`cargo test --locked -p studio --bin studio arp_rig` 5 通过 0 失败（设置默认、合成帧回投影、错误提示、`auto_detect_fixture` 全链逐标记 ≤5e-4 与 29 骨、CLI 参数）。真实样本 `nren-12_preview.glb` 默认与 `--smart-depth on` 运行 `--arp-rig` 均退出 0：67 手动标记 / 84 自动标记 / 68 根变形骨，侧车 2 手。未验证：真实样本与原版 Blender 逐骨/逐标记对照及 `neck_loc`/`chin_loc` 标定（1.8）、界面与标注切 ARP（3.6）。

## 2026-12-27 面部部件绑定回归

`FACEIT_TEST_JOIN_LASH=1` 配合 `grouped_eye_roundtrip` 验证同图元的非连接睫毛。`face_options_reopen` 使用隔离工程验证人工指定。待补直接连接眼睑的边界与原版 Smart Bind 对照、合并牙齿和附属眼件专项、实窗拾取和主题验收。隔离 nren 工程身体检查与上一版三份报告哈希一致，姿态探针仍为 26/28。

## 2026-12-27 FaceIt 附件对照

用 `export_real_eyes` 输出焊接头壳和附件，`faceit_reference.py --grouped-set ARKIT` 以相同下唇点位采样，`grouped_eye_roundtrip` 对比工程编解码后各顶点。`MBS_FACEIT_TRANSFER=1` 两侧同时启用。Blender 实测重复查询同一编辑骨时 Python 对象身份不同，102 组须按原顺序对自身也调用方向对齐。继续覆盖同图元分组和用户工程手工指定。

## ARP 身体移植阶段 0-1 · 2026-12-27

按[ARP 身体移植清单](蓝图/ARP身体移植清单-V1.0.md)与[ARP 身体移植 TODO](蓝图/ARP身体移植TODO.md)（逐函数执行清单）执行。阶段 0 已完成：后台 `D:/Program Files/Blender Foundation/Blender 5.0/blender.exe`（实际 5.2.3 LTS）启用 ARP 3.78.46，`tools/arp_reference.py -- template|datas` 生成 `assets/arp/human_template.json` 与 `body_datas.json`。阶段 1 已落地：`crates/model-core/src/arp/{mod,datas,template,math,ref_rig,body_markers,match_ref,match_ref_hand}.rs`；`tools/arp_match_ref_fixture.py` 后台运行原版 `_match_ref`（BODY、无镜像、LEGACY 手指、5 指）生成 `assets/arp/match_ref_fixture.json`，Rust 逐骨对照 head/tail/roll/X 轴/Z 轴最大偏差在 5e-4 内，`cargo test --locked -p model-core --lib` 256 通过。

阶段 1 收尾：新增 `crates/model-core/src/arp/pose_markers.rs`（MediaPipe 33 点/双手 21 点 → ARP 手动标记 + LEGACY 手指 `*_auto`）与 `arp/auto_detect.rs`（`auto_detect/{arms,feet,legs,spine}.rs`，`_auto_detect` BODY 分支，`smart_depth` 两路径）；`tools/arp_auto_detect_fixture.py` 后台运行原版生成 `assets/arp/auto_detect_fixture.json`（depth=true/false 各 34 标记，脚标记偏中心覆盖朝向旋转符号），Rust 逐标记与 `foot_dir` 对照在 5e-4 内，`model-core` 全量 263 通过 0 失败 40 忽略。

阶段 2 首批（2026-12-27）：新增 `arp/{curve,edit_rig,smart_skeleton,neck,twist}.rs` 与夹具测试 `curve_fixture`（3 控制点/5 重采样，逐点 2e-4）、`smart_skeleton_fixture`（`assets/arp/spine_fixture.json` 10 组：3–6 段 × STRAIGHT/MODEL_FIT/ARCHED × root_vertical）、`neck_fixture`（`neck_fixture.json` 6 组：1–16 段，`subneck_i_ref`/`subneck_twist_i`）、`twist_fixture`（`twist_fixture.json` 4 组：1–4 段，双腿双臂逐骨含 parent/connect/deform）。脚本 `tools/arp_{curve,spine,neck,twist}_fixture.py` 后台 Blender 5.2.3 生成。`edit_rig` 补齐 `use_connect=True` 吸附父 tail 与 `remove_bone`；`apply_set_skeleton` 已串联 `set_spine`→颈部/形状→`set_neck`→腿/臂 twist→锁骨 STRAIGHT。`cargo test --locked -p model-core --lib arp` 38 通过 0 失败。随后补 Breast：`arp/breast.rs::set_breast`（参考骨 `breast_0{1,2}_ref` + 变形骨 `c_breast_0{1,2}`，脊柱段数 3/4 与开关），`assets/arp/breast_fixture.json` 3 组逐骨对照通过，`arp` 39 通过。未做：`_align_head_limbs`/手臂手指/腿脚趾、`_initialize/_finalize_armature`、锁骨 MODEL_FIT/TILTED、脊柱 bottom/权重组、控制器与骨属性。

下一步：继续阶段 2（`_align_arm_limbs`/`set_arm_*`/`set_fingers`、`_align_leg_limbs`/`set_leg_*`/`set_toes`、`set_breast`、`_initialize/_finalize_armature`、2.10/2.11 契约与矩阵），以及把 `pose_to_markers`/`auto_detect` 接入二进制 crate 的 `pose_detect` 管线并在真实角色样本标定 `neck_loc`/`chin_loc` 换算。阶段 3 蒙皮先复用 `selection_heat::auto_weights`，再补 Remesh/Decimate/Data Transfer POLYINTERP_NEAREST 对照。

## 2026-12-27 · 眼球分组复验

隔离样本运行 export_real_eyes，原版参考脚本用 --grouped-set ARKIT，在共用对象上建左右组并调用原版支点函数。grouped_eye_roundtrip 对照完整眼球形态键、对侧静止和左眼向内 0.63 加向下 0.27。手测先重新生成、归零，再逐键和组合检查。

## 手部特写分区裁剪与常驻取景 · 2026-12-27

`capture::Session::shoot` 统一经 `CoarseRegions::hand_region` 用正式身体标签裁剪单手并在腕缝保留两圈前臂袖口；取景腕点与掌心改用标签，`detect_hand_placement` 只在自动识别失败且调用方未提供定位时复核。特写编辑器改用 `capture::Worker` 常驻线程复用同一渲染器和模型快照，打开不再跑全身定位；抽屉手指组「手动框选」作为自动失败兜底。

验证：`cargo test -p model-core --lib hand_region` 通过；`cargo test --bin studio closeup_keeps_only_labelled_hand -- --ignored --nocapture`（`MODEL_BONES_HAND_MODEL` 指向 Untitled-game.glb）左右手 `far=0`，截图见 `projects/studio/artifacts/hand-closeup-check/hand-left.png` 与 `hand-right.png`，首帧 859 ms、复用次帧 163 ms（另含调试构建模型加载约 45 s）；`two_stage_hands` 两模型通过。待实窗手测与发布构建首开总耗时复核。

## 四套表情和眼部全网格对照 · 2026-12-27

复用隔离快照 `workspace/tests/faceit-p0/samples-t2y0zxiq`，工作目录指向其 `scratch`。先运行忽略测试 `export_real_eyes`，再从 `projects/studio/tools/faceit_reference.py` 用 `--full-set ARKIT/A2F/TONGUE/PHONEMES` 分别在全新后台 Blender 采样。用同目录 `full_mesh_check.py` 调用 `classic_full_mesh_tracks`，对照名称、顺序、顶点数、中性和动作峰值。结果见 [STATUS.md](STATUS.md)。

按原版 `animate_operators.py` 的程序化闭嘴覆盖预设，按 `bind_operators.py` 默认 AUTO 独立求睫毛热权重。重合点最近邻选择依赖眼睑静止矩阵的舍入，按 Blender 三阶行列式和四元数运算顺序重建。原版样本只在测试中读取。

## 右下唇中性端点对照 · 2026-12-26

设置 FACEIT_SNAPSHOT 后跑 `cargo test --locked -p model-core classic_neutral_endpoints -- --ignored --nocapture`，分开看 head 和 tail。沿 `MCH-jaw_master.001 → lip.B.R.001 → DEF-lip.B.R.001` 对照原版，依次核查 lips.R 与 lip.B 的局部偏移、旋转和缩放，再复测 `classic_heat_stages` 和 `classic_head_weights`。端点通过不能替代权重验收。

## 逐顶点导出回读 · 2026-12-26

`export/verify.rs` 对 GLB 位移逆变换后与重读工程包比较，阈值 `1e-5`。使用下述两组隔离副本分别核对 4,353,830 和 3,844,295 个顶点位移，峰值均为 0。对源文件的内嵌缓冲前缀及材质贴图定义做一致性检查。另需核对含原始形态键的输入，当前导出器会移除源图元 targets。

## 舌部可选测试 · 2026-12-26

在独立的 60 骨工程副本中设置 `FACE_TEST_UNASSIGN_TONGUE=1`，执行下述回读测试，测试通过部件指定接口将舌头设为 Unknown 后重载。校验 119 键、60 骨、零默认权重和有效位移。正常四套用另一个全新副本，取消该环境变量。缺舌头时 ARKit 保留原始 tongueOut，缺少身体骨时仍拒绝正式导出。

## 四套真实工程回读 · 2026-12-26

将工作目录索引、工程标注、分区和口腔配置复制到不含形态键包的隔离目录，设置 `MODEL_BONES_STUDIO_WORKDIR`，运行 `cargo test --locked -p model-core --lib annotated_shapes_roundtrip -- --ignored --nocapture`。默认 `nren-12_preview.glb`，其他样本用 `FACE_TEST_MODEL` 指定。核对原版 `bind/bind_operators.py` 第 422–431 行。样本工程包 24,146,259 字节，GLB 130,684,908 字节，空键 0。后续逐点比对时单独统计无权重睫毛顶点。

## FaceIt 自动生成形态键 · 2026-12-26 确认

按[迁移专项 TODO](蓝图/Blender-FaceIt-迁移TODO.md)顶部执行。先统一标注、绑定、预览和正式保存，再实现四套表情多选、一键生成、组合预览、离线重开，后续统一导出身体骨架及蒙皮和面部形态键。禁止自研替代 FaceIt 功能。取消整套 FaceIt 面骨和控制器并入 GLB 的计划，停止扩展控制器和动画工具。以下旧计划仅供追溯。功能状态见 [STATUS.md](STATUS.md)。

## 2026-12-24 · Studio 独立包对照

- `workspace/tests/native-studio-1224/comparison.png` 对照双模型原版 140% 和 Rust 四档。每组 0/45/90 度各五帧，闭嘴相同，非零帧五组均有差异。独立工程 `tmpln5bebji` 无原版包，默认 140% 各 15 帧与 Rust 切换模式字节一致。
- `cargo build`、`cargo check`、`cargo test -p model-core` 通过。nren `--check` 两次均退出 1，权重和姿态报告相同，骨架报告仅手标注路径不同。后续校准口周并复测 GUI。

## 2026-12-24 · 原生候选集中验收

`jaw_bind <glb> <faceit-landmarks.json> <新输出.json> --native <assets/faceit>`。输出在 `workspace/tests/rust-native-17khexz3`。原生候选用完整 0 至 1 的影响范围反求下唇，截面按多模型重建阈值 0.01。单模型原入口仍为 0.06。专项 45 通过，4 忽略。两模型映射一致，对比包 `a4d5fa5015091c01` 和 `b9bb7baafc16ac90`，100/120/140/160% 各档三段合计口周平均误差占嘴宽百分比依次为 role-1_export 2.52/2.95/3.37/3.78，nren-12_preview 1.70/1.95/2.22/2.52。后续需缩小模板近似与真实控制骨差异，核对大幅时局部峰值，完成兼容封包与 GPU 验收。

## 2026-12-24 · 唇部局部位移场试验

- 新增 `face/lip_field.rs`，把参考唇骨矩阵差和顶点组权重折叠为纯 Rust 位移场，补充 2 个单元测试。
- 直接叠加到当前 SHA 下颌结果后，role-1 全模型均值为 `0.00109169`，nren 为 `0.01129603`，均高于当前基线 `0.00101990`、`0.00875271`。因此撤销测试接线，模块暂作为待校准的独立算法保留。
- 后续先校准参考矩阵的绑定空间和 FaceIt 与 SHA 下颌结果的分解关系，再决定是否接入完整面部局部场。正式预览包、GLB 和权重不变。

## 2026-12-24 · 独立下颌姿态入口

- `rig/pose/state.rs` 新增 `jaw_pose`，将弧度和模型空间平移写入 `PoseState`，复用现有关节矩阵和 CPU 蒙皮，避免新建第二套骨架求值。新增 2 个测试通过。已新增 `skin_jaw` 和 `jaw_translation_at_head`，串联 `jaw_pose`、`compute_joint_matrices` 和 `cpu_skin` 直接输出顶点。真实头壳资产级对照已完成。零平移时 role-1_export 平均 0.00217、P95 0.02306，nren-12_preview 平均 0.01298、P95 0.06078。将 FaceIt delta 作用于当前 SHA jaw head 后，误差降至 0.00102/0.00752 和 0.00875/0.04999。直接采用 FaceIt 矩阵平移会恶化到 0.03346/0.27077，已明确排除。口周分区统计已完成：role-1_export 口周平均 0.00788、P95 0.02507，nren-12_preview 口周平均 0.02233、P95 0.06882，高于各自全模型均值。剩余误差集中在下唇、嘴角和口周权重，下一步优先接入下唇控制骨，再处理 nren 口周权重。

## 2026-12-24 · 姿态表与下颌求值分层

- `face/pose_bake.rs` 增加 `PoseTable::expression` 和 `PoseTable::jaw_open_angle`，下游不再重复读取 `faceit_def_pose.json` 的 `DEF-jaw.rot3`。该 API 只提供参考动作参数，不把 FaceIt 文件 I/O 引入几何校准层。
- 专项测试累计 37 项通过，4 项忽略。项目索引更新成功，检查仍保留三项既有路径或过期符号问题，未修改无关项目。

## 2026-12-24 · 校准与下唇协同分层复核

- `verify_jaw_calibration.py` 固定候选位移，双模型 18 个支点坐标误差为零，刚体矩阵元素最大误差依次为 3.16e-6、9.74e-5。
- `workspace/tests/jaw-ui/direct/lip-refresh-9z9_andj` 与 `lip-refresh-8k8ktbhx` 对比四档 `final-*.npz`。Rust 选择采样强度，Blender 回传形变。下唇匹配后角度与顶点最大绝对差均为零，系数最大差 1.11e-16。后续独立替换控制骨求值时继续逐层比较，不能将该结果用作独立蒙皮验收。

- `lip-refresh-vmfquy9h/eight-pxvcrnqb` 固定恢复版头壳与支点参考，重新求解幅度和下唇，GPU 15 帧逐像素一致。`lip-refresh-6ua6jn71/eight-ca89xhuy` 从 GLB 全新导出，标注、拓扑和映射一致，头壳坐标最大差 8e-7，15 帧中 12 帧有差异，合计 8 个像素的最大通道差超过 1。需追溯头壳导出精度，未替换验收包。

## 2026-12-24 · 外部张嘴分层复核

- `workspace/tests/rust-jaw-n5a66mp1/smoothed` 为双模型 Rust 候选。对照 `workspace/tests/jaw-ui/direct/rust-ref-2qinqjmc`，先比标注签名和静止网格。固定原版矩阵后，以嘴宽归一，嘴角中点附近横向 ±0.75、纵向 ±0.55、深度 ±0.45 内平均误差，角色顺序 role-1_export、nren-12_preview。旧求解 5.510%、9.337%，热扩散 0.510%、0.335%，直接使用原始点 0.427%、0.334%。后者仅对照。先解决 nren 眼角离群、口周外误差，再决定权重接入。
- `workspace/tests/jaw-ui/direct/lip-refresh-69y2ii_j/eight-eqgotjav` 对照恢复包 `a4d5fa5015091c01`。输入同一批下唇协同后的位移，仅比较八点修正。后续支点、下颌和下唇求值需另用独立输入回归。

## 牙舌联动与舌头自运动（2026-12-24）

范围：用户确认「联动 + 舌头自运动（完整）」，即 P1 参考侧补齐牙舌 + P2 牙舌随颌联动接入运行时 + P3 11 个舌表情独立槽。完整方案、FaceIt 语义证据、代码改动清单、阻塞点与验收标准见 [蓝图：牙舌联动与舌头自运动方案](蓝图/牙舌联动与舌头自运动方案.md)。

已落地（编译通过，未验收）：`crates/model-core/src/loader/mouth.rs` 新增口腔部件几何提取；`src/cli.rs` 加 `--export-mouth-parts` 导出 `workspace/models/<key>/morphs/mouth-parts.json`（role-1：上牙 3367 / 下牙 3481 / 无舌；nren：上牙 4479 / 下牙 4951 / 舌 1186）；`crates/model-core/src/face/jaw_preview.rs` 加口腔刚体跟随段、`append` 改多区间、口腔数据走独立文件 `<ws>/tests/jaw-preview/<key>.mouth.json`；`crates/model-core/src/face/jaw_range.rs` 加幅度档 factors；`crates/viewport-render/src/backend/sculpt.rs` 接线 mouth parts。构建用 `cargo +1.100.0 build --locked --manifest-path projects/studio/Cargo.toml`，exit 0。

未完成：mouth.json 尚未放到已部署目录 `workspace/tests/jaw-preview/`；运行时未验证牙舌真的动；P1 参考侧（把牙舌几何送进 FaceIt、建 `faceit_upper_teeth`/`faceit_lower_teeth`/`faceit_tongue` 顶点组、采样 `DEF-teeth.B` 与 `DEF-tongue*` 矩阵、11 个舌表情求值）未开工；P3 槽位扩容 64→128 未做。

阻塞：role-1 的第 9 号支点参考对不上（已部署侧车 `grid[8].source.influence=0.36926302589526283`、pivot `[-0.000721772,0.004137760675530983,1.6243959928836216]`，sandbox 里三个 grid9.ref 的 influence 均不同）。nren 不受影响（fixture 与已部署侧车 sha 前缀同为 `B7E6D17EF853983D`）。候选出路见蓝图 §5：只补该支点参考（不碰已部署侧车）或从已部署侧车的头壳位移场做 Kabsch 刚体拟合反解。

约束：不得改动 `规范/八点动态嘴型约束定稿-V1.0.md` 冻结的 role-1 外部皮肤预览，不得重跑参考求值改已部署头壳姿态，不得动 `workspace/tests/jaw-preview/` 的签名链文件。

## role-1 八点约束对照（2026-12-23）

`python projects/studio/tools/lip_eight.py compare`。结果 `workspace/tests/jaw-ui/direct/lip-manual-rvtelwgp/eight-dfxbr8u4`。四档各三段对比修正前后法线方向与中央开口。140% GPU 中性帧对照上一版，见 `eight-vs-current.png`。未写正式预览。

## role-1 张嘴定稿复核（2026-12-23）

沿用下方环境，FACEIT_FIVE=final 生成四档各三段。`workspace/tests/jaw-ui/direct/lip-manual-rvtelwgp/release-kiiw2g28` 下 previous 保存旧预览，回退时先核对标注签名，旧包可能因标注更新失效。default、140、control 各 15 帧与选定两侧协同一致，readback/gpu 为已安装文件和当前模型副本复测。对照图 role-1-final.png。

## P1 五点轮廓对照（2026-12-23）

下方手工侧点环境设 FACEIT_LIP_MATCH=1、FACEIT_LIP_WEIGHTS=1、FACEIT_LIP_BAND=manual，FACEIT_FIVE 依次取 1、pucker、balance。用 lip_review.py 传隔离根目录及 --manual --five，按 7/73/6/72/8 追踪静止三角面材料点，侧点相对中央的深度与静止差取绝对均值。--manual --match --compare-five five-46-100-10-0-70-25 five-55-100-30-30-0-0 输出 role-1_export-five.png。前后三元组分别为 mouthFunnel 和 mouthPucker 的中央、两侧、嘴角增量百分比。复核中段嘴角及深度变化。

## P1 下唇侧点自适应过渡复测（2026-12-23）

在 `workspace/tests/jaw-ui/direct/lip-manual-rvtelwgp` 以最新 72 点和 `annotations/lip-sides.json` 运行 `faceit_reference.py`。修复中断编辑中循环引用未定义 `half` 的问题，改为逐顶点读取手工侧点产生的左右半宽。验证输出目录为 `workspace/tests/jaw-ui/direct/lip-manual-rvtelwgp/lip-auto`，FaceIt 后台求值通过，自动支点仍为 9，左右半宽为 0.28738577/0.27481511，338 个顶点进入过渡，三段匹配角度为 4.749°/9.245°/13.452°。未改正式权重、默认视口或原始 GLB。下一步仍需在隔离输出上做视觉和多表情逐顶点复核，再决定是否接入运行时。

## P1 下唇侧点编辑（2026-12-23）

`--face-annotation --size 1536` 对双模型出图，`lip_sides_save_roundtrip` 在独立副本修改 72、确认 73 并回读，检查原 72 点和正式绑定文件保持不变。下次在桌面核对吸附与手工位置，再试验权重约束。

## P1 下唇侧点（2026-12-23）

运行 `python -B projects/studio/tools/lip_guides.py workspace/tests/jaw-ui/direct/lip-guide-0ehri7m9`。取静止嘴宽 ±33% 处底色红绿差下降带，记录三角形与重心坐标。中央 74% 排除中心和侧点邻域，同贴图平均垂直误差按嘴宽计，三点折线、三点二次、五点折线、三点自然样条、五点自然样条依次为 role-1 5.09/1.36/1.76/2.04/0.69%，nren 1.73/7.01/1.26/6.00/2.27%。贴图代理需人工确认，张口只追踪原有姿态。

## P1 下唇左右权重与等开口对照（2026-12-23）

在 workspace/tests/jaw-ui/direct/lip-weight-fr3uz1ri 运行 lip_review.py --weights 和 --bands。65 截面同材料点 LBS 最大误差低于静止嘴宽 0.001%。FACEIT_LIP_WEIGHTS=1，FACEIT_LIP_BASE=lip-weight-fr3uz1ri，FACEIT_LIP_BAND 分别取 0.32、0.40。变形矩阵误差小于 1e-5，DEF-lip.B.L/R 总权重误差低于 5e-8。role-1 四档半程抬升原 C 为 44.85/43.45/42.26/41.22%，32% 为 39.12/37.83/36.76/35.85%，40% 为 37.44/36.13/35.05/34.15%，40% 档损失更多弧深。

FACEIT_LIP_MATCH=1 用张口量平方驱动 C 通道，三段分别匹配 140% 基准中央七截面。lip_review.py workspace/tests/jaw-ui/direct/lip-match-khfasfdy --match 核验中性帧及开口。补充的投影唇厚代理为 role-1 当前应用 23.87%、C 方案 22.32%、C+32% 22.43%，nren 当前应用 20.18%、C 方案 18.10%、C+32% 18.46%。该值取下唇内缘与 6 号标注邻域的投影高差，不能称为真实唇红厚度。已用 FaceIt 原版动作矩阵探针检查 mouthPucker、mouthShrugLower、mouthLowerDownLeft/Right、mouthSmileLeft/Right。32% 权重带只改变 DEF-lip.B.L/R，DEF-jaw 矩阵保持不变，最大位移幅度差 role-1 约 0.00005、nren 约 0.00016 个 Blender 单位。该探针仍是最大位移摘要，未替代逐顶点视觉验收。唇红外缘语义边界尚未可靠提取，正式权重变更前仍需专门的唇部标注或拓扑分区。

## P1 下唇分组测试（2026-12-23）

沿用下方环境，FACEIT_LIP_OUT 取 `workspace/tests/jaw-ui/direct/lip-round-pnsarpwh`。`lip_review.py` 传该目录及 0-0-0-0 45-45-45-0 45-90-30-0 75-90-45-0。140% role-1 分组与上轮中央开口 61.872/61.870，半程抬升占比 0.4226/0.4235，嘴角 P95 2.801/2.888。第 6 点邻域到内缘的投影高差仅作参考，不能替代唇厚。后续核实两侧到嘴角的曲率过渡。

## P1 下唇弧度对照（2026-12-23）

在自动幅度环境追加 FACEIT_LIP_OUT 指向 `workspace/tests/jaw-ui/direct/lip-z74c3c1q`。`projects/studio/tools/faceit_reference.py` 调用 `lip_trial.py`，排除会改变 DEF-jaw 的非唇部通道。`lip_review.py` 传输出目录和 f0d0 f0d30 f45d0 both45。嘴角间中央 64% 用 65 条竖截面最大空隙估计内缘。role-1 当前 140% 对 120% + both45，弧深 7.00→8.92，开口 54.46→53.75（单位均为静止嘴宽百分比）。继续核对中央与两侧过渡曲率和唇厚，不能用弧深替代圆润度。

## P1 最大张口切换（2026-12-23）

`projects/studio/tools/jaw_range.py workspace/tests/jaw-ui/direct/jaw-range-7r_pfmci --pack-only` 生成签名扩展包。GPU 自动滑块测试叠加 MODEL_BONES_JAW_RANGE，逐档对比 120 张参考图。jaw_preview_range_reload 用临时副本测试保存、恢复、旧偏好和损坏包。桌面检查固定 50% 时切档、手动支点、重启后偏好及回到 100%。

## P1 最大张口四档对照（2026-12-23）

在自动幅度实验中指定 FACEIT_RANGE_OUT 为 `workspace/tests/jaw-ui/direct` 下的独立目录，再将该目录传给 `projects/studio/tools/jaw_range.py`。本轮目录 `jaw-range-7r_pfmci`。对照 100/120/140/160%，role-1 下唇相对后缩占嘴宽 18.94/24.05/29.69/35.91%，nren 36.00/45.98/57.27/70.34%。以 0 号为原点按嘴宽归一，取三角形中心 |X|<0.55、Y 在 0.1 至 1.35、Z 在 -0.7 至 0.25，忽略叉积长度低于 1e-7 的面。相对静止法线偏转超过 90° 的面数分别 42/63/88/107 与 7/31/51/64。需进一步核实颏下表面折叠，法线变化不直接等同自交。

## P1 对照两个张嘴入口（2026-12-23）

用双模型工程副本，启用 MODEL_BONES_FACEIT_SERIES=1、MODEL_BONES_AUTO_JAW=1，分别不设置和设置 MODEL_BONES_JAW_SLIDER=1。自动 9 号正面、45°、90° 各五档 RGB 对照共 30 对无差异。桌面检查时先将控制器归零，调整 jawOpen，再拖动控制器检查优先级和归零恢复。原骨骼模式保留旧形态供对照。

## P1 自动匹配张口幅度（2026-12-23）

在既有校准及九点参考上启用 FACEIT_AMPLITUDE=1 和 FACEIT_MATCH_GAP=1。`projects/studio/tools/jaw_amplitude.py` 在等开口下限制下巴后缩、嘴角四档 P95 与最大拉伸，优先减少下唇相对后缩。用几何初值与 FaceIt 控制骨求值匹配 1/3、2/3、满幅，按主快照签名部署，人工偏好优先。101 档检查开口增量，半开口后缩占嘴宽分别从 9.47% 降至 8.35%、18.00% 降至 15.85%。

MODEL_BONES_STUDIO_WORKDIR 指向仓库 workspace，运行 model-core 的 jaw_preview 专项并包含 ignored。对比两模型七档逐顶点位移，检查 52、53、54、55、63、64 个正式形态下的回退。GPU 用 MODEL_BONES_FACEIT_SERIES=1 和 MODEL_BONES_AUTO_JAW=1 检查三视角五档，图见 `workspace/tests/jaw-ui/direct/auto-amplitude.png`。另验收鼠标拖动、跨模型切换与保存重启。

## P1 单独验证 24/25（2026-12-23）

jaw_hinge_trial.py prepare 生成 current、guarded 和历史双侧模拟 auto。FACEIT_HINGE_CASE 按组运行 faceit_reference.py，compare 校验默认支点与标注哈希。等开口线性对照下 role 双侧模拟后缩由 49.35% 降至 33.73%，nren 由 69.79% 降至 55.83%，原版满幅则分别升至 59.62%、77.30%。保留手动点并防止单侧调整扩大偏差。更新预览用 FACEIT_REFRESH_MODEL 隔离输入与旧试验。

## P1 耳前九点选择（2026-12-23）

在隔离区用 C 组参数另加 FACEIT_PIVOT_GRID=1 至 9，打包时给 jaw_preview.py 增加 FACEIT_PACK_GRID=1。用 MODEL_BONES_FACEIT_SERIES 与 MODEL_BONES_PIVOT_COMPARE 渲染全部候选。检查 V4、5、8、9 的侧脸，保存后重开并跨模型检查隔离。

## P1 支点与角度分离实验（2026-12-23）

在 jaw-ui 隔离区运行 faceit_reference.py。默认导出 A，FACEIT_MATCH_GAP=1 搭配 FACEIT_HEAD_DEPTH_TRIAL=1 导出 C，再搭配 FACEIT_ANGLE_ONLY=1 导出 B。jaw_pivot_compare.py 核验实际旋转中心。C 以 0/180 控制骨局部姿态插值匹配 A 开口，role、nren 下唇相对后缩分别由 50.1%、69.8% 嘴宽降至 26.2%、42.8%。jaw_preview.py 设置 FACEIT_MATCH_GAP=1 输出 V4。继续检查 nren 的 24/25 深度与耳前支点。

## P1 仅对照 FaceIt 张口皮肤（2026-12-23）

用 faceit_reference.py 默认输入和 jaw_preview.py 生成基准。检查 jaw_preview_reference_csr 和 MODEL_BONES_FACEIT_SERIES 三视角。隔离试验 FACEIT_HEAD_DEPTH_TRIAL 使用 24、25 中点和身体 head 深度。等唇中央开口量下 role、nren 相对后缩由嘴宽的 50.1%、69.8% 降至 32.9%、51.0%。继续核实真实支点位置和嘴角，不应用经验补偿。图见 workspace/tests/jaw-ui/direct/。

## P1 口腔内壁与牙唇穿插（按用户要求暂停）

V2 特写验收发现，头壳口裂拉开后，口腔内壁缺少连续覆盖，正面出现黑色缺口。先按真实部件拓扑区分口腔内壁、上下唇缘和牙齿，再对内壁使用局部刚性/柔性跟随，不用调整下牙位置掩盖。验收包括显示/隐藏下牙、正面/45°/侧面、0/25/50/75/100% 五档，以及口腔三角形翻面和边界空洞检查。

## P1 下颌连续轨迹（2026-12-23）

`MODEL_BONES_JAW_UI_FIXTURE=1` 下运行原型 tools/jaw_preview.py。热扩散动作投影到参考下颌场，焊接边扩散及短边梯度限制。候选旋转 12°，按下巴后移 0.20、下移 0.41 个嘴宽反求滑动。边中点在嘴角 0.16 嘴宽内且原长超过 0.001 嘴宽时计入。role 满幅 P95 1.580/1.735，最大 2.092/2.635，nren P95 1.623/1.671，最大 2.035/2.050。以 --morph-pose __studio_heat_jaw_v1 --weight 分五档，--yaw 0.6，输出 workspace/tests/jaw-ui/arc/jaw-five.png。MODEL_BONES_JAW_TRACE=1 核对下牙顶点 3481/4951。索引检查仍报 manager.rs 入口与 contact_guard 旧引用。

## P1 视口 jawOpen 热扩散预览（2026-12-23）

- `tools/jaw_preview.py` 从隔离测试数据生成 `workspace/tests/jaw-preview/<model>.json`，只保留 Rust Bone Heat + 72 点凸包候选的 jawOpen delta，并写入标注和 faceit-rig 哈希。
- `model-core/src/face/jaw_preview.rs` 加载快照时校验哈希、静止焊接网格和 raw-to-welded 映射。`viewport-render` 追加隐藏 CSR 形态槽，姿态面板切换时把 `[jaw angle, jaw translation]` 路由为预览形态权重并清零同名旧形态，失败回退原 Jaw。两项单测和 viewport-render 包检查通过。
- 仓库根构建明确用 cargo +1.100.0 build --locked --manifest-path projects/studio/Cargo.toml。MODEL_BONES_JAW_UI_FIXTURE=1 使用 tests/jaw-ui 副本，运行 heat_assets 时加 MODEL_BONES_PAIRED_EYES=1。参考姿态按 --rig-only、prepare、--paired 顺序生成，jaw_preview.py 生成快照后核对工程哈希。用 --input <glb> --morph-pose __studio_heat_jaw_v1 --out <dir> 验证 GPU。仍需 GUI 拖动验收。--check 会写根 artifacts，后续必须先备份。

## P1 眼周与凸包对照（2026-12-23）

- 两模型分别用 `faceit_reference.py` 追加 `--rig-only`，执行 `jaw_rig_trial.py prepare`，再用 `faceit_reference.py` 追加 `--paired`，均在独立 Blender 后台。原始 ref.json 保留。脚本位于 projects/studio/tools。
- 按下节测试命令分别设置 MODEL_BONES_HEAT_TRIAL 为 corners 和 reference 运行 heat_assets，然后取消该变量，设置 MODEL_BONES_PAIRED_EYES=1 运行 jaw_tests。执行 `jaw_rig_trial.py compare` 和 `jaw_rig_trial.py paired`，分开报告原始和统一眼周输入的基准。
- nren 的 35/41/42 号点触发眼周回退。仅还原原始眼角骨端时，原基准口周外误差为 1.958%，全部原版骨段时为 1.017%。两者均未证明原始深度正确。统一输入后优先核对剩余高误差顶点及闭眼姿态。

## P1 骨热扩散与面部凸包（2026-12-22）

- 在仓库根设置 MODEL_BONES_STUDIO_WORKDIR 为 workspace/tests/mouth5-guide 的绝对路径，运行 `cargo test --config 'profile.test.package.model-core.opt-level=3' --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib jaw_tests -- --include-ignored --test-threads=1`，再运行 `python -B projects/studio/tools/jaw_cross.py`。
- `heat_assets` 使用项目拟合骨段、静止帧、焊接映射和隔离标注，不读参考权重。按 Blender v5.2.3 meshlaplacian.cc 构造法线修正距离、可见热源、混合面积和余切矩阵。负边权置零、极小面阈值与预条件共轭梯度为实验差异。保存 heat-raw 和 heat 两组 JSON。后者用 FaceIt 2.3.62 凸包缩放 (2,1.1,1.2)，以 10 轮邻域平均近似边界平滑，未复刻 expand。
- role-1_export / nren-12_preview 满幅固定原版姿态下，嘴角 P95 从 6.370 / 9.264 降到 3.571 / 3.425，四项为 3.582 / 3.420。无凸包时口周外误差为嘴宽的 437.87% / 8.59%，加凸包后 0.146% / 6.583%。后者眼外角 41、42 的深度距嘴角中点约 2.8、2.9 倍嘴宽，需对照原版骨位和标注，不能直接判错。法线反向仅作筛查。

## jawOpen 交叉实验（2026-12-22）

运行 `replay_faceit_jaw` 后在仓库根执行 `python -B projects/studio/tools/jaw_cross.py`。按焊接网格去重，满幅张嘴，嘴角 0.16 嘴宽内邻边伸长 P95。role-1_export / nren-12_preview 已存 6.15/13.57，仅替换姿态 6.37/9.26，仅替换权重 3.33/4.22，原版 3.30/3.32。Rust 接原版输入的隔离候选仅替换 jawOpen，误差在稀疏阈值内。独立 12 轮邻边位移平滑降至 2.47/3.09，口周均差仍为嘴宽的 15.05%/17.71%，不可凭伸长降低定案。下一步重点检查姿态尺度、局部支点与嘴角体积，独立验证 mouthClose 组合和牙舌。

## FaceIt 原版对照（2026-12-22）

采用 Blender 作为开发基准，Rust 逐步独立对齐。复制两模型标注与正式分区及索引到 `workspace/tests/mouth5-guide`，以该绝对目录为 `MODEL_BONES_STUDIO_WORKDIR`，设 `MODEL_BONES_JAW_FRAMES=1`，运行下文 `jaw_asset_baseline`。对两个模型分别以 Blender 后台工厂设置运行项目 tools/faceit_reference.py，参数为插件目录与模型 stem。执行 model-core 忽略测试 `replay_faceit_jaw` 后运行项目 tools/faceit_compare.py。脚本仅保留本机。原版皮肤单网格，虹膜点近似眼轴参考，不含牙舌，A/D 及已存形态键 B 按终点插值，SHA C 实际五档。用上下唇标注各最近五点平均高度差插值匹配开口。role-1_export 与 nren-12_preview 的 A/B/C/D 嘴角邻边 P95 分别为 3.28/3.98/4.72/3.28 和 3.53/7.54/8.25/3.53。D 依赖 Blender 已求值矩阵及全权重。后续固定姿态替换权重、固定权重替换姿态，复核控制器尺度与四项截断，补齐牙舌，避免重复驱动。

## 头部 P1.2 · 标注引导口裂端点（2026-12-22）

在独立工作目录 `workspace/tests/jaw-guided` 复制工程索引及两份 `annotations/faceit-landmarks.json`，用下节相同命令切换工作目录对照。只引入面部点，未加载用户手刷权重。口周四点校验通过后从原有切片中保留连续可信区间，绑定缓存规则 7 纳入有效端点。role-1_export 切片 13→12，最大有效间距 0.0445→0.0041，规则区跨端点标签跳变边 414→24，最终下颌有效点 2126→2446。nren-12_preview 保留 39 片、24 条及 3326 点。分区边数不是变形质量评分。后续用完整工程副本执行五档张嘴、嘴角伸长及上唇位移验证。

## 头部 P1 · 下颌与口裂诊断（2026-12-22）

按[分区域选型规范](规范/分区域蒙皮权重算法规范-V1.0.md)固定骨架与网格。在仓库根先创建隔离目录 `workspace/tests/jaw-p1`，设置 `MODEL_BONES_STUDIO_WORKDIR` 为其绝对路径，`MODEL_BONES_JAW_TRACE=1`，运行 `cargo test --locked --manifest-path projects/studio/Cargo.toml -p model-core --lib jaw_asset_baseline -- --ignored --nocapture`。使用 `load_glb_profiled` 重算，不代表用户当前工程手刷权重。

| GLB | 初始 → 首次限制后 → 面部及眉部后 → 末次限制后 → 最终的下颌权重 > 1e-6 顶点数 | 唇缝切片数 / 交换数 | 规则区跨端点标签跳变边 |
|---|---|---|---|
| nren-12_preview | 22167 → 4273 → 3351 → 3326 → 3326 | 39 / 0 | 24 |
| role-1_export | 9726 → 2453 → 3609 → 2126 → 2126 | 13 / 1 | 414 |

两模型最终权重非负有限、逐点和误差小于 1e-5。统计范围是整个身体网格，标签跳变不等于错误边。role-1_export 负 X 端首片间距 0.0445，次片 0.0022，首片发生上下交换。下一步保留原解，将首片与相邻切片叠加到网格，核对唇缘、嘴角定位、下颌轴与原工程标注。分别只改变端点采样和末次限制，比较嘴角真实邻边伸长及颏下折叠，执行五档张嘴三视角验收。避免恢复旧的下巴半径强制补权。

## V1.6 局部标注验收（2026-12-22）

- [x] 手部裁剪补同侧前臂，复用线程内检测器与手部渲染快照。左右手重试、按组补缺失、低置信度关节交界辅助。
- [x] `local_preview_timing` 在 nren 副本单次测得双手 37.28 秒，面部加双手串行 76.15 秒、并行 38.35 秒，42 点最大差值 0。限只读预览，两路上限。
- [ ] 独立排查 `--check` 镜像语义与姿态探针，补人工真值定位误差、跨显卡耗时与显存峰值。身体仍整组推理，未提供独立肢体按钮。

## 2026-12-22 统一正式分区 V1.5

- 依据[分区规范](规范/身体分区与蒙皮权重规范-V1.0.md)验证首次导入、重开、临时草稿、确认、过期提交。使用 `nren-12_preview` 与 `role-1_export`，从视口项目运行 `cargo test --locked -p model-core --lib partition_roundtrip -- --include-ignored --nocapture`。比较 45863 / 26575 个主体标签、骨架首尾和每个权重槽，普通重开不改分区文件。
- 面部复现用独立的 `workspace/tests` 工作目录，设置 `MODEL_BONES_STUDIO_WORKDIR`，保留模型对应索引、身体标注与正式分区副本。原问题中有无人工分区的失败帧哈希一致。用 `--auto-detect-face` 检查 52 个形态键、8 个校准键及分区文件字节一致性。另用空工程检查首次自动保存。
- 验证手部提示从同侧手与前臂边界产生，缺乏几何依据时不伪造腕点。后续按修订验证长任务写回、受影响区域提示和局部重算。局部结果与完整重绑等价前保留完整重绑。状态见 [STATUS](STATUS.md)。

## 2026-12-22 分区共用主视口 V1.4

- 实窗检查顶部查看、右侧抽屉、原对象独显、原生围栏拖动和镜像笔刷。常规 226 项、分区 4 项、双模型重载通过。独立模型检查仍有骨架结构及姿态失败，探针 15/17。未改动骨架和阈值。

## 2026-12-22 编辑模式分区迁移（V1.3 历史）

- 正常打开由 `request_binding` 直接加载。`for_edit` 复用当前主体和分区标签。`load_partition_candidate` 先计算，`install_candidate` 完成资源准备后调用 `Record::publish`，备份至模型工程的 `segmentation/backups/`。不写回 GLB。
- 225 项常规及 4 项 UI 专项通过。单独运行 `partition_roundtrip` 时不设置外部工作目录，让测试自建隔离目录。两套模型分别重读 45863 和 26575 个标签，无效候选未改正式记录。
- `workspace/tests/partition-pan-check/state2.png` 记录对象独显与 S 建环，`workspace/tests/region-edit-verify/state9.png` 记录重算返回，核实备份 45863 条权重。自动标注期间工具互斥。`--check` 仍报骨架及姿态 15/17，三份原报告未变。

## 2026-12-22 手动分区轮廓与高清验证

- `brush_trace` 重放 176487 顶点模型。旧版 3521 个标签全部保留，新版 3537 个。切至 1280 后检查轮廓透明度、背景起笔和取消还原。离屏图见 `workspace/tests/paint-profile/partition-hd.png`。
- `thigh_fence` 在 1280 下逐个检查变更顶点的围栏侧和左右标签。`auto_arm`、`discrete_boundary` 同跑。常规 225 项通过，28 项忽略，其中另跑上述 4 项通过。格式检查及调试构建通过。
- 隔离 `--check` 仍报草稿骨架与姿态检查失败，探针 15/17，正式三份报告哈希未变。桌面复核需对照原图放大视角，分别检查轮廓外起笔、围栏两侧和旋转松手后的清晰度。

### 2026-12-21 分区笔刷性能验证

在独立工作目录运行 `cargo +1.100.0 test --bin studio brush_trace -- --ignored --nocapture`。nren-12_preview 第二个部件，镜像开启、无围栏，40 组每组 4 次采样和一次绘制，调试版平均 113.22 → 1.41 ms，不含窗口合成和收笔。标签摘要 341358093867120496 保持一致。另测双臂围栏与手部保护，常规测试 221 项通过。

### 2026-12-21 单围栏验证

使用 `tools/inspect_mode_local.py`（视口项目）对比无围栏和前臂双侧围栏，验证上臂标签增加、手部不变和 X 删除。躯干盆骨规则见 `pelvis_only_yields_up_to_fence`。221 项常规测试通过，隔离 --check 仍有镜像语义与颈部转动历史失败。

### 2026-12-21 圆环调整验证

`locked_sections` 检查不同截面方向、相邻壳体及开口。独立窗口在 nren-12_preview 第二个网格验证腰部、前臂及镜像、顶部 −15° 输入和右小腿点选。后续以 A-pose 实模补测跨部件连接处。

### 2026-12-21 manual-partition 首版验证

- 原始读取、确认门控、独立 WGPU 预览、按部件选身体、手工分区与单文件原子快照已接入。隔离窗口实测两部件、隐藏服饰、草稿恢复、15 区候选和镜像腕环。双模型 `partition_roundtrip` 校验 45863 / 26575 个标签，常规测试 217 通过。独立 `--check` 原有镜像及颈部问题仍在。
- 后续补充合并对象内部的主体排除、自动放环、按当前区域重新识别、复杂姿态和异常拓扑复核。继续核对旧工程手绘权重和原始蒙皮模型。索引检查受其他项目缺失路径影响，勿恢复用户删除的文件。

### 2026-12-21 视口分区着色回归

- 216 项常规测试通过，23 项忽略。另跑 `skin_pick_visible_body_on_both_models`，检查着色改变输出、拾取 ID 不变、关闭后逐字节恢复。空工程 `--check` 仍有镜像与颈部转动失败，姿态检查通过 15/17。

### 2026-12-21 方案 C 首轮实施

- 新增 `projects/studio/crates/model-core/src/loader/regions/coarse.rs`，接入主体网格、BodyPix 票、拓扑邻接和同侧手部连通遮罩。`LoadedCharacter` 保存粗分区，最终 `BodyRegionMap` 复用粗证据。
- `src/hand/capture.rs` 使用粗分区辅助腕掌定位和离屏遮罩，保留原有手性、21 点、落网格和指链校验。`src/pose_detect` 对粗分区冲突降低候选置信度。新版已看到 role-1_export 左右各 21 点，nren-12_preview 的左右 21 点为旧版基线，新版长测未完成。
- 规范升级为 V1.1，明确粗分区辅助标注、标注确定骨架、骨架校准精分区、精分区约束权重。完整长测因 MediaPipe 外部日志连接超时停止，待后续专项性能验证。

### 2026-12-21 身体分区和权重解耦验证

- 移除手部混合范围对顶点标签的强制覆盖。截面与左右校验单测、工作区库和应用 215 项测试通过，22 项忽略。`region_motion` 的 `wrist_labels_track_the_joint_on_both_models` 在隔离工程使用 nren-12_preview、role-1_export 既有身体标注验证四腕。空工程 role-1_export 左腕距离最近顶点约 0.985 个前臂长度，无法验证有效切口。
- 空工程 `--check` 骨架和姿态仍报错，蒙皮、姿态报告与上轮空工程哈希相同，仓库三份报告未覆盖。实测标签位置不代表屏幕轮廓完全对称。

### 2026-12-21 检查器区域回归

- `STUDIO_UI_PREVIEW=region` 截图核对单行三标签、15 区计数、对象树样式。`cargo test --locked --workspace --lib --bins` 通过 214、忽略 22。额外运行 `skin_pick_visible_body_on_both_models`，验证 nren-12_preview 和 role-1_export 的区域全隐、恢复及对象过滤。
- 独立输出 `--check` 蒙皮通过，镜像误差 0.3799 超过 0.1403，姿态 26/28，左右手最大拉伸 7.88、2.68 倍超过 2.5 倍。新生成报告与仓库既有报告不同，未覆盖仓库原件。未改求解器与验收阈值。

### 2026-12-21 工程目录回归

构建与工作区常规测试 213 通过、31 忽略；另选跑 `painted_round_trip`、`stale_live_source_does_not_block_the_bake` 和 `regenerate_live`，3 项均通过。验证两个模型目录只留 GLB、权重重载和导出、修形备份与空暂存目录清理。索引检查及导航工具 13 项测试通过；弹窗最终文案未重新截图。

用 `cargo test --locked --workspace` 覆盖规范化路径、模型替换、文件锁、编辑往返与回滚。用隔离工作目录及 GLB 副本验证不可写目录和同路径内容变化的 AlertDialog。未导入旧编辑数据的 nren-12_preview 执行 `--check` 记录到左右镜像语义异常、neck_turn 失败，姿态 15/17，手指骨缺失跳过手指测试。保留原有阈值与三份报告，后续单独检查空工程初始骨架。

> **本文定位：** 执行档案 —— 记录每个任务「怎么做、验证依据是什么、结果如何」。功能当前状态以 [STATUS.md](STATUS.md) 为唯一事实源，本文不再维护状态结论。已完成任务保留完成条件与证据链接，供追溯；未完成任务保留完整细节。

**状态基准：** 见 [STATUS.md](STATUS.md)（本文件不单独维护）
**文档地图：** 冻结契约见 [规范/](规范/README.md)，未完成方案见 [蓝图/](蓝图/README.md)，历史过程见 [归档/](归档/README.md)，决策理由见 [决策记录/](决策记录/README.md)。
**当前测试资产：** Blender 场景 `D:\code\course\人物\nren-12.blend`
**原则：** 先完成可重复的主体绑定闭环，再扩展面部、衣物、长发和导出。

### 2026-12-21 脚本落位固定目录

- 规则：新建脚本只落 `tools/`（仓库级）或 `projects/*/tools/`（项目级），`assets/`、`artifacts/`、项目根目录与源码目录不放脚本，产物仍写各自产物目录。口径见 [脚本落位规范](规范/脚本落位规范-V1.0.md)，取舍见 [ADR-008](决策记录/ADR-008-脚本落位与固定目录.md)。
- 归位：语音项目的模型准备脚本移到项目 `tools/` 目录，模型根改为相对脚本上两级解析；`projects/ui-design/controller-example-assets/build-parts.ps1` 移到 `projects/ui-design/tools/build-parts.ps1`，产物仍写回 controller-example-assets。两处文档引用同步改写。
- 校验：`tools/ai-index/src/layout.rs` 新增脚本落位检查并挂进 `ai-index check`，扩展名 ps1、py、sh、bat、cmd、js、cjs、mjs 越界即报「脚本落位违规」并返回非零，例外只有设计稿的 demo.js。
- 验证：`cargo test --locked --manifest-path tools/ai-index/Cargo.toml` 中新增 script_placement_is_enforced 通过，另有项目路由用例因并发中的视口改动未同步映射而失败，与本次改动无关。`tools\bin\ai-index.exe check --all` 只剩视口索引过期的既有失败；在视口产物目录放一个临时 py 后 check 立即报落位违规，验证后已删除。

### 2026-12-21 工具脚本不入库

- 规则：脚本只留本地，不随库上传。`.gitignore` 排除 `tools/` 下除索引工具源码外的全部内容与 `projects/*/tools/` 整个目录，`tools/ai-index/` 的 Rust 源码继续入库。已在库的 15 个脚本用 git rm --cached 从索引移除，工作区文件全部保留。
- 校验：`tools/ai-index/src/layout.rs` 增加 git 索引检查，脚本仍在索引里即报「脚本仍在 git 索引」并返回非零。普通 git add 会被忽略规则挡下，强行使其入库时 check 点名报错。
- 文档：根 AGENTS.md、`.ai/INDEX.md` 的构建命令改用 cargo（build-ai-index.ps1 只留本地），设计稿路由去掉本地脚本行并移到项目 AGENTS.md，规范与 ADR-008 记录不入库口径。
- 验证：`cargo test --locked --manifest-path tools/ai-index/Cargo.toml` 新增 tracked_scripts_are_reported 与 repo_scripts_stay_untracked 通过；`tools\bin\ai-index.exe check --all` 无脚本相关失败，只剩视口索引过期的既有失败。

### 2026-12-20 标注骨架分区与前臂隔离

- 先根据已有标注生成骨段并划分主体顶点。可选的同名 .body-regions.json 存每顶点 24 通道票，签名或票数不符退回几何。局部求解后统一约束上肢，保留肩、肘、腕过渡，缓存规则升至 5。原始绑定不改权重。
- 在 projects/studio 运行 `cargo test --locked -p model-core --test region_motion -- --ignored --nocapture`。三角色分别测试纯标注几何、自适应加票、模板加票，左右前臂各转 90°。role-1_export 原模板路径胯部 1138 点中左右分别有 64、69 点受影响，三种路径修正后均为零。前臂同时检查实际位移。
- 可选离线推理入口为 tools/bodypix/infer.cjs，参数依次为本地 BodyPix 权重目录及一个或多个已标注的 GLB。需配置 tools/bodypix/package.json 的依赖。无需在视口运行期启动 Node。
- 编辑模式权重笔刷（2026-12-21 确认）。打开面板并选中变形骨后，先按 Ctrl 再按左键才能涂抹或擦除。普通左键选骨或旋转，Shift 平移，收起面板后 Ctrl + 左键查询顶点。无效目标显示灰色虚线，悬停灰圈，准备时高亮，起笔后加粗，擦除用警告色。
- 起笔锁定目标、笔型、半径、力度和衰减。松开 Ctrl 或左键、出视口、失焦、换骨或关闭面板时结算，重新按 Ctrl 不续刷。右键等回传完整后取消整笔。清除当前骨须二次确认，单独算一步。
- 面板打开时 Ctrl + Z / Ctrl + Shift + Z 仅操作权重，按钮显示可撤销和恢复笔数。按编号合并同笔顶点的首次与最终四槽，空笔不入栈，新有效笔清除恢复分支。最多 100 笔，跨骨和收起面板保留，成功换模型或重算绑定时清空。保存与 GLB 导出另行规划。
- 验收用 `cargo test --locked --workspace --lib --bins brush`，实模拖刷后单击，核对撤销和恢复计数以及热图。检查 GPU 逐顶点写入只覆盖权重和关节，保留位置、法线、材质及部件编号。

### 2026-12-20 SMPL-X Neutral 实模接入

- 本地 NPZ 经 `tools/convert_smplx.py` 转换为 `assets/smplx/neutral.smplx.json`，原件与派生模板均由 Git 忽略。宿主 auto 优先兼容原绑定，其次模板，最后自适应。smplx 强制模板，显式路径优先。原始绑定和自适应不读取模板。
- 首轮纯模板出现对侧腿漂移和腕部拉伸。迁移后对含手、指、腿影响的区域使用目标几何约束，脊柱混合保留 25% 模板权重。下巴补强限制在下颌边界内，缓存规则升至 4。
- 在 `projects/studio` 运行 `cargo test --locked -p model-core --test binding_modes -- --ignored --nocapture` 和 `cargo test --locked -p studio binding_cli -- --include-ignored`。三个模型都执行全套 CPU 权重与动作探针，测试只断言迁移生效、隔离、拉伸、下颌和躯干等项。nren-12_preview 全通过。两个 role-1 缺眉骨，role-1 缺手部伴随文件，role-1_export 右拇指对掌仍有 21/215 个采样点穿入。

### 2026-12-20 蒙皮来源、低位手指和独立 GLB 回读

- 在 `projects/studio` 下使用 `--input <GLB> --binding auto|original|smplx|adaptive`。自动选择先尝试兼容的 SHA 原蒙皮，再尝试显式提供的模板，最后按角色标注自适应求解。强制模式失败直接报错。原始模式要求 SHA 关节名、层级、刚性静止矩阵、逆绑定和每顶点最多四个影响兼容。显示骨尾长度由草稿估计。
- 用带 NumPy 的 Python 运行 `python tools/convert_smplx.py SMPLX_NEUTRAL.npz neutral.smplx.json`，启动时加 `--smplx-template neutral.smplx.json`。模板采用分段拟合与最近三角形插值。未提供官方模板，本次仅使用合成数据。应用启动选择和库接口 `loader::load_glb_with_binding` 分离，外部绑定绕过自适应缓存。自适应缓存规则版本升至 2。
- 在同目录运行 `cargo test --locked -p model-core --test hand_motion --test binding_modes -- --include-ignored`。role-1 和 role-1_export 共 20 个指尖采样通过抬手测试。导出版原 12 mm 选区左 1,554、右 1,657 个顶点均无骨盆及大腿权重。role-1_export 和 nren-12_preview 导出到无伴随文件路径，再按骨名逐顶点比对权重。
- 加 `--check-binding` 运行 CPU 蒙皮和动作检查。role-1_export 两项下颌失败与 Git HEAD 基线一致。基线双手缺末节样本，修复后可测，拇指对掌时左右分别有 15/222、23/215 个远端顶点穿入掌面。保留失败退出码。

### 2026-12-20 指根校正、分级复检与保存恢复

- 四指按掌法线求厚度，拇指采用自身出指方向。外侧点增加三条射线和同指下一关节约束。拖动只复测受影响区域，按点合并，重新检查跨链结构。确认保护只抑制建议和不确定提示，不屏蔽明确错误；移动后失效，Esc 恢复。
- 历史同时记录坐标、确认、识别来源、面部草稿、手部待补与部件改派。保存失败检查恢复文件、备份、修形和渲染重载，原错误与恢复错误同时报告。
- 在 `projects/studio` 运行 `cargo test --locked --workspace -- annotation correction modes:: history:: detection_draft sidecar_roundtrip regen::` 和 `cargo test --locked --workspace -- --ignored correction_real_meshes annotation_gpu_and_save real_finger_roots --nocapture`。两款角色四指指根均可求出候选，role-1_export 右拇指过厚仍保留核对。GPU 副本验证手指和面部确认重开，回滚使用隔离故障测试；实机交互仍待验。

### 2026-12-20 标注连续编辑

- 保存成功以重载的坐标建立基线，取消恢复基线；两者清理本轮历史、选择、警告、部件与手部临时状态，保留标注模式、页面和分组显示。失败保留草稿。换模型、切换模式与关闭窗口仍走原有退出检查。
- `cargo test --locked -p studio -- app::annotations::session` 覆盖保存后再修改、取消恢复、分组过滤保留和退出隐藏；桌面按钮实机待验。

### 2026-12-20 标注几何校正

- 标注模式收起后，准星下方打开校正。检测只读，批量更改一次进入撤销历史，保存复用原重算事务。手动点默认保护；不可靠截面和口眼歧义留给人工复核。几何距离按主体身高归一化，避免大尺度模型躯干射线过短。
- 在 `projects/studio` 下运行 `cargo test --locked --workspace -- correction annotation`；真实样本运行 `cargo test --locked -p studio -- --ignored correction_real_meshes annotation_gpu_and_save --nocapture`。实测两款角色骨盆与三段脊柱复查在容差内、面部有校正、人工点未覆盖，另用隔离副本测试 GPU 保存重开。实机还需检查双图标、高 DPI 命中、拖动和撤销。


### 2026-12-19 · GLB 系统文件选择

两个入口复用 open_model_picker，独立进程隔离旧版选框崩溃风险，选中后沿用 open_model_path。视口项目执行 `cargo test --locked -p studio model_`：6 通过，1 项标注样本测试忽略。已检查 Windows 选框实例和过滤器；待在界面实测跨盘打开真实 GLB、取消保留当前模型。

### 2026-12-19 · [GLB 加载 S2](蓝图/GLB渐进加载与缓存方案.md) 首帧实验

在 projects/studio 下，RTX 3050 Laptop，开发构建。启动测量设置 MBS_LOAD_PROFILE=1、MBS_FIRST_FRAME_ONLY=1、STUDIO_WINDOW_SIZE=1200x760，用 cargo run --locked -- --input 加模型路径。只测渲染线程开始准备模型到首次 surface present 返回，不含进程前置启动、屏幕扫描、报告写盘及自动识别；每次新进程，非清系统缓存。

| assets/characters/ 下模型 | 三轮桌面首帧 ms | 中位 ms | 同设备切换交互首帧 ms |
|---|---|---:|---:|
| role-1.glb | 890 / 787 / 767 | 787 | 278 |
| role-1_export.glb | 840 / 975 / 899 | 899 | 385 |
| nren-12_preview.glb | 1029 / 1064 / 1109 | 1064 | 435 |

- 修复前 role-1 首次 15870 ms；另一次静止窗口等待，取消时打印 readback，非 present。GPU 上下文原先只在布局时接收；16 ms 轮询接到句柄后唤醒布局，修复后九次均为 present。
- 交互基准：cargo run --locked -p viewport-render --example geometry_profile -- 后接 GLB 路径。1280² 离屏交互帧包含 GPU 回读，不含 UI 线程排队。MBS_SWAP_STRESS=1 依次传 role-1、nren-12_preview、role-1_export、role-1；首个含设备初始化 827 ms，其余如表。旋转缩放后画面变化、四点拾取有命中、隐藏后全零。末帧 d9ddde81dc3e22fd 与独立完整加载一致。取消在图像批次间检查，已进入的解码或形态解析可结束，但不再发布；保存/识别写入期间限制换模。
- 不取消时按表中顺序跑完整交互基准，首帧 870 / 296 / 439 ms，最终帧 1275 / 8388 / 29795 ms，形态键 0 / 52 / 52。后两模型形态键在 888 / 1306 ms 就绪。这轮与构建有重叠，不能视作稳定吞吐或缓存测试。
- cargo build --locked 通过；model-core 78、viewport-render 13（另 10 忽略）、model_open 筛选 3 通过。ai-index update/check 通过。实际窗口只自动测首次呈现，未人工验收长时间操作、全部光照或保存流程。独立启动的设备创建、首帧前的骨架和权重求解、旧批次占用解码名额仍是后续优化点。

### 2026-12-19 · [GLB 加载 S0/S1](蓝图/GLB渐进加载与缓存方案.md) 实验

在 projects/studio 下设置 $env:MBS_LOAD_PROFILE='1'，运行 `cargo run --locked -p viewport-render --example load_profile -- ../../assets/characters/role-1.glb ../../assets/characters/role-1_export.glb ../../assets/characters/nren-12_preview.glb`，发布对照加 --release。库实机测试设置 $env:MODEL_BONES_STUDIO_ROOT=(Resolve-Path ../..).Path，执行 `cargo test --locked -p viewport-render --lib native_vs_upscaled -- --ignored --nocapture`。

- RTX 3050 Laptop，固定相机 256² 标准模式，首个模型创建设备，后两次在同一设备换模。各组仅一次，含 GPU 回读，不含进程启动、GUI 和自动识别；编译和测试负载有波动，数字不作冷热缓存或正式验收结论。
- 按命令顺序，原 dev 总耗时 34893 / 39701 / 57747 ms；解码缩放 20617 / 17587 / 27637 ms，预览补偿 11265 / 18941 / 24102 ms。去冗余后 dev 3472 / 14640 / 37378 ms；再把两个库调至 opt-level 2 后 1744 / 6877 / 25010 ms。独立 release 1834 / 14521 / 28292 ms（有并行构建负载）。不能从单次数据推断 release 比 dev 慢。
- 后两模型颜色+深度指纹与基线相同。role-1 原生 2K 对旧 4K 放大，深度一致，前景 RGB 平均绝对差 0.1626/255，峰值 5/255。库测试 model-core 78 通过、viewport-render 11 通过 10 忽略，其中上述 GPU 对照单独运行通过。nren-12 本次三模型基准未复现旧 face-shot 的异常退出，不代表旧命令故障已定位。
- 下轮重点：隔离大图解码与滤波用时，独立测 GUI 首次呈现，加入渐进几何及取消、分辨率池和复开缓存。

## 标注优化 · 2026-12-19

- 检查器与标注面板共用固定文字层级，详见[样式规范 §6](规范/UI-样式规范-gpui-kit-1.0.md)。收起按钮距视口上沿 152 逻辑像素，短窗口限位。切换模式保留未保存草稿，取消与保存使用原面板底栏；回归检查包括收起按钮位置和模式循环。

- 对象级绑定：由 GLB 源节点聚合面板列表，改派、解除和保存展开至各网格分段。同名独立对象以节点编号区分。实模专项 `cargo test --locked -p studio nren_body_panel_is_one_object -- --ignored --nocapture`：nren-12_preview 主体列表 1 行，节点 0，分段 0、1，45,863 顶点、74,293 三角面。工作区回归 122 通过；同名对象保存重读和多分段改派均有测试。

- 对齐[标注面板设计稿](projects/ui-design/模型标注分组-设计稿.html)，以模式选择和 Tab 取代独立顶栏按钮。GPUI 与 Windows 原生子窗口共用模式切换。回归用例 `mode_menu_and_tab_cycle_agree`；`role_teeth_are_bound_without_manual_confirmation` 使用项目角色复核上牙和下牙的真实刚性权重。

- [已确认的需求与验收步骤](蓝图/模型标注优化需求设计.md)。视口识别与 CLI 共用身体、面部候选构造。手部复用同轮 Pose 锚点，按模型高度和腕到指端距离定框，同帧深度映射回 SHA。指骨数量变化时重建叠加层源缓冲。
- 在 `projects/studio` 运行 `cargo test --locked --workspace`；真实资产另跑 `cargo test --locked -p studio annotation_tests:: -- --ignored --test-threads=1 --nocapture` 及 `cargo test --locked -p studio hand::capture -- --include-ignored --nocapture`，使用隔离副本做写盘测试。
- 首次绑定：nren-12_preview 左右各 21 点，30 根指骨全部有权重，CPU 握拳移动 1357 / 1168 个顶点。role-1_export 左手 15 根指骨有权重，移动 1740 个顶点；右手候选未通过左右/深度复核（第 18 号点），保留人工纠偏路径。未实测窗口缩放、鼠标框选、手工改派全过程及串指程度。

## P0：导入真实人物模型并完成规范评估、骨架标准（已完成 → 见 [STATUS.md](STATUS.md)）

- [x] **检查 Rust + GPUI Kit + WGPU 视口技术链路** — 已满足：两阶段原型（测试立方体、真实人物网格）均通过 GPU readback → CPU → GPUI 显示，基本集成可行；结论与设备见 [视口原型说明](projects/studio/README.md)。
- [x] **导入真实人物模型并建立安全工作副本** — 已满足：原件复制到 `assets/characters/nren-12_working.blend`（SHA-256 一致），导出 `nren-12_preview.glb`（16 网格）接入视口；资产哈希见 [模型资产清单](assets/characters/nren-12.manifest.json)，截图见 [真实模型视口截图](projects/studio/artifacts/nren-12-glb-in-studio.png)。模型来源/授权待补录。
- [x] **基于真实模型确认规范并确定项目内部骨架约定** — 已满足：冻结 SHA Skeleton 1.0（右手 +Z-up、-Y 朝前、角色左 +X、T-Pose、26 骨），详见 [骨架约定](规范/SHA-V1-骨架约定.md)；模型结论为「可进入绑定原型，带拓扑/接缝/尺寸 warning」。检查报告已归档：[Blender 模型规范检查报告](归档/Blender模型规范检查报告.md)。标注流程约定见 [P1 关节候选与人工标注流程](蓝图/P1-关节候选标注流程.md)；具体运行时与物理身高留到 P3 定标阶段。

## P1：完成主体骨架与蒙皮原型

**2026-12-14 优先级重排：** 为先打通端到端管道，P1 关键路径改为「Studio 内生成草稿骨架 → 简化自动权重 → WGPU 蒙皮与姿态操控 → 姿态语义回归」。标注确认闭环（选择/拖动/补删/确认/保存重开）整体延后到管道走通之后；在此之前，Studio 直接从算法候选生成**明确标记为 draft 的骨架**。这是有记录的原型捷径，不是标准变更：SHA Skeleton 1.0 与《P1 关节候选标注流程》的数据约定不变，「未确认候选不能生成最终骨架」的门槛在标注闭环回归后恢复。变形质量问题（头颈接缝、肘膝折叠）继续记为 warning，不阻塞管道；但管道正确性（权重确实驱动网格、左右语义正确、无网格爆炸）必须验证，否则「走通」不可信。

- [x] **P1-1 在 Studio 内生成草稿骨架** — 已满足：`src/skeleton.rs` 从 26 候选点构建层级/bind/局部轴，`--check` 8/8 结构检查通过（23 变形、镜像不对称 0.012、轴正交 4e-7）。偏差与候选生成器修正细节见 [执行档案](归档/TODO-已完成项执行记录.md)。报告 `artifacts/p1-1-draft-rig-report.txt`。
- [x] **P1-2 主体自动权重（简化版先行）** — 已满足：`src/skinning.rs` 的 `WeightSolver` + `NearestSegmentSolver`，`--check` 13/13（7 结构 + 6 区域主导 100%）。求解器细节见 [执行档案](归档/TODO-已完成项执行记录.md)。报告 `artifacts/p1-2-weights-report.txt`。
- [x] **P1-3 WGPU 蒙皮与姿态操控** — 已满足：`src/pose.rs` + `src/character.wgsl` + `gpu_renderer.rs` 实现 4 影响 LBS、点击拾取骨、Alt+拖动旋转、复位；中立姿态自检一致，GUI 探针点击像素变化 0.4%。实现细节见 [执行档案](归档/TODO-已完成项执行记录.md)。
- [x] **P1-4 姿态语义回归** — 已满足：`src/pose.rs::run_probes` 9 探针 + 3 镜像断言 12/12 通过，数值与 Blender 参考高度吻合。探针表见 [执行档案](归档/TODO-已完成项执行记录.md)。报告 `artifacts/p1-4-probe-report.txt`。
- [x] **蒙皮权重腿部左右隔离修复（2026-12-17）** — 已满足：`rig/skinning.rs` 新增 `LegBands`，在平滑之后按髋/膝/踝/趾分带投影重算腿链权重（中线仅裆部窄带过渡，对侧腿骨清零）；`p1-2` 新增 left/right leg isolation 断言（对侧最大 0、大腿中段 min 1.0），`p1-4` 新增左右髋/膝隔离零漂移断言。问题记录与根因见 `artifacts/蒙皮权重问题汇总-2026-12-17.md`，修复后产物 `artifacts/nren-12-sha-legs.glb`。

### P1 延后项（管道走通后回归）

- [ ] **算法给出关节候选，用户可手动修正（标注确认闭环）**
  - 输入经用户确认的主体网格、角色前向/上向和左右侧；先以角色高度 `H` 归一化，生成肩、肘、腕、髋、膝、踝及中轴关节候选和置信度。
  - 在 Studio 中显示候选点与骨架连线；用户可选择关节、拖动位置、手动新增/删除、切换左右标记，并逐项确认。
  - 低置信度或检测失败时允许从空标注手动放点；未确认候选不能直接生成最终骨架。
  - 保存源网格标识、坐标约定、算法候选、人工改动和确认状态，保证关闭重开后可继续编辑。
  - 点位必须只依据主体身体网格计算，衣服/头发/附件不得混入定位输入；视口需支持部件显隐及深度遮挡或 X-Ray 显示，避免后叠加标记造成“点浮在衣服/头发上”的假象。身体关节点按身体表面距离提示异常；`root` 按双脚支撑中点和地面高度单独校验。
  - 完成条件：同一输入可重复得到相同候选；人工改点/补点/确认可保存；确认结果可供下一步生成 SHA Skeleton 1.0。
  - 当前状态：已构建并运行从指定主体 GLB 网格生成 26 个低置信度候选、叠加到视口的第一版；位置仍主要来自归一化 T-Pose 比例，不能视为识别精度通过。首轮 Blender 近邻核对确认点位计算只取身体网格；视口已读回深度缓冲，用银色环/暗色中心标出被模型表面遮挡的候选。选择、拖动/坐标修正、部件显隐、补删、确认和保存/重开尚未实现。**此闭环延后执行；候选生成器保留，并作为 P1-1 草稿骨架的输入。**
  - 交互和数据约定：[P1 关节候选与人工标注流程](蓝图/P1-关节候选标注流程.md)。
- [ ] **建立基准测试动作**
  - 九个局部轴探针的 Studio 版预设与方向断言由 P1-4 覆盖；仍需补齐腕、踝单关节动作、组合测试（双臂抬起、躯干旋转、屈膝和步态预备姿态）和局部变形质量检查。
  - 完成条件：动作参数固定、可重复运行并记录结果。
- [ ] **记录绑定质量和人工修正成本**
  - 保存关节位置、权重覆盖率、动作截图和失败区域。
  - 记录算法自动完成比例及必须人工调整的位置。
  - 完成条件：能判断此模型是否适合自动绑定，以及哪些算法步骤需要改进。
  - 肘部权重局部平滑对照未带来改善，未合入 v0；肘点位置无明显偏差，Y/Z 两种测试旋转轴各有取舍，后续检查局部拓扑并统一动作/骨骼轴约定。
- [x] **P1 蒙皮检查与绑定复用（2026-12-20）** — [三轮双模型复测](projects/studio/artifacts/p1-checks-20261220/samples.json)。同一输入指纹下，两角色的 quality 和 15 个 actions 与 P0 逐轮一致。nren-12_preview 权重检查 21/22、动作 28/28；role-1_export 为 19/22、16/18，缺眉骨与双手末节缺主导样本需单列。检查口径改变，不能按通过数推断变形改善。
  - 编辑或姿态模式的骨骼页切换叠加、权重、主导、拉伸、关闭。拉伸按当前 GPU 形变计算三条对应边的最大倍率，超过 1.5 标红。Ctrl 单击仅查可见主体，按命中面最大重心坐标选角点，读取含眼睑修正的最终权重；点击影响骨名跳转热图。标注和雕刻期间暂停诊断。显卡单缓冲上限不足时禁用逐面视图。
  - 缓存默认位于 %LOCALAPPDATA%/ModelBonesStudio/bindings，MODEL_BONES_BINDING_CACHE_DIR 可重定向，设置 MODEL_BONES_DISABLE_BINDING_CACHE 禁用、MODEL_BONES_BINDING_CACHE_TRACE 观察命中。无自动淘汰；规则变化更新 RULES_VERSION。P0 始终绕过缓存，缓存缺失、损坏、不可写时走正常求解。局部眼睑和独立部件在缓存之后装配。
  - 在 projects/studio 运行 `cargo test --locked -p model-core --test binding_cache -- --ignored --nocapture` 检查两角色冷载、热载、导出逐位相同。GPU 检查使用 `cargo test --locked -p viewport-render -- service::inspection::tests inspect_switch_pose_reload_and_restore --include-ignored --test-threads=1`。桌面鼠标、缩放和布局需另验。
- [x] **P0 蒙皮对照基线（2026-12-20）** — [实测报告](归档/P0-蒙皮权重与动作基线-20261220.md)。在 projects/studio 运行 `cargo test --locked -p model-core --bin p0_baseline` 和 `& ./tools/p0-baseline.ps1 -Runs 5`。每模型预热一次、独立进程交替五轮，使用现有标注，拆分通用求解与规则成本。新算法按同输入、同选区比较双臂上举、深蹲、下颌与指骨影响，保留旧规则原始结果。
- [ ] **权重求解器换成扩散求解（热扩散 / 体素）** — 2026-12-19 评估后**后置**
  - 现状：`rig/skinning.rs::NearestSegmentSolver` = 点到骨段距离的反平方衰减 + 2 轮邻接平滑 + 腿部 `LegBands` 投影 + top-4 截断。它不知道表面连通性与遮挡，手指、下巴、躯干之间会串权重。
  - 评估数据：基准角色 `nren-12_preview.glb` 主体网格 45863 顶点 / 74293 三角 / 55 根变形骨，整包加载 2.2–2.5 s（含求解），权重检查 21/22，唯一 FAIL 是 `chin follows the jaw`（1850/3064）；导出模型 `role-1_export.glb` 26575 顶点 / 23 变形骨，加载约 0.8 s，检查 9/18。
  - 改动量：不是小改。要新写一套 `WeightSolver` 实现（每根骨在表面做热扩散再归一化），并解决三件事——① 成本：朴素实现是「骨数 × 顶点 × 邻接 × 迭代」，必须做半径裁剪 / 稀疏活跃集 / SOR，否则加载会从 2 s 拖到十几秒；② 可见性：不做射线可见性测试，手指与贴身手臂仍会互相渗；③ 回归：下颌闸门、面部规则、眉周带、手指分区都建立在求解器输出上，`p1-2` artifacts 基线哈希要重标定，22 项权重检查要重新验收。
  - 决策：先不动，保留 `WeightSolver` trait 作为替换点。MediaPipe 检测区域只适合当**约束与选区**（如 `head_region_floor` 用 `neck` 点圈头部），不适合当权重来源。

### Blender 侧已完成参考（对照用，不代表 Studio 能力）

- [x] **生成第一版标准骨架（Blender 参考实现）** — 已满足：[SHA Skeleton 1.0 Blender 实现版](assets/characters/nren-12_p1_body_rig_v1_sha_axes.blend) 26 根骨骼（23 变形），结构检查通过；作为 P1-1 位置对比参考。动作视觉质量仍在验证中。
- [x] **主体网格权重（Blender 对照数据）** — 已满足：Blender 自动权重修整为每顶点 ≤4 影响、权重和为 1；作为 P1-2 对照参考，不作为 Studio 能力证据。详见 [执行档案](归档/TODO-已完成项执行记录.md) 与 [P1 原型记录](归档/P1-主体骨架与蒙皮原型记录.md)。

## P2：接入面部与附属部件

- [x] **眼球与口腔部件刚性跟随**
  - 确认眼球旋转中心与左右侧。
  - 上牙跟随头部/上颌，下牙跟随下颌，舌头跟随口腔主体。
  - 完成条件：头部转动和下颌开合时，部件不漂移、不跟错骨骼。
  - 实测（P2-0/P2-2，2026-12-15）：眼球枢轴取几何包围盒中心（左 +0.1598/-0.2686/+5.9600，右 -0.1567/-0.2701/+5.9601）；上牙刚性挂 head，下牙与舌头刚性挂 jaw；jaw 枢轴重置到髁突。详见 [P2 面部骨骼绑定方案](蓝图/P2-面部骨骼绑定方案.md)。
- [x] **面部表情能力评估**
  - 检查眼睑、嘴唇、嘴角、眉毛拓扑是否支持基础变形。
  - 先验证是否已有可复用形态键；当前场景除 Basis 外未发现表情键。
  - 完成条件：对每个统一控制键标记“通过/不支持/失败”，不把下颌运动误报成完整表情。
  - 实测（P2-3，2026-12-15）：眨眼（左/右）、张嘴、皱眉四个键接口全 pass 并出图；形态键类键位上报「不支持」。第二轮优化后眨眼生成能力也转 pass（睑皮在头壳里，靠上睑权重带驱动，绕眼球球心横轴 52° 全闭），张嘴按唇缝分区（缝两端内用两源最短边距竞争的内壁归属、端点外径向软过渡），上下唇沿口裂线分开露出口腔，嘴角无红线撕裂。详见 [P2 面部骨骼绑定方案](蓝图/P2-面部骨骼绑定方案.md)。
- [ ] **衣物绑定测试**
  - 先测试主体衣物和袖口，再测试鞋子。
  - 查验现存顶点组和空目标 Armature 修改器；未经验证不直接复用旧权重。
  - 完成条件：抬臂、肘弯、躯干旋转、屈膝时无明显脱离、异常拉伸或严重穿插。
  - 实测（P2-0，2026-12-15）：衣 ×3、鞋 ×2 的部件几何无法证实名称先验，置信度仅 0.60，按基线要求**不自动绑定**、保持 root 绑定并标 PENDING；正确做法是跨躯干/跨足部用权重而非刚性挂接，待人工确认类别后再做。
- [x] **头发与刚性附件跟随**
  - 长发先绑定到头部，暂不做摆动骨骼和物理模拟。
  - 若后续有眼镜、帽子等，再按刚性挂点验证。
  - 完成条件：头部运动时没有漂移或异常旋转，并明确标注尚不支持动态效果。
  - 实测（P2-2，2026-12-15）：头发部件置信度 0.95 confirmed，刚性挂 head，随头运动无漂移；摆动骨骼与物理模拟明确不支持。


- [x] **面部自动标注（运行时 MediaPipe）**
  - mediapipe crate 作为运行时依赖；输入是工程自己的 WGPU 渲染器出的面部图，像素与模型一致。
  - 实测：478 landmarks（含虹膜），8 张不同朝向渲染图 8/8 检出；eye ring 16 点、brow 10 点、lip 20 点。
  - 眼球枢轴以几何包围盒中心为准，模型 iris 只作交叉校验（偏差 0.0748 / 0.0743）。
  - 完成条件：导入资产后能即时给出面部锚点，不要求用户先跑外部脚本。已满足。
- [x] **面部骨骼与面部权重规则（SHA Skeleton 1.1）**
  - 骨架 26 -> 30 骨：新增 lid_upper_l/r、brow_l/r（parent=head，做成 control 骨，不进权重调色板）；jaw 枢轴重置到髁突。
  - 上睑骨由头壳眼孔边界环按**环自身 z 中位数**切上下段（不用眼球球心判断上下：孔缘开口中心低于球心），但枢轴取**过眼球球心的横轴**（x 取内外眦、y/z 取球心）；眉骨由眉部件包围盒内端 -> 外端推导。
  - 面部权重：口裂线 = 上下唇之间的缝线（`face_shell.rs::lip_curves` 按锚点走链规则实测两条唇缘曲线，检出 x ∈ [-0.0706,+0.0814]，39 切片）；缝两端内用两源最短边距竞争判内壁归属（head 2808 / jaw 1541 / tie 32 / unreachable 0，规则区与几何判据差异 92：jaw→head 79、head→jaw 13），平局/不可达回落几何判据（有符号距离 + 唇缘近者）并做 4 轮多数表决；缝两端当临时嘴角边界，端点外以端点为圆心径向软过渡（半径/半宽 2026-12-19 改为**按检出缝宽的比例 0.2**，本资产 0.0304 与原写死的 0.03 等价，换资产自动跟着嘴宽走）；缝内靠端点的硬标签 2026-12-19 改为**角点弧**：离端点越近越往颅骨侧收（角点当铰链），下颌权重沿唇缘平缓爬升，不再是 0/1 硬跳变；口腔后方与 front_limit（`face_front_limit` = -0.0984）之后交还求解器（混合权重必须降序）。`--lip-gap` 打印唇缝与内壁归属诊断。
  - 标注层唇角收口（2026-12-19）：FaceIt 唇链的汇合点 `mouth_side` 原来按「嘴角 → 脸颊轮廓点 50/280」混出来，落在脸颊高处，上下唇链在那里方向相反（角点夹角实测 13°，FaceIt 原生几何同处仅 1.1°），唇线在角点折成尖角。新增 `faceit.rs::apply_lip_corner_convergence`：汇合点改为沿下唇缘方向从嘴角外推（0.08×嘴宽），轮廓回到模型自己的唇形（角点夹角 43°）；规则幂等，旧 sidecar 直接读也生效，人工改过的点不受影响；sidecar 格式与原始检测值（`auto_position`）不变。
  - 完成条件：四根面部骨可生成、面部权重无撕裂、张嘴不拉长鼻梁。已满足（唇缝 + 内壁归属两轮修正后通过，jaw_open 嘴角目视无红线撕裂；真实嘴角仍为临时边界，见 P2 方案 §15）。
  - 遗留（已处理）：`规范/SHA-V1-骨架约定.md` §5.1 冻结骨名表已按 1.1 升版记录（30 根 = 23 deform + 7 control）；代码里 `--check` 报告头仍写「SHA Skeleton 1.0」，未改。
- [x] **运行时分发方式落地（2026-12-15 完成）**
  - 布局已定：`studio.exe` 同级放 `runtime/mediapipe/libmediapipe.dll`、`runtime/models/face_landmarker.task`、`assets/characters/nren-12_preview.glb`、`assets/characters/nren-12_p1_rig_v1_sha_axes.json`。
  - `src/runtime.rs` 统一按 exe 相对路径解析资源（源码运行时向上查找工作区；可用 `MODEL_BONES_STUDIO_ROOT` 覆盖），不再使用 `CARGO_MANIFEST_DIR`；报告落盘也从 exe 同级 `artifacts/` 开始查找。
  - `mediapipe` 关闭默认 `download` feature，程序无联网下载分支；`--annotate-face` 在首次 dlopen 前设置 `MEDIAPIPE_LIB` 指向随包 DLL，显式环境变量优先。
  - 实测：独立临时目录仅放 exe + runtime/ + assets/，`--annotate-face` 478 landmarks、8 项面部锚点全部输出；`--check` 全链 33/33 通过，三份 artifacts 哈希与源码目录运行一致。
- [x] **基准资产复测眨眼生成能力（P2-4）——已取消**
  - 取消原因：睑皮在头壳里（不是独立网格），改为上睑权重带驱动后眨眼生成能力已转 pass，不再需要外部基准资产。
  - 实现：上睑骨绕过眼球球心的横轴转 52° 全闭（56° 轻微重叠）；权重带在调色板回填之后直接写 `Vertex.joints/weights`。
- [x] **形态键（P2-5）路线 D 烘焙与运行时** — 已完成（2026-12-16/17，详见 [P2-形态键方案](蓝图/P2-形态键方案.md)）
  - S1 解析 + S2 72 地标映射（17 direct / 40 ring / 15 derived）→ S3 199 骨摆位 + 90 DEF 骨权重 → S4 全量 52 形烘焙（`faceit_morphs.json`，51 形有位移，`tongueOut` 为 0）→ S5 GPU CSR morph + 52 形滑杆（对象树右键「编辑」内联展开滑块 + 复位）。2026-12-17 口径改为全 52 形原始语义导出（`mouthClose` 不再减 `jawOpen`，`eyeLook*` 照常导出）。
  - 导出：`--export-glb` 已写入 `mesh.extras.targetNames` 与 52 个 `POSITION` target，内嵌 draft/complete 缺项报告，Blender 5.2.3 回读通过（60 骨、17 蒙皮图元、52 键）。
  - 仍未做：**鼠标直接拖拽修形**（抓取表面、局部平滑衰减、影响半径、按次撤销、按角色/形态键保存重开）、**其余形态键的法线增量**（左右闭眼已按网格计算，视口和 GLB 复用）、`tongueOut` 空键（舌头部件未并入形态键）、8 激活上限 / 互斥策略、显式权重归零与正式发布配置。
- [ ] **重要需求｜在视口中用鼠标直接拖拽编辑形态键（未开工）**（适用于全部 52 个形态键，为动漫角色修正自动生成的表情。选中形态键并进入「编辑轨迹」后，直接按住模型表面需要修正的位置，沿期望方向拖到目标位置，松开后可继续抓取另一处。拖动方向和距离由鼠标决定，滑杆仅用于预览。）
  - 首版建议支持局部平滑跟随、调整影响范围、按次撤销，以及按角色和形态键保存修正。
  - 验收示例：在 `eyeBlinkLeft` 中抓住左上眼皮拖到期望的闭合位置，再单独微调眼尾。应能保持下眼皮和眼球原位，保存重开后保留修正，中性脸及其他形态键保持原样。再选一个嘴角或眉部形态键，用同一交互完成修正。
  - 当前仅具备滑杆 + 复位（2026-12-17）；上述编辑交互尚未开工。
- [x] **眉毛驱动范围修复（P2-6）：眉周皮肤跟随（方案 A，2026-12-15 续完成）**
  - 问题：`brow_l/brow_r` 当前是 control 骨，只刚性挂眉毛部件；`browInnerUp` / `browDown` 时眉毛动、额头皮肤不动，看起来像贴纸滑动。
  - 决策：**眉毛保持独立部件，不合并进头部网格**（独立发片是常规组织方式；合并会破坏独立材质/UV/换眉型能力，且眉头眉尾会被额头、眼睑权重拉歪）。
  - 方案 A（先做，纯规则可回归）：
    1. `brow_l/brow_r` 由 control 改为 deform，进入权重调色板（骨骼总数 30 不变，deform/control 由 23/7 变为 25/5）。
    2. 眉毛部件权重 1.0 到对应眉骨（保持现有刚性跟随）。
    3. 头壳上加眉周衰减权重带：以眉骨线段（`face_shell.rs` 已由眉部件包围盒推出）为中心，垂直方向约一个眉高半径 smoothstep 衰减；眉线附近皮肤权重 0.6–0.8，向上下衰减到 0，其余仍为 head；眉头侧（鼻根）衰减窄，眉尾侧稍宽。
    4. 实现方式复用上睑权重带的写法（调色板回填后直接写 `Vertex.joints/weights`）。
  - 方案 B（后置）：形态键 `browInnerUp` / `browDown` 同时包含眉毛部件与额头皮肤变形，依赖 P2-5；形态键落地后 A 作为骨骼级粗动、B 叠加细纹，两者不冲突。
  - 完成条件：`--face-pose` 出图 brow_down / brow_up 时眉周皮肤与骨骼同步位移、眉头处鼻根皮肤不明显上抬；`--check` 新增「眉周皮肤跟随」断言（眉线附近头壳顶点对 brow 骨权重 > 0 的比例）；SHA 1.1 骨名表 §5.1 的 deform/control 标记同步更新，artifacts 按新基线记录。
  - 实测（2026-12-15 续）：`brow_l/r` 升为 deform（55 deform / 5 control，骨名与父级不变），面部骨提前到通用求解器之前 append；`apply_brow_weight_rules` 先清掉求解器撒到全脸的眉骨权重，再在头壳眉线附近回填 0.75 峰值衰减带（内端窄、外端宽）。`--check` 新断言 `brow skin follows brow bones` = 274/304 通过，`palette is the deform bone set` 55/55，全部检查退出码 0；`--face-pose` 补上 `brow_up`（轴 X +25°，左眉 341 顶点平均位移 0.0593），GUI FACE POSES 增为五个按钮。眉毛部件仍独立刚性挂接，形态键 P2-5 未做。
  - 面部绑定 A 类已修复（2026-12-15）：A2 眉骨从平直线改为按眉部件顶点拟合眉弓弧线（head/tail 取真实眉头/眉尾，y/z 随眉形起伏）；A3 舌头从 100% 刚性挂 jaw 改为舌根 100% jaw → 舌尖 60% jaw + 40% head 渐变。
  - 面部绑定 B 类已收口（2026-12-16）：B1 下颌加髁突前移（`PoseState.translations`，`world = T · parent · local`，`jaw_open` 平移 `(0,-0.05,-0.01)`，下巴由后缩 `+0.0442` 变为前下 `-0.0058/-0.0423`）；B2 新增下睑带 `LidBand::lower_weight`（`LOWER_PEAK=0.10`/`LOWER_FALLOFF=0.045`，1439 顶点平均 0.038）——实现口径改为**同轴正权重**，原设想的负权重会把下睑压回去；B3 睫毛睑缘改 `LASH_BLEND=0.008` smoothstep 软过渡。B4 嘴角判定为**设计如此、不修**：检出缝两端（-0.0706/+0.0814）即当前正确口径，人脸本身不对称，不强制对称化；真实嘴角走**人工标注**，属脱离原型后必做能力（记在 §15/§16）。验收基线：build 0 warning、`cargo test --workspace` 5/5、`--check` 20/20 + deform 55/60 + brow skin 620/659、`--face-pose` 5/5 pass。
  - 面部绑定 C 类 + D1 已收口（2026-12-16）：C1 面部 pose 判据从「位移 > 1e-3」升级为语义断言（眨眼＝上睑缘相对眦线闭合率，实测 154%/163%；张嘴＝唇缝开口增量 `0.0112 → 0.0722`；眉＝方向 + 眉周跟随率），block 计入 `--face-pose` 退出码，反证 8° 眨眼闭合率 25% → block + 退出码 1；C2 新增头壳**混权 LBS** 跟随统计（brow 166 顶点 91% 同向、blink 481/461），`brow_up` 的 expectation 首次真正被验证；C3 `relocate_bone_head` 把 `eye_l/r` 挪到眼珠包围盒中心（0.0120 / 0.0076），并给 `bind pose matches landmarks` 加 `RELOCATED_PIVOTS` 登记口径（容差 0.02，报告写明迁移量）；C4 `ACCEPTED_PENDING_PARTS` + `check_pending` 让未登记 PENDING 在 `--check` 直接 block（实测 5 accepted / 0 blocking）；D1 审计发现真实缺陷在**下睑带泄漏**（方盒筛掉的 2143 顶点带 0.10 峰值权重＝鼻侧/脸侧/后脑皮肤，眨眼会一起拉走），方盒换成按「到睑缘多边形距离」的平滑眼窝窗 `LID_GATE_START=0.075 / LID_GATE_END=0.12`，上睑带不受影响、眨眼数字不变，下睑有效覆盖 1439 → 460–510 顶点，`--check` 新增 reach 双向审计并计入退出码。
  - 遗留观察（未改）：眨眼闭合率 >120% 说明睑缘越过眦线约 6 mm（压实闭合），静态图无问题；想更接近真人可把 blink 角度从 52° 降到 ~45°，纯参数。
  - C/D 类已全部收口；下一步按原优先级推进（衣物/头发权重 → 手指遗留两项 → 形态键 P2-5 → 标注确认闭环 → 导出验证闭环）。
  - **P2-5 形态键路线已定（2026-12-16）：路线 D · FaceIt 骨网烘焙**（详见 [P2-形态键方案](蓝图/P2-形态键方案.md)）。否决 A 手雕（误差大、微调难）、B 程序化（形状不完美）、C 重定向（单状态脸无样本）。原理：FaceIt 自带骨网 + 52 姿势表 → 绑定 → 摆姿势 → 烘焙顶点位移。推进顺序 S1 解析 FaceIt 数据 → S2 地标映射 → S3 骨网放置 → S4 烘焙 → S5 运行时。MediaPipe 当前定位为流程打通 + 辅助后期人工标注；人工标注约定按 FaceIt 语义点标。
  - 睫毛白色修复（2026-12-16）：loader 对无贴图图元改为 `baseColorFactor × COLOR_0`（glTF 规范），睫毛恢复深棕。
  - 张嘴幅度（2026-12-16 讨论）：20°（开口 47% 嘴宽）偏大，13°（36%）更自然；代码未改，对比图在 `face_probe_out/jaw_discuss/`，待决策。
  - **[x] S2 地标映射完成（2026-12-16）**：`crates/model-core/src/face/faceit.rs` 72 条映射 + `--faceit-landmarks` CLI，实跑 **17 direct / 40 ring / 15 derived / 0 missing**，15 个 C 档点列入人工复核（12/13/15/16/26/27/59/60/65–71）。sidecar 写 `assets/characters/nren-12_preview_faceit_landmarks.json`，72 点叠画核对图 `face_probe_out/faceit/probe_dots.png`（绿=A/B，红=C）。三个实跑才暴露的坑已修：① 快照 margin 1.15 把下巴切出画面（MediaPipe 下颌 6 点全读背景）→ 1.45；② 邻点深度沿原射线投射会点进颅骨（y 跑到 +0.11…+0.45）→ 三维点改沿「采到深度的那个像素」投射，搜索半径 1→2→4→8 px；③ 下颌环点序≠弧长，`jaw_hinge` t 0.62 落在颊中 → 0.88，`jaw_mid` → 0.52。验收：build 0 warning、`cargo test --workspace` 7/7、`--check` 20/20 退出码 0。
  - S3（骨网放置）/ S4（52 姿势烘焙）/ S5（运行时 morph）未开工。
- [x] **手指骨骼（P2-7，SHA Skeleton 1.2，每手 15 骨）** — 已完成（2026-12-15）
  - 前置可行性（2026-12-15，详见 [P2 手指骨骼方案](归档/P2-手指骨骼方案.md)）：MediaPipe 手部在 pitch ≥ 0 一侧 **18/18 = 100%** 检出（置信度 0.63–0.999），21 点逐指落在指尖/指节/指根/腕点；pitch < 0 一侧严格阈值 0/8，所以渲染视角必须固定在 pitch ≥ 0。**该侧实测是手背**，见下方 2026-12-15 复查更正。
  - 粒度：每手 15 骨（拇指 3 + 四指各 3），total 30 → 60 根；`hand_l/r` 保留为掌骨；变形骨 23 → 53，控制骨 7，镜像基名 26 对。
  - 落地方案：`load_glb` 保持纯 CPU、可重入，所以拆两段——`--bake-hands` 渲染手背图（pitch ≥ 0）→ MediaPipe 21 点 → 深度回投影 → 写 `<模型名>_hand_joints.json`（sidecar，带顶点量化签名，过期自动作废；缺失/过期时**不加指骨**并在报告里明说，绝不编造关节）；`load_glb` 读 sidecar 生成 60 骨。
  - FFI（`src/hand_landmarker.rs`）：随包 DLL 是 v0.10.35 ABI（56 字节 `MpBaseOptions`、`handedness` 在 result 首位），与 pip mediapipe 1.4.0 的 21 点 normalized + world 坐标逐位一致（max|Δ|=0）。
  - 权重求解在建骨前先用网格截面修正手背投影点。指管之间按焊接网格上的最短路径和骨轴距离分区，指根沿实际三角形边平滑，大鱼际渐变至拇指掌骨。原始 sidecar 保持不变。
  - 验收（2026-12-15 历史基线）：结构 60 骨齐 / 26 对镜像 / 轴正交 4.17e-7；权重 53 palette、45863 顶点、6 区域主导 100%；手指探针 **20/20 pass**（fist_l −38.6%、fist_r −54.7%、palm_l 0.00000、palm_r 0.00061、point 食指 0.00058/0.00000 对 无名指 0.244、oppose 掌平面内收拢 +37.0%/+51.4%，阈值 ≥25%）；8 张姿态出图在 `assets/characters/hand_probe_out/finger_pose/`。
  - 2026-12-18 复查发现，点指图中从食指下方拉出的三角形来自中指末节错误混入食指权重。独立指管的窄缝也会满足旧版距离比阈值。通过逐指、交替和不同屈曲程度的控制器回归，按最大边长变化检测这类局部问题。
  - 未验证：深度回投影的 3D 点位绝对精度、非 T-Pose 与手套类资产、1.2 骨架尚未在 Blender 侧重重建。
  - 2026-12-15 复查更正：烘焙与出图里说的「掌侧」实为**手背**（pitch +90 在 GLB +Y 上方，掌心朝 −Z）。MediaPipe 只认这一侧（18/18），真掌面 0/8；21 点因此回投影到背侧皮肤，骨轴贴背侧表面而非管心。`--finger-pose` 默认机位已改为 pitch −90（真掌侧），新增 `--pitch` / `--yaw`，8 张验收图已重出。
  - 复查待办（按优先级，暂不影响可用性；3/4 已于 2026-12-15 续完成）：
    1. 对掌姿态拇指远节穿进掌面（左 75/201、右 49/129 顶点，最深 0.074/0.063），掌侧图上是一条锯齿交线；扫 12 组外展×横摆无改善，根因是拇指铰链轴按四指同一掌心法线建（冻结契约），要改轴向规则或让掌面跟随凹陷。审计 `pose.rs::thumb_penetration` 只进报告不进判定。
    2. ~~掌/指边界权重悬崖~~（已完成，2026-12-18）：掌骨主导顶点 100% `hand_*`，紧邻顶点 0.34 `pinky_01` / 0.26 `ring_01`，握拳/点指时指根掌面三角形拉伸 4.99×/4.43×/4.11×。已由 `apply_hand_weight_rules` 的 MCP 连续过渡与指管重建修复，掌指接缝三角形 102/105 → 0/0，`--check` 新增接缝/跨指/单指隔离回归。
    3. ~~烘焙健壮性~~（已完成）：四视角全评估并按 presence/visibility + handedness 置信度择优；handedness 不符换视角（全不符时兜底不镜像）；`world` landmarks 做尺度无关骨段比例校验，中位偏差 >50% 告警（本资产实测 28–34%）。生产 sidecar 未重烘焙；临时 GLB 副本完整跑 `--bake-hands` 通过（生产基线不变）。
    4. ~~代码注释措辞~~（已完成）：`hand_bake.rs` 文件头与 `VIEW_CANDIDATES` 注释已改为「手背优先」。

## P3：完成导出验证闭环

- [ ] **确定正式导出配置**
  - 选择一个实际下游运行时作为兼容验证目标（Unity、Unreal、Godot 或用户指定环境），确认 GLB 坐标、骨架、权重、材质和形态键兼容要求。
  - 完成条件：导出参数及资产元数据格式有版本记录。
- [ ] **导出并重新导入验证**
  - 对比骨骼名/层级、网格、材质、权重、表情映射和动作结果。
  - 完成条件：重新导入后关键结构和动作测试仍通过。
- [ ] **生成模型质量报告**
  - 汇总规范检查、绑定状态、面部支持、附属部件状态、导出结果和剩余警告。
  - 完成条件：状态为 pass/warning/block，失败原因可定位且不虚报完成。

## P4：扩展测试覆盖

- [ ] 收集并授权至少一套无衣物或简单衣物的标准 T Pose 基准人体。
- [ ] 增加不同体型、不同拓扑、不同面部结构的正例。
- [ ] 增加错误朝向、非标准姿势、缺失肢体、严重穿插等负例。
- [ ] 扩大基准集后统计重复运行一致性、成功率和失败原因。
- [ ] 基于失败样例再决定是否投入 AI 辅助识别或修复。

## 阶段实施方案：视口直连 WGPU 与 crate 拆分（2026-12-15 立项；阶段 A–D 完成，阶段 E 待验收）

**目标（本次改造范围）：**

1. 视口由「WGPU 离屏渲染 → `copy_texture_to_buffer` readback → CPU 字节 → GPUI `RenderImage`」改为独立 WGPU 子窗口直接 present，去掉每帧 CPU 像素往返，完成"真正使用 GPU"。
2. 罗盘（导航 gizmo：6 轴 + 2 层背景 + 热区）与固定视角/正交视角按钮从视口浮层移到右侧 inspector 面板；视口内只保留场景、骨架/组件叠加与拾取——这些本来就由 wgpu 绘制。
3. 以 Cargo workspace 拆分 crate，让渲染核心不依赖 gpui-kit，可被不同 UI 前端（当前 gpui-kit、后续子窗口宿主）复用。

**约束与既有结论（来自原型实测与上游调研）：**

- GPUI 0.3.0 / gpui-kit 1.0.0 未提供稳定的外部 wgpu 纹理接口：gpui #1666 / #3168 / #4007 均为 `not_planned`，Zed #60572 / #64849 无合入实现；"[patch.crates-io] 打快照补丁"是上游唯一认可的临时手段，会绑死版本。因此"外部纹理塞进 GPUI"不可行，改走独立 wgpu 子窗口。
- 子窗口方案下，输入翻译、坐标/DPI 映射、拾取闭环、焦点/键盘、窗口生命周期都要在新宿主里各自落地；把罗盘/按钮移出视口可避免在 wgpu 里重做文本渲染与命中测试，是降低改造面积极关键的一步。
- 当前是单 binary crate：`src/main.rs` 只有 12 个 `mod`，`crate::` 路径遍地；`render` 反向依赖 `loader` / `pipeline` / `pose` / `skeleton` / `report`（`src/render/service.rs:15-21`）。拆分前必须先把纯数据/算法下沉，否则会形成循环依赖。
- `Cargo.toml` 的 `[profile.dev.package."*"] opt-level = 3` 是为 8192² 纹理解码加速（opt-level 0 需 ~113 s，3 需 ~5 s）；workspace 成员同样按 package 处理，拆 crate 后必须显式配置成员 profile，否则改渲染代码每次都全量带优化重编译。
- 验证必须用真实工具链二进制 + 独立 target：`$env:PATH = 'C:\Users\woddp\.rustup\toolchains\1.100.0-x86_64-pc-windows-msvc\bin;' + $env:PATH`，`$env:CARGO_TARGET_DIR = 'target-verify'`。直接 `cargo` 在此环境权限失败，共享 target 曾与 GUI 进程争用 `rust_embed_impl-*.dll` 触发 LNK1104。

### 阶段 A：workspace 骨架 + model-core 抽取（2026-12-15 完成）

- [x] 把 `projects/studio` 升级为 Cargo workspace root，`model-core` 作为首个成员；根包（GUI 二进制）保留在 crate 根。显式配置 `[profile.dev.package.model-core] opt-level = 0`，覆盖通配的 `opt-level = 3`，避免成员 crate 全量带优化重编译。`viewport-render` / `studio-app` 推迟到阶段 B/C 需要时再建，避免空壳成员。
- [x] `model-core` 收纳无 GPU、无 GUI 的纯数据/算法：`config`、`loader`(+weights)、`rig/*`（landmarks / pose / skeleton / skinning）、`face/{bones,parts,shell}`、`pipeline`、`report`、`runtime`、`hand/bones`。逐个把 `pub(crate)` 提升为 `pub`（loader 42 处 + pipeline 4 处），并确认没有反向引用 gpui 或 wgpu。
- [x] 破解 `loader → hand_bones → face_shot::FaceFrame` 循环：`FaceFrame`、`HandLandmark`、`HandDetection` 都是纯数据（Vec/Mat4/f32），下沉为 core 的 `face/frame.rs` 与 `hand/landmark.rs`；GPU 宿主侧 `face/shot.rs`、`hand/landmarker.rs` 改为 re-export，保持 `crate::face_shot::FaceFrame` 等路径不变。
- [x] 主 crate `main.rs` 用 `pub use model_core::{config,loader,pipeline,report,runtime}` + 别名（`pose`/`skeleton`/`skinning`/`face_bones`/`hand_bones` 等）替代原 `mod` 声明，使宿主机内 122 处 `crate::` 引用原样有效；删除已搬走的重复源文件。
- [x] `hand/bake.rs` / `hand/landmarker.rs`（MediaPipe FFI + 渲染出图）与 `face/{annotate,pose,shot}`（GPU 出图）暂留宿主层，阶段 B 再定归属。
- [x] 验收：`cargo check --locked` 无警告；`model-core` 单测 3/3 通过（骨名唯一、链到 root、shader 数组与 JOINT_COUNT 一致）；`--check` 全链通过（骨架 8/8、权重 17/17 含眉周、姿态 12/12 + 手指 20/20）。三份 artifacts 哈希与原始代码对照逐字节一致：`p1-1=261A0F07`、`p1-2=D3EB2AB8`、`p1-4=8B7488AF`（此前记忆里的 `15252D60`/`6A7A2A55` 是 P2-6 之前的旧基线，已作废）。`cargo tree -p model-core` 确认无 gpui / wgpu / mediapipe / libloading / pollster——core 可被任意宿主复用。改造前源码备份在 `projects/studio_pre_refactor_backup.tar.gz`。

### 阶段 B：viewport-render crate（2026-12-15 完成）

- [x] 把 wgpu 后端（`render/backend/*`）、`camera`、`overlay`、`service` 与 4 个 `.wgsl` shader 整体移入 `viewport-render`，只依赖 model-core（+ glam/wgpu/bytemuck/pollster/gltf/anyhow），不依赖 gpui-kit。修正 4 处 `crate::render::*` 自引用为 `crate::*`，3 处 shader `include_str!` 相对路径由 `../../` 改为 `../`。
- [x] 主 crate `main.rs` 用 `pub use viewport_render as render` 替代 `mod render`，使宿主内所有 `crate::render::*` 路径原样有效；删除已搬走的 `src/render/` 与无引用的顶层 `.wgsl`。
- [x] `FrameMessage` 的 CPU 字节回传保留为兼容路径（headless 快照仍需），但不再作为 GUI 的必经通道（阶段 C 改为直接 present）。
- [x] 验收：`cargo check --locked` 无警告；`cargo tree -p viewport-render` 确认无 gpui 依赖；`--check` 全链通过且三份 artifacts 哈希与阶段 A 一致（`261A0F07`/`D3EB2AB8`/`8B7488AF`）；GPU headless `--face-pose --only brow_up` 出图通过（577 顶点平均位移 0.0669）。`--finger-pose`/`--annotate-face` 依赖 MediaPipe 运行时库，路径未改，走原有宿主层，阶段 E 再统一复测。

### 阶段 C：wgpu 子窗口直连（代码完成，GUI 运行时待验收，2026-12-16）

**当前状态：** Windows 子窗口、surface 交接、输入桥接、拾取和回退路径都已写入；`cargo check --locked` 无警告，`cargo test --locked` 2/2，`--check` 全链通过且三份哈希不变（`261A0F07`/`D3EB2AB8`/`8B7488AF`），GPU headless `--face-pose --only brow_up` 通过。当前环境仍无法肉眼确认子窗口 present/交互，最终验收需在有显示器的 Windows 上运行 GUI。

**架构决定：**
- `attach_native_view` 是 macOS `NSView` 专用，Windows 不用；自建 `WS_CHILD | WS_VISIBLE | WS_TABSTOP` HWND，复用 gpui 的 Windows 消息泵，不另开消息循环。
- GPUI 主线程创建 WndProc/HWND，并通过 `<Window as HasWindowHandle>::window_handle()` 取真实父 HWND；`src/app/native_viewport.rs` 负责 `SetWindowPos` 跟随、DPI/尺寸、焦点/捕获与 `DestroyWindow`。
- wgpu `Surface` 留在 GUI 线程（遵守 raw-window-handle 的线程归属）；渲染线程用 `GpuContext` 的 clone 创建资源，GUI 线程 `SurfaceHost::acquire()` 得到 `SurfaceTexture` 后经 bounded channel 交给渲染线程，渲染线程调用 `Queue::present`。
- `post.wgsl` 保留 readback 路径的 `.bgr` FXAA；swapchain 使用独立的 `fs_fxaa_surface`（普通 RGB）和按目标格式创建的 pipeline。surface 优先 `Rgba8Unorm`，其次 `Bgra8Unorm`；sRGB 变体暂不支持。
- 子窗口聚焦时的鼠标/滚轮/键盘事件经 channel 回到 16 ms UI 循环，复用 `viewport_*_at` 与 `handle_*_named` 纯逻辑；`image_rect` 仍是 GPUI 与原生坐标的共同映射基准。
- 回退开关：设置 `MODEL_BONES_STUDIO_NATIVE_VIEWPORT=0` 或 `MODEL_BONES_STUDIO_LEGACY_VIEWPORT=1` 可禁用子窗口；surface 创建失败时自动销毁 HWND、断开 texture channel，渲染线程恢复 readback 路径。

**已落地（待 GUI 实测）：**

- [x] `NativeViewport` 跟随 viewport 布局，创建/销毁 child HWND；surface 尺寸按 DPI 与 image rect 重配置。
- [x] 颜色输出直接写 swapchain 并 present；正常帧不再 `copy_texture_to_buffer`，`FrameMessage.color` 在 surface 模式为空；component-id mask 仍按需读回用于拾取。
- [x] 鼠标/滚轮/键盘桥接：left drag orbit、Shift+drag pan、Alt+drag bone rotate、wheel zoom、`R`/`Shift+R`、固定视角数字键；鼠标离开子窗口仍保持 capture。
- [x] 拾取仍走 component mask + CPU 骨骼投影，与姿态快照同源；native 模式下隐藏 GPUI 的 `component_label`，组件名保留在右侧 inspector。
- [x] 编译与非 GUI 回归：`cargo check --locked`、`cargo test --locked`、`--check` 哈希、`--face-pose` 出图全部无回归。

**待 GUI 运行时验收：**

- [ ] 启动后模型出现在子窗口且颜色正确（无红蓝对调）；orbit / pan / 滚轮 zoom 与点击选骨骼/组件可用。
- [ ] 缩放、移动、最小化/恢复、跨 DPI 时子窗口贴合 viewport；关闭时不残留 HWND，且不抢主窗口焦点。
- [ ] 状态栏显示 `GPU render → swapchain`，`last_render_ms` 不再包含颜色 readback 耗时；如需回退，设置上述环境变量后能恢复原 readback 视口。

### 阶段 D：罗盘与视角按钮移到右侧（2026-12-15 完成）

- [x] 保留 `compass.rs::gizmo_axes` / `gizmo_layers` / `gizmo_hits` 的方向与投影数学，新增 `view_controls_panel()` 聚合罗盘 + 固定视角开关 + 正交视角按钮；从 `viewport_panel` 删除右上角浮层与三个参数。
- [x] 右侧 inspector 面板新增"视角"卡片（`view`），置于"对象"之上，复用现有 `set_view` / `toggle_fixed_views` / `view_button` 回调。`shell.rs` 改为把 `view_controls` 传给 inspector 而非视口。
- [x] 验收：`cargo check --locked` 无警告；`--check` 全链通过且三份 artifacts 哈希不变（`261A0F07`/`D3EB2AB8`/`8B7488AF`）。
- [x] 遗留已处理：阶段 C 原生子窗口启用时隐藏视口内的 `component_label` GPUI 浮层，组件名由右侧 inspector 显示；legacy 回退路径仍保留原浮标。罗盘与视角按钮仍在右侧面板。

### 阶段 E：回归与收尾

- [ ] 全链回归（`cargo check --locked`、`cargo test --locked`、`cargo run --locked -- --check`）与 artifacts 哈希比对；更新 README、方案文档与本节状态。
- [ ] 记录未决风险：子窗口跨 DPI、多显示器、z-order 边界、上级窗口重绘协调；按实测补充。

**执行顺序：** A → B → C → D → E。每阶段单独验收后再进入下一阶段；任一阶段回归不通过则停下定位，不带着失败往下走。

## 当前优先执行顺序

> 各任务的完成状态见 [STATUS.md](STATUS.md) 的 E 节；本节只记执行先后关系。

1. **端到端管道已可操作**（详见 [STATUS.md](STATUS.md)）：导入 GLB → 自动草稿骨架 → 自动简化权重 → 视口点选骨骼/拖动旋转/探针按钮 → 实时变形；`cargo run --locked` 启动 GUI，`cargo run --locked -- --check` 无头回归。
2. 变形质量问题（头颈接缝、肘膝折叠）统一保留为 warning，待主流程稳定后集中列修正点和可选方案再处理。
3. 标注确认闭环在变形质量处理之后回归：把 draft 骨架升级为确认流程产出，恢复「未确认候选不能生成正式骨架」门槛；候选生成器与数据约定保持不变。
4. 导出验证阶段再选定实际下游运行时，检查 GLB、尺寸和骨架兼容性。

  - 手部动态变形回归见 [STATUS.md](STATUS.md) D 节「蒙皮权重手部修复」及 `projects/studio/artifacts/p1-4-probe-report.txt` 中的 `stretch_l/r`。

## 当前风险/限制

- Blender 当前 MCP 插件协议为 15，工具服务期望 19；只读检查可用，后续场景自动化如遇兼容问题再升级插件。
- 原始场景 `nren-12.blend` 和静态预览 GLB 没有有效 Armature；P1 工作副本 `nren-12_p1_body_rig_v0.blend` 已含主体骨架和主体权重，但其他部件仍未绑定（Studio 侧 P2-0/P2-2 已完成眼球、上下牙、舌头、眉、睫毛、头发的刚性绑定；衣、鞋仍未绑定）。
- 形态键路线 D 已打通 S1–S5（52 形烘焙、51 形有位移、GPU 运行时 + 滑杆），`--export-glb` 已可写出 52 个 `POSITION` target 与 `targetNames`；仍缺：鼠标拖拽修形（当前仅滑杆 + 复位）、其他形态的法线增量（左右闭眼已支持。视口的局部底色保护和中间阶段不随标准 GLB 导出）、`tongueOut` 空键（舌头部件未并入）、8 激活上限 / 互斥策略、显式权重归零与正式发布配置。
- 眉毛仍刚性挂 `brow_l/r`，但 P2-6 已把两骨升为 deform 并在头壳加眉周衰减带，`--check` 断言 274/304 近眉顶点带眉骨权重；细表情（真实皱纹/嘴角）已由形态键覆盖一部分，真实嘴角标注仍待人工标注闭环。
- 手指骨已落地（P2-7，SHA 1.2，60 骨），但依赖 sidecar：`nren-12_preview_hand_joints.json` 缺失或顶点签名过期时，`load_glb` 会退回 30 骨并在报告里明说，不会编造关节。换模型/改网格必须先重跑 `--bake-hands`。
- 手指间距很小时需结合网格连通性排查。换资产后需复查点指与交替屈指，特别是指间真实连面、重叠表面和手套模型。
- MediaPipe 手部检测对视角敏感：只认 pitch ≥ 0 一侧（严格阈值 18/18），pitch < 0 一侧 0/8。**注意这一侧实测是手背**（掌心朝 −Z），此前文档叫「掌侧」；烘焙出的 21 点落在背侧皮肤上，加载时用指骨截面校正，截面不可靠时保留原链。标注流程必须显式取该视角并把所用视角记入报告。
- 对掌穿插仍需人工复核。2026-12-18 二次修复后，掌面深度审计标记左手 9/234、右手 0/210 个拇指顶点，左侧最大深度 0.0067（SHA 单位）。该统计是局部深度估算。
- 面部表情的**接口可用**与**生成能力**均已 pass：眨眼靠头壳内的上睑权重带驱动（绕眼球球心横轴 52° 全闭），张嘴按唇缝分区（缝两端内两源距离竞争的内壁归属 + 端点外径向软过渡）露出口腔，jaw_open 嘴角目视无红线撕裂；残留限制是真实嘴角仍以检出缝两端作临时边界（左右不对称），后续人工标注真实嘴角。表情细节已由 51 个非空形态键覆盖；`tongueOut` 仍为空键。
- libmediapipe 运行时库约 27.4MB 已放入 `projects/studio/runtime/mediapipe/`，随包分发只需复制 `runtime/` 与 `assets/`；crate 的 `download` feature 已关闭，缺 DLL 会直接报错。
- `规范/SHA-V1-骨架约定.md` §5.1 已升到 60 根（SHA 1.2，含每手 15 指骨），代码侧 `config::JOINT_COUNT = 60`、`--check` 报告头与层级断言同步写 1.2，`annotations.rs` 的 `SKELETON_STANDARD` 也升为 `SHA-Skeleton-1.2`。新基线：`p1-1` = `261A0F07`、`p1-2` = `D3EB2AB8`、`p1-4` = `8B7488AF`（P2-6 骨名表 deform/control 标记与眉周权重带变更后的基线；此前记忆中的 `15252D60` / `6A7A2A55` 及更早的 `2801E60A` / `584E118D` / `2DD4630B` 均已作废）。
- 当前源场景为 Z-up；Studio 内部约定已固定为右手 +Z-up。下游如采用不同轴向，在 P3 导出适配时转换。

## P3：MediaPipe 人体检测与骨架生成（2026-12-19 新增）

> 需求与设计见 [蓝图：MediaPipe 人体检测与骨架生成需求设计](蓝图/MediaPipe人体检测与骨架生成需求设计.md)。目标：导入模型不保证是 T-Pose，改用 MediaPipe 检测真实人体关节 → 深度回投影成 SHA 候选点 → 人工确认 → 生成正确的身体骨架；脸部沿用同一思路。

- [x] **S0 MediaPipe Pose FFI 与资源（2026-12-19 落地）**
  - 本项目内新写 `src/pose_detect/mediapipe_ffi.rs`：v0.10.35 ABI（PoseLandmarkerOptions 88 字节 / Result 48 字节），compile-time assert 锁布局；不动 `motion_capture`。
  - 随包 DLL 实测只导出 `MpPoseLandmarkerCreate` / `DetectForVideo` / `Close`，**没有 DetectForImage** → 只能 VIDEO 模式 + 单调时间戳，单图检测按「视频第 0 帧」喂。
  - `pose_landmarker_lite.task` 从 `motion_capture/runtime/models/` 复制进本项目 `runtime/models/`。
  - 完成条件：`cargo check` 通过；`--detect-pose` 能跑出 33 点。
- [x] **S1 全身离屏取景 + 端到端检测（2026-12-19 落地并实测）**
  - `src/pose_detect/shot.rs`：复用视口自己的 WGPU 管线，只画主体身体部件（不画头发与衣物，衣物会盖住手臂轮廓），按包围盒构图，输出颜色 + 深度 + 相机矩阵。
  - `src/pose_detect/pipeline.rs`：取景 → 检测 → 报告；`--detect-pose` 打印 33 点与肩腕高度差（粗看 T/A-Pose）。
  - 完成条件：`--detect-pose` 在基准角色上稳定检出人体并给出合理的肩/肘/腕/髋/膝/踝位置。
  - 实测（2026-12-19）：基准角色 `nren-12_preview.glb` 正面取景 1024² → 33 个 landmark 全部检出（可见度 0.64–1.00），产出 23 个 SHA 候选点、`sanity: ok`；肩肘腕左右位置与基准角色一致，**左右语义实测确认：MediaPipe `left_*` → SHA +X**（正面取景时角色左落在图像右侧，与 FaceLandmarker 的 X 镜像不同，两个检测器语义要分别校验）。
  - 顺带修掉一个启动即崩的问题：`loader.rs` 把 `TEXTURE_SIZE` 提到 4096，而设备仍按 `downlevel_defaults()` 申请（贴图上限 2048），贴图数组创建被 wgpu 校验拒绝、渲染线程 panic。改为按适配器真实能力申请 + 贴图边长按设备收敛（本机 RTX 3050 上限 32768，实际用 4096）。

- [x] **S2 深度回投影 + SHA 26 点映射 + 合理性校验（2026-12-19 落地并实测）**
  - 复用 `face::annotate` 的深度回投影策略（1→2→4→8 px 递增搜索取最前表面）；渲染空间是 GLB Y-up，转 SHA 用 `face_bones::glb_point_to_sha`。
  - MediaPipe 33 点 → SHA 26 个必需地标；中轴点（pelvis/spine_01/spine_02/chest/neck/head/root）与 jaw/eye_l/eye_r 需插值或由面部检测补齐。
  - 合理性校验：肢体长度比例、关节顺序单调、左右对称、轮廓贴合、可见度门槛；任一项不过则整组拒绝并保留原候选。
  - 左右语义必须实机校验一次再写死（Pose 与 Face 两个检测器的左右语义不保证一致）。
- [x] **S3 视口入口与标注抽屉联动（2026-12-19 落地，待实机验收）**
  - 视口内「自动识别（身体）」按钮 → 写候选 → 标注抽屉高亮低置信度点；重新识别保留 `edited=true` 的人工点。
- [x] **S4 面部链路进视口（2026-12-19 落地，待实机验收）**
  - 串起已有 `face_annotate` → `faceit_landmarks` → `rig_fit` → `faceit_weights` → `pose_bake`；产物与 CLI 一致；顺带回填 jaw/eye_l/eye_r。
- [x] **S5 加载即自动识别 + 状态栏进度（2026-12-19 落地，待实机验收）**
  - 探测 GLB 是否自带 `skins`：有则报告「自带 N 根骨，未自动采用」，无则自动跑识别。
  - 7 个阶段进度显示在底部状态栏右端（`ui/panels.rs::status_bar` 现有 `model_note` 位置）。
- [x] **S6 规范修订与文档闭环（2026-12-19 落地）**
  - `规范/SHA-V1-骨架约定.md` §4 参考姿势条款：从「只支持 T-Pose」改为「支持检测确认的静立姿势（T/A/自然站姿）」，骨名与父子契约不动；文件头加修订注记，SHA-Skeleton 1.2 冻结表未动。
  - 状态与证据同步到 [STATUS.md](STATUS.md) 与 `.ai/modules/{face,pose_detect}.md`。

- [x] **S10 未确认部件不加骨、不校正枢轴（2026-12-19 落地）**
  - 规则一（新增骨）：面部骨只由**已确认**的部件推导——`loader/weights.rs::derive_face_bones` 与 `loader.rs::brow_meshes` 都加 `confirmed` 门槛，未确认的眼球不出上睑骨、未确认的眉部件不出眉骨（眉弓拟合的顶点也跟着不给，两边顺序保持一致）。
  - 规则二（校正已有骨）：`loader.rs::relocate_eye_pivots` 遇到未确认的眼球部件直接跳过——骨头留在 landmark 估算点，**不删骨**（眼球骨本来就在骨架里，删掉比不校正更糟）。`format_eye_pivots` 的空记录文案改为「no confirmed eyeball part」。
  - 规则三（权重规则）：`apply_face_weight_rules` 改用 `confirmed_lower_teeth_geometry`——只认**已确认**的下牙部件，未确认时整条规则不跑、不改任何权重。口裂分区（`lower_teeth_geometry` → `MouthSheet`）按选择保留：它是几何测量，不是权重归属；下颌影响域闸门照旧运行，它只收权、不新增归属。舌头的软权重带与睫毛的逐顶点绑定本来就已经卡 `confirmed`。
  - 决策：FaceIt 定位器不动（缺定位器会让骨网缺骨、形态键退化）。
  - 实测：基准角色 `nren-12_preview.glb` 全部眼球／眉部件已确认 → 4 根面部骨、2 个枢轴、60 骨，行为不变；`role-1_export.glb` 的 `HG_Eyes`／`HG_TeethLower`／`HG_TeethUpper` 只有名称先验（0.60，未确认）→ 不再出面部骨、不校正枢轴，26 骨；在对象树里确认后整模重载才补上。
  - 回归：`loader::part_rules_tests` 6 条（未确认不加骨、已确认照旧出骨、未确认不校正枢轴、已确认照旧校正、未确认不驱动面部权重规则、真实资产上的不变量），`cargo test -p model-core` 77 passed / 0 failed；`cargo check` 与 `ai-index check` 退出码 0。
  - 遗留：GUI 实机验收；exe 被运行中的 app 占用，需关掉后重新构建。

- [x] **S9 部件确认 UI + sidecar（2026-12-19 落地）**
  - 目标：眼球、牙齿、舌头、眉毛、睫毛这类部件分类不可靠时，让用户手动确认类别；确认结果落盘、重开有效，部件几何变了就作废。规则（「未确认不加对应骨骼」）留到下一步，本轮只做入口。
  - model-core：`PartClassification` 加 `manual` 字段、`PartKind::from_label` 逆映射；`loader.rs` 新增 `part_classification_signature` / `restore_part_classifications` / `write_part_classifications`，`load_glb` 分类后立即叠回 sidecar；`LoadedCharacter` 加 `part_signature`（写 sidecar 时要带同一个签名）。签名不符、读不到、解析失败都静默回退自动分类——分类 sidecar 不该让模型加载失败。
  - viewport-render：`GpuRenderer` 保存 `classifications` / `part_signature` / `model_path`（初次加载、换模型、身体重算三处都要更新），`SharedRig` 发布给 UI。
  - UI：对象树每个部件一行（`src/app/parts.rs` 出数据、`src/ui/inspector.rs` 画行），点行展开类别下拉与分类依据，行尾「确认」写 sidecar；人工确认过的部件多一行「撤销人工确认」。写盘与重载放后台线程，界面轮询结果。
  - 决策：确认后走**整模重载**（`RenderCommand::LoadModel`）而不是身体重算——分类会改面部骨与刚性挂接，骨骼清单可能跟着变，而 `reload_body` 只接受骨骼清单不变的重建。
  - 验证：`cargo check` 退出码 0（无新增警告）；`cargo test -p model-core` 71 passed / 0 failed（新增 sidecar 往返 4 条：人工确认覆盖、签名作废、空表删除、缺失/损坏回退）；`ai-index update` 与 `check` 退出码 0。
  - 遗留：规则未上（未确认的部件仍按自动分类参与面部骨生成与眼球枢轴校正）；GUI 实机点击未验收；exe 被运行中的 app 占用，需关掉后重新构建。

- [x] **S8 面部权重规则越界修复（2026-12-19 落地）**
  - 症状：role-1 上 jaw 权重覆盖整片躯干（视口热图里下半身全蓝），`--check` 报 jaw 主导 7499/26575 个顶点、5467 个在下巴以下。
  - 根因：不是求解器，是 `loader/weights.rs::apply_face_weight_rules` 的作用域。它遍历 `body_ranges.first()` 的全部顶点并强制写 jaw/head 权重，而头身合并的模型（role-1 的 `HG_Body` 单一 primitive）里"第一个 body range"就是整具身体；`shell_height` 同样按全身算，退化路径的过渡带被放大到半个身子，身体顶点直接饱和成 jaw。
  - 触发时机：S7 给部件分类加英文先验后 `HG_TeethLower` 被认成下牙，`lower_teeth_geometry` 第一次返回非空，这条规则才开始在导出模型上跑——是 S7 引入的回归。
  - 修法：新增 `head_region_floor`，独立头壳存在时返回 `None`（行为不变）；头身合并时用 body 标注的 `neck` 点圈出头部，规则只在颈线以上生效，头高也按头部算。
  - 回归：`loader::jaw_tests::merged_head_body_keeps_jaw_off_the_torso`（真实资产 role-1，断言颈部以下没有 jaw 主导的顶点）；`cargo test -p model-core` 67 passed / 0 failed。
  - 遗留（用户选择本轮只修越界）：`hand_l/hand_r/toe_l/toe_r` 仍 influences no vertex；求解器仍是欧氏距离反幂衰减，遮挡处会串权重。

- [x] **S7 导出模型适配与无头全链实测（2026-12-19 落地）**
  - 目标：任意姿势、任意结构的导出模型都能跑通「身体识别 → 面部识别 → 面部骨网 → 形态键」，不依赖 SHA 资产集的中文命名与独立头壳。
  - 试的角色：`role-1_export.glb`（4 个网格 `HG_Body`/`HG_Eyes`/`HG_TeethLower`/`HG_TeethUpper`，无蒙皮，头身并成一张网格）。查出三处结构差异：
    1. **部件命名是英文**：面部关键词只认中文 → 五官部件一个都选不中。改 `face/shot.rs` 的关键词表（中英文通吃、大小写不敏感）与 `model-core/src/face/parts.rs::name_prior` 的英文先验（`HG_TeethUpper` → 上牙、`HG_Eyes` → 眼球）。
    2. **头身合并成一张网格**：按头壳部件包围盒取景会把整具身体框进画面，脸只剩几十像素，MediaPipe 直接报「no face」。新增 `face/annotate.rs::head_framing`：优先用 body 标注的 head/neck 定位（检测值，最准），其次用面部部件包围盒 + 身体网格顶部（几何自适配，不写死人体比例），都没有才退回按包围盒取景。
    3. **两只眼装在同一个部件里**：包围盒横跨双眼、中心在中轴上，分不出左右。`loader.rs::relocate_eye_pivots` 改为这种情况用 body 标注的 eye_l/eye_r 分侧；`face/parts.rs::assign_bones` 对这类部件不做刚性挂接（否则转一只眼会带着另一只转）。
  - 另一处阻塞：模型没有舌头 → 参考骨网里的 `DEF-tongue.*` 摆不出来 → 重锚定整表失败（`重锚定上下文缺少变形骨`）。改 `model-core/src/face/pose_bake.rs::reanchor_table`：模型没有的部件不参与重锚定，缺骨从表里去掉，缺该部件的表情整条去掉。
  - 顺带修掉一个真实缺陷：`loader.rs::merge_body_detection` 之前不记来源，jaw/eye 回填会盖掉人工点；现在 `DetectedBodyPoint` 带 `source`，合并时写回 `source=mediapipe_face`。
  - 无头实测（在 `%TEMP%` 的副本上跑，不污染 `assets/characters/`）：`--auto-detect` → 33 landmark、更新 23 点、**保留人工点 2 个**（D3 成立）、待确认无；`--auto-detect-face` → 72 地标写入、jaw/eye_l/eye_r 回填（`source=mediapipe_face`，左右对称 +X/−X 正确）、面部骨网 + 52 形态键烘焙完成（6 个眼形未校准，如实报告）。
  - 完成条件：`cargo check` 通过；上面两条命令在导出模型上退出码 0 且产物齐全（`_faceit_landmarks/_rig/_weights/_pose_reanchored/_morphs`）。
  - 从零导入（模型旁没有任何 sidecar）也要能识别：这时身体标注还是几何比例估出来的，`head`/`neck` 的位置不可信——拿它取景会把镜头带偏、MediaPipe 直接报「no face」。因此头部取景分三档：**实测点**（检测或人工拖的 head/neck）→ **面部部件包围盒 + 身体网格顶部**（几何自适配）→ **身体顶部兜底**（模型连独立面部部件都没有时，只用于取景，不产生任何骨架坐标）。新增 `model-core/src/loader.rs::body_landmark_sources` 读 sidecar 的来源标记，`face/annotate.rs::head_framing` 据此只采信实测点。
  - 从零实测（`%TEMP%\` 全新副本，只放 glb）：`--auto-detect-face` 退出码 0，72 地标 + 面部骨网 + 52 形态键齐全；身体标注写出 26 点（23 `geometry_t_pose` + 3 `mediapipe_face`），jaw/eye_l/eye_r 左右对称正确。
  - 回归：`cargo test -p model-core` 66 passed / 0 failed（含新增的 `face::rig_fit::tests::missing_teeth_and_tongue_mark_bones_removed` 与既有面部、下颌、权重单测）；`ai-index check` 退出码 0。
