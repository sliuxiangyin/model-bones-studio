//! A32：整份工程移动并更换工作目录后仍可打开，保存仍写相对路径。

#[path = "p3_common/mod.rs"]
mod p3_common;

use std::{fs, path::Path};

use p3_common::{TestDir, assert_snapshots_match, copy_dir_all, create_project};
use stage::editor::{EditorSession, Mode};

#[test]
fn moved_project_opens_from_another_working_directory_and_saves_relative_paths() {
    let dir = TestDir::acquire("a32-cwd");
    let origin_root = dir.path().join("project-origin");
    fs::create_dir_all(&origin_root).unwrap();
    let origin = create_project(&origin_root);
    let moved_root = dir.path().join("project-moved");
    copy_dir_all(&origin_root, &moved_root).expect("复制整份测试工程");
    let moved_asset = moved_root.join("assets").join("chair.glb");
    let moved_scene = moved_root.join("scene.json");

    // 移除原工程，确保新进程只依赖移动后的文件。
    fs::remove_dir_all(&origin_root).expect("移除原工程");
    let elsewhere = dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let previous = std::env::current_dir().expect("读取当前目录");
    std::env::set_current_dir(&elsewhere).expect("切换工作目录");

    let mut session = EditorSession::new(Mode::Edit);
    let relative_scene = Path::new("../project-moved/scene.json");
    let summary = p3_common::open_with_cache(&mut session, relative_scene).expect("换目录打开");
    assert!(summary.contains("4 个对象"), "打开摘要：{summary}");
    let snapshot = session.snapshot().expect("快照");
    assert_eq!(snapshot.instances.len(), 4);
    let chair = session
        .asset(&stage::scene::AssetId::new("chair").unwrap())
        .expect("chair 资产");
    assert!(chair.missing.is_none());
    assert_eq!(
        chair.path.as_deref(),
        Some(
            stage::storage::resolve_path(&moved_asset)
                .unwrap()
                .as_path()
        ),
        "资产路径应解析到移动后的工程目录"
    );
    assert_eq!(
        chair.relative_path.as_deref(),
        Some(Path::new("assets/chair.glb"))
    );

    // 保存仍写相对路径，且不依赖当前工作目录。
    let report = stage::persist::save_scene_file(&mut session, None, None).expect("换目录保存");
    assert_eq!(
        report.document_path,
        stage::storage::resolve_path(&moved_scene).unwrap()
    );
    let saved = fs::read_to_string(&moved_scene).unwrap();
    assert!(
        saved.contains("\"path\": \"assets/chair.glb\"")
            || saved.contains("\"path\":\"assets/chair.glb\"")
    );
    assert!(
        !saved.contains("project-origin"),
        "保存结果不得写入旧工程绝对路径"
    );
    assert!(!saved.contains("elsewhere"), "保存结果不得写入当前工作目录");

    // 回到原工作目录后再次打开，快照一致。
    std::env::set_current_dir(&previous).expect("恢复工作目录");
    let mut reopened = EditorSession::new(Mode::Edit);
    p3_common::open_with_cache(&mut reopened, &moved_scene).expect("再次打开移动工程");
    assert_snapshots_match(&snapshot, &reopened.snapshot().unwrap(), "移动工程重开");
    let _ = origin.chair;
}
