//! Startup fills missing sets; explicit retries only produce editable previews.
use super::{
    StudioPrototype,
    detection_draft::{Preview, has_hand},
};
use crate::pose_detect::{auto, face};
use anyhow::Result;
use gpui_kit::Context;
use std::{path::Path, sync::mpsc};

pub(crate) enum AutoDetectEvent {
    Progress(String),
    Preview(Box<Preview>),
    Done(Result<String, String>),
}
#[derive(Clone, Copy)]
enum Job {
    Body,
    Face,
    Hands,
    Startup {
        body: bool,
        face: bool,
        sides: [bool; 2],
    },
}

type Sender = mpsc::Sender<AutoDetectEvent>;
fn progress(tx: &Sender, msg: &str) {
    let _ = tx.send(AutoDetectEvent::Progress(msg.into()));
}
fn preview(tx: &Sender, data: Preview) {
    let _ = tx.send(AutoDetectEvent::Preview(Box::new(data)));
}

fn detect_hands(
    model: &Path,
    sides: [bool; 2],
    tx: &Sender,
    save: Option<u64>,
    anchors: Option<crate::hand::bake::Placements>,
) -> Result<String> {
    use crate::hand_bones::{HandPoints, load_sidecar, save_sidecar};
    progress(tx, "手指 · 手背取景与关节检测");
    let mut notes = Vec::new();
    let mut set = save
        .and_then(|sig| load_sidecar(model, sig).0)
        .unwrap_or_default();
    let mut changed = false;
    for (i, result) in crate::hand::capture::automatic(model, sides, anchors)
        .into_iter()
        .enumerate()
    {
        if !sides[i] {
            continue;
        }
        let side = ["左手", "右手"][i];
        match result {
            Ok(points) => {
                if save.is_some() {
                    let slot = if i == 0 {
                        &mut set.left
                    } else {
                        &mut set.right
                    };
                    *slot = Some(HandPoints { points });
                    changed = true;
                } else {
                    preview(tx, Preview::Hand(i == 0, points));
                }
                notes.push(format!("{side}已标注"));
            }
            Err(e) => {
                let note = format!("{side}请框选：{e}");
                if save.is_none() {
                    preview(tx, Preview::Miss(i + 2, note.clone()));
                }
                notes.push(note);
            }
        }
    }
    if changed && let Some(sig) = save {
        save_sidecar(model, sig, &set, vec![])?;
    }
    Ok(notes.join(" · "))
}

fn run(
    model: &Path,
    job: Job,
    tx: &Sender,
    signature: &str,
    live: Option<crate::regen::LiveSculpt>,
    commands: &SenderCommand,
) -> Result<String> {
    match job {
        Job::Body => {
            let (_, points, weak, _) = auto::preview(model, |s| progress(tx, s))?;
            preview(tx, Preview::Body(points, weak));
            Ok("身体识别完成 · 请核对并保存".into())
        }
        Job::Face => {
            progress(tx, "面部 · 头部取景与地标识别");
            let (set, pivots) = face::preview(model)?;
            preview(tx, Preview::Face(set, pivots));
            Ok("面部识别完成 · 请核对并保存".into())
        }
        Job::Hands => detect_hands(model, [true, true], tx, None, None),
        Job::Startup { body, face, sides } => {
            let mut notes = Vec::new();
            let mut anchors = None;
            if body {
                notes.push(match auto::run_with_hands(model, |s| progress(tx, s)) {
                    Ok((d, hands)) => {
                        anchors = Some(hands);
                        format!("身体 {} 点", d.updated)
                    }
                    Err(e) => format!("身体待处理：{e}"),
                });
            }
            if face {
                notes.push(
                    match face::run_face_detection(model, live, |s| progress(tx, s)) {
                        Ok(_) => "面部已识别".into(),
                        Err(e) => format!("面部待处理：{e}"),
                    },
                );
            }
            if sides.contains(&true) {
                notes.push(
                    detect_hands(
                        model,
                        sides,
                        tx,
                        Some(u64::from_str_radix(signature, 16)?),
                        anchors,
                    )
                    .unwrap_or_else(|e| format!("手指待处理：{e}")),
                );
            }
            progress(tx, "更新标注与蒙皮权重");
            crate::regen::request_body_reload(commands)?;
            Ok(notes.join(" · "))
        }
    }
}
type SenderCommand = mpsc::Sender<crate::render::RenderCommand>;

impl StudioPrototype {
    /// 当前模型路径：视口里打开的就是它，没打开过就是随包默认模型。
    pub(crate) fn current_model(&self) -> Option<std::path::PathBuf> {
        match self.model_path.clone() {
            Some(path) => Some(path),
            None => crate::runtime::model_path().ok(),
        }
    }

    pub(crate) fn start_auto_detect(&mut self, cx: &mut Context<Self>) {
        self.start_detection(Job::Body, cx)
    }
    pub(crate) fn start_face_detect(&mut self, cx: &mut Context<Self>) {
        self.start_detection(Job::Face, cx)
    }
    pub(crate) fn start_hand_detect(&mut self, cx: &mut Context<Self>) {
        self.start_detection(Job::Hands, cx)
    }

