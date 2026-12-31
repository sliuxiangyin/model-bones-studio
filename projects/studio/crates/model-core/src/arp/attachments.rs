//! 身体挂件只改变运行时顶点，不写对象分类、身体标注或表情数据。
use super::body_export::{BodyExport, top4_rows};
use super::weight_mesh::VGroupMesh;
use super::weight_transfer::{VertMapping, transfer_vgroup_weights};
use crate::face::parts::{PartClassification, PartKind};
use crate::loader::{LoadedCharacter, MeshPart};
use crate::project::{self, Group};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    Auto,
    Surface,
    Rigid(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Plan {
    pub signature: String,
    pub selected: BTreeMap<String, Mode>,
    #[serde(default = "default_resolution")]
    pub voxel_resolution: i32,
}

pub(super) fn default_resolution() -> i32 {
    7
}

pub fn eligible(kind: PartKind) -> bool {
    matches!(
        kind,
        PartKind::Cloth | PartKind::Shoe | PartKind::Hair | PartKind::Rigid | PartKind::Unknown
    )
}

pub fn key(c: &PartClassification) -> String {
    format!("{}:{}", c.primitive, c.node)
}

impl Plan {
    pub fn suggested(signature: &str, classes: &[PartClassification]) -> Self {
        let selected = classes
            .iter()
            .filter(|c| matches!(c.kind, PartKind::Cloth | PartKind::Shoe))
            .map(|c| (key(c), Mode::Auto))
            .collect();
        Self {
            signature: signature.into(),
            voxel_resolution: default_resolution(),
            selected,
        }
    }

    pub fn read(model: &Path, draft: bool) -> Result<Option<Self>> {
        let name = if draft {
            "body-binding-draft.json"
        } else {
            "body-binding.json"
        };
        let path = project::paths_for(model)?.file(Group::Skin, name);
        if !path.try_exists()? {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&fs::read(path)?)?))
    }

    pub fn save(&self, model: &Path, draft: bool) -> Result<()> {
        let paths = project::paths_for(model)?;
        let dir = paths.ensure_group(Group::Skin)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if draft {
            return project::write_atomic(&dir.join("body-binding-draft.json"), &bytes);
        }
        let file = dir.join("body-binding.json");
        if file.try_exists()? {
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos();
            let backup = paths
                .ensure_group(Group::Backups)?
                .join(format!("body-binding-{id}.json"));
            project::write_atomic(&backup, &fs::read(&file)?)?;
        }
        project::write_atomic(&file, &bytes)
    }

    pub fn validate(&self, signature: &str, classes: &[PartClassification]) -> Result<()> {
        ensure!(
            (6..=8).contains(&self.voxel_resolution),
            "Studio 支持 Sharp 体素分辨率 6、7、8"
        );
        ensure!(self.signature == signature, "挂件网格已变化，请重新核对");
        for name in self.selected.keys() {
            let mut matches = classes.iter().filter(|c| key(c) == *name);
            let c = matches.next().context("挂件已不存在")?;
            ensure!(
                matches.next().is_none() && eligible(c.kind),
                "挂件身份重复或已受保护：{name}"
            );
        }
        Ok(())
    }
}

type Rows = (Vec<[u16; 4]>, Vec<[f32; 4]>);
fn surface(c: &LoadedCharacter, body: &BodyExport, points: Vec<glam::Vec3>) -> Result<Rows> {
    let mut source = VGroupMesh::new(c.body_mesh.positions.clone());
    source.groups = body.bones.iter().map(|b| b.name.clone()).collect();
    for (i, row) in source.memberships.iter_mut().enumerate() {
        for (&bone, &weight) in body.joints[i].iter().zip(&body.weights[i]) {
            if weight > 0.0 {
                row.push((bone as usize, weight));
            }
        }
    }
    let faces: Vec<_> = c.body_mesh.triangles.iter().map(|f| f.to_vec()).collect();
    let mut dst = VGroupMesh::new(points);
    transfer_vgroup_weights(&source, &faces, &mut dst, VertMapping::PolyInterpNearest)?;
    ensure!(
        dst.memberships
            .iter()
            .all(|r| r.iter().any(|(_, w)| w.is_finite() && *w > 0.)),
        "挂件表面权重为空"
    );
    top4_rows(
        &dst.memberships,
        &(0..source.groups.len()).collect::<Vec<_>>(),
        0,
    )
}

