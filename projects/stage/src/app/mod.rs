//! Stage P2 开发者界面模块（只装配界面，不改场景逻辑）。
//!
//! 入口是 `run_from_args`：解析参数 → 解码启动资产并准备启动命令 →
//! 打开暗色三栏窗口。编辑命令一律经 `EditorSession::apply` 进入模型。

mod actions;
mod camera_actions;
pub mod cli;
mod editor;
mod editor_fields;
mod gizmo;
mod gpu;
mod launch;
mod panel_cameras;
mod panel_inspector;
mod panel_lighting;
mod panel_status;
mod panel_toolbar;
mod panel_tree;
mod panel_viewport;
mod script;
mod scripting;
mod startup;
mod view;
mod viewport_bench;
mod viewport_bench_report;
mod widgets;

/// 启动失败：参数或脚本文件问题退出码 2，其余运行错误退出码 1。
#[derive(Debug)]
pub enum StartError {
    Usage(String),
    Runtime(anyhow::Error),
}

impl From<anyhow::Error> for StartError {
    fn from(error: anyhow::Error) -> Self {
        StartError::Runtime(error)
    }
}

/// 解析参数并启动界面；帮助直接打印用法后返回。
pub fn run_from_args(args: Vec<String>) -> Result<(), StartError> {
    viewport_bench::mark_launch_start();
    if cli::wants_help(&args) {
        println!("{}", cli::USAGE);
        return Ok(());
    }
    let config = cli::parse_cli(&args).map_err(StartError::Usage)?;
    let startup = startup::prepare(config).map_err(|error| match error {
        StartError::Usage(message) => StartError::Usage(message),
        StartError::Runtime(error) => StartError::Runtime(error),
    })?;
    match launch::run(startup) {
        Ok(()) => match viewport_bench::take_failure() {
            Some(message) => Err(StartError::Runtime(anyhow::anyhow!(message))),
            None => Ok(()),
        },
        Err(error) => Err(StartError::Runtime(error)),
    }
}
