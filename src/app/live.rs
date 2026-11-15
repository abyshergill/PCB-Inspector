use super::{theme, show_fit, Action, Ctx, TexSlot};
use eframe::egui;
use image::RgbImage;

pub struct LiveState {
    tex: TexSlot,
    pub preview_running: bool,
    pub auto_running: bool,
    interval_ms: u64,
}

impl Default for LiveState {
    fn default() -> Self {
        Self { tex: TexSlot::default(), preview_running: false, auto_running: false, interval_ms: 2000 }
    }
}

impl LiveState {
    pub fn set_frame(&mut self, ctx: &egui::Context, frame: &RgbImage) {
        self.tex.set(ctx, "live_preview", frame);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        theme::card(ui, "Capture controls", |ui| ui.horizontal_wrapped(|ui| {
            if self.preview_running {
                if ui.button("Stop Live Preview").clicked() {
                    cx.actions.push(Action::StopPreview);
                }
            } else if ui.add(theme::primary("Start Live Preview")).clicked() {
                cx.actions.push(Action::StartPreview);
            }
            ui.separator();
            if ui.add(theme::primary("Capture Now")).clicked() {
                cx.actions.push(Action::ManualCapture);
            }
            ui.separator();
            ui.label("Auto capture every (ms):");
            ui.add_enabled(
                !self.auto_running,
                egui::DragValue::new(&mut self.interval_ms).range(50..=600_000).speed(10),
            );
            if self.auto_running {
                if ui.button("Stop Auto Capture").clicked() {
                    cx.actions.push(Action::StopAuto);
                }
            } else if ui.add(theme::primary("Start Auto Capture")).clicked() {
                cx.actions.push(Action::StartAuto(self.interval_ms));
            }
        }));
        ui.add_space(8.0);
        match &self.tex.0 {
            Some(t) => show_fit(ui, t, ui.available_size()),
            None => {
                ui.centered_and_justified(|ui| {
                    ui.label("No live preview");
                });
            }
        }
    }
}
