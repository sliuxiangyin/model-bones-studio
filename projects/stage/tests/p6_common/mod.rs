//! P6 集成测试共用：独占测试目录与最小盒体 GLB。

#![allow(dead_code)]

#[path = "../support/mod.rs"]
mod support;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub fn test_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P6/unit")
}

static UNIQUE: AtomicU64 = AtomicU64::new(0);

/// 独占测试目录；Drop 时整目录删除。
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn acquire(label: &str) -> Self {
        let root = test_root();
        fs::create_dir_all(&root).expect("创建 P6 单测根目录");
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

/// 写一个中心在原点的单位立方体 GLB（边长 1），供保存重开与贴合测试使用。
pub fn write_box_glb(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut buffer = support::BufferBuilder::new();
    let positions: Vec<f32> = vec![
        -0.5, -0.5, -0.5, 0.5, -0.5, -0.5, 0.5, 0.5, -0.5, -0.5, 0.5, -0.5, -0.5, -0.5, 0.5, 0.5,
        -0.5, 0.5, 0.5, 0.5, 0.5, -0.5, 0.5, 0.5,
    ];
    let indices: Vec<u16> = vec![
        0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 2, 6, 7, 2, 7, 3, 0, 3, 7, 0, 7, 4,
        1, 5, 6, 1, 6, 2,
    ];
    let position = buffer.float_accessor(
        &positions,
        "VEC3",
        8,
        Some(([-0.5, -0.5, -0.5], [0.5, 0.5, 0.5])),
    );
    let index = buffer.index_accessor(&indices);
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"box\",\"mesh\":0}}],\"meshes\":[{{\"name\":\"boxmesh\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{position}}},\"indices\":{index}}}]}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    support::write_glb(path, &json, &buffer.bytes)
}
