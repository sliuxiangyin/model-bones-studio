//! Open another GLB via the system dialog, with an in-app fallback.
//!
//! The load itself runs on a worker thread and the UI polls the outcome,
//! the same way the bake and annotation jobs report back.

use std::path::PathBuf;

use super::*;

/// Result of one "open another model" round.
pub(crate) enum ModelOpenEvent {
    Progress(String),
    BodyResult(Result<String, String>),
    Rebound(Result<String, String>),
    /// The round ended. `path` is `None` when the load never started.
    Done {
        path: Option<PathBuf>,
        result: Result<String, String>,
    },
}

impl StudioPrototype {
    pub(crate) fn stream_note(&self) -> Option<String> {
        if self.model_open_rx.is_some() {
            return None;
        }
        let rig = self.shared_rig.get()?;
        let mut stages = Vec::new();
        if rig.loading_textures {
            stages.push("贴图");
        }
        if rig.loading_shapes {
            stages.push("形态键");
        }
        if let Some(error) = &rig.load_error {
            stages.push(error.as_str());
        }
        (!stages.is_empty()).then(|| format!("几何可操作 · {}", stages.join(" / ")))
    }

    /// Show the file picker for another GLB.
    ///
    /// The bundled model stays loaded until a file is actually picked, so the
    /// app still starts on the checked-in character.
    pub(crate) fn open_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.partition.is_some() {
            self.status = "请先关闭身体分区工具，确认或放弃草稿".into();
            self.mode_menu_open=false;
            return;
        }
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};

            // A click can arrive before the next 16 ms UI tick.
            if self.poll_model_dialog(cx) {
                cx.notify();
            }
            if self.dialog_pending() || self.dialog.fallback.is_some() {
                return;
            }
            let owner = match window.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
                _ => 0,
            };
            self.model_picker_open = false;
            if let Err(error) = self.dialog.start(self.picker_directory(), owner) {
                self.show_picker_fallback(window, cx);
                self.model_picker_error = format!("{error}，请手动选择 GLB");
            }
        }
        #[cfg(not(windows))]
        self.show_picker_fallback(window, cx);
    }

    pub(super) fn dialog_pending(&self) -> bool {
        #[cfg(windows)]
        return self.dialog.pending();
        #[cfg(not(windows))]
        false
    }

    #[cfg(windows)]
    pub(super) fn poll_model_dialog(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(result) = self.dialog.poll() else {
            return false;
        };
        match result {
            Ok(Some(path)) => self.open_model_path(path, cx),
            Ok(None) => self.focus_initialized = false,
            Err(error) => self.dialog.fallback = Some(error),
        }
        true
    }

    #[cfg(windows)]
    pub(crate) fn apply_picker_fallback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(error) = self.dialog.fallback.take() {
            self.show_picker_fallback(window, cx);
            self.model_picker_error = format!("{error}，请手动选择 GLB");
        }
    }

    fn picker_directory(&self) -> PathBuf {
        self.model_path
            .as_ref()
            .and_then(|path| path.parent())
            .map(|dir| dir.to_path_buf())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
    }

    fn show_picker_fallback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.picker_directory();
        let text = dir.to_string_lossy().into_owned();
        self.model_picker_open = true;
        self.model_picker_dir = dir;
        self.model_picker_query = text.clone();
        self.model_picker_error.clear();
        self.model_picker_input
            .update(cx, |state, cx| state.set_value(text.as_str(), window, cx));
        self.scan_model_dir();
        cx.notify();
    }

    /// Close the picker without loading anything.
    pub(crate) fn close_model_picker(&mut self, cx: &mut Context<Self>) {
        self.model_picker_open = false;
        self.model_picker_error.clear();
        cx.notify();
    }

    /// List the .glb files of the directory the picker shows.
    pub(crate) fn scan_model_dir(&mut self) {
        let (files, error) = list_glb_files(&self.model_picker_dir);
        self.model_picker_files = files;
        self.model_picker_error = error.unwrap_or_default();
    }

    /// Apply the text in the picker field: a file opens, a directory lists.
    pub(crate) fn apply_model_picker_text(&mut self, cx: &mut Context<Self>) {
        let text = self.model_picker_query.trim().to_string();
        if text.is_empty() {
            return;
        }
        let path = PathBuf::from(&text);
        if path.is_file() {
            self.open_model_path(path, cx);
        } else if path.is_dir() {
            self.model_picker_dir = path;
            self.model_picker_error.clear();
            self.scan_model_dir();
            cx.notify();
        } else {
            self.model_picker_error = format!("找不到：{text}");
            cx.notify();
        }
    }

    /// Load a GLB into the running viewport.
    ///
    /// The render thread rebuilds the model on the same GPU device, so the
    /// native viewport keeps working while the file is loaded.
    pub(crate) fn open_model_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.model_picker_open = false;
        self.model_picker_error.clear();
        if self.bake_rx.is_some()
            || self.annotation_job_rx.is_some()
            || self.auto_detect_rx.is_some()
        {
            self.model_note = "正在保存或识别，请等待写入完成再换模型".into();
            cx.notify();
            return;
        }
        if self.annotation_session_open() && !self.request_annotation_close() {
            self.model_note = "请先保存或放弃标注".into();
            cx.notify();
            return;
        }
        // Render, sidecar lookup and runtime::set_model_path must use the same file.
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(error) => {
                self.model_note = format!("无法定位模型 {}：{error}", path.display());
                cx.notify();
                return;
            }
        };
        self.prepare_partition(path, false, cx);
    }

    pub(crate) fn prepare_partition(&mut self, path: PathBuf, force: bool, cx: &mut Context<Self>) {
        if self.model_open_rx.is_some()
            || self.auto_detect_rx.is_some()
            || self.bake_rx.is_some()
            || self.annotation_job_rx.is_some()
            || self.annotation_session_open()
        {
            self.project_alert = Some("请先结束加载、识别或标注，再编辑分区".into());
            cx.notify();
            return;
        }
        if self.partition.is_some() {return;}
        if force && self.weight_brush.has_uncommitted_weights() {
            self.project_alert = Some("请先保存手绘权重，再编辑身体分区".into());
            cx.notify();
            return;
        }
        if !force {
            self.request_binding(path, None, cx);
            return;
        }
        if self.app_mode != super::AppMode::Edit
            || self.sculpt_camera.is_some()
            || self.partition.is_some()
        {
            return;
        }
        let Some(rig) = self.shared_rig.get().filter(|rig| rig.model_path == path) else {
            self.status = "请等待模型加载完成".into();
            cx.notify();
            return;
        };
        if self.weight_brush.open {
            self.toggle_weight_brush(cx);
        }
        match crate::ui::partition::Workspace::for_edit(
            &path,
            Some(&rig),

        ) {
            Ok(mut work) => {
                if let Ok(hidden)=self.hidden_parts.lock(){work.import_visibility(&hidden,self.regions.hidden);}
                self.bake_confirm=false;
                self.pending_pick=None;
                work.previous_colors=self.regions.colored;
                self.partition=Some(work);
                self.regions.colored=true;
                self.flash_region(0);
            },
            Err(e) => self.project_alert = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    pub(crate) fn recalculate_binding(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.model_path.clone() else { return };
        if self.model_open_rx.is_some() || self.auto_detect_rx.is_some()
            || self.bake_rx.is_some() || self.annotation_job_rx.is_some()
            || self.annotation_session_open() || self.partition.is_some()
        {
            self.project_alert = Some("请先完成加载、识别或编辑，再重新计算绑定".into());
        } else if self.weight_brush.has_uncommitted_weights() {
            self.project_alert = Some("请先在权重涂抹面板保存手绘权重，再重新计算绑定".into());
        } else {
            let (tx, rx) = mpsc::channel();
            let (reply, answer) = mpsc::sync_channel(1);
            self.model_open_rx = Some(rx);
            self.bottom.begin(path.clone());
            self.bottom.progress("正在按已确认的身体分区重新计算绑定");
            let commands = self.render_command_tx.clone();
            std::thread::spawn(move || {
                let result = commands.send(crate::render::RenderCommand::RecalculateBinding { path, reply })
                    .map_err(|_| "渲染线程已退出".to_string())
                    .and_then(|_| answer.recv().unwrap_or_else(|_| Err("绑定重算已中断".into())));
                let _ = tx.send(ModelOpenEvent::Rebound(result));
            });
        }
        cx.notify();
    }

    pub(crate) fn request_binding(
        &mut self,
        path: PathBuf,
        draft: Option<model_core::loader::partition::Record>,
        cx: &mut Context<Self>,
    ) {
        if self.model_open_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.model_open_rx = Some(rx);
        self.body_attempted = false;
        self.bottom.begin(path.clone());
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.model_note = format!("正在加载 {name}…");
        self.status = format!("正在加载 {name}…");
        // model_open_rx serializes preparation and submission, including the first open.
        let prepare = draft.is_none() && std::env::var_os("MBS_FIRST_FRAME_ONLY").is_none();
        let (reply, answer) = mpsc::sync_channel(1);
        let command = match draft {
            Some(record) => crate::render::RenderCommand::ApplyPartition {
                path: path.clone(),
                record,
                reply,
            },
            None => crate::render::RenderCommand::LoadModel {
                path: path.clone(),
                reply,
            },
        };
        let commands = self.initial.as_ref().unwrap_or(&self.render_command_tx).clone();
        let started = std::time::Instant::now();
        std::thread::spawn(move || {
            use model_core::arp::binding_store::timing;
            if prepare {
                super::startup_groups::before_binding(&path, &tx);
                timing(&path, "工程检查与身体预识别", started.elapsed());
            }
            let load = std::time::Instant::now();
            if tx.send(ModelOpenEvent::Progress("正在加载模型与 ARP 绑定".into())).is_err() {
                return;
            }
            let result = commands.send(command)
                .map_err(|_| "渲染线程已退出，无法加载模型".to_string())
                .and_then(|_| answer.recv().unwrap_or_else(|_| Err("加载请求已取消或渲染线程未回应".into())));
            timing(&path, "模型加载与初始 ARP 绑定", load.elapsed());
            let _ = tx.send(ModelOpenEvent::Done {
                path: Some(path),
                result,
            });
        });
        cx.notify();
    }

    /// Poll the background load. Returns whether the UI changed.
    pub(crate) fn poll_model_open(&mut self) -> bool {
        let (events, disconnected) = match self.model_open_rx.as_ref() {
            Some(rx) => drain_model_events(rx),
            None => (Vec::new(), false),
        };
        if events.is_empty() && !disconnected {
            return false;
        }
        let mut changed = false;
        for event in events {
            match event {
                ModelOpenEvent::Progress(text) => {
                    self.bottom.progress(&text);
                    changed = true;
                }
                ModelOpenEvent::Rebound(result) => {
                    self.model_open_rx = None;
                    self.bottom.poll();
                    let failed = result.is_err();
                    self.status = match result {
                        Ok(note) => {
                            self.weight_brush.end_and_clear();
                            self.history = Default::default();
                            self.set_selected(None);
                            self.vertex_query = None;
                            format!("绑定已重新计算。{note}")
                        }
                        Err(error) => {
                            self.project_alert = Some(error.clone());
                            error
                        }
                    };
                    self.bottom.complete(&self.status, failed);
                    changed = true;
                }
                ModelOpenEvent::BodyResult(result) => {
                    use crate::ui::bottom::Level;
                    self.body_attempted = true;
                    match result {
                        Ok(note) => self.bottom.add(Level::Ok, &note),
                        Err(note) => self.bottom.add(Level::Warn, &note),
                    }
                    changed = true;
                }
                ModelOpenEvent::Done { path, result } => {
                    self.model_open_rx = None;
                    match (path, result) {
                        (None, _) => self.model_note.clear(),
                        (Some(path), Ok(note)) => {
                            let editing = self.partition.is_some(); if editing { self.close_partition(); }
                            let startup = self.initial.take().is_some();
                            if self.model_path.as_ref() != Some(&path) || (!editing && !startup) {
                                self.adopt_model(path);
                            } else if editing {
                                self.weight_brush.end_and_clear();
                                self.history = Default::default();
                                self.flash_region(0);
                            }
                            self.bottom.poll();
                            self.bottom.add(crate::ui::bottom::Level::Ok, &note);
                            if editing || std::env::var_os("MBS_FIRST_FRAME_ONLY").is_some() {
                                self.bottom.complete(&note, false);
                            } else {
                                self.bottom.progress("正在加载编辑数据");
                            }
                            self.model_note = note.clone();
                            self.status = note;
                        }
                        (Some(path), Err(error)) => {
                            let partition_error = error.strip_prefix(crate::render::service::PARTITION_REQUIRED);
                            let needs_partition = partition_error.is_some();
                            let error = partition_error.unwrap_or(&error).to_owned();
                            self.bottom.poll();
                            self.bottom.complete(&error, true);
                            if let Some(work) = self.partition.as_mut() {
                                work.binding_error(&error);
                                self.status = error;
                                changed = true;
                                continue;
                            }
                            if needs_partition
                                && let Ok(mut work) = crate::ui::partition::Workspace::for_edit(&path, None)
                            {
                                work.binding_error(&error);
                                self.app_mode = super::AppMode::Edit;
                                self.partition = Some(work);
                                self.status = error;
                                changed = true;
                                continue;
                            }
                            // An earlier geometry swap may have finished before this request failed.
                            if let Some(rig) = self.shared_rig.get() {
                                if self.model_path.as_ref() != Some(&rig.model_path) {
                                    self.adopt_model(rig.model_path.clone());
                                }
                            }
                            self.project_alert = Some(error.clone());
                            self.model_note = error.clone();
                            self.status = error;
                        }
                    }
                    changed = true;
                }
            }
        }
        if disconnected {
            self.model_open_rx = None;
            self.model_note = "模型加载线程异常终止".into();
            self.bottom.complete(&self.model_note, true);
            self.status = "模型加载线程异常终止".into();
            changed = true;
        }
        changed
    }

    /// Adopt a model the render thread loaded successfully.
    ///
    /// The runtime now works on the new file (annotation and morph sidecars
    /// are looked up next to it), and every piece of state that described the
    /// previous model is dropped.
    fn adopt_model(&mut self, path: PathBuf) {
        match crate::runtime::set_model_path(&path) {
            Ok(canonical) => {
                self.model_path = Some(canonical);
                self.model_name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
            }
            Err(error) => {
                self.model_note = format!("模型路径不可用：{error:#}");
            }
        }
        self.vertex_query = None;
        self.pending_pick = None;
        self.shared_rig
            .set_skin_view(crate::render::service::SkinView::Selection);
        // The new model gets its own auto-detection round.
        self.close_hand_editor();
        self.detection_labels = Default::default();
        self.face_draft = None;
        self.auto_detect_checked = false;
        // Undo history, selections and visibility all describe the old model.
        self.history = Default::default();
        // 权重涂抹的顶点下标同样属于旧模型：收起面板并丢弃未决请求/回传。
        self.weight_brush.open = false;
        self.weight_brush.end_and_clear();
        self.regions = Default::default();
        self.region_scroll = gpui_kit::ScrollHandle::new();
        if let Ok(mut guard) = self.hidden_parts.lock() {
            guard.clear();
        }
        if let Ok(mut guard) = self.hidden_bones.lock() {
            guard.clear();
        }
        if let Ok(mut guard) = self.morph_weights.lock() {
            guard.clear();
        }
        self.morph_sliders.clear();
        self.set_selected(None);
        self.set_selected_part(None);
        self.tree_expanded.clear();
        self.tree_root_open = true;
        // 部件确认的待写回选择与下拉都属于旧模型。
        self.part_pending.clear();
        self.part_menu_open = None;

        self.part_groups_open = [model_core::face::parts::PartKind::Body]
            .into_iter()
            .collect();

        // The markers of the new model are a fresh baseline.
        self.annotation_saved = None;
        self.shape_restore_pending = true;
        self.annotation_adjust_active = false;
        self.annotation_suspended = false;
        self.annotation_drag = None;
        if let Ok(mut pose) = self.pose.lock() {
            pose.reset_all();
        }
        self.sculpt_camera = None;
    }
}

/// Drain the loader channel.
///
/// Returns the events and whether the worker died before delivering a
/// result. A worker that delivered its result and then exited is the normal
/// end of a round, not a crash.
fn drain_model_events(rx: &mpsc::Receiver<ModelOpenEvent>) -> (Vec<ModelOpenEvent>, bool) {
    let mut events: Vec<ModelOpenEvent> = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(event) => events.push(event),
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                let died = events.is_empty();
                return (events, died);
            }
        }
    }
    (events, false)
}

