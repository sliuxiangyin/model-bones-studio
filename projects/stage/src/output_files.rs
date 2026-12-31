//! 场景输出成对提交：全部字节先暂存，再统一替换目标，失败时清理或恢复旧文件。

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};

static OUTPUT_TOKEN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 等待提交的一组输出：目标、已写入的临时文件与可能的原文件备份。
struct StagedOutput {
    target: PathBuf,
    temp: PathBuf,
    backup: Option<PathBuf>,
}

fn output_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// 与目标同目录的唯一临时名，用于本次提交的暂存与回滚备份。
fn temporary_sibling(target: &Path, tag: &str) -> Result<PathBuf> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .context("输出路径缺少文件名")?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let sequence = OUTPUT_TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(output_directory(target).join(format!(
        ".{name}.{}-{sequence}-{nanos}.{tag}",
        std::process::id()
    )))
}

fn cleanup_staged_temps(staged: &[StagedOutput]) {
    for entry in staged {
        if entry.temp.exists() {
            let _ = fs::remove_file(&entry.temp);
        }
    }
}

fn restore_backups(staged: &mut [StagedOutput]) {
    for entry in staged {
        if let Some(backup) = entry.backup.take() {
            let _ = fs::rename(backup, &entry.target);
        }
    }
}

/// 先创建全部输出目录并写入临时文件；任一步失败只清理本次临时文件。
fn stage_outputs(outputs: &[(&Path, &[u8])]) -> Result<Vec<StagedOutput>> {
    for (target, _) in outputs {
        let directory = output_directory(target);
        fs::create_dir_all(directory)
            .with_context(|| format!("无法创建输出目录 {}", directory.display()))?;
    }
    let mut staged: Vec<StagedOutput> = Vec::with_capacity(outputs.len());
    for (target, bytes) in outputs {
        let temp = temporary_sibling(target, "tmp")?;
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => file,
            Err(error) => {
                cleanup_staged_temps(&staged);
                return Err(error)
                    .with_context(|| format!("独占创建临时文件 {} 失败", temp.display()));
            }
        };
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = written {
            let _ = fs::remove_file(&temp);
            cleanup_staged_temps(&staged);
            return Err(error).with_context(|| format!("写入临时文件 {} 失败", temp.display()));
        }
        staged.push(StagedOutput {
            target: (*target).to_path_buf(),
            temp,
            backup: None,
        });
    }
    Ok(staged)
}

/// 暂存全部成功后，先备份已有目标，再统一替换；失败时恢复旧文件并清理临时文件。
fn commit_outputs(staged: &mut [StagedOutput]) -> Result<()> {
    for index in 0..staged.len() {
        let target = staged[index].target.clone();
        match fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.is_dir() => {
                restore_backups(&mut staged[..index]);
                cleanup_staged_temps(staged);
                bail!("输出路径已存在且是目录：{}", target.display());
            }
            Ok(_) => {
                let backup = match temporary_sibling(&target, "bak") {
                    Ok(path) => path,
                    Err(error) => {
                        restore_backups(&mut staged[..index]);
                        cleanup_staged_temps(staged);
                        return Err(error);
                    }
                };
                if let Err(error) = fs::rename(&target, &backup) {
                    restore_backups(&mut staged[..index]);
                    cleanup_staged_temps(staged);
                    return Err(error)
                        .with_context(|| format!("备份已有输出 {} 失败", target.display()));
                }
                staged[index].backup = Some(backup);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                restore_backups(&mut staged[..index]);
                cleanup_staged_temps(staged);
                return Err(error)
                    .with_context(|| format!("检查输出路径 {} 失败", target.display()));
            }
        }
    }
    for index in 0..staged.len() {
        let target = staged[index].target.clone();
        if let Err(error) = fs::rename(&staged[index].temp, &target) {
            for committed in &staged[..index] {
                let _ = fs::remove_file(&committed.target);
            }
            restore_backups(staged);
            cleanup_staged_temps(staged);
            return Err(error).with_context(|| format!("替换输出 {} 失败", target.display()));
        }
    }
    for entry in staged.iter_mut() {
        if let Some(backup) = entry.backup.take() {
            let _ = fs::remove_file(backup);
        }
    }
    Ok(())
}

/// 场景输出成对提交：全部字节先校验并暂存，再统一替换目标。
pub(super) fn write_scene_outputs(outputs: &[(&Path, &[u8])]) -> Result<()> {
    let mut staged = stage_outputs(outputs)?;
    commit_outputs(&mut staged)
}
