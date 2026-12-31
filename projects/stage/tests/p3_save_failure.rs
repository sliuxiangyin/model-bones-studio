//! A33：写失败/替换失败/非法文档不破坏旧文件与内存，运行模式拒绝保存与重连。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path};

use glam::Vec3;
use p3_common::{TestDir, create_project, open_project, write_triangle_glb};
use serde_json::{Value, json};
use stage::{
    asset::AssetCache,
    editor::{Command, Mode},
    scene::{AssetId, Transform},
    storage::{self, AssetDocument, ObjectDocument, SceneDocument},
};

fn chair_id() -> AssetId {
    AssetId::new("chair").unwrap()
}

fn disk_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).expect("读取场景文件")
}

fn temp_files(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("读工程目录")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".scene.json.") && name.ends_with(".tmp"))
        .collect()
}

#[test]
fn save_failure_keeps_old_file_and_session_snapshot_then_recovers() {
    let dir = TestDir::acquire("a33-save-failure");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    session
        .apply(Command::Select {
            ids: vec![p3_common::instance_id("chair-a")],
        })
        .unwrap();
    session
        .apply(Command::SetTransform {
            id: p3_common::instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(-2.5, 0.25, 0.0)),
        })
        .unwrap();
    let snapshot = session.snapshot().unwrap();
    let selection = session.selection().to_vec();
    let history = (session.history().undo_len(), session.history().redo_len());
    let document_path = session.document_path().map(Path::to_path_buf);
    let old_bytes = disk_bytes(&project.scene);
    let old_hash = storage::sha256_hex(&old_bytes);

    // 失败注入一：临时文件同名路径已被目录占用，创建临时文件失败。
    let token = "a33-collision";
    let collision = project.root.join(format!(".scene.json.{token}.tmp"));
    fs::create_dir(&collision).expect("创建冲突目录");
    let error = stage::persist::save_scene_file(&mut session, None, Some(token))
        .expect_err("临时文件创建失败应返回错误");
    let message = format!("{error:#}");
    assert!(message.contains("临时文件"), "{message}");
    assert!(collision.is_dir(), "失败不得删除已存在的同名目录");
    fs::remove_dir(&collision).unwrap();
    assert_eq!(
        disk_bytes(&project.scene),
        old_bytes,
        "旧文件必须逐字节不变"
    );
    assert_eq!(storage::sha256_hex(&disk_bytes(&project.scene)), old_hash);
    assert_eq!(
        session.snapshot().unwrap(),
        snapshot,
        "失败后内存快照必须不变"
    );
    assert_eq!(session.selection(), selection.as_slice());
    assert_eq!(
        (session.history().undo_len(), session.history().redo_len()),
        history
    );
    assert_eq!(
        session.document_path().map(Path::to_path_buf),
        document_path
    );
    assert!(temp_files(&project.root).is_empty());

    // 失败注入二（Windows）：以只读共享占住旧文件，允许读取但禁止替换。
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1)
            .open(&project.scene)
            .expect("只读共享打开旧文件");
        let error = stage::persist::save_scene_file(&mut session, None, Some("a33-locked"))
            .expect_err("旧文件被占用时替换应失败");
        let message = format!("{error:#}");
        assert!(
            message.contains("替换场景文件") || message.contains("原场景文件"),
            "{message}"
        );
        drop(lock);
        assert_eq!(
            disk_bytes(&project.scene),
            old_bytes,
            "替换失败后旧文件不变"
        );
        assert_eq!(storage::sha256_hex(&disk_bytes(&project.scene)), old_hash);
        assert_eq!(session.snapshot().unwrap(), snapshot);
        assert_eq!(session.selection(), selection.as_slice());
        assert_eq!(
            (session.history().undo_len(), session.history().redo_len()),
            history
        );
        assert_eq!(
            session.document_path().map(Path::to_path_buf),
            document_path
        );
        assert!(
            temp_files(&project.root).is_empty(),
            "替换失败后必须清理本次临时文件：{:?}",
            temp_files(&project.root)
        );
    }

    // 解除失败注入后正常保存成功：旧摘要进入报告，新文件反映内存改动。
    let report = stage::persist::save_scene_file(&mut session, None, None).expect("恢复正常保存");
    assert_eq!(
        report.outcome.sha256_before.as_deref(),
        Some(old_hash.as_str())
    );
    let new_bytes = disk_bytes(&project.scene);
    assert_ne!(new_bytes, old_bytes);
    assert_eq!(report.outcome.sha256_after, storage::sha256_hex(&new_bytes));
    let saved: Value = serde_json::from_slice(&new_bytes).unwrap();
    assert_eq!(saved["objects"][2]["translation"], json!([-2.5, 0.25, 0.0]));
    assert_eq!(session.snapshot().unwrap(), snapshot, "保存不改变模型快照");
    assert_eq!(session.selection(), selection.as_slice());
    assert_eq!(
        (session.history().undo_len(), session.history().redo_len()),
        history
    );
    assert!(temp_files(&project.root).is_empty());
}

