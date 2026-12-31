//! Stage 场景库入口。
//!
//! P0 装配无头清屏验证需要的模块；P1 增加场景层、资产层、相机与多模型绘制。
//! 模块边界按 蓝图/Stage/02-架构与数据.md 划分：场景层只依赖基础数学，
//! 资产层负责解码与缓存，渲染层只读快照与资产、不写盘，
//! 落盘与报告属于入口层。

pub mod asset;
pub mod camera;
pub mod character;
pub mod cli;
pub mod editor;
pub mod environment;
pub mod image_io;
pub mod persist;
pub mod preflight;
pub mod render;
pub mod scene;
pub mod script_io;
pub mod show;
pub mod spatial;
pub mod storage;
