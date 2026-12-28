//! ARP Smart 标记（`*_auto` 空物体）的世界坐标集合。
//!
//! `_match_ref` 的 BODY 分支按对象名读取标记位置；这里用同名键保存世界坐标，
//! 缺失的键等价于 ARP 里 `get_object(name) is None` 走备选分支。

use glam::Vec3;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct BodyMarkers {
    points: BTreeMap<String, Vec3>,
}

impl BodyMarkers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: impl Into<String>, point: Vec3) -> &mut Self {
        self.points.insert(name.into(), point);
        self
    }

    pub fn get(&self, name: &str) -> Option<Vec3> {
        self.points.get(name).copied()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.points.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.points.keys().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_keep_world_positions_by_name() {
        let mut markers = BodyMarkers::new();
        markers.insert("ankle_loc.l_auto", Vec3::new(0.1, 0.0, 0.08));
        assert_eq!(markers.get("ankle_loc.l_auto"), Some(Vec3::new(0.1, 0.0, 0.08)));
        assert!(markers.contains("ankle_loc.l_auto"));
        assert!(!markers.contains("ankle_loc.r_auto"));
        assert_eq!(markers.len(), 1);
        assert_eq!(markers.names().collect::<Vec<_>>(), vec!["ankle_loc.l_auto"]);
    }
}
