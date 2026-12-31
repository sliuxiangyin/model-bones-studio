//! 实例数据：可编辑的实例、只读快照条目与构造辅助。

use std::collections::BTreeMap;

use anyhow::Result;
use glam::Mat4;

use super::{Aabb, AssetId, InstanceId, Transform};

/// 一个场景实例：引用资产、拥有独立变换，可挂在父实例下。
///
/// `asset` 为 `None` 表示分组节点：只提供层级与变换，不引用任何资产，
/// 也不参与绘制、包围盒与资源引用计数。
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub id: InstanceId,
    /// 显示名称；默认与 ID 相同，持久化时一并保存。
    pub name: String,
    pub asset: Option<AssetId>,
    pub parent: Option<InstanceId>,
    pub transform: Transform,
    pub visible: bool,
    /// 锁定：允许查看属性，禁止变换、删除、替换等修改。
    pub locked: bool,
}

/// 快照里的一个实例：世界矩阵与包围盒已求值，渲染层只读。
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceSnapshot {
    pub id: InstanceId,
    pub name: String,
    pub asset: Option<AssetId>,
    /// 父实例；根实例为 None。
    pub parent: Option<InstanceId>,
    /// 有效可见性：自身或任一祖先隐藏时为 false，不绘制也不可拾取。
    pub visible: bool,
    /// 自身锁定标记；祖先锁定由编辑层按层级另行判断。
    pub locked: bool,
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

/// 便于测试与命令行使用的实例构造：名称默认等于 ID，默认可见且未锁定。
pub fn instance(
    id: &str,
    asset: &str,
    transform: Transform,
    parent: Option<&str>,
) -> Result<Instance> {
    Ok(Instance {
        id: InstanceId::new(id)?,
        name: id.to_string(),
        asset: Some(AssetId::new(asset)?),
        parent: parent.map(InstanceId::new).transpose()?,
        transform,
        visible: true,
        locked: false,
    })
}

/// 分组节点构造：不引用资产，只提供层级与变换。
pub fn group(id: &str, name: &str, transform: Transform, parent: Option<&str>) -> Result<Instance> {
    Ok(Instance {
        id: InstanceId::new(id)?,
        name: name.to_string(),
        asset: None,
        parent: parent.map(InstanceId::new).transpose()?,
        transform,
        visible: true,
        locked: false,
    })
}
