//! 数字人舞台二进制入口：实时窗口（GPUI 外围控件 + Win32 子窗口 wgpu 直接呈现）与取证捕获。

#[path = "../show_ui/mod.rs"]
mod show_ui;

use std::process::ExitCode;

fn main() -> ExitCode {
    match show_ui::run_from_args(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(show_ui::StartError::Usage(message)) => {
            eprintln!("stage-show: {message}\n\n{}", show_ui::USAGE);
            ExitCode::from(2)
        }
        Err(show_ui::StartError::Runtime(error)) => {
            eprintln!("stage-show: 运行失败：{error:#}");
            ExitCode::FAILURE
        }
    }
}
