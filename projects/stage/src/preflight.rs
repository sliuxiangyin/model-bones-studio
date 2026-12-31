//! 写入前的输入输出路径统一预检。
//!
//! 以文件实际身份（同一文件的硬链接）和解析后的规范化路径判定等价写法：
//! 相对路径、点段、符号链接、大小写差异以及尚未创建的输出目录都归一到同一键；
//! 一个路径是另一个路径的祖先目录（例如输出 `a.png` 与报告 `a.png/report.json`）
//! 也按路径组件判定为必需目录冲突。
//! 任何输出路径校验失败、输出两两冲突或输出与输入冲突都在首次写入前返回错误。

use std::{
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
};

use anyhow::{Result, bail};

use crate::image_io;

/// 参与预检的一个路径：标签用于错误定位，路径保留调用方传入的原始写法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IoPath {
    pub label: String,
    pub path: PathBuf,
}

impl IoPath {
    /// 构造一个带标签的待检路径。
    pub fn new(label: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            label: label.into(),
            path: path.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileId {
    volume: u64,
    index: u64,
}

#[derive(Debug)]
struct Resolved {
    label: String,
    path: PathBuf,
    key: String,
    parts: Vec<String>,
    identity: Option<FileId>,
}

/// 统一预检全部输入与输出。
///
/// 先校验每个输出路径本身合法（含文件名、不是目录、父路径不是文件），
/// 再按解析后的规范化路径与文件身份检测输出两两冲突及输出与输入冲突。
/// 返回错误时调用方尚未写出任何文件。
pub fn check_io(inputs: &[IoPath], outputs: &[IoPath]) -> Result<()> {
    for output in outputs {
        image_io::validate_output_path(&output.path)?;
    }
    let inputs: Vec<Resolved> = inputs.iter().map(resolve).collect();
    let outputs: Vec<Resolved> = outputs.iter().map(resolve).collect();
    for (index, output) in outputs.iter().enumerate() {
        for other in outputs.iter().skip(index + 1) {
            if let Some(reason) = conflict(output, other) {
                bail!(
                    "输出 {}（{}）与输出 {}（{}）路径冲突：{reason}；未写入任何文件",
                    output.label,
                    output.path.display(),
                    other.label,
                    other.path.display()
                );
            }
        }
        for input in &inputs {
            if let Some(reason) = conflict(output, input) {
                bail!(
                    "输出 {}（{}）与输入 {}（{}）路径冲突：{reason}；未写入任何文件",
                    output.label,
                    output.path.display(),
                    input.label,
                    input.path.display()
                );
            }
        }
    }
    Ok(())
}

fn conflict(left: &Resolved, right: &Resolved) -> Option<&'static str> {
    if left.key == right.key {
        return Some("规范化路径等价");
    }
    if let (Some(left_id), Some(right_id)) = (&left.identity, &right.identity)
        && left_id == right_id
    {
        return Some("文件身份相同（硬链接或同一文件）");
    }
    if is_strict_ancestor(left, right) || is_strict_ancestor(right, left) {
        return Some("一方路径是另一方的必需目录");
    }
    None
}

/// 按路径组件判断严格祖先，避免把相似文件名前缀（`a.png` 与 `a.png2`）当成目录关系。
fn is_strict_ancestor(ancestor: &Resolved, descendant: &Resolved) -> bool {
    ancestor.parts.len() < descendant.parts.len()
        && descendant.parts[..ancestor.parts.len()] == ancestor.parts[..]
}

fn resolve(entry: &IoPath) -> Resolved {
    let canonical = resolve_path(&entry.path);
    let key = comparison_key(&canonical);
    let parts = normalized_components(&canonical);
    let identity = file_identity(&canonical);
    Resolved {
        label: entry.label.clone(),
        path: entry.path.clone(),
        key,
        parts,
        identity,
    }
}

/// 解析路径：先做词法清理，再把最长已存在祖先规范化，拼回尚未创建的尾部。
fn resolve_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|directory| directory.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let cleaned = lexical_clean(&absolute);
    let mut probe = cleaned.clone();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if let Ok(canonical) = fs::canonicalize(&probe) {
            let mut resolved = strip_verbatim_prefix(canonical);
            for part in tail.iter().rev() {
                resolved.push(part);
            }
            return resolved;
        }
        let Some(name) = probe.file_name().map(|name| name.to_os_string()) else {
            return cleaned;
        };
        tail.push(name);
        if !probe.pop() {
            return cleaned;
        }
    }
}

