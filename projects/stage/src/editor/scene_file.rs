//! 编辑会话里的场景文档数据：打开、重新关联与保存共用的纯数据载体。
//!
//! 编辑层不读盘；这些结构由宿主（入口装配或存储层）准备好后经命令传入。
//! 灯光与环境由 P4 解释；机位与默认机位在 P5 扩展为可编辑的完整描述。

use std::{path::PathBuf, sync::Arc};

use serde_json::Value;

use crate::{
    asset::AssetData,
    scene::{AssetId, Scene},
};

/// 作者配置：P3 只携带并写回，P4/P5 再解释。
#[derive(Debug, Clone, PartialEq)]
pub struct AuthorConfig {
    pub lights: Value,
    pub environment: Value,
    pub cameras: Value,
    pub default_camera: Value,
}

impl Default for AuthorConfig {
    fn default() -> Self {
        Self {
            lights: Value::Array(Vec::new()),
            environment: Value::Object(Default::default()),
            cameras: Value::Array(Vec::new()),
            default_camera: Value::Null,
        }
    }
}

/// 默认机位的完整描述（与机位条目同一结构，兼容旧字段）。
pub use crate::camera::CameraPreset as DefaultCamera;

/// 打开场景时随内容传入的一个资产条目。
#[derive(Debug, Clone, PartialEq)]
pub struct SceneAssetRecord {
    pub id: AssetId,
    /// 用于加载与展示的解析路径。
    pub path: PathBuf,
    /// 场景文档中的相对路径，保存时原样写回。
    pub relative_path: PathBuf,
    pub data: Arc<AssetData>,
    /// 缺失原因；None 表示资产文件正常。
    pub missing: Option<String>,
}

/// 一次打开操作携带的完整场景内容；校验通过后整体替换会话。
#[derive(Debug, Clone, PartialEq)]
pub struct SceneContents {
    pub document_path: PathBuf,
    pub scene: Scene,
    pub assets: Vec<SceneAssetRecord>,
    pub author: AuthorConfig,
    /// 有效默认机位；None 表示文档未指定默认机位，打开时按包围盒取景。
    pub default_camera: Option<DefaultCamera>,
}
