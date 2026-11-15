use crate::engine::InspectionResult;
use anyhow::Result;
use chrono::Local;
use std::fs::File;
use std::path::{Path, PathBuf};

pub const HEADER: [&str; 7] = [
    "timestamp",
    "saved_filename",
    "module_similarity",
    "module_result",
    "component_name",
    "component_similarity",
    "component_result",
];

/// CSV inspection event logger: `start()` opens a timestamped file, `log()`
/// appends one row per component result, `stop()` closes the file.
#[derive(Default)]
pub struct InspectionLogger {
    pub logging_dir: PathBuf,
    writer: Option<csv::Writer<File>>,
    pub current_log_path: Option<PathBuf>,
}

impl InspectionLogger {
    pub fn new(logging_dir: impl Into<PathBuf>) -> Self {
        Self { logging_dir: logging_dir.into(), writer: None, current_log_path: None }
    }

    pub fn is_active(&self) -> bool {
        self.writer.is_some()
    }

    pub fn set_logging_dir(&mut self, dir: impl Into<PathBuf>) {
        self.logging_dir = dir.into();
    }

    pub fn start(&mut self) -> Result<PathBuf> {
        self.stop();
        std::fs::create_dir_all(&self.logging_dir)?;
        let stamp = Local::now().format("%Y%m%d_%H%M%S");
        let mut path = self.logging_dir.join(format!("inspection_log_{stamp}.csv"));
        let mut n = 1;
        while path.exists() {
            // never truncate a log started in the same second
            path = self.logging_dir.join(format!("inspection_log_{stamp}_{n}.csv"));
            n += 1;
        }
        let mut w = csv::Writer::from_path(&path)?;
        w.write_record(HEADER)?;
        w.flush()?;
        self.writer = Some(w);
        self.current_log_path = Some(path.clone());
        Ok(path)
    }

    pub fn stop(&mut self) {
        if let Some(mut w) = self.writer.take() {
            let _ = w.flush();
        }
    }

    pub fn log(&mut self, result: &InspectionResult, saved_path: &Path) -> Result<()> {
        let Some(w) = self.writer.as_mut() else { return Ok(()) };
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let status = |p: bool| if p { "PASS" } else { "FAIL" };
        let saved = saved_path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let module_sim = format!("{:.2}", result.module_similarity);
        if result.component_results.is_empty() {
            w.write_record([&ts, &saved, &module_sim, status(result.module_passed), "", "", ""])?;
        } else {
            for c in &result.component_results {
                w.write_record([
                    &ts,
                    &saved,
                    &module_sim,
                    status(result.module_passed),
                    c.name.as_str(),
                    &format!("{:.2}", c.similarity),
                    status(c.passed),
                ])?;
            }
        }
        w.flush()?;
        Ok(())
    }
}

impl Drop for InspectionLogger {
    fn drop(&mut self) {
        self.stop();
    }
}
