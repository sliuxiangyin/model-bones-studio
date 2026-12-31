//! 打开场景：读取并校验 v1 文档，加载资产，解释灯光环境并按需加载 HDRI，
//! 缺失主文件生成占位盒。
//!
//! 任何解析、引用、路径越界、环境配置或损坏资产错误都在构建临时结构阶段返回，
//! 不替换调用方的现有会话；缺失主资产文件保留 ID、原路径与实例位置，
//! 用占位盒显示并记录缺失原因。灯光与环境的未解释条目只产生诊断，不阻断打开。

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, anyhow, ensure};
use serde_json::Value;

use crate::{
    asset::{AssetData, declared_external_inputs},
    environment::{HdrImage, environment_needs_image, load_hdr},
    scene::{
        AssetId, EnvironmentDesc, IgnoredEntry, Instance, InstanceId, LightingConfig, Scene,
        Transform, interpret,
    },
};

use super::{
    document::{CameraPreset, SceneDocument, default_camera_preset, parse_document_text},
    paths::{
        document_root, normalize_relative_path, resolve_asset_path, resolve_path, slash_path,
        validate_external_inputs, validate_external_list,
    },
    placeholder::placeholder_asset,
};

/// P3 保留的作者配置原文：灯光、环境、机位与默认机位。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SceneAuthor {
    pub lights: Value,
    pub environment: Value,
    pub cameras: Value,
    pub default_camera: Value,
}

impl SceneAuthor {
    pub fn empty() -> Self {
        Self {
            lights: Value::Array(Vec::new()),
            environment: Value::Object(Default::default()),
            cameras: Value::Array(Vec::new()),
            default_camera: Value::Null,
        }
    }
}

/// 打开后的资产条目：相对路径、解析路径、CPU 数据与缺失原因。
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedAsset {
    pub id: AssetId,
    pub relative_path: PathBuf,
    pub resolved_path: PathBuf,
    pub data: Arc<AssetData>,
    pub missing: Option<String>,
}

/// 打开场景时按需加载的环境 HDRI。
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedHdri {
    pub relative_path: PathBuf,
    pub resolved_path: PathBuf,
    pub data: Arc<HdrImage>,
}

/// 一次成功打开的场景结果。
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedScene {
    pub document_path: PathBuf,
    pub root: PathBuf,
    pub scene: Scene,
    pub assets: Vec<OpenedAsset>,
    pub author: SceneAuthor,
    /// 有效默认机位（default_camera 引用的机位条目）；未指定时为 None。
    pub default_camera: Option<CameraPreset>,
    pub missing_count: usize,
    /// 环境背景或照明层启用时加载的 HDRI；未启用或环境未解释时为 None。
    pub hdri: Option<OpenedHdri>,
    /// 灯光与环境里未解释条目的中文原因（lights[i] 带下标，环境写明 environment）。
    pub lighting_ignored: Vec<String>,
}

/// 打开场景文件：校验通过且资产全部处理后返回可一次性替换的场景数据。
pub fn open_scene(
    document_path: &Path,
    loader: &mut dyn FnMut(&Path) -> Result<Arc<AssetData>>,
) -> Result<OpenedScene> {
    let text = fs::read_to_string(document_path)
        .with_context(|| format!("读取场景文件 {} 失败", document_path.display()))?;
    let document = parse_document_text(&text)
        .with_context(|| format!("场景文件 {} 无效", document_path.display()))?;
    let default_camera = default_camera_preset(&document)
        .with_context(|| format!("场景文件 {} 的默认机位无效", document_path.display()))?;
    let resolved_document = resolve_path(document_path)?;
    let root = document_root(document_path)?;
    let lighting = interpret(&document.lights, &document.environment);
    let lighting_ignored = lighting_ignored_reasons(&lighting);
    let hdri = open_environment_hdri(&root, lighting.environment.as_ref())?;
    let mut scene = Scene::new();
    let mut assets = Vec::with_capacity(document.assets.len());
    let mut missing_count = 0usize;
    for asset_doc in &document.assets {
        let opened = open_asset(&root, asset_doc, loader)?;
        scene.register_asset(opened.id.clone(), opened.data.bounds)?;
        if opened.missing.is_some() {
            missing_count += 1;
        }
        assets.push(opened);
    }
    let instances = build_instances(&document)?;
    insert_instances(&mut scene, instances)?;
    scene.validate()?;
    Ok(OpenedScene {
        document_path: resolved_document,
        root,
        scene,
        assets,
        author: SceneAuthor {
            lights: document.lights.clone(),
            environment: document.environment.clone(),
            cameras: document.cameras.clone(),
            default_camera: document.default_camera.clone(),
        },
        default_camera,
        missing_count,
        hdri,
        lighting_ignored,
    })
}

