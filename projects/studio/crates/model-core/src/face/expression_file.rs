//! FaceIt .face interchange. Order assigns the expression frame. Never execute RNA paths.
use anyhow::{Context, Result, ensure};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{MapAccess, Visitor},
};
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
};

type Extra = BTreeMap<String, serde_json::Value>;
pub type Channels = BTreeMap<u32, Vec<[f64; 2]>>;

#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub struct Expression {
    pub mirror_name: String,
    pub side: String,
    pub procedural: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub struct ExpressionFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_type: Option<String>,
    pub action_scale: [f64; 3],
    pub eye_dimensions: [f64; 2],
    #[serde(deserialize_with = "ordered", serialize_with = "write_ordered")]
    expressions: Vec<(String, Expression)>,
    pub rest_pose: BTreeMap<String, [f64; 3]>,
    pub action: BTreeMap<String, Channels>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn ordered<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<(String, Expression)>, D::Error> {
    struct Entries;
    impl<'de> Visitor<'de> for Entries {
        type Value = Vec<(String, Expression)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("FaceIt expressions object")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut entries = Vec::new();
            let mut names = HashSet::new();
            while let Some((name, expr)) = map.next_entry::<String, Expression>()? {
                if name.trim().is_empty() || !names.insert(name.clone()) {
                    return Err(serde::de::Error::custom(format!(
                        "表情名重复或为空 {name:?}"
                    )));
                }
                entries.push((name, expr));
            }
            Ok(entries)
        }
    }
    input.deserialize_map(Entries)
}

fn write_ordered<S: Serializer>(
    entries: &[(String, Expression)],
    out: S,
) -> Result<S::Ok, S::Error> {
    out.collect_map(entries.iter().map(|(key, value)| (key, value)))
}

impl ExpressionFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let file: Self = serde_json::from_slice(bytes).context("FaceIt .face 解析失败")?;
        ensure!(!file.expressions.is_empty(), "缺少表情");
        for (path, channels) in &file.action {
            ensure!(!path.trim().is_empty(), "空动作路径");
            for (axis, keys) in channels {
                // Several shipped mouth_lock channels repeat keys. Preserve them verbatim.
                ensure!(
                    keys.windows(2).all(|pair| pair[0][0] <= pair[1][0]),
                    "关键帧逆序 {path}[{axis}]"
                );
            }
        }
        Ok(file)
    }

    pub fn timeline(&self) -> impl ExactSizeIterator<Item = (usize, &str, &Expression)> {
        self.expressions
            .iter()
            .enumerate()
            .map(|(index, (name, expr))| ((index + 1) * 10, name.as_str(), expr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(bytes: &[u8], count: usize) -> Result<()> {
        let file = ExpressionFile::parse(bytes)?;
        assert_eq!(file.timeline().len(), count);
        if count == 52 {
            assert_eq!(
                file.timeline()
                    .find(|(_, name, _)| *name == "jawOpen")
                    .unwrap()
                    .0,
                180
            );
        }
        let encoded = serde_json::to_vec(&file)?;
        let again = ExpressionFile::parse(&encoded)?;
        assert_eq!(file.expressions, again.expressions);
        assert_eq!(
            file.action.keys().collect::<Vec<_>>(),
            again.action.keys().collect::<Vec<_>>()
        );
        for (path, channels) in file.action {
            for (axis, keys) in channels {
                let other = &again.action[&path][&axis];
                assert_eq!(keys.len(), other.len());
                for ([frame, value], key) in keys.iter().zip(other) {
                    assert_eq!(*frame, key[0]);
                    assert!((value - key[1]).abs() <= 1e-12 * value.abs().max(1.));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn classic_arkit_order() -> Result<()> {
        check(
            include_bytes!("../../../../../../assets/faceit/arkit_expressions.face"),
            52,
        )
    }

    #[test]
    fn reject_duplicate_names() {
        let entry = r#""same":{"side":"N","mirror_name":"","procedural":"NONE"}"#;
        let json = format!(
            r#"{{"action_scale":[1,1,1],"eye_dimensions":[1,1],"expressions":{{{entry},{entry}}},"rest_pose":{{}},"action":{{}}}}"#
        );
        assert!(
            format!("{:#}", ExpressionFile::parse(json.as_bytes()).unwrap_err()).contains("重复")
        );
    }

    #[test]
    #[ignore = "requires local FaceIt expression resources"]
    fn original_presets() -> Result<()> {
        let root = std::path::PathBuf::from(
            std::env::var_os("FACEIT_EXPRESSION_DIR").context("FACEIT_EXPRESSION_DIR")?,
        );
        for dir in [root.clone(), root.join("new_rigify_rig")] {
            for (name, count) in [
                ("arkit", 52),
                ("a2f_46", 46),
                ("phoneme", 21),
                ("tongue", 11),
            ] {
                let path = dir.join(format!("{name}_expressions.face"));
                check(&std::fs::read(&path)?, count).with_context(|| path.display().to_string())?;
            }
        }
        Ok(())
    }
}
