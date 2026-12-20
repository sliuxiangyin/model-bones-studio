# GPUI

顶栏和面板先看 panels，树节点看 inspector，共用颜色看 palette。点击生效问题转 app。

首查 `src/ui/panels.rs` 中的 `top_bar`。

| 文件 | 职责 |
|---|---|
| `src/ui/annotation_label.rs` | 底栏选中标注的中英文名称与角色左右侧 |
| `src/ui/mod.rs` | 界面子模块入口 |
| `src/ui/shell.rs` | 主窗口 Render 装配与布局 |
| `src/ui/panels.rs` | 顶栏三模式弹出菜单、面板、视口和状态栏 |
| `src/ui/pose_window.rs` | 姿态抽屉与原生视口裁切 |
| `src/ui/inspector/skin.rs` | 骨骼页蒙皮诊断、图例、Ctrl 单击顶点查询与影响骨跳转 |
| `src/ui/inspector.rs` | 检查器卡片、树行和对象层级展示 |
| `src/ui/model_picker.rs` | 视口内的 GLB 文件选择面板 |
| `src/ui/widgets.rs` | 共用面板标题与区块标题、显隐图标、报告行和公共卡片 |
| `src/ui/palette.rs` | 检查器与标注共用字号、主题色和视口背景色 |
| `src/ui/compass.rs` | 检查器正交视角按钮 |
| `src/ui/gizmo.rs` | 视口方向控件与遮挡裁切，命中几何转 viewport |
