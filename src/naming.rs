//! Code reading (QR / Barcode / OCR) and output file naming.

use crate::image_utils::{to_gray, write_image};
use crate::models::CodeRegionAnnotation;
use anyhow::Result;
use chrono::{DateTime, Local};
use image::{GrayImage, RgbImage};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, RwLock};

/// What was decoded from a region and by which method ("QR", "Barcode", "OCR").
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CodeReadResult {
    pub text: Option<String>,
    pub detected_type: Option<String>,
}

impl CodeReadResult {
    pub fn nothing() -> Self {
        Self::default()
    }
    fn found(text: String, kind: &str) -> Self {
        Self { text: Some(text), detected_type: Some(kind.to_string()) }
    }
}

/// Reads QR codes and barcodes natively (pure Rust, `rxing`). OCR is done by
/// the external Tesseract executable: the configured path if valid,
/// otherwise `tesseract` from PATH when present.
///
/// One scanner is shared by every inspection thread.
pub struct CodeScanner {
    tesseract_path: RwLock<Option<PathBuf>>,
    ocr_lock: Mutex<()>,
}

impl Default for CodeScanner {
    fn default() -> Self {
        Self::new(None)
    }
}

impl CodeScanner {
    pub fn new(tesseract_path: Option<&str>) -> Self {
        let s = Self { tesseract_path: RwLock::new(None), ocr_lock: Mutex::new(()) };
        s.set_tesseract_path(tesseract_path);
        s
    }

    pub fn set_tesseract_path(&self, path: Option<&str>) {
        let p = path.map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from);
        *self.tesseract_path.write().unwrap() = p;
    }

    /// The executable that OCR would use right now, if any.
    pub fn tesseract_executable(&self) -> Option<PathBuf> {
        if let Some(p) = self.tesseract_path.read().unwrap().clone() {
            if p.is_file() {
                return Some(p);
            }
        }
        // Fall back to PATH.
        let exe = if cfg!(windows) { "tesseract.exe" } else { "tesseract" };
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths).map(|d| d.join(exe)).find(|c| c.is_file())
        })
    }

    pub fn tesseract_ready(&self) -> bool {
        self.tesseract_executable().is_some()
    }

    pub fn scan_qr_or_barcode(&self, gray: &GrayImage) -> CodeReadResult {
        use rxing::BarcodeFormat;
        let (w, h) = gray.dimensions();
        if w < 8 || h < 8 {
            return CodeReadResult::nothing();
        }
        let decode = |g: &GrayImage| {
            let (w, h) = g.dimensions();
            let mut hints = rxing::DecodeHints::default();
            hints.TryHarder = Some(true);
            rxing::helpers::detect_in_luma_with_hints(g.as_raw().clone(), w, h, None, &mut hints).ok()
        };
        let mut found = decode(gray);
        if found.is_none() && w.max(h) < 400 {
            // Small crops decode far more reliably when enlarged.
            let big = image::imageops::resize(gray, w * 3, h * 3, image::imageops::FilterType::Triangle);
            found = decode(&big);
        }
        match found {
            Some(r) => {
                let text = r.getText().to_string();
                if text.is_empty() {
                    return CodeReadResult::nothing();
                }
                let kind = if *r.getBarcodeFormat() == BarcodeFormat::QR_CODE { "QR" } else { "Barcode" };
                CodeReadResult::found(text, kind)
            }
            None => CodeReadResult::nothing(),
        }
    }

    pub fn scan_ocr(&self, gray: &GrayImage) -> CodeReadResult {
        let Some(exe) = self.tesseract_executable() else { return CodeReadResult::nothing() };
        let _guard = self.ocr_lock.lock().unwrap();
        let tmp = std::env::temp_dir().join(format!("pcbi_ocr_{}.png", uuid::Uuid::new_v4()));
        if gray.save(&tmp).is_err() {
            return CodeReadResult::nothing();
        }
        let out = Command::new(exe).arg(&tmp).arg("stdout").args(["--psm", "7"]).output();
        let _ = std::fs::remove_file(&tmp);
        match out {
            Ok(o) if o.status.success() => {
                let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if text.is_empty() {
                    CodeReadResult::nothing()
                } else {
                    CodeReadResult::found(text, "OCR")
                }
            }
            _ => CodeReadResult::nothing(),
        }
    }

    pub fn scan_region(&self, image: &RgbImage, region: &CodeRegionAnnotation) -> CodeReadResult {
        let Some((x0, y0, w, h)) = clip_box(region.x, region.y, region.w, region.h, image.width(), image.height())
        else {
            return CodeReadResult::nothing();
        };
        let crop = image::imageops::crop_imm(&to_gray(image), x0, y0, w, h).to_image();
        match region.code_type.as_str() {
            "OCR" => self.scan_ocr(&crop),
            "QR" | "Barcode" => self.scan_qr_or_barcode(&crop),
            _ => {
                let r = self.scan_qr_or_barcode(&crop);
                if r.text.is_some() {
                    r
                } else {
                    self.scan_ocr(&crop)
                }
            }
        }
    }

    /// Scans enabled regions in order; with no regions, tries the whole frame
    /// for a QR/Barcode.
    pub fn scan(&self, image: &RgbImage, regions: &[CodeRegionAnnotation]) -> CodeReadResult {
        if regions.is_empty() {
            return self.scan_qr_or_barcode(&to_gray(image));
        }
        for r in regions.iter().filter(|r| r.enabled) {
            let res = self.scan_region(image, r);
            if res.text.is_some() {
                return res;
            }
        }
        CodeReadResult::nothing()
    }
}