fn solve(c: &LoadedCharacter, part: &MeshPart, body: &BodyExport, mode: &Mode) -> Result<Rows> {
    let start = part.vertex_start;
    let end = start + part.vertex_count;
    ensure!(
        part.vertex_count > 0 && !part.is_body && end <= c.vertices.len(),
        "无效挂件范围"
    );
    if let Mode::Rigid(name) = mode {
        let id = body
            .bones
            .iter()
            .position(|b| b.name == *name)
            .context("挂接目标骨已不存在")?;
        return Ok((
            vec![[u16::try_from(id)?; 4]; part.vertex_count],
            vec![[1., 0., 0., 0.]; part.vertex_count],
        ));
    }
    let points = c.vertices[start..end]
        .iter()
        .map(|v| crate::face_bones::glb_point_to_sha(v.position.into()))
        .collect();
    if *mode == Mode::Surface {
        return surface(c, body, points);
    }
    anyhow::bail!("自动挂件应随身体联合绑定")
}

pub struct Editor {
    pub confirmed: Plan,
    pub path: std::path::PathBuf,
    pub plan: Plan,
    pub note: String,
    pub expanded: std::collections::BTreeSet<usize>,
    pub focus: Option<(usize, Option<usize>)>,
    pub menu: Option<Picker>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Picker {
    Mode,
    Bone,
}

impl Editor {
    pub fn load(path: &Path, signature: &str, classes: &[PartClassification]) -> Self {
        let mut plan = Plan::suggested(signature, classes);
        let mut note = "自动预选衣鞋，其他对象可直接勾选".to_string();
        for draft in [true, false] {
            match Plan::read(path, draft) {
                Ok(None) => continue,
                Ok(Some(saved)) if saved.signature == signature => {
                    plan = saved;
                    note = if draft
                        && Plan::read(path, false).ok().flatten().as_ref() != Some(&plan)
                    {
                        "已恢复身体部件草稿，尚未应用"
                    } else {
                        "已恢复绑定选择"
                    }
                    .into();
                }
                Ok(_) => note = "网格已变，请重新核对挂件".into(),
                Err(e) => note = format!("读取挂件设置失败：{e}"),
            }
            break;
        }
        if let Ok(paths) = project::paths_for(path) {
            let error = paths.file(Group::Skin, "body-binding-error.txt");
            if let Ok(message) = fs::read_to_string(error) {
                if !message.is_empty() {
                    note = message;
                }
            }
        }
        Self {
            path: path.to_owned(),
            confirmed: Plan::read(path, false)
                .ok()
                .flatten()
                .filter(|p| p.signature == signature)
                .unwrap_or_else(|| Plan {
                    signature: signature.into(),
                    voxel_resolution: default_resolution(),
                    selected: Default::default(),
                }),
            plan,
            note,
            expanded: Default::default(),
            focus: None,
            menu: None,
        }
    }
}

pub(super) type Staged = (usize, Vec<[u16; 4]>, Vec<[f32; 4]>);

pub(super) fn resolve(input: &Path, c: &LoadedCharacter, force: bool) -> Result<super::body_source::BoundBody> {
    let bind_selected = |plan: Option<&Plan>| super::body_source::bind_selected(input, c, plan, force);
    let dir = project::paths_for(input)?.group(Group::Skin);
    let last = dir.join("body-binding-last-good.json");
    let error = dir.join("body-binding-error.txt");
    let result = Plan::read(input, false).and_then(|plan| {
        let Some(plan) = plan else { return Ok(None) };
        let bound = bind_selected(Some(&plan))?;
        Ok(Some((plan, bound)))
    });
    match result {
        Ok(None) => bind_selected(None),
        Ok(Some((plan, bound))) => {
            let bytes = serde_json::to_vec_pretty(&plan)?;
            if fs::read(&last).ok().as_ref() != Some(&bytes) {
                project::write_atomic(&last, &bytes)?;
            }
            if error.try_exists()? {
                project::write_atomic(&error, b"")?;
            }
            Ok(bound)
        }
        Err(err) => {
            let restored = fs::read(last)
                .ok()
                .and_then(|b| serde_json::from_slice::<Plan>(&b).ok())
                .and_then(|p| bind_selected(Some(&p)).ok());
            let status = if restored.is_some() {
                "已恢复上次挂件方案"
            } else {
                "保留原始绑定"
            };
            let message = format!("挂件未生效，{status}：{err:#}");
            eprintln!("{message}");
            project::write_atomic(&error, message.as_bytes())?;
            let mut bound = match restored {
                Some(previous) => previous,
                None => bind_selected(None)?,
            };
            bound.attachment_error = Some(message);
            Ok(bound)
        }
    }
}

pub(super) fn stage(
    plan: &Plan,
    c: &LoadedCharacter,
    body: &BodyExport,
    staged: &mut Vec<Staged>,
) -> Result<()> {
    for (part, class) in c.parts.iter().zip(&c.classifications) {
        let Some(mode) = plan.selected.get(&key(class)) else {
            continue;
        };
        ensure!(
            part.node == class.node && part.primitive == class.primitive,
            "挂件顺序已变"
        );
        if *mode == Mode::Auto {
            continue;
        }
        let (j, w) =
            solve(c, part, body, mode).with_context(|| format!("挂件 {} 绑定失败", part.node))?;
        ensure!(
            j.len() == part.vertex_count
                && w.len() == j.len()
                && j.iter().flatten().all(|&b| (b as usize) < body.bones.len()),
            "挂件关节无效"
        );
        ensure!(
            w.iter()
                .all(|row| row.iter().all(|v| v.is_finite() && *v >= 0.)
                    && (row.iter().sum::<f32>() - 1.).abs() < 1e-4),
            "挂件权重无效"
        );
        staged.push((part.vertex_start, j, w));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires an isolated model copy with clothing"]
    fn audit_selected_plan() -> Result<()> {
        let path = crate::runtime::test_model_path()?;
        let mut c = crate::loader::load_glb(&path)?;
        let plan = Plan::read(&path, false)?.ok_or_else(|| anyhow::anyhow!("需要已保存的方案"))?;
        for class in &c.classifications {
            if let Some(mode) = plan.selected.get(&key(class)) {
                eprintln!("{} {:?} {mode:?}", key(class), class.kind);
            }
        }
        super::super::runtime::attach_with_plan(&path, &mut c, Some(&plan))?;
        if let Some(reference) = std::env::var_os("ARP_ATTACHMENT_REFERENCE") {
            compare_runtime_weights(&c, &plan, Path::new(&reference))?;
        }
        Ok(())
    }

    // Blender has one vertex block per object. GLB material primitives may
    // each carry a copy of that block, including rows with more than four bones.
    fn compare_runtime_weights(c: &LoadedCharacter, plan: &Plan, path: &Path) -> Result<()> {
        let rows: Vec<Vec<(String, f32)>> = serde_json::from_slice(&fs::read(path)?)?;
        let mut body = 0;
        let mut offset = c.body_mesh.positions.len();
        let mut objects = BTreeMap::new();
        let mut checked = 0;
        let mut extended = 0;
        let mut peak = 0.0_f32;
        for (part, class) in c.parts.iter().zip(&c.classifications) {
            let (first, runtime) = if part.is_body {
                let start = body;
                body += part.vertex_count;
                (start, start)
            } else if matches!(plan.selected.get(&key(class)), Some(Mode::Auto)) {
                let (start, count) = *objects.entry(part.source_node).or_insert_with(|| {
                    let start = offset;
                    offset += part.vertex_count;
                    (start, part.vertex_count)
                });
                ensure!(count == part.vertex_count, "{}: inconsistent material block", part.node);
                (start, c.body_mesh.positions.len() + part.vertex_start)
            } else { continue };
            for j in 0..part.vertex_count {
                let row = rows.get(first + j).context("missing Blender row")?;
                let sum: f32 = row.iter().map(|x| x.1).sum();
                ensure!(sum.is_finite() && sum > 0.0 && row.iter().all(|x| x.1 >= 0.0));
                let vertex = &c.vertices[part.vertex_start + j];
                let slots = vertex.joints.map(|i| i as usize).into_iter().zip(vertex.weights);
                let actual: Vec<_> = match c.full_skin.get(&(runtime + j)) {
                    Some(full) => { extended += usize::from(full.len() > 4); full.clone() }
                    None => slots.filter(|x| x.1 > 0.0).collect(),
                };
                let mut expected = BTreeMap::new();
                for (name, weight) in row.iter().filter(|x| x.1 > 0.0) {
                    ensure!(expected.insert(name, weight / sum).is_none());
                }
                for (bone, weight) in actual {
                    let name = &c.skeleton.bones[bone].name;
                    let Some(reference) = expected.remove(name) else {
                        anyhow::bail!("{} {j}: unexpected {name}", part.node);
                    };
                    let diff = (weight - reference).abs();
                    ensure!(diff <= 1e-5, "{} {j}: {name} error {diff}", part.node);
                    peak = peak.max(diff);
                }
                ensure!(expected.is_empty(), "{} {j}: missing {expected:?}", part.node);
                checked += 1;
            }
        }
        ensure!(!objects.is_empty() && body == c.body_mesh.positions.len() && offset == rows.len());
        eprintln!("Blender runtime rows {checked}, extended {extended}, peak {peak}");
        Ok(())
    }

    #[test]
    #[ignore = "requires an isolated accessory test workspace"]
    fn isolated_accessory_binding() -> Result<()> {
        let path =
            std::path::PathBuf::from(std::env::var("ARP_ATTACHMENT_TEST")?).canonicalize()?;
        let dir = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?)
            .canonicalize()?;
        ensure!(
            path.starts_with(&dir) && dir.components().any(|s| s.as_os_str() == "tests"),
            "需要隔离工程"
        );
        ensure!(Plan::read(&path, false)?.is_none(), "请提供空测试工程");
        let mut c = crate::loader::load_glb(&path)?;
        let mut plan = if let Some(draft) = Plan::read(&path, true)? {
            ensure!(draft.signature == c.part_signature, "测试草稿与模型不符");
            ensure!(
                draft.selected.values().any(|m| matches!(m, Mode::Auto)),
                "测试草稿缺少 Auto 挂件"
            );
            draft
        } else {
            let mut plan = Plan::suggested(&c.part_signature, &c.classifications);
            ensure!(plan.selected.len() >= 3, "需要至少三个衣鞋部件");
            let keys: Vec<_> = plan.selected.keys().cloned().collect();
            plan.selected
                .insert(keys[0].clone(), Mode::Rigid("head.x".into()));
            plan.selected.insert(keys[1].clone(), Mode::Surface);
            plan
        };
        plan.save(&path, true)?;
        ensure!(Plan::read(&path, false)?.is_none(), "草稿泄漏");
        let clock = std::time::Instant::now();
        eprintln!("baseline start");
        super::super::runtime::attach_runtime_rig(&path, &mut c)?;
        eprintln!("baseline {:?}", clock.elapsed());
        let before: Vec<_> = c.vertices.iter().map(|v| (v.joints, v.weights)).collect();
        let mut after = crate::loader::load_glb(&path)?;
        super::super::runtime::attach_with_plan(&path, &mut after, Some(&plan))?;
        ensure!(Plan::read(&path, false)?.is_none(), "预计算提前确认");
        plan.save(&path, false)?;
        let mut reopened = crate::loader::load_glb(&path)?;
        super::super::runtime::attach_runtime_rig(&path, &mut reopened)?;
        ensure!(
            after
                .vertices
                .iter()
                .zip(&reopened.vertices)
                .all(|(a, b)| a.joints == b.joints && a.weights == b.weights),
            "重新打开与即时绑定结果不一致"
        );
        ensure!(
            after.full_skin == reopened.full_skin,
            "重开后完整权重发生变化"
        );
        let mut changed = 0;
        for (p, class) in after.parts.iter().zip(&after.classifications) {
            if p.is_body && plan.selected.values().any(|m| matches!(m, Mode::Auto)) {
                continue; // 身体也参与联合体素化，允许权重随方案改变。
            }
            let range = p.vertex_start..p.vertex_start + p.vertex_count;
            let count = range
                .filter(|&i| before[i] != (after.vertices[i].joints, after.vertices[i].weights))
                .count();
            if let Some(mode) = plan.selected.get(&key(class)) {
                println!("{} {mode:?} changed {count}/{}", p.node, p.vertex_count);
                ensure!(count > 0, "挂件未生效");
                changed += 1;
            } else {
                ensure!(count == 0, "未选对象发生变化");
            }
        }
        ensure!(changed == plan.selected.len(), "挂件遗漏");
        eprintln!("reopened {:?}", clock.elapsed());
        if let Some(path) = std::env::var_os("ARP_VOXEL_DUMP") {
            let path = std::path::PathBuf::from(path);
            std::fs::copy(&path, path.with_extension("joint.json"))?;
        }
        plan.selected.clear();
        // Restore the initial unconfigured bind, including its finger-dependent depth.
        plan.voxel_resolution = super::super::body_source::unconfigured_depth(&path, &c);
        plan.save(&path, false)?;
        let mut reset = crate::loader::load_glb(&path)?;
        super::super::runtime::attach_runtime_rig(&path, &mut reset)?;
        ensure!(
            before
                .iter()
                .copied()
                .eq(reset.vertices.iter().map(|v| (v.joints, v.weights))),
            "撤选未还原"
        );
        ensure!(reset.full_skin == c.full_skin, "撤选未恢复完整权重");
        Ok(())
    }

    #[test]
    #[ignore = "requires a fresh isolated project and a valid Auto attachment draft"]
    fn failed_plan_reports_actual_binding() -> Result<()> {
        let model = crate::runtime::test_model_path()?.canonicalize()?;
        let work = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?)
            .canonicalize()?;
        ensure!(model.starts_with(&work) && work.components().any(|s| s.as_os_str() == "tests"));
        let dir = project::paths_for(&model)?.group(Group::Skin);
        let last = dir.join("body-binding-last-good.json");
        ensure!(!last.try_exists()? && Plan::read(&model, false)?.is_none());
        let plan = Plan::read(&model, true)?.context("需要测试草稿")?;
        ensure!(plan.selected.values().any(|mode| matches!(mode, Mode::Auto)));
        let mut invalid = plan.clone();
        invalid.signature.push_str("-mismatch");
        let check = || super::super::runtime::run_runtime_check(&model);

        invalid.save(&model, false)?;
        let first = check()?;
        ensure!(!first.passed && first.summary.applied_plan.is_none());
        ensure!(first.summary.attachment_error.is_some() && !last.try_exists()?);
        ensure!(first.report.contains("挂件方案 FAIL") && first.report.contains("未应用挂件方案"));

        plan.save(&model, false)?;
        let good = check()?;
        ensure!(good.summary.applied_plan.as_ref() == Some(&plan));
        ensure!(good.summary.attachment_error.is_none() && good.weights_passed);
        ensure!(good.report.contains("Auto SHARP") && good.report.contains("挂件方案 pass"));
        let saved = fs::read(&last)?;

        invalid.save(&model, false)?;
        let restored = check()?;
        ensure!(!restored.passed && restored.weights_passed);
        ensure!(restored.summary.applied_plan.as_ref() == Some(&plan));
        ensure!(restored.summary.attachment_error.is_some());
        ensure!(restored.report.contains("已恢复上次挂件方案") && restored.report.contains("挂件方案 FAIL"));
        ensure!(restored.report.contains("Auto SHARP") && restored.pending_passed == good.pending_passed);
        ensure!(fs::read(&last)? == saved && Plan::read(&model, false)? == Some(invalid));

        plan.save(&model, false)?;
        let repaired = check()?;
        ensure!(repaired.summary.attachment_error.is_none() && repaired.passed == good.passed);
        ensure!(fs::read(dir.join("body-binding-error.txt"))?.is_empty());
        Ok(())
    }

    #[test]
    fn unknown_is_optional_and_face_is_protected() {
        let classes: Vec<_> = [
            PartKind::Cloth,
            PartKind::Shoe,
            PartKind::Unknown,
            PartKind::Body,
            PartKind::Tongue,
            PartKind::Eyeball,
        ]
        .into_iter()
        .enumerate()
        .map(|(primitive, kind)| PartClassification {
            node: "same".into(),
            primitive,
            kind,
            bone: None,
            confidence: 0.6,
            confirmed: false,
            note: String::new(),
            manual: false,
        })
        .collect();
        let mut p = Plan::suggested("a", &classes);
        assert_eq!(p.selected.len(), 2);
        p.selected.clear();
        p.selected.insert(key(&classes[2]), Mode::Surface);
        assert!(p.validate("a", &classes).is_ok());
        assert!(p.validate("b", &classes).is_err());
        for c in &classes[3..] {
            p.selected.insert(key(c), Mode::Auto);
            assert!(p.validate("a", &classes).is_err());
            p.selected.remove(&key(c));
        }
        assert_eq!(
            serde_json::from_slice::<Plan>(&serde_json::to_vec(&p).unwrap()).unwrap(),
            p
        );
    }
}
