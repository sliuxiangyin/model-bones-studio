//! Resource lookup for the bundled MediaPipe runtime and `.task` models.
//!
//! Resolution order: `MOTION_CAPTURE_ROOT` (if set), then ancestors of the
//! current working directory, then ancestors of the running executable. A
//! source run (`cargo run` from the crate root) and a packaged run (resources
//! beside the exe) therefore both work without compile-time absolute paths.

use std::path::PathBuf;

use anyhow::{bail, Result};

const ROOT_ENV: &str = "MOTION_CAPTURE_ROOT";

fn candidate_roots() -> Vec<PathBuf> {
    if let Some(root) = std::env::var_os(ROOT_ENV) {
        return vec![PathBuf::from(root)];
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_ancestors = |start: Option<PathBuf>| {
        let Some(mut dir) = start else { return };
        for _ in 0..7 {
            if !roots.contains(&dir) {
                roots.push(dir.clone());
            }
            match dir.parent() {
                Some(parent) => dir = parent.to_path_buf(),
                None => break,
            }
        }
    };
    push_ancestors(std::env::current_dir().ok());
    push_ancestors(std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from)));
    roots
}

/// Resolve a file relative to the crate root, e.g. `runtime/models/face_landmarker.task`.
pub fn resource(relative: &str) -> Result<PathBuf> {
    let roots = candidate_roots();
    for root in &roots {
        let path = root.join(relative);
        if path.is_file() {
            return Ok(path);
        }
    }
    let tried = roots
        .iter()
        .map(|root| root.join(relative).display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    bail!("resource `{relative}` not found. Set {ROOT_ENV} to the motion_capture crate root. Tried: {tried}");
}

/// Resolve a model shipped under `runtime/models/`.
pub fn model(name: &str) -> Result<PathBuf> {
    resource(&format!("runtime/models/{name}"))
}

/// Resolve the bundled `libmediapipe.dll`; `MEDIAPIPE_LIB` overrides it.
pub fn mediapipe_dll() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("MEDIAPIPE_LIB") {
        return Ok(PathBuf::from(path));
    }
    resource("runtime/mediapipe/libmediapipe.dll")
}
