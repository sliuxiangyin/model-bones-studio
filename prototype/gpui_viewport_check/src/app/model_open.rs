//! Open another GLB: the in-app picker and the load itself.
//!
//! The Win32 common dialog cannot be used on this machine: comdlg32 crashes
//! the process (STATUS_ACCESS_VIOLATION) as soon as the dialog opens, with
//! or without an owner window, with or without COM and with or without the
//! Explorer style. The file list is therefore drawn by GPUI itself.
//!
//! The load itself runs on a worker thread and the UI polls the outcome,
//! the same way the bake and annotation jobs report back.

use std::path::PathBuf;

use super::*;

/// Result of one "open another model" round.
pub(crate) enum ModelOpenEvent {
    /// The round ended. `path` is `None` when the load never started.
    Done {
        path: Option<PathBuf>,
        result: Result<String, String>,
    },
}

impl StudioPrototype {
    /// Show the file picker for another GLB.
    ///
    /// The bundled model stays loaded until a file is actually picked, so the
    /// app still starts on the checked-in character.
    pub(crate) fn open_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self
            .model_path
            .as_ref()
            .and_then(|path| path.parent())
            .map(|dir| dir.to_path_buf())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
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
        if self.model_open_rx.is_some() {
            self.status = "已有模型正在加载…".into();
            cx.notify();
            return;
        }
        let command_tx = self.render_command_tx.clone();
        let (tx, rx) = mpsc::channel();
        self.model_open_rx = Some(rx);
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.model_note = format!("正在加载 {name}…");
        self.status = format!("正在加载 {name}…");
        std::thread::spawn(move || {
            // A panic inside the worker must not look like a silent crash:
            // it is caught and reported like any other failed load.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                request_model_load(&command_tx, path.clone())
            }));
            let result = match outcome {
                Ok(result) => result,
                Err(payload) => Err(format!("模型加载线程异常终止：{}", panic_reason(&payload))),
            };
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
                ModelOpenEvent::Done { path, result } => {
                    self.model_open_rx = None;
                    match (path, result) {
                        (None, _) => self.model_note.clear(),
                        (Some(path), Ok(note)) => {
                            self.adopt_model(path);
                            self.model_note = note.clone();
                            self.status = note;
                        }
                        (Some(_), Err(error)) => {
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
        // Undo history, selections and visibility all describe the old model.
        self.history = Default::default();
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
        // The markers of the new model are a fresh baseline.
        self.annotation_saved = None;
        self.annotation_adjust_active = false;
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

/// Ask the render thread to load `path` and wait for its answer.
///
/// The render thread rebuilds the model on the same GPU device, so the
/// viewport keeps drawing while the file is loaded.
fn request_model_load(
    command_tx: &mpsc::Sender<crate::render::RenderCommand>,
    path: PathBuf,
) -> Result<String, String> {
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if command_tx
        .send(crate::render::RenderCommand::LoadModel {
            path,
            reply: reply_tx,
        })
        .is_err()
    {
        return Err("渲染线程已退出，无法加载模型".into());
    }
    reply_rx
        .recv()
        .unwrap_or_else(|error| Err(format!("渲染线程未回应：{error}")))
}

/// The text of a panic payload, for the error message.
fn panic_reason(payload: &Box<dyn std::any::Any + Send>) -> String {
    let any = &**payload as &dyn std::any::Any;
    if let Some(text) = any.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = any.downcast_ref::<String>() {
        text.clone()
    } else {
        "未知原因".to_string()
    }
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
    use super::{drain_model_events, list_glb_files, ModelOpenEvent};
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
        assert!(error.is_none(), "a directory with models must not report an error");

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
