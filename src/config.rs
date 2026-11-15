//! Application-wide defaults. All default folders are resolved against a
//! single base directory so the app behaves the same however it is launched.
//! Set `PCB_INSPECTOR_HOME` to relocate everything; otherwise the current
//! working directory is used.

use std::path::PathBuf;
use std::time::Duration;

pub fn base_dir() -> PathBuf {
    std::env::var_os("PCB_INSPECTOR_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn pass_dir() -> PathBuf {
    base_dir().join("output").join("pass")
}
pub fn fail_dir() -> PathBuf {
    base_dir().join("output").join("fail")
}
pub fn golden_image_dir() -> PathBuf {
    base_dir().join("golden_images")
}
pub fn logging_dir() -> PathBuf {
    base_dir().join("logs")
}
pub fn templates_dir() -> PathBuf {
    base_dir().join("templates")
}

pub const CAMERA_DEVICE_INDEX: u32 = 0;
/// Leave empty to auto-detect `tesseract` on PATH.
pub const TESSERACT_PATH: &str = "";
pub const LIVE_PREVIEW_INTERVAL: Duration = Duration::from_millis(150);

/// Live triggers are dropped while this many inspections are queued/running,
/// so a fast trigger rate cannot pile up unbounded work and memory.
pub const MAX_PENDING_LIVE_INSPECTIONS: usize = 4;

/// Timeout for Mode 1's TCP connect, so an unreachable host cannot hang.
pub const NETWORK_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "bmp", "tif", "tiff"];
