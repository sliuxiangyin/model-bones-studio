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
    Local {
        body: bool,
        face: bool,
        sides: [bool; 2],
    },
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
    let mut misses = Vec::new();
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
                    misses.push(i + 2);
                }
                notes.push(note);
            }
        }
    }
    if changed && let Some(sig) = save {
        save_sidecar(model, sig, &set, vec![])?;
    }
    let summary = notes.join(" · ");
    for i in misses {
        preview(tx, Preview::Miss(i, summary.clone()));
    }
    Ok(summary)
}

fn run(
    model: &Path,
    job: Job,
    tx: &Sender,
    signature: &str,
    commands: &SenderCommand,
) -> Result<String> {
    match job {
        Job::Body => {
            let (_, points, weak, _, arp) = auto::preview(model, |s| progress(tx, s))?;
            let bones = arp.deform_bones;
            preview(tx, Preview::Body(points, weak, arp));
            Ok(format!("身体识别完成 · ARP 变形骨 {bones} 根 · 请核对并保存"))
        }
        Job::Face => {
            progress(tx, "面部 · 头部取景与地标识别");
            let (set, pivots) = face::preview(model)?;
            preview(tx, Preview::Face(set, pivots));
            Ok("面部识别完成 · 请核对并保存".into())
        }
        Job::Local { body, face, sides } => {
            let mut anchors = None;
            let mut failures = Vec::new();
            if body {
                match auto::preview(model, |s| progress(tx, s)) {
                    Ok((_, points, weak, hands, arp)) => {
                        anchors = Some(hands);
                        preview(tx, Preview::Body(points, weak, arp));
                    }
                    Err(e) => failures.push((0, format!("身体识别失败（ARP）：{e}"))),
                }
            }
            // Only parallelize read-only previews. Apply face before hands even if hands finish first.
            let mut notes = std::thread::scope(|scope| -> Result<String> {
                let (pending, events) = mpsc::channel();
                let worker = (face && sides.contains(&true)).then(|| {
                    let hints = anchors.take();
                    scope.spawn(move || detect_hands(model, sides, &pending, None, hints))
                });
                if face {
                    progress(
                        tx,
                        if worker.is_some() {
                            "面部与手指 · 并行识别"
                        } else {
                            "面部 · 头部取景与地标识别"
                        },
                    );
                    match face::preview(model) {
                        Ok((set, pivots)) => preview(tx, Preview::Face(set, pivots)),
                        Err(e) => failures.push((1, format!("面部识别失败：{e}"))),
                    }
                }
                if let Some(worker) = worker {
                    let result = worker.join().map_err(|_| anyhow::anyhow!("手部线程异常"))?;
                    for event in events.try_iter() {
                        if matches!(event, AutoDetectEvent::Preview(_)) {
                            let _ = tx.send(event);
                        }
                    }
                    result
                } else if sides.contains(&true) {
                    detect_hands(model, sides, tx, None, anchors)
                } else {
                    Ok(String::new())
                }
            })?;
            for (i, reason) in failures {
                if !notes.is_empty() {
                    notes.push_str(" · ");
                }
                notes.push_str(&reason);
                preview(tx, Preview::Miss(i, notes.clone()));
            }
            if notes.is_empty() {
                notes = "缺失项识别完成 · 请核对并保存".into();
            }
            Ok(notes)
        }
        Job::Startup { body, face, sides } => {
            let mut notes = Vec::new();
            let mut anchors = None;
            if body {
                notes.push(match auto::run_with_hands(model, |s| progress(tx, s)) {
                    Ok((d, hands)) => {
                        anchors = Some(hands);
                        format!("身体 {} 点 · ARP 变形骨 {} 根", d.updated, d.arp_bones)
                    }
                    Err(e) => format!("身体待处理（ARP）：{e}"),
                });
            }
            if face {
                notes.push(
                    match face::run_face_detection(model, |s| progress(tx, s)) {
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
            // Existing projects load their validated preview through StudioSculpt.
            // Only a face bake or a changed lip anchor should run the solver.
            progress(tx, "更新标注与蒙皮权重");
            crate::regen::request_body_reload(commands)?;
            Ok(notes.join(" · "))
        }
    }
}
type SenderCommand = mpsc::Sender<crate::render::RenderCommand>;

impl StudioPrototype {
    /// 未选择模型时保持空工作区。
    pub(crate) fn current_model(&self) -> Option<std::path::PathBuf> {
        match self.model_path.clone() {
            Some(path) => Some(path),
            None => crate::runtime::model_path().ok(),
        }
    }

    pub(crate) fn start_auto_detect(&mut self, cx: &mut Context<Self>) {
        self.start_detection(Job::Body, cx)
    }
    /// Use the current draft, detecting only when the face has no valid points.
    pub(crate) fn prepare_face_controls(&mut self, cx: &mut Context<Self>) {
        if self.annotation_busy() || !self.annotation_adjust_active || !self.preview_open {
            return;
        }
        if !self.part_pending.is_empty() {
            self.annotation_note = "请先保存部件指定".into();
            return;
        }
        let state = self.annotation_state();
        self.preview_mesh_pending = None;
        if state.face_preview.is_some() {
            if state.preview_mesh.is_none() {
                self.frame_face_controls();
                self.request_face_preview(true, None);
            }
        } else if state
            .points
            .iter()
            .any(|p| p.set == crate::annotation::AnnotationSet::Face && p.valid)
        {
            self.prepare_face_bones();
        } else {
            self.start_face_detect(cx);
            if self.auto_detect_rx.is_some() {
                self.preview_mesh_pending = self.current_model();
            }
        }
        cx.notify();
    }

    fn prepare_face_bones(&mut self) {
        self.request_face_preview(false, None);
        if self.annotation_job_rx.is_some() {
            self.preview_mesh_pending = self.current_model();
        }
    }

    pub(crate) fn start_face_detect(&mut self, cx: &mut Context<Self>) {
        self.start_detection(Job::Face, cx)
    }
    pub(crate) fn start_hand_detect(&mut self, sides: [bool; 2], cx: &mut Context<Self>) {
        self.start_detection(
            Job::Local {
                body: false,
                face: false,
                sides,
            },
            cx,
        )
    }

    pub(crate) fn detect_missing(&mut self, cx: &mut Context<Self>) {
        let state = self.annotation_state();
        let body = self.detection_labels[0].is_empty()
            || matches!(self.detection_labels[0].as_str(), "待处理" | "识别失败");
        let face = !state
            .points
            .iter()
            .any(|p| p.set == crate::annotation::AnnotationSet::Face && p.valid);
        let sides = std::array::from_fn(|i| {
            self.hand_notes.sides[i].is_empty() && !has_hand(&state.points, i == 0)
        });
        let (body, face, sides) = if self.binding_face_tab {
            (false, face, [false; 2])
        } else { (body, false, sides) };
        if body || face || sides.contains(&true) {
            self.start_detection(Job::Local { body, face, sides }, cx);
        } else {
            self.annotation_note = "无缺失分组，手工待补点请继续框选".into();
            cx.notify();
        }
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
            Job::Local {
                body,
                face,
                sides: [left, right],
            } => {
                for (label, requested) in self
                    .detection_labels
                    .iter_mut()
                    .zip([body, face, left, right])
                {
                    if requested {
                        *label = "识别中…".into();
                    }
                }
            }
            Job::Startup { .. } => {}
        }
        self.auto_detect_rx = Some(rx);
        self.auto_detect_progress = Some("正在识别…".into());
        self.annotation_note.clear();
        let commands = self.render_command_tx.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(&model, job, &tx, &state.body_signature, &commands)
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
            let continue_preview = self.preview_mesh_pending.take().is_some_and(|model| {
                result.is_ok()
                    && self.preview_open
                    && self.annotation_adjust_active
                    && self.current_model().as_ref() == Some(&model)
            });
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
            if continue_preview && self.annotation_state().face_preview.is_none() {
                self.prepare_face_bones();
            }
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
        if let Ok(value) = std::env::var("STUDIO_UI_PREVIEW") {
            let lower = value.to_ascii_lowercase();
            if lower == "annotation" {
                self.open_annotations(cx);
                return true;
            }
            if lower == "annotation-rail" {
                self.open_annotations(cx);
                self.annotation_expanded = false;
                return true;
            }
            if let Some(tab) = lower.strip_prefix("face-preview") {
                let (spec, live) = match tab.strip_suffix("-live") {
                    Some(spec) => (spec, true),
                    None => (tab, false),
                };
                let tab = match spec.trim_start_matches('-') {
                    "expr" => crate::app::annotations::FacePanelTab::Expr,
                    "ctrl" => crate::app::annotations::FacePanelTab::Ctrl,
                    "shape" => crate::app::annotations::FacePanelTab::Shape,
                    _ => crate::app::annotations::FacePanelTab::Rig,
                };
                self.open_annotations(cx);
                self.open_face_panel(tab);
                if live {
                    self.prepare_face_controls(cx);
                }
                return true;
            }
        }
        let Some(model_path) = self.current_model() else {
            return false;
        };
        let needs_jaw = self.shared_rig.get().is_some_and(|rig| {
            rig.sculpt.is_some() && !rig.pivot.as_ref().is_some_and(|p| p.eight_anchor)
        }) && crate::regen::face_artifact(&model_path, "morphs")
            .is_ok_and(|p| p.is_file());
        match crate::loader::glb_skin_count(&model_path) {
            Ok(skins) if skins > 0 => {
                let Some(rig) = self.shared_rig.get() else {
                    return false;
                };
                if needs_jaw {
                    self.start_detection(
                        Job::Startup {
                            body: false,
                            face: false,
                            sides: [false; 2],
                        },
                        cx,
                    );
                    return true;
                }
                let _ = rig;
                self.status = format!("模型含 {skins} 组蒙皮 · 当前蒙皮 ARP Skeleton");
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
        let body = !crate::project::data_path(
            &model_path,
            crate::project::Group::Annotations,
            crate::project::files::BODY_LANDMARKS,
        )
        .map(|path| path.exists())
        .unwrap_or(false);
        let face = !crate::faceit_landmarks::sidecar_path(&model_path)
            .map(|path| path.exists())
            .unwrap_or(false)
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
        if needs_jaw || body || face || sides.contains(&true) {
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

#[test]
#[ignore = "需要独立工程副本、GPU 和 MediaPipe"]
fn local_preview_timing() -> Result<()> {
    use std::time::Instant;
    crate::runtime::configure_mediapipe()?;
    let model = crate::runtime::model_path()?;
    let hand = || -> Result<_> {
        let [l, r] = crate::hand::capture::automatic(&model, [true, true], None);
        Ok([l?, r?])
    };
    let started = Instant::now();
    let reference = hand()?;
    let hands_time = started.elapsed();
    face::preview(&model)?;
    let serial = started.elapsed();
    let started = Instant::now();
    let parallel = std::thread::scope(|s| -> Result<_> {
        let worker = s.spawn(hand);
        face::preview(&model)?;
        worker.join().map_err(|_| anyhow::anyhow!("手部线程异常"))?
    })?;
    let elapsed = started.elapsed();
    let drift = reference
        .iter()
        .flatten()
        .zip(parallel.iter().flatten())
        .map(|(a, b)| a.distance(*b))
        .fold(0.0_f32, f32::max);
    eprintln!("hand={hands_time:?} serial={serial:?} parallel={elapsed:?} drift={drift}");
    anyhow::ensure!(drift < 0.001);
    Ok(())
}
