//! Save edited body/face annotations and automatically recompute the
//! downstream binding data (body skeleton + weights, face rig + weights +
//! re-anchored pose table + baked morphs).
//!
//! Runs on a background thread started from `begin_annotation_save`. All files
//! that may be replaced are snapshotted first; on any failure the snapshot is
//! restored and a previously reloaded body renderer is rolled back too.

mod rollback;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, ensure};
use model_core::annotation::{AnnotationPoint, AnnotationSet};
use model_core::face::faceit_weights::WeightInputs;
use model_core::face::pose_bake::{PoseTable, ReanchorContext};
use model_core::face::rig_fit;

use crate::render::RenderCommand;
use crate::render::backend::sculpt::StudioSculpt;
use crate::{faceit_landmarks, loader, runtime};

pub(crate) type LiveSculpt = Arc<Mutex<StudioSculpt>>;


/// 面部链路产物，全部落在工作目录的工程里。
pub(crate) fn face_artifact(model: &Path, suffix: &str) -> Result<PathBuf> {
    use crate::project::{Group, files};
    let (group, name) = match suffix {
        "rig" => (Group::Rig, files::FACEIT_RIG),
        "weights" => (Group::Skin, files::FACEIT_WEIGHTS),
        "pose_reanchored" => (Group::Rig, files::FACEIT_POSE_REANCHORED),
        "morphs" => (Group::Morphs, files::FACEIT_MORPHS),
        other => anyhow::bail!("未知的面部产物 {other}"),
    };
    crate::project::data_path(model, group, name)
}

/// 手动修形工程文件。
fn sculpt_artifact(model: &Path) -> Result<PathBuf> {
    crate::project::data_path(model, crate::project::Group::Morphs, crate::project::files::SCULPT)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(&temp, bytes).with_context(|| format!("写入 {} 失败", temp.display()))?;
    crate::cli::generate::replace_file(&temp, path)
        .with_context(|| format!("替换 {} 失败", path.display()))?;
    Ok(())
}

pub(crate) fn request_body_reload(command_tx: &mpsc::Sender<RenderCommand>) -> Result<String> {
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    command_tx
        .send(RenderCommand::ReloadBody { reply: reply_tx })
        .map_err(|_| anyhow!("渲染线程已退出，无法重算身体骨架"))?;
    match reply_rx.recv_timeout(Duration::from_secs(180)) {
        Ok(Ok(note)) => Ok(note),
        Ok(Err(error)) => Err(anyhow!(error)),
        Err(error) => Err(anyhow!("等待身体骨架重算超时或中断：{error}")),
    }
}

#[derive(Default)]
pub(crate) struct Draft {
    pub body_detected: bool,
    pub notes: crate::app::hand_editor::Notes,
    pub face: Option<faceit_landmarks::FaceItLandmarks>,
    pub parts: Option<crate::app::parts::PartSavePlan>,
    pub baseline: Vec<AnnotationPoint>,
}

/// Keep the untouched side's raw points: loading already centres joints in the mesh.
fn save_hand_changes(
    model: &Path,
    signature: &str,
    points: &[AnnotationPoint],
    baseline: &[AnnotationPoint],
) -> Result<()> {
    use crate::annotation::FINGER_CHAINS;
    use crate::hand_bones::{HandPoints, load_sidecar, save_sidecar};
    let signature = u64::from_str_radix(signature, 16)?;
    let mut hands = load_sidecar(model, signature).0.unwrap_or_default();
    let mut changed = false;
    for (side, slot) in [&mut hands.left, &mut hands.right].into_iter().enumerate() {
        let chains = &FINGER_CHAINS[side * 5..side * 5 + 5];
        let get = |name: &str| {
            points
                .iter()
                .find(|p| p.set == AnnotationSet::Body && p.name == name && p.valid)
        };
        let Some(wrist) = get(chains[0][0]) else {
            continue;
        };
        let mut raw = [wrist.position; 21];
        let mut count = 0;
        for id in chains.iter().flat_map(|c| &c[1..]) {
            if let Some(p) = get(id) {
                count += 1;
                raw[count] = p.auto_position;
            }
        }
        if count == 0 {
            continue;
        }
        ensure!(
            count == 20 && raw.iter().all(|p| p.is_finite()),
            "手部标注不完整"
        );
        // An explicit retry changes the automatic baseline; a drag changes only position.
        let retry = chains.iter().flat_map(|c| &c[1..]).any(|id| {
            get(id).is_some_and(|p| {
                baseline
                    .iter()
                    .find(|b| b.key == p.key)
                    .is_some_and(|b| b.auto_position != p.auto_position)
            })
        });
        if slot.is_none() || retry {
            *slot = Some(HandPoints { points: raw });
            changed = true;
        }
    }
    if changed {
        save_sidecar(model, signature, &hands, vec![])?;
    }
    Ok(())
}

