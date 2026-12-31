//! 启动准备：把参数转成编辑命令与脚本运行器，解码启动资产。

use std::{
    fs,
    path::{Path, PathBuf},
};

use glam::Vec3;
use stage::{
    asset::AssetCache,
    editor::{Command, EditorSession, Mode},
    persist,
    preflight::{self, IoPath},
    scene::{AssetId, InstanceId, Transform},
    script_io::ScriptIo,
};

use super::{
    StartError,
    cli::CliConfig,
    script::{RunState, ScriptRunner, UiVerb, parse_ui_script},
    viewport_bench::BenchOptions,
};

/// 窗口启动前的全部输入。
pub struct Startup {
    pub mode: Mode,
    pub size: (f32, f32),
    pub commands: Vec<Command>,
    pub errors: Vec<String>,
    pub script: Option<ScriptRunner>,
    pub cache: AssetCache,
    /// 启动命令的补充摘要（例如打开场景的资产/对象计数）。
    pub notes: Vec<String>,
    /// 真实视口专项测量配置；None 表示普通启动。
    pub bench: Option<BenchOptions>,
}

/// 解码启动资产并按 资产 → 实例 → 父节点 → 变换 的顺序生成命令。
pub fn prepare(cli: CliConfig) -> Result<Startup, StartError> {
    if cli.viewport_bench.is_some() && cli.script_path.is_some() {
        return Err(StartError::Usage(
            "--viewport-bench 不能与 --ui-script 同时使用".into(),
        ));
    }
    if let Some(bench) = &cli.viewport_bench {
        preflight_bench(&cli, bench)?;
    }
    let bench = cli.viewport_bench.clone();
    let mut cache = AssetCache::new();
    let mut commands = Vec::new();
    let mut errors = Vec::new();
    let mut notes = Vec::new();
    if let Some(path) = &cli.open {
        let (contents, summary) = load_open(path, &mut cache)?;
        commands.push(Command::OpenScene { contents });
        notes.push(summary);
    } else {
        collect_assets(&cli, &mut cache, &mut commands, &mut errors)?;
        collect_instances(&cli, &mut commands)?;
        collect_parents(&cli, &mut commands)?;
        collect_sets(&cli, &mut commands)?;
    }
    if let Some(time) = cli.time {
        commands.push(Command::ViewSetFixedTime { time: Some(time) });
    }
    let script = prepare_script(&cli)?;
    Ok(Startup {
        mode: cli.mode,
        size: cli.size,
        commands,
        errors,
        script,
        cache,
        notes,
        bench,
    })
}

/// 视口测量报告是输出，场景文档及其声明的资产/外部资源是输入；首次写入前完成预检。
fn preflight_bench(cli: &CliConfig, bench: &BenchOptions) -> Result<(), StartError> {
    let Some(open) = &cli.open else {
        return Err(StartError::Usage(
            "--viewport-bench 需要配合 --open <场景.json> 使用".into(),
        ));
    };
    let mut inputs = vec![IoPath::new("--open", open)];
    for dependency in stage::storage::declared_scene_dependencies(open) {
        inputs.push(IoPath::new(
            format!("--open 依赖 {}", dependency.display()),
            dependency,
        ));
    }
    for asset in &cli.assets {
        inputs.push(IoPath::new(format!("--asset {}", asset.id), &asset.path));
    }
    let outputs = vec![IoPath::new("--viewport-bench 报告", &bench.report)];
    preflight::check_io(&inputs, &outputs).map_err(StartError::Runtime)
}

fn load_open(
    path: &Path,
    cache: &mut AssetCache,
) -> Result<(Box<stage::editor::SceneContents>, String), StartError> {
    let mut loader = |asset_path: &Path| cache.load(asset_path);
    persist::load_scene_contents(path, &mut loader).map_err(|error| {
        StartError::Runtime(anyhow::anyhow!(
            "打开场景 {} 失败：{error:#}",
            path.display()
        ))
    })
}

fn collect_assets(
    cli: &CliConfig,
    cache: &mut AssetCache,
    commands: &mut Vec<Command>,
    errors: &mut Vec<String>,
) -> Result<(), StartError> {
    for asset in &cli.assets {
        let id =
            AssetId::new(&asset.id).map_err(|error| StartError::Usage(format!("{error:#}")))?;
        match cache.load(&asset.path) {
            Ok(data) => commands.push(Command::ImportAsset {
                id,
                path: Some(asset.path.clone()),
                data,
            }),
            Err(error) => errors.push(format!(
                "加载资产 {}（{}）失败：{error:#}",
                asset.id,
                asset.path.display()
            )),
        }
    }
    Ok(())
}