    fn start_detection(&mut self, job: Job, cx: &mut Context<Self>) {
        if self.annotation_busy()
            || self.hand_editor_active()
            || self.bake_rx.is_some()
            || self.annotation_drag.is_some()
        {
            return;
        }
        let state = self.annotation_state();
        if !state.loaded || self.shared_rig.get().is_none_or(|r| r.loading_shapes) {
            self.annotation_note = "请等待编辑数据就绪".into();
            cx.notify();
            return;
        }
        let Some(model) = self.current_model() else {
            return;
        };
        if self.annotation_adjust_active {
            self.record_annotations();
        }
        let (tx, rx) = mpsc::channel();
        match job {
            Job::Body => self.detection_labels[0] = "识别中…".into(),
            Job::Face => self.detection_labels[1] = "识别中…".into(),
            Job::Hands => self.detection_labels[2..].fill("识别中…".into()),
            Job::Startup { .. } => {}
        }
        self.auto_detect_rx = Some(rx);
        self.auto_detect_progress = Some("正在识别…".into());
        self.annotation_note.clear();
        let live = self.shared_rig.get().and_then(|r| r.sculpt.clone());
        let commands = self.render_command_tx.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(&model, job, &tx, &state.body_signature, live, &commands)
            }))
            .map_err(|_| "识别线程异常终止".to_string())
            .and_then(|r| r.map_err(|e| format!("{e:#}")));
            let _ = tx.send(AutoDetectEvent::Done(result));
        });
        cx.notify();
    }
    pub(crate) fn poll_auto_detect(&mut self) -> bool {
        let Some(rx) = self.auto_detect_rx.take() else {
            return false;
        };
        let mut changed = false;
        loop {
            let result = match rx.try_recv() {
                Ok(AutoDetectEvent::Progress(s)) => {
                    self.auto_detect_progress = Some(s);
                    changed = true;
                    continue;
                }
                Ok(AutoDetectEvent::Preview(data)) => {
                    self.apply_preview(*data);
                    changed = true;
                    continue;
                }
                Ok(AutoDetectEvent::Done(result)) => result,
                Err(mpsc::TryRecvError::Empty) => {
                    self.auto_detect_rx = Some(rx);
                    return changed;
                }
                Err(_) => Err("识别任务已中断".into()),
            };
            self.auto_detect_progress = None;
            if !self.annotation_adjust_active {
                let state = self.annotation_state();
                self.annotation_saved = Some(state.points);
            }
            self.status = result.unwrap_or_else(|e| {
                for label in &mut self.detection_labels {
                    if label == "识别中…" {
                        *label = "识别失败".into();
                    }
                }
                self.annotation_note = format!("识别失败：{e}");
                self.annotation_note.clone()
            });
            if !self.annotation_adjust_active {
                let state = self.annotation_state();
                for (i, left) in [true, false].into_iter().enumerate() {
                    if has_hand(&state.points, left) && state.weighted_fingers[i] < 15 {
                        self.status.push_str(&format!(
                            " · {}手有效指骨 {}/15，请核对",
                            if left { "左" } else { "右" },
                            state.weighted_fingers[i]
                        ));
                    }
                }
            }
            if self.annotation_adjust_active {
                self.record_annotations();
            }
            self.model_note = self.status.clone();
            return true;
        }
    }

    /// 首次拿到画面后判断要不要自动识别。
    ///
    /// 模型自带骨骼时只报告不接管；已有数据按分组跳过，
    /// 免得把用户做过的工作重来一遍。
    pub(crate) fn maybe_start_auto_detect(&mut self, cx: &mut Context<Self>) -> bool {
        if self.auto_detect_checked
            || self.annotation_busy()
            || self.annotation_session_open()
            || self.bake_rx.is_some()
            || !self.annotation_state().loaded
            || self
                .shared_rig
                .get()
                .is_none_or(|r| r.loading_shapes || r.loading_textures)
            || self.auto_detect_rx.is_some()
        {
            return false;
        }
        // 视口还没布局，说明模型还没加载完。
        if self.image_rect.is_none() {
            return false;
        }
        self.auto_detect_checked = true;
        let Some(model_path) = self.current_model() else {
            return false;
        };
        match crate::loader::glb_skin_count(&model_path) {
            Ok(skins) if skins > 0 => {
                self.status =
                    format!("该模型自带 {skins} 组骨骼，Studio 未自动采用，仍按未绑定模型生成骨架");
                self.model_note = self.status.clone();
                cx.notify();
                return true;
            }
            Ok(_) => {}
            Err(error) => {
                self.status = format!("无法读取模型骨骼信息：{error:#}");
                cx.notify();
                return true;
            }
        }
        let state = self.annotation_state();
        let body = !model_path.with_extension("body-landmarks.json").exists();
        let face = !crate::faceit_landmarks::sidecar_path(&model_path).exists()
            || (state.face_available
                && !state
                    .points
                    .iter()
                    .any(|p| p.set == crate::annotation::AnnotationSet::Face && p.valid));
        let partial =
            super::hand_editor::Notes::read(&model_path, &state.body_signature).unwrap_or_default();
        let sides = [true, false].map(|left| {
            partial.sides[usize::from(!left)].is_empty()
                && (!has_hand(&state.points, left)
                    || (state.weighted_fingers[usize::from(!left)] == 0
                        && !state.points.iter().any(|p| {
                            (p.edited || p.confirmed)
                                && crate::annotation::is_finger_marker(&p.name)
                                && p.name.ends_with(if left { "_l" } else { "_r" })
                        })))
        });
        if body || face || sides.contains(&true) {
            self.start_detection(Job::Startup { body, face, sides }, cx);
        } else {
            self.status = if partial.sides.iter().any(|v| !v.is_empty()) {
                "已恢复标注 · 手指待补点"
            } else {
                "已恢复身体、面部和双手标注"
            }
            .into();
        }
        true
    }
}