fn save_body(
    model: &Path,
    points: &[AnnotationPoint],
    next: &str,
    draft: &Draft,
    snapshot: &mut rollback::Snapshot,
) -> Result<()> {
    let hands = crate::hand_bones::sidecar_path(model)?;
    snapshot.track_atomic(&hands)?;
    save_hand_changes(model, next, points, &draft.baseline)
        .with_context(|| format!("写回手部关节 {}", hands.display()))?;
    let refreshed: Vec<_> = if draft.body_detected {
        points
            .iter()
            .filter(|p| {
                p.set == AnnotationSet::Body
                    && !p.edited
                    && !crate::annotation::is_finger_marker(&p.name)
                    && !matches!(p.name.as_str(), "jaw" | "eye_l" | "eye_r")
                    && draft.baseline.iter().any(|b| b.key == p.key && b != *p)
            })
            .map(|p| p.name.as_str())
            .collect()
    } else {
        Vec::new()
    };
    let path = crate::project::data_path(model, crate::project::Group::Annotations, crate::project::files::BODY_LANDMARKS)?;
    snapshot.track_sidecar(&path)?;
    loader::write_body_annotations_with_sources(model, next, points, &refreshed)
        .with_context(|| format!("写回身体标注 {}", path.display()))?;
    Ok(())
}

fn save_face(
    model: &Path,
    points: &[AnnotationPoint],
    face: Option<faceit_landmarks::FaceItLandmarks>,
    snapshot: &mut rollback::Snapshot,
) -> Result<()> {
    let mut set = match face {
        Some(set) => set,
        None => faceit_landmarks::load_document(model)?.context("缺少面部标注 sidecar")?,
    };
    for lm in &mut set.landmarks {
        if let Some(point) = points
            .iter()
            .find(|p| p.set == AnnotationSet::Face && p.index == lm.index as usize)
        {
            if point.valid {
                lm.position = Some(point.position);
            }
            lm.auto_position = Some(point.auto_position);
            lm.edited = point.edited;
            lm.confirmed = point.confirmed;
        }
    }
    let path = faceit_landmarks::sidecar_path(model)?;
    snapshot.track_sidecar(&path)?;
    faceit_landmarks::save(model, &set)
        .with_context(|| format!("写回面部标注 {}", path.display()))?;
    Ok(())
}

/// Save the working annotation copy back to both sidecars and rebuild every
/// downstream artifact affected by the changed set(s).
pub(crate) fn save_and_rebuild(
    model: &Path,
    points: &[AnnotationPoint],
    body_signature: &str,
    body_dirty: bool,
    face_dirty: bool,
    mut draft: Draft,
    live: Option<LiveSculpt>,
    command_tx: &mpsc::Sender<RenderCommand>,
    mut status: impl FnMut(String),
) -> Result<String> {
    ensure!(
        body_dirty || face_dirty || draft.parts.is_some() || draft.notes.dirty,
        "没有需要保存的标注更改"
    );
    // Reject a stale draft before snapshotting: even a rollback rewrites sidecars.
    if let Some(plan) = &draft.parts {
        plan.validate_model(model)?;
    }
    use model_core::annotation::lip_sides;
    let changed = |p: &AnnotationPoint| !draft.baseline.contains(p);
    let sides_dirty = face_dirty && points.iter().any(|p| lip_sides::is_side(p) && changed(p));
    let face_dirty = face_dirty && (!sides_dirty || draft.face.is_some() || points.iter().any(|p| {
        p.set == AnnotationSet::Face && !lip_sides::is_side(p) && changed(p)
    }));
    let mut snapshot = rollback::Snapshot::default();
    let mut reload_attempted = false;
    let started = std::time::Instant::now();
    let rebuild_jaw = face_dirty || sides_dirty;
    if rebuild_jaw {
        eprintln!("[Rust 八点嘴型] 开始保存并重算 {}", model.display());
    }
    let outcome = (|| -> Result<String> {
        use crate::cli::generate::jaw_update;
        if face_dirty || sides_dirty {
            snapshot.track_atomic(&lip_sides::path(model)?)?;
            snapshot.track_atomic(&face_artifact(model, "morphs")?.with_file_name(jaw_update::FILE))?;
        }
        if sides_dirty {
            lip_sides::write(&lip_sides::path(model)?, points).context("保存下唇侧点")?;
        }
        let next = if let Some(plan) = &draft.parts {
            status("写回部件绑定".into());
            let path = crate::project::data_path(model, crate::project::Group::Annotations, crate::project::files::PART_CLASSIFICATION)?;
            snapshot.track(&path)?;
            plan.write(model, body_signature)
                .with_context(|| format!("写回部件绑定 {}", path.display()))?
        } else {
            body_signature.to_owned()
        };
        if draft.notes.dirty
            || (next != body_signature && draft.notes.sides.iter().any(|v| !v.is_empty()))
        {
            let path = crate::project::data_path(model, crate::project::Group::Annotations, crate::project::files::FINGER_DRAFT)?;
            snapshot.track_atomic(&path)?;
            draft
                .notes
                .save(model, &next)
                .with_context(|| format!("保存手部草稿 {}", path.display()))?;
            if !body_dirty && !face_dirty && !sides_dirty && draft.parts.is_none() {
                return Ok("已保存待补草稿，未生成不完整指链".into());
            }
        }
        if body_dirty || next != body_signature {
            status("写回身体标注".into());
            save_body(model, points, &next, &draft, &mut snapshot)?;
        }

        if face_dirty {
            status("写回面部标注".into());
            save_face(model, points, draft.face, &mut snapshot)?;
            snapshot.track_face_chain(model)?;

            let chain = rebuild_face_chain(model, live.clone(), &mut status)
                .with_context(|| format!("重建面部绑定 {}", model.display()))?;
            reload_attempted = true;
            request_body_reload(command_tx).context("保存后重载渲染器失败")?;
            let mut done = vec![chain];
            if body_dirty {
                done.insert(0, "身体骨架/权重".into());
            }
            return Ok(format!("已保存并重算：{}", done.join(" · ")));
        }
        if sides_dirty {
            if body_dirty || draft.parts.is_some() {
                reload_attempted = true;
                request_body_reload(command_tx).context("重载身体绑定失败")?;
            }
            jaw_update::refresh(model, live.as_ref(), &mut status)?;
            return Ok("已保存下唇侧点，Rust 八点嘴型已更新，保留原形态键".into());
        }
        status("重算身体骨架与蒙皮权重".into());
        reload_attempted = true;
        request_body_reload(command_tx).context("保存后重载渲染器失败")?;
        Ok("已保存并重算：模型绑定与蒙皮权重".into())
    })();

    let result = outcome.map_err(|error| {
        snapshot.rollback(
            error,
            model,
            reload_attempted.then_some(command_tx),
            live.as_ref().filter(|_| face_dirty && reload_attempted),
        )
    });
    if rebuild_jaw {
        match &result {
            Ok(_) => eprintln!("[Rust 八点嘴型] 工程保存成功，总耗时 {:?}", started.elapsed()),
            Err(error) => eprintln!("[Rust 八点嘴型] 保存流程失败 {} {error:#}", model.display()),
        }
    }
    result
}

