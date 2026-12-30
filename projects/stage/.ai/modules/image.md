# 图像落盘与校验

首查 `src/image_io.rs` 中的 `check_pixels`。

| 文件 | 职责 |
|---|---|
| `src/image_io.rs` | PNG 编码、同目录独占临时文件的原子落盘与失败清理、独立解码与四角加中心像素校验 |
| `src/lib.rs` | 库入口与模块装配 |
