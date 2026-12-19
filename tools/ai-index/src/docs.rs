use super::*;

/// 正文中按路径出现的首段目录
const PATH_ROOTS: [&str; 11] = [
    "src",
    "tests",
    "crates",
    "debugger",
    "tools",
    "assets",
    "artifacts",
    "configs",
    "models",
    "prototype",
    ".ai",
];

/// 反引号包住的片段
fn spans(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        match rest.find('`') {
            Some(end) => {
                out.push(rest[..end].to_string());
                rest = &rest[end + 1..];
            }
            None => break,
        }
    }
    out
}

/// markdown 链接目标
fn link_targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("](") {
        rest = &rest[i + 2..];
        match rest.find(')') {
            Some(j) => {
                let raw = rest[..j].trim();
                out.push(raw.trim_matches(|c| c == '<' || c == '>').to_string());
                rest = &rest[j + 1..];
            }
            None => break,
        }
    }
    out
}

/// 正文里连续的路径片段
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '.' || ch == '/' || ch == '\\' {
            cur.push(ch);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 编译产物与索引缓存随环境变化，不参与校验
fn skip_path(norm: &str) -> bool {
    norm.ends_with(".exe") || norm.contains(".ai/generated/")
}

/// 反引号片段按路径核对的判定
fn path_like(token: &str) -> bool {
    if token.is_empty() || token.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    if token.starts_with('-')
        || token.contains('<')
        || token.contains('>')
        || token.contains('*')
        || token.contains('{')
        || token.contains('}')
        || token.contains('|')
    {
        return false;
    }
    let norm = token.replace('\\', "/");
    norm.contains('/') && !skip_path(&norm)
}

/// 正文里按路径核对的判定：首段必须是已知目录
fn text_path_like(token: &str) -> bool {
    let norm = token.replace('\\', "/");
    if !norm.contains('/') || norm.ends_with('/') {
        return false;
    }
    if norm.contains('*')
        || norm.contains('{')
        || norm.contains('}')
        || norm.contains('<')
        || norm.contains('>')
        || norm.contains('|')
    {
        return false;
    }
    if skip_path(&norm) {
        return false;
    }
    PATH_ROOTS.contains(&norm.split('/').next().unwrap_or(""))
}

fn exists_in(target: &str, bases: &[&Path]) -> bool {
    let norm = target.replace('\\', "/");
    if norm.starts_with('/') {
        return Path::new(&norm).exists();
    }
    bases.iter().any(|base| base.join(&norm).exists())
}

/// 仓库下登记的原型目录
fn project_roots(repo: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(repo.join("prototype")) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.push(path);
        }
    }
    out
}

/// 项目内的 Cargo.toml
fn manifests(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 2 {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if name.starts_with("target") {
                    continue;
                }
                stack.push((path, depth + 1));
            } else if path.file_name().and_then(|s| s.to_str()) == Some("Cargo.toml") {
                out.push(path);
            }
        }
    }
    out
}

/// Cargo.toml 中的包名与显式测试目标名
fn manifest_entries(path: &Path) -> (Vec<String>, Vec<String>) {
    let mut packages = Vec::new();
    let mut tests = Vec::new();
    let mut section = String::new();
    for line in fs::read_to_string(path).unwrap_or_default().lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_string();
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        if key.trim() != "name" {
            continue;
        }
        let value = value.trim().trim_matches('"').to_string();
        match section.as_str() {
            "package" => packages.push(value),
            "test" => tests.push(value),
            _ => {}
        }
    }
    (packages, tests)
}

fn package_names(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for manifest in manifests(root) {
        out.extend(manifest_entries(&manifest).0);
    }
    out
}

fn test_names(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for manifest in manifests(root) {
        out.extend(manifest_entries(&manifest).1);
    }
    let tests = root.join("tests");
    if tests.is_dir() {
        for entry in fs::read_dir(&tests).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    out.push(stem.to_string());
                }
            }
        }
    }
    out
}

