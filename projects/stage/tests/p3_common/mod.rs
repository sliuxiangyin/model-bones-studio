//! P3 集成测试共用：独占运行目录、合成 GLB 与双椅工程夹具。
//!
//! 运行目录只落在本轮登记的 workspace/tests/stage/P3/unit 下，结束时只删除本测试目录。

#![allow(dead_code)]

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[path = "../support/mod.rs"]
pub mod support;

use glam::{Mat4, Vec3};
use stage::{
    asset::AssetCache,
    editor::{Command, EditorSession, Mode},
    scene::{AssetId, InstanceId, SceneSnapshot, Transform},
};

/// 测试根：仓库 workspace/tests/stage/P3/unit。
pub fn test_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P3/unit")
}

static UNIQUE: AtomicU64 = AtomicU64::new(0);

/// 独占创建的测试目录；Drop 时整目录删除。
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn acquire(label: &str) -> Self {
        let root = test_root();
        fs::create_dir_all(&root).expect("创建 P3 单测根目录");
        let sequence = UNIQUE.fetch_add(1, Ordering::Relaxed);
        for attempt in 0..64 {
            let candidate = root.join(format!(
                "{label}-{}-{sequence}-{attempt}",
                std::process::id()
            ));
            match fs::create_dir(&candidate) {
                Ok(()) => return Self { path: candidate },
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("独占创建测试目录 {} 失败：{error}", candidate.display()),
            }
        }
        panic!("在 {} 下找不到可独占领用的测试目录", root.display());
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 写一个最小三角面 GLB，包围盒 [0,0,0]..[scale,scale,0]。
pub fn write_triangle_glb(path: &Path, scale: f32) -> io::Result<()> {
    let mut buffer = support::BufferBuilder::new();
    let positions = [0.0f32, 0.0, 0.0, scale, 0.0, 0.0, 0.0, scale, 0.0];
    let position = buffer.float_accessor(
        &positions,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [scale, scale, 0.0])),
    );
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"tri\",\"mesh\":0}}],\"meshes\":[{{\"name\":\"tri\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{position}}}}}]}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    support::write_glb(path, &json, &buffer.bytes)
}

/// 写一个声明外部缓冲的最小 glTF，外部 URI 由调用方指定。
pub fn write_external_gltf(path: &Path, uri: &str) -> io::Result<()> {
    let scales = [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let mut bytes = Vec::new();
    for value in scales {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"tri\",\"mesh\":0}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}}}}]}}],\"buffers\":[{{\"uri\":\"{uri}\",\"byteLength\":36}}],\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":36}}],\"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,1]}}]}}"
    );
    support::write_gltf(path, &json)
}

/// 双椅工程 v1 JSON：对象顺序故意非字典序且子对象排在父对象之前，
/// 同时携带非空灯光、环境、机位与默认机位，用来验证顺序与作者配置保真。
pub fn project_scene_json() -> String {
    r#"{
  "version": 1,
  "assets": [
    {"id": "chair", "path": "assets/chair.glb"},
    {"id": "table", "path": "assets/table.glb"}
  ],
  "objects": [
    {"id": "chair-b", "name": "椅子乙", "asset": "chair", "parent": "layout", "translation": [1.5, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0], "visible": true, "locked": true},
    {"id": "layout", "name": "布置组", "asset": null, "parent": null, "translation": [0.0, 0.5, 0.0], "rotation": [0.0, 0.3826834, 0.0, 0.9238795], "scale": [1.0, 1.0, 1.0], "visible": true, "locked": false},
    {"id": "chair-a", "name": "椅子甲", "asset": "chair", "parent": "layout", "translation": [-1.5, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0], "visible": true, "locked": false},
    {"id": "table-top", "name": "桌子", "asset": "table", "parent": null, "translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0], "visible": true, "locked": false}
  ],
  "lights": [{"id": "key", "type": "directional", "intensity": 1.5}],
  "environment": {"ambient": 0.25, "sky": "dusk"},
  "cameras": [{"id": "cam-1", "position": [0.0, 1.8, 5.0], "target": [0.0, 0.5, 0.0], "fov_y": 45.0}],
  "default_camera": "cam-1"
}
"#
    .to_string()
}

/// 已准备好的测试工程路径。
pub struct Project {
    pub root: PathBuf,
    pub scene: PathBuf,
    pub chair: PathBuf,
    pub table: PathBuf,
}

