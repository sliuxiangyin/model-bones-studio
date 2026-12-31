//! 权限：运行模式允许观察与只读载入，编辑命令在执行入口就被拒绝。

use anyhow::{Result, bail};

use super::command::CommandKind;

/// 会话模式。编辑模式允许全部命令，运行模式只允许观察命令。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Edit,
    Run,
}

impl Mode {
    pub fn label(&self) -> &'static str {
        match self {
            Mode::Edit => "编辑模式",
            Mode::Run => "运行模式",
        }
    }
}

/// 权限检查：先于任何模型改动执行，拒绝时不触碰场景、选择与历史。
pub fn check(mode: Mode, kind: CommandKind, command_name: &str) -> Result<()> {
    match (mode, kind) {
        (Mode::Run, CommandKind::Edit) => bail!(
            "运行模式拒绝执行编辑命令「{command_name}」：布局、机位预设与持久化文件在运行模式下只读"
        ),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_mode_rejects_edits_and_allows_views() {
        let error = check(Mode::Run, CommandKind::Edit, "设置变换").unwrap_err();
        let text = format!("{error:#}");
        assert!(text.contains("运行模式拒绝执行编辑命令"), "{text}");
        assert!(check(Mode::Run, CommandKind::View, "选中").is_ok());
        assert!(check(Mode::Run, CommandKind::Load, "打开场景").is_ok());
        assert!(check(Mode::Run, CommandKind::Edit, "保存场景").is_err());
        assert!(check(Mode::Edit, CommandKind::Edit, "设置变换").is_ok());
        assert!(check(Mode::Edit, CommandKind::View, "选中").is_ok());
        assert!(check(Mode::Edit, CommandKind::Load, "打开场景").is_ok());
    }
}
