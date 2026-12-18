//! Save edited body/face annotations and automatically recompute the
//! downstream binding data (body skeleton + weights, face rig + weights +
//! re-anchored pose table + baked morphs).
//!
//! Runs on a background thread started from `begin_annotation_save`. All files
//! that may be replaced are snapshotted first; on any failure the snapshot is
//! restored and a previously reloaded body renderer is rolled back too.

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

type LiveSculpt = Arc<Mutex<StudioSculpt>>;

fn stem_of(model: &Path) -> String {
    model
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn face_artifact(model: &Path, suffix: &str) -> PathBuf {
    model.with_file_name(format!("{}_faceit_{suffix}.json", stem_of(model)))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(&temp, bytes).with_context(|| format!("写入 {} 失败", temp.display()))?;
    fs::rename(&temp, path).with_context(|| format!("替换 {} 失败", path.display()))?;
    Ok(())
}

fn request_body_reload(command_tx: &mpsc::Sender<RenderCommand>) -> Result<String> {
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

/// Save the working annotation copy back to both sidecars and rebuild every
/// downstream artifact affected by the changed set(s).
pub(crate) fn save_and_rebuild(
    model: &Path,
    points: &[AnnotationPoint],
    body_signature: &str,
    body_dirty: bool,
    face_dirty: bool,
    live: Option<LiveSculpt>,
    command_tx: &mpsc::Sender<RenderCommand>,
    mut status: impl FnMut(String),
) -> Result<String> {
    ensure!(body_dirty || face_dirty, "没有需要保存的标注更改");
    let body_path = model.with_extension("body-landmarks.json");
    let face_path = faceit_landmarks::sidecar_path(model);
    let rig_path = face_artifact(model, "rig");
    let weights_path = face_artifact(model, "weights");
    let pose_path = face_artifact(model, "pose_reanchored");
    let morphs_path = face_artifact(model, "morphs");
    let sculpt_path = morphs_path.with_extension("sculpt.json");
    let tracked: Vec<PathBuf> = vec![
        body_path.clone(),
        face_path.clone(),
        rig_path.clone(),
        weights_path.clone(),
        pose_path.clone(),
        morphs_path.clone(),
        sculpt_path.clone(),
    ];
    let before: Vec<Option<Vec<u8>>> = tracked
        .iter()
        .map(|path| if path.try_exists()? { Ok(Some(fs::read(path)?)) } else { Ok(None) })
        .collect::<Result<Vec<_>>>()?;

    let mut body_reloaded = false;
    let outcome = (|| -> Result<String> {
        if body_dirty {
            status("写回身体标注".into());
            loader::write_body_annotations(model, body_signature, points)?;
            status("重算身体骨架与蒙皮权重".into());
            request_body_reload(command_tx)?;
            body_reloaded = true;
        }
        if face_dirty {
            status("写回面部标注".into());
            let mut set = faceit_landmarks::load_document(model)?
                .context("缺少面部标注 sidecar")?;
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
                }
            }
            faceit_landmarks::save(model, &set)?;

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
                mouth_sheet: if front_limit.is_finite() { loaded.mouth_sheet.as_ref() } else { None },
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
            let mut done = vec!["面部绑定".to_string(), "52 形态键".to_string()];
            if !bake_message.is_empty() {
                done.push(bake_message);
            }
            if body_dirty {
                done.insert(0, "身体骨架/权重".into());
            }
            return Ok(format!("已保存并重算：{}", done.join(" · ")));
        }
        Ok(format!("已保存并重算：身体骨架/权重（{body_signature}）"))
    })();

    match outcome {
        Ok(message) => Ok(message),
        Err(error) => {
            for (path, original) in tracked.iter().zip(before.iter()) {
                match original {
                    Some(bytes) => {
                        let _ = fs::write(path, bytes);
                    }
                    None => {
                        let _ = fs::remove_file(path);
                    }
                }
            }
            if body_reloaded {
                let _ = request_body_reload(command_tx);
            }
            Err(error)
        }
    }
}
