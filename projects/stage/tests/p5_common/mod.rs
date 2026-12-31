//! P5 集成测试共用：独占测试目录、合成 GLB（三角面与圆形球体）与工程夹具。
//!
//! 运行目录只落在 workspace/tests/stage/P5/unit 下，结束时只删除本轮目录；
//! 所有夹具在测试进程内生成，不联网、不依赖外部文件。

#![allow(dead_code)]

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[path = "../support/mod.rs"]
pub mod support;

/// 测试根：仓库 workspace/tests/stage/P5/unit。
pub fn test_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P5/unit")
}

static UNIQUE: AtomicU64 = AtomicU64::new(0);

/// 独占创建的测试目录；Drop 时整目录删除。
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn acquire(label: &str) -> Self {
        let root = test_root();
        fs::create_dir_all(&root).expect("创建 P5 单测根目录");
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

/// 写一个 UV 球 GLB（圆心在原点、半径 radius），用于圆形轮廓与画幅不拉伸检查。
pub fn write_sphere_glb(path: &Path, radius: f32, segments: usize, rings: usize) -> io::Result<()> {
    let mut positions: Vec<f32> = Vec::new();
    let mut normals: Vec<f32> = Vec::new();
    for ring in 0..=rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        let (sin_theta, cos_theta) = theta.sin_cos();
        for segment in 0..=segments {
            let phi = 2.0 * std::f32::consts::PI * segment as f32 / segments as f32;
            let (sin_phi, cos_phi) = phi.sin_cos();
            let normal = [sin_theta * cos_phi, cos_theta, sin_theta * sin_phi];
            positions.extend(normal.map(|value| value * radius));
            normals.extend(normal);
        }
    }
    let mut indices: Vec<u16> = Vec::new();
    let stride = segments + 1;
    for ring in 0..rings {
        for segment in 0..segments {
            let a = (ring * stride + segment) as u16;
            let b = a + stride as u16;
            let c = a + 1;
            let d = b + 1;
            // 逆时针绕序朝外（右手系、+Y 向上）。
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    let mut buffer = support::BufferBuilder::new();
    let position = buffer.float_accessor(
        &positions,
        "VEC3",
        (positions.len() / 3) as usize,
        Some(([-radius, -radius, -radius], [radius, radius, radius])),
    );
    let normal = buffer.float_accessor(&normals, "VEC3", (normals.len() / 3) as usize, None);
    let index = buffer.index_accessor(&indices);
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"sphere\",\"mesh\":0}}],\"meshes\":[{{\"name\":\"sphere\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{position},\"NORMAL\":{normal}}},\"indices\":{index},\"material\":0}}]}}],\"materials\":[{{\"name\":\"round\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.9,0.25,0.2,1.0],\"metallicFactor\":0.0,\"roughnessFactor\":1.0}}}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    support::write_glb(path, &json, &buffer.bytes)
}

/// 在目录里写一个最小工程：assets/tri.glb、scene.json（对象 orb/other 与给定机位配置）。
pub fn write_project(dir: &Path, cameras: &str, default_camera: &str) -> PathBuf {
    let assets = dir.join("assets");
    fs::create_dir_all(&assets).expect("创建资产目录");
    write_triangle_glb(&assets.join("tri.glb"), 0.5).expect("写 tri.glb");
    let document = format!(
        r#"{{
  "version": 1,
  "assets": [{{"id": "tri", "path": "assets/tri.glb"}}],
  "objects": [
    {{"id": "orb", "name": "圆形目标", "asset": "tri", "parent": null, "translation": [0.0, 0.5, -1.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0], "visible": true, "locked": false}},
    {{"id": "other", "name": "其他", "asset": "tri", "parent": null, "translation": [1.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0], "visible": true, "locked": false}}
  ],
  "lights": [],
  "environment": {{}},
  "cameras": {cameras},
  "default_camera": {default_camera}
}}
"#
    );
    let scene = dir.join("scene.json");
    fs::write(&scene, document).expect("写 scene.json");
    scene
}

