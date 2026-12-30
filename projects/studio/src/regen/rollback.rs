use super::{
    LiveSculpt, RenderCommand, StudioSculpt, face_artifact, request_body_reload,
    sculpt_artifact, write_atomic,
};
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::mpsc,
};

#[derive(Default)]
pub(super) struct Snapshot(Vec<(PathBuf, Option<Vec<u8>>)>);

impl Snapshot {
    pub(super) fn track(&mut self, path: &Path) -> Result<()> {
        let original = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("读取保存前快照 {}", path.display())),
        };
        self.0.push((path.to_owned(), original));
        Ok(())
    }

    pub(super) fn track_atomic(&mut self, path: &Path) -> Result<()> {
        self.track(path)?;
        let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        ensure!(
            !temp
                .try_exists()
                .with_context(|| format!("检查临时文件 {}", temp.display()))?,
            "临时文件已存在，未覆盖 {}",
            temp.display()
        );
        self.0.push((temp, None));
        Ok(())
    }

    pub(super) fn track_sidecar(&mut self, path: &Path) -> Result<()> {
        self.track_atomic(path)?;
        self.track(&path.with_extension("json.bak"))
    }

    pub(super) fn track_face_chain(&mut self, model: &Path) -> Result<()> {
        for suffix in ["rig", "weights", "pose_reanchored"] {
            self.track_atomic(&face_artifact(model, suffix)?)?;
        }
        // generate::run stages in a unique backup directory. Keep that recovery copy.
        let morphs = face_artifact(model, "morphs")?;
        self.track(&morphs)?;
        self.track(&sculpt_artifact(model)?)
    }

    pub(super) fn rollback(
        self,
        original: anyhow::Error,
        model: &Path,
        renderer: Option<&mpsc::Sender<RenderCommand>>,
        live: Option<&LiveSculpt>,
    ) -> anyhow::Error {
        let mut errors = Vec::new();
        let mut keep_backups = Vec::new();
        for (path, bytes) in self.0 {
            if keep_backups.contains(&path) {
                errors.push(format!("主文件恢复失败，未改动备份 {}", path.display()));
                continue;
            }
            if let Err(e) = restore(&path, bytes.as_deref()) {
                // A sidecar's .bak may now be the only remaining copy of its original.
                if bytes.is_some() {
                    keep_backups.push(path.with_extension("json.bak"));
                }
                errors.push(format!("{e:#}"));
            }
        }
        // ReloadBody republishes rig and annotations, not the live morph project.
        if let Some(live) = live {
            if let Err(e) = restore_sculpt(model, live) {
                errors.push(format!(
                    "恢复内存修形 {}：{e:#}",
                    face_artifact(model, "morphs")
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|error| format!("<{error}>"))
                ));
            }
        }
        if let Some(tx) = renderer {
            if let Err(e) = request_body_reload(tx) {
                errors.push(format!("回滚后重载渲染器 {}：{e:#}", model.display()));
            }
        }
        if errors.is_empty() {
            original
        } else {
            anyhow!(
                "回滚不完整：{}；原始保存错误：{original:#}",
                errors.join("；")
            )
        }
    }
}

fn restore(path: &Path, original: Option<&[u8]>) -> Result<()> {
    if let Some(bytes) = original {
        if !fs::read(path).is_ok_and(|current| current == bytes) {
            write_atomic(path, bytes).with_context(|| format!("恢复文件 {}", path.display()))?;
        }
    } else if let Err(e) = fs::remove_file(path) {
        if e.kind() != ErrorKind::NotFound {
            return Err(e).with_context(|| format!("删除新增文件 {}", path.display()));
        }
    }
    Ok(())
}

