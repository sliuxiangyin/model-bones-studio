//! Stage P2 开发者编辑界面二进制入口。
//!
//! 只做启动参数、窗口与面板装配；场景逻辑、命令、权限与历史全部来自
//! `stage::editor`，界面模块放在 `src/app/`，由本文件用 `#[path]` 引入，
//! 不改库入口 `src/lib.rs`。

#[path = "../app/mod.rs"]
mod app;

use std::process::ExitCode;

fn main() -> ExitCode {
    match app::run_from_args(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(app::StartError::Usage(message)) => {
            eprintln!("stage-editor: {message}\n\n{}", app::cli::USAGE);
            ExitCode::from(2)
        }
        Err(app::StartError::Runtime(error)) => {
            eprintln!("stage-editor: 运行失败：{error:#}");
            ExitCode::FAILURE
        }
    }
}
