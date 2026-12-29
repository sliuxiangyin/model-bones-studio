//! Executable-relative resource lookup.
//!
//! Nothing in the shipped binary may depend on `CARGO_MANIFEST_DIR`: that is a
//! compile-time path to the developer's checkout. Every asset, model and the
//! native MediaPipe library is resolved from the directory containing the
//! running exe (or, in a source checkout, one of its ancestors). A packaged
//! install only needs to place `runtime/` and `assets/` beside the exe.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

/// Optional override for custom install layouts. When set, it replaces the
/// exe/ancestor search entirely; the value is the directory that contains
/// `runtime/` and `assets/`.
const ROOT_OVERRIDE_ENV: &str = "MODEL_BONES_STUDIO_ROOT";

/// Candidate resource roots, nearest first. In a source tree this walks
/// `target/debug` -> `target` -> crate root -> `projects` -> workspace root.
fn candidate_roots() -> Vec<PathBuf> {
    if let Some(root) = std::env::var_os(ROOT_OVERRIDE_ENV) {
        return vec![PathBuf::from(root)];
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let mut dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut roots = Vec::new();
    // Cargo 1.100 debug test binaries may live under build/<crate>/<hash>/out.
    let depth = if cfg!(debug_assertions) { 9 } else { 6 };
    for _ in 0..depth {
        roots.push(dir.clone());
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => break,
        }
    }
    roots
}