/// The .glb files of one directory, sorted by name.
///
/// The second value carries the message the picker shows when the directory
/// cannot be read or holds no model.
pub(crate) fn list_glb_files(dir: &std::path::Path) -> (Vec<PathBuf>, Option<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(failure) => return (Vec::new(), Some(format!("无法读取目录：{failure}"))),
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return (files, Some("该目录里没有 .glb 文件".into()));
    }
    (files, None)
}

#[cfg(test)]
mod tests {
    // A glob import would also pull in the `test` macro that the GPUI kit
    // re-exports, and that shadows the built-in `#[test]` attribute.
    use super::{ModelOpenEvent, drain_model_events, list_glb_files};
    use std::sync::mpsc;

    /// The picker must list exactly the .glb files of a directory and report
    /// an empty directory instead of failing silently.
    #[test]
    fn lists_the_glb_files_of_a_directory() {
        let dir = std::env::temp_dir().join("model-bones-picker-probe");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b.glb"), b"glb").unwrap();
        std::fs::write(dir.join("a.GLB"), b"glb").unwrap();
        std::fs::write(dir.join("note.txt"), b"txt").unwrap();
        std::fs::create_dir_all(dir.join("nested.glb")).unwrap();
        let (files, error) = list_glb_files(&dir);
        let names: Vec<String> = files
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.GLB".to_string(), "b.glb".to_string()]);
        assert!(
            error.is_none(),
            "a directory with models must not report an error"
        );

        let empty = std::env::temp_dir().join("model-bones-picker-empty");
        std::fs::create_dir_all(&empty).unwrap();
        let (files, error) = list_glb_files(&empty);
        assert!(files.is_empty());
        assert!(error.is_some(), "an empty directory must be reported");

        let (files, error) = list_glb_files(&dir.join("missing"));
        assert!(files.is_empty());
        assert!(error.is_some(), "a missing directory must be reported");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&empty).ok();
    }

    /// A worker that delivered its result and then exited is the normal end
    /// of a round. The UI must not turn that into a crash report.
    #[test]
    fn a_finished_worker_is_not_reported_as_a_crash() {
        let (tx, rx) = mpsc::channel();
        tx.send(ModelOpenEvent::Done {
            path: None,
            result: Ok("已加载".into()),
        })
        .unwrap();
        drop(tx);
        let (events, disconnected) = drain_model_events(&rx);
        assert_eq!(events.len(), 1);
        assert!(
            !disconnected,
            "a delivered result must not look like an abnormal termination"
        );
    }

    /// A worker that dies before answering is a real abnormal termination
    /// and has to be reported.
    #[test]
    fn a_worker_that_dies_without_a_result_is_reported() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        let (events, disconnected) = drain_model_events(&rx);
        assert!(events.is_empty());
        assert!(
            disconnected,
            "a worker that never answered must be reported"
        );
    }
}
