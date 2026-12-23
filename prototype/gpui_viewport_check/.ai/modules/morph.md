# 形态键与修形

可选下唇侧点试验见 `prototype/gpui_viewport_check/tools/lip_guides.py` 的 `surface` 与 `compare`，使用原模型底色和焊接映射，独立输出候选与曲线误差。

八点动态轮廓对照用 `python prototype/gpui_viewport_check/tools/lip_eight.py compare`，`correct` 在 role-1 预览快照上按口裂高度调整横向收拢和纵向 RBF 位移，仅输出隔离包。

五点外缘隔离对照用 `lip_trial.py` 的 `FACEIT_FIVE=1/pucker/balance` 分批匹配，`lip_review.py <隔离根> --manual --five` 用 `five_review` 追踪 7、73、6、72、8 的三角面重心坐标。`--manual --match --compare-five <候选一> <候选二>` 渲染对照。椭圆残差只衡量两侧点相对参考弧的高度差。

隔离试验从 `prototype/gpui_viewport_check/tools/faceit_reference.py` 进入。`lip_weights.py` 追踪内缘材料点，`lip_trial.py::match_opening` 在 FACEIT_LIP_MATCH 模式求 140% 档三段姿态，`lip_review.py --match` 调用 `matched_gpu` 复用应用滑块渲染。仅用于双模型对照。`FACEIT_LIP_COMPAT=1` 会导出 6 个唇部动作的隔离矩阵探针，比较原版权重与 32% 过渡半宽。当前投影唇厚只是 6 号标注邻域代理，不能作为唇红真实厚度。

拖拽从 app 地图的 controls 到 sculpt_pointer，检查渲染同步查 sync_sculpt，写盘查 save_batch。烘焙与手工修形需分别排查。

首查 `src/app/sculpt.rs` 中的 `sculpt_pointer`。

| 文件 | 职责 |
|---|---|
| `src/app/sculpt.rs` | 烘焙任务、修形模式、指针与快捷键 |
| `crates/model-core/src/face/jaw_range.rs` | Ranges::load 按主快照签名和自动支点加载四档扩展包，Pivot::set_range 标记变更。Preview::append 在原有三个槽内切换姿态，旧数字偏好默认 100%，扩展偏好写作支点编号加冒号和百分比。 |
| `crates/model-core/src/face/jaw_preview.rs` | V3 FaceIt 默认支点与 V4 校准支点皮肤快照，V4 还校验身体标注哈希，均校验面部标注、骨架、映射与静止位置，将 SHA 位移追加到隐藏槽。V4 可选附带九组耳前支点，visible 隐藏内部槽，select 只激活所选组，Pivot 按快照签名持久化选择，人工偏好优先。Amplitude::load 校验同签名数据与候选端点，Pivot::apply 用 pose_weights 混合两个中间姿态和原端点。64 槽中内部占用依次回退为 12、10、1、0，Preview::pivot_for 只发布实际可用控制。jaw_preview_deployed_amplitude 对照正式预览与离线参考。`route` 优先处理下颌控制器，骨骼静止时接收正式 jawOpen 滑块，仅在渲染副本清零已接管的正式权重。`jaw_preview_slider` 覆盖滑块范围和非有限输入 |
| `crates/viewport-render/src/backend/sculpt.rs` | 修形交互计算、坐标转换、视口同步与 jawOpen 预览注入 |
| `crates/model-core/src/face/sculpt.rs` | 焊接空间编辑、版本判断和批量保存 |
| `crates/model-core/src/face/morph.rs` | 形态键集合、槽位索引和加载 |
| `crates/model-core/src/face/pose_bake.rs` | 将 DEF 姿态表重锚定到拟合骨架 |
| `crates/model-core/src/face/morph_bake.rs` | 从姿态和权重烘焙稀疏位移 |
| `crates/model-core/src/face/morph_normals.rs` | 闭眼法线旋转与分段重建 |
