//! 路径决定工程归属。内容签名只用于打开前的冲突检查。
use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;

#[derive(Serialize, Deserialize)]
struct Record {
    model: PathBuf,
    #[serde(rename = "contentHash")]
    hash: String,
}

fn digest(model: &Path) -> Result<String> {
    let mut file = fs::File::open(model)?;
    let mut hash = Sha256::new();
    let mut chunk = vec![0; 256 * 1024];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        hash.update(&chunk[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

impl ProjectPaths {
    pub(super) fn verify(&self) -> Result<()> {
        let path = self.project_file();
        let hash = digest(self.model())
            .with_context(|| format!("无法读取模型 {}", self.model.display()))?;
        if path.try_exists()? {
            let record: Record = serde_json::from_slice(&fs::read(&path)?)
                .with_context(|| format!("无法解析工程信息 {}", path.display()))?;
            ensure!(record.model == self.model, "工程索引与源文件路径不一致");
            ensure!(
                record.hash == hash,
                "模型内容已变化。为避免标注或权重错位，本次加载已停止。请恢复原文件，或将新模型另存为其他文件名后打开。\n{}",
                self.model.display()
            );
        } else {
            write_atomic(
                &path,
                &serde_json::to_vec_pretty(&Record {
                    model: self.model.clone(),
                    hash,
                })?,
            )?;
        }
        Ok(())
    }
}

/// 每次加载都校验，包括进程内已经打开过的同一路径。
pub fn check_model(path: &Path) -> Result<Arc<ProjectPaths>> {
    super::resolve(path, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replaced_content_never_updates_baseline() -> Result<()> {
        let root = workdir()?.join("change-test");
        fs::create_dir_all(&root)?;
        let path = root.join("模型.glb");
        fs::write(&path, b"first")?;
        let original = check_model(&path)?;
        let baseline = fs::read(original.project_file())?;
        fs::write(&path, b"other")?;
        assert!(check_model(&path).is_err());
        assert_eq!(fs::read(original.project_file())?, baseline);
        fs::write(&path, b"first")?;
        assert_eq!(check_model(&path)?.dir(), original.dir());
        Ok(())
    }
}
