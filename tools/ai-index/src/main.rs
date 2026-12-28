mod docs;
mod layout;
mod projects;
mod symbols;
#[cfg(test)]
mod tests;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use symbols::Symbol;

#[derive(Serialize, Deserialize)]
struct Entry {
    hash: String,
    lines: usize,
    symbols: Vec<Symbol>,
}
type Index = BTreeMap<String, Entry>;
fn collect(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) -> Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let path = item.path();
        let ty = item.file_type()?;
        if ty.is_dir() {
            collect(root, &path, out)?;
        } else if ty.is_file()
            && matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("rs" | "wgsl")
            )
        {
            let key = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(
                key,
                fs::read_to_string(&path).with_context(|| path.display().to_string())?,
            );
        }
    }
    Ok(())
}
fn sources(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    collect(root, &root.join("src"), &mut out)?;
    for extra in ["tests", "debugger/src", "debugger/tests"] {
        let dir = root.join(extra);
        if dir.is_dir() {
            collect(root, &dir, &mut out)?;
        }
    }
    let crates = root.join("crates");
    if crates.is_dir() {
        for item in fs::read_dir(crates)? {
            let item = item?;
            if !item.file_type()?.is_dir() {
                continue;
            }
            for sub in ["src", "tests"] {
                let dir = item.path().join(sub);
                if dir.is_dir() {
                    collect(root, &dir, &mut out)?;
                }
            }
        }
    }
    Ok(out)
}
fn refresh(
    cache: &Path,
    src: &BTreeMap<String, String>,
    check: bool,
) -> Result<(Index, usize, usize)> {
    let raw = match fs::read(cache) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let prev = raw
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<Index>(bytes).ok());
    let missing = prev.is_none();
    let mut idx = prev.unwrap_or_default();
    let before = idx.len();
    idx.retain(|k, _| src.contains_key(k));
    let removed = before - idx.len();
    let mut changed = 0;
    for (key, text) in src {
        let hash = Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if idx.get(key).is_some_and(|e| e.hash == hash) {
            continue;
        }
        changed += 1;
        if !check {
            let symbols = symbols::parse(key, text).with_context(|| key.clone())?;
            idx.insert(
                key.clone(),
                Entry {
                    hash,
                    lines: text.lines().count(),
                    symbols,
                },
            );
        }
    }
    if missing || changed + removed > 0 {
        ensure!(
            !check,
            "stale or missing index (changed {changed}, removed {removed}), run update"
        );
        let dir = cache.parent().context("cache directory")?;
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(tmp.as_file_mut(), &idx)?;
        tmp.persist(cache)?;
    }
    Ok((idx, changed, removed))
}
fn maps(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(root.join(".ai/modules"))? {
        let p = entry?.path();
        if p.extension().is_some_and(|s| s == "md") {
            out.insert(
                p.file_stem().unwrap().to_string_lossy().into_owned(),
                fs::read_to_string(p)?,
            );
        }
    }
    Ok(out)
}
fn validate(root: &Path, idx: &Index) -> Result<()> {
    let docs = maps(root)?;
    let router = fs::read_to_string(root.join(".ai/ROUTER.md"))?;
    let mut seen = BTreeSet::new();
    for (id, doc) in &docs {
        ensure!(
            router.contains(&format!("modules/{id}.md")),
            "unlinked map: {id}"
        );
        let entry = doc
            .lines()
            .find(|l| l.starts_with("首查 "))
            .context("missing entry")?;
        let mut fields = entry.split('`').skip(1).step_by(2);
        let file = fields.next().context("missing entry path")?;
        let name = fields.next().context("missing entry symbol")?;
        // 同一模块可能在 ROUTER 正文与路由表各出现一次，取同时写出入口符号的那一行。
        let link = format!("(modules/{id}.md)");
        let route_ok = router.lines().any(|l| {
            l.contains(&link) && l.contains(&format!("`{name}`"))
        });
        ensure!(
            route_ok
                && doc.contains(&format!("| `{file}` |"))
                && idx.get(file).is_some_and(|e| e.symbols.iter().any(|s| s
                    .name
                    .rsplit("::")
                    .next()
                    == Some(name))),
            "{id}: stale entry {file} {name}"
        );
        for line in doc.lines().filter(|s| s.starts_with("| `")) {
            let path = line.split('`').nth(1).context("map path")?;
            ensure!(idx.contains_key(path), "{id}: stale path {path}");
            ensure!(seen.insert(path), "duplicate map entry: {path}");
        }
    }
    for link in router.split("](modules/").skip(1) {
        let id = link.split_once(".md)").context("bad module link")?.0;
        ensure!(docs.contains_key(id), "missing map: {id}");
    }
    let missing: Vec<_> = idx.keys().filter(|p| !seen.contains(p.as_str())).collect();
    ensure!(missing.is_empty(), "unmapped: {missing:?}");
    Ok(())
}
fn run(root: &Path, args: &[String]) -> Result<()> {
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    let arg = || args.get(1).context("missing query");
    match cmd {
        "module" => {
            let docs = maps(root)?;
            print!("{}", docs.get(arg()?).context("unknown module")?);
            return Ok(());
        }
        "update" | "check" | "symbol" | "show" | "outline" => {}
        "help" | "--help" => {
            println!(
                "update | check | module ID | outline PATH | symbol NAME [PATH] | show NAME [PATH] [START_LINE]"
            );
            return Ok(());
        }
        _ => bail!("unknown command, use help"),
    }
    let src = sources(root)?;
    let (idx, changed, removed) = refresh(
        &root.join(".ai/generated/index-v1.json"),
        &src,
        cmd == "check",
    )?;
    if matches!(cmd, "update" | "check") {
        if cmd == "check" {
            validate(root, &idx)?;
        }
        println!(
            "{} files, {} fn, {} symbols, parsed {changed}, removed {removed}",
            idx.len(),
            idx.values()
                .flat_map(|e| &e.symbols)
                .filter(|s| s.kind == "fn")
                .count(),
            idx.values().map(|e| e.symbols.len()).sum::<usize>()
        );
        return Ok(());
    }
    let query = arg()?;
    let path = if cmd == "outline" {
        Some(query)
    } else {
        args.get(2)
    }
    .map(|s| s.replace('\\', "/"));
    let line = args.get(3).map(|n| n.parse::<usize>()).transpose()?;
    let mut hits = vec![];
    for (key, e) in &idx {
        if path.as_ref().is_some_and(|p| p != key) {
            continue;
        }
        if cmd == "outline" {
            println!("{key} ({} lines)", e.lines);
            for s in &e.symbols {
                println!("{}-{} {} {}", s.start, s.end, s.kind, s.name);
            }
            return Ok(());
        }
        for s in &e.symbols {
            if (s.name == *query || s.name.ends_with(&format!("::{query}")))
                && line.is_none_or(|n| s.start == n)
            {
                hits.push((key, s));
            }
        }
    }
    ensure!(!hits.is_empty(), "no match");
    for (key, s) in &hits {
        println!("{key}:{}-{} {} {}", s.start, s.end, s.kind, s.name);
    }
    if cmd == "show" {
        ensure!(
            hits.len() == 1,
            "ambiguous, specify path and optionally start line"
        );
        let (key, s) = hits[0];
        for (i, l) in src[key].lines().enumerate().take(s.end).skip(s.start - 1) {
            println!("{} {l}", i + 1);
        }
    }
    Ok(())
}
fn repo_marker(dir: &Path) -> Option<PathBuf> {
    let mut cur = Some(dir);
    while let Some(d) = cur {
        if d.join(".ai/PROJECTS.md").is_file() {
            return Some(d.to_path_buf());
        }
        cur = d.parent();
    }
    None
}
fn repo_root() -> Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(root) = repo_marker(dir) {
                return Ok(root);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        if let Some(root) = repo_marker(&cwd) {
            return Ok(root);
        }
    }
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}
fn main() -> Result<()> {
    projects::dispatch(
        &repo_root()?.canonicalize()?,
        &std::env::current_dir()?,
        &std::env::args().skip(1).collect::<Vec<_>>(),
    )
}
