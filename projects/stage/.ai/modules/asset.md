# 资产层

首查 `src/asset/gltf_load.rs` 中的 `load_asset`。

| 文件 | 职责 |
|---|---|
| `src/asset/mod.rs` | 资产层模块声明与导出 |
| `src/asset/data.rs` | 资产 CPU 数据：节点、网格、图元、材质、图像与规模统计 |
| `src/asset/gltf_load.rs` | glTF 入口：扩展检查、场景选择、节点深度优先展开、网格、材质、未实现特性记录与外部输入路径记录（`declared_external_inputs`；URI 解析对齐 gltf 1.4.1 的 `data:`、`file:`/`file://`、相对路径百分号解码与其他 scheme 拒绝） |
| `src/asset/gltf_read.rs` | 图元与图像读取：accessor 越界按缓冲损坏报错，图像统一转 RGBA8 |
| `src/asset/cache.rs` | 按规范化路径复用解码结果，强制重载失败保留原条目，统计请求、解码与失败次数 |
| `tests/p1_asset_load.rs` | 资产加载集成测试：多节点多材质、缺外部贴图、缓冲长度不符、accessor 越界、空模型、必需扩展、场景回退、缓存复用与失败不留条目 |
| `tests/support/mod.rs` | 集成测试夹具：合成 GLB 与 glTF 写入器、损坏输入构造、独占运行目录 |

资产层不持有 GPU 句柄；同一资产被多个实例引用时只解码一次，上传由渲染层按需完成。
