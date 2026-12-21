use super::*;
fn scratch() -> tempfile::TempDir {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    fs::create_dir_all(&dir).unwrap();
    tempfile::tempdir_in(dir).unwrap()
}
#[test]
fn syntax_and_ranges() -> Result<()> {
    let src = "// fn fake() {}\r\nimpl A {\r\n pub fn edit<T>(&self, t:T){\r\n let s=\"}\"; fn nested(){}\r\n }\r\n}\r\ntrait B {fn edit();}";
    let symbols = symbols::parse("a.rs", src)?;
    assert_eq!(
        (symbols[0].name.as_str(), symbols[0].start, symbols[0].end),
        ("A::edit", 3, 5)
    );
    assert_eq!(symbols[1].name, "A::edit::nested");
    assert_eq!(symbols.last().unwrap().name, "B::edit");
    Ok(())
}
#[test]
fn shader_ranges() -> Result<()> {
    let items = symbols::parse(
        "s.wgsl",
        "// fn fake(){}\n@vertex fn vert() {\nif true { }\n}\nfn frag(){}",
    )?;
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].start, items[0].end), (2, 4));
    Ok(())
}
#[test]
fn incremental_and_recovery() -> Result<()> {
    let dir = scratch();
    let cache = dir.path().join("test.json");
    let mut src = BTreeMap::from([
        ("a.rs".into(), "fn one(){}".into()),
        ("b.rs".into(), "fn two(){}".into()),
    ]);
    assert_eq!(refresh(&cache, &src, false)?.1, 2);
    assert_eq!(refresh(&cache, &src, false)?.1, 0);
    src.insert("a.rs".into(), "fn new(){}".into());
    assert!(refresh(&cache, &src, true).is_err());
    let (idx, n, _) = refresh(&cache, &src, false)?;
    assert_eq!(n, 1);
    assert_eq!(idx["a.rs"].symbols[0].name, "new");
    let text = src.remove("a.rs").unwrap();
    src.insert("renamed.rs".into(), text);
    let (_, n, r) = refresh(&cache, &src, false)?;
    assert_eq!((n, r), (1, 1));
    src.remove("b.rs");
    assert_eq!(refresh(&cache, &src, false)?.2, 1);
    let old = fs::read(&cache)?;
    src.insert("bad.rs".into(), "fn (".into());
    assert!(refresh(&cache, &src, false).is_err());
    assert_eq!(fs::read(&cache)?, old);
    src.remove("bad.rs");
    fs::write(&cache, "{")?;
    assert_eq!(refresh(&cache, &src, false)?.1, 1);
    Ok(())
}
#[test]
fn query_refresh_and_ambiguity() -> Result<()> {
    let dir = scratch();
    let p = dir.path();
    fs::create_dir(p.join("src"))?;
    fs::create_dir(p.join("crates"))?;
    let query = |args: &[&str]| run(p, &args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    fs::write(p.join("src/a.rs"), "fn main(){}")?;
    query(&["show", "main"])?;
    fs::write(p.join("src/b.wgsl"), "fn main(){}")?;
    assert!(query(&["show", "main"]).is_err());
    query(&["show", "main", "src/a.rs"])?;
    fs::write(p.join("src/a.rs"), "fn changed(){}")?;
    query(&["show", "changed"])?;
    query(&["show", "main"])?;
    Ok(())
}
#[test]
fn project_routes() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../prototype/gpui_viewport_check");
    let dir = scratch();
    let (idx, _, _) = refresh(&dir.path().join("test.json"), &sources(&root)?, false)?;
    validate(&root, &idx)?;
    for (key, name) in [
        ("src/app/sculpt.rs", "StudioPrototype::sculpt_pointer"),
        ("crates/viewport-render/src/pick.wgsl", "cs_pick"),
        ("crates/model-core/src/face/lid_contact.rs", "contact_guard"),
    ] {
        assert!(idx[key].symbols.iter().any(|s| s.name == name));
    }
    Ok(())
}

