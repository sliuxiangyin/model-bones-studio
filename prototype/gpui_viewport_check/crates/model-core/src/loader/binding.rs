//! Selection is separate from solving. Only the adaptive path uses the binding cache.
use super::{BindingInputs, LoadedCharacter, Strategy, Vertex, read_character};
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Explicit modes fail closed. Auto tries a compatible source skin first, then
/// the optional registered template, then the built-in adaptive solver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingMode {
    Auto { template: Option<PathBuf> },
    Original,
    Smplx(PathBuf),
    Adaptive,
}

static STARTUP: OnceLock<BindingMode> = OnceLock::new();

/// Host startup only. Library callers can use load_glb_with_binding concurrently
/// for unrelated models without changing the renderer's reload policy.
pub fn configure_binding(mode: BindingMode) -> Result<()> {
    STARTUP
        .set(mode)
        .map_err(|_| anyhow::anyhow!("绑定策略已初始化"))
}

pub(super) fn startup() -> &'static BindingMode {
    STARTUP
        .get()
        .unwrap_or(&BindingMode::Auto { template: None })
}

pub fn load_glb_with_binding(path: &Path, mode: &BindingMode) -> Result<LoadedCharacter> {
    read_character(path, Strategy::Selected(mode)).map(|(model, _)| model)
}

pub(super) struct Bound {
    pub weights: crate::skinning::SkinWeights,
    pub hands: (usize, usize),
    pub source_rig: Option<crate::skeleton::DraftSkeleton>,
}

impl BindingInputs<'_> {
    pub(super) fn select(
        &self,
        mode: &BindingMode,
        file: &gltf::Gltf,
        vertices: &mut [Vertex],
        indices: &[u32],
        rebuild: bool,
    ) -> Result<Bound> {
        let original = |vertices: &mut [Vertex]| -> Result<Bound> {
            ensure!(file.document.skins().next().is_some(), "GLB 未包含 skin");
            let rig = super::original::source_rig(file, self.skeleton)?;
            let weights = super::original::read(file, self.mesh, &rig, self.parts)?;
            BindingInputs {
                skeleton: &rig,
                ..*self
            }
            .validate_external(&weights)?;
            super::original::restore_parts(file, &rig, self.parts, vertices)?;
            Ok(Bound {
                weights,
                hands: (0, 0),
                source_rig: Some(rig),
            })
        };
        let template = |path: &Path| -> Result<Bound> {
            let mut weights = super::smplx::transfer(path, self.mesh, self.skeleton)
                .with_context(|| format!("SMPL-X 模板 {}", path.display()))?;
            self.validate_external(&weights)?;
            super::smplx::adapt_regions(&mut weights, self.mesh, self.skeleton)?;
            let (weights, hands) = self.refine(weights);
            self.validate_external(&weights)?;
            Ok(Bound {
                weights,
                hands,
                source_rig: None,
            })
        };
        let adaptive = |vertices: &[Vertex]| {
            let (weights, hands) = self.adaptive(vertices, indices, rebuild)?;
            Ok(Bound {
                weights,
                hands,
                source_rig: None,
            })
        };
        match mode {
            BindingMode::Original => original(vertices).context("无法保留原始绑定"),
            BindingMode::Smplx(path) => template(path),
            BindingMode::Adaptive => adaptive(vertices),
            BindingMode::Auto { template: path } => {
                if file.document.skins().next().is_some() {
                    match original(vertices) {
                        Ok(result) => return Ok(result),
                        Err(e) => eprintln!("[binding] 跳过不兼容的原始蒙皮: {e:#}"),
                    }
                }
                if let Some(path) = path {
                    match template(path) {
                        Ok(result) => return Ok(result),
                        Err(e) => eprintln!("[binding] 模板迁移失败，改用自适应: {e:#}"),
                    }
                }
                adaptive(vertices)
            }
        }
    }
}
