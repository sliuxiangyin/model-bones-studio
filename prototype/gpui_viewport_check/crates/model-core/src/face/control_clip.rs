//! Editable controls plus baked shape-key tracks. Never deserialize raw local transforms into the renderer.
use super::{ControlRig, Controls};
use crate::face::expression_set::ExpressionSet;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[path = "control_tracks.rs"]
mod tracks;

#[derive(Clone, Serialize, Deserialize)]
struct Key {
    amounts: Vec<f32>,
    auto_close: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gaze: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look_at: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    eyes: Option<[[f32; 3]; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gaze_scale: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    gains: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    extra: BTreeMap<String, f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_mask: Option<std::collections::BTreeSet<String>>,
    weights: Vec<f32>,
}
#[derive(Serialize, Deserialize)]
pub struct ControlClip {
    version: u32,
    set: ExpressionSet,
    names: Vec<String>,
    keys: BTreeMap<u32, Key>,
}
impl Controls {
    /// Interpolate local channels instead of incompatible positive and negative shape keys.
    pub fn blend(&self, to: &Self, t: f32) -> Result<Self> {
        ensure!(
            (0.0..=1.).contains(&t) && self.sliders.keys().eq(to.sliders.keys()),
            "控制器通道不兼容"
        );
        let mut out = self.clone();
        if self.gaze_scale != to.gaze_scale {
            let a = self.gaze_scale.unwrap_or([1.; 2]);
            let b = to.gaze_scale.unwrap_or([1.; 2]);
            out.gaze_scale = Some(std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t));
        }
        for name in self.local.keys().chain(to.local.keys()) {
            let a = self.local.get(name).copied().unwrap_or_default();
            let b = to.local.get(name).copied().unwrap_or_default();
            out.local.insert(
                name.clone(),
                std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t),
            );
        }
        for n in self.extra.keys().chain(to.extra.keys()) {
            out.extra.insert(
                n.clone(),
                self.extra.get(n).copied().unwrap_or_default() * (1. - t)
                    + to.extra.get(n).copied().unwrap_or_default() * t,
            );
        }
        for n in self.gains.keys().chain(to.gains.keys()) {
            let a = self.gains.get(n).copied().unwrap_or(1.);
            let b = to.gains.get(n).copied().unwrap_or(1.);
            out.gains.insert(n.clone(), a * (1. - t) + b * t);
        }
        for (n, v) in &mut out.sliders {
            *v = *v * (1. - t) + to.sliders[n] * t;
        }
        Ok(out)
    }
    pub fn pad(&self, label: &str) -> Option<([f32; 2], &'static str)> {
        let rig = ControlRig::embedded().ok()?;
        let [left, right, up, down] = Self::pad_names(label)?;
        let v = |s: &str| rig.amount(self, s).ok();
        let x = (1. + v(left)? - v(right)?) * 0.5;
        let y = if up.is_empty() {
            v(down)?
        } else {
            (1. + v(down)? - v(up)?) * 0.5
        };
        Some((
            [x, y],
            if up.is_empty() {
                "下颌 · 横移 / 张嘴"
            } else {
                "眼神 · 水平 / 垂直"
            },
        ))
    }
    fn pad_names(label: &str) -> Option<[&'static str; 4]> {
        if label.starts_with("eyeLook") {
            Some(if label.ends_with("Left") {
                [
                    "eyeLookOutLeft",
                    "eyeLookInLeft",
                    "eyeLookUpLeft",
                    "eyeLookDownLeft",
                ]
            } else {
                [
                    "eyeLookInRight",
                    "eyeLookOutRight",
                    "eyeLookUpRight",
                    "eyeLookDownRight",
                ]
            })
        } else if label.starts_with("jaw") {
            Some(["jawLeft", "jawRight", "", "jawOpen"])
        } else {
            None
        }
    }
    pub fn set_pad(&mut self, label: &str, [x, y]: [f32; 2]) -> Result<()> {
        ensure!(
            [x, y].iter().all(|n| (0.0..=1.).contains(n)),
            "无效二维输入"
        );
        let rig = ControlRig::embedded()?;
        let [left, right, up, down] = Self::pad_names(label).context("未配置二维轴")?;
        rig.set(
            self,
            if x >= 0.5 { left } else { right },
            (2. * x - 1.).abs(),
        )?;
        if up.is_empty() {
            rig.set(self, down, y)
        } else {
            rig.set(self, if y >= 0.5 { down } else { up }, (2. * y - 1.).abs())
        }
    }
    pub fn for_set(set: ExpressionSet, names: &[String]) -> Self {
        let mut c = Self::default();
        if set != ExpressionSet::Arkit {
            c.sliders = names.iter().skip(1).map(|s| (s.clone(), 0.)).collect();
        }
        c
    }
}
impl ControlClip {
    pub fn new(set: ExpressionSet, names: &[String]) -> Result<Self> {
        ensure!(
            names.first().is_some_and(|s| s == "neutral")
                && set
                    .file()?
                    .timeline()
                    .map(|(_, name, _)| name)
                    .eq(names.iter().skip(1).map(String::as_str)),
            "动作集通道不匹配"
        );
        Ok(Self {
            version: 1,
            set,
            names: names.to_vec(),
            keys: BTreeMap::new(),
        })
    }
    pub fn decode(bytes: &[u8], set: ExpressionSet, names: &[String]) -> Result<Self> {
        Self::new(set, names)?;
        let clip: Self = serde_json::from_slice(bytes)?;
        ensure!(
            clip.version == 1 && clip.set == set && clip.names == names,
            "表情文件版本或通道不匹配"
        );
        for key in clip.keys.values() {
            clip.restore(key)?;
        }
        Ok(clip)
    }
    pub fn insert(&mut self, frame: u32, c: &Controls) -> Result<()> {
        let rig = ControlRig::embedded()?;
        let channels = &self.names[1..];
        let key = Key {
            amounts: channels
                .iter()
                .map(|n| rig.amount(c, n))
                .collect::<Result<_>>()?,
            auto_close: rig.auto_close(c)?,
            look_at: (c.look_at() != [0.; 4]).then(|| c.look_at()),
            gaze: c.local.get(super::LOOK).map(|a| [a[0], a[1]]),
            eyes: (c.eye_offsets() != [[0.; 3]; 2]).then(|| c.eye_offsets()),
            gaze_scale: c.gaze_scale,
            target_mask: c.target_mask.clone(),
            extra: c.extra.clone(),
            gains: c.gains.clone(),
            weights: channels
                .iter()
                .map(|n| rig.weight(c, n))
                .collect::<Result<_>>()?,
        };
        self.restore(&key)?;
        self.keys.insert(frame, key);
        Ok(())
    }
    fn from_amounts(&self, values: &[f32], force: f32) -> Result<Controls> {
        ensure!(values.len() + 1 == self.names.len(), "表情通道数不匹配");
        let rig = ControlRig::embedded()?;
        let mut c = Controls::for_set(self.set, &self.names);
        rig.set_auto_close(&mut c, force)?;
        for (n, &v) in self.names[1..].iter().zip(values) {
            if v != 0. {
                rig.set(&mut c, n, v)?;
            }
        }
        for (n, &v) in self.names[1..].iter().zip(values) {
            ensure!((rig.amount(&c, n)? - v).abs() <= 1e-5, "共享轴方向冲突 {n}");
        }
        Ok(c)
    }
    fn restore(&self, k: &Key) -> Result<Controls> {
        let mut c = self.from_amounts(&k.amounts, k.auto_close)?;
        ensure!(
            k.extra
                .iter()
                .all(|(n, v)| self.names[1..].contains(n) && v.abs() <= 4.),
            "自定义通道无效"
        );
        c.target_mask = k.target_mask.clone();
        c.extra = k.extra.clone();
        if let Some(scale) = k.gaze_scale {
            ensure!(
                self.set == ExpressionSet::Arkit && scale.iter().all(|v| v.is_finite() && *v > 0.),
                "眼神空间无效"
            );
            c.gaze_scale = Some(scale);
        }
        if let Some([l, r]) = k.eyes {
            c.set_eye_offset(false, l)?;
            c.set_eye_offset(true, r)?;
        }
        if let Some(target) = k.look_at {
            c.set_look_at(target)?;
        }
        if let Some([x, y]) = k.gaze {
            ensure!(
                self.set == ExpressionSet::Arkit && x.abs() <= 1. && y.abs() <= 1.,
                "双眼主控越界"
            );
            c.local.insert(super::LOOK.into(), [x, y, 0.]);
        }
        let rig = ControlRig::embedded()?;
        ensure!(
            self.set == ExpressionSet::Arkit || k.gains.is_empty(),
            "当前动作集不支持驱动倍率"
        );
        for (name, &gain) in &k.gains {
            rig.set_gain(&mut c, name, gain)?;
        }
        ensure!(k.weights.len() == k.amounts.len(), "缺少烘焙轨道");
        for (n, &v) in self.names[1..].iter().zip(&k.weights) {
            ensure!(
                (rig.weight(&c, n)? - v).abs() <= 1e-5,
                "烘焙权重与控制量不匹配 {n}"
            );
        }
        Ok(c)
    }
    pub fn mirrored(&self) -> Result<Self> {
        ensure!(self.set == ExpressionSet::Arkit, "仅支持 ARKit 轨道镜像");
        self.bounds()?;
        let mut copy = Self::new(self.set, &self.names)?;
        for (&frame, key) in &self.keys {
            copy.insert(frame, &self.restore(key)?.mirrored()?)?;
        }
        Ok(copy)
    }
    pub fn bounds(&self) -> Result<(u32, u32)> {
        Ok((
            *self.keys.keys().next().context("请先保存关键帧")?,
            *self.keys.keys().next_back().context("没有结束帧")?,
        ))
    }
    pub fn sample(&self, frame: u32) -> Result<Controls> {
        let (&a, first) = self
            .keys
            .range(..=frame)
            .next_back()
            .context("前方没有关键帧")?;
        if a == frame {
            return self.restore(first);
        }
        let (&b, last) = self.keys.range(frame..).next().context("后方没有关键帧")?;
        self.restore(first)?
            .blend(&self.restore(last)?, (frame - a) as f32 / (b - a) as f32)
    }
    pub fn read(&self, frame: u32, inverse: bool) -> Result<Controls> {
        let k = self.keys.get(&frame).context("当前帧没有保存的表情")?;
        if inverse {
            let mut c = self.from_amounts(&k.weights, 0.)?;
            c.target_mask = k.target_mask.clone();
            Ok(c)
        } else {
            self.restore(k)
        }
    }
    pub fn adjacent(&self, frame: u32, forward: bool) -> Result<u32> {
        use std::ops::Bound::{Excluded, Unbounded};
        let item = if forward {
            self.keys.range((Excluded(frame), Unbounded)).next()
        } else {
            self.keys.range(..frame).next_back()
        };
        Ok(*item.context("该方向没有关键帧")?.0)
    }
    pub fn relocate(&mut self, source: u32, destination: u32, copy: bool) -> Result<()> {
        ensure!(
            !self.keys.contains_key(&destination),
            "第 {destination} 帧已有关键帧，未覆盖"
        );
        let key = if copy {
            self.keys.get(&source).cloned()
        } else {
            self.keys.remove(&source)
        }
        .context("当前帧没有关键帧")?;
        self.keys.insert(destination, key);
        Ok(())
    }
    pub fn erase(&mut self, frame: u32) -> bool {
        self.keys.remove(&frame).is_some()
    }
}
#[test]
fn gaze_master_roundtrip() -> Result<()> {
    let set = ExpressionSet::Arkit;
    let names: Vec<String> = std::iter::once("neutral".into())
        .chain(set.file()?.timeline().map(|(_, n, _)| n.to_owned()))
        .collect();
    let mut clip = ControlClip::new(set, &names)?;
    let mut c = Controls::default();
    let rig = ControlRig::embedded()?;
    clip.insert(1, &c)?;
    c.set_gaze_pad([0.75, 0.125])?;
    c.set_pad("eyeLookInLeft", [0.125, 0.25])?;
    clip.insert(17, &c)?;
    let saved = ControlClip::decode(&serde_json::to_vec(&clip)?, set, &names)?;
    assert_eq!(saved.bounds()?, (1, 17));
    c.set_look_at([0.5, -0.25, 0.125, 1.])?;
    clip.insert(33, &c)?;
    let tracked = ControlClip::decode(&serde_json::to_vec(&clip)?, set, &names)?;
    assert_eq!(tracked.sample(25)?.look_at(), [0.25, -0.125, 0.0625, 0.5]);
    let inverse = ControlClip::inverse_track(&tracked.bake_track()?, set, &names)?;
    for frame in 17..=33 {
        for n in names.iter().filter(|n| n.starts_with("eyeLook")) {
            assert!(
                (rig.weight(&tracked.sample(frame)?, n)?
                    - rig.weight(&inverse.sample(frame)?, n)?)
                .abs()
                    <= 1e-5
            );
        }
    }
    assert_eq!(saved.sample(17)?.gaze_pad(), [0.75, 0.125]);
    assert_eq!(saved.sample(9)?.gaze_pad(), [0.625, 0.3125]);
    for (name, w) in [
        ("eyeLookUpLeft", 1.),
        ("eyeLookInLeft", 0.25),
        ("eyeLookOutLeft", 0.),
        ("eyeLookInRight", 0.5),
        ("eyeLookUpRight", 0.75),
    ] {
        assert_eq!(rig.weight(&saved.sample(17)?, name)?, w);
        assert_eq!(rig.weight(&saved.read(17, true)?, name)?, w);
    }
    Ok(())
}
#[test]
fn control_track_roundtrip() -> Result<()> {
    for set in ExpressionSet::ALL {
        let names: Vec<String> = std::iter::once("neutral".into())
            .chain(set.file()?.timeline().map(|(_, n, _)| n.to_owned()))
            .collect();
        let mut clip = ControlClip::new(set, &names)?;
        let rig = ControlRig::embedded()?;
        let mut c = Controls::for_set(set, &names);
        rig.set(&mut c, &names[1], 0.625)?;
        if set == ExpressionSet::Arkit {
            rig.set(&mut c, "jawOpen", 0.75)?;
            rig.set_auto_close(&mut c, 0.5)?;
        }
        clip.insert(17, &c)?;
        let mut saved = ControlClip::decode(&serde_json::to_vec(&clip)?, set, &names)?;
        for inverse in [true, false] {
            let out = saved.read(17, inverse)?;
            for n in &names[1..] {
                assert!((rig.weight(&out, n)? - rig.weight(&c, n)?).abs() < 1e-5);
            }
        }
        if set == ExpressionSet::Arkit {
            let mut bad = vec![0.; 52];
            bad[0] = 1.;
            bad[6] = 1.;
            assert!(saved.from_amounts(&bad, 0.).is_err());
        }
        let zero = Controls::for_set(set, &names);
        saved.insert(1, &zero)?;
        assert!((rig.amount(&saved.sample(9)?, &names[1])? - 0.3125).abs() < 1e-5);
        if set == ExpressionSet::Arkit {
            for label in ["jawOpen", "eyeLookUpRight", "eyeLookInLeft"] {
                c.set_pad(label, [0.75, 0.25])?;
                assert_eq!(c.pad(label).unwrap().0, [0.75, 0.25]);
            }
        }
        assert!(saved.relocate(17, 1, false).is_err());
        saved.relocate(17, 18, true)?;
        saved.relocate(18, 19, false)?;
        assert_eq!(saved.adjacent(17, true)?, 19);
        assert_eq!(saved.adjacent(19, false)?, 17);
        assert_eq!(saved.read(17, false)?, saved.read(19, false)?);
        assert!(saved.read(18, false).is_err());
        assert!(saved.adjacent(u32::MAX, true).is_err());
        assert!(saved.adjacent(0, false).is_err());
        assert!(saved.erase(17));
        assert!(saved.read(17, false).is_err());
    }
    Ok(())
}