/// 在目录里写出双椅工程：assets/chair.glb、assets/table.glb 与 scene.json。
pub fn create_project(dir: &Path) -> Project {
    let assets = dir.join("assets");
    fs::create_dir_all(&assets).expect("创建资产目录");
    let chair = assets.join("chair.glb");
    let table = assets.join("table.glb");
    write_triangle_glb(&chair, 1.0).expect("写 chair.glb");
    write_triangle_glb(&table, 2.0).expect("写 table.glb");
    let scene = dir.join("scene.json");
    fs::write(&scene, project_scene_json()).expect("写 scene.json");
    Project {
        root: dir.to_path_buf(),
        scene,
        chair,
        table,
    }
}

/// 用全新缓存加载路径的辅助，供 persist 调用方组装加载器。
pub fn open_with_cache(session: &mut EditorSession, path: &Path) -> anyhow::Result<String> {
    let mut cache = AssetCache::new();
    let mut loader = |p: &Path| cache.load(p);
    stage::persist::open_scene_file(session, path, &mut loader)
}

pub fn relink_with_cache(
    session: &mut EditorSession,
    id: &str,
    path: &Path,
) -> anyhow::Result<String> {
    let mut cache = AssetCache::new();
    let mut loader = |p: &Path| cache.load(p);
    stage::persist::relink_scene_asset(session, id, path, &mut loader)
}

/// 打开工程到编辑模式会话。
pub fn open_project(path: &Path) -> EditorSession {
    let mut session = EditorSession::new(Mode::Edit);
    open_with_cache(&mut session, path).expect("打开测试工程");
    session
}

pub fn matrix_delta(a: Mat4, b: Mat4) -> f32 {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array().iter())
        .map(|(left, right)| (left - right).abs())
        .fold(0.0f32, f32::max)
}

pub fn assert_matrix_close(actual: Mat4, expected: Mat4, label: &str, tolerance: f32) {
    let delta = matrix_delta(actual, expected);
    assert!(
        delta <= tolerance,
        "{label}：最大元素差 {delta} 超过 {tolerance}\n实测 {actual:?}\n期望 {expected:?}"
    );
}

/// 比较两个会话的完整场景快照：ID、名称、父子、资产引用、显隐、锁定精确，
/// 世界矩阵逐元素不超过 1e-5。
pub fn assert_snapshots_match(left: &SceneSnapshot, right: &SceneSnapshot, label: &str) {
    assert_eq!(
        left.instances.len(),
        right.instances.len(),
        "{label}：实例数量不一致"
    );
    for (a, b) in left.instances.iter().zip(right.instances.iter()) {
        assert_eq!(a.id, b.id, "{label}：实例 ID 顺序不一致");
        assert_eq!(a.name, b.name, "{label}：{} 名称不一致", a.id.as_str());
        assert_eq!(
            a.asset,
            b.asset,
            "{label}：{} 资产引用不一致",
            a.id.as_str()
        );
        assert_eq!(
            a.parent,
            b.parent,
            "{label}：{} 父节点不一致",
            a.id.as_str()
        );
        assert_eq!(
            a.visible,
            b.visible,
            "{label}：{} 可见性不一致",
            a.id.as_str()
        );
        assert_eq!(a.locked, b.locked, "{label}：{} 锁定不一致", a.id.as_str());
        assert_eq!(
            a.world_bounds.is_empty(),
            b.world_bounds.is_empty(),
            "{label}：{} 世界包围盒空状态不一致",
            a.id.as_str()
        );
        if !a.world_bounds.is_empty() {
            let bounds_delta = (a.world_bounds.min - b.world_bounds.min)
                .abs()
                .max_element()
                .max(
                    (a.world_bounds.max - b.world_bounds.max)
                        .abs()
                        .max_element(),
                );
            assert!(
                bounds_delta <= 1e-5,
                "{label}：{} 世界包围盒差 {bounds_delta} 超过 1e-5",
                a.id.as_str()
            );
        }
        assert_matrix_close(
            a.world,
            b.world,
            &format!("{label}：{} 世界矩阵", a.id.as_str()),
            1e-5,
        );
    }
    assert_eq!(
        left.asset_refcounts, right.asset_refcounts,
        "{label}：资产引用计数不一致"
    );
}

pub fn find_instance<'a>(
    snapshot: &'a SceneSnapshot,
    id: &str,
) -> &'a stage::scene::InstanceSnapshot {
    snapshot
        .instances
        .iter()
        .find(|entry| entry.id.as_str() == id)
        .unwrap_or_else(|| panic!("快照里没有实例 {id}"))
}

pub fn instance_id(id: &str) -> InstanceId {
    InstanceId::new(id).expect("实例 ID")
}

