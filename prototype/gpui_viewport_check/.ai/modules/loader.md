# 资源与模型

路径失败查 runtime，GLB 数据异常查 loader，导出异常查 export。权重处理转 skinning。

首查 `crates/model-core/src/export.rs` 中的 `export_glb`。

| 文件 | 职责 |
|---|---|
| `crates/model-core/src/lib.rs` | 领域库入口、兼容别名与公共导出 |
| `crates/model-core/src/runtime.rs` | 可执行文件相对资源和模型路径解析 |
| `crates/model-core/src/loader.rs` | GLB 网格、贴图加载和角色数据组装（含部件确认 sidecar 的读写） |
| `crates/model-core/tests/binding_cache.rs` | 隔离双模型验证缓存命中、绕过、损坏恢复和导出一致性 |
| `crates/model-core/src/loader/binding_cache.rs` | 默认求解、独立策略与绕缓存计时、最终权重输入签名 |
| `crates/model-core/src/loader/binding_cache/storage.rs` | 固定宽度记录、数据有效性与校验、原子发布 |
| `crates/model-core/src/loader/binding_cache/tests.rs` | 缓存失效与异常路径回归 |
| `crates/model-core/src/loader/textures.rs` | 实际引用的底色层映射、尺寸与有界解码 |
| `crates/model-core/src/loader/part_sidecar_tests.rs` | 部件确认 sidecar 往返测试：同名节点隔离、人工覆盖、签名作废、空表删除 |
| `crates/model-core/src/loader/part_rules_tests.rs` | 未确认部件不加面部骨、不校正眼球枢轴、不驱动面部权重规则的回归测试（含真实资产不变量） |
| `src/glb_info.rs` | GLB 容器与结构摘要（不加载模型即可诊断导出） |
| `crates/model-core/src/export.rs` | 导出静止网格与 SHA 蒙皮 GLB |