fn restore_sculpt(model: &Path, live: &LiveSculpt) -> Result<()> {
    let path = face_artifact(model, "morphs")?;
    let loaded = StudioSculpt::load_render_mesh(model)?;
    let mut previous = StudioSculpt::load(&loaded, &path)?.context("找不到原头壳")?;
    previous.runtime()?;
    previous.activate(&path);
    let mut current = live.lock().map_err(|_| anyhow!("修形工程锁已损坏"))?;
    ensure!(current.edit.is_none(), "存在未保存的修形，未覆盖");
    ensure!(current.compatible(&previous), "模型几何已改变，未覆盖");
    *current = previous;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regen::{Draft, save_and_rebuild};
    use std::time::Duration;

    fn fixture(name: &str) -> Result<PathBuf> {
        let dir = crate::project::workdir()?.join(format!("regen-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        // 工程按模型路径索引，模型文件必须真实存在。
        fs::write(dir.join("fixture.glb"), b"glb")?;
        Ok(dir)
    }

    fn write(path: &Path, bytes: &[u8]) -> Result<()> {
        fs::create_dir_all(path.parent().context("缺少父目录")?)?;
        fs::write(path, bytes)?;
        Ok(())
    }

    fn body_path(model: &Path) -> Result<PathBuf> {
        crate::project::data_path(
            model,
            crate::project::Group::Annotations,
            crate::project::files::BODY_LANDMARKS,
        )
    }

    #[test]
    fn attachments_only_skip_body_reload_and_preserve_markers() -> Result<()> {
        let dir = fixture("attachments-only")?;
        let model = dir.join("fixture.glb");
        let body = body_path(&model)?;
        write(&body, b"unchanged")?;
        let draft = Draft {
            attachments: Some(model_core::arp::attachments::Plan {
                voxel_resolution: 7,
                signature: "sample".into(), selected: Default::default(),
            }),
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        std::thread::scope(|scope| -> Result<()> {
            let worker = scope.spawn(|| save_and_rebuild(&model, &[], "01", false, false, draft, None, &tx, |_| {}));
            let RenderCommand::BindAttachments { path, reply, .. } = rx.recv_timeout(Duration::from_secs(5))? else {
                panic!("expected attachment-only command")
            };
            assert_eq!(path, model);
            reply.send(Ok(String::new())).unwrap();
            assert!(worker.join().unwrap()?.contains("身体部件"));
            assert!(rx.try_recv().is_err());
            assert_eq!(fs::read(&body)?, b"unchanged");
            Ok(())
        })
    }

    #[test]
    fn reload_failure_restores_body_backup_and_deleted_notes_before_retry() -> Result<()> {
        let dir = fixture("reload")?;
        let model = dir.join("fixture.glb");
        let body = body_path(&model)?;
        let backup = body.with_extension("json.bak");
        let notes = crate::project::data_path(
            &model,
            crate::project::Group::Annotations,
            crate::project::files::FINGER_DRAFT,
        )?;
        crate::loader::write_body_annotations(&model, "01", &[])?;
        let before = fs::read(&body)?;
        write(&backup, b"previous backup")?;
        write(&notes, b"draft")?;
        let mut draft = Draft::default();
        draft.notes.dirty = true;
        let (tx, rx) = mpsc::channel();
        std::thread::scope(|scope| -> Result<()> {
            let worker = scope.spawn(|| {
                save_and_rebuild(&model, &[], "02", true, false, draft, None, &tx, |_| {})
            });
            for reason in ["first error", "retry error"] {
                let RenderCommand::ReloadBody { reply } =
                    rx.recv_timeout(Duration::from_secs(5))?
                else {
                    panic!("expected body reload")
                };
                if reason == "first error" {
                    assert_ne!(fs::read(&body)?, before);
                    assert!(!notes.try_exists()?);
                } else {
                    assert_eq!(fs::read(&body)?, before);
                    assert_eq!(fs::read(&backup)?, b"previous backup");
                    assert_eq!(fs::read(&notes)?, b"draft");
                }
                reply.send(Err(reason.into())).unwrap();
            }
            let message = worker.join().unwrap().unwrap_err().to_string();
            for term in ["回滚不完整", "重载渲染器", "first error", "retry error"] {
                assert!(message.contains(term), "{message}");
            }
            Ok(())
        })?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn rollback_collects_restore_and_delete_errors_and_continues() -> Result<()> {
        let dir = fixture("errors")?;
        let model = dir.join("fixture.glb");
        let rig = face_artifact(&model, "rig")?;
        let weights = face_artifact(&model, "weights")?;
        let morphs = face_artifact(&model, "morphs")?;
        let sculpt = sculpt_artifact(&model)?;
        write(&rig, b"rig")?;
        write(&morphs, b"before")?;
        let mut snapshot = Snapshot::default();
        snapshot.track_face_chain(&model)?;
        fs::remove_file(&rig)?;
        fs::create_dir(&rig)?;
        fs::create_dir_all(weights.parent().context("缺少父目录")?)?;
        fs::create_dir(&weights)?;
        write(&morphs, b"changed")?;
        write(&sculpt, b"new")?;
        let error = snapshot
            .rollback(anyhow!("original"), &model, None, None)
            .to_string();
        for term in [
            "回滚不完整",
            "恢复文件",
            "rig.json",
            "删除新增文件",
            "weights.json",
            "original",
        ] {
            assert!(error.contains(term), "{error}");
        }
        assert!(rig.is_dir() && weights.is_dir());
        assert_eq!(fs::read(morphs)?, b"before");
        assert!(!sculpt.try_exists()?);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn failed_sidecar_restore_keeps_the_recovery_copy() -> Result<()> {
        let dir = fixture("backup")?;
        let model = dir.join("fixture.glb");
        let body = body_path(&model)?;
        let backup = body.with_extension("json.bak");
        write(&body, b"original")?;
        let mut snapshot = Snapshot::default();
        snapshot.track_sidecar(&body)?;
        fs::rename(&body, &backup)?;
        fs::create_dir(&body)?;
        let error = snapshot.rollback(anyhow!("failed"), &model, None, None);
        assert!(error.to_string().contains("body-landmarks.json.bak"));
        assert_eq!(fs::read(backup)?, b"original");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn missing_new_files_are_not_rollback_errors() -> Result<()> {
        let dir = fixture("missing")?;
        let model = dir.join("fixture.glb");
        let mut snapshot = Snapshot::default();
        snapshot.track_sidecar(&body_path(&model)?)?;
        let error = snapshot.rollback(anyhow!("original"), &model, None, None);
        assert_eq!(error.to_string(), "original");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