#[test]
fn scoped_selection_and_bulk_failures() -> Result<()> {
    let dir = scratch();
    let repo = dir.path().canonicalize()?;
    fs::create_dir(repo.join(".ai"))?;
    fs::write(
        repo.join(".ai/PROJECTS.md"),
        "| `a` | rust |\n| `b` | rust |\n| `web` | docs |",
    )?;
    for id in ["a", "b", "web"] {
        let root = repo.join("prototype").join(id);
        fs::create_dir_all(root.join(".ai/modules"))?;
        fs::write(root.join("AGENTS.md"), "")?;
        fs::write(root.join(".ai/HANDOFF.md"), "")?;
        if id == "web" {
            fs::write(root.join(".ai/ROUTER.md"), "| `design.html` | demo |")?;
            continue;
        }
        fs::create_dir_all(root.join("src"))?;
        fs::write(
            root.join("src/main.rs"),
            format!("fn main(){{}} fn {id}(){{}}"),
        )?;
        fs::write(
            root.join(".ai/ROUTER.md"),
            "[entry](modules/test.md) `main`",
        )?;
        fs::write(
            root.join(".ai/modules/test.md"),
            "首查 `src/main.rs` `main`\n| `src/main.rs` | demo |",
        )?;
    }
    let call = |cwd: &Path, args: &[&str]| {
        projects::dispatch(
            &repo,
            cwd,
            &args.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        )
    };
    let a = repo.join("prototype/a/src");
    assert!(call(&repo, &["symbol", "main"]).is_err());
    assert!(call(&repo, &["--project", "../a", "update"]).is_err());
    assert!(call(&a, &["--project", "b", "check", "--all"]).is_err());
    call(&a, &["symbol", "a"])?;
    assert!(call(&a, &["symbol", "b"]).is_err());
    assert!(!repo.join("prototype/b/.ai/generated").exists());
    call(&a, &["--project", "b", "symbol", "b"])?;
    call(&repo, &["update", "--all"])?;
    assert!(!repo.join("prototype/web/.ai/generated").exists());
    assert!(call(&repo, &["check", "--all"]).is_err());
    fs::write(repo.join("prototype/web/design.html"), "")?;
    call(&repo, &["check", "--all"])?;
    Ok(())
}
#[test]
fn repo_marker_requires_projects_file() -> Result<()> {
    let dir = scratch();
    let repo = dir.path().join("repo");
    fs::create_dir_all(repo.join(".ai/sub"))?;
    fs::write(repo.join(".ai/PROJECTS.md"), "| `a` | rust |")?;
    assert_eq!(repo_marker(&repo.join(".ai/sub")), Some(repo.clone()));
    let other = dir.path().join("other");
    fs::create_dir_all(&other)?;
    assert_ne!(repo_marker(&other), Some(other.clone()));
    Ok(())
}
#[test]
fn doc_links_paths_and_commands() -> Result<()> {
    let dir = scratch();
    let repo = dir.path().canonicalize()?;
    let root = repo.join("prototype/demo");
    fs::create_dir_all(root.join(".ai"))?;
    fs::create_dir_all(root.join("src"))?;
    fs::create_dir_all(root.join("tests"))?;
    fs::write(root.join("src/main.rs"), "fn main(){}")?;
    fs::write(root.join("tests/ok_test.rs"), "")?;
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n")?;
    fs::write(root.join(".ai/ROUTER.md"), "# 路由\n")?;
    fs::write(root.join(".ai/HANDOFF.md"), "# 交接\n")?;
    let agents = root.join("AGENTS.md");
    fs::write(
        &agents,
        "# 入口\n见 [路由](.ai/ROUTER.md)，代码在 `src/main.rs`。\n跑 `cargo test --locked --test ok_test`。\n",
    )?;
    assert!(docs::project_issues(&root, &repo)?.is_empty());
    fs::write(&agents, "# 入口\n见 [路由](.ai/缺失.md)\n")?;
    assert!(!docs::project_issues(&root, &repo)?.is_empty());
    fs::write(&agents, "# 入口\n代码在 `src/ghost.rs`。\n")?;
    assert!(!docs::project_issues(&root, &repo)?.is_empty());
    fs::write(&agents, "# 入口\n话轮状态在 src/ghost.rs，音频走接口。\n")?;
    assert!(!docs::project_issues(&root, &repo)?.is_empty());
    fs::write(&agents, "# 入口\n话轮状态在 src/main.rs。\n")?;
    assert!(docs::project_issues(&root, &repo)?.is_empty());
    fs::write(&agents, "# 入口\n跑 `cargo test --locked --test ghost_test`。\n")?;
    assert!(!docs::project_issues(&root, &repo)?.is_empty());
    fs::write(&agents, "# 入口\n跑 `cargo test --locked -p ghost_pkg`。\n")?;
    assert!(!docs::project_issues(&root, &repo)?.is_empty());
    fs::write(&agents, "# 入口\n跑 `cargo test --locked -p demo`。\n")?;
    assert!(docs::project_issues(&root, &repo)?.is_empty());
    Ok(())
}
#[test]
fn repo_docs_are_checked() -> Result<()> {
    let dir = scratch();
    let repo = dir.path().canonicalize()?;
    fs::create_dir_all(repo.join(".ai"))?;
    fs::write(repo.join(".ai/PROJECTS.md"), "| `demo` | rust |\n")?;
    let entry = repo.join("AGENTS.md");
    fs::write(&entry, "# 入口\n见 [注册表](.ai/PROJECTS.md)。\n")?;
    assert!(docs::repo_issues(&repo).is_empty());
    fs::write(&entry, "# 入口\n见 [缺失](.ai/缺失.md)。\n")?;
    assert!(!docs::repo_issues(&repo).is_empty());
    Ok(())
}
#[test]
fn script_placement_is_enforced() -> Result<()> {
    let dir = scratch();
    let repo = dir.path().canonicalize()?;
    fs::create_dir_all(repo.join("tools"))?;
    fs::create_dir_all(repo.join("prototype/a/tools"))?;
    fs::create_dir_all(repo.join("prototype/a/artifacts"))?;
    fs::create_dir_all(repo.join("prototype/ui-design/controller-example-assets"))?;
    fs::write(repo.join("tools/ok.ps1"), "")?;
    fs::write(repo.join("prototype/a/tools/ok.py"), "")?;
    fs::write(
        repo.join("prototype/ui-design/controller-example-assets/demo.js"),
        "",
    )?;
    assert!(layout::repo_issues(&repo).is_empty());
    fs::write(repo.join("prototype/a/artifacts/stray.py"), "")?;
    fs::write(repo.join("prototype/a/loose.ps1"), "")?;
    let issues = layout::repo_issues(&repo);
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert!(issues[0].contains("prototype/a/artifacts/stray.py"));
    assert!(issues[1].contains("prototype/a/loose.ps1"));
    Ok(())
}

