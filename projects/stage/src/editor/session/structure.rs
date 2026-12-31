//! 结构命令：资产导入、实例与分组创建、改父节点、分组、复制、删除、撤销与重做。

use std::{path::PathBuf, sync::Arc};

use anyhow::{Result, anyhow, bail, ensure};
use glam::Mat4;

use crate::{
    asset::AssetData,
    scene::{AssetId, Instance, InstanceId, Transform, try_inverse},
};

use super::{AssetEntry, CommandEffect, EditorSession};

impl EditorSession {
    pub(super) fn import_asset(
        &mut self,
        id: AssetId,
        path: Option<PathBuf>,
        data: Arc<AssetData>,
    ) -> Result<CommandEffect> {
        ensure!(
            !self.assets.contains_key(&id),
            "资产 {} 已登记，不能重复导入",
            id.as_str()
        );
        let before = self.scene.clone();
        self.scene.register_asset(id.clone(), data.bounds)?;
        self.assets.insert(
            id,
            AssetEntry {
                path,
                relative_path: None,
                data,
                missing: None,
            },
        );
        Ok(self.commit("导入资产", before))
    }

    pub(super) fn create_instance(
        &mut self,
        id: InstanceId,
        name: String,
        asset: Option<AssetId>,
        parent: Option<InstanceId>,
        transform: Transform,
        label: &str,
    ) -> Result<CommandEffect> {
        if let Some(asset) = &asset {
            ensure!(
                self.assets.contains_key(asset),
                "资产 {} 未登记，无法创建实例",
                asset.as_str()
            );
        }
        if let Some(parent) = &parent {
            self.ensure_unlocked(parent)?;
        }
        let before = self.scene.clone();
        self.scene.add_instance(Instance {
            id,
            name,
            asset,
            parent,
            transform,
            visible: true,
            locked: false,
        })?;
        Ok(self.commit(label, before))
    }

    pub(super) fn set_transform(
        &mut self,
        id: InstanceId,
        transform: Transform,
    ) -> Result<CommandEffect> {
        self.ensure_unlocked(&id)?;
        let before = self.scene.clone();
        self.scene.set_transform(&id, transform)?;
        Ok(self.commit("设置变换", before))
    }

    pub(super) fn set_visible(&mut self, id: InstanceId, visible: bool) -> Result<CommandEffect> {
        self.ensure_unlocked(&id)?;
        let before = self.scene.clone();
        self.scene.set_visible(&id, visible)?;
        Ok(self.commit("设置可见性", before))
    }

    pub(super) fn set_locked(&mut self, id: InstanceId, locked: bool) -> Result<CommandEffect> {
        self.ensure_ancestors_unlocked(&id)?;
        let before = self.scene.clone();
        self.scene.set_locked(&id, locked)?;
        Ok(self.commit("设置锁定", before))
    }

    pub(super) fn set_name(&mut self, id: InstanceId, name: String) -> Result<CommandEffect> {
        self.ensure_unlocked(&id)?;
        let before = self.scene.clone();
        self.scene.set_name(&id, &name)?;
        Ok(self.commit("重命名", before))
    }

    /// 替换资产：资产未登记时直接失败，对象与选择保持不变。
    pub(super) fn replace_asset(
        &mut self,
        id: InstanceId,
        asset: AssetId,
    ) -> Result<CommandEffect> {
        self.ensure_unlocked(&id)?;
        ensure!(
            self.assets.contains_key(&asset),
            "资产 {} 未登记，替换失败：对象与选择保持不变",
            asset.as_str()
        );
        let before = self.scene.clone();
        self.scene.set_asset(&id, Some(asset))?;
        Ok(self.commit("替换资产", before))
    }

    /// 改父节点：世界结果换回新父节点的局部变换，保持世界位置不变。
    pub(super) fn set_parent(
        &mut self,
        id: InstanceId,
        parent: Option<InstanceId>,
    ) -> Result<CommandEffect> {
        self.ensure_unlocked(&id)?;
        if let Some(parent) = &parent {
            self.ensure_unlocked(parent)?;
        }
        let world = self.scene.world_matrix(&id)?;
        let parent_world = match &parent {
            Some(parent) => self.scene.world_matrix(parent)?,
            None => Mat4::IDENTITY,
        };
        let inverse = try_inverse(parent_world)
            .map_err(|error| anyhow!("父节点世界矩阵不可逆，无法换算局部变换：{error}"))?;
        let local = Transform::from_matrix(inverse * world)?;
        let before = self.scene.clone();
        self.scene.set_parent(&id, parent)?;
        self.scene.set_transform(&id, local)?;
        Ok(self.commit("设置父节点", before))
    }

