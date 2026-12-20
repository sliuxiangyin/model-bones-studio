# 按问题选入口

每行给出一个可查的定义。只读命中的地图。路径从原型目录算起。

| 地图 | 常见问题 | 首查符号 |
|---|---|---|
| [应用状态与输入](modules/app.md) | 打开 GLB 看 open_model_picker，关闭后模式切换看 poll_model_dialog，撤销重做看 history_key，拖拽、滚轮先看 controls，原生子窗口漏事件再查 native_viewport | `viewport_mouse_up_at` |
| [GPUI](modules/ui.md) | 顶栏和面板先看 panels，树节点看 inspector，共用颜色看 palette | `top_bar` |
| [视口与着色器](modules/viewport.md) | 轴向正交与透视切换查 camera 和 app 的 set_view，画面异常从 draw 查起，资源绑定看 init，GLB 首帧查 `new_progressive`、后台查 `poll_background`、同步贴图查 `create_texture_resources` | `new_with_size` |
| [面部几何与闭眼](modules/face.md) | 闭眼留缝先查 lid_contact 和 eyelid，周围皮肤旋转看 blink_rotation，阴影转 morph | `contact_guard` |
| [形态键与修形](modules/morph.md) | 拖拽从 app 地图的 controls 到 sculpt_pointer，检查渲染同步查 sync_sculpt，写盘查 save_batch | `sculpt_pointer` |
| [SHA](modules/skeleton.md) | 骨名与数量看 config，父子和轴向看 specs，生成异常对照 checks | `generate_draft_skeleton` |
| [蒙皮与权重](modules/skinning.md) | 蒙皮检查与分区看 skinning、pose/body_probes，热图、主导骨、拉伸和顶点查询看 ui/inspector/skin 与 viewport，绑定缓存看 loader/binding_cache，P0 蒙皮基线与性能复测看 p0_baseline | `apply_face_weight_rules` |
| [姿态控制](modules/pose.md) | 交互查应用层，控制器定义和命中查领域层，画错查后端 | `controller_by_id` |
| [手部关节](modules/hand.md) | 检测失败看 landmarker，点落在表面看 hand_fit，握拳拉伸看 finger | `center_joints` |
| [人体姿态检测](modules/pose_detect.md) | 检测失败看 detect 与 FFI，取景看 shot，索引对应看 mapping | `detect_pose` |
| [标注与重算](modules/annotation.md) | 标注模式、草稿挂起与 Tab 看 app/modes，保存和取消留在原页看 app/annotations/session，自动绑定对象聚合看 app/parts，菜单看 topbar，单手框选看 hand_editor，自动校正、居中和贴肤看 correction，人工确认和分级复检看 app/correction 与 report，撤销看 app/history，保存失败看 regen/rollback，点位拖动从 app 查起，覆盖层看后端，保存与重算看 regen | `annotation_state` |
| [资源与模型](modules/loader.md) | 路径失败查 runtime，GLB 数据异常查 loader，导出异常查 export | `export_glb` |
| [启动与检查](modules/cli.md) | 命令行开关查 cli，生成操作查 generate，检查结果查 pipeline 与 report | `main` |
