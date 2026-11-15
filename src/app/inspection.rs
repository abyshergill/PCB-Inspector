use super::{theme, show_fit, Action, Ctx, TexSlot};
use crate::engine::InspectionResult;
use eframe::egui::{self, RichText};

#[derive(Default)]
pub struct InspectionState {
    templates: Vec<String>,
    selected: Option<String>,
    color: TexSlot,
    mono: TexSlot,
    result: Option<InspectionResult>,
    log_path: Option<String>,
    pub results_seen: usize,
}

impl InspectionState {
    pub fn set_templates(&mut self, names: Vec<String>, active: Option<String>) {
        let keep = self.selected.clone().filter(|s| names.contains(s));
        self.selected = active.filter(|a| names.contains(a)).or(keep).or_else(|| names.first().cloned());
        self.templates = names;
    }

    pub fn selected_template(&self) -> Option<String> {
        self.selected.clone()
    }

    pub fn set_logging(&mut self, path: Option<String>) {
        self.log_path = path;
    }

    pub fn show_result(&mut self, r: &InspectionResult) {
        self.result = Some(r.clone());
        self.results_seen += 1;
        // Textures are (re)uploaded lazily in `ui`, where an egui context exists.
        self.color.0 = None;
        self.mono.0 = None;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        theme::card(ui, "Session", |ui| ui.horizontal_wrapped(|ui| {
            ui.label("Master Template:");
            let before = self.selected.clone();
            egui::ComboBox::from_id_salt("tpl_combo")
                .selected_text(self.selected.clone().unwrap_or_else(|| "(none)".into()))
                .show_ui(ui, |ui| {
                    for n in &self.templates {
                        ui.selectable_value(&mut self.selected, Some(n.clone()), n);
                    }
                });
            if self.selected != before {
                if let Some(n) = &self.selected {
                    cx.actions.push(Action::SelectTemplate(n.clone()));
                }
            }
            if ui.button("Refresh").clicked() {
                cx.actions.push(Action::RefreshTemplates);
            }
            ui.separator();
            if self.log_path.is_some() {
                if ui.button("Stop Logging").clicked() {
                    cx.actions.push(Action::StopLogging);
                }
            } else if ui.add(theme::primary("Start Logging")).clicked() {
                cx.actions.push(Action::StartLogging);
            }
            match &self.log_path {
                Some(p) => ui.label(format!("Logging to: {p}")),
                None => ui.label("Logging: Off"),
            };
        }));
        ui.add_space(8.0);

        let Some(r) = self.result.clone() else {
            ui.centered_and_justified(|ui| {
                ui.label("No inspection yet — use Live Capture or Hardware Sync to run one.");
            });
            return;
        };
        if self.color.0.is_none() {
            self.color.set(cx.egui, "result_color", &r.annotated_image);
            self.mono.set(cx.egui, "result_mono", &r.monochrome_image);
        }

        ui.horizontal(|ui| {
            theme::badge(ui, r.module_passed, 30.0);
            ui.label(RichText::new(format!("Module similarity  {:.2}%", r.module_similarity)).size(19.0));
        });
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            let side = egui::Vec2::new(cols[0].available_width(), (cols[0].available_height() - 220.0).max(120.0));
            cols[0].label("Color");
            if let Some(t) = &self.color.0 {
                show_fit(&mut cols[0], t, side);
            }
            cols[1].label("Monochrome");
            if let Some(t) = &self.mono.0 {
                show_fit(&mut cols[1], t, side);
            }
        });

        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("comp_results").striped(true).num_columns(3).show(ui, |ui| {
                ui.strong("Component");
                ui.strong("Similarity");
                ui.strong("Result");
                ui.end_row();
                for c in &r.component_results {
                    ui.label(&c.name);
                    ui.label(format!("{:.2}%", c.similarity));
                    theme::small_badge(ui, c.passed);
                    ui.end_row();
                }
            });
            if !r.code_region_results.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("Code Regions").strong());
                for cr in &r.code_region_results {
                    let read = match (&cr.decoded_text, &cr.detected_type) {
                        (Some(t), Some(k)) => format!("{k}: {t}"),
                        _ => "Not Found".to_string(),
                    };
                    let used = if cr.enabled { "used for naming" } else { "naming disabled" };
                    ui.label(format!("{} → {read} ({used})", cr.configured_type));
                }
            }
        });
    }
}
