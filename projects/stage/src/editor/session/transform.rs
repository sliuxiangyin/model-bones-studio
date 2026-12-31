//! 三轴变换事务命令：开始记录初值、预览、确认一条历史与取消恢复。

use anyhow::{Result, anyhow};
use glam::Mat4;

use crate::scene::InstanceId;

use super::super::{
    history::HistoryEntry,
    transform_tool::{DragState, TransformDelta, TransformKind, TransformSpace},
};
use super::{CommandEffect, EditorSession, UNCHANGED};

impl EditorSession {
    pub(super) fn begin_transform(
        &mut self,
        id: InstanceId,
        kind: TransformKind,
        space: TransformSpace,
    ) -> Result<CommandEffect> {
        self.ensure_unlocked(&id)?;
        let instance = self
            .scene
            .instance(&id)
            .cloned()
            .ok_or_else(|| anyhow!("实例 {} 不存在", id.as_str()))?;
        let world = self.scene.world_matrix(&id)?;
        let parent_world = match &instance.parent {
            Some(parent) => self.scene.world_matrix(parent)?,
            None => Mat4::IDENTITY,
        };
        self.drag_selection = self.selection.clone();
        self.drag = Some(DragState::new(
            id,
            kind,
            space,
            instance.transform,
            world,
            parent_world,
            self.scene.clone(),
        ));
        Ok(UNCHANGED)
    }

    /// 预览始终基于拖动开始时的初值，不累积误差。
    pub(super) fn preview_transform(&mut self, delta: TransformDelta) -> Result<CommandEffect> {
        let (id, preview) = {
            let drag = self
                .drag
                .as_mut()
                .ok_or_else(|| anyhow!("没有进行中的拖动"))?;
            let preview = drag.preview(&delta)?;
            drag.preview = preview;
            (drag.id.clone(), preview)
        };
        self.scene.set_transform(&id, preview)?;
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    /// 确认：与初值相同则不记历史，否则只产生一条历史。
    pub(super) fn commit_transform(&mut self) -> Result<CommandEffect> {
        let drag = self
            .drag
            .take()
            .ok_or_else(|| anyhow!("没有进行中的拖动"))?;
        if drag.preview == drag.initial_local {
            return Ok(UNCHANGED);
        }
        let after = self.scene.clone();
        let selection_before = std::mem::take(&mut self.drag_selection);
        // 拖动事务不改资产表，前后资产表相同；仍按统一口径记录，保证撤销一致。
        let assets_before = std::mem::take(&mut self.pending_assets);
        // 拖动事务不改作者配置，前后作者配置相同；仍按统一口径记录，保证撤销一致。
        let author_before = std::mem::take(&mut self.pending_author);
        self.history.record(HistoryEntry {
            label: "变换".to_string(),
            before: drag.before,
            after,
            assets_before,
            assets_after: self.assets.clone(),
            selection_before,
            selection_after: self.selection.clone(),
            author_before,
            author_after: self.author.clone(),
        });
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: true,
        })
    }

    /// 取消：恢复到拖动开始时的整场快照。
    pub(super) fn cancel_transform(&mut self) -> Result<CommandEffect> {
        let drag = self
            .drag
            .take()
            .ok_or_else(|| anyhow!("没有进行中的拖动"))?;
        self.scene = drag.before;
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }
}
