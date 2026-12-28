//! FaceIt asymmetric control fitting in Studio's SHA coordinates.
use super::{ControlRig, Controls};
use crate::{
    annotation::AnnotationPoint,
    face::{jaw_package::draft_points, rig_fit::LocatorInputs},
};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
struct Shape {
    length: f32,
    lines: Vec<[[f32; 3]; 2]>,
}
#[derive(Deserialize)]
struct Widgets {
    width: f32,
    rules: BTreeMap<String, usize>,
    widgets: BTreeMap<String, Shape>,
}
fn widgets() -> Result<&'static Widgets> {
    static W: OnceLock<serde_json::Result<Widgets>> = OnceLock::new();
    W.get_or_init(|| {
        serde_json::from_slice(include_bytes!(
            "../../../../../../assets/faceit/control_widgets_17.json"
        ))
    })
    .as_ref()
    .map_err(|e| anyhow::anyhow!("{e}"))
}
#[derive(Debug)]
pub struct SliderBone {
    pub name: String,
    pub parent: Option<String>,
    pub space: ControlSpace,
    pub limits: Option<[[f32; 3]; 2]>,
}
impl ControlLayout {
    pub fn slider_bones(&self, row: usize, s: &super::SliderDef) -> Result<[SliderBone; 3]> {
        let w = widgets()?;
        let rig = ControlRig::embedded()?;
        let length = w.widgets["c_slider_small_ref_parent"].length * self.scale;
        let base = self.heads["c_slider_small_ref_parent"]
            + Vec3::new((row / 20) as f32 * 2., 0., (row % 20) as f32 * 0.5) * length;
        let label = base
            + Vec3::new(
                -w.widgets["c_slider_ref_parent"].length / 1.5,
                0.,
                w.widgets["c_slider_ref_txt"].length,
            ) * self.scale;
        let reference = if s.signed {
            "c_slider_ref"
        } else {
            "c_slider_small_ref"
        };
        let duplicate = |suffix: &str, head: Vec3| -> Result<SliderBone> {
            let key = format!("{reference}{suffix}");
            let template = &rig.bones[&key];
            let mut space = self.space(&key)?;
            space.tail += head - space.matrix.w_axis.truncate();
            space.matrix.w_axis = head.extend(1.);
            space.collections = vec!["Sliders".into()];
            let parent = if suffix == "_parent" {
                template.parent.clone()
            } else {
                Some(format!("c_{}_slider_parent", s.name))
            };
            Ok(SliderBone {
                name: format!("c_{}_slider{suffix}", s.name),
                parent,
                space,
                limits: template.limits,
            })
        };
        Ok([
            duplicate("_parent", base)?,
            duplicate("", base)?,
            duplicate("_txt", label)?,
        ])
    }
    pub fn slider_handle(
        &self,
        c: &Controls,
        i: usize,
        s: &super::SliderDef,
    ) -> Option<ControlHandle> {
        let row = if c.sliders.is_empty() {
            FULL_RANGE.len()
        } else {
            c.sliders.len()
        } + i;
        let [frame, knob, _] = self.slider_bones(row, s).ok()?;
        let base = frame.space.matrix.w_axis.truncate();
        let travel = knob.space.matrix.y_axis.truncate() * self.scale;
        let [lo, hi] = knob.limits?;
        let start = base + travel * lo[1];
        let end = base + travel * hi[1];
        let center = base + travel * (s.amount(c) * hi[1]).clamp(lo[1], hi[1]);
        let shape = if s.signed {
            "c_slider_ref"
        } else {
            "c_slider_small_ref"
        };
        let w = widgets().ok()?;
        let mut lines = Vec::new();
        for (key, at, m) in [
            (shape.to_owned(), center, knob.space.matrix),
            (format!("{shape}_parent"), base, frame.space.matrix),
        ] {
            lines.extend(
                w.widgets[&key]
                    .lines
                    .iter()
                    .map(|edge| edge.map(|p| at + m.transform_vector3(Vec3::from(p)) * self.scale)),
            );
        }
        Some(ControlHandle {
            start,
            end,
            center,
            lines,
        })
    }
}
#[path = "control_space.rs"]
mod space;
pub use space::ControlSpace;
pub(super) const FULL_RANGE: [&str; 4] = ["mouthPucker", "mouthFunnel", "tongueOut", "cheekPuff"];

