# 跨模块定位

- 宿主 src/main.rs 调用 cli::run。src/cli.rs 通过 path 属性加载 src/generate.rs。GPUI 控件在 src/ui，StudioPrototype 的状态和方法分布在 src/app.rs 与 src/app/ 下，按任务选对应实现。
- 渲染库 crates/viewport-render 依赖 model-core。宿主用 render 别名。输入问题沿 app/controls → 应用状态或共享数据 → service / backend 查，渲染问题从 backend/draw 和 init 反查。Windows 子窗口由 app/native_viewport 管理，GPU 表面由 backend/surface 管理。
- 领域库 crates/model-core 不依赖 GPUI 与 WGPU。crate::pose、skeleton、skinning 对应 rig 下的模块。遇到旧路径先核对宿主 main.rs 和相应库 lib.rs 的重导出。
- 两份 character.wgsl 分工不同。backend/init.rs 引用 viewport-render 版本，model-core 的 config.rs 测试读取同库版本。改关节数量时两处都检查。屏幕坐标、场景坐标与 SHA 坐标不能直接混用。

只在追溯决策时读仓库根目录的决策记录，旧设计文档中的行号和结构可能已经变化。
