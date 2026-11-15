use super::{theme, Action, Ctx};
use crate::settings::AppSettings;
use eframe::egui;
use std::path::PathBuf;

pub struct PathsState {
    pass: String,
    fail: String,
    golden: String,
    log: String,
    tesseract: String,
}

fn browse_dir(target: &mut String) {
    if let Some(d) = rfd::FileDialog::new().pick_folder() {
        *target = d.to_string_lossy().into_owned();
    }
}

impl PathsState {
    pub fn new(s: &AppSettings) -> Self {
        Self {
            pass: s.pass_dir.to_string_lossy().into_owned(),
            fail: s.fail_dir.to_string_lossy().into_owned(),
            golden: s.golden_image_dir.to_string_lossy().into_owned(),
            log: s.logging_dir.to_string_lossy().into_owned(),
            tesseract: s.tesseract_path.clone(),
        }
    }

    fn row(ui: &mut egui::Ui, label: &str, value: &mut String, dir: bool) {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.add(egui::TextEdit::singleline(value).desired_width(ui.available_width() - 100.0));
            if ui.button("Browse...").clicked() {
                if dir {
                    browse_dir(value);
                } else if let Some(f) = rfd::FileDialog::new().pick_file() {
                    *value = f.to_string_lossy().into_owned();
                }
            }
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::card(ui, "Pass / Fail Output Folders", |ui| {
                Self::row(ui, "Pass folder:", &mut self.pass, true);
                Self::row(ui, "Fail folder:", &mut self.fail, true);
                if ui.add(theme::primary("Apply Pass/Fail Paths")).clicked() {
                    cx.actions.push(Action::ApplyOutputPaths(
                        PathBuf::from(self.pass.trim()),
                        PathBuf::from(self.fail.trim()),
                    ));
                }
            });
            ui.add_space(10.0);
            theme::card(ui, "Golden Image Location", |ui| {
                Self::row(ui, "Golden Image folder:", &mut self.golden, true);
                if ui.add(theme::primary("Apply Golden Image Folder")).clicked() {
                    cx.actions.push(Action::ApplyGoldenDir(PathBuf::from(self.golden.trim())));
                }
                if ui.button("Upload Existing Golden Image...").clicked() {
                    if let Some(f) = rfd::FileDialog::new()
                        .add_filter("Images", crate::config::IMAGE_EXTENSIONS)
                        .pick_file()
                    {
                        cx.actions.push(Action::UploadGolden(f));
                    }
                }
                ui.label("Skips building from reference photos — loads your chosen image directly into Training.");
            });
            ui.add_space(10.0);
            theme::card(ui, "Inspection Logging Path", |ui| {
                Self::row(ui, "Log folder:", &mut self.log, true);
                if ui.add(theme::primary("Apply Logging Path")).clicked() {
                    cx.actions.push(Action::ApplyLoggingPath(PathBuf::from(self.log.trim())));
                }
                ui.label("Start/Stop Logging controls are on the Live Inspection tab.");
            });
            ui.add_space(10.0);
            theme::card(ui, "OCR Engine — Tesseract (optional)", |ui| {
                Self::row(ui, "Tesseract executable:", &mut self.tesseract, false);
                if ui.add(theme::primary("Apply Tesseract Path")).clicked() {
                    cx.actions.push(Action::ApplyTesseract(self.tesseract.trim().to_string()));
                }
                match cx.scanner.tesseract_executable() {
                    Some(p) => ui.label(format!("OCR ready: using {}", p.display())),
                    None => ui.label(
                        "OCR unavailable: set the Tesseract path above, or install tesseract on your PATH. \
                         QR and barcode reading work without it.",
                    ),
                };
            });
        });
    }
}