#[test]
fn invalid_documents_and_unsupported_versions_refuse_write_back() {
    let dir = TestDir::acquire("a33-invalid-save");
    let project = create_project(dir.path());
    let old_bytes = disk_bytes(&project.scene);

    let object = |id: &str, asset: Option<&str>, parent: Option<&str>| ObjectDocument {
        id: id.into(),
        name: id.into(),
        asset: asset.map(str::to_string),
        parent: parent.map(str::to_string),
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
        visible: true,
        locked: false,
    };
    let base = || SceneDocument {
        version: 1,
        assets: vec![AssetDocument {
            id: "a1".into(),
            path: "assets/chair.glb".into(),
        }],
        objects: vec![object("o1", Some("a1"), None)],
        lights: Value::Array(Vec::new()),
        environment: Value::Object(Default::default()),
        cameras: Value::Array(Vec::new()),
        default_camera: Value::Null,
    };

    let mut version = base();
    version.version = 2;
    let mut cycle = base();
    cycle.objects.push(object("o2", None, Some("o3")));
    cycle.objects.push(object("o3", None, Some("o2")));
    let mut duplicate = base();
    duplicate.objects.push(object("o1", Some("a1"), None));
    let mut unknown_asset = base();
    unknown_asset.objects[0].asset = Some("ghost".into());
    let mut absolute = base();
    absolute.assets[0].path = dir.path().join("outside.glb").display().to_string();
    let mut missing_parent = base();
    missing_parent.objects[0].parent = Some("nope".into());

    let cases = [
        (version, "不支持的场景版本"),
        (cycle, "存在环"),
        (duplicate, "实例 ID 重复"),
        (unknown_asset, "未知资产 ID"),
        (absolute, "绝对路径"),
        (missing_parent, "父节点"),
    ];
    for (index, (document, expected)) in cases.iter().enumerate() {
        let error =
            storage::save_document_with_token(&project.scene, document, &format!("bad-{index}"))
                .expect_err("非法文档不得写回");
        let message = format!("{error:#}");
        assert!(
            message.contains(expected),
            "第 {index} 个非法文档诊断：{message}"
        );
        assert_eq!(disk_bytes(&project.scene), old_bytes, "旧文件必须保持不变");
        assert!(temp_files(&project.root).is_empty());
        let fresh = dir.path().join("fresh-target.json");
        assert!(storage::save_document(&fresh, document).is_err());
        assert!(!fresh.exists(), "校验失败不得创建目标文件");
    }
    // 解析文本同样拒绝未知版本与未知字段，避免静默丢弃数据。
    let version_two = serde_json::to_string(&{
        let mut value = serde_json::to_value(base()).unwrap();
        value["version"] = json!(2);
        value
    })
    .unwrap();
    let error = storage::parse_document_text(&version_two).unwrap_err();
    assert!(
        format!("{error:#}").contains("不支持的场景版本"),
        "{error:#}"
    );
    let mut unknown_field = serde_json::to_value(base()).unwrap();
    unknown_field["future"] = json!({"x": 1});
    let error = storage::parse_document_text(&unknown_field.to_string()).unwrap_err();
    assert!(format!("{error:#}").contains("字段无效"), "{error:#}");
}

