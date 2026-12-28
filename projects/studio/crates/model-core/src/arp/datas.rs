//! Auto-Rig Pro 3.78.46 身体数据表（源 `auto_rig_datas.py`，剔除全部头部/面部表后的 109 项）。
//!
//! JSON 由 `tools/arp_reference.py -- datas` 在后台 Blender 5.2.3 中从原版模块直接导出，
//! 不手抄；本模块只做只读解析与原版键名的访问。

use serde_json::Value;
use std::sync::OnceLock;

const SOURCE: &[u8] = include_bytes!("../../../../../../assets/arp/body_datas.json");

/// 头部/面部表名片段；这些表不得出现在身体数据里。
pub const FACIAL_TABLE_MARKERS: [&str; 12] = [
    "facial", "mouth", "cheek", "chin", "nose", "teeth", "tongue", "eye", "eyelid", "eyebrow",
    "skull", "ear",
];

pub struct BodyDatas {
    root: Value,
}

static INSTANCE: OnceLock<BodyDatas> = OnceLock::new();

impl BodyDatas {
    pub fn get() -> &'static Self {
        INSTANCE.get_or_init(|| {
            let root: Value = serde_json::from_slice(SOURCE).expect("ARP 身体数据表 JSON 解析失败");
            Self { root }
        })
    }

    pub fn source(&self) -> &str {
        self.root["source"].as_str().unwrap_or_default()
    }

    pub fn source_sha256(&self) -> &str {
        self.root["source_sha256"].as_str().unwrap_or_default()
    }

    pub fn table(&self, name: &str) -> Option<&Value> {
        self.root.get("tables")?.get(name)
    }

    pub fn table_names(&self) -> Vec<&str> {
        self.root["tables"]
            .as_object()
            .map(|tables| tables.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }

    /// 字符串数组表，例如 `spine_ref_list`、`arm_ref_list`。
    pub fn string_list(&self, name: &str) -> Option<Vec<&str>> {
        let items = self.table(name)?.as_array()?;
        items.iter().map(Value::as_str).collect()
    }

    /// 字符串字典表，例如 `heads_dict`、`neck_bones_dict`。
    pub fn string_map(&self, name: &str) -> Option<Vec<(&str, &str)>> {
        let map = self.table(name)?.as_object()?;
        map.iter()
            .map(|(k, v)| Some((k.as_str(), v.as_str()?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_tables_exclude_every_facial_key() {
        let datas = BodyDatas::get();
        let names = datas.table_names();
        assert_eq!(names.len(), 109);
        for name in &names {
            let lower = name.to_ascii_lowercase();
            for marker in FACIAL_TABLE_MARKERS {
                assert!(
                    !lower.contains(marker),
                    "身体数据表不应包含头部/面部表 {name}（命中 {marker}）"
                );
            }
        }
        assert!(datas.table("facial_markers").is_none());
        assert!(datas.table("skulls_dict").is_none());
    }

    #[test]
    fn head_tables_keep_only_the_body_head_bone() {
        let datas = BodyDatas::get();
        assert_eq!(datas.string_list("head_deform"), Some(vec!["head.x"]));
        assert_eq!(datas.string_list("head_control"), Some(vec!["c_head.x"]));
        assert_eq!(
            datas.string_list("head_bones"),
            Some(vec!["head.x", "c_head.x", "head_scale_fix.x", "c_p_head.x"])
        );
    }

    #[test]
    fn body_bone_tables_match_the_source() {
        let datas = BodyDatas::get();
        assert_eq!(
            datas.string_list("spine_ref_list"),
            Some(vec!["root_ref.x", "spine_01_ref.x", "spine_02_ref.x"])
        );
        let arm = datas.string_list("arm_ref_list").expect("arm_ref_list");
        assert_eq!(arm.len(), 23);
        assert!(arm.contains(&"shoulder_ref"));
        assert!(arm.contains(&"pinky3_ref"));
        let leg = datas
            .string_list("leg_ref_bones_list")
            .expect("leg_ref_bones_list");
        assert!(leg.contains(&"thigh_ref"));
        assert!(leg.contains(&"toes_pinky1_base_ref"));
        let heads = datas.string_map("heads_dict").expect("heads_dict");
        assert!(heads.contains(&("deform", "head.x")));
        assert!(heads.contains(&("control", "c_head.x")));
    }

    #[test]
    fn source_metadata_is_pinned() {
        let datas = BodyDatas::get();
        assert!(datas.source().contains("auto_rig_datas.py"));
        assert_eq!(datas.source_sha256().len(), 64);
    }
}
