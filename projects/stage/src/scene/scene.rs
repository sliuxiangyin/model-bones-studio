//! 场景数据：稳定 ID、实例、层级、世界变换、包围盒与只读快照。
//!
//! 本模块只依赖基础数学，不做 GPU、文件或时钟操作；资产包围盒由资产层登记进来。

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail, ensure};
use glam::{Mat4, Vec3};

use super::{Aabb, Transform};

/// 资产 ID：稳定字符串，持久化用，不用数组下标、名称或显存地址。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetId(String);

/// 实例 ID：与资产 ID 分离，同样是稳定字符串。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceId(String);

/// 校验稳定 ID：非空、无空白。
fn checked_id(kind: &str, value: impl Into<String>) -> Result<String> {
    let value = value.into();
    ensure!(!value.trim().is_empty(), "{kind} 不能为空");
    ensure!(
        !value.chars().any(char::is_whitespace),
        "{kind} 不能含空白字符：{value}"
    );
    Ok(value)
}

impl AssetId {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        Ok(Self(checked_id("资产 ID", value)?))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl InstanceId {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        Ok(Self(checked_id("实例 ID", value)?))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 一个场景实例：引用资产、拥有独立变换，可挂在父实例下。
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub id: InstanceId,
    pub asset: AssetId,
    pub parent: Option<InstanceId>,
    pub transform: Transform,
    pub visible: bool,
}

/// 快照里的一个实例：世界矩阵与包围盒已求值，渲染层只读。
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceSnapshot {
    pub id: InstanceId,
    pub asset: AssetId,
    /// 父实例；根实例为 None。
    pub parent: Option<InstanceId>,
    pub visible: bool,
    pub world: Mat4,
    pub world_bounds: Aabb,
}

/// 只读场景快照：按实例 ID 稳定排序，绘制顺序反转只影响遍历顺序。
#[derive(Debug, Clone, PartialEq)]
pub struct SceneSnapshot {
    pub instances: Vec<InstanceSnapshot>,
    pub bounds: Aabb,
    pub asset_refcounts: BTreeMap<AssetId, usize>,
}

/// 场景：资产登记与实例集合。
#[derive(Debug, Clone, Default)]
pub struct Scene {
    assets: BTreeMap<AssetId, Aabb>,
    instances: BTreeMap<InstanceId, Instance>,
}

/// 缺失实体的统一错误。
trait MissingContext<T> {
    fn or_missing(self, kind: &str, id: &str) -> Result<T>;
}

impl<T> MissingContext<T> for Option<T> {
    fn or_missing(self, kind: &str, id: &str) -> Result<T> {
        match self {
            Some(value) => Ok(value),
            None => bail!("{kind} {id} 不存在"),
        }
    }
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记资产及其在资产根空间的包围盒；重复登记同一 ID 视为错误。
    pub fn register_asset(&mut self, id: AssetId, local_bounds: Aabb) -> Result<()> {
        ensure!(
            !self.assets.contains_key(&id),
            "资产 ID 重复：{}",
            id.as_str()
        );
        ensure!(
            local_bounds.is_empty()
                || (local_bounds.min.is_finite() && local_bounds.max.is_finite()),
            "资产 {} 的包围盒含非有限值",
            id.as_str()
        );
        self.assets.insert(id, local_bounds);
        Ok(())
    }

    /// 覆盖已登记资产的包围盒，用于重新加载后更新；ID 未登记时返回错误。
    pub fn replace_asset(&mut self, id: &AssetId, local_bounds: Aabb) -> Result<()> {
        ensure!(
            self.assets.contains_key(id),
            "资产 {} 不存在，无法替换",
            id.as_str()
        );
        ensure!(
            local_bounds.is_empty()
                || (local_bounds.min.is_finite() && local_bounds.max.is_finite()),
            "资产 {} 的包围盒含非有限值",
            id.as_str()
        );
        self.assets.insert(id.clone(), local_bounds);
        Ok(())
    }

    pub fn asset_ids(&self) -> Vec<AssetId> {
        self.assets.keys().cloned().collect()
    }

    pub fn asset_local_bounds(&self, id: &AssetId) -> Option<Aabb> {
        self.assets.get(id).copied()
    }

