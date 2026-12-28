//! Project definitions are independent of clip snapshots. A removed slider never invalidates old keys.
use super::{ControlRig, Controls};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SliderDef {
    pub name: String,
    pub signed: bool,
    pub links: BTreeMap<String, f32>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigConfig {
    pub version: u32,
    pub revision: u64,
    pub connected: bool,
    pub hidden: BTreeSet<String>,
    pub excluded: BTreeSet<String>,
    pub sliders: Vec<SliderDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub regions: BTreeMap<String, String>,
}
impl Default for RigConfig {
    fn default() -> Self {
        Self {
            version: 17,
            revision: 0,
            connected: true,
            hidden: Default::default(),
            excluded: Default::default(),
            sliders: vec![],
            regions: Default::default(),
        }
    }
}
impl RigConfig {
    pub fn validate(&self, names: &[String]) -> Result<()> {
        ensure!(
            self.version == 17 && self.sliders.len() <= 32,
            "模板版本错误或自定义控制器超过 32 个"
        );
        let mut keys = BTreeSet::new();
        let mut axes = BTreeSet::new();
        let rig = ControlRig::embedded()?;
        for s in &self.sliders {
            ensure!(
                !s.name.trim().is_empty()
                    && s.name.len() <= 48
                    && !s.name.chars().any(char::is_control)
                    && keys.insert(s.name.to_lowercase())
                    && !names.contains(&s.name)
                    && !s.links.is_empty(),
                "控制器名称冲突或缺少映射 · {}",
                s.name
            );
            for (n, v) in &s.links {
                ensure!(
                    names.iter().skip(1).any(|a| a == n)
                        && v.is_finite()
                        && v.abs() <= 4.
                        && *v != 0.,
                    "无效映射 {n}"
                );
                let axis = rig
                    .drivers
                    .get(n)
                    .map(|d| (d.bone.as_str(), d.axis))
                    .unwrap_or((n, 0));
                ensure!(axes.insert(axis), "共享控制轴已被使用 · {n}");
            }
        }
        Ok(())
    }
    pub fn decode(bytes: &[u8], names: &[String]) -> Result<Self> {
        let cfg: Self = serde_json::from_slice(bytes)?;
        cfg.validate(names)?;
        Ok(cfg)
    }
}
impl SliderDef {
    pub fn amount(&self, c: &Controls) -> f32 {
        self.links
            .first_key_value()
            .and_then(|(n, v)| c.extra.get(n).map(|x| x / v))
            .unwrap_or(0.)
    }
    pub fn apply(&self, c: &mut Controls, t: f32) -> Result<()> {
        ensure!((0.0..=1.).contains(&t), "控制位置无效");
        let value = if self.signed { 2. * t - 1. } else { t };
        for (n, g) in &self.links {
            c.extra.insert(n.clone(), value * g);
        }
        Ok(())
    }
}
impl Controls {
    pub fn clear_links(&mut self, s: &SliderDef) {
        for n in s.links.keys() {
            self.extra.remove(n);
        }
    }
}

#[test]
fn custom_template_animation() -> Result<()> {
    use crate::face::expression_set::ExpressionSet;
    let set = ExpressionSet::Arkit;
    let names = set.channel_names()?;
    let mut cfg = RigConfig::default();
    cfg.sliders.push(SliderDef {
        name: "组合".into(),
        signed: true,
        links: BTreeMap::from([("jawOpen".into(), 1.), ("mouthSmileLeft".into(), -0.5)]),
    });
    let mut cfg = RigConfig::decode(&serde_json::to_vec(&cfg)?, &names)?;
    let mut clip = super::ControlClip::new(set, &names)?;
    let mut c = Controls::default();
    clip.insert(1, &c)?;
    cfg.sliders[0].apply(&mut c, 1.)?;
    clip.insert(3, &c)?;
    let bytes = serde_json::to_vec(&clip)?;
    cfg.sliders[0].name = "改名".into();
    cfg.sliders.clear();
    let clip = super::ControlClip::decode(&bytes, set, &names)?;
    let mid = clip.sample(2)?;
    let rig = ControlRig::embedded()?;
    ensure!(
        (rig.weight(&mid, "mouthSmileLeft")? + 0.25).abs() < 1e-5,
        "插值错误"
    );
    clip.bake_track()?;
    ensure!(RigConfig::decode(b"{}", &names).is_err(), "损坏模板");
    Ok(())
}