/// 轴对齐盒体资产：8 顶点 12 三角形，便于纯逻辑测试不读写磁盘。
pub fn box_asset(source: &str, half: glam::Vec3) -> std::sync::Arc<stage::asset::AssetData> {
    use stage::{
        asset::{AssetData, MeshData, NodeData, PrimitiveData},
        scene::{Aabb, Transform},
    };
    let (x, y, z) = (half.x, half.y, half.z);
    let positions = vec![
        [-x, -y, -z],
        [x, -y, -z],
        [x, y, -z],
        [-x, y, -z],
        [-x, -y, z],
        [x, -y, z],
        [x, y, z],
        [-x, y, z],
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 6, 2, 3, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ];
    std::sync::Arc::new(AssetData {
        source: PathBuf::from(source),
        scene_index: 0,
        used_default_scene: true,
        roots: vec![0],
        nodes: vec![NodeData {
            name: Some(source.to_string()),
            parent: None,
            transform: Transform::IDENTITY,
            mesh: Some(0),
            world: glam::Mat4::IDENTITY,
        }],
        meshes: vec![MeshData {
            name: None,
            primitives: vec![PrimitiveData {
                material: None,
                positions,
                normals: None,
                tangents: None,
                uvs: None,
                indices: Some(indices),
            }],
        }],
        materials: Vec::new(),
        images: Vec::new(),
        bounds: Aabb {
            min: -half,
            max: half,
        },
        external_inputs: Vec::new(),
        unsupported: Vec::new(),
        skipped: Vec::new(),
        stats: Default::default(),
    })
}

/// 带一个资产 box 的会话（可加实例）。
pub fn session_with_box(mode: stage::editor::Mode) -> stage::editor::EditorSession {
    use stage::editor::{Command, EditorSession};
    let mut session = EditorSession::new(mode);
    session
        .apply(Command::ImportAsset {
            id: stage::scene::AssetId::new("box").unwrap(),
            path: None,
            data: box_asset("box.glb", glam::Vec3::splat(0.5)),
        })
        .unwrap();
    session
}

/// 在会话里创建位于 translation 的盒体实例。
pub fn add_box(session: &mut stage::editor::EditorSession, id: &str, translation: glam::Vec3) {
    use stage::editor::Command;
    session
        .apply(Command::CreateInstance {
            id: stage::scene::InstanceId::new(id).unwrap(),
            name: id.to_string(),
            asset: stage::scene::AssetId::new("box").unwrap(),
            parent: None,
            transform: stage::scene::Transform::from_translation(translation),
        })
        .unwrap();
}

pub fn preset(
    id: &str,
    position: [f32; 3],
    target: [f32; 3],
    fov_y: f32,
) -> stage::camera::CameraPreset {
    stage::camera::CameraPreset {
        id: id.to_string(),
        position,
        target,
        rotation: None,
        fov_y,
        near: None,
        far: None,
        aspect: None,
        mode: stage::camera::CameraMode::Free,
        target_object: None,
        transition_secs: None,
    }
}

/// 三个机位的扩展作者配置：固定 16:9、目标 9:16、自由跨 ±180° 旋转。
pub fn three_camera_config() -> (&'static str, &'static str) {
    (
        r#"[
    {"id": "cam-fixed", "position": [0.0, 1.8, 5.0], "target": [0.0, 1.8, 0.0], "fov_y": 45.0, "rotation": [0.0, 0.0, 0.0, 1.0], "near": 0.1, "far": 80.0, "aspect": "16:9", "mode": "fixed", "transition_secs": 0.5},
    {"id": "cam-target", "position": [2.5, 1.2, 3.0], "target": [0.0, 0.5, -1.0], "fov_y": 55.0, "near": 0.05, "far": 60.0, "aspect": "9:16", "mode": "target", "target_object": "orb", "transition_secs": 0.75},
    {"id": "cam-turn", "position": [0.0, 2.0, 5.0], "target": [0.0, 2.0, 0.0], "fov_y": 60.0, "rotation": [0.0, 0.0, 0.0, 1.0], "near": 0.2, "far": 120.0, "aspect": "16:9", "mode": "free", "transition_secs": 1.0, "future_field": {"keep": true}}
  ]"#,
        r#""cam-target""#,
    )
}