/// Clamps a box to the image; `None` if nothing is left.
pub fn clip_box(x: i32, y: i32, w: i32, h: i32, img_w: u32, img_h: u32) -> Option<(u32, u32, u32, u32)> {
    let x0 = x.max(0) as i64;
    let y0 = y.max(0) as i64;
    let x1 = (x as i64 + w as i64).min(img_w as i64);
    let y1 = (y as i64 + h as i64).min(img_h as i64);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some((x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32))
    }
}

/// `[Code]_[YYYYMMDD_HHMMSS_mmm]_[Pass|Fail].jpg`, or without the code part.
/// A numeric suffix is added instead of overwriting an existing file.
pub struct OutputFileNamer {
    pub pass_dir: PathBuf,
    pub fail_dir: PathBuf,
    pub scanner: std::sync::Arc<CodeScanner>,
    save_lock: Mutex<()>,
}

impl OutputFileNamer {
    pub fn new(
        pass_dir: impl Into<PathBuf>,
        fail_dir: impl Into<PathBuf>,
        scanner: std::sync::Arc<CodeScanner>,
    ) -> Result<Self> {
        let (pass_dir, fail_dir) = (pass_dir.into(), fail_dir.into());
        std::fs::create_dir_all(&pass_dir)?;
        std::fs::create_dir_all(&fail_dir)?;
        Ok(Self { pass_dir, fail_dir, scanner, save_lock: Mutex::new(()) })
    }

    pub fn sanitize(code: &str) -> String {
        code.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(64).collect()
    }

    pub fn timestamp(now: DateTime<Local>) -> String {
        now.format("%Y%m%d_%H%M%S_%3f").to_string()
    }

    /// `code` is the already-decoded text (`Some("")` = scanned, nothing found).
    pub fn build_filename(&self, image: &RgbImage, passed: bool, code: Option<&str>) -> String {
        let status = if passed { "Pass" } else { "Fail" };
        let ts = Self::timestamp(Local::now());
        let text = match code {
            Some(c) => c.to_string(),
            None => self.scanner.scan(image, &[]).text.unwrap_or_default(),
        };
        let clean = Self::sanitize(&text);
        if clean.is_empty() {
            format!("{ts}_{status}.jpg")
        } else {
            format!("{clean}_{ts}_{status}.jpg")
        }
    }

    pub fn save(&self, image: &RgbImage, passed: bool, code: Option<&str>) -> Result<PathBuf> {
        let filename = self.build_filename(image, passed, code);
        let dir = if passed { &self.pass_dir } else { &self.fail_dir };
        let _g = self.save_lock.lock().unwrap();
        std::fs::create_dir_all(dir)?; // folder may have been deleted while running
        let mut out = dir.join(&filename);
        let (stem, ext) = {
            let p = Path::new(&filename);
            (
                p.file_stem().unwrap().to_string_lossy().into_owned(),
                p.extension().unwrap().to_string_lossy().into_owned(),
            )
        };
        let mut n = 1;
        while out.exists() {
            out = dir.join(format!("{stem}_{n}.{ext}"));
            n += 1;
        }
        write_image(&out, image)?;
        Ok(out)
    }
}
