//! 场景只读查询：层级遍历、有效可见与锁定、引用计数、世界矩阵、包围盒与只读快照。

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use glam::Mat4;

use super::{
    Aabb, AssetId, InstanceId, InstanceSnapshot, Scene, SceneSnapshot, scene::MissingContext,
};

impl Scene {
    /// 全部实例 ID，按字典序。
    pub fn instance_ids(&self) -> Vec<InstanceId> {
        self.instances.keys().cloned().collect()
    }

    /// 直接子实例，按 ID 排序。
    pub fn children(&self, id: &InstanceId) -> Vec<InstanceId> {
        self.instances
            .values()
            .filter(|instance| instance.parent.as_ref() == Some(id))
            .map(|instance| instance.id.clone())
            .collect()
    }

    /// 子树：自身在前，随后按层级与 ID 展开；实例不存在时返回空。
    pub fn subtree(&self, id: &InstanceId) -> Vec<InstanceId> {
        if !self.instances.contains_key(id) {
            return Vec::new();
        }
        let mut collected = vec![id.clone()];
        let mut cursor = 0usize;
        while cursor < collected.len() {
            let current = collected[cursor].clone();
            for child in self.children(&current) {
                if !collected.contains(&child) {
                    collected.push(child);
                }
            }
            cursor += 1;
        }
        collected
    }

    /// 祖先链：从直接父节点到根；实例不存在时返回空。
    pub fn ancestors(&self, id: &InstanceId) -> Vec<InstanceId> {
        let mut chain = Vec::new();
        let mut cursor = self
            .instances
            .get(id)
            .and_then(|instance| instance.parent.clone());
        let mut guard = 0usize;
        while let Some(current) = cursor {
            if chain.contains(&current) || guard > self.instances.len() {
                break;
            }
            chain.push(current.clone());
            cursor = self
                .instances
                .get(&current)
                .and_then(|instance| instance.parent.clone());
            guard += 1;
        }
        chain
    }

    /// 有效可见性：自身与全部祖先都可见才算可见；未知实例视为不可见。
    pub fn effective_visible(&self, id: &InstanceId) -> bool {
        let Some(instance) = self.instances.get(id) else {
            return false;
        };
        if !instance.visible {
            return false;
        }
        self.ancestors(id).iter().all(|ancestor| {
            self.instances
                .get(ancestor)
                .is_some_and(|instance| instance.visible)
        })
    }

    /// 有效锁定：自身或任一祖先锁定即禁止修改；未知实例视为锁定。
    pub fn effective_locked(&self, id: &InstanceId) -> bool {
        let Some(instance) = self.instances.get(id) else {
            return true;
        };
        if instance.locked {
            return true;
        }
        self.ancestors(id).iter().any(|ancestor| {
            self.instances
                .get(ancestor)
                .is_some_and(|instance| instance.locked)
        })
    }

    /// 每个资产被多少实例引用；引用归零才允许释放共享资源。
    pub fn asset_refcounts(&self) -> BTreeMap<AssetId, usize> {
        let mut counts: BTreeMap<AssetId, usize> =
            self.assets.keys().map(|id| (id.clone(), 0usize)).collect();
        for instance in self.instances.values() {
            if let Some(asset) = &instance.asset {
                *counts.entry(asset.clone()).or_insert(0) += 1;
            }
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

    /// 场景包围盒：有效可见实例的资产包围盒按世界矩阵变换后求并。
    pub fn bounds(&self) -> Aabb {
        let mut bounds = Aabb::empty();
        for instance in self.instances.values() {
            let Some(asset) = &instance.asset else {
                continue;
            };
            if !self.effective_visible(&instance.id) {
                continue;
            }
            let Some(local) = self.assets.get(asset) else {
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
            let local = instance
                .asset
                .as_ref()
                .and_then(|asset| self.assets.get(asset))
                .copied()
                .unwrap_or_else(Aabb::empty);
            let world_bounds = local.transformed(&world);
            let visible = self.effective_visible(&instance.id);
            if visible {
                bounds = bounds.union(&world_bounds);
            }
            instances.push(InstanceSnapshot {
                id: instance.id.clone(),
                name: instance.name.clone(),
                asset: instance.asset.clone(),
                parent: instance.parent.clone(),
                visible,
                locked: instance.locked,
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
}