fn searched_list(roots: &[PathBuf], relative: &str) -> String {
    roots
        .iter()
        .map(|root| root.join(relative).display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A fresh process has no selected model until --input or the first open.
///
/// The lock is a `RwLock` instead of a `OnceLock` because the viewport can
/// open another GLB at runtime: every later `model_path()` call (annotation
/// sidecars, morph sidecars, bake targets) then follows the new file.
static SELECTED_MODEL: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

pub static BODY_NODE_INDEX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Point the runtime at `path`. Replaces an earlier selection.
pub fn select_model(path: &Path) -> Result<()> {
    set_model_path(path).map(|_| ())
}

/// Switch the current model and return the canonical path that was stored.
///
/// The path is resolved once here, so later lookups never fail on a
/// half-typed or relative path.
pub fn set_model_path(path: &Path) -> Result<PathBuf> {
    let path = path.canonicalize()?;
    anyhow::ensure!(path.is_file(), "模型路径必须是文件");
    let mut guard = SELECTED_MODEL
        .write()
        .map_err(|_| anyhow::anyhow!("模型路径锁已失效"))?;
    *guard = Some(path.clone());
    Ok(path)
}

/// Only the explicit CLI input or a model opened in the editor can be active.
pub fn model_path() -> Result<PathBuf> {
    SELECTED_MODEL.read()
        .map_err(|_| anyhow::anyhow!("无法读取当前模型路径"))?
        .clone()
        .ok_or_else(|| anyhow::anyhow!("尚未打开模型，请选择 GLB 文件或使用 --input <模型.glb>"))
}

/// Explicit fixture lookup for GPU and annotation regressions only.
/// Never sets the editor's active model.
pub fn test_model_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("MODEL_BONES_TEST_MODEL") {
        return Ok(std::fs::canonicalize(path)?);
    }
    resource("workspace/characters/nren-12_preview.glb")
}

/// Resolve a required input file. Returns an error listing every path tried,
/// instead of silently falling back to a developer-only absolute location.
pub fn resource(relative: &str) -> Result<PathBuf> {
    let roots = candidate_roots();
    for root in &roots {
        let path = root.join(relative);
        if path.is_file() {
            return Ok(path);
        }
    }
    bail!(
        "resource `{relative}` was not found next to the executable. Tried: {}",
        searched_list(&roots, relative)
    )
}

/// Resolve an output directory. Existing directories win so development runs
/// keep writing to the checked-in artifacts; otherwise create one beside the
/// exe. Never writes into the source checkout from a packaged binary.
pub fn output_dir(relative: &str) -> Result<PathBuf> {
    use std::path::Component;
    if Path::new(relative).components().any(|part| {
        !matches!(part, Component::Normal(_) | Component::CurDir)
    }) {
        bail!("输出目录必须使用不含 .. 的相对路径");
    }
    validate_output_path(Path::new(relative))?;
    let roots = candidate_roots();
    for root in &roots {
        let path = root.join(relative);
        if path.is_dir() {
            validate_output_path(&path)?;
            return Ok(path);
        }
    }
    let path = roots
        .first()
        .ok_or_else(|| anyhow::anyhow!("no resource root could be determined"))?
        .join(relative);
    validate_output_path(&path)?;
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

/// Static asset trees are inputs, including when reached through a directory link.
pub fn validate_output_path(path: &Path) -> Result<()> {
    let contains_assets = |p: &Path| {
        p.components().any(|part| part.as_os_str().eq_ignore_ascii_case("assets"))
    };
    let ancestor = path.ancestors().find(|p| p.exists());
    if contains_assets(path)
        || ancestor.map(Path::canonicalize).transpose()?.as_deref().is_some_and(contains_assets)
    {
        bail!("assets 仅存放静态资源，不能用作输出目录：{}", path.display());
    }
    Ok(())
}

/// Edge length of the base-colour texture array.
///
/// The decoder and the GPU texture array must agree on this value, so it lives
/// here rather than in the loader: the renderer fits it to the device once it
/// knows the adapter limits.
///
/// The preferred value is `loader::TEXTURE_SIZE` (4096). `downlevel_defaults`
/// caps `max_texture_dimension_2d` at 2048, so on a device that cannot do
/// 4096 the array is created at 2048 instead of failing validation and
/// panicking at startup.
static TEXTURE_SIZE: std::sync::RwLock<u32> = std::sync::RwLock::new(crate::loader::TEXTURE_SIZE);

/// The texture edge length currently in use.
pub fn texture_size() -> u32 {
    TEXTURE_SIZE
        .read()
        .map(|size| *size)
        .unwrap_or(crate::loader::TEXTURE_SIZE)
}

/// Fit the texture edge length to what the device can do, and return it.
///
/// Rounded down to a power of two: the mip level count is derived with
/// `trailing_zeros` and the upload row alignment wants whole texels.
pub fn fit_texture_size(max_texture_dimension_2d: u32) -> u32 {
    let limit = max_texture_dimension_2d.min(crate::loader::TEXTURE_SIZE);
    let size = if limit == 0 { 1 } else { 1u32 << (31 - limit.leading_zeros()) };
    if let Ok(mut guard) = TEXTURE_SIZE.write() {
        *guard = size;
    }
    size
}

/// Make the bundled native library discoverable before the first `dlopen`.
/// An explicit `MEDIAPIPE_LIB` always wins, which keeps manual overrides and
/// the existing development workflow working.
pub fn configure_mediapipe() -> Result<()> {
    if std::env::var_os("MEDIAPIPE_LIB").is_some() {
        return Ok(());
    }
    let library = resource("runtime/mediapipe/libmediapipe.dll")?;
    // SAFETY: invoked at process start, before any worker thread is spawned
    // and before the mediapipe crate can load the native library.
    unsafe { std::env::set_var("MEDIAPIPE_LIB", library) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_files_stay_out_of_assets() {
        assert!(output_dir("assets/arp").is_err());
        assert!(output_dir("./Assets/characters").is_err());
        assert!(output_dir("tests/../assets").is_err());
        assert!(validate_output_path(Path::new("workspace/tests/faceit")).is_ok());
    }

    /// A fresh editor has no selection. Explicit opens update later lookups.
    #[test]
    fn model_path_follows_the_selected_file() {
        let previous = SELECTED_MODEL.write().unwrap().take();
        assert!(model_path().unwrap_err().to_string().contains("--input"));
        let file = std::env::temp_dir().join("model-bones-runtime-probe.glb");
        std::fs::write(&file, b"glb").unwrap();
        let stored = set_model_path(&file).expect("a written file must be accepted");
        assert_eq!(
            model_path().expect("the selected model must resolve"),
            stored
        );
        assert!(stored.is_absolute(), "the stored path must be canonical");
        // A directory is not a model.
        assert!(set_model_path(&std::env::temp_dir()).is_err());
        if let Ok(mut guard) = SELECTED_MODEL.write() {
            *guard = previous;
        }
        std::fs::remove_file(&file).ok();
    }
}
