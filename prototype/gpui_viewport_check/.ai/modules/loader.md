# 资源与模型

路径失败查 runtime，GLB 数据异常查 loader，导出异常查 export。权重处理转 skinning。

首查 `crates/model-core/src/export.rs` 中的 `export_glb`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/lib.rs` | 领域库入口、兼容别名与公共导出 |
| `crates/model-core/src/runtime.rs` | 可执行文件相对资源和模型路径解析 |
| `crates/model-core/src/loader.rs` | GLB 网格、贴图加载和角色数据组装 |
| `src/glb_info.rs` | GLB 容器与结构摘要（不加载模型即可诊断导出） |
| `crates/model-core/src/export.rs` | 导出静止网格与 SHA 蒙皮 GLB |
