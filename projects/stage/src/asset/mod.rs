//! 资产层：glTF 解码、CPU 缓存与只读资产数据。
//!
//! 资产层只依赖场景层的公共数据与基础数学，不持有 GPU 句柄；
//! 上传由渲染层按需完成，同一资产被多个实例引用时只解码一次。

mod cache;
mod data;
mod gltf_load;
mod gltf_read;

pub use cache::{AssetCache, normalize_path};
pub use data::{
    AlphaMode, AssetData, AssetStats, DrawItem, ImageData, MaterialData, MeshData, NodeData,
    PrimitiveData,
};
pub use gltf_load::{declared_external_inputs, load_asset};
