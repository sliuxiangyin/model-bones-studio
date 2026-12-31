//! 存储层：v1 场景 JSON、授权根资源定位、缺失占位与安全保存。
//!
//! 只依赖场景层与资产层，不持有 GPU 句柄；不解释灯光、环境与机位内容，
//! 但原样保留并写回，避免静默丢弃未知作者配置。

mod atomic;
mod document;
mod paths;
mod placeholder;
mod project;
mod sha256;

pub use atomic::{SaveOutcome, save_document, save_document_with_token};
pub use document::{
    AssetDocument, CameraPreset, ObjectDocument, SCENE_VERSION, SceneDocument,
    default_camera_preset, document_to_json, parse_document_text, validate_document,
};
pub use paths::{
    AssetResolution, document_root, is_within, normalize_relative_path, relative_to_root,
    relative_to_root_allow_missing, resolve_asset_path, resolve_path, resolve_relink_path,
    slash_path, strip_verbatim_prefix, validate_external_inputs, validate_external_list,
};
pub use placeholder::placeholder_asset;
pub use project::{
    OpenedAsset, OpenedHdri, OpenedScene, SceneAuthor, declared_scene_dependencies,
    document_counts, open_scene,
};
pub use sha256::{sha256, sha256_hex};
