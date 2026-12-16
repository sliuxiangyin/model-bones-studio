//! Report sink: checks produce human-readable reports, the sink decides where
//! they go. Artifacts are resolved relative to the running exe, so a packaged
//! build never writes back into a developer checkout; a UI/DB sink can be
//! added without touching checks.

use std::path::PathBuf;

/// Destination for human-readable check reports.
pub trait ReportSink {
    /// Persist `report` under `filename` and return the path it landed on.
    fn write(&self, report: &str, filename: &str) -> std::io::Result<PathBuf>;
}

/// Writes reports into `<crate>/artifacts/`, creating the directory if needed.
pub struct ArtifactReportSink;

impl ArtifactReportSink {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ArtifactReportSink {
    fn default() -> Self {
        Self::new()
    }
}

impl ReportSink for ArtifactReportSink {
    fn write(&self, report: &str, filename: &str) -> std::io::Result<PathBuf> {
        let artifacts = crate::runtime::output_dir("artifacts")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::NotFound, error.to_string()))?;
        let path = artifacts.join(filename);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, report)?;
        Ok(path)
    }
}
