//! 资产缓存：按规范化路径复用解码结果，失败不污染已加载对象。

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};

use super::data::AssetData;
use super::gltf_load::load_asset;

/// 资产缓存。每个来源路径只解码一次；重新加载总是从磁盘重解码，
/// 失败时保留原有条目并返回错误。
#[derive(Debug, Default)]
pub struct AssetCache {
    entries: BTreeMap<PathBuf, Arc<AssetData>>,
    requests: BTreeMap<PathBuf, usize>,
    decodes: BTreeMap<PathBuf, usize>,
    failures: BTreeMap<PathBuf, usize>,
}

impl AssetCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// 取已有条目或解码一次。命中缓存不重复解码。
    pub fn load(&mut self, path: &Path) -> Result<Arc<AssetData>> {
        let key = normalize_path(path)?;
        *self.requests.entry(key.clone()).or_default() += 1;
        if let Some(existing) = self.entries.get(&key) {
            return Ok(Arc::clone(existing));
        }
        self.decode_into(&key)
    }

    /// 强制从磁盘重新解码并覆盖缓存条目。
    ///
    /// 解码失败时原有条目保持不变，调用方拿到的仍是此前的对象。
    pub fn reload(&mut self, path: &Path) -> Result<Arc<AssetData>> {
        let key = normalize_path(path)?;
        *self.requests.entry(key.clone()).or_default() += 1;
        self.decode_into(&key)
    }

    fn decode_into(&mut self, key: &Path) -> Result<Arc<AssetData>> {
        match load_asset(key) {
            Ok(asset) => {
                let asset = Arc::new(asset);
                self.entries.insert(key.to_path_buf(), Arc::clone(&asset));
                *self.decodes.entry(key.to_path_buf()).or_default() += 1;
                Ok(asset)
            }
            Err(error) => {
                *self.failures.entry(key.to_path_buf()).or_default() += 1;
                Err(error)
            }
        }
    }

    pub fn get(&self, path: &Path) -> Option<Arc<AssetData>> {
        normalize_path(path)
            .ok()
            .and_then(|key| self.entries.get(&key).cloned())
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.get(path).is_some()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 请求次数（含命中缓存）。
    pub fn request_count(&self, path: &Path) -> usize {
        normalize_path(path)
            .ok()
            .and_then(|key| self.requests.get(&key).copied())
            .unwrap_or_default()
    }

    /// 实际解码次数。
    pub fn decode_count(&self, path: &Path) -> usize {
        normalize_path(path)
            .ok()
            .and_then(|key| self.decodes.get(&key).copied())
            .unwrap_or_default()
    }

    /// 解码失败次数。
    pub fn failure_count(&self, path: &Path) -> usize {
        normalize_path(path)
            .ok()
            .and_then(|key| self.failures.get(&key).copied())
            .unwrap_or_default()
    }

    /// 已缓存的来源路径，按字典序。
    pub fn paths(&self) -> Vec<PathBuf> {
        self.entries.keys().cloned().collect()
    }
}

/// 规范化路径：解析符号链接与相对段，去掉 Windows 的逐字前缀，
/// 使同一文件的不同写法命中同一条缓存。
pub fn normalize_path(path: &Path) -> Result<PathBuf> {
    let canonical = std::fs::canonicalize(path)
        .with_context(|| format!("无法解析资产路径 {}", path.display()))?;
    Ok(strip_verbatim_prefix(canonical))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")
    }

    #[test]
    fn normalize_resolves_relative_segments() {
        let direct = normalize_path(&manifest()).unwrap();
        let indirect = normalize_path(
            &manifest()
                .parent()
                .expect("清单应有父目录")
                .join("..")
                .join("stage")
                .join("Cargo.toml"),
        )
        .unwrap_or_else(|error| panic!("间接路径应可解析：{error:#}"));
        assert_eq!(direct, indirect);
        assert!(direct.is_absolute());
    }

    #[test]
    fn normalize_reports_missing_files() {
        let missing = manifest().join("does-not-exist.glb");
        let error = normalize_path(&missing).unwrap_err();
        assert!(format!("{error:#}").contains("无法解析资产路径"));
    }

    #[test]
    fn missing_file_leaves_cache_untouched() {
        let mut cache = AssetCache::new();
        let missing = manifest().join("does-not-exist.glb");
        assert!(cache.load(&missing).is_err());
        assert!(cache.is_empty());
        assert_eq!(
            cache.failure_count(&missing),
            0,
            "路径解析失败不计入解码失败"
        );
    }
}