    /// 新增实例：ID 唯一、资产已登记、父实例存在、变换合法、无层级环。
    pub fn add_instance(&mut self, instance: Instance) -> Result<()> {
        ensure!(
            !self.instances.contains_key(&instance.id),
            "实例 ID 重复：{}",
            instance.id.as_str()
        );
        ensure!(
            self.assets.contains_key(&instance.asset),
            "实例 {} 引用了未登记的资产 {}",
            instance.id.as_str(),
            instance.asset.as_str()
        );
        instance.transform.validate()?;
        if let Some(parent) = &instance.parent {
            ensure!(
                parent != &instance.id,
                "实例 {} 不能把自己当作父节点",
                instance.id.as_str()
            );
            ensure!(
                self.instances.contains_key(parent),
                "实例 {} 的父节点 {} 不存在",
                instance.id.as_str(),
                parent.as_str()
            );
        }
        let id = instance.id.clone();
        self.instances.insert(id.clone(), instance);
        // 结构校验失败时撤回本次插入，保证失败不留半成品。
        match self.validate() {
            Ok(()) => Ok(()),
            Err(error) => {
                self.instances.remove(&id);
                Err(error)
            }
        }
    }

    /// 改父节点：允许置空，形成层级环一律拒绝且不改动结构。
    pub fn set_parent(&mut self, id: &InstanceId, parent: Option<InstanceId>) -> Result<()> {
        ensure!(
            self.instances.contains_key(id),
            "实例 {} 不存在",
            id.as_str()
        );
        if let Some(parent) = &parent {
            ensure!(parent != id, "实例 {} 不能把自己当作父节点", id.as_str());
            ensure!(
                self.instances.contains_key(parent),
                "父节点 {} 不存在",
                parent.as_str()
            );
        }
        // 先在旧结构上检查新父链不会绕回自己，失败时不改动任何实例。
        let mut seen = BTreeSet::new();
        seen.insert(id.clone());
        let mut cursor = parent.clone();
        while let Some(current) = cursor {
            ensure!(
                seen.insert(current.clone()),
                "实例 {} 的层级存在环，重复经过 {}",
                id.as_str(),
                current.as_str()
            );
            cursor = self
                .instances
                .get(&current)
                .and_then(|instance| instance.parent.clone());
        }

        let previous = self
            .instances
            .get(id)
            .and_then(|instance| instance.parent.clone());
        let instance = self.instances.get_mut(id).or_missing("实例", id.as_str())?;
        instance.parent = parent;
        match self.validate() {
            Ok(()) => Ok(()),
            Err(error) => {
                if let Some(instance) = self.instances.get_mut(id) {
                    instance.parent = previous;
                }
                Err(error)
            }
        }
    }

    pub fn set_transform(&mut self, id: &InstanceId, transform: Transform) -> Result<()> {
        transform.validate()?;
        let instance = self.instances.get_mut(id).or_missing("实例", id.as_str())?;
        instance.transform = transform.normalized();
        Ok(())
    }

    /// 移除实例：仍有子实例时拒绝，避免留下悬空父引用。
    pub fn remove_instance(&mut self, id: &InstanceId) -> Result<()> {
        ensure!(
            self.instances.contains_key(id),
            "实例 {} 不存在",
            id.as_str()
        );
        let children: Vec<String> = self
            .instances
            .values()
            .filter(|instance| instance.parent.as_ref() == Some(id))
            .map(|instance| instance.id.as_str().to_string())
            .collect();
        ensure!(
            children.is_empty(),
            "实例 {} 仍有子实例 {}，先移除子实例",
            id.as_str(),
            children.join("、")
        );
        self.instances.remove(id);
        Ok(())
    }

    pub fn instance(&self, id: &InstanceId) -> Option<&Instance> {
        self.instances.get(id)
    }

    pub fn instances(&self) -> impl Iterator<Item = &Instance> {
        self.instances.values()
    }

    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    /// 每个资产被多少实例引用；引用归零才允许释放共享资源。
    pub fn asset_refcounts(&self) -> BTreeMap<AssetId, usize> {
        let mut counts: BTreeMap<AssetId, usize> =
            self.assets.keys().map(|id| (id.clone(), 0usize)).collect();
        for instance in self.instances.values() {
            *counts.entry(instance.asset.clone()).or_insert(0) += 1;
        }
        counts
    }

