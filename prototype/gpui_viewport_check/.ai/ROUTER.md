# 按问题选入口

每行给出一个可查的定义。只读命中的地图。路径从原型目录算起。

| 地图 | 常见问题 | 首查符号 |
|---|---|---|
| [应用状态与输入](modules/app.md) | 撤销重做看 history_key，拖拽、滚轮先看 controls，原生子窗口漏事件再查 native_viewport | `viewport_mouse_up_at` |
| [GPUI](modules/ui.md) | 顶栏和面板先看 panels，树节点看 inspector，共用颜色看 palette | `top_bar` |
| [视口与着色器](modules/viewport.md) | 画面异常从 draw 查起，资源绑定看 init | `new_with_size` |
| [面部几何与闭眼](modules/face.md) | 闭眼留缝先查 lid_contact 和 eyelid，周围皮肤旋转看 blink_rotation，阴影转 morph | `contact_guard` |
| [形态键与修形](modules/morph.md) | 拖拽从 app 地图的 controls 到 sculpt_pointer，检查渲染同步查 sync_sculpt，写盘查 save_batch | `sculpt_pointer` |
| [SHA](modules/skeleton.md) | 骨名与数量看 config，父子和轴向看 specs，生成异常对照 checks | `generate_draft_skeleton` |
| [蒙皮与权重](modules/skinning.md) | 全身变形先查通用求解，局部异常再看脸手覆盖 | `apply_face_weight_rules` |
| [姿态控制](modules/pose.md) | 交互查应用层，控制器定义和命中查领域层，画错查后端 | `controller_by_id` |
| [手部关节](modules/hand.md) | 检测失败看 landmarker，点落在表面看 hand_fit，握拳拉伸看 finger | `center_joints` |
| [标注与重算](modules/annotation.md) | 侧栏看 drawer，点位拖动从 app 查起，覆盖层看后端，保存与重算看 regen | `annotation_state` |
| [资源与模型](modules/loader.md) | 路径失败查 runtime，GLB 数据异常查 loader，导出异常查 export | `export_glb` |
| [启动与检查](modules/cli.md) | 命令行开关查 cli，生成操作查 generate，检查结果查 pipeline 与 report | `main` |
