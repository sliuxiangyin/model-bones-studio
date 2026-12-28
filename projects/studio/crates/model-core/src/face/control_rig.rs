//! FaceIt 1.7 drivers. Input units are template-local distances or evaluated local radians.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
pub struct Bone {
    pub parent: Option<String>,
    pub rest: [f32; 16],
    pub limits: Option<[[f32; 3]; 2]>,
}
#[derive(Deserialize)]
struct Driver {
    bone: String,
    axis: usize,
    sign: i8,
    split: bool,
    rotation: bool,
}
#[derive(Deserialize)]
pub struct ControlRig {
    version: u8,
    pub bones: BTreeMap<String, Bone>,
    drivers: BTreeMap<String, Driver>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Controls {
    local: BTreeMap<String, [f32; 3]>,
    gains: BTreeMap<String, f32>,
    sliders: BTreeMap<String, f32>,
    extra: BTreeMap<String, f32>,
    // Master travel / each eye's fitted distance. Legacy clips use unit travel.
    gaze_scale: Option<[f32; 2]>,
    /// Keyed target switches override the live configuration during playback.
    pub target_mask: Option<std::collections::BTreeSet<String>>,
}
#[path = "control_config.rs"]
mod config;
#[path = "control_template.rs"]
mod template;
pub use config::{RigConfig, SliderDef};
#[path = "control_clip.rs"]
mod clip;
pub use clip::ControlClip;
#[derive(Debug, Clone, PartialEq)]
pub struct CustomSlider {
    pub frame: u32,
    pub start: Controls,
    pub target: Controls,
    pub amount: f32,
}
#[path = "control_layout.rs"]
mod layout;
pub use layout::{ControlHandle, ControlLayout, ControlSpace};

// Normalized local X (vertical) and Y (horizontal), before eye-specific offsets.
const LOOK: &str = "c_LookAt2D_slider2d";
impl Controls {
    pub fn gain(&self, name: &str) -> f32 {
        self.gains.get(name).copied().unwrap_or(1.)
    }
    pub fn gaze_pad(&self) -> [f32; 2] {
        let [x, y, _] = self.local.get(LOOK).copied().unwrap_or_default();
        [(1. + y) * 0.5, (1. - x) * 0.5]
    }
    pub fn set_gaze_pad(&mut self, [u, v]: [f32; 2]) -> Result<()> {
        ensure!(
            self.sliders.is_empty() && [u, v].iter().all(|a| (0.0..=1.).contains(a)),
            "双眼输入无效"
        );
        self.local
            .insert(LOOK.into(), [1. - 2. * v, 2. * u - 1., 0.]);
        Ok(())
    }
}
#[path = "control_gaze.rs"]
mod gaze;
#[path = "control_mirror.rs"]
mod mirror;
const FORCE: &str = "c_forceMouthClose_slider";
impl ControlRig {
    pub fn embedded() -> Result<&'static Self> {
        static RIG: OnceLock<Result<ControlRig, String>> = OnceLock::new();
        RIG.get_or_init(|| Self::load().map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
    fn load() -> Result<Self> {
        let mut rig: Self = serde_json::from_slice(include_bytes!(
            "../../../../../../assets/faceit/control_rig_17.json"
        ))?;
        ensure!(
            rig.version == 17 && rig.bones.len() == 66 && rig.drivers.len() == 52,
            "控制模板不匹配"
        );
        layout::generate_sliders(&mut rig)?;
        for b in rig.bones.values() {
            ensure!(
                b.rest.iter().all(|v| v.is_finite())
                    && b.parent.as_ref().is_none_or(|p| rig.bones.contains_key(p)),
                "无效控制骨"
            );
        }
        for (name, d) in &rig.drivers {
            ensure!(d.axis < 3 && matches!(d.sign, -1 | 1), "无效控制轴 {name}");
            let end = rig.endpoint(d)?;
            ensure!(
                end.is_finite() && end * f32::from(d.sign) > 0.,
                "无效控制范围 {name}"
            );
        }
        ensure!(rig.force_max()? > 0., "闭嘴控制范围无效");
        Ok(rig)
    }
    fn force_max(&self) -> Result<f32> {
        Ok(self
            .bones
            .get(FORCE)
            .and_then(|b| b.limits)
            .context("缺少自动闭嘴限位")?[1][1])
    }
    fn endpoint(&self, d: &Driver) -> Result<f32> {
        let bone = self
            .bones
            .get(&d.bone)
            .with_context(|| format!("缺少控制骨 {}", d.bone))?;
        if d.rotation {
            return Ok(f32::from(d.sign));
        }
        Ok(bone.limits.context("缺少控制限位")?[usize::from(d.sign > 0)][d.axis])
    }
    fn driver(&self, name: &str) -> Result<&Driver> {
        self.drivers
            .get(name)
            .with_context(|| format!("未知表情 {name}"))
    }
    /// Only a second driver on the same physical axis can take over a captured drag.
    pub fn opposite_axis(&self, c: &Controls, name: &str) -> Option<&str> {
        if c.sliders.contains_key(name) {
            return None;
        }
        let d = self.drivers.get(name)?;
        self.drivers.iter().find_map(|(n, other)| {
            (d.bone == other.bone && d.axis == other.axis && d.sign == -other.sign)
                .then_some(n.as_str())
        })
    }
    pub fn minimum(&self, c: &Controls, name: &str) -> f32 {
        if !c.sliders.contains_key(name) && layout::FULL_RANGE.contains(&name) {
            -1.
        } else {
            0.
        }
    }
    pub fn set_fraction(&self, c: &mut Controls, name: &str, t: f32) -> Result<()> {
        ensure!((0.0..=1.0).contains(&t), "滑块位置超出范围");
        let lo = self.minimum(c, name);
        self.set(c, name, lo + (1. - lo) * t)
    }
    /// The two directions of a shared control replace one another.
    pub fn set(&self, c: &mut Controls, name: &str, value: f32) -> Result<()> {
        ensure!(
            (self.minimum(c, name)..=1.0).contains(&value),
            "控制量超出范围 {name}"
        );
        if let Some(v) = c.sliders.get_mut(name) {
            *v = value;
            return Ok(());
        }
        let d = self.driver(name)?;
        c.local.entry(d.bone.clone()).or_default()[d.axis] = self.endpoint(d)? * value;
        Ok(())
    }
    pub fn set_gain(&self, c: &mut Controls, name: &str, gain: f32) -> Result<()> {
        self.driver(name)?;
        ensure!(gain.is_finite() && gain >= 0., "无效驱动倍率");
        c.gains.insert(name.to_owned(), gain);
        Ok(())
    }
    pub fn set_auto_close(&self, c: &mut Controls, value: f32) -> Result<()> {
        ensure!((0.0..=1.0).contains(&value), "自动闭嘴超出范围");
        c.local.entry(FORCE.to_owned()).or_default()[1] = value * self.force_max()?;
        Ok(())
    }
    pub fn auto_close(&self, c: &Controls) -> Result<f32> {
        Ok(c.local.get(FORCE).map_or(0., |v| v[1]) / self.force_max()?)
    }
    pub fn amount(&self, c: &Controls, name: &str) -> Result<f32> {
        if let Some(v) = c.sliders.get(name) {
            return Ok(*v);
        }
        let d = self.driver(name)?;
        let v = c.local.get(&d.bone).map_or(0., |a| a[d.axis]) / self.endpoint(d)?;
        Ok(if d.split { v.max(0.) } else { v })
    }
    pub fn weight(&self, c: &Controls, name: &str) -> Result<f32> {
        let value = self.standard_weight(c, name)? + c.extra.get(name).copied().unwrap_or_default();
        ensure!(value.is_finite(), "控制器输出溢出");
        Ok(value)
    }
    fn standard_weight(&self, c: &Controls, name: &str) -> Result<f32> {
        let mut v = self.amount(c, name)?;
        let gain = c.gain(name);
        if c.sliders.contains_key(name) {
            return Ok(v);
        }
        let d = self.driver(name)?;
        if d.rotation {
            let angles = self.eye_rotation(c, &d.bone)?;
            v = (angles[d.axis] * f32::from(d.sign)).clamp(0., gain);
        }
        if name == "mouthClose" {
            let t = self.auto_close(c)?;
            v = v * (1. - t) + self.weight(c, "jawOpen")? * t * t;
        }
        ensure!((v * gain).is_finite(), "驱动结果溢出 {name}");
        Ok(v * gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires FaceIt driver formula probe"]
    fn original_control_formulas() -> Result<()> {
        let rig = ControlRig::embedded()?;
        let bytes = std::fs::read(std::env::var("FACEIT_CONTROL_SAMPLE")?)?;
        type Sample = (f32, f32, f32, BTreeMap<String, f32>);
        let samples: Vec<Sample> = serde_json::from_slice(&bytes)?;
        assert_eq!(samples.len(), 24);
        let mut peak = 0f32;
        for (x, gain, force, expected) in samples {
            assert_eq!(expected.len(), 52);
            let mut c = Controls::default();
            for (name, d) in &rig.drivers {
                c.local.entry(d.bone.clone()).or_default()[d.axis] = x;
                rig.set_gain(&mut c, name, gain)?;
            }
            c.local.entry(FORCE.into()).or_default()[1] = force;
            for (name, v) in expected {
                let error = (rig.weight(&c, &name)? - v).abs();
                assert!(
                    error <= 1e-5,
                    "{name} x={x} gain={gain} force={force} error={error}"
                );
                peak = peak.max(error);
            }
        }
        eprintln!("1248 control samples peak {peak}");
        Ok(())
    }
    #[test]
    fn all_endpoints_and_shared_axes() -> Result<()> {
        let rig = ControlRig::embedded()?;
        for name in rig.drivers.keys() {
            let mut c = Controls::default();
            rig.set(&mut c, name, 1.)?;
            for other in rig.drivers.keys() {
                assert_eq!(
                    rig.weight(&c, other)?,
                    if name == other { 1. } else { 0. },
                    "{name} -> {other}"
                );
            }
        }
        let mut c = Controls::default();
        rig.set(&mut c, "eyeBlinkLeft", 1.)?;
        rig.set(&mut c, "eyeWideLeft", 0.5)?;
        assert_eq!(rig.weight(&c, "eyeBlinkLeft")?, 0.);
        assert_eq!(c.local["c_eyelid_upper.L"][1], -0.75);
        assert!(rig.set(&mut c, "jawOpen", f32::NAN).is_err());
        Ok(())
    }
    #[test]
    fn mouth_and_eye_expressions() -> Result<()> {
        let rig = ControlRig::embedded()?;
        let mut c = Controls::default();
        rig.set(&mut c, "jawOpen", 0.5)?;
        rig.set_gain(&mut c, "jawOpen", 1.5)?;
        rig.set(&mut c, "mouthClose", 0.25)?;
        rig.set_auto_close(&mut c, 0.5)?;
        assert_eq!(rig.weight(&c, "mouthClose")?, 0.3125);
        rig.set(&mut c, "eyeLookInRight", 1.)?;
        rig.set_gain(&mut c, "eyeLookInRight", 0.5)?;
        assert_eq!(rig.weight(&c, "eyeLookInRight")?, 0.25);
        Ok(())
    }
}