    /// 世界矩阵：world = parent_world * T * R * S。
    pub fn world_matrix(&self, id: &InstanceId) -> Result<Mat4> {
        let instance = self.instances.get(id).or_missing("实例", id.as_str())?;
        let mut matrix = instance.transform.matrix();
        let mut cursor = instance.parent.clone();
        let mut guard = 0usize;
        while let Some(parent) = cursor {
            let parent_instance = self
                .instances
                .get(&parent)
                .or_missing("父实例", parent.as_str())?;
            matrix = parent_instance.transform.matrix() * matrix;
            cursor = parent_instance.parent.clone();
            guard += 1;
            ensure!(
                guard <= self.instances.len(),
                "实例 {} 的层级存在环",
                id.as_str()
            );
        }
        Ok(matrix)
    }

    /// 场景包围盒：可见实例的资产包围盒按世界矩阵变换后求并。
    pub fn bounds(&self) -> Aabb {
        let mut bounds = Aabb::empty();
        for instance in self.instances.values() {
            if !instance.visible {
                continue;
            }
            let Some(local) = self.assets.get(&instance.asset) else {
                continue;
            };
            let Ok(world) = self.world_matrix(&instance.id) else {
                continue;
            };
            bounds = bounds.union(&local.transformed(&world));
        }
        bounds
    }

    /// 生成只读快照：实例按 ID 稳定排序，世界矩阵与包围盒已求值。
    pub fn snapshot(&self) -> Result<SceneSnapshot> {
        self.validate()?;
        let mut instances = Vec::with_capacity(self.instances.len());
        let mut bounds = Aabb::empty();
        for instance in self.instances.values() {
            let world = self.world_matrix(&instance.id)?;
            let local = self
                .assets
                .get(&instance.asset)
                .copied()
                .unwrap_or_else(Aabb::empty);
            let world_bounds = local.transformed(&world);
            if instance.visible {
                bounds = bounds.union(&world_bounds);
            }
            instances.push(InstanceSnapshot {
                id: instance.id.clone(),
                asset: instance.asset.clone(),
                parent: instance.parent.clone(),
                visible: instance.visible,
                world,
                world_bounds,
            });
        }
        Ok(SceneSnapshot {
            instances,
            bounds,
            asset_refcounts: self.asset_refcounts(),
        })
    }

