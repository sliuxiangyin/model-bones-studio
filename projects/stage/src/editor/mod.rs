//! 编辑层：命令、权限、历史、选择与变换事务。
//!
//! 编辑层只依赖场景层、资产 CPU 数据与空间查询，不直接操作 GPU，
//! 也不写盘；文件读写与界面属于宿主。

mod command;
mod hierarchy;
mod history;
mod permission;
mod runner;
mod scene_file;
mod script;
mod script_camera;
mod script_lighting;
mod script_time;
mod session;
mod transform_tool;

pub use command::{Command, CommandKind};
pub use hierarchy::HierarchyRow;
pub use history::{History, HistoryEntry};
pub use permission::Mode;
pub use runner::{
    AssetLoader, ScriptHost, StepOutcome, UnsupportedHost, run_script, run_script_with_host,
    state_summary,
};
pub use scene_file::{AuthorConfig, DefaultCamera, SceneAssetRecord, SceneContents};
pub use script::{ScriptLine, ScriptStep, parse_script};
pub use session::{
    AssetEntry, CameraRouteAction, CameraRouteReport, CameraRouteStatus, CommandEffect,
    EditorSession, TimeSource,
};
pub use transform_tool::{DragState, TransformDelta, TransformKind, TransformSpace};
