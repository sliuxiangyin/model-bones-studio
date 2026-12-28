//! Classic FaceitRig edit bones in Studio coordinates, before pose-as-rest.
use super::{FaceItAssets, LANDMARK_COUNT, LocatorInputs, PlacedRig, place_inner};
use anyhow::{Context, Result, ensure};
use glam::Vec3;

// FaceIt 2.3.62 classic template dimensions measured after zeroing the depth
// of eyes, eye.L/R, DEF-face and MCH-eyes_parent. Includes evaluated bounds.
const TEMPLATE_DIM: [f32; 3] = [0.17560336, 0.13582991, 0.2035777];

pub(super) fn object_scale(factor: f32) -> Vec3 {
    let bounds = Vec3::from(TEMPLATE_DIM);
    bounds * factor / bounds
}

fn scale(points: &[Vec3]) -> Result<f32> {
    ensure!(
        points.len() == LANDMARK_COUNT && points.iter().all(|p| p.is_finite()),
        "需要完整的 FaceIt 72 点"
    );
    let lo = points.iter().copied().fold(Vec3::INFINITY, Vec3::min);
    let hi = points.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
    let sum = |v: [f32; 3]| v.into_iter().map(f64::from).sum::<f64>();
    let factor = (sum((hi - lo).to_array()) / sum(TEMPLATE_DIM)) as f32;
    ensure!(factor.is_finite() && factor > 0., "标注包围盒退化");
    Ok(factor)
}

/// Inputs are final, asymmetric landmark positions and existing Studio part assignments.
/// Do not use edit bones as binding segments until the neutral pose is applied.
pub fn place_classic_edit(
    assets: &FaceItAssets,
    points: &[Vec3],
    locators: &LocatorInputs,
) -> Result<PlacedRig> {
    Ok(classic_edit_axes(assets, points, locators)?.0)
}

/// Build the pre-apply rig from landmarks, template and named constraint stacks.
pub fn place_classic_rest(
    assets: &FaceItAssets,
    points: &[Vec3],
    locators: &LocatorInputs,
    stacks: HashMap<String, Vec<crate::face::constraint_pose::Constraint>>,
) -> Result<(PlacedRig, Vec<BoneInput>)> {
    let (rig, axes) = classic_edit_axes(assets, points, locators)?;
    let graph = rig.classic_rest_graph(&axes, assets, stacks)?;
    Ok((rig, graph))
}

