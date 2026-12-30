//! Cold-open body detection precedes ARP installation. Check other groups after loading.
use super::{StudioPrototype, detection_draft::has_hand, hand_editor::Notes};
use crate::{
    annotation::{AnnotationSet, is_finger_marker},
    project,
    ui::bottom::Level,
};
use std::path::Path;

fn hands(model: &Path, sig: &str) -> anyhow::Result<[bool; 2]> {
    let path = crate::hand_bones::sidecar_path(model)?;
    if !path.try_exists()? {
        return Ok([false; 2]);
    }
    let (saved, note) = crate::hand_bones::load_sidecar(model, u64::from_str_radix(sig, 16)?);
    let saved = saved.ok_or_else(|| anyhow::anyhow!("{note}"))?;
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let present = [saved.left.is_some(), saved.right.is_some()];
    for (i, key) in ["left", "right"].iter().enumerate() {
        anyhow::ensure!(
            present[i] || value["hands"].get(*key).is_none(),
            "{key} 手指数据无效"
        );
    }
    Ok(present)
}
use super::model_open::ModelOpenEvent;

pub(super) fn before_binding(model: &Path, tx: &std::sync::mpsc::Sender<ModelOpenEvent>) {
    let file = project::data_path(
        model,
        project::Group::Annotations,
        project::files::BODY_LANDMARKS,
    );
    if !matches!(file.and_then(|p| Ok(p.try_exists()?)), Ok(false)) {
        return;
    }
    // A missing feet estimate can prevent ARP installation before the first frame.
    let result = std::panic::catch_unwind(|| {
        crate::pose_detect::auto::run_body_detection(model, |stage| {
            let _ = tx.send(ModelOpenEvent::Progress(format!("正在识别身体 · {stage}")));
        })
    })
    .map_err(|_| "身体识别线程异常".to_string())
    .and_then(|r| {
        r.map(|d| {
            format!(
                "身体标注已更新 {} 点，ARP 变形骨 {} 根",
                d.updated, d.arp_bones
            )
        })
        .map_err(|e| format!("身体识别待处理：{e:#}"))
    });
    let _ = tx.send(ModelOpenEvent::BodyResult(result));
}

impl StudioPrototype {
    pub(super) fn startup_groups(&mut self, model: &Path) -> (bool, bool, [bool; 2]) {
        let state = self.annotation_state();
        let body = match project::data_path(
            model,
            project::Group::Annotations,
            project::files::BODY_LANDMARKS,
        )
        .and_then(|p| Ok(p.try_exists()?))
        {
            Ok(false) => !self.body_attempted,
            Ok(true) => false,
            Err(e) => {
                self.bottom
                    .add(Level::Warn, &format!("身体数据无法检查，保留原文件：{e}"));
                false
            }
        };
        let face = match crate::faceit_landmarks::sidecar_path(model)
            .and_then(|p| Ok(p.try_exists()?))
        {
            Ok(false) => true,
            Ok(true) => {
                let n = model_core::annotation::face_count(&state.points);
                let total = model_core::face::faceit::LANDMARK_COUNT;
                if !state.face_available {
                    self.bottom.add(Level::Warn, &format!("{}，保留现有文件", state.face_status));
                } else if n != total {
                    self.bottom.add(Level::Warn, &format!("面部待补 {n}/{total}，保留现有文件"));
                }
                false
            }
            Err(e) => {
                self.bottom
                    .add(Level::Warn, &format!("面部标注无法检查：{e}"));
                false
            }
        };
        let sides = match Notes::read(model, &state.body_signature)
            .and_then(|draft| Ok((draft, hands(model, &state.body_signature)?)))
        {
            Ok((draft, saved)) => [0usize, 1].map(|i| {
                let manual = state.points.iter().any(|p| {
                    (p.edited || p.confirmed)
                        && is_finger_marker(&p.name)
                        && p.name.ends_with(["_l", "_r"][i])
                });
                let complete = has_hand(&state.points, i == 0);
                if !draft.sides[i].is_empty() || (!complete && (manual || saved[i])) {
                    self.bottom.add(
                        Level::Warn,
                        &format!("{}手待补点，已保留原标注", ["左", "右"][i]),
                    );
                    return false;
                }
                !complete && !saved[i] && !manual
            }),
            Err(e) => {
                self.bottom
                    .add(Level::Warn, &format!("已保护手部数据，请核对：{e}"));
                [false; 2]
            }
        };
        for (name, missing) in ["身体", "面部", "左手", "右手"]
            .into_iter()
            .zip([body, face, sides[0], sides[1]])
        {
            self.bottom.add(
                Level::Info,
                &format!(
                    "{name} · {}",
                    if missing {
                        "待识别"
                    } else {
                        "跳过自动识别"
                    }
                ),
            );
        }
        (body, face, sides)
    }
}