/// 把未解释条目转成可读中文原因：灯光带 lights[i] 下标，环境写明 environment。
fn lighting_ignored_reasons(config: &LightingConfig) -> Vec<String> {
    config.ignored.iter().map(format_ignored_entry).collect()
}

fn format_ignored_entry(entry: &IgnoredEntry) -> String {
    match entry.index {
        Some(index) => format!("lights[{index}]：{}", entry.reason),
        None if entry.reason.starts_with("lights") || entry.reason.starts_with("environment") => {
            entry.reason.clone()
        }
        None => format!("environment：{}", entry.reason),
    }
}

/// 环境层启用时按授权根解析并解码 HDRI；未启用或未解释时不加载也不报错。
fn open_environment_hdri(
    root: &Path,
    environment: Option<&EnvironmentDesc>,
) -> Result<Option<OpenedHdri>> {
    let Some(environment) = environment else {
        return Ok(None);
    };
    if !environment_needs_image(environment) {
        return Ok(None);
    }
    let Some(hdri) = environment.hdri.as_deref() else {
        return Err(anyhow!("环境层启用但未配置 hdri（environment.hdri 为空）"));
    };
    ensure!(
        !hdri.trim().is_empty(),
        "环境层启用但未配置 hdri（environment.hdri 为空）"
    );
    let resolution = resolve_asset_path(root, hdri)
        .with_context(|| format!("环境 HDRI 路径「{hdri}」越界或无效"))?;
    let relative = slash_path(&resolution.relative);
    ensure!(
        resolution.exists,
        "环境 HDRI 文件缺失：{}（相对路径 {relative}）",
        resolution.absolute.display()
    );
    let data = load_hdr(&resolution.absolute).with_context(|| {
        format!(
            "环境 HDRI 解码失败：{}（相对路径 {relative}）",
            resolution.absolute.display()
        )
    })?;
    Ok(Some(OpenedHdri {
        relative_path: resolution.relative,
        resolved_path: resolution.absolute,
        data: Arc::new(data),
    }))
}

fn open_asset(
    root: &Path,
    asset_doc: &super::document::AssetDocument,
    loader: &mut dyn FnMut(&Path) -> Result<Arc<AssetData>>,
) -> Result<OpenedAsset> {
    let id = AssetId::new(asset_doc.id.clone())?;
    let resolution = resolve_asset_path(root, &asset_doc.path)?;
    if !resolution.exists {
        let reason = format!(
            "资产文件缺失：{}（相对路径 {}），已用占位盒显示，可重新关联",
            resolution.absolute.display(),
            slash_path(&resolution.relative)
        );
        let data = placeholder_asset(&resolution.absolute);
        return Ok(OpenedAsset {
            id,
            relative_path: resolution.relative,
            resolved_path: resolution.absolute,
            data,
            missing: Some(reason),
        });
    }
    validate_external_inputs(root, id.as_str(), &resolution.absolute)?;
    let data = loader(&resolution.absolute)
        .with_context(|| format!("资产 {}（{}）加载失败", id.as_str(), asset_doc.path))?;
    validate_external_list(
        root,
        id.as_str(),
        data.external_inputs.iter().map(PathBuf::as_path),
    )
    .with_context(|| {
        format!(
            "资产 {}（{}）的外部资源越界或非法",
            id.as_str(),
            asset_doc.path
        )
    })?;
    Ok(OpenedAsset {
        id,
        relative_path: resolution.relative,
        resolved_path: resolution.absolute,
        data,
        missing: None,
    })
}

fn build_instances(document: &SceneDocument) -> Result<Vec<Instance>> {
    let mut instances = Vec::with_capacity(document.objects.len());
    for object in &document.objects {
        let id = InstanceId::new(object.id.clone())?;
        let asset = object
            .asset
            .as_ref()
            .map(|asset| AssetId::new(asset.clone()))
            .transpose()?;
        let parent = object
            .parent
            .as_ref()
            .map(|parent| InstanceId::new(parent.clone()))
            .transpose()?;
        let transform = Transform::from_arrays(object.translation, object.rotation, object.scale)
            .with_context(|| format!("实例 {} 的变换无效", id.as_str()))?;
        instances.push(Instance {
            id,
            name: object.name.clone(),
            asset,
            parent,
            transform,
            visible: object.visible,
            locked: object.locked,
        });
    }
    Ok(instances)
}

