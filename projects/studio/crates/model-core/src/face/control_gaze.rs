//! FaceIt 1.7 LookAt. Target translation is expressed in units of the fitted eye-to-target distance.
use super::{ControlRig, Controls, LOOK};
use crate::face::constraint_pose::track_y;
use anyhow::{Context, Result, ensure};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};

const SWITCH: &str = "c_SwitchLookAt_slider";
const TARGET: &str = "c_eye_lookat";
impl Controls {
    pub fn eye_offsets(&self) -> [[f32; 3]; 2] {
        ["c_eye_lookat.L", "c_eye_lookat.R"].map(|n| self.local.get(n).copied().unwrap_or_default())
    }
    pub fn set_eye_offset(&mut self, right: bool, offset: [f32; 3]) -> Result<()> {
        ensure!(
            self.sliders.is_empty() && offset.iter().all(|v| v.abs() <= 1.),
            "单眼目标越界"
        );
        self.local.insert(
            if right {
                "c_eye_lookat.R"
            } else {
                "c_eye_lookat.L"
            }
            .into(),
            offset,
        );
        Ok(())
    }
    pub fn eye_direction(&self, right: bool) -> Vec3 {
        let [x, y, z, _] = self.look_at();
        let ratio = self.gaze_scale.unwrap_or([1.; 2])[right as usize];
        let mut d =
            Vec3::new(x, y, z) * ratio - Vec3::Y + Vec3::from(self.eye_offsets()[right as usize]);
        d.y = d.y.min(-0.01);
        d
    }
    pub fn look_at(&self) -> [f32; 4] {
        let [x, y, z] = self.local.get(TARGET).copied().unwrap_or_default();
        [x, y, z, self.local.get(SWITCH).map_or(0., |a| a[1])]
    }
    pub fn set_look_at(&mut self, [x, y, z, t]: [f32; 4]) -> Result<()> {
        ensure!(
            self.sliders.is_empty()
                && [x, z].iter().all(|v| v.abs() <= 1.)
                && (-1.0..=0.9).contains(&y)
                && (0.0..=1.).contains(&t),
            "眼神目标或跟踪范围无效"
        );
        self.local.insert(TARGET.into(), [x, y, z]);
        self.local.insert(SWITCH.into(), [0., t, 0.]);
        Ok(())
    }
}
impl ControlRig {
    pub(super) fn eye_rotation(&self, c: &Controls, bone: &str) -> Result<Vec3> {
        let eye = c.local.get(bone).copied().unwrap_or_default();
        let main = c.local.get(LOOK).copied().unwrap_or_default();
        let angles = Vec3::new(eye[0] + main[0], 0., eye[2] + main[1]);
        let t = c.look_at()[3];
        if t == 0. {
            return Ok(angles);
        }
        let rest = Mat4::from_cols_array(&self.bones.get(bone).context("缺少眼神机制骨")?.rest);
        // Matching places each target directly in front of its own eye, parallel to -Y.
        let direction = Mat3::from_mat4(rest).transpose() * c.eye_direction(bone.ends_with(".R"));
        tracked(angles, direction, t)
    }
}
fn tracked(angles: Vec3, direction: Vec3, t: f32) -> Result<Vec3> {
    let fade = 1. - t;
    let start = Quat::from_euler(EulerRot::ZYX, angles.z * fade, 0., angles.x * fade);
    let goal = track_y(Mat4::from_quat(start), direction)?;
    let end = Quat::from_mat4(&goal).normalize();
    let (z, y, x) = start.slerp(end, 1. - fade * fade).to_euler(EulerRot::ZYX);
    Ok(Vec3::new(x, y, z))
}

#[test]
fn independent_target_keys() -> Result<()> {
    use crate::face::expression_set::ExpressionSet;
    let set = ExpressionSet::Arkit;
    let names = set.channel_names()?;
    let mut clip = super::ControlClip::new(set, &names)?;
    let mut c = Controls::default();
    clip.insert(0, &c)?;
    c.set_eye_offset(false, [0.25, 0., 0.5])?;
    c.set_eye_offset(true, [-0.5, 0.25, -0.25])?;
    c.set_look_at([0.125, 0., 0., 1.])?;
    clip.insert(4, &c)?;
    let saved = super::ControlClip::decode(&serde_json::to_vec(&clip)?, set, &names)?;
    for i in 0..=4 {
        let step = saved.sample(i)?;
        let t = i as f32 / 4.;
        assert_eq!(step.look_at()[3], t);
        assert_eq!(step.eye_offsets()[0][0], t * 0.25);
        assert_eq!(step.mirrored()?.eye_offsets()[0][0], 0.5 * t);
        for n in names.iter().filter(|s| s.starts_with("eyeLook")) {
            assert!(ControlRig::embedded()?.weight(&step, n)?.is_finite());
        }
    }
    Ok(())
}
#[test]
fn blender_look_at_switch() -> Result<()> {
    // Blender 5.2.3 evaluated pose converted to LOCAL, unscaled template, master (1,-0.5).
    let samples = [
        (
            5.535344,
            [
                [0.25, -0.125001],
                [0.14473651, 0.009917676],
                [0.09726844, 0.09314852],
                [0.08596204, 0.13485640],
                [0.08744282, 0.14652683],
            ],
        ),
        (
            6.464656,
            [
                [0.25, -0.125001],
                [0.14480278, 0.02035545],
                [0.09712151, 0.11116059],
                [0.08566808, 0.15744723],
                [0.08710537, 0.17068629],
            ],
        ),
    ];
    let rig = ControlRig::embedded()?;
    let mut c = Controls::default();
    c.set_gaze_pad([0.4375, 0.375])?;
    for ((dx, values), bone) in samples
        .into_iter()
        .zip(["c_lookat_mch.L", "c_lookat_mch.R"])
    {
        for (i, [x, z]) in values.into_iter().enumerate() {
            c.set_look_at([dx / 37.360615, 0., 3.310953 / 37.360615, i as f32 / 4.])?;
            let v = rig.eye_rotation(&c, bone)?;
            let error = (v.x - x).abs().max((v.z - z).abs());
            assert!(error <= 1e-5, "{bone} {i}: {v:?} {error}");
        }
    }
    Ok(())
}