/// 核对文档里的 cargo 命令引用的测试目标与包名
fn check_commands(doc: &Path, label: &str, root: &Path, issues: &mut Vec<String>) {
    let Ok(text) = fs::read_to_string(doc) else {
        return;
    };
    let packages = package_names(root);
    let tests = test_names(root);
    for line in text.lines().filter(|l| l.contains("cargo test")) {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        for (i, token) in tokens.iter().enumerate() {
            let kind = match *token {
                "--test" => "test",
                "-p" | "--package" => "package",
                _ => continue,
            };
            let Some(raw) = tokens.get(i + 1) else {
                continue;
            };
            let value: String = raw
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if value.is_empty() {
                continue;
            }
            let known = if kind == "test" {
                tests.iter().any(|t| t == &value)
            } else {
                packages.iter().any(|p| p == &value)
            };
            if !known {
                issues.push(format!("{label}: 未知 {kind} 目标 {value}"));
            }
        }
    }
}

/// 核对单个文档的链接、路径与命令
fn check_doc(doc: &Path, label: &str, bases: &[&Path], root: &Path, issues: &mut Vec<String>) {
    let Ok(text) = fs::read_to_string(doc) else {
        return;
    };
    let dir = doc.parent().unwrap_or(root);
    let mut scope: Vec<&Path> = vec![dir];
    scope.extend(bases.iter().copied());
    for target in link_targets(&text) {
        if target.is_empty()
            || target.starts_with('#')
            || target.starts_with("http://")
            || target.starts_with("https://")
            || target.starts_with("mailto:")
        {
            continue;
        }
        let path = target.split('#').next().unwrap_or(&target);
        if path.is_empty() || !exists_in(path, &scope) {
            issues.push(format!("{label}: 链接目标不存在 {target}"));
        }
    }
    let tokens = spans(&text);
    for token in &tokens {
        if path_like(token) && !exists_in(token, &scope) {
            issues.push(format!("{label}: 路径不存在 {token}"));
        }
    }
    let seen: BTreeSet<&str> = tokens.iter().map(String::as_str).collect();
    let link_list = link_targets(&text);
    let links: BTreeSet<&str> = link_list.iter().map(String::as_str).collect();
    for token in words(&text) {
        if seen.contains(token.as_str()) || links.contains(token.as_str()) {
            continue;
        }
        if text_path_like(&token) && !exists_in(&token, &scope) {
            issues.push(format!("{label}: 路径不存在 {token}"));
        }
    }
    check_commands(doc, label, root, issues);
}

/// 项目文档：入口、路由、交接，外加可选的验证说明
fn project_docs(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for name in ["AGENTS.md", ".ai/ROUTER.md", ".ai/HANDOFF.md"] {
        let path = root.join(name);
        ensure!(path.is_file(), "missing {name}");
        out.push(path);
    }
    let validation = root.join(".ai/VALIDATION.md");
    if validation.is_file() {
        out.push(validation);
    }
    Ok(out)
}

/// 校验单个项目的文档，返回问题列表
pub(super) fn project_issues(root: &Path, repo: &Path) -> Result<Vec<String>> {
    let id = root.file_name().and_then(|s| s.to_str()).unwrap_or("project");
    let mut issues = Vec::new();
    for doc in project_docs(root)? {
        let rel = doc
            .strip_prefix(root)
            .unwrap_or(&doc)
            .to_string_lossy()
            .replace('\\', "/");
        let label = format!("{id}/{rel}");
        check_doc(&doc, &label, &[root, repo], root, &mut issues);
    }
    Ok(issues)
}

/// 校验仓库级文档；没有根 AGENTS.md 时跳过
pub(super) fn repo_issues(repo: &Path) -> Vec<String> {
    let entry = repo.join("AGENTS.md");
    if !entry.is_file() {
        return Vec::new();
    }
    let mut docs = vec![entry];
    for name in [
        ".ai/INDEX.md",
        ".ai/PROJECTS.md",
        ".ai/ARCHITECTURE.md",
        ".ai/RUST_RULES.md",
    ] {
        let path = repo.join(name);
        if path.is_file() {
            docs.push(path);
        }
    }
    let projects = project_roots(repo);
    let mut bases: Vec<&Path> = vec![repo];
    bases.extend(projects.iter().map(|p| p.as_path()));
    let mut issues = Vec::new();
    for doc in docs {
        let label = doc
            .strip_prefix(repo)
            .unwrap_or(&doc)
            .to_string_lossy()
            .replace('\\', "/");
        check_doc(&doc, &label, &bases, repo, &mut issues);
    }
    issues
}