#[test]
fn tracked_scripts_are_reported() -> Result<()> {
    let dir = scratch();
    let repo = dir.path().canonicalize()?;
    let root = repo.to_string_lossy().into_owned();
    let init = std::process::Command::new("git")
        .args(["-C", root.as_str(), "init"])
        .output()?;
    if !init.status.success() {
        return Ok(());
    }
    fs::create_dir_all(repo.join("tools"))?;
    fs::write(repo.join("tools/keep.ps1"), "")?;
    std::process::Command::new("git")
        .args(["-C", root.as_str(), "add", "tools/keep.ps1"])
        .output()?;
    let issues = layout::repo_issues(&repo);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].contains("tools/keep.ps1"));
    assert!(issues[0].contains("git 索引"));
    Ok(())
}
#[test]
fn repo_scripts_stay_untracked() -> Result<()> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
    let issues = layout::repo_issues(&repo);
    let tracked: Vec<&String> = issues.iter().filter(|i| i.contains("git 索引")).collect();
    assert!(tracked.is_empty(), "{tracked:?}");
    Ok(())
}

#[test]
fn source_layouts() -> Result<()> {
    let dir = scratch();
    let p = dir.path();
    for folder in [
        "src",
        "tests",
        "crates/domain/src",
        "crates/domain/tests",
        "debugger/src",
        "debugger/tests",
        "target",
        "configs",
    ] {
        let d = p.join(folder);
        fs::create_dir_all(&d)?;
        fs::write(d.join("test.rs"), "fn ok(){}")?;
    }
    let src = sources(p)?;
    assert_eq!(src.len(), 6);
    assert!(src.contains_key("debugger/src/test.rs"));
    assert!(!src.contains_key("configs/test.rs"));
    Ok(())
}
