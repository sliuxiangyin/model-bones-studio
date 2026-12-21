use super::*;

struct Project {
    id: String,
    root: PathBuf,
    rust: bool,
}
fn registry(repo: &Path) -> Result<Vec<Project>> {
    let text = fs::read_to_string(repo.join(".ai/PROJECTS.md"))?;
    let mut projects = Vec::new();
    let mut names = BTreeSet::new();
    for row in text.lines().filter(|l| l.starts_with("| `")) {
        let mut fields = row.split('|').skip(1).map(str::trim);
        let id = fields.next().context("project id")?.trim_matches('`');
        ensure!(
            !id.is_empty()
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                && names.insert(id),
            "invalid or duplicate project {id}"
        );
        let rust = match fields.next() {
            Some("rust") => true,
            Some("docs") => false,
            _ => bail!("bad project type for {id}"),
        };
        projects.push(Project {
            id: id.into(),
            root: repo.join("prototype").join(id),
            rust,
        });
    }
    ensure!(!projects.is_empty(), "empty .ai/PROJECTS.md");
    Ok(projects)
}
fn execute(project: &Project, repo: &Path, args: &[String]) -> Result<()> {
    let root = &project.root;
    if args[0] == "check" {
        let issues = docs::project_issues(root, repo)?;
        ensure!(issues.is_empty(), "{}", issues.join("\n"));
    }
    if project.rust {
        return run(root, args);
    }
    match args[0].as_str() {
        "update" => println!("docs only, no cache"),
        "check" => {
            let doc = fs::read_to_string(root.join(".ai/ROUTER.md"))?;
            let mut count = 0;
            for line in doc.lines().filter(|l| l.starts_with("| `")) {
                let path = line.split('`').nth(1).context("design path")?;
                ensure!(root.join(path).is_file(), "missing {path}");
                count += 1;
            }
            ensure!(count > 0, "empty design map");
            println!("{count} documented paths");
        }
        _ => bail!("docs only, read .ai/ROUTER.md"),
    }
    Ok(())
}
pub(super) fn dispatch(repo: &Path, cwd: &Path, args: &[String]) -> Result<()> {
    let projects = registry(repo)?;
    let (name, cmd) = match args {
        [flag, id, rest @ ..] if flag == "--project" => (Some(id), rest),
        [flag] if flag == "--project" => bail!("missing project id"),
        _ => (None, args),
    };
    if cmd.is_empty() || matches!(cmd[0].as_str(), "--help" | "help" | "list") {
        println!("ai-index [--project ID] (update | check | module ID | outline PATH | symbol NAME [PATH] | show NAME [PATH] [LINE])
ai-index (check | update) --all");
        for p in projects {
            println!("{} ({})", p.id, if p.rust { "rust" } else { "docs" });
        }
        return Ok(());
    }
    let bulk = matches!(cmd[0].as_str(), "update" | "check");
    let repo_issues = if bulk && cmd[0] == "check" {
        let mut issues = docs::repo_issues(repo);
        issues.extend(layout::repo_issues(repo));
        issues
    } else {
        Vec::new()
    };
    if cmd.iter().any(|s| s == "--all") {
        ensure!(
            bulk && name.is_none() && cmd.len() == 2,
            "use update --all or check --all"
        );
        let mut failed = 0;
        for issue in &repo_issues {
            println!("{issue}");
        }
        for project in projects {
            print!("{}: ", project.id);
            if let Err(err) = execute(&project, repo, &cmd[..1]) {
                println!("{err:#}");
                failed += 1;
            }
        }
        ensure!(
            failed == 0 && repo_issues.is_empty(),
            "{} check(s) failed",
            failed + repo_issues.len()
        );
        return Ok(());
    }
    ensure!(
        !bulk || cmd.len() == 1,
        "unexpected argument, put --project ID before command"
    );
    let cwd = cwd.canonicalize()?;
    let p = projects
        .iter()
        .find(|p| match name {
            Some(id) => &p.id == id,
            None => cwd.starts_with(&p.root),
        })
        .context("unknown or ambiguous project, use --project ID (see list)")?;
    let scoped = execute(p, repo, cmd).with_context(|| p.id.clone());
    if repo_issues.is_empty() {
        return scoped;
    }
    let repo_text = repo_issues.join("\n");
    match scoped {
        Ok(()) => Err(anyhow!("{repo_text}")),
        Err(err) => Err(anyhow!("{repo_text}\n{err:#}")),
    }
}
