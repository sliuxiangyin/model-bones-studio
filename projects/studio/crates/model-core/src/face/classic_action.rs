//! Classic FaceitRig preset keys, in the original local units (no dimension rescaling).
use super::{ControlFrame, PoseGraph, Step};
use crate::face::expression_file::ExpressionFile;
use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::HashMap;

const LOCK: &str = r#"pose.bones["jaw_master"]["mouth_lock"]"#;
const FOLLOW: &str = r#"pose.bones["eyes"]["eyes_follow"]"#;

fn sample_channel(keys: &[[f64; 2]], frame: u32, default: f32, property: bool) -> Option<f32> {
    let t = f64::from(frame);
    let split = keys.partition_point(|k| k[0] <= t);
    let prev = keys[..split].last();
    if let Some(&[key, value]) = prev
        && key == t
    {
        return Some(value as f32);
    }
    let next = keys.get(split);
    if property {
        let &[a, x] = prev?;
        let &[b, y] = next?;
        return Some((x + (y - x) * ((t - a) / (b - a))) as f32);
    }
    if frame <= 1 || frame % 10 == 1 {
        return None;
    }
    let start = t - f64::from((frame - 2) % 10 + 1);
    let before = prev.filter(|k| k[0] >= start);
    let after = next.filter(|k| k[0] <= start + 10.);
    if before.is_none() && after.is_none() {
        return None;
    }
    let [a, x] = before.copied().unwrap_or([start, default.into()]);
    let [b, y] = after.copied().unwrap_or([start + 10., default.into()]);
    Some((x + (y - x) * ((t - a) / (b - a))) as f32)
}

#[test]
fn reset_keys_and_properties_have_distinct_intervals() {
    let scale = [[10., 1.9], [20., 0.1]];
    assert_eq!(sample_channel(&scale, 11, 1., false), None);
    assert_eq!(sample_channel(&scale, 6, 1., false), Some(1.5));
    assert_eq!(sample_channel(&scale, 15, 1., false), Some(0.6));
    let lock = [[180., 0.], [181., 1.], [190., 1.], [191., 0.]];
    assert_eq!(sample_channel(&lock, 185, 0., true), Some(1.));
    assert_eq!(sample_channel(&lock, 191, 0., true), Some(0.));
    assert_eq!(
        sample_channel(&[[10., 0.], [10., 1.]], 10, 0., false),
        Some(1.)
    );
}

struct Transform {
    location: Vec3,
    rotation: Vec3,
    scale: Vec3,
}
impl Transform {
    fn matrix(&self) -> Mat4 {
        let r = self.rotation;
        Mat4::from_scale_rotation_translation(
            self.scale,
            Quat::from_euler(EulerRot::ZYX, r.z, r.y, r.x),
            self.location,
        )
    }
}

impl PoseGraph {
    /// Sample the expression peaks only. Empty channels between the surrounding reset
    /// keys have their rest value. Missing tongue controls are optional on tooth-only rigs.
    pub fn classic_local_peaks(&self, file: &ExpressionFile) -> Result<Vec<ControlFrame>> {
        let mut times = vec![0];
        for (time, _, _) in file.timeline() {
            times.push(time.try_into()?);
        }
        self.classic_local_frames(file, &times)
    }

    /// Integer frames of the classic peak/reset preset. Interpolate local Euler
    /// and scale channels before building matrices. Explicit property keys are independent.
    pub fn classic_local_frames(
        &self,
        file: &ExpressionFile,
        times: &[u32],
    ) -> Result<Vec<ControlFrame>> {
        ensure!(
            matches!(file.rig_type.as_deref(), None | Some("RIGIFY")),
            "需要经典骨架动作"
        );
        let ids: HashMap<_, _> = self
            .joints
            .iter()
            .enumerate()
            .map(|(i, b)| (b.name.as_str(), i))
            .collect();
        let entries: Vec<_> = file.timeline().collect();
        let last = u32::try_from(entries.len() * 10 + 1)?;
        times
            .iter()
            .map(|&time| {
                ensure!(time <= last, "帧号越界 {time}");
                let label = if time == 0 {
                    "neutral".to_owned()
                } else {
                    format!("frame_{time}")
                };
                let mut f = self.local_frame(file, &ids, time, &label)?;
                if time > 1 && time % 10 != 1 {
                    let (peak, name, entry) = entries[((time - 2) / 10) as usize];
                    if time == peak as u32 {
                        f.label = name.into();
                    }
                    // FaceIt animate_operators.py 802–805, 1581–1597: REPLACE
                    // clears the close key, then copies only jaw_master and locks it.
                    let open = match name {
                        "jawDropLipTowards" => Some("jawDrop"),
                        "mouthClose" => Some("jawOpen"),
                        _ => None,
                    };
                    if let Some((start, _, _)) =
                        open.and_then(|key| entries.iter().find(|e| e.1 == key))
                    {
                        let src = self.local_frame(
                            file,
                            &ids,
                            *start as u32 - (peak as u32 - time),
                            name,
                        )?;
                        for (bone, matrix) in &mut f.basis {
                            *matrix = if bone == "jaw_master" {
                                src.basis[bone]
                            } else {
                                Mat4::IDENTITY.to_cols_array()
                            };
                        }
                        f.properties.insert(LOCK.to_owned(), 1.);
                    }
                    match entry.procedural.as_str() {
                        "NONE" => (),
                        "EYEBLINKS" => {
                            self.blink(&ids, &mut f, &entry.side)?;
                            let factor = (time + 9 - peak as u32) as f32 / 9.;
                            for m in f.basis.values_mut() {
                                for x in &mut m[12..15] {
                                    *x *= factor;
                                }
                            }
                        }
                        other => bail!("未支持的程序化动作 {other}"),
                    }
                }
                Ok(f)
            })
            .collect()
    }