    /// 分组：新建分组节点并把成员挂到其下，成员世界位置不变。
    pub(super) fn group(
        &mut self,
        id: InstanceId,
        name: String,
        members: Vec<InstanceId>,
    ) -> Result<CommandEffect> {
        ensure!(!members.is_empty(), "分组至少需要一个成员");
        for member in &members {
            self.ensure_unlocked(member)?;
        }
        for member in &members {
            for other in &members {
                if member != other && self.scene.ancestors(other).contains(member) {
                    bail!(
                        "成员 {} 是 {} 的祖先，不能同时加入分组",
                        member.as_str(),
                        other.as_str()
                    );
                }
            }
        }
        let worlds: Vec<Mat4> = members
            .iter()
            .map(|member| self.scene.world_matrix(member))
            .collect::<Result<Vec<_>>>()?;
        // 全部结构修改先落在草稿场景上：任何一个成员换算失败（父级非均匀缩放
        // 加子级旋转会产生剪切）都必须整体放弃，不能留下分组节点或半改的父节点。
        let before = self.scene.clone();
        let mut draft = before.clone();
        draft.add_instance(Instance {
            id: id.clone(),
            name,
            asset: None,
            parent: None,
            transform: Transform::IDENTITY,
            visible: true,
            locked: false,
        })?;
        for (member, world) in members.iter().zip(worlds) {
            draft.set_parent(member, Some(id.clone()))?;
            draft.set_transform(member, Transform::from_matrix(world)?)?;
        }
        self.scene = draft;
        Ok(self.commit("分组", before))
    }

    /// 复制子树：分配新 ID，保留资产引用、变换与显隐锁定状态。
    pub(super) fn duplicate(
        &mut self,
        source: InstanceId,
        id: InstanceId,
    ) -> Result<CommandEffect> {
        // 与界面 `selected_editable` 对齐：源节点自身或任一祖先锁定时禁止复制，
        // 否则可以在锁定父级下通过复制子节点新增成员。
        self.ensure_unlocked(&source)?;
        let subtree = self.scene.subtree(&source);
        ensure!(!subtree.is_empty(), "实例 {} 不存在", source.as_str());
        let mut mapping: Vec<(InstanceId, InstanceId)> = Vec::new();
        for (index, node) in subtree.iter().enumerate() {
            let new_id = if index == 0 {
                id.clone()
            } else {
                InstanceId::new(format!("{}~{}", id.as_str(), index))?
            };
            ensure!(
                self.scene.instance(&new_id).is_none(),
                "新 ID {} 已被占用",
                new_id.as_str()
            );
            mapping.push((node.clone(), new_id));
        }
        let before = self.scene.clone();
        for (index, node) in subtree.iter().enumerate() {
            let original = self
                .scene
                .instance(node)
                .cloned()
                .ok_or_else(|| anyhow!("实例 {} 在复制过程中消失", node.as_str()))?;
            let parent = original.parent.as_ref().and_then(|parent| {
                mapping
                    .iter()
                    .find(|(old, _)| old == parent)
                    .map(|(_, new)| new.clone())
                    .or_else(|| Some(parent.clone()))
            });
            self.scene.add_instance(Instance {
                id: mapping[index].1.clone(),
                name: format!("{} 副本", original.name),
                asset: original.asset,
                parent,
                transform: original.transform,
                visible: original.visible,
                locked: original.locked,
            })?;
        }
        Ok(self.commit("复制", before))
    }

    /// 删除子树：先校验整棵子树未锁定，再自底向上移除。
    pub(super) fn delete(&mut self, id: InstanceId) -> Result<CommandEffect> {
        let subtree = self.scene.subtree(&id);
        ensure!(!subtree.is_empty(), "实例 {} 不存在", id.as_str());
        for node in &subtree {
            ensure!(
                !self.scene.effective_locked(node),
                "实例 {} 或其祖先已锁定，禁止删除",
                node.as_str()
            );
        }
        let before = self.scene.clone();
        for node in subtree.iter().rev() {
            self.scene.remove_instance(node)?;
        }
        self.selection
            .retain(|selected| !subtree.contains(selected));
        Ok(self.commit("删除", before))
    }

    pub(super) fn undo(&mut self) -> Result<CommandEffect> {
        let entry = self
            .history
            .take_undo()
            .ok_or_else(|| anyhow!("没有可撤销的操作"))?;
        self.scene = entry.before.clone();
        self.assets = entry.assets_before.clone();
        self.selection = entry.selection_before.clone();
        self.author = entry.author_before.clone();
        self.history.push_redo(entry);
        self.sanitize_selection();
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    pub(super) fn redo(&mut self) -> Result<CommandEffect> {
        let entry = self
            .history
            .take_redo()
            .ok_or_else(|| anyhow!("没有可重做的操作"))?;
        self.scene = entry.after.clone();
        self.assets = entry.assets_after.clone();
        self.selection = entry.selection_after.clone();
        self.author = entry.author_after.clone();
        self.history.push_undo(entry);
        self.sanitize_selection();
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    /// 撤销重做后丢掉已不存在的选择。
    fn sanitize_selection(&mut self) {
        let scene = &self.scene;
        self.selection.retain(|id| scene.instance(id).is_some());
    }
}
