use crate::config;
use std::path::PathBuf;

/// Shared, mutable runtime settings referenced by several tabs.
#[derive(Debug, Clone)]
pub struct AppSettings {
    pub pass_dir: PathBuf,
    pub fail_dir: PathBuf,
    pub golden_image_dir: PathBuf,
    pub logging_dir: PathBuf,
    pub tesseract_path: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            pass_dir: config::pass_dir(),
            fail_dir: config::fail_dir(),
            golden_image_dir: config::golden_image_dir(),
            logging_dir: config::logging_dir(),
            tesseract_path: config::TESSERACT_PATH.to_string(),
        }
    }
}
