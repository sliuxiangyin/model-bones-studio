# 面部几何与闭眼

闭眼留缝先查 lid_contact 和 eyelid，周围皮肤旋转看 blink_rotation，阴影转 morph。嘴唇分区查 shell/mouth。

面部检测未找到脸时查 [面部标注](annotation.md) 中 `src/face/annotate.rs` 的 `head_framing`。先核对正式头部标签和静止取景，再检查回投。

首查 `crates/model-core/src/face/lid_contact.rs` 中的 `contact_guard`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/face/parts/bindings.rs` | 主体重选、眼球分区与按对象检查上下牙候选 |
| `crates/model-core/src/face/parts/tests.rs` | 眼球分侧、缺件与分类测试 |
| `src/face/mod.rs` | 宿主面部模块声明 |
| `src/face/shot.rs` | 离屏面部取景、部件筛选与截图（部件关键词中英文通吃，半高换算在这里） |
| `src/face/annotation_overlay.rs` | 离线复刻视口的面部标注叠加出图（地标点 + 连线 + 骨网） |
| `src/face/pose.rs` | 面部姿态验收、采样与出图 |
| `crates/model-core/src/face/mod.rs` | 面部领域子模块导出 |
| `crates/model-core/src/face/frame.rs` | 离屏面部帧数据类型 |
| `crates/model-core/src/face/parts.rs` | 部件分类、刚性挂接和待定报告 |
| `crates/model-core/src/face/bones.rs` | 眼球枢轴和眼眉骨几何推导 |
| `crates/model-core/src/face/faceit.rs` | FaceIt 语义地标、镜像和约束解析 |
| `crates/model-core/src/face/rig_fit.rs` | 基于语义地标拟合 FaceIt 骨架 |
| `crates/model-core/src/face/faceit_weights.rs` | FaceIt 离线烘焙变形骨权重 |
| `crates/model-core/src/face/eyelid.rs` | 焊接网格眼睑边缘排序与配对 |
| `crates/model-core/src/face/lid_contact.rs` | 闭眼分段接触修正 |
| `crates/model-core/src/face/blink_rotation.rs` | 眼睑周边皮肤旋转和拟合 |
| `crates/model-core/src/face/shell.rs` | 头壳与唇线几何入口 |
| `crates/model-core/src/face/shell/geometry.rs` | 头壳焊接、边界环与口裂几何 |
| `crates/model-core/src/face/shell/lip_guide.rs` | 用 FaceIt 6–9 号最终点限定口裂连续区间，校验失败保留原测量 |
| `crates/model-core/src/face/shell/mouth.rs` | 唇面分区和唇线追踪 |
| `crates/viewport-render/src/backend/blink.rs` | 渲染端闭眼状态、检查与显示 |
| `crates/viewport-render/src/backend/blink_compare.rs` | 闭眼对比出图 |
