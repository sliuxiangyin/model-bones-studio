//! 场景路径规则：授权根、相对路径规范化、链接越界与 glTF 外部资源检查。
//!
//! 授权根定为场景 JSON 所在目录的规范路径。资产与外部资源路径必须相对且
//! 解析后仍位于授权根内；同时检查链接/目录联接解析后的真实位置，任何越界
//! 都返回带「授权根」的明确诊断，与实际文件缺失区分。

use std::{
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::asset::declared_external_inputs;

/// 文件是否位于授权根内；大小写口径与 Windows 一致。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetResolution {
    /// 规范化后的相对路径（相对授权根）。
    pub relative: PathBuf,
    /// 解析后的绝对路径（存在前缀已解析链接）。
    pub absolute: PathBuf,
    /// 目标文件当前是否存在。
    pub exists: bool,
}

/// 解析路径：转绝对路径、清理点段，把最长已存在祖先规范化后拼回尾部。
pub fn resolve_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("无法读取当前工作目录以解析路径")?
            .join(path)
    };
    let cleaned = lexical_clean(&absolute)?;
    let mut probe = cleaned.clone();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if fs::symlink_metadata(&probe).is_ok() {
            let canonical = fs::canonicalize(&probe)
                .with_context(|| format!("无法解析路径 {}（可能链接断链）", probe.display()))?;
            let mut resolved = strip_verbatim_prefix(canonical);
            for part in tail.iter().rev() {
                resolved.push(part);
            }
            return Ok(resolved);
        }
        let Some(name) = probe.file_name().map(|name| name.to_os_string()) else {
            return Ok(cleaned);
        };
        tail.push(name);
        if !probe.pop() {
            return Ok(cleaned);
        }
    }
}

/// 场景文件的授权根：场景文件所在目录的规范路径，必须存在且是目录。
pub fn document_root(document_path: &Path) -> Result<PathBuf> {
    let resolved = resolve_path(document_path)?;
    let parent = resolved
        .parent()
        .context("场景文件路径缺少所在目录")?
        .to_path_buf();
    let metadata = fs::metadata(&parent)
        .with_context(|| format!("保存或打开场景的目录不存在：{}", parent.display()))?;
    ensure!(
        metadata.is_dir(),
        "场景文件所在路径不是目录：{}",
        parent.display()
    );
    Ok(strip_verbatim_prefix(fs::canonicalize(&parent)?))
}

/// 校验并规范化文档里的相对路径字符串（不访问文件系统）。
pub fn normalize_relative_path(input: &str) -> Result<PathBuf> {
    ensure!(!input.trim().is_empty(), "资产路径不能为空");
    ensure!(!input.contains('\0'), "资产路径包含空字符");
    let raw = Path::new(input);
    if raw.is_absolute() {
        bail!("资产路径「{input}」是绝对路径，必须相对场景文件目录");
    }
    let mut normalized = PathBuf::new();
    for component in raw.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => {
                if !normalized.pop() {
                    bail!("资产路径「{input}」越出场景目录授权根：父目录 .. 已超出根目录");
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                bail!("资产路径「{input}」是绝对路径，必须相对场景文件目录")
            }
        }
    }
    ensure!(
        !normalized.as_os_str().is_empty(),
        "资产路径「{input}」规范化后为空"
    );
    Ok(normalized)
}

/// 把相对路径写回文档时的统一形式：正斜杠分隔。
pub fn slash_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// 解析文档中的资产路径：词法越界与链接跳转越界分别给出诊断。
pub fn resolve_asset_path(root: &Path, input: &str) -> Result<AssetResolution> {
    let relative = normalize_relative_path(input)?;
    let candidate = root.join(&relative);
    let (absolute, exists) = resolve_under_root(root, &candidate)
        .map_err(|reason| anyhow!("资产路径「{input}」{reason}"))?;
    if exists && !fs::metadata(&absolute).is_ok_and(|meta| meta.is_file()) {
        bail!("资产路径「{input}」指向目录或特殊文件，不是可加载的资产文件");
    }
    Ok(AssetResolution {
        relative,
        absolute,
        exists,
    })
}

/// 解析重新关联输入：相对路径按授权根解释，绝对路径只允许落在授权根内。
pub fn resolve_relink_path(root: &Path, input: &Path) -> Result<(PathBuf, PathBuf)> {
    let (relative, absolute, exists) = if input.is_absolute() {
        let (absolute, exists) = resolve_under_root(root, input)
            .map_err(|reason| anyhow!("重新关联路径「{}」{reason}", input.display()))?;
        let relative = strip_root_ci(root, &absolute)
            .with_context(|| format!("重新关联路径 {} 越出场景目录授权根", input.display()))?;
        (relative, absolute, exists)
    } else {
        let text = input
            .to_str()
            .context("重新关联路径不是有效的 UTF-8 字符串")?;
        let resolution = resolve_asset_path(root, text)?;
        (resolution.relative, resolution.absolute, resolution.exists)
    };
    ensure!(
        exists && absolute.is_file(),
        "重新关联的文件不存在或不是文件：{}",
        absolute.display()
    );
    Ok((relative, absolute))
}

/// 检查资产声明与已加载的外部资源都在授权根内，任何越界都先于解码拒绝。
pub fn validate_external_inputs(root: &Path, asset_id: &str, asset_absolute: &Path) -> Result<()> {
    let declared = declared_external_inputs(asset_absolute);
    validate_external_list(root, asset_id, declared.iter().map(PathBuf::as_path))
}