fn collect_instances(cli: &CliConfig, commands: &mut Vec<Command>) -> Result<(), StartError> {
    for instance in &cli.instances {
        let id = InstanceId::new(&instance.id).map_err(|e| StartError::Usage(format!("{e:#}")))?;
        let asset =
            AssetId::new(&instance.asset).map_err(|e| StartError::Usage(format!("{e:#}")))?;
        commands.push(Command::CreateInstance {
            id: id.clone(),
            name: id.as_str().to_string(),
            asset,
            parent: None,
            transform: Transform::IDENTITY,
        });
    }
    Ok(())
}

fn collect_parents(cli: &CliConfig, commands: &mut Vec<Command>) -> Result<(), StartError> {
    for parent in &cli.parents {
        let id = InstanceId::new(&parent.id).map_err(|e| StartError::Usage(format!("{e:#}")))?;
        let parent = parent
            .parent
            .as_ref()
            .map(InstanceId::new)
            .transpose()
            .map_err(|e| StartError::Usage(format!("{e:#}")))?;
        commands.push(Command::SetParent { id, parent });
    }
    Ok(())
}

fn collect_sets(cli: &CliConfig, commands: &mut Vec<Command>) -> Result<(), StartError> {
    for set in &cli.sets {
        let id = InstanceId::new(&set.id).map_err(|e| StartError::Usage(format!("{e:#}")))?;
        let transform = Transform::from_rotation_y(set.yaw)
            .with_translation(Vec3::from_array(set.translation))
            .with_scale(Vec3::from_array(set.scale));
        commands.push(Command::SetTransform { id, transform });
    }
    Ok(())
}

fn prepare_script(cli: &CliConfig) -> Result<Option<ScriptRunner>, StartError> {
    let Some(path) = &cli.script_path else {
        return Ok(None);
    };
    let dir: PathBuf = cli
        .evidence_dir
        .clone()
        .ok_or_else(|| StartError::Usage("--ui-script 需要 --evidence-dir".into()))?;
    let text = fs::read_to_string(path).map_err(|error| {
        StartError::Usage(format!("无法读取 --ui-script {}：{error}", path.display()))
    })?;
    let actions = parse_ui_script(&text).map_err(StartError::Usage)?;
    preflight_evidence(cli, &actions)?;
    fs::create_dir_all(&dir).map_err(|error| {
        StartError::Usage(format!(
            "无法创建 --evidence-dir {}：{error}",
            dir.display()
        ))
    })?;
    Ok(Some(ScriptRunner {
        actions,
        dir,
        next: 0,
        state: RunState::Idle,
    }))
}

/// 取证输出预检：界面脚本与资产（含 glTF 外部缓冲与贴图）是输入，
/// 证据目录里的 `steps.json` 与每一步的 ready / go / png 是输出。
///
/// 判定口径与无头入口一致（规范化路径、文件身份与必需目录）：
/// 证据目录指向资产目录、脚本文件叫 `steps.json` 之类的写法都在打开窗口前拒绝，
/// 取证输出不会覆盖任何输入。
fn preflight_evidence(cli: &CliConfig, actions: &[UiVerb]) -> Result<(), StartError> {
    let Some(dir) = &cli.evidence_dir else {
        return Ok(());
    };
    let mut io = ScriptIo::new();
    if let Some(path) = &cli.script_path {
        io.add_input(IoPath::new("--ui-script", path));
    }
    if let Some(path) = &cli.open {
        io.add_scene_input("--open", path);
        io.mark_current_document(path);
    }
    for asset in &cli.assets {
        io.add_asset_input(format!("--asset {}", asset.id), &asset.path);
    }
    let mut first_save_path = PathBuf::from("scene.json");
    for action in actions {
        collect_action_io(&mut io, action, &mut first_save_path);
    }
    io.add_output(IoPath::new("steps.json", dir.join("steps.json")));
    for index in 1..=actions.len() {
        for suffix in ["ready", "go", "png"] {
            io.add_output(IoPath::new(
                format!("step-{index:02}.{suffix}"),
                dir.join(format!("step-{index:02}.{suffix}")),
            ));
        }
    }
    io.check().map_err(StartError::Runtime)
}