    fn local_frame(
        &self,
        file: &ExpressionFile,
        ids: &HashMap<&str, usize>,
        frame: u32,
        label: &str,
    ) -> Result<ControlFrame> {
        let mut transforms: Vec<_> = self
            .joints
            .iter()
            .map(|_| Transform {
                location: Vec3::ZERO,
                rotation: Vec3::ZERO,
                scale: Vec3::ONE,
            })
            .collect();
        let mut properties = HashMap::from([(LOCK.to_owned(), 0.), (FOLLOW.to_owned(), 1.)]);
        for (path, channels) in &file.action {
            for (&axis, keys) in channels {
                let default = properties
                    .get(path)
                    .copied()
                    .unwrap_or(if path.ends_with(".scale") { 1. } else { 0. });
                let Some(value) =
                    sample_channel(keys, frame, default, properties.contains_key(path))
                else {
                    continue;
                };
                ensure!(value.is_finite(), "无效动作值 {path}");
                if let Some(prop) = properties.get_mut(path) {
                    ensure!(axis == 0, "属性通道越界 {path}");
                    *prop = value;
                    continue;
                }
                let (name, kind) = path
                    .strip_prefix("pose.bones[\"")
                    .and_then(|s| s.split_once("\"]."))
                    .with_context(|| format!("未知动作路径 {path}"))?;
                let Some(&index) = ids.get(name) else {
                    ensure!(
                        // FaceIt drops optional oral controls when no matching group is assigned.
                        matches!(name, "teeth.T" | "teeth.B" | "tongue_master" | "tongue")
                            || name.starts_with("tongue."),
                        "缺少动作骨 {name}"
                    );
                    continue;
                };
                let t = &mut transforms[index];
                let vector = match kind {
                    "location" => &mut t.location,
                    "rotation_euler" => &mut t.rotation,
                    "scale" => &mut t.scale,
                    _ => bail!("未支持的经典动作路径 {path}"),
                };
                ensure!(axis < 3, "动作通道越界 {path}");
                vector[axis as usize] = value;
            }
        }
        let basis = self
            .joints
            .iter()
            .zip(transforms)
            .map(|(b, t)| (b.name.clone(), t.matrix().to_cols_array()))
            .collect();
        Ok(ControlFrame {
            label: label.into(),
            frame,
            basis,
            properties,
        })
    }

    fn blink(
        &self,
        ids: &HashMap<&str, usize>,
        frame: &mut ControlFrame,
        side: &str,
    ) -> Result<()> {
        ensure!(matches!(side, "L" | "R"), "眨眼侧别无效 {side}");
        // REPLACE clears the preset before measuring all three pairs together.
        for m in frame.basis.values_mut() {
            *m = Mat4::IDENTITY.to_cols_array();
        }
        let pose = self.evaluate(&frame.basis, &frame.properties)?.pose;
        let lid = |row, i| {
            let name = format!("lid.{row}.{side}.00{i}");
            ids.get(name.as_str())
                .copied()
                .with_context(|| format!("缺少眼睑骨 {name}"))
        };
        let gap = |i: usize| -> Result<Vec3> {
            Ok((pose[lid('B', 4 - i)?].w_axis - pose[lid('T', i)?].w_axis).truncate())
        };
        let mid = lid('T', 2)?;
        let center = gap(2)?;
        for i in 1..=3 {
            let bone = &self.joints[lid('T', i)?];
            let factor = bone
                .stack
                .iter()
                .find_map(|step| match step {
                    Step::Offset(id, signs, influence) if *id == mid => Some(signs.x * influence),
                    _ => None,
                })
                .unwrap_or(0.);
            let origin = bone.parent.map_or(Mat4::IDENTITY, |p| pose[p]) * bone.local_rest;
            let offset = origin
                .inverse()
                .transform_vector3((gap(i)? - center * factor) * 0.9);
            frame.basis.insert(
                bone.name.clone(),
                Mat4::from_translation(offset).to_cols_array(),
            );
        }
        Ok(())
    }
}