#[test]
fn run_mode_rejects_save_and_relink_at_the_command_entry() {
    let dir = TestDir::acquire("a33-run-mode");
    let project = create_project(dir.path());
    let mut session = open_project(&project.scene);
    let old_bytes = disk_bytes(&project.scene);
    let snapshot = session.snapshot().unwrap();
    let document_path = session.document_path().map(Path::to_path_buf);
    let selection = session.selection().to_vec();
    session.set_mode(Mode::Run);

    let error = session
        .apply(Command::SaveScene { path: None })
        .expect_err("运行模式直接调用保存命令必须被拒绝");
    let message = format!("{error:#}");
    assert!(
        message.contains("运行模式拒绝执行编辑命令「保存场景」"),
        "{message}"
    );
    let error = stage::persist::save_scene_file(&mut session, None, None)
        .expect_err("运行模式保存入口必须被拒绝");
    assert!(format!("{error:#}").contains("运行模式拒绝执行编辑命令「保存场景」"));
    let new_target = dir.path().join("must-not-exist.json");
    let error = stage::persist::save_scene_file(&mut session, Some(&new_target), None)
        .expect_err("运行模式另存为也必须被拒绝");
    assert!(format!("{error:#}").contains("运行模式拒绝执行编辑命令「保存场景」"));
    assert!(!new_target.exists());
    let data = session.asset(&chair_id()).unwrap().data.clone();
    let error = session
        .apply(Command::RelinkAsset {
            id: chair_id(),
            path: project.chair.clone(),
            relative_path: Path::new("assets/chair.glb").to_path_buf(),
            data,
        })
        .expect_err("运行模式重新关联必须被拒绝");
    assert!(format!("{error:#}").contains("运行模式拒绝执行编辑命令「重新关联资产」"));

    assert_eq!(
        disk_bytes(&project.scene),
        old_bytes,
        "运行模式拒绝后旧文件不变"
    );
    assert_eq!(session.snapshot().unwrap(), snapshot);
    assert_eq!(session.selection(), selection.as_slice());
    assert_eq!(
        session.document_path().map(Path::to_path_buf),
        document_path
    );
    assert_eq!(session.history().undo_len(), 0);
    assert_eq!(session.history().redo_len(), 0);
    assert!(temp_files(&project.root).is_empty());

    // 回到编辑模式，同一保存入口恢复可用。
    session.set_mode(Mode::Edit);
    let report = stage::persist::save_scene_file(&mut session, None, None).expect("编辑模式保存");
    assert_eq!(
        report.outcome.sha256_before.as_deref(),
        Some(storage::sha256_hex(&old_bytes).as_str())
    );
}

#[test]
fn save_rejects_assets_outside_the_scene_authorization_root() {
    let dir = TestDir::acquire("a33-outside-asset");
    // 授权根是场景所在目录，工程放到 dir/project，根外资产放到 dir/outside-assets。
    let project = create_project(&dir.path().join("project"));
    let mut session = open_project(&project.scene);
    let outside_dir = dir.path().join("outside-assets");
    fs::create_dir_all(&outside_dir).unwrap();
    let outside_glb = outside_dir.join("extra.glb");
    write_triangle_glb(&outside_glb, 1.5).unwrap();
    let mut cache = AssetCache::new();
    let data = cache.load(&outside_glb).expect("加载根外资产");
    session
        .apply(Command::ImportAsset {
            id: AssetId::new("extra").unwrap(),
            path: Some(outside_glb.clone()),
            data,
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: p3_common::instance_id("extra-1"),
            name: "额外".into(),
            asset: AssetId::new("extra").unwrap(),
            parent: None,
            transform: Transform::IDENTITY,
        })
        .unwrap();
    let old_bytes = disk_bytes(&project.scene);
    let snapshot = session.snapshot().unwrap();
    let history = (session.history().undo_len(), session.history().redo_len());
    let error = stage::persist::save_scene_file(&mut session, None, None)
        .expect_err("根外资产不得写入相对路径");
    let message = format!("{error:#}");
    assert!(message.contains("授权根"), "{message}");
    assert_eq!(disk_bytes(&project.scene), old_bytes);
    assert_eq!(session.snapshot().unwrap(), snapshot);
    assert_eq!(
        (session.history().undo_len(), session.history().redo_len()),
        history
    );
    assert!(temp_files(&project.root).is_empty());
}