/// 按父节点先于子节点插入（文档顺序可能子在前），再恢复文档顺序。
fn insert_instances(scene: &mut Scene, instances: Vec<Instance>) -> Result<()> {
    let order: Vec<InstanceId> = instances
        .iter()
        .map(|instance| instance.id.clone())
        .collect();
    let mut pending = instances;
    let mut added: BTreeSet<InstanceId> = BTreeSet::new();
    while !pending.is_empty() {
        let before = pending.len();
        let mut remaining = Vec::new();
        for instance in pending {
            let ready = instance
                .parent
                .as_ref()
                .is_none_or(|parent| added.contains(parent));
            if ready {
                let id = instance.id.clone();
                scene.add_instance(instance)?;
                added.insert(id);
            } else {
                remaining.push(instance);
            }
        }
        ensure!(
            remaining.len() < before,
            "场景对象层级无法按父节点优先的顺序插入（可能缺少父节点或存在环）"
        );
        pending = remaining;
    }
    scene.set_instance_order(order)?;
    Ok(())
}

/// 预检用：读取场景文档声明的资产与外部资源路径（失败时返回空，不替代实际打开诊断）。
pub fn declared_scene_dependencies(document_path: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(document_path) else {
        return Vec::new();
    };
    let Ok(document) = parse_document_text(&text) else {
        return Vec::new();
    };
    let Ok(root) = document_root(document_path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for asset in &document.assets {
        let resolved = match normalize_relative_path(&asset.path) {
            Ok(relative) => root.join(relative),
            Err(_) => continue,
        };
        let mut external = declared_external_inputs(&resolved);
        let mut paths = vec![resolved];
        paths.append(&mut external);
        out.append(&mut paths);
    }
    if let Some(relative) = environment_hdri_relative(&document) {
        let resolved = root.join(relative);
        if !out.contains(&resolved) {
            out.push(resolved);
        }
    }
    out
}

/// 环境层启用时声明的 HDRI 相对路径（只做词法规范化，不访问文件系统）。
fn environment_hdri_relative(document: &SceneDocument) -> Option<PathBuf> {
    let lighting = interpret(&document.lights, &document.environment);
    let environment = lighting.environment.as_ref()?;
    if !environment_needs_image(environment) {
        return None;
    }
    let hdri = environment.hdri.as_deref()?;
    normalize_relative_path(hdri).ok()
}

/// 供调用方检查：文档中资产数量与对象数量（不会触发文件访问）。
pub fn document_counts(document: &SceneDocument) -> (usize, usize) {
    (document.assets.len(), document.objects.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 单测运行目录：只创建本轮登记的目录，结束时整目录删除。
    fn scratch(name: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("workspace")
            .join("tests")
            .join("stage")
            .join("P4")
            .join("unit")
            .join("storage")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("创建单测目录");
        root
    }

    fn no_assets(_: &Path) -> Result<Arc<AssetData>> {
        unreachable!("无资产场景不应调用加载器")
    }

    fn write_scene(dir: &Path, lights: &str, environment: &str) -> PathBuf {
        let path = dir.join("scene.json");
        let text = format!(
            "{{\"version\":1,\"assets\":[],\"objects\":[],\"lights\":{lights},\"environment\":{environment},\"cameras\":[],\"default_camera\":null}}\n"
        );
        fs::write(&path, text).expect("写场景文件");
        path
    }

    fn enabled_background() -> &'static str {
        r#""background":{"enabled":true,"intensity":1.0,"rotation_deg":0.0}"#
    }

    /// 最小可解码的 Radiance RGBE 文件（宽小于 8，走平坦扫描线）。
    fn hdr_bytes(width: usize, height: usize) -> Vec<u8> {
        let mut bytes =
            format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n").into_bytes();
        for _ in 0..width * height {
            bytes.extend_from_slice(&[128, 128, 128, 128]);
        }
        bytes
    }

    #[test]
    fn legacy_p3_scene_opens_with_ignored_lighting_and_no_hdri() {
        let dir = scratch("legacy-p3");
        let scene = write_scene(
            &dir,
            r#"[{"id":"key","type":"directional","intensity":1.5}]"#,
            r#"{"ambient":0.25,"sky":"dusk"}"#,
        );
        let opened = open_scene(&scene, &mut no_assets).expect("旧 P3 场景必须能打开");
        assert!(opened.hdri.is_none(), "环境未解释时不得加载 HDRI");
        assert_eq!(
            opened.lighting_ignored.len(),
            2,
            "{:?}",
            opened.lighting_ignored
        );
        assert!(
            opened.lighting_ignored[0].starts_with("lights[0]："),
            "{:?}",
            opened.lighting_ignored
        );
        assert!(
            opened
                .lighting_ignored
                .iter()
                .any(|reason| reason.contains("environment")),
            "{:?}",
            opened.lighting_ignored
        );
        assert_eq!(
            opened.author.environment,
            serde_json::json!({"ambient": 0.25, "sky": "dusk"})
        );
        assert!(
            declared_scene_dependencies(&scene).is_empty(),
            "未解释环境不得引入 HDRI 依赖"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enabled_environment_loads_hdri_with_expected_dimensions() {
        let dir = scratch("hdri-load");
        fs::create_dir_all(dir.join("env")).expect("创建 env 目录");
        fs::write(dir.join("env/room.hdr"), hdr_bytes(4, 2)).expect("写 HDRI");
        let scene = write_scene(
            &dir,
            "[]",
            &format!(r#"{{"hdri":"env/room.hdr",{}}}"#, enabled_background()),
        );
        let opened = open_scene(&scene, &mut no_assets).expect("HDRI 有效时应打开成功");
        let hdri = opened.hdri.expect("环境层启用时应加载 HDRI");
        assert_eq!((hdri.data.width, hdri.data.height), (4, 2));
        assert_eq!(hdri.relative_path, PathBuf::from("env").join("room.hdr"));
        assert!(hdri.resolved_path.is_file());
        assert!(
            opened.lighting_ignored.is_empty(),
            "{:?}",
            opened.lighting_ignored
        );
        let root = document_root(&scene).expect("场景根目录");
        let expected = root.join("env").join("room.hdr");
        let dependencies = declared_scene_dependencies(&scene);
        assert!(
            dependencies.contains(&expected),
            "依赖应包含 HDRI 绝对路径 {expected:?}，实际 {dependencies:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_environment_hdri_is_an_error() {
        let dir = scratch("hdri-missing");
        let scene = write_scene(
            &dir,
            "[]",
            r#"{"hdri":"env/missing.hdr","lighting":{"enabled":true,"intensity":1.0,"rotation_deg":0.0}}"#,
        );
        let error = open_scene(&scene, &mut no_assets).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("环境 HDRI 文件缺失"), "{message}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn environment_hdri_outside_root_is_rejected() {
        let dir = scratch("hdri-escape");
        let scene = write_scene(
            &dir,
            "[]",
            r#"{"hdri":"../outside.hdr","background":{"enabled":true,"intensity":1.0,"rotation_deg":0.0}}"#,
        );
        let error = open_scene(&scene, &mut no_assets).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("授权根"), "{message}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enabled_environment_without_hdri_is_an_error() {
        let dir = scratch("hdri-unset");
        let scene = write_scene(
            &dir,
            "[]",
            r#"{"background":{"enabled":true,"intensity":1.0,"rotation_deg":0.0}}"#,
        );
        let error = open_scene(&scene, &mut no_assets).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("环境层启用但未配置 hdri"), "{message}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabled_environment_layers_do_not_load_or_fail() {
        let dir = scratch("hdri-disabled");
        let scene = write_scene(&dir, "[]", r#"{"hdri":"env/missing.hdr"}"#);
        let opened =
            open_scene(&scene, &mut no_assets).expect("两层未启用时不得因 HDRI 缺失或非法报错");
        assert!(opened.hdri.is_none());
        assert!(
            opened.lighting_ignored.is_empty(),
            "{:?}",
            opened.lighting_ignored
        );
        assert!(
            declared_scene_dependencies(&scene).is_empty(),
            "两层未启用时不应把 HDRI 列入依赖"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_environment_hdri_is_an_error() {
        let dir = scratch("hdri-broken");
        fs::create_dir_all(dir.join("env")).expect("创建 env 目录");
        fs::write(dir.join("env/broken.hdr"), b"not a radiance hdr").expect("写损坏 HDRI");
        let scene = write_scene(
            &dir,
            "[]",
            &format!(r#"{{"hdri":"env/broken.hdr",{}}}"#, enabled_background()),
        );
        let error = open_scene(&scene, &mut no_assets).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("环境 HDRI 解码失败"), "{message}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn declared_dependencies_deduplicate_hdri_against_assets() {
        let dir = scratch("hdri-deps");
        fs::create_dir_all(dir.join("env")).expect("创建 env 目录");
        fs::write(dir.join("env/room.hdr"), hdr_bytes(2, 1)).expect("写 HDRI");
        let scene = dir.join("scene.json");
        let environment = format!(r#"{{"hdri":"env/room.hdr",{}}}"#, enabled_background());
        let text = format!(
            "{{\"version\":1,\"assets\":[{{\"id\":\"a1\",\"path\":\"env/room.hdr\"}}],\"objects\":[],\"lights\":[],\"environment\":{environment},\"cameras\":[],\"default_camera\":null}}\n"
        );
        fs::write(&scene, text).expect("写场景文件");
        let root = document_root(&scene).expect("场景根目录");
        let expected = root.join("env").join("room.hdr");
        let dependencies = declared_scene_dependencies(&scene);
        let matches = dependencies
            .iter()
            .filter(|path| *path == &expected)
            .count();
        assert_eq!(matches, 1, "{dependencies:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}