/// 校验一组外部资源路径：允许落在根内，越界或经链接跳转越界都拒绝。
pub fn validate_external_list<'a>(
    root: &Path,
    asset_id: &str,
    paths: impl IntoIterator<Item = &'a Path>,
) -> Result<()> {
    for path in paths {
        let probe = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        if let Err(reason) = resolve_under_root(root, &probe) {
            bail!(
                "资产 {asset_id} 的 glTF 外部资源「{}」{reason}",
                path.display()
            );
        }
    }
    Ok(())
}

/// 计算已有资产相对授权根的路径，用于保存时写出工程相对路径。
pub fn relative_to_root(root: &Path, asset_path: &Path) -> Result<PathBuf> {
    relative_to_root_inner(root, asset_path, false)
}

/// 计算缺失占位相对授权根的路径：允许目标文件暂时缺失，但仍校验授权根与链接。
pub fn relative_to_root_allow_missing(root: &Path, asset_path: &Path) -> Result<PathBuf> {
    relative_to_root_inner(root, asset_path, true)
}

fn relative_to_root_inner(root: &Path, asset_path: &Path, allow_missing: bool) -> Result<PathBuf> {
    let resolved = resolve_path(asset_path)?;
    let (absolute, exists) = resolve_under_root(root, &resolved).map_err(|reason| {
        anyhow!(
            "资产路径「{}」{reason}，无法写入相对路径",
            asset_path.display()
        )
    })?;
    if !allow_missing || exists {
        ensure!(
            exists && absolute.is_file(),
            "资产文件不存在或不是文件，无法写入相对路径：{}",
            asset_path.display()
        );
    }
    strip_root_ci(root, &absolute)
        .with_context(|| format!("资产路径 {} 越出场景目录授权根", asset_path.display()))
}

/// 把绝对路径解析到授权根内：返回解析后的绝对路径和是否存在。
fn resolve_under_root(
    root: &Path,
    candidate: &Path,
) -> std::result::Result<(PathBuf, bool), String> {
    let cleaned = lexical_clean(candidate).map_err(|error| format!("无效：{error:#}"))?;
    if !is_within(root, &cleaned) {
        return Err(format!(
            "越出场景目录授权根目录：{}（授权根 {}）",
            cleaned.display(),
            root.display()
        ));
    }
    let mut probe = cleaned.clone();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if fs::symlink_metadata(&probe).is_ok() {
            let canonical = fs::canonicalize(&probe).map_err(|error| {
                format!("链接无法解析（可能断链）：{}（{error}）", probe.display())
            })?;
            let canonical = strip_verbatim_prefix(canonical);
            if !is_within(root, &canonical) {
                return Err(format!(
                    "经链接跳转越出场景目录授权根目录：{} 解析到 {}",
                    cleaned.display(),
                    canonical.display()
                ));
            }
            let mut resolved = canonical;
            for part in tail.iter().rev() {
                resolved.push(part);
            }
            return Ok((resolved, tail.is_empty()));
        }
        let Some(name) = probe.file_name().map(|name| name.to_os_string()) else {
            return Err(format!("无法解析 {} 的父目录", cleaned.display()));
        };
        tail.push(name);
        if !probe.pop() {
            return Err(format!("无法解析 {} 的父目录", cleaned.display()));
        }
    }
}

/// 词法清理：按组件处理 . 与 ..，不访问文件系统。
pub fn lexical_clean(path: &Path) -> Result<PathBuf> {
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => cleaned.push(prefix.as_os_str()),
            Component::RootDir => cleaned.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !cleaned.pop() {
                    bail!("路径无法回退到上级：{}", path.display());
                }
            }
            Component::Normal(part) => cleaned.push(part),
        }
    }
    Ok(cleaned)
}

/// 路径是否位于授权根内（按组件、Windows 忽略大小写）。
pub fn is_within(root: &Path, path: &Path) -> bool {
    let root_parts = comparison_parts(root);
    let path_parts = comparison_parts(path);
    path_parts.len() >= root_parts.len() && path_parts[..root_parts.len()] == root_parts[..]
}

/// 去掉授权根前缀得到相对路径；不在根内返回 None。
pub fn strip_root_ci(root: &Path, path: &Path) -> Option<PathBuf> {
    if !is_within(root, path) {
        return None;
    }
    let skip = root.components().count();
    let mut relative = PathBuf::new();
    for component in path.components().skip(skip) {
        relative.push(component.as_os_str());
    }
    if relative.as_os_str().is_empty() {
        None
    } else {
        Some(relative)
    }
}

fn comparison_parts(path: &Path) -> Vec<String> {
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

pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_are_normalized_and_escapes_rejected() {
        assert_eq!(
            normalize_relative_path("./assets/../assets/chair.glb").unwrap(),
            PathBuf::from("assets/chair.glb")
        );
        assert!(normalize_relative_path("../outside.glb").is_err());
        assert!(normalize_relative_path("assets/../../outside.glb").is_err());
        assert!(normalize_relative_path("C:\\abs\\chair.glb").is_err());
        assert!(normalize_relative_path("/abs/chair.glb").is_err());
        assert!(normalize_relative_path("").is_err());
    }

    #[test]
    fn slash_path_uses_forward_slashes() {
        assert_eq!(
            slash_path(Path::new("assets/chair.glb")),
            "assets/chair.glb"
        );
    }
}