    /// 结构校验：父引用闭合、无层级环、资产已登记、变换合法。
    pub fn validate(&self) -> Result<()> {
        for instance in self.instances.values() {
            ensure!(
                self.assets.contains_key(&instance.asset),
                "实例 {} 引用了未登记的资产 {}",
                instance.id.as_str(),
                instance.asset.as_str()
            );
            instance.transform.validate()?;
            let mut seen = BTreeSet::new();
            seen.insert(instance.id.clone());
            let mut cursor = instance.parent.clone();
            while let Some(parent) = cursor {
                ensure!(
                    seen.insert(parent.clone()),
                    "实例 {} 的层级存在环，重复经过 {}",
                    instance.id.as_str(),
                    parent.as_str()
                );
                let parent_instance = self
                    .instances
                    .get(&parent)
                    .or_missing("父实例", parent.as_str())?;
                cursor = parent_instance.parent.clone();
            }
        }
        Ok(())
    }
}

/// 便于测试与命令行使用的实例构造。
pub fn instance(
    id: &str,
    asset: &str,
    transform: Transform,
    parent: Option<&str>,
) -> Result<Instance> {
    Ok(Instance {
        id: InstanceId::new(id)?,
        asset: AssetId::new(asset)?,
        parent: parent.map(InstanceId::new).transpose()?,
        transform,
        visible: true,
    })
}

/// 单位盒包围盒，测试与空场景取景共用。
pub fn unit_bounds() -> Aabb {
    Aabb {
        min: Vec3::splat(-0.5),
        max: Vec3::splat(0.5),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene_with_asset() -> Scene {
        let mut scene = Scene::new();
        scene
            .register_asset(AssetId::new("chair").unwrap(), unit_bounds())
            .unwrap();
        scene
    }

    fn add(scene: &mut Scene, id: &str, parent: Option<&str>) {
        scene
            .add_instance(instance(id, "chair", Transform::IDENTITY, parent).unwrap())
            .unwrap();
    }

    #[test]
    fn rejects_duplicate_asset_and_instance_ids() {
        let mut scene = scene_with_asset();
        assert!(
            scene
                .register_asset(AssetId::new("chair").unwrap(), unit_bounds())
                .is_err()
        );
        add(&mut scene, "a", None);
        assert!(
            scene
                .add_instance(instance("a", "chair", Transform::IDENTITY, None).unwrap())
                .is_err()
        );
    }

    #[test]
    fn replace_asset_updates_bounds_and_rejects_unknown_ids() {
        let mut scene = scene_with_asset();
        let id = AssetId::new("chair").unwrap();
        let wider = Aabb {
            min: Vec3::splat(-2.0),
            max: Vec3::splat(2.0),
        };
        scene.replace_asset(&id, wider).unwrap();
        assert_eq!(scene.asset_local_bounds(&id), Some(wider));
        assert!(
            scene
                .replace_asset(&AssetId::new("ghost").unwrap(), wider)
                .is_err()
        );
    }

    #[test]
    fn rejects_unknown_asset_and_unknown_parent() {
        let mut scene = scene_with_asset();
        assert!(
            scene
                .add_instance(instance("a", "table", Transform::IDENTITY, None).unwrap())
                .is_err()
        );
        assert!(
            scene
                .add_instance(instance("a", "chair", Transform::IDENTITY, Some("ghost")).unwrap())
                .is_err()
        );
    }

    #[test]
    fn rejects_hierarchy_cycles_and_keeps_structure() {
        let mut scene = scene_with_asset();
        add(&mut scene, "a", None);
        add(&mut scene, "b", Some("a"));
        let error = scene
            .set_parent(
                &InstanceId::new("a").unwrap(),
                Some(InstanceId::new("b").unwrap()),
            )
            .unwrap_err();
        assert!(format!("{error:#}").contains("环"));
        assert_eq!(
            scene
                .instance(&InstanceId::new("a").unwrap())
                .unwrap()
                .parent,
            None
        );
    }

    #[test]
    fn refuses_to_remove_an_instance_with_children() {
        let mut scene = scene_with_asset();
        add(&mut scene, "a", None);
        add(&mut scene, "b", Some("a"));
        assert!(
            scene
                .remove_instance(&InstanceId::new("a").unwrap())
                .is_err()
        );
        scene
            .remove_instance(&InstanceId::new("b").unwrap())
            .unwrap();
        scene
            .remove_instance(&InstanceId::new("a").unwrap())
            .unwrap();
        assert_eq!(scene.instance_count(), 0);
    }

    #[test]
    fn counts_asset_references() {
        let mut scene = scene_with_asset();
        add(&mut scene, "a", None);
        add(&mut scene, "b", None);
        assert_eq!(scene.asset_refcounts()[&AssetId::new("chair").unwrap()], 2);
    }

    #[test]
    fn empty_scene_has_empty_bounds_and_snapshot() {
        let scene = Scene::new();
        assert!(scene.bounds().is_empty());
        let snapshot = scene.snapshot().unwrap();
        assert!(snapshot.instances.is_empty());
        assert!(snapshot.bounds.is_empty());
    }

    #[test]
    fn hidden_instances_do_not_contribute_bounds() {
        let mut scene = scene_with_asset();
        scene
            .add_instance(
                instance(
                    "a",
                    "chair",
                    Transform::from_translation(Vec3::new(10.0, 0.0, 0.0)),
                    None,
                )
                .unwrap(),
            )
            .unwrap();
        let mut hidden = instance("b", "chair", Transform::IDENTITY, None).unwrap();
        hidden.visible = false;
        scene.add_instance(hidden).unwrap();
        let bounds = scene.bounds();
        assert!(bounds.min.x > 9.0, "隐藏实例不应进入包围盒：{bounds:?}");
    }
}
