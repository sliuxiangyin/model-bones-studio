//! 历史：每次确认的编辑产生一条记录，撤销后执行新命令会废弃旧重做分支。

use std::collections::BTreeMap;

use crate::scene::{AssetId, InstanceId, Scene};

use super::{scene_file::AuthorConfig, session::AssetEntry};

/// 一条历史记录：命令标签与前后的完整场景和资产表。
///
/// 场景规模在首版编辑器里很小，整场快照能保证撤销后 ID、层级与顺序逐项恢复，
/// 不依赖逐命令的逆操作实现。资产表与场景必须一起快照：导入资产同时写
/// `Scene::register_asset` 和会话资产表，只恢复其中一处会让两处不一致，
/// 撤销后同 ID 无法重新导入。
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub label: String,
    pub before: Scene,
    pub after: Scene,
    /// 命令执行前的资产表，撤销时与场景一起恢复。
    pub assets_before: BTreeMap<AssetId, AssetEntry>,
    /// 命令执行后的资产表，重做时与场景一起恢复。
    pub assets_after: BTreeMap<AssetId, AssetEntry>,
    /// 命令执行前的选择，撤销时恢复。
    pub selection_before: Vec<InstanceId>,
    /// 命令执行后的选择，重做时恢复。
    pub selection_after: Vec<InstanceId>,
    /// 命令执行前的作者配置（灯光与环境等），撤销时与场景一起恢复。
    pub author_before: AuthorConfig,
    /// 命令执行后的作者配置，重做时与场景一起恢复。
    pub author_after: AuthorConfig,
}

/// 撤销栈与重做栈。
#[derive(Debug, Default)]
pub struct History {
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录一条新命令：压入撤销栈并清空重做栈。
    pub fn record(&mut self, entry: HistoryEntry) {
        self.undo.push(entry);
        self.redo.clear();
    }

    /// 取出最近一条可撤销记录。
    pub fn take_undo(&mut self) -> Option<HistoryEntry> {
        self.undo.pop()
    }

    /// 撤销后把记录放回重做栈。
    pub fn push_redo(&mut self, entry: HistoryEntry) {
        self.redo.push(entry);
    }

    /// 取出最近一条可重做记录。
    pub fn take_redo(&mut self) -> Option<HistoryEntry> {
        self.redo.pop()
    }

    /// 重做后把记录放回撤销栈。
    pub fn push_undo(&mut self, entry: HistoryEntry) {
        self.undo.push(entry);
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// 撤销栈里各条记录的标签，从旧到新。
    pub fn labels(&self) -> Vec<String> {
        self.undo.iter().map(|entry| entry.label.clone()).collect()
    }
}
