//! FaceIt 1.7 template interchange. Keep JSON object order because it determines slider rows.
use super::{RigConfig, SliderDef};
use anyhow::{Result, ensure};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{Error, MapAccess, Visitor},
};
use std::{collections::BTreeSet, fmt};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    target_shapes: Entries,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    target_objects: Vec<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    target_shapes: Vec<String>,
    #[serde(default)]
    custom_slider: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_slider_range: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    amplify: Option<f32>,
}
struct Entries(Vec<(String, Entry)>);
impl Serialize for Entries {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(n, e)| (n, e)))
    }
}
impl<'de> Deserialize<'de> for Entries {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Ordered;
        impl<'de> Visitor<'de> for Ordered {
            type Value = Entries;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("FaceIt target_shapes")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Entries, M::Error> {
                let mut rows = Vec::new();
                let mut seen = BTreeSet::new();
                while let Some((name, entry)) = map.next_entry::<String, Entry>()? {
                    if !seen.insert(name.to_lowercase()) {
                        return Err(M::Error::custom("模板控制器重名"));
                    }
                    rows.push((name, entry));
                }
                Ok(Entries(rows))
            }
        }
        d.deserialize_map(Ordered)
    }
}
impl RigConfig {
    /// Native Studio files replace the slider list. FaceIt applies only the named entries.
    pub fn import_template(
        &mut self,
        bytes: &[u8],
        names: &[String],
        overwrite: bool,
    ) -> Result<()> {
        let mut candidate = self.clone();
        if let Ok(legacy) = Self::decode(bytes, names) {
            candidate.sliders = legacy.sliders;
            candidate.regions = legacy.regions;
        } else {
            let data: Template = serde_json::from_slice(bytes)?;
            ensure!(
                data.target_objects.is_empty(),
                "模板含 Blender 对象绑定，请导出不含目标对象的模板"
            );
            ensure!(!data.target_shapes.0.is_empty(), "模板没有控制器");
            for (name, e) in data.target_shapes.0 {
                candidate.merge_entry(name, e, names, overwrite)?;
            }
        }
        candidate.validate(names)?;
        *self = candidate;
        Ok(())
    }
    fn merge_entry(
        &mut self,
        name: String,
        e: Entry,
        names: &[String],
        overwrite: bool,
    ) -> Result<()> {
        if e.custom_slider && !overwrite && self.sliders.iter().any(|s| s.name == name) {
            return Ok(());
        }
        let region = e.region.as_deref().unwrap_or("Other");
        let region = [
            "Eyes", "Eyelids", "Brows", "Cheeks", "Nose", "Mouth", "Tongue", "Other",
        ]
        .into_iter()
        .find(|r| r.eq_ignore_ascii_case(region))
        .ok_or_else(|| anyhow::anyhow!("无效区域 {region}"))?;
        if region == "Other" {
            self.regions.remove(&name);
        } else {
            self.regions.insert(name.clone(), region.into());
        }
        let gain = e.amplify.unwrap_or(1.);
        if !e.custom_slider {
            ensure!(
                names.iter().skip(1).any(|n| n == &name)
                    && e.target_shapes == [name.as_str()]
                    && gain == 1.
                    && e.custom_slider_range.is_none(),
                "尚不支持标准控制器重映射或非单位倍率 · {name}"
            );
            return Ok(());
        }
        let signed = match e.custom_slider_range.as_deref().unwrap_or("FULL") {
            "FULL" => true,
            "POS" => false,
            _ => anyhow::bail!("未知滑块范围 · {name}"),
        };
        let count = e.target_shapes.len();
        let links = e.target_shapes.into_iter().map(|n| (n, gain)).collect();
        let def = SliderDef {
            name,
            signed,
            links,
        };
        ensure!(def.links.len() == count, "重复的目标形态键 · {}", def.name);
        if let Some(existing) = self.sliders.iter_mut().find(|s| s.name == def.name) {
            if overwrite {
                *existing = def;
            }
        } else {
            self.sliders.push(def);
        }
        Ok(())
    }
    pub fn export_template(&self, names: &[String]) -> Result<Vec<u8>> {
        self.validate(names)?;
        let mut rows = Vec::new();
        for n in names.iter().skip(1) {
            rows.push((
                n.clone(),
                Entry {
                    target_shapes: vec![n.clone()],
                    custom_slider: false,
                    custom_slider_range: None,
                    region: Some(
                        self.regions
                            .get(n)
                            .cloned()
                            .unwrap_or_else(|| "Other".into()),
                    ),
                    amplify: Some(1.),
                },
            ));
        }
        for s in &self.sliders {
            let Some((_, gain)) = s.links.first_key_value() else {
                anyhow::bail!("缺少滑块映射");
            };
            ensure!(
                !names
                    .iter()
                    .any(|n| n.to_lowercase() == s.name.to_lowercase()),
                "与标准控制器重名 · {}",
                s.name
            );
            ensure!(
                s.links.values().all(|g| g == gain),
                "FaceIt 每个滑块只支持一个倍率 · {}",
                s.name
            );
            rows.push((
                s.name.clone(),
                Entry {
                    target_shapes: s.links.keys().cloned().collect(),
                    custom_slider: true,
                    custom_slider_range: Some(if s.signed { "FULL" } else { "POS" }.into()),
                    region: Some(
                        self.regions
                            .get(&s.name)
                            .cloned()
                            .unwrap_or_else(|| "Other".into()),
                    ),
                    amplify: Some(*gain),
                },
            ));
        }
        Ok(serde_json::to_vec_pretty(&Template {
            target_shapes: Entries(rows),
            target_objects: vec![],
        })?)
    }
}

