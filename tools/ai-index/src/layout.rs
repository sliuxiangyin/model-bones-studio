use super::*;

/// 视为「脚本」的文件扩展名，必须落在允许目录内
const SCRIPT_EXTS: &[&str] = &["ps1", "py", "sh", "bat", "cmd", "js", "cjs", "mjs"];

/// 不扫描的目录名：构建产物、依赖与客户端缓存
const SKIP_DIRS: &[&str] = &[
    ".git",
    ".venv",
    ".workbuddy",
    ".box-agent",
    ".box-agent-scratch",
    ".worktrees",
    "target",
    "target-verify",
    "node_modules",
    "venv",
    "bin",
    "generated",
    "__pycache__",
];

/// 例外文件：设计稿配套源码，不是工具脚本
const EXEMPT: &[&str] = &[
    "projects/ui-design/controller-example-assets/demo.js",
    "projects/ui-design/faceit-ui.js",
];

/// 是否为脚本文件
fn is_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SCRIPT_EXTS.contains(&e))
}

/// 允许落位的脚本目录：仓库级 tools/ 与项目级 projects/<项目>/tools/
fn allowed(rel: &str) -> bool {
    if EXEMPT.contains(&rel) {
        return true;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.first() == Some(&"tools") {
        return true;
    }
    parts.len() > 3 && parts[0] == "projects" && parts[2] == "tools"
}

/// git 已跟踪的文件集合；不在 git 仓库或 git 不可用时返回空
fn tracked(repo: &Path) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let root = repo.to_string_lossy();
    let Ok(out) = std::process::Command::new("git")
        .arg("-C")
        .arg(root.as_ref())
        .args(["ls-files", "-z", "--full-name"])
        .output()
    else {
        return set;
    };
    if !out.status.success() {
        return set;
    }
    for raw in out.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        if let Ok(text) = String::from_utf8(raw.to_vec()) {
            set.insert(text.replace('\\', "/"));
        }
    }
    set
}

/// 递归收集脚本文件，路径写成仓库根相对
fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if kind.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk(&path, &rel, out);
        } else if kind.is_file() && is_script(&path) {
            out.push(rel);
        }
    }
}

/// 脚本落位检查：返回越界落位与仍在 git 索引里的脚本
pub(super) fn repo_issues(repo: &Path) -> Vec<String> {
    let mut scripts = Vec::new();
    walk(repo, "", &mut scripts);
    scripts.sort();
    let tracked = tracked(repo);
    let mut issues = Vec::new();
    for rel in &scripts {
        if !allowed(rel) {
            issues.push(format!("脚本落位违规：{rel} 只允许 tools/ 或 projects/<项目>/tools/"));
        }
    }
    for rel in &scripts {
        if EXEMPT.contains(&rel.as_str()) {
            continue;
        }
        if tracked.contains(rel) {
            issues.push(format!(
                "脚本仍在 git 索引：{rel} 脚本只保留本地，请 git rm --cached {rel}"
            ));
        }
    }
    issues
}
