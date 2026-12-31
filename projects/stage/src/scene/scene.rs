//! 场景：资产登记、实例集合与结构修改。
//!
//! 本模块只依赖基础数学，不做 GPU、文件或时钟操作；资产包围盒由资产层登记进来。
//! 稳定 ID 在 `ids`，实例与快照类型在 `instance`，只读查询与快照在 `query`。

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail, ensure};
use glam::Vec3;

use super::{Aabb, AssetId, Instance, InstanceId, Transform};

/// 场景：资产登记与实例集合。
///
/// 资产表与实例表按 ID 排序保存便于查询；另记插入/文档顺序，
/// 持久化按该顺序写出，保证打开再保存后对象与资源顺序稳定。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    pub(super) assets: BTreeMap<AssetId, Aabb>,
    pub(super) asset_order: Vec<AssetId>,
    pub(super) instances: BTreeMap<InstanceId, Instance>,
    pub(super) instance_order: Vec<InstanceId>,
}

/// 缺失实体的统一错误。
pub(super) trait MissingContext<T> {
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
        self.assets.insert(id.clone(), local_bounds);
        self.asset_order.push(id);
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

    /// 资产登记顺序，对应场景文档 assets 数组顺序。
    pub fn asset_order(&self) -> &[AssetId] {
        &self.asset_order
    }

    /// 实例创建/文档顺序，对应场景文档 objects 数组顺序。
    pub fn instance_order(&self) -> &[InstanceId] {
        &self.instance_order
    }

    /// 载入文档时恢复对象顺序：必须是现有实例的一个排列。
    pub(crate) fn set_instance_order(&mut self, order: Vec<InstanceId>) -> Result<()> {
        ensure!(
            order.len() == self.instances.len(),
            "实例顺序数量与实例数不一致：{} != {}",
            order.len(),
            self.instances.len()
        );
        let mut seen = BTreeSet::new();
        for id in &order {
            ensure!(
                self.instances.contains_key(id),
                "实例顺序引用了不存在的实例 {}",
                id.as_str()
            );
            ensure!(seen.insert(id.clone()), "实例顺序重复：{}", id.as_str());
        }
        self.instance_order = order;
        Ok(())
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
        if let Some(asset) = &instance.asset {
            ensure!(
                self.assets.contains_key(asset),
                "实例 {} 引用了未登记的资产 {}",
                instance.id.as_str(),
                asset.as_str()
            );
        }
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
            Ok(()) => {
                self.instance_order.push(id);
                Ok(())
            }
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
        self.instance_order.retain(|ordered| ordered != id);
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

    /// 设置自身可见标记；隐藏祖先会让子树整体不可见。
    pub fn set_visible(&mut self, id: &InstanceId, visible: bool) -> Result<()> {
        let instance = self.instances.get_mut(id).or_missing("实例", id.as_str())?;
        instance.visible = visible;
        Ok(())
    }

    /// 设置自身锁定标记。
    pub fn set_locked(&mut self, id: &InstanceId, locked: bool) -> Result<()> {
        let instance = self.instances.get_mut(id).or_missing("实例", id.as_str())?;
        instance.locked = locked;
        Ok(())
    }

    /// 改名：名称不能为空。
    pub fn set_name(&mut self, id: &InstanceId, name: &str) -> Result<()> {
        ensure!(
            !name.trim().is_empty(),
            "实例 {} 的名称不能为空",
            id.as_str()
        );
        let instance = self.instances.get_mut(id).or_missing("实例", id.as_str())?;
        instance.name = name.to_string();
        Ok(())
    }

    /// 替换资产引用：`None` 变成分组；未登记的资产直接拒绝且不改动实例。
    pub fn set_asset(&mut self, id: &InstanceId, asset: Option<AssetId>) -> Result<()> {
        if let Some(asset) = &asset {
            ensure!(
                self.assets.contains_key(asset),
                "资产 {} 未登记，无法替换实例 {}",
                asset.as_str(),
                id.as_str()
            );
        }
        let instance = self.instances.get_mut(id).or_missing("实例", id.as_str())?;
        instance.asset = asset;
        Ok(())
    }

    /// 结构校验：父引用闭合、无层级环、资产已登记、变换合法。
    pub fn validate(&self) -> Result<()> {
        for instance in self.instances.values() {
            if let Some(asset) = &instance.asset {
                ensure!(
                    self.assets.contains_key(asset),
                    "实例 {} 引用了未登记的资产 {}",
                    instance.id.as_str(),
                    asset.as_str()
                );
            }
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

/// 单位盒包围盒，测试与空场景取景共用。
pub fn unit_bounds() -> Aabb {
    Aabb {
        min: Vec3::splat(-0.5),
        max: Vec3::splat(0.5),
    }
}
