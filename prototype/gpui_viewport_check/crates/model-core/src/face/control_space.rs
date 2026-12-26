//! FaceIt 1.7 translates both endpoints in asymmetric matching. Roll and local axes survive translation.
use super::*;
#[derive(Deserialize)]
struct Meta {
    roll: f32,
    delta: [f32; 3],
    collections: Vec<String>,
}
fn metadata() -> Result<&'static BTreeMap<String, Meta>> {
    static DATA: OnceLock<serde_json::Result<BTreeMap<String, Meta>>> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_slice(include_bytes!(
            "../../../../../../assets/faceit/control_rest_17.json"
        ))
    })
    .as_ref()
    .map_err(|e| anyhow::anyhow!("{e}"))
}
#[derive(Debug, Clone)]
pub struct ControlSpace {
    pub matrix: Mat4,
    pub tail: Vec3,
    pub roll: f32,
    pub collections: Vec<String>,
}
impl ControlSpace {
    pub fn child_inverse(parent: Mat4) -> Result<Mat4> {
        ensure!(
            parent.is_finite() && parent.determinant() != 0.,
            "父空间不可逆"
        );
        let inv = parent.inverse();
        ensure!(inv.is_finite(), "父空间无效");
        Ok(inv)
    }
    pub fn inherit(&self, parent_pose: Mat4, inverse: Mat4) -> Self {
        let change = parent_pose * inverse;
        Self {
            matrix: change * self.matrix,
            tail: change.transform_point3(self.tail),
            ..self.clone()
        }
    }
    pub fn reset_stretch(&self, target: Vec3) -> Result<f32> {
        let length = self.matrix.w_axis.truncate().distance(target);
        ensure!(length.is_finite() && length > 0., "拉伸距离无效");
        Ok(length)
    }
}
impl ControlLayout {
    pub fn space(&self, name: &str) -> Result<ControlSpace> {
        let rig = ControlRig::embedded()?;
        let b = rig.bones.get(name).context("控制骨缺失")?;
        let head = *self.heads.get(name).context("拟合缺失")?;
        let data = metadata()?;
        let mut matrix = Mat4::from_cols_array(&b.rest);
        matrix.w_axis = head.extend(1.);
        let meta = if let Some(m) = data.get(name) {
            m
        } else {
            let (_, suffix) = name.split_once("_slider").context("缺少骨模板")?;
            data.get(&format!("c_slider_ref{suffix}"))
                .context("缺少滑块骨")?
        };
        Ok(ControlSpace {
            matrix,
            roll: meta.roll,
            tail: head + Vec3::from(meta.delta) * self.scale,
            collections: meta.collections.clone(),
        })
    }
    pub fn collection_visible(&self, n: &str, cfg: &super::super::RigConfig) -> bool {
        if cfg.hidden.is_empty() {
            return true;
        }
        let Some(d) = ControlRig::embedded().ok().and_then(|r| r.drivers.get(n)) else {
            return !cfg.hidden.contains("Sliders");
        };
        let key = if d.rotation {
            if n.ends_with("Left") {
                "c_EyeLeft_slider2d"
            } else {
                "c_EyeRight_slider2d"
            }
        } else {
            &d.bone
        };
        if FULL_RANGE.contains(&n) {
            return !cfg.hidden.contains("Sliders");
        }
        self.space(key)
            .is_ok_and(|s| !s.collections.iter().any(|k| cfg.hidden.contains(k)))
    }
    pub fn eye_distance(&self, right: bool) -> f32 {
        let (eye, target) = if right {
            ("c_lookat_mch.R", "c_eye_lookat_target.R")
        } else {
            ("c_lookat_mch.L", "c_eye_lookat_target.L")
        };
        (self.heads[eye].y - self.heads[target].y).abs()
    }
    pub fn bind_gaze(&self, c: &mut Controls) {
        let left = self.eye_distance(false);
        let right = self.eye_distance(true);
        if left > 0. && right > 0. && (left / right).is_finite() {
            c.gaze_scale = Some([1., left / right]);
        }
    }
    pub(super) fn gaze_center(&self, c: &Controls, index: usize) -> Vec3 {
        if index == 0 {
            let [x, y, z, _] = c.look_at();
            let distance =
                (self.heads["c_lookat_mch.L"].y - self.heads["c_eye_lookat_target.L"].y).abs();
            return self.heads["c_eye_lookat"] + Vec3::new(x, y, z) * distance;
        }
        let side = if index == 1 { "L" } else { "R" };
        let eye = self.heads[&format!("c_lookat_mch.{side}")];
        let target = self.heads[&format!("c_eye_lookat_target.{side}")];
        eye + c.eye_direction(index == 2) * (eye.y - target.y).abs()
    }
    pub fn gaze_axes(&self, c: &Controls) -> Vec<(String, ControlHandle)> {
        let mut out = vec![];
        if c.look_at()[3] < 0.5 {
            return out;
        }
        for i in 0..3 {
            let center = self.gaze_center(c, i);
            for axis in 0..3 {
                let v = Vec3::AXES[axis] * self.scale * 2.;
                out.push((
                    format!("@g{}", i * 3 + axis),
                    ControlHandle {
                        start: center - v,
                        end: center + v,
                        center,
                        lines: vec![[center - v, center + v]],
                    },
                ));
            }
        }
        out
    }
}
#[test]
fn fitted_master_and_custom_bones() -> Result<()> {
    let rig = ControlRig::embedded()?;
    let mut layout = ControlLayout {
        heads: rig
            .bones
            .iter()
            .map(|(n, b)| (n.clone(), Mat4::from_cols_array(&b.rest).w_axis.truncate()))
            .collect(),
        scale: 1.,
    };
    layout.heads.get_mut("c_lookat_mch.R").unwrap().y += 3.;
    let mut c = Controls::default();
    layout.bind_gaze(&mut c);
    let before = [0, 1, 2].map(|i| layout.gaze_center(&c, i));
    c.set_look_at([0.2, -0.1, 0.3, 1.])?;
    let delta = layout.gaze_center(&c, 0) - before[0];
    for i in 1..=2 {
        assert!((layout.gaze_center(&c, i) - before[i]).distance(delta) < 1e-5);
    }
    let set = crate::face::expression_set::ExpressionSet::Arkit;
    let names = set.channel_names()?;
    let mut clip = super::super::ControlClip::new(set, &names)?;
    clip.insert(1, &c)?;
    let loaded =
        super::super::ControlClip::decode(&serde_json::to_vec(&clip)?, set, &names)?.sample(1)?;
    assert_eq!(loaded.eye_direction(true), c.eye_direction(true));
    for signed in [false, true] {
        let s = super::super::SliderDef {
            name: "组合".into(),
            signed,
            links: BTreeMap::from([("jawOpen".into(), 1.)]),
        };
        let [frame, knob, label] = layout.slider_bones(20, &s)?;
        assert_eq!(knob.parent.as_ref(), Some(&frame.name));
        assert_eq!(label.parent, knob.parent);
        assert!(label.space.matrix.w_axis.z > frame.space.matrix.w_axis.z);
        for t in [0., 0.5, 1.] {
            s.apply(&mut c, t)?;
            let h = layout.slider_handle(&c, 16, &s).unwrap();
            assert!(h.center.distance(h.start.lerp(h.end, t)) < 1e-5);
            assert_eq!(h.lines.len(), 52);
        }
    }
    Ok(())
}
#[test]
fn full_parent_and_reset() -> Result<()> {
    let rig = ControlRig::embedded()?;
    let layout = ControlLayout {
        heads: rig
            .bones
            .iter()
            .map(|(n, b)| (n.clone(), Mat4::from_cols_array(&b.rest).w_axis.truncate()))
            .collect(),
        scale: 1.,
    };
    let parent = Mat4::from_scale_rotation_translation(
        Vec3::new(2., 3., 1.),
        glam::Quat::from_rotation_x(0.2),
        Vec3::X,
    );
    let inv = ControlSpace::child_inverse(parent)?;
    for name in rig.bones.keys() {
        let b = layout.space(name)?;
        let next = b.inherit(parent, inv);
        ensure!(
            next.tail.distance(b.tail) < 1e-5
                && b.roll.is_finite()
                && b.reset_stretch(b.tail)? > 0.,
            "{name}"
        );
    }
    ensure!(ControlSpace::child_inverse(Mat4::ZERO).is_err(), "奇异矩阵");
    Ok(())
}
