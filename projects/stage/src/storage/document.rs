//! 场景 v1 文档：严格字段结构、版本检查、引用/环/变换校验与 JSON 序列化。
//!
//! 顶层只接受 v1 已知字段；lights、environment、cameras、default_camera
//! 原样保留并在写回时保持原值。cameras 经 camera::interpret_cameras 校验条目、
//! 唯一 ID 与扩展字段，default_camera 必须引用存在的机位；有效默认机位供打开时恢复姿态。

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    camera::interpret_cameras,
    scene::{AssetId, InstanceId, Transform},
};

use super::paths::normalize_relative_path;

/// 当前唯一的场景文档版本。
pub const SCENE_VERSION: u32 = 1;

pub use crate::camera::CameraPreset;

/// 场景文档 v1。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneDocument {
    pub version: u32,
    pub assets: Vec<AssetDocument>,
    pub objects: Vec<ObjectDocument>,
    #[serde(default = "empty_array")]
    pub lights: Value,
    #[serde(default = "empty_object")]
    pub environment: Value,
    #[serde(default = "empty_array")]
    pub cameras: Value,
    #[serde(default)]
    pub default_camera: Value,
}

/// 资产表条目：稳定 ID 与相对场景文件目录的路径。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetDocument {
    pub id: String,
    pub path: String,
}

/// 对象条目：稳定 ID、名称、资产引用、父引用、局部 TRS 与显隐/锁定。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectDocument {
    pub id: String,
    pub name: String,
    pub asset: Option<String>,
    pub parent: Option<String>,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub visible: bool,
    pub locked: bool,
}

