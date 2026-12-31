//! P3 R4 界面预检单测：保存失败分支保留原文档或无文档分支的保守覆盖。

use std::{fs, path::PathBuf};

use stage::editor::Mode;

use crate::app::cli::{AssetArg, CliConfig};
use crate::app::script::{UiVerb, parse_ui_script};

use super::preflight_evidence;

fn scratch(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("workspace")
        .join("tests")
        .join("stage")
        .join("P3")
        .join("unit")
        .join("app")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("创建单测目录");
    root
}

fn minimal_scene() -> &'static str {
    "{\"version\":1,\"assets\":[],\"objects\":[],\"lights\":[],\"environment\":{},\"cameras\":[],\"default_camera\":null}\n"
}

fn actions(text: &str) -> Vec<UiVerb> {
    parse_ui_script(text).expect("解析界面脚本")
}

fn config(
    evidence: PathBuf,
    open: Option<PathBuf>,
    asset: Option<PathBuf>,
    script: PathBuf,
) -> CliConfig {
    CliConfig {
        open,
        assets: asset
            .map(|path| {
                vec![AssetArg {
                    id: "extra".into(),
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
        script_path: Some(script),
        evidence_dir: Some(evidence),
        viewport_bench: None,
    }
}

#[test]
fn ui_failed_first_save_keeps_no_document_branch_and_protects_later_open() {
    let dir = scratch("ui-r4-first-save");
    let project = dir.join("project");
    fs::create_dir_all(project.join("assets")).expect("创建工程目录");
    let scene = project.join("scene.json");
    fs::write(&scene, minimal_scene()).expect("写场景");
    let asset = project.join("assets/extra.glb");
    fs::write(&asset, b"glb").expect("写资产占位");
    let other = dir.join("other");
    fs::create_dir_all(&other).expect("创建其他目录");
    let before = fs::read(&scene).unwrap();
    let evidence = dir.join("evidence");
    let text = format!(
        "path {}\n!click file-save\npath {}\nclick file-save\nopen {}\nquit\n",
        other.join("a.json").display(),
        scene.display(),
        scene.display()
    );
    let script = dir.join("script.txt");
    fs::write(&script, &text).expect("写脚本");
    let error = preflight_evidence(
        &config(evidence.clone(), None, Some(asset), script),
        &actions(&text),
    )
    .expect_err("首次保存失败后无文档分支继续点击不得漏掉后续输入 A");
    assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
    assert!(!evidence.exists(), "预检拒绝不得创建证据目录");
    assert_eq!(fs::read(&scene).unwrap(), before, "预检不得改写场景 A");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ui_expected_failed_save_then_save_and_open_is_rejected() {
    let dir = scratch("ui-r4-save-branch");
    let project = dir.join("project");
    fs::create_dir_all(&project).expect("创建工程目录");
    let scene = project.join("scene.json");
    fs::write(&scene, minimal_scene()).expect("写场景");
    let other = dir.join("other");
    fs::create_dir_all(&other).expect("创建其他目录");
    let before = fs::read(&scene).unwrap();
    let evidence = dir.join("evidence");
    let text = format!(
        "!save {}\nsave\nopen {}\nquit\n",
        other.join("a.json").display(),
        scene.display()
    );
    let script = dir.join("script.txt");
    fs::write(&script, &text).expect("写脚本");
    let error = preflight_evidence(
        &config(evidence.clone(), Some(scene.clone()), None, script),
        &actions(&text),
    )
    .expect_err("界面预期失败保存后继续保存并重开必须拒绝");
    assert!(format!("{error:?}").contains("路径冲突"), "{error:?}");
    assert!(!evidence.exists(), "预检拒绝不得创建证据目录");
    assert_eq!(fs::read(&scene).unwrap(), before, "预检不得改写场景 A");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ui_normal_save_as_then_click_save_passes() {
    let dir = scratch("ui-r4-save-as-ok");
    let project = dir.join("project");
    fs::create_dir_all(&project).expect("创建工程目录");
    let scene = project.join("scene.json");
    fs::write(&scene, minimal_scene()).expect("写场景");
    let evidence = dir.join("evidence");
    let text = format!(
        "save {}\nclick file-save\nquit\n",
        project.join("copy.json").display()
    );
    let script = dir.join("script.txt");
    fs::write(&script, &text).expect("写脚本");
    preflight_evidence(
        &config(evidence.clone(), Some(scene), None, script),
        &actions(&text),
    )
    .expect("正常另存后点击保存应通过预检");
    assert!(!evidence.exists(), "预检不得创建证据目录");
    let _ = fs::remove_dir_all(&dir);
}