pub(super) fn classic_edit_axes(
    assets: &FaceItAssets,
    points: &[Vec3],
    locators: &LocatorInputs,
) -> Result<(PlacedRig, PlacedRig)> {
    let factor = scale(points)?;
    for verts in [
        &locators.upper_teeth,
        &locators.lower_teeth,
        &locators.tongue,
    ]
    .into_iter()
    .flatten()
    {
        ensure!(
            !verts.is_empty() && verts.iter().all(|p| p.is_finite()),
            "口腔定位顶点无效"
        );
    }
    ensure!(
        [
            locators.eye_pivot_l,
            locators.eye_pivot_r,
            locators.jaw_pivot,
            locators.upper_locator,
            locators.lower_locator,
        ]
        .into_iter()
        .flatten()
        .all(|v| v.is_finite()),
        "面部定位点无效"
    );
    // Match Blender edit space. Applying scale before translating the chain
    // changes the last bits of short segments and hence heat visibility.
    // Blender inverts the diagonal object matrix via cofactors in f32.
    // FaceIt assigns rig.dimensions = dim_rig * scale_factor. Blender divides
    // by the original bounds separately on each axis (including f32 rounding).
    let axes_scale = object_scale(factor);
    let [x, y, z] = axes_scale.to_array();
    let inverse = Vec3::new(y * z, x * z, x * y) / (x * (y * z));
    ensure!(
        inverse.is_finite() && inverse.min_element() > 0.,
        "骨架逆缩放退化"
    );
    let local = |p: Vec3| p * inverse;
    // rig_operators.py 106/107: bounds are taken before multiplying by l_mat.
    let [upper, lower] = locators.teeth_centers();
    let local_inputs = LocatorInputs {
        automatic_centers: [None; 4],
        jaw_pivot: locators.jaw_pivot.map(local),
        upper_locator: locators.upper_locator.or(upper).map(local),
        lower_locator: locators.lower_locator.or(lower).map(local),
        eye_pivot_l: locators.eye_pivot_l.map(local),
        eye_pivot_r: locators.eye_pivot_r.map(local),
        upper_teeth: None,
        lower_teeth: None,
        // 108 computes the tongue midpoint in world space before applying l_mat.
        tongue: locators.tongue.clone(),
    };
    let input: Vec<_> = points.iter().copied().map(local).map(Some).collect();
    let mut rig = place_inner(
        assets,
        &input,
        &local_inputs,
        &[],
        false,
        Some((axes_scale, inverse)),
    )?;
    let id = |name: &str| {
        assets
            .bones
            .iter()
            .position(|b| b.name == name)
            .with_context(|| format!("经典模板缺骨 {name}"))
    };
    let bones = &mut rig.bones;
    let eyes = id("eyes")?;
    let length = Vec3::from(bones[eyes].tail).distance(Vec3::from(bones[eyes].head));
    for side in ["L", "R"] {
        let master = id(&format!("master_eye.{side}"))?;
        let mechanism = id(&format!("MCH-eye.{side}.001"))?;
        let target = id(&format!("eye.{side}"))?;
        let anchor = Vec3::from(bones[master].tail);
        let offset = anchor - Vec3::from(bones[mechanism].head);
        bones[mechanism].head = anchor.to_array();
        bones[mechanism].tail = (Vec3::from(bones[mechanism].tail) + offset).to_array();
        for i in [Some(target), (side == "L").then_some(eyes)]
            .into_iter()
            .flatten()
        {
            bones[i].head[2] = bones[master].head[2];
            bones[i].tail = (Vec3::from(bones[i].head) + Vec3::Z * length).to_array();
        }
    }
    let jaw = id("jaw_master")?;
    // EditBone.align_orientation uses mathutils.Vector.normalized (normalize_vn).
    // FaceIt's edit_bones lookup returns another RNA wrapper even for jaw_master.
    // Its own align_orientation round trip affects the subsequent tangent roll.
    let group = assets
        .entries
        .iter()
        .find(|e| e.index == 102)
        .context("缺少下颌定位组")?;
    for name in &group.all {
        let i = id(name)?;
        let axis = Vec3::from(bones[jaw].tail) - Vec3::from(bones[jaw].head);
        let length = axis.as_dvec3().length() as f32;
        ensure!(length > 0., "下颌方向退化");
        let direction = axis * length.recip();
        let head = Vec3::from(bones[i].head);
        let length = head.distance(Vec3::from(bones[i].tail));
        bones[i].tail = (head + direction * length).to_array();
    }
    let axes = rig.clone();
    for b in &mut rig.bones {
        b.head = (Vec3::from(b.head) * axes_scale).to_array();
        b.tail = (Vec3::from(b.tail) * axes_scale).to_array();
    }
    rig.similarity.scale = factor;
    rig.similarity.rms *= factor;
    for (_, distance) in &mut rig.fit_residuals {
        *distance *= factor;
    }
    Ok((rig, axes))
}

use crate::face::{
    constraint_pose::{BoneInput, PoseGraph},
    morph_bake::BindSegments,
};
use std::collections::HashMap;