/// 应用 R4/R5 共用的椅子甲变换：平移到 (-1.2, 0, 0)，保持旋转与缩放不变。
pub fn apply_chair_transform(session: &mut EditorSession) {
    session
        .apply(Command::SetTransform {
            id: instance_id("chair-a"),
            transform: Transform::from_translation(Vec3::new(-1.2, 0.0, 0.0)),
        })
        .unwrap();
}

/// 打开场景并应用椅子甲变换后的期望快照。
pub fn expected_chair_snapshot(scene: &Path) -> SceneSnapshot {
    let mut session = open_project(scene);
    apply_chair_transform(&mut session);
    session.snapshot().unwrap()
}

/// 列出目录顶层的原子保存临时文件。
pub fn temp_files(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("读目录")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.') && name.ends_with(".tmp"))
        .collect()
}

/// 断言保存文档中 chair/table 两个资产的相对路径。
pub fn assert_saved_paths(document: &serde_json::Value, chair: &str, table: &str) {
    let assets = document["assets"].as_array().expect("assets 数组");
    let path_of = |id: &str| {
        assets
            .iter()
            .find(|asset| asset["id"].as_str() == Some(id))
            .and_then(|asset| asset["path"].as_str())
            .unwrap_or_else(|| panic!("缺少资产 {id}"))
    };
    assert_eq!(path_of("chair"), chair);
    assert_eq!(path_of("table"), table);
}

/// 断言重开后的资产非缺失占位，且相对路径与解析路径都指向原资产。
pub fn assert_asset_identity(
    session: &EditorSession,
    id: &AssetId,
    expected_file: &Path,
    expected_relative: &str,
) {
    let entry = session.asset(id).expect("资产条目");
    assert!(entry.missing.is_none(), "资产 {} 不应是占位", id.as_str());
    assert_eq!(
        entry.relative_path.as_deref(),
        Some(Path::new(expected_relative)),
        "资产 {} 相对路径",
        id.as_str()
    );
    let resolved = stage::storage::resolve_path(expected_file).unwrap();
    assert_eq!(
        entry.path.as_deref(),
        Some(resolved.as_path()),
        "资产 {} 路径应对应原资产",
        id.as_str()
    );
}

/// 断言另存到无法表达资产的新根被拒绝，且文档、快照与原资产相对路径不变。
pub fn assert_save_as_rejected(
    session: &mut EditorSession,
    target: &Path,
    project_scene: &Path,
    snapshot: &SceneSnapshot,
    label: &str,
) {
    let before = fs::read(project_scene).unwrap();
    let document_before = session.document_path().map(Path::to_path_buf);
    let error = match stage::persist::save_scene_file(session, Some(target), None) {
        Ok(_) => panic!("{label}：应拒绝无法表达资产的另存"),
        Err(error) => error,
    };
    let message = format!("{error:#}");
    assert!(
        message.contains("授权根") || message.contains("无法写入相对路径"),
        "{label}：{message}"
    );
    assert!(!target.exists(), "{label}：拒绝另存不得创建目标");
    assert_eq!(
        fs::read(project_scene).unwrap(),
        before,
        "{label}：不得改写原文档"
    );
    assert_eq!(
        session.document_path().map(Path::to_path_buf),
        document_before,
        "{label}：失败不得切换当前文档"
    );
    assert_eq!(
        &session.snapshot().unwrap(),
        snapshot,
        "{label}：失败不得改变快照"
    );
    let chair = AssetId::new("chair").unwrap();
    let table = AssetId::new("table").unwrap();
    assert_eq!(
        session.asset(&chair).unwrap().relative_path.as_deref(),
        Some(Path::new("assets/chair.glb")),
        "{label}"
    );
    assert_eq!(
        session.asset(&table).unwrap().relative_path.as_deref(),
        Some(Path::new("assets/table.glb")),
        "{label}"
    );
}

/// 递归复制目录，用于验证整份工程移动后可打开。
pub fn copy_dir_all(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let to = target.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

/// 创建目录链接（Windows 优先符号链接，权限不足时退回 PowerShell 目录联接）。
pub fn create_dir_link(link: &Path, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_ok() {
            return Ok(());
        }
        let script = format!(
            "New-Item -ItemType Junction -Path '{}' -Target '{}' | Out-Null",
            link.display().to_string().replace('\'', "''"),
            target.display().to_string().replace('\'', "''")
        );
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                "无法创建目录链接（符号链接与目录联接均失败）",
            ))
        }
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
}