/// 按界面动作顺序收集 I/O：首次保存路径与 `file-save` 点击也计入输出。
fn collect_action_io(io: &mut ScriptIo, action: &UiVerb, first_save_path: &mut PathBuf) {
    match action {
        UiVerb::Stage(line) => io.apply_step(&line.step),
        UiVerb::Path(value) => *first_save_path = PathBuf::from(value),
        UiVerb::Click(id) if id == "file-save" => {
            io.note_ui_click_save(first_save_path);
        }
        UiVerb::ExpectFail(inner) => collect_action_io(io, inner, first_save_path),
        _ => {}
    }
}

/// 依次应用启动命令到新会话；返回每一步的结果文本（成功或失败）。
pub fn apply_startup(session: &mut EditorSession, startup: &Startup) -> Vec<String> {
    let mut log = Vec::new();
    for command in &startup.commands {
        let name = command.name();
        match session.apply(command.clone()) {
            Ok(effect) => log.push(format!(
                "{name}：成功（模型{}，历史{}）",
                effect.model_changed, effect.history_pushed
            )),
            Err(error) => log.push(format!("{name}：失败：{error:#}")),
        }
    }
    log.extend(startup.notes.iter().cloned());
    log
}

#[cfg(test)]
mod r4_tests;

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use stage::editor::Mode;

    use crate::app::cli::{AssetArg, CliConfig};
    use crate::app::script::{UiVerb, parse_ui_script};

    use super::preflight_evidence;

    fn actions(text: &str) -> Vec<UiVerb> {
        parse_ui_script(text).expect("解析界面脚本")
    }

    /// 单测运行目录：只在本轮登记的目录里创建，结束时整目录删除。
    fn scratch(name: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("workspace")
            .join("tests")
            .join("stage")
            .join("P2")
            .join("r3-unit")
            .join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("创建单测目录");
        root
    }

    /// 写一份声明了外部缓冲与外部贴图的最小 glTF。
    fn sample_gltf(dir: &std::path::Path) -> PathBuf {
        let gltf = dir.join("sample.gltf");
        fs::write(
            &gltf,
            r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"geom.bin","byteLength":4}],"images":[{"uri":"tex.png"}]}"#,
        )
        .expect("写 glTF");
        fs::write(dir.join("geom.bin"), b"data").expect("写外部缓冲");
        fs::write(dir.join("tex.png"), b"png!").expect("写外部贴图");
        gltf
    }

    fn config(evidence: PathBuf, asset: Option<PathBuf>, script: Option<PathBuf>) -> CliConfig {
        CliConfig {
            open: None,
            assets: asset
                .map(|path| {
                    vec![AssetArg {
                        id: "table".into(),
                        path,
                    }]
                })
                .unwrap_or_default(),
            instances: Vec::new(),
            parents: Vec::new(),
            sets: Vec::new(),
            mode: Mode::Edit,
            size: (1280.0, 720.0),
            time: None,
            script_path: script,
            evidence_dir: Some(evidence),
            viewport_bench: None,
        }
    }

    #[test]
    fn a_script_named_steps_json_in_the_evidence_dir_is_rejected() {
        let dir = scratch("app-script-steps-json");
        let script = dir.join("steps.json");
        fs::write(&script, "quit\n").expect("写脚本");
        let error = preflight_evidence(
            &config(dir.clone(), None, Some(script.clone())),
            &actions("quit\n"),
        )
        .expect_err("取证输出不得覆盖界面脚本");
        assert!(format!("{error:?}").contains("路径冲突"));
        assert_eq!(fs::read_to_string(&script).unwrap(), "quit\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_external_buffer_named_steps_json_is_rejected() {
        let dir = scratch("app-external-steps-json");
        let gltf = sample_gltf(&dir);
        let buffer = dir.join("geom.bin");
        fs::rename(&buffer, dir.join("steps.json")).expect("改名外部缓冲");
        let text = fs::read_to_string(&gltf).expect("读 glTF");
        fs::write(&gltf, text.replace("geom.bin", "steps.json")).expect("改 URI");
        let error = preflight_evidence(&config(dir.clone(), Some(gltf), None), &actions("quit\n"))
            .expect_err("取证输出不得覆盖资产外部缓冲");
        assert!(format!("{error:?}").contains("路径冲突"));
        assert_eq!(fs::read(dir.join("steps.json")).unwrap(), b"data");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_script_named_like_a_step_file_in_the_evidence_dir_is_rejected() {
        let dir = scratch("app-script-step-file");
        let script = dir.join("step-02.png");
        fs::write(&script, "quit\n").expect("写脚本");
        let error = preflight_evidence(
            &config(dir.clone(), None, Some(script)),
            &actions("quit\nquit\n"),
        )
        .expect_err("每一步的 ready/go/png 都算输出");
        assert!(format!("{error:?}").contains("路径冲突"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fresh_evidence_dir_passes() {
        let dir = scratch("app-fresh-evidence");
        let gltf = sample_gltf(&dir);
        let evidence = dir.join("evidence");
        let script = dir.join("script.txt");
        fs::write(&script, "quit\n").expect("写脚本");
        preflight_evidence(
            &config(evidence.clone(), Some(gltf), Some(script)),
            &actions("quit\nquit\nquit\n"),
        )
        .expect("全新证据目录应通过");
        assert!(!evidence.exists(), "预检不得创建证据目录");
        let _ = fs::remove_dir_all(&dir);
    }

    fn config_with_open(evidence: PathBuf, open: PathBuf, script: PathBuf) -> CliConfig {
        let mut config = config(evidence, None, Some(script));
        config.open = Some(open);
        config
    }

    #[test]
    fn ui_script_file_steps_cannot_overwrite_script_assets_or_evidence_outputs() {
        let dir = scratch("app-ui-script-io");

        // 保存目标指向界面脚本本身。
        let script = dir.join("script.txt");
        let text = format!("save {}\nquit\n", script.display());
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(
            &config(dir.join("evidence-script"), None, Some(script.clone())),
            &actions(&text),
        )
        .expect_err("UI 脚本不得覆盖自身");
        assert!(format!("{error:?}").contains("路径冲突"));
        assert_eq!(fs::read_to_string(&script).unwrap(), text);

        // 保存目标指向资产主文件或声明的外部缓冲。
        let gltf = sample_gltf(&dir);
        for (name, target) in [("asset", gltf.clone()), ("external", dir.join("geom.bin"))] {
            let script = dir.join(format!("script-{name}.txt"));
            let text = format!("save {}\nquit\n", target.display());
            fs::write(&script, &text).expect("写脚本");
            let error = preflight_evidence(
                &config(
                    dir.join(format!("evidence-{name}")),
                    Some(gltf.clone()),
                    Some(script),
                ),
                &actions(&text),
            )
            .expect_err("UI 脚本保存不得覆盖源资产或外部资源");
            assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
        }
        assert_eq!(fs::read(dir.join("geom.bin")).unwrap(), b"data");

        // 保存目标指向取证输出 steps.json 与步骤文件。
        for name in ["steps.json", "step-01.png", "step-01.go", "step-01.ready"] {
            let evidence = dir.join(format!("evidence-out-{}", name.replace('.', "-")));
            let target = evidence.join(name);
            let script = dir.join(format!("script-out-{name}.txt"));
            let text = format!("save {}\nquit\n", target.display());
            fs::write(&script, &text).expect("写脚本");
            let error = preflight_evidence(
                &config(evidence.clone(), None, Some(script)),
                &actions(&text),
            )
            .expect_err("UI 脚本保存不得覆盖取证输出");
            assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
            assert!(!evidence.exists(), "预检不得创建证据目录");
        }

        // open 与 relink 的输入同样不能被取证输出覆盖。
        let evidence = dir.join("evidence-open");
        let script = dir.join("script-open.txt");
        let text = format!("open {}\nquit\n", evidence.join("steps.json").display());
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(&config(evidence, None, Some(script)), &actions(&text))
            .expect_err("UI 脚本 open 输入不得与取证输出冲突");
        assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");

        let evidence = dir.join("evidence-relink");
        let script = dir.join("script-relink.txt");
        let text = format!(
            "relink table={}\nquit\n",
            evidence.join("step-01.png").display()
        );
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(&config(evidence, None, Some(script)), &actions(&text))
            .expect_err("UI 脚本 relink 输入不得与取证输出冲突");
        assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");

        // 无文档界面首次保存路径同样受保护：脚本、外部资源与证据输出不能被点击保存覆盖。
        let script = dir.join("script-first-save.txt");
        let text = format!("path {}\nclick file-save\nquit\n", script.display());
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(
            &config(
                dir.join("evidence-first-script"),
                None,
                Some(script.clone()),
            ),
            &actions(&text),
        )
        .expect_err("首次保存不得覆盖脚本");
        assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
        assert_eq!(fs::read_to_string(&script).unwrap(), text);

        let external = dir.join("geom.bin");
        let script = dir.join("script-first-external.txt");
        let text = format!("path {}\nclick file-save\nquit\n", external.display());
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(
            &config(
                dir.join("evidence-first-external"),
                Some(gltf.clone()),
                Some(script),
            ),
            &actions(&text),
        )
        .expect_err("首次保存不得覆盖外部资源");
        assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");

        let evidence = dir.join("evidence-first-out");
        let script = dir.join("script-first-out.txt");
        let text = format!(
            "path {}\nclick file-save\nquit\n",
            evidence.join("steps.json").display()
        );
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(
            &config(evidence.clone(), None, Some(script)),
            &actions(&text),
        )
        .expect_err("首次保存不得覆盖证据输出");
        assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
        assert!(!evidence.exists(), "预检不得创建证据目录");

        let fresh = dir.join("fresh-project").join("first-scene.json");
        let script = dir.join("script-first-ok.txt");
        let text = format!("path {}\nclick file-save\nquit\n", fresh.display());
        fs::write(&script, &text).expect("写脚本");
        preflight_evidence(
            &config(dir.join("evidence-first-ok"), None, Some(script)),
            &actions(&text),
        )
        .expect("全新的首次保存目标应通过预检");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_script_in_place_save_of_current_document_passes() {
        let dir = scratch("app-ui-in-place");
        let project = dir.join("project");
        fs::create_dir_all(&project).expect("创建工程目录");
        let scene = project.join("scene.json");
        fs::write(
            &scene,
            "{\"version\":1,\"assets\":[],\"objects\":[],\"lights\":[],\"environment\":{},\"cameras\":[],\"default_camera\":null}\n",
        )
        .expect("写场景");

        let script = dir.join("script-open-save.txt");
        let text = "save\nquit\n";
        fs::write(&script, text).expect("写脚本");
        preflight_evidence(
            &config_with_open(dir.join("evidence-open"), scene.clone(), script),
            &actions(text),
        )
        .expect("--open 后原地保存应通过");

        let script = dir.join("script-open-line.txt");
        let text = format!("open {}\nsave\nquit\n", scene.display());
        fs::write(&script, &text).expect("写脚本");
        preflight_evidence(
            &config(dir.join("evidence-open-line"), None, Some(script)),
            &actions(&text),
        )
        .expect("脚本打开后原地保存应通过");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_script_click_save_with_existing_document_protects_later_open() {
        let dir = scratch("app-ui-click-existing");
        let project = dir.join("project");
        fs::create_dir_all(&project).expect("创建工程目录");
        let scene = project.join("scene.json");
        fs::write(
            &scene,
            "{\"version\":1,\"assets\":[],\"objects\":[],\"lights\":[],\"environment\":{},\"cameras\":[],\"default_camera\":null}\n",
        )
        .expect("写场景");

        let ok_text = "click file-save\nquit\n";
        let ok_script = dir.join("click-only.txt");
        fs::write(&ok_script, ok_text).expect("写脚本");
        preflight_evidence(
            &config_with_open(dir.join("evidence-click-ok"), scene.clone(), ok_script),
            &actions(ok_text),
        )
        .expect("已有文档点击保存应通过");

        let text = format!("click file-save\nopen {}\nquit\n", scene.display());
        let script = dir.join("click-late-open.txt");
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(
            &config_with_open(dir.join("evidence-click-late"), scene.clone(), script),
            &actions(&text),
        )
        .expect_err("已有文档点击保存后的同名 open 输入必须受保护");
        assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
        assert!(!dir.join("evidence-click-late").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_failed_first_save_with_missing_parent_does_not_hide_evidence_conflict() {
        let dir = scratch("app-ui-notfound-first-save");
        let evidence = dir.join("evidence");
        let missing = dir.join("missing-dir").join("a.json");
        let text = format!(
            "path {}\n!click file-save\npath {}\nclick file-save\nquit\n",
            missing.display(),
            evidence.join("steps.json").display()
        );
        let script = dir.join("script.txt");
        fs::write(&script, &text).expect("写脚本");
        let error = preflight_evidence(
            &config(evidence.clone(), None, Some(script)),
            &actions(&text),
        )
        .expect_err("首次保存失败后不得让后续点击绕过取证输出冲突");
        assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
        assert!(!evidence.exists(), "预检拒绝不得创建证据目录");
        let _ = fs::remove_dir_all(&dir);
    }
}