/// 面部链路重建：按 72 地标重摆 FaceIt 骨网 → 权重 → 姿态表 → 烘焙 52 形键。
///
/// 视口的「自动识别（面部）」与标注保存后的重算走同一条链路，避免两套实现。
pub(crate) fn rebuild_face_chain(
    model: &Path,
    live: Option<LiveSculpt>,
    mut status: impl FnMut(String),
) -> Result<String> {
    let rig_path = face_artifact(model, "rig")?;
    let weights_path = face_artifact(model, "weights")?;
    let pose_path = face_artifact(model, "pose_reanchored")?;

    status("按 72 地标重摆 FaceIt 骨网".into());
    let loaded = loader::load_glb(model)?;
    let face_points = faceit_landmarks::load(model)?.context("面部标注 sidecar 不可用")?;
    let locators = crate::cli::build_faceit_locators(&loaded);
    let rig = rig_fit::place(&face_points, &locators, &faceit_landmarks::mirror_pairs())?;
    status("重算面部蒙皮权重".into());
    let shell = loader::welded_head_shell(&loaded).context("找不到头壳部件，无法重算面部权重")?;
    let front_limit = loader::face_front_limit_y(&loaded).unwrap_or(f32::NEG_INFINITY);
    let inputs = WeightInputs {
        rig: &rig,
        positions: &shell.mesh.positions,
        triangles: &shell.mesh.triangles,
        mouth_sheet: if front_limit.is_finite() {
            loaded.mouth_sheet.as_ref()
        } else {
            None
        },
        label_index: None,
        front_limit,
    };
    let weights = model_core::face::faceit_weights::solve(&inputs)
        .map_err(|error| anyhow::anyhow!("面部权重求解失败：{error}"))?;
    status("重建重锚定姿态表".into());
    let pose_table = PoseTable::load(&runtime::resource("assets/faceit/faceit_def_pose.json")?)?;
    let ref_text = fs::read_to_string(runtime::resource("assets/faceit/faceit_rig.json")?)?;
    let reference: serde_json::Value = serde_json::from_str(&ref_text)?;
    let ctx = ReanchorContext::new(&reference, &rig, &rig.similarity)?;
    let reanchored = ctx.reanchor_table(&pose_table)?;

    write_atomic(&rig_path, &serde_json::to_vec_pretty(&rig)?)?;
    write_atomic(&weights_path, &serde_json::to_vec(&weights)?)?;
    write_atomic(&pose_path, &serde_json::to_vec_pretty(&reanchored)?)?;

    status("重新烘焙 52 个形态键".into());
    let bake = crate::cli::generate::run(model, true, live.clone(), |msg| status(msg));
    let bake_message = match bake {
        Ok(message) => message,
        Err(error) if format!("{error:#}").contains("旧版没有可重放的校准参数") => {
            status("旧版修形参数无法重放，改为备份后全自动生成".into());
            crate::cli::generate::run(model, false, live, |msg| status(msg))
                .context("重新生成形态键失败")?
        }
        Err(error) => return Err(error).context("重新生成形态键失败"),
    };
    Ok(if bake_message.is_empty() {
        "面部绑定 · 52 形态键".to_string()
    } else {
        format!("面部绑定 · 52 形态键 · {bake_message}")
    })
}