impl PlacedRig {
    /// Evaluate the pre-apply graph once. The pose Y column includes stretch,
    /// so multiply by the edit length, never by STRETCH_TO.rest_length.
    pub fn classic_bind_segments(
        &self,
        graph_input: Vec<BoneInput>,
        properties: &HashMap<String, f32>,
    ) -> Result<BindSegments> {
        Ok(self.classic_neutral(graph_input, properties)?.0)
    }
    pub(super) fn classic_neutral(
        &self,
        graph_input: Vec<BoneInput>,
        properties: &HashMap<String, f32>,
    ) -> Result<(BindSegments, Vec<glam::Mat4>)> {
        let active: HashMap<_, _> = self
            .bones
            .iter()
            .filter(|b| !b.removed)
            .map(|b| (b.name.as_str(), b))
            .collect();
        ensure!(
            active.len() == graph_input.len(),
            "绑定骨架与编辑骨数量不一致"
        );
        let rest_by_name: HashMap<_, _> = graph_input
            .iter()
            .map(|b| (b.name.as_str(), glam::Mat4::from_cols_array(&b.rest)))
            .collect();
        let mut order = Vec::with_capacity(active.len());
        for input in &graph_input {
            let bone = active
                .get(input.name.as_str())
                .with_context(|| format!("编辑骨缺失 {}", input.name))?;
            let head = Vec3::from(bone.head);
            let tail = Vec3::from(bone.tail);
            let length = if let Some(length) = input.length {
                length
            } else if let Some(parent) = input.parent.as_deref() {
                let p = rest_by_name.get(parent).context("父骨静止矩阵缺失")?;
                let anchor = active.get(parent).context("父骨尾端缺失")?.tail;
                super::classic_rest::parent_segment(*p, anchor.into(), head, tail)?
                    .1
                    .length()
            } else {
                head.distance(tail)
            };
            let rest = glam::Mat4::from_cols_array(&input.rest);
            ensure!(
                length > 0.
                    && length.is_finite()
                    && head.abs_diff_eq(rest.w_axis.truncate(), 1e-5)
                    && Vec3::from(bone.tail).abs_diff_eq(
                        rest.w_axis.truncate() + rest.y_axis.truncate() * length,
                        1e-5
                    ),
                "应用姿态前骨段不一致 {}",
                input.name
            );
            order.push((&bone.name, length));
        }
        let neutral = graph_input
            .iter()
            .map(|b| (b.name.clone(), glam::Mat4::IDENTITY.to_cols_array()))
            .collect();
        let pose = PoseGraph::compile(graph_input)?.evaluate(&neutral, properties)?;
        let mut out = BindSegments::new();
        for ((name, length), matrix) in order.into_iter().zip(&pose.pose) {
            let head = matrix.w_axis.truncate();
            let tail = head + matrix.y_axis.truncate() * length;
            ensure!(
                head.is_finite() && tail.is_finite() && head != tail,
                "绑定骨段退化 {name}"
            );
            out.insert(name.clone(), [head.to_array(), tail.to_array()]);
        }
        Ok((out, pose.pose))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::{collections::BTreeMap, env, fs, path::PathBuf};
    #[derive(Deserialize)]
    struct Reference {
        points: Vec<[f32; 3]>,
        eyes: [[f32; 3]; 2],
        scale: [f32; 3],
        edit: BTreeMap<String, [[f32; 3]; 2]>,
        bones: Vec<BoneInput>,
        properties: HashMap<String, f32>,
        pose: BindSegments,
        #[serde(rename = "final")]
        applied: BindSegments,
    }
    #[derive(Deserialize)]
    struct Part {
        group: String,
        positions: Vec<[f32; 3]>,
    }
    #[derive(Deserialize)]
    struct Assigned {
        eyes: [Option<[f32; 3]>; 2],
        parts: Vec<Part>,
    }
    #[test]
    fn dimension_scale_is_translation_invariant() -> Result<()> {
        let mut p = [Vec3::ZERO; LANDMARK_COUNT];
        assert!(scale(&p).is_err());
        p[1] = Vec3::from(TEMPLATE_DIM) * 3.;
        assert!((scale(&p.map(|v| v + Vec3::Y))? - 3.).abs() < 1e-6);
        Ok(())
    }
    fn sample(root: &std::path::Path, name: &str) -> Result<(Vec<Vec3>, LocatorInputs, Reference)> {
        let d: Reference =
            serde_json::from_slice(&fs::read(root.join(format!("{name}.placement-v2.json")))?)?;
        let (points, l) = studio_inputs(root, name)?;
        assert_eq!(
            points,
            d.points.iter().copied().map(Vec3::from).collect::<Vec<_>>()
        );
        assert_eq!(
            [l.eye_pivot_l, l.eye_pivot_r],
            d.eyes.map(|v| Some(Vec3::from(v)))
        );
        Ok((points, l, d))
    }
    fn studio_inputs(root: &std::path::Path, name: &str) -> Result<(Vec<Vec3>, LocatorInputs)> {
        let path = root
            .join("workspace/models")
            .join(name)
            .join("annotations/faceit-landmarks.json");
        let (points, mut l) = crate::face::jaw_package::landmarks(&fs::read(path)?)?;
        let parts: Assigned =
            serde_json::from_slice(&fs::read(root.join(format!("{name}.parts.json")))?)?;
        l.eye_pivot_l = parts.eyes[0].map(Vec3::from).or(l.eye_pivot_l);
        l.eye_pivot_r = parts.eyes[1].map(Vec3::from).or(l.eye_pivot_r);
        for p in parts.parts {
            let slot = match p.group.as_str() {
                "faceit_tongue" => &mut l.tongue,
                "faceit_upper_teeth" => &mut l.upper_teeth,
                "faceit_lower_teeth" => &mut l.lower_teeth,
                _ => anyhow::bail!("未知部件"),
            };
            slot.get_or_insert_with(Vec::new)
                .extend(p.positions.into_iter().map(Vec3::from));
        }
        Ok((points, l))
    }
    #[test]
    #[ignore = "requires isolated Studio annotations and assigned parts"]
    fn studio_preview_poses() -> Result<()> {
        use crate::annotation::{face_annotation_points, lip_sides};
        use crate::face::{faceit::snapshot_document, jaw_package::preview_deform_bones};
        let root = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?);
        ensure!(root.join("snapshot.json").is_file());
        for name in ["role-1_export", "role-1", "nren-12_preview"] {
            let dir = root.join("workspace/models").join(name).join("annotations");
            let doc = snapshot_document(&fs::read(dir.join("faceit-landmarks.json"))?)?;
            let mut rows = face_annotation_points(&doc);
            rows.extend(lip_sides::snapshot_pair(&dir.join("lip-sides.json"))?);
            let (_, mut locators) = studio_inputs(&root, name)?;
            if name != "nren-12_preview" {
                locators.eye_pivot_l = None;
                locators.eye_pivot_r = None;
            }
            let before = rows.clone();
            let poses = preview_deform_bones(&rows, &locators).with_context(|| name)?;
            let layout = crate::face::control_rig::ControlLayout::fit(&rows, &locators)?;
            for name in layout.heads.keys() {
                let space = layout.space(name)?;
                assert!(
                    space.matrix.is_finite() && space.tail.is_finite() && space.roll.is_finite()
                );
                assert!(space.matrix.w_axis.truncate().distance(space.tail) > 0.);
            }
            if let Ok(dir) = std::env::var("FACEIT_CONTROL_COMPARE") {
                let points = crate::face::jaw_package::draft_points(&rows)?;
                let data: std::collections::BTreeMap<_, _> = layout
                    .heads
                    .keys()
                    .map(|n| {
                        let b = layout.space(n).unwrap();
                        (
                            n,
                            serde_json::json!([
                                b.matrix.to_cols_array(),
                                b.tail.to_array(),
                                b.roll
                            ]),
                        )
                    })
                    .collect();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}.json")),
                    serde_json::to_vec(
                        &serde_json::json!({"points":points.iter().map(|p|p.to_array()).collect::<Vec<_>>(),"bones":data,"left":locators.eye_pivot_l.map(|p|p.to_array()),"right":locators.eye_pivot_r.map(|p|p.to_array())}),
                    )?,
                )?;
            }
            assert_eq!(layout.heads.len(), 66 + 4 * 3);
            assert_eq!(layout.heads["c_jaw_target"], rows[0].position);
            assert_eq!(layout.heads["c_lips_corner.L"], rows[8].position);
            for pose in poses.iter().skip(1) {
                let h = layout
                    .handle(&Default::default(), &pose.label)
                    .context("控制器缺失")?;
                assert!(
                    h.start.is_finite() && h.end.is_finite() && h.start != h.end,
                    "{}",
                    pose.label
                );
                let axis = layout
                    .axis_handle(&Default::default(), &pose.label)
                    .context("缺少拾取轴")?;
                assert_eq!(
                    (axis.start, axis.end, axis.center),
                    (h.start, h.end, h.center)
                );
                assert!(axis.lines.is_empty());
                assert!(h.lines.iter().flatten().all(|v| v.is_finite()));
                if pose.label.starts_with("eyeLook") {
                    let mut c = crate::face::control_rig::Controls::default();
                    c.set_look_at([0.3, -0.1, 0.2, 0.75])?;
                    let tracked = layout.handle(&c, &pose.label).context("缺少眼神目标线框")?;
                    assert!(tracked.lines.len() > h.lines.len() + 2);
                    assert!(tracked.lines.iter().flatten().all(|v| v.is_finite()));
                }
            }
            assert_eq!(rows, before);
            assert_eq!(poses.len(), 53);
            assert_eq!(poses[0].label, "neutral");
            let base = &poses[0].lines;
            assert!(!base.is_empty());
            assert!(
                poses.iter().all(|p| p.lines.len() == base.len()
                    && p.lines.iter().flatten().all(|v| v.is_finite()))
            );
            let jaw = poses
                .iter()
                .find(|p| p.label == "jawOpen")
                .context("jawOpen")?;
            assert!(
                jaw.lines
                    .iter()
                    .flatten()
                    .zip(base.iter().flatten())
                    .any(|(a, b)| a.distance(*b) > 1e-4)
            );
            eprintln!("{name}: {} poses, {} bones", poses.len(), base.len());
            let file = crate::face::expression_file::ExpressionFile::parse(include_bytes!(
                "../../../../../../assets/faceit/arkit_expressions.face"
            ))?;
            assert!(
                poses[1..]
                    .iter()
                    .map(|p| p.label.as_str())
                    .eq(file.timeline().map(|(_, name, _)| name))
            );
            rows.reverse();
            assert_eq!(preview_deform_bones(&rows, &locators)?, poses);
            let lower = rows
                .iter_mut()
                .find(|p| p.index == 72)
                .context("下唇侧点")?;
            lower.position.z += 0.001;
            lower.edited = true;
            assert_ne!(preview_deform_bones(&rows, &locators)?[0].lines, *base);
            assert!(preview_deform_bones(&rows[1..], &locators).is_err());
            rows.push(rows[0].clone());
            assert!(preview_deform_bones(&rows, &locators).is_err());
            rows.pop();
            rows[0].position = Vec3::NAN;
            assert!(preview_deform_bones(&rows, &locators).is_err());
        }
        Ok(())
    }

    use super::super::ClassicConstraints;
    fn template(assets: &FaceItAssets) -> Result<ClassicConstraints> {
        ClassicConstraints::embedded(assets)
    }
    #[test]
    fn classic_template_defaults() -> Result<()> {
        let assets = FaceItAssets::load()?;
        let t = template(&assets)?;
        assert_eq!(t.properties().len(), 2);
        assert!(ClassicConstraints::parse(b"{}", &assets).is_err());
        Ok(())
    }
    fn check_stacks(graph: &[BoneInput], reference: &[BoneInput]) -> Result<()> {
        let mut peak = 0f64;
        let mut count = 0;
        for bone in graph {
            let expected = reference
                .iter()
                .find(|b| b.name == bone.name)
                .context("缺少参考骨")?;
            assert_eq!(bone.stack.len(), expected.stack.len());
            for (a, b) in bone.stack.iter().zip(&expected.stack) {
                let mut a = serde_json::to_value(a)?;
                let b = serde_json::to_value(b)?;
                for k in ["tail", "length"] {
                    if let Some(value) = b.get(k) {
                        peak = peak.max(
                            (a[k].as_f64().context("缺少距离")?
                                - value.as_f64().context("参考距离无效")?)
                            .abs(),
                        );
                        a[k] = value.clone();
                    }
                }
                assert_eq!(a, b, "{}", bone.name);
                count += 1;
            }
        }
        println!("constraints {count} distance peak {peak}");
        ensure!(peak < 1e-5, "约束距离超差");
        Ok(())
    }
    #[test]
    #[ignore = "requires isolated placement samples"]
    fn classic_rest_matrices() -> Result<()> {
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let mut ok = true;
        for name in ["nren-12_preview", "role-1_export", "role-1"] {
            let (points, l, d) = sample(&root, name)?;
            let expected: HashMap<_, _> = d
                .bones
                .iter()
                .map(|b| (b.name.clone(), (b.rest, b.parent_rest)))
                .collect();
            let assets = FaceItAssets::load()?;
            let t = template(&assets)?;
            assert_eq!(t.properties(), &d.properties);
            let (rig, graph) = t.fit(&assets, &points, &l)?;
            let stacks_check = check_stacks(&graph, &d.bones);
            if let Err(error) = stacks_check {
                println!("{name} {error}");
                ok = false;
            }
            for local in [false, true] {
                let mut errors = Vec::new();
                for b in &graph {
                    let (r, p) = expected[&b.name];
                    let (a, e) = if local {
                        assert_eq!(p.is_some(), b.parent_rest.is_some());
                        let Some(p) = p else { continue };
                        (b.parent_rest.unwrap(), p)
                    } else {
                        (b.rest, r)
                    };
                    let peak = a
                        .iter()
                        .zip(e)
                        .map(|(x, y)| (x - y).abs())
                        .fold(0f32, f32::max);
                    errors.push((peak, &b.name));
                }
                errors.sort_by(|a, b| b.0.total_cmp(&a.0));
                println!(
                    "{name} local={local} outside {} {:?}",
                    errors.iter().filter(|e| e.0 >= 1e-5).count(),
                    &errors[..4]
                );
                ok &= errors[0].0 < 1e-5;
            }
            let applied = rig.classic_bind_segments(graph, t.properties())?;
            let peak = applied
                .iter()
                .flat_map(|(key, v)| {
                    [0, 1].map(|i| Vec3::from(v[i]).distance(Vec3::from(d.applied[key][i])))
                })
                .fold(0f32, f32::max);
            println!("{name} native applied {peak}");
            ok &= peak < 1e-5;
        }
        ensure!(ok, "自主静止骨架超差");
        Ok(())
    }
    #[test]
    #[ignore = "requires isolated Studio landmarks and part assignments"]
    fn classic_binding_palette() -> Result<()> {
        use crate::face::morph_bake::ClassicBinding;
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let assets = FaceItAssets::load()?;
        let template = template(&assets)?;
        for name in ["nren-12_preview", "role-1_export", "role-1"] {
            let (points, locators) = studio_inputs(&root, name)?;
            let binding = ClassicBinding::fit(&assets, &template, &points, &locators)?;
            let palette = binding.palette();
            assert!(palette.windows(2).all(|w| w[0] < w[1]));
            for (left, bone) in [(true, "DEF_eye.L"), (false, "DEF_eye.R")] {
                let rows = binding.eyeball(left, 3);
                if palette.iter().any(|n| n == bone) {
                    assert_eq!(rows?.len(), 3);
                } else {
                    assert!(rows.is_err());
                }
            }
            assert!(binding.eyeball(true, 0).is_err());
            assert!(binding.head(&[], &[]).is_err());
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires isolated placement and bake snapshots"]
    fn applied_from_reference_endpoints() -> Result<()> {
        #[derive(Deserialize)]
        struct Sample {
            bones: Vec<BoneInput>,
        }
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let name = env::var("FACEIT_APPLIED_MODEL")?;
        let expected: Sample = serde_json::from_slice(&fs::read(env::var("FACEIT_BAKE_SAMPLE")?)?)?;
        let (points, locators, reference) = sample(&root, &name)?;
        let assets = FaceItAssets::load()?;
        let (mut rig, graph) = template(&assets)?.fit(&assets, &points, &locators)?;
        let stacks = graph
            .iter()
            .map(|b| (b.name.clone(), b.stack.clone()))
            .collect();
        let (_, pose) = rig.classic_neutral(graph, &reference.properties)?;
        // Isolate the pose-as-rest conversion from upstream endpoint rounding.
        for b in rig.bones.iter_mut().filter(|b| !b.removed) {
            [b.head, b.tail] = reference.pose[&b.name];
        }
        let reconstructed = rig.applied_rest_graph(&pose, stacks)?;
        let mut errors = Vec::new();
        assert_eq!(expected.bones.len(), reconstructed.len());
        for b in &reconstructed {
            let r = expected
                .bones
                .iter()
                .find(|r| r.name == b.name)
                .context("缺少参考骨")?;
            let peak = b
                .rest
                .iter()
                .zip(r.rest)
                .map(|(a, b)| (a - b).abs())
                .fold(0f32, f32::max);
            errors.push((peak, &b.name));
        }
        errors.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("reference endpoints peak {:?}", &errors[..3]);
        ensure!(errors[0].0 < 1e-5, "参考端点重建超差");
        Ok(())
    }
    include!("classic_batch_samples.rs");

    impl PlacedRig {
        pub(crate) fn reference_stages(
            root: &std::path::Path,
            name: &str,
        ) -> Result<[BindSegments; 3]> {
            let (points, locators, reference) = sample(root, name)?;
            let assets = FaceItAssets::load()?;
            let mut rig = place_classic_edit(&assets, &points, &locators)?;
            for b in rig.bones.iter_mut().filter(|b| !b.removed) {
                [b.head, b.tail] = reference.edit[&b.name]
                    .map(|p| (Vec3::from(p) * Vec3::from(reference.scale)).to_array());
            }
            let neutral = rig.classic_bind_segments(reference.bones, &reference.properties)?;
            Ok([neutral, reference.pose, reference.applied])
        }
        pub(crate) fn sample_binding(
            root: &std::path::Path,
            name: &str,
        ) -> Result<(PlacedRig, Vec<Vec3>, crate::face::jaw_heat::BindModifier)> {
            let (points, l) = studio_inputs(root, name)?;
            let assets = FaceItAssets::load()?;
            let t = template(&assets)?;
            let (rig, graph) = t.fit_applied(&assets, &points, &l)?;
            let modifier = PoseGraph::compile(graph)?.classic_bind_modifier(t.properties())?;
            Ok((rig, points, modifier))
        }
        pub(crate) fn sample_applied(root: &std::path::Path, name: &str) -> Result<Vec<BoneInput>> {
            let (points, l) = studio_inputs(root, name)?;
            let assets = FaceItAssets::load()?;
            Ok(template(&assets)?.fit_applied(&assets, &points, &l)?.1)
        }
        pub(crate) fn sample_bind_segments(
            root: &std::path::Path,
            name: &str,
        ) -> Result<BindSegments> {
            let (points, l) = studio_inputs(root, name)?;
            let assets = FaceItAssets::load()?;
            let t = template(&assets)?;
            let (rig, graph) = t.fit(&assets, &points, &l)?;
            rig.classic_bind_segments(graph, t.properties())
        }
    }
    #[test]
    #[ignore = "requires isolated --snapshot-parts --placement and --lip-stages snapshots"]
    fn classic_lip_constraint_stages() -> Result<()> {
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let assets = FaceItAssets::load()?;
        for model in ["nren-12_preview", "role-1", "role-1_export"] {
            let (points, locators, reference) = sample(&root, model)?;
            let rig = place_classic_edit(&assets, &points, &locators)?;
            let owner = "lip.B.R.001";
            let index = reference
                .bones
                .iter()
                .position(|b| b.name == owner)
                .context("缺下唇骨")?;
            let steps = &reference.bones[index].stack;
            ensure!(steps.len() == 4, "下唇约束数量变化");
            let expected = Vec3::from(reference.pose[owner][0]);
            let stages: [HashMap<String, [f32; 16]>; 5] =
                serde_json::from_slice(&fs::read(root.join(format!("{model}.lip-stages.json")))?)?;
            ensure!(
                stages[4][owner][12..15] == expected.to_array(),
                "下唇参考样本不匹配"
            );
            for (count, stage) in stages.iter().enumerate() {
                let mut graph = reference.bones.clone();
                graph[index].stack.truncate(count);
                let (_, matrices) = rig.classic_neutral(graph, &reference.properties)?;
                for bone in ["MCH-jaw_master.001", "lips.R", "lip.B", owner] {
                    let id = reference
                        .bones
                        .iter()
                        .position(|b| b.name == bone)
                        .context("缺少约束输入骨")?;
                    let delta = matrices[id] - glam::Mat4::from_cols_array(&stage[bone]);
                    let head = delta.w_axis.truncate();
                    let linear = glam::Mat3::from_mat4(delta)
                        .to_cols_array()
                        .into_iter()
                        .map(f32::abs)
                        .fold(0., f32::max);
                    if count == 0 || bone == owner {
                        println!("{model} {bone} step={count} linear={linear:e} head={head:?}");
                    }
                    ensure!(
                        delta.is_finite() && linear < 1e-5 && head.length() < 1e-5,
                        "{model} {bone} 第 {count} 步矩阵超差"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires isolated --snapshot-parts --placement samples"]
    fn classic_edit_segments() -> Result<()> {
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let mut ok = true;
        for name in ["nren-12_preview", "role-1_export", "role-1"] {
            let (points, l, d) = sample(&root, name)?;
            let rig = place_classic_edit(&FaceItAssets::load()?, &points, &l)?;
            let mut errors = Vec::new();
            for b in rig.bones.iter().filter(|b| !b.removed) {
                let expected = d.edit.get(&b.name).context("原版缺骨")?;
                let diff = |i: usize, p: [f32; 3]| {
                    Vec3::from(p).distance(Vec3::from(expected[i]) * Vec3::from(d.scale))
                };
                errors.push((diff(0, b.head).max(diff(1, b.tail)), &b.name));
            }
            assert_eq!(errors.len(), d.edit.len());
            errors.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!(
                "{name} scale {} vs {} bones {} outside {} worst {:?}",
                rig.similarity.scale,
                d.scale[0],
                errors.len(),
                errors.iter().filter(|e| e.0 >= 1e-5).count(),
                &errors[..6]
            );
            ok &= errors[0].0 < 1e-5;
            let segments = rig.classic_bind_segments(d.bones, &d.properties)?;
            assert_eq!(segments.len(), d.applied.len());
            let mut applied = Vec::new();
            for (key, endpoints) in &segments {
                let expected = d.applied.get(key).context("原版应用姿态后缺骨")?;
                let diff = (0..2)
                    .map(|i| Vec3::from(endpoints[i]).distance(Vec3::from(expected[i])))
                    .fold(0f32, f32::max);
                applied.push((diff, key));
            }
            applied.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!(
                "{name} applied outside {} worst {:?}",
                applied.iter().filter(|e| e.0 >= 1e-5).count(),
                &applied[..5]
            );
            ok &= applied[0].0 < 1e-5;
        }
        ensure!(ok, "编辑态骨段超差");
        Ok(())
    }
}
