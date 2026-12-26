//! Background solve. Validate against the exact shell before publishing to the editor.
use super::{StudioSculpt, bytes, loader, runtime};
use anyhow::{Context, Result, ensure};
use model_core::{
    annotation::lip_sides,
    face::{
        jaw_package::{self, Source},
        morph::jaw_preview::{Preview, decode_native},
        shell::WeldedShell,
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(crate) const FILE: &str = "jaw-native.json";

pub(super) struct Update {
    package: Vec<u8>,
    preview: Preview,
    source: PathBuf,
    hashes: [String; 3],
    target: PathBuf,
    previous: Option<Vec<u8>>,
}

impl Update {
    pub(super) fn solve(
        model: &Path,
        out: &Path,
        shell: &WeldedShell,
        status: &mut impl FnMut(String),
    ) -> Result<Self> {
        let project = out
            .parent()
            .and_then(Path::parent)
            .context("缺少模型工程目录")?;
        let source = project.join("annotations/faceit-landmarks.json");
        let target = out.with_file_name(FILE);
        let previous = bytes(&target)?;
        let raw = fs::read(&source)?;
        let (points, _) = jaw_package::landmarks(&raw)?;
        lip_sides::project_automatic(&lip_sides::path(model)?, &points, shell)?;
        let input = Source::read(&source)?;
        ensure!(input.marks == raw, "面部标注已产生新版本");
        let hashes = input.hashes();
        let template = runtime::resource("assets/faceit/faceit_def_pose.json")?;
        status("Rust 重算八点嘴型 · 热扩散权重、九支点与四档张口".into());
        let package = input.generate(shell, template.parent().context("缺少面部模板目录")?)?;
        let preview = decode_native(
            project,
            &shell.mesh.positions,
            &shell.raw_to_welded,
            &package,
        )?;
        Ok(Self {
            package,
            preview,
            source,
            hashes,
            target,
            previous,
        })
    }

    pub(super) fn publish(self) -> Result<Preview> {
        ensure!(
            Source::read(&self.source)?.hashes() == self.hashes,
            "求解期间标注已改变，取消发布旧嘴型"
        );
        ensure!(
            bytes(&self.target)? == self.previous,
            "求解期间嘴型已被更新"
        );
        crate::project::write_atomic(&self.target, &self.package)?;
        Ok(self.preview)
    }
}

pub(crate) fn refresh(
    model: &Path,
    live: Option<&Arc<Mutex<StudioSculpt>>>,
    status: &mut impl FnMut(String),
) -> Result<()> {
    let out = crate::regen::face_artifact(model, "morphs")?;
    let loaded = loader::load_glb(model)?;
    let shell = loader::welded_head_shell(&loaded).context("未找到头壳")?;
    let update = Update::solve(model, &out, &shell, status)?;
    let mut editor = live
        .map(|s| s.lock().map_err(|_| anyhow::anyhow!("视口修形状态不可用")))
        .transpose()?;
    let preview = update.publish()?;
    if let Some(current) = editor.as_mut() {
        current.install_jaw(preview);
    }
    Ok(())
}