/// 去掉点段并按父段回退，不访问文件系统。
fn lexical_clean(path: &Path) -> PathBuf {
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => cleaned.push(prefix.as_os_str()),
            Component::RootDir => cleaned.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                cleaned.pop();
            }
            Component::Normal(part) => cleaned.push(part),
        }
    }
    cleaned
}

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path
}

/// Windows 路径大小写不敏感，键按小写比较；其他平台保持原样。
fn comparison_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// 按组件归一化，与 `comparison_key` 使用相同的大小写口径。
fn normalized_components(path: &Path) -> Vec<String> {
    path.components()
        .map(|component| {
            let text = component.as_os_str().to_string_lossy();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text.into_owned()
            }
        })
        .collect()
}

#[cfg(windows)]
#[repr(C)]
struct FileTime {
    low: u32,
    high: u32,
}

#[cfg(windows)]
#[repr(C)]
struct ByHandleFileInformation {
    attributes: u32,
    creation_time: FileTime,
    last_access_time: FileTime,
    last_write_time: FileTime,
    volume_serial_number: u32,
    file_size_high: u32,
    file_size_low: u32,
    number_of_links: u32,
    file_index_high: u32,
    file_index_low: u32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandle(
        file: *mut std::ffi::c_void,
        information: *mut ByHandleFileInformation,
    ) -> i32;
}

#[cfg(windows)]
fn file_identity(path: &Path) -> Option<FileId> {
    use std::os::windows::io::AsRawHandle;

    let file = fs::File::open(path).ok()?;
    let mut information: ByHandleFileInformation = unsafe { std::mem::zeroed() };
    let succeeded = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) };
    if succeeded == 0 {
        return None;
    }
    Some(FileId {
        volume: u64::from(information.volume_serial_number),
        index: (u64::from(information.file_index_high) << 32)
            | u64::from(information.file_index_low),
    })
}

#[cfg(unix)]
fn file_identity(path: &Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path).ok()?;
    Some(FileId {
        volume: metadata.dev(),
        index: metadata.ino(),
    })
}

#[cfg(not(any(windows, unix)))]
fn file_identity(_path: &Path) -> Option<FileId> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_clean_resolves_parent_segments() {
        let cleaned = lexical_clean(Path::new("a/b/../c/./d"));
        if cfg!(windows) {
            assert!(cleaned.ends_with(Path::new("a/c/d")));
        } else {
            assert_eq!(cleaned, PathBuf::from("a/c/d"));
        }
    }

    #[test]
    fn resolve_keeps_missing_tail_under_existing_parent() {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let direct = resolve_path(&manifest);
        let indirect = resolve_path(
            &manifest
                .parent()
                .expect("清单应有父目录")
                .join("src")
                .join("..")
                .join("Cargo.toml"),
        );
        assert_eq!(comparison_key(&direct), comparison_key(&indirect));

        let missing = resolve_path(
            &manifest
                .parent()
                .unwrap()
                .join("no-such-dir")
                .join("out.png"),
        );
        assert!(missing.ends_with(Path::new("no-such-dir/out.png")));
    }

    #[test]
    fn output_path_validation_runs_before_conflict_check() {
        let output = IoPath::new("out", env!("CARGO_MANIFEST_DIR"));
        let error = check_io(&[], &[output]).unwrap_err();
        assert!(format!("{error:#}").contains("目录"));
    }
}
