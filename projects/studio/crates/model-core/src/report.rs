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

/// Persist a report and print its location or write error.
pub fn emit_report(sink: &dyn ReportSink, report: &str, filename: &str) {
    match sink.write(report, filename) {
        Ok(path) => println!("report artifact: {}", path.display()),
        Err(error) => eprintln!("failed to write {filename}: {error}"),
    }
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
        let artifacts = crate::runtime::output_dir("artifacts").map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::NotFound, error.to_string())
        })?;
        let path = artifacts.join(filename);
        // A mapped report cannot be truncated on Windows. Replace it beside the original.
        crate::project::write_atomic(&path, report.as_bytes()).map_err(|error| {
            let kind = error
                .downcast_ref::<std::io::Error>()
                .map_or(std::io::ErrorKind::Other, std::io::Error::kind);
            std::io::Error::new(kind, format!("{error:#}"))
        })?;
        Ok(path)
    }
}

#[test]
fn replace_report_keeps_open_reader_on_previous_version() -> std::io::Result<()> {
    use std::io::Read;
    let sink = ArtifactReportSink;
    let name = format!("report-reader-{}.txt", std::process::id());
    let path = sink.write("previous", &name)?;
    let mut reader = std::fs::File::open(&path)?;
    sink.write("new", &name)?;
    let mut old = String::new();
    reader.read_to_string(&mut old)?;
    assert_eq!(old, "previous");
    assert_eq!(std::fs::read_to_string(&path)?, "new");
    drop(reader);
    std::fs::remove_file(path)
}