fn empty_array() -> Value {
    Value::Array(Vec::new())
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

/// 解析文本为 v1 场景文档：先确认版本，再严格解析字段并做完整校验。
pub fn parse_document_text(text: &str) -> Result<SceneDocument> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| anyhow!("场景 JSON 解析失败：{error}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| anyhow!("场景 JSON 顶层必须是对象"))?;
    let version_value = object
        .get("version")
        .ok_or_else(|| anyhow!("场景 JSON 缺少 version 字段"))?;
    let version = version_value
        .as_u64()
        .ok_or_else(|| anyhow!("场景 JSON 的 version 必须是整数"))?;
    ensure!(
        version == SCENE_VERSION as u64,
        "不支持的场景版本：{version}（当前仅支持 {SCENE_VERSION}）"
    );
    let document: SceneDocument =
        serde_json::from_value(value).map_err(|error| anyhow!("场景 JSON 字段无效：{error}"))?;
    validate_document(&document)?;
    Ok(document)
}

/// 校验完整文档：版本、作者字段类型、资产表与对象引用/层级/变换。
pub fn validate_document(document: &SceneDocument) -> Result<()> {
    ensure!(
        document.version == SCENE_VERSION,
        "不支持的场景版本：{}（当前仅支持 {SCENE_VERSION}）",
        document.version
    );
    validate_author(document)?;
    let asset_ids = validate_assets(&document.assets)?;
    validate_objects(&document.objects, &asset_ids)?;
    Ok(())
}

/// 序列化为稳定格式的 JSON 文本（末尾换行），确保可解析回同值。
pub fn document_to_json(document: &SceneDocument) -> Result<String> {
    validate_document(document)?;
    let mut out = serde_json::to_string_pretty(document).context("序列化场景 JSON 失败")?;
    out.push('\n');
    Ok(out)
}

fn validate_author(document: &SceneDocument) -> Result<()> {
    ensure!(document.lights.is_array(), "场景字段 lights 必须是数组");
    ensure!(
        document.environment.is_object(),
        "场景字段 environment 必须是对象"
    );
    ensure!(document.cameras.is_array(), "场景字段 cameras 必须是数组");
    interpret_cameras(&document.cameras, &document.default_camera)?;
    Ok(())
}

/// 从作者配置解析默认机位：校验全部机位条目、唯一 ID 与 default_camera 引用闭合。
pub fn default_camera_preset(document: &SceneDocument) -> Result<Option<CameraPreset>> {
    let config = interpret_cameras(&document.cameras, &document.default_camera)?;
    Ok(config.default_preset().cloned())
}

fn validate_assets(assets: &[AssetDocument]) -> Result<BTreeSet<AssetId>> {
    let mut ids = BTreeSet::new();
    for asset in assets {
        let id = AssetId::new(asset.id.clone())
            .with_context(|| format!("资产表条目的 ID 无效：{:?}", asset.id))?;
        ensure!(ids.insert(id.clone()), "资产 ID 重复：{}", id.as_str());
        normalize_relative_path(&asset.path)
            .with_context(|| format!("资产 {} 的路径无效", id.as_str()))?;
    }
    Ok(ids)
}

fn validate_objects(objects: &[ObjectDocument], asset_ids: &BTreeSet<AssetId>) -> Result<()> {
    let mut by_id: BTreeMap<String, &ObjectDocument> = BTreeMap::new();
    for object in objects {
        let id = InstanceId::new(object.id.clone())
            .with_context(|| format!("对象条目的 ID 无效：{:?}", object.id))?;
        ensure!(
            by_id.insert(object.id.clone(), object).is_none(),
            "实例 ID 重复：{}",
            id.as_str()
        );
        ensure!(
            !object.name.trim().is_empty(),
            "实例 {} 的名称不能为空",
            id.as_str()
        );
        validate_object_refs(object, asset_ids)?;
        Transform::from_arrays(object.translation, object.rotation, object.scale)
            .with_context(|| format!("实例 {} 的变换无效", id.as_str()))?;
    }
    validate_parents(objects, &by_id)
}

fn validate_object_refs(object: &ObjectDocument, asset_ids: &BTreeSet<AssetId>) -> Result<()> {
    if let Some(asset) = &object.asset {
        let asset_id = AssetId::new(asset.clone())
            .with_context(|| format!("实例 {} 引用的资产 ID 无效：{:?}", object.id, asset))?;
        ensure!(
            asset_ids.contains(&asset_id),
            "实例 {} 引用了未知资产 ID：{}",
            object.id,
            asset_id.as_str()
        );
    }
    if let Some(parent) = &object.parent {
        ensure!(
            parent != &object.id,
            "实例 {} 不能把自己当作父节点",
            object.id
        );
        InstanceId::new(parent.clone())
            .with_context(|| format!("实例 {} 的父节点 ID 无效：{:?}", object.id, parent))?;
    }
    Ok(())
}

fn validate_parents(
    objects: &[ObjectDocument],
    by_id: &BTreeMap<String, &ObjectDocument>,
) -> Result<()> {
    for object in objects {
        if let Some(parent) = &object.parent {
            ensure!(
                by_id.contains_key(parent),
                "实例 {} 的父节点 {} 不存在",
                object.id,
                parent
            );
        }
    }
    for object in objects {
        let mut seen = BTreeSet::new();
        seen.insert(object.id.as_str());
        let mut cursor = object.parent.as_deref();
        while let Some(parent) = cursor {
            ensure!(
                seen.insert(parent),
                "实例 {} 的层级存在环，重复经过 {}",
                object.id,
                parent
            );
            cursor = by_id.get(parent).and_then(|entry| entry.parent.as_deref());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SceneDocument {
        SceneDocument {
            version: 1,
            assets: vec![AssetDocument {
                id: "a1".into(),
                path: "assets/chair.glb".into(),
            }],
            objects: vec![ObjectDocument {
                id: "o1".into(),
                name: "椅子".into(),
                asset: Some("a1".into()),
                parent: None,
                translation: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                visible: true,
                locked: false,
            }],
            lights: Value::Array(Vec::new()),
            environment: Value::Object(Map::new()),
            cameras: Value::Array(Vec::new()),
            default_camera: Value::Null,
        }
    }

    #[test]
    fn rejects_unsupported_version_and_cycles() {
        let mut document = sample();
        document.version = 2;
        let error = document_to_json(&document).unwrap_err();
        assert!(format!("{error:#}").contains("不支持的场景版本"));
        let mut document = sample();
        document.objects.push(ObjectDocument {
            id: "o2".into(),
            name: "子".into(),
            asset: None,
            parent: Some("o3".into()),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            visible: true,
            locked: false,
        });
        document.objects.push(ObjectDocument {
            id: "o3".into(),
            name: "孙".into(),
            asset: None,
            parent: Some("o2".into()),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            visible: true,
            locked: false,
        });
        let error = validate_document(&document).unwrap_err();
        assert!(format!("{error:#}").contains("存在环"));
    }
}