// FaceIt 1.7 generate_extra_sliders: the two built-in switch bones do not have faceit_slider.
pub(super) fn generate_sliders(rig: &mut ControlRig) -> Result<()> {
    let w = widgets()?;
    let origin = Mat4::from_cols_array(
        &rig.bones
            .get("c_slider_small_ref_parent")
            .context("缺少滑块原点")?
            .rest,
    )
    .w_axis
    .truncate();
    let step = w.widgets["c_slider_small_ref_parent"].length * 0.5;
    let label = Vec3::new(
        -w.widgets["c_slider_ref_parent"].length / 1.5,
        0.,
        w.widgets["c_slider_ref_txt"].length,
    );
    for (i, name) in FULL_RANGE.iter().enumerate() {
        let base = origin + Vec3::Z * (i as f32 * step);
        let control = format!("c_{name}_slider");
        ensure!(rig.driver(name)?.bone == control, "动态驱动不匹配 {name}");
        for suffix in ["_parent", "", "_txt"] {
            let template = rig
                .bones
                .get(&format!("c_slider_ref{suffix}"))
                .context("缺少滑块模板")?;
            let mut rest = template.rest;
            let head = if suffix == "_txt" { base + label } else { base };
            rest[12..15].copy_from_slice(&head.to_array());
            let parent = if suffix == "_parent" {
                template.parent.clone()
            } else {
                Some(format!("{control}_parent"))
            };
            let bone = super::Bone {
                parent,
                rest,
                limits: template.limits,
            };
            ensure!(
                rig.bones
                    .insert(format!("{control}{suffix}"), bone)
                    .is_none(),
                "滑块已存在 {name}"
            );
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub struct ControlLayout {
    pub heads: BTreeMap<String, Vec3>,
    pub scale: f32,
}
pub struct ControlHandle {
    pub start: Vec3,
    pub end: Vec3,
    pub center: Vec3,
    pub lines: Vec<[Vec3; 2]>,
}
#[test]
fn shared_widget_geometry() -> Result<()> {
    let rig = ControlRig::embedded()?;
    let heads = rig
        .bones
        .iter()
        .map(|(n, b)| (n.clone(), Mat4::from_cols_array(&b.rest).w_axis.truncate()))
        .collect();
    let layout = ControlLayout { heads, scale: 1. };
    let mut c = Controls::default();
    for name in [
        "jawOpen",
        "jawRight",
        "mouthFrownLeft",
        "eyeLookInLeft",
        "eyeLookDownLeft",
    ] {
        rig.set(&mut c, name, 0.65)?;
    }
    let mut axes: Vec<_> = rig
        .drivers
        .keys()
        .map(|n| (n.clone(), layout.axis_handle(&c, n).unwrap()))
        .collect();
    for (n, h) in &axes {
        for (other, o) in &axes {
            if rig.drivers[n].bone == rig.drivers[other].bone {
                assert!(h.center.distance(o.center) < 1e-5, "{n} {other}");
            }
        }
    }
    layout.attach_widgets(&c, &mut axes);
    let edges =
        |rows: &[(String, ControlHandle)]| rows.iter().map(|(_, h)| h.lines.len()).sum::<usize>();
    let base = edges(&axes);
    assert_eq!(axes.iter().filter(|(_, h)| !h.lines.is_empty()).count(), 34);
    c.set_look_at([0.2, 0., 0., 1.])?;
    axes.reverse();
    layout.attach_widgets(&c, &mut axes);
    assert_eq!(edges(&axes), base + 114);
    eprintln!("52 axes, 34 widgets, {} edges including gaze", edges(&axes));
    Ok(())
}

#[test]
fn slider_template_positions() -> Result<()> {
    let rig = ControlRig::embedded()?;
    let heads = rig
        .bones
        .iter()
        .map(|(n, b)| (n.clone(), Mat4::from_cols_array(&b.rest).w_axis.truncate()))
        .collect();
    let layout = ControlLayout { heads, scale: 1. };
    let mut c = Controls::default();
    // Blender 5.2.3, FaceIt 1.7, unscaled template after generate_extra_sliders.
    for (name, z) in FULL_RANGE
        .into_iter()
        .zip([3.423458, 6.9190445, 10.414631, 13.910217])
    {
        let bone = format!("c_{name}_slider");
        let parent = format!("{bone}_parent");
        let text = format!("{bone}_txt");
        let expected = Vec3::new(33.022644, 9.136185, z);
        for key in [&parent, &bone] {
            assert!(layout.heads[key].distance(expected) < 1e-5);
        }
        assert!(layout.heads[&text].distance(Vec3::new(28.361862, 9.136185, z + 1.0298072)) < 1e-5);
        assert_eq!(
            rig.bones[&parent].parent.as_deref(),
            Some("All_Sliders_Parent")
        );
        for key in [&text, &bone] {
            assert_eq!(rig.bones[key].parent.as_ref(), Some(&parent));
        }
        for t in [0., 0.5, 1.] {
            rig.set_fraction(&mut c, name, t)?;
            let h = layout.handle(&c, name).context("缺少活动控件")?;
            assert_eq!(h.lines.len(), 52);
            assert!(h.center.distance(h.start.lerp(h.end, t)) < 1e-5);
            assert_eq!(rig.weight(&c, name)?, 2. * t - 1.);
        }
    }
    assert!(rig.set(&mut c, "jawOpen", -0.1).is_err());
    Ok(())
}
impl ControlLayout {
    pub fn fit(rows: &[AnnotationPoint], locators: &LocatorInputs) -> Result<Self> {
        let points = draft_points(rows)?;
        let w = widgets()?;
        let rig = ControlRig::embedded()?;
        let lo = points.iter().copied().fold(Vec3::INFINITY, Vec3::min);
        let hi = points.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
        let scale = (hi - lo).element_sum() / (3. * w.width);
        ensure!(scale.is_finite() && scale > 0., "控制器尺寸无效");
        let mut heads = BTreeMap::new();
        for (n, b) in &rig.bones {
            let rest = points[0] + Mat4::from_cols_array(&b.rest).w_axis.truncate() * scale;
            let center = |v: Vec3| Vec3::new(0., v.y, v.z);
            let h = match w.rules.get(n).copied() {
                None => rest,
                Some(101) => center(points[57]),
                Some(102) => center(points[25]),
                Some(103) => locators.eye_pivot_l.map(Vec3::from).unwrap_or(rest),
                Some(104) => locators.eye_pivot_r.map(Vec3::from).unwrap_or(rest),
                Some(105) => Vec3::new(rest.x, rest.y, points[41].z),
                Some(i) => *points.get(i).context("控制器标注越界")?,
            };
            ensure!(h.is_finite(), "控制器位置无效 {n}");
            heads.insert(n.clone(), h);
        }
        for side in ["L", "R"] {
            let h = heads[&format!("c_lookat_mch.{side}")];
            if let Some(t) = heads.get_mut(&format!("c_eye_lookat_target.{side}")) {
                t.x = h.x;
                t.z = h.z;
            }
            let length = w.widgets["c_lips_corner_adjust.L"].length * scale;
            heads.insert(
                format!("c_lips_corner_adjust.{side}"),
                if side == "L" {
                    points[12] + Vec3::X * length
                } else {
                    points[13] - Vec3::X * length
                },
            );
        }
        heads.insert("c_lips_closed".into(), points[10].lerp(points[7], 0.5));
        Ok(Self { heads, scale })
    }
    pub fn handle(&self, c: &Controls, name: &str) -> Option<ControlHandle> {
        self.build_handle(c, name, true, true)
    }
    /// Hit testing and inactive axes do not need transformed widget edges.
    pub fn axis_handle(&self, c: &Controls, name: &str) -> Option<ControlHandle> {
        self.build_handle(c, name, false, false)
    }
    /// Keep all directional hit areas, but attach each physical widget once.
    /// Callers order the highlighted axes last. Both eyes share one target pair.
    pub fn attach_widgets(&self, c: &Controls, axes: &mut [(String, ControlHandle)]) {
        let Ok(rig) = ControlRig::embedded() else {
            return;
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut targets = true;
        for (name, axis) in axes.iter_mut().rev() {
            let driver = rig
                .drivers
                .get(name)
                .filter(|_| !c.sliders.contains_key(name));
            if let Some(d) = driver
                && !seen.insert(d.bone.as_str())
            {
                axis.lines.clear();
                continue;
            }
            if let Some(widget) = self.build_handle(c, name, true, targets) {
                axis.lines = widget.lines;
                if driver.is_some_and(|d| d.rotation) {
                    targets = false;
                }
            }
        }
    }
    fn build_handle(
        &self,
        c: &Controls,
        name: &str,
        wire: bool,
        targets: bool,
    ) -> Option<ControlHandle> {
        let rig = ControlRig::embedded().ok()?;
        let w = widgets().ok()?;
        let d = rig.drivers.get(name);
        let dynamic = c.sliders.contains_key(name);
        let signed = rig.minimum(c, name) < 0.;
        let gaze = !dynamic && d.is_some_and(|d| d.rotation);
        let bone = if dynamic {
            "c_slider_small_ref"
        } else if gaze {
            if name.ends_with("Left") {
                "c_EyeLeft_slider2d"
            } else {
                "c_EyeRight_slider2d"
            }
        } else {
            &d?.bone
        };
        let basis = Mat4::from_cols_array(&rig.bones.get(bone)?.rest);
        let axis = if dynamic {
            1
        } else if gaze {
            usize::from(d?.axis == 2)
        } else {
            d?.axis
        };
        let travel = if dynamic {
            4.
        } else if gaze {
            rig.bones.get(bone)?.limits?[1][axis] * f32::from(d?.sign)
        } else {
            rig.endpoint(d?).ok()?
        };
        let mut offset = if gaze {
            let local = c.local.get(&d?.bone).copied().unwrap_or_default();
            Vec3::new(local[0], local[2], 0.) * Vec3::from(rig.bones.get(bone)?.limits?[1])
        } else if dynamic {
            Vec3::ZERO
        } else {
            Vec3::from(c.local.get(bone).copied().unwrap_or_default())
        };
        // Opposite channels share a single physical knob, including when
        // the selected half-axis currently has zero driver weight.
        let displacement = offset[axis];
        offset[axis] = 0.;
        let mut origin = *self.heads.get(bone)? + basis.transform_vector3(offset) * self.scale;
        if dynamic {
            let i = c.sliders.keys().position(|n| n == name)?;
            let length = w.widgets["c_slider_small_ref_parent"].length * self.scale;
            origin = self.heads["c_slider_small_ref_parent"]
                + Vec3::new((i / 20) as f32 * 2., 0., (i % 20) as f32 * 0.5) * length;
        }
        let delta = basis.col(axis).truncate() * travel * self.scale;
        let start = origin + delta * rig.minimum(c, name);
        let end = origin + delta;
        let center = if dynamic {
            origin + delta * rig.amount(c, name).ok()?
        } else {
            origin + basis.col(axis).truncate() * displacement * self.scale
        };
        if !wire {
            return Some(ControlHandle {
                start,
                end,
                center,
                lines: Vec::new(),
            });
        }
        let shape = if signed {
            "c_slider_ref"
        } else if dynamic {
            "c_slider_small_ref"
        } else {
            bone
        };
        let mut lines = Vec::new();
        let mut append =
            |key: &str, at: Vec3, mat: Mat4| -> Option<()> {
                lines.extend(w.widgets.get(key)?.lines.iter().map(|line| {
                    line.map(|p| at + mat.transform_vector3(Vec3::from(p)) * self.scale)
                }));
                Some(())
            };
        append(shape, center, basis)?;
        if signed || dynamic {
            let key = format!("{shape}_parent");
            append(
                &key,
                origin,
                Mat4::from_cols_array(&rig.bones.get(&key)?.rest),
            )?;
        }
        if gaze && targets {
            if c.look_at()[3] >= 0.5 {
                let key = "c_eye_lookat";
                append(
                    key,
                    self.gaze_center(c, 0),
                    Mat4::from_cols_array(&rig.bones[key].rest),
                )?;
                for side in ["L", "R"] {
                    let eye = self.heads[&format!("c_lookat_mch.{side}")];
                    let point = self.gaze_center(c, if side == "L" { 1 } else { 2 });
                    lines.push([eye, point]);
                    let key = format!("c_eye_lookat.{side}");
                    let transform = Mat4::from_cols_array(&rig.bones.get(&key)?.rest);
                    lines.extend(w.widgets.get(&key)?.lines.iter().map(|edge| {
                        edge.map(|p| {
                            point + transform.transform_vector3(Vec3::from(p)) * self.scale
                        })
                    }));
                }
            }
        }
        Some(ControlHandle {
            start,
            end,
            center,
            lines,
        })
    }
}
