//! 层级树行：按深度优先展开，供界面与测试共用。

use crate::scene::{AssetId, InstanceId, Scene};

/// 层级树里的一行。
#[derive(Debug, Clone, PartialEq)]
pub struct HierarchyRow {
    pub id: InstanceId,
    pub name: String,
    /// 缩进层数，根为 0。
    pub depth: usize,
    pub asset: Option<AssetId>,
    /// 有效可见性：自身或祖先隐藏时为 false。
    pub visible: bool,
    /// 自身可见标记。
    pub own_visible: bool,
    /// 有效锁定：自身或祖先锁定时为 true。
    pub locked: bool,
    /// 自身锁定标记。
    pub own_locked: bool,
    pub selected: bool,
}

/// 按 ID 排序的根节点深度优先展开；选择来自 `selected`。
pub fn rows(scene: &Scene, selected: &[InstanceId]) -> Vec<HierarchyRow> {
    let mut out = Vec::new();
    let mut roots: Vec<InstanceId> = scene
        .instances()
        .filter(|instance| instance.parent.is_none())
        .map(|instance| instance.id.clone())
        .collect();
    roots.sort();
    for root in roots {
        push_row(scene, selected, &root, 0, &mut out);
    }
    out
}

fn push_row(
    scene: &Scene,
    selected: &[InstanceId],
    id: &InstanceId,
    depth: usize,
    out: &mut Vec<HierarchyRow>,
) {
    let Some(instance) = scene.instance(id) else {
        return;
    };
    out.push(HierarchyRow {
        id: id.clone(),
        name: instance.name.clone(),
        depth,
        asset: instance.asset.clone(),
        visible: scene.effective_visible(id),
        own_visible: instance.visible,
        locked: scene.effective_locked(id),
        own_locked: instance.locked,
        selected: selected.contains(id),
    });
    let mut children = scene.children(id);
    children.sort();
    for child in children {
        push_row(scene, selected, &child, depth + 1, out);
    }
}
