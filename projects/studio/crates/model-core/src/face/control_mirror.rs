//! Reflect editable ARKit inputs before running the shared-axis drivers.
use super::{ControlRig, Controls, LOOK};
use anyhow::{Result, ensure};
fn opposite(name: &str) -> String {
    if let Some(base) = name.strip_suffix("Left") {
        format!("{base}Right")
    } else if let Some(base) = name.strip_suffix("Right") {
        format!("{base}Left")
    } else {
        name.to_owned()
    }
}
impl Controls {
    pub fn mirrored(&self) -> Result<Self> {
        ensure!(self.sliders.is_empty(), "仅支持 ARKit 控制通道镜像");
        let rig = ControlRig::embedded()?;
        let mut out = Self {
            target_mask: self.target_mask.clone(),
            ..Default::default()
        };
        out.gaze_scale = self.gaze_scale.map(|[l, r]| [r, l]);
        out.extra = self.extra.iter().map(|(n, v)| (opposite(n), *v)).collect();
        for name in rig.drivers.keys() {
            let target = opposite(name);
            let amount = rig.amount(self, name)?;
            if amount != 0. {
                rig.set(&mut out, &target, amount)?;
            }
            if let Some(&gain) = self.gains.get(name) {
                rig.set_gain(&mut out, &target, gain)?;
            }
        }
        rig.set_auto_close(&mut out, rig.auto_close(self)?)?;
        if let Some(&[a, b, z]) = self.local.get(LOOK) {
            out.local.insert(LOOK.into(), [a, -b, z]);
        }
        let [x, y, z, t] = self.look_at();
        if [x, y, z, t] != [0.; 4] {
            out.set_look_at([-x, y, z, t])?;
        }
        for (i, [x, y, z]) in self.eye_offsets().into_iter().enumerate() {
            if [x, y, z] != [0.; 3] {
                out.set_eye_offset(i == 0, [-x, y, z])?;
            }
        }
        Ok(out)
    }
}
#[test]
fn mirror_clip_roundtrip() -> Result<()> {
    use super::clip::ControlClip;
    use crate::face::expression_set::ExpressionSet;
    let set = ExpressionSet::Arkit;
    let names: Vec<String> = std::iter::once("neutral".into())
        .chain(set.file()?.timeline().map(|(_, n, _)| n.to_owned()))
        .collect();
    let rig = ControlRig::embedded()?;
    let mut c = Controls::default();
    let mut clip = ControlClip::new(set, &names)?;
    clip.insert(2, &c)?;
    rig.set(&mut c, "mouthPucker", -0.75)?;
    rig.set(&mut c, "mouthSmileLeft", 0.5)?;
    rig.set_gain(&mut c, "mouthSmileLeft", 1.5)?;
    c.set_look_at([0.5, 0.25, -0.5, 1.])?;
    clip.insert(10, &c)?;
    let bytes = serde_json::to_vec(&clip.mirrored()?)?;
    let copy = ControlClip::decode(&bytes, set, &names)?;
    assert_eq!(copy.bounds()?, (2, 10));
    let mid = copy.sample(6)?;
    assert_eq!(mid.look_at(), [-0.25, 0.125, -0.25, 0.5]);
    assert_eq!(rig.weight(&mid, "mouthPucker")?, -0.375);
    assert!((rig.weight(&mid, "mouthSmileRight")? - 0.3125).abs() < 1e-5);
    assert_eq!(rig.weight(&clip.sample(6)?, "mouthSmileRight")?, 0.);
    Ok(())
}
#[test]
fn mirror_all_drivers() -> Result<()> {
    let rig = ControlRig::embedded()?;
    for name in rig.drivers.keys() {
        let mut c = Controls::default();
        rig.set(&mut c, name, 0.625)?;
        rig.set_gain(&mut c, name, 0.8)?;
        rig.set_auto_close(&mut c, 0.25)?;
        c.set_gaze_pad([0.55, 0.375])?;
        c.set_look_at([0.3, -0.1, 0.2, 0.65])?;
        let mirror = c.mirrored()?;
        let again = mirror.mirrored()?;
        for n in rig.drivers.keys() {
            let weight = rig.weight(&c, n)?;
            assert!(
                (weight - rig.weight(&mirror, &opposite(n))?).abs() <= 1e-5,
                "{name} {n}"
            );
            assert!((weight - rig.weight(&again, n)?).abs() <= 1e-5);
        }
    }
    Ok(())
}