#[test]
fn template_order_and_atomic_merge() -> Result<()> {
    let names = crate::face::expression_set::ExpressionSet::Arkit.channel_names()?;
    let bytes = br#"{"target_shapes":{"Z":{"custom_slider":true,"target_shapes":["jawOpen","mouthSmileLeft"],"region":"MOUTH","amplify":0.5},"A":{"custom_slider":true,"custom_slider_range":"POS","target_shapes":["mouthPucker"]}}}"#;
    let mut cfg = RigConfig::default();
    cfg.import_template(bytes, &names, false)?;
    assert_eq!(cfg.sliders[0].name, "Z");
    assert!(cfg.sliders[0].signed && !cfg.sliders[1].signed);
    assert_eq!(cfg.sliders[0].links["jawOpen"], 0.5);
    let saved = cfg.export_template(&names)?;
    if let Some(dir) = std::env::var_os("FACEIT_TEMPLATE_COMPARE") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::write(dir.join("studio.json"), &saved)?;
        if dir.join("faceit.json").exists() {
            let mut imported = RigConfig::default();
            imported.import_template(&std::fs::read(dir.join("faceit.json"))?, &names, true)?;
            let mut expected = cfg.clone();
            for slider in &mut expected.sliders {
                slider.links.values_mut().for_each(|g| *g = 1.);
            }
            assert_eq!(imported, expected);
        }
    }
    let mut other = RigConfig::default();
    other.import_template(&saved, &names, true)?;
    assert_eq!(cfg, other);
    other.sliders[0].signed = false;
    other.import_template(bytes, &names, false)?;
    assert!(!other.sliders[0].signed);
    other.import_template(bytes, &names, true)?;
    assert_eq!(cfg, other);
    for bad in [
        r#"{"target_shapes":{"Z":{"custom_slider":true,"target_shapes":["missing"]}}}"#,
        r#"{"target_shapes":{"A":{"target_shapes":[]},"A":{"target_shapes":[]}}}"#,
        r#"{"target_shapes":{"jawOpen":{"target_shapes":["mouthClose"]}}}"#,
    ] {
        assert!(other.import_template(bad.as_bytes(), &names, true).is_err());
        assert_eq!(cfg, other);
    }
    other.import_template(&serde_json::to_vec(&RigConfig::default())?, &names, true)?;
    assert!(other.sliders.is_empty());
    Ok(())
}
