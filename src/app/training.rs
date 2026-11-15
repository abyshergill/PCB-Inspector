//! Master Registration: build/upload a golden image, draw components and
//! code regions on it, edit them and save the Master Template.

use super::{color_image, theme, Action, Ctx, Notice, TexSlot};
use crate::golden::{GoldenImageBuilder, RECOMMENDED_MIN_IMAGES};
use crate::image_utils::{read_image, read_image_checked, write_image};
use crate::models::*;
use crate::template_manager::sanitize_template_name;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

const WORKING_GOLDEN_NAME: &str = "_working_golden_image.png";
const COMPONENT_COLOR: Color32 = Color32::from_rgb(0, 200, 0);
const REGION_COLOR: Color32 = Color32::from_rgb(255, 165, 0);
const SELECT_COLOR: Color32 = Color32::from_rgb(255, 235, 0);
const MIN_SIZE: i32 = 5;
const HANDLE_PX: f32 = 7.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Draw,
    Edit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnnType {
    Component,
    CodeRegion,
}

#[derive(Clone, PartialEq, Eq)]
enum Selection {
    None,
    Component(String),
    Region(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    Move,
    Corner(u8), // 0=TL 1=TR 2=BL 3=BR
}

type IRect = (i32, i32, i32, i32);

struct Drag {
    handle: Option<Handle>, // None = drawing a new shape
    sel: Selection,
    start_pointer: (f32, f32),
    start_rect: IRect,
    current: IRect,
}

enum Pending {
    Component { name: String, threshold: f64, rect: IRect },
    Region { code_type: String, rect: IRect },
}

type BuildResult = Result<PathBuf, String>;

pub struct TrainingState {
    template: Option<MasterTemplate>,
    reference_paths: Vec<PathBuf>,
    template_name: String,
    module_threshold: f64,
    known_templates: Vec<String>,
    load_choice: Option<String>,

    texture: TexSlot,
    img_size: (u32, u32),

    mode: Mode,
    ann_type: AnnType,
    shape: Shape,
    new_line_width: u32,
    new_font_size: u32,

    selection: Selection,
    edit_comp: Option<ComponentAnnotation>,
    edit_region: Option<CodeRegionAnnotation>,
    drag: Option<Drag>,
    pending: Option<Pending>,
    building: Option<Receiver<BuildResult>>,
    confirm_overwrite: bool,
}

impl Default for TrainingState {
    fn default() -> Self {
        Self {
            template: None,
            reference_paths: vec![],
            template_name: String::new(),
            module_threshold: 90.0,
            known_templates: vec![],
            load_choice: None,
            texture: TexSlot::default(),
            img_size: (0, 0),
            mode: Mode::Draw,
            ann_type: AnnType::Component,
            shape: Shape::Rect,
            new_line_width: 2,
            new_font_size: 10,
            selection: Selection::None,
            edit_comp: None,
            edit_region: None,
            drag: None,
            pending: None,
            building: None,
            confirm_overwrite: false,
        }
    }
}

fn norm_rect(a: (f32, f32), b: (f32, f32)) -> IRect {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    (x0.round() as i32, y0.round() as i32, (x1 - x0).round() as i32, (y1 - y0).round() as i32)
}

fn clamp_rect(r: IRect, iw: i32, ih: i32) -> IRect {
    let x = r.0.clamp(0, iw.max(1) - 1);
    let y = r.1.clamp(0, ih.max(1) - 1);
    let w = r.2.min(iw - x).max(1);
    let h = r.3.min(ih - y).max(1);
    (x, y, w, h)
}

impl TrainingState {
    pub fn set_known_templates(&mut self, names: Vec<String>) {
        if self.load_choice.as_ref().map(|c| !names.contains(c)).unwrap_or(true) {
            self.load_choice = names.first().cloned();
        }
        self.known_templates = names;
    }

    // ------------------------------------------------ template lifecycle
    fn start_new_template(&mut self, ctx: &egui::Context, golden: &Path) -> Result<(), String> {
        let img = read_image_checked(golden).map_err(|_| format!("Could not open image:\n{}", golden.display()))?;
        self.texture.0 = Some(ctx.load_texture("golden", color_image(&img), egui::TextureOptions::LINEAR));
        self.img_size = img.dimensions();
        let name = if self.template_name.trim().is_empty() { "UnnamedTemplate".into() } else { self.template_name.trim().to_string() };
        self.template = Some(MasterTemplate::new(name, golden.to_string_lossy(), self.module_threshold));
        self.reset_selection();
        Ok(())
    }

    pub fn load_uploaded_golden_image(&mut self, path: &Path, ctx: &egui::Context, notices: &mut Vec<Notice>) {
        match self.start_new_template(ctx, path) {
            Ok(()) => notices.push(Notice {
                title: "Golden Image Loaded".into(),
                message: format!(
                    "'{}' loaded into the Training tab.",
                    path.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()
                ),
            }),
            Err(e) => notices.push(Notice { title: "Invalid Image".into(), message: e }),
        }
    }

    fn load_template(&mut self, name: &str, cx: &mut Ctx) {
        let t = match cx.templates.load(name) {
            Ok(t) => t,
            Err(e) => return cx.notice("Load Failed", format!("Could not load template '{name}':\n{e:#}")),
        };
        let Some(img) = read_image(&t.golden_image_path) else {
            return cx.notice("Load Failed", format!("Golden Image for '{name}' is missing:\n{}", t.golden_image_path));
        };
        self.texture.0 = Some(cx.egui.load_texture("golden", color_image(&img), egui::TextureOptions::LINEAR));
        self.img_size = img.dimensions();
        self.template_name = t.template_name.clone();
        self.module_threshold = t.module_similarity_threshold;
        self.template = Some(t);
        self.reset_selection();
    }

    fn reset_selection(&mut self) {
        self.selection = Selection::None;
        self.edit_comp = None;
        self.edit_region = None;
        self.drag = None;
    }

    fn select(&mut self, sel: Selection) {
        self.edit_comp = None;
        self.edit_region = None;
        if let Some(t) = &self.template {
            match &sel {
                Selection::Component(id) => self.edit_comp = t.components.iter().find(|c| &c.component_id == id).cloned(),
                Selection::Region(id) => self.edit_region = t.code_regions.iter().find(|r| &r.region_id == id).cloned(),
                Selection::None => {}
            }
        }
        self.selection = sel;
    }

    fn item_rect(&self, sel: &Selection) -> Option<IRect> {
        let t = self.template.as_ref()?;
        match sel {
            Selection::Component(id) => t.components.iter().find(|c| &c.component_id == id).map(|c| (c.x, c.y, c.w, c.h)),
            Selection::Region(id) => t.code_regions.iter().find(|r| &r.region_id == id).map(|r| (r.x, r.y, r.w, r.h)),
            Selection::None => None,
        }
    }

    fn set_item_rect(&mut self, sel: &Selection, r: IRect) {
        let Some(t) = self.template.as_mut() else { return };
        match sel {
            Selection::Component(id) => {
                if let Some(c) = t.components.iter_mut().find(|c| &c.component_id == id) {
                    (c.x, c.y, c.w, c.h) = r;
                }
                if let Some(e) = self.edit_comp.as_mut().filter(|e| &e.component_id == id) {
                    (e.x, e.y, e.w, e.h) = r;
                }
            }
            Selection::Region(id) => {
                if let Some(c) = t.code_regions.iter_mut().find(|c| &c.region_id == id) {
                    (c.x, c.y, c.w, c.h) = r;
                }
                if let Some(e) = self.edit_region.as_mut().filter(|e| &e.region_id == id) {
                    (e.x, e.y, e.w, e.h) = r;
                }
            }
            Selection::None => {}
        }
    }

    // ----------------------------------------------------------- actions
    fn add_references(&mut self) {
        if let Some(files) = rfd::FileDialog::new()
            .set_title("Select PCB Reference Image(s)")
            .add_filter("Images", crate::config::IMAGE_EXTENSIONS)
            .pick_files()
        {
            for f in files {
                if !self.reference_paths.contains(&f) {
                    self.reference_paths.push(f);
                }
            }
        }
    }

    fn build_golden(&mut self, cx: &mut Ctx) {
        if self.reference_paths.is_empty() {
            return cx.notice("No Images", "Add at least one reference image first.");
        }
        let paths = self.reference_paths.clone();
        let dir = cx.settings.golden_image_dir.clone();
        let (tx, rx) = channel();
        let egui = cx.egui.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<PathBuf, String> {
                let b = GoldenImageBuilder::new(&paths).map_err(|e| e.to_string())?;
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let out = dir.join(WORKING_GOLDEN_NAME);
                b.save(&out).map_err(|e| format!("{e:#}"))?;
                Ok(out)
            })();
            let _ = tx.send(result);
            egui.request_repaint();
        });
        self.building = Some(rx);
    }

    fn poll_build(&mut self, cx: &mut Ctx) {
        let Some(rx) = &self.building else { return };
        let Ok(res) = rx.try_recv() else { return };
        self.building = None;
        match res {
            Err(e) => cx.notice("Golden Image Failed", format!("Could not build the Golden Image:\n{e}")),
            Ok(path) => {
                if self.reference_paths.len() < RECOMMENDED_MIN_IMAGES {
                    cx.notice(
                        "Golden Image Created",
                        format!(
                            "Golden Image created from {} image(s).\nFor best accuracy, at least {} reference images are recommended.",
                            self.reference_paths.len(),
                            RECOMMENDED_MIN_IMAGES
                        ),
                    );
                }
                if let Err(e) = self.start_new_template(cx.egui, &path) {
                    cx.notice("Invalid Image", e);
                }
            }
        }
    }

    fn save_template(&mut self, cx: &mut Ctx, overwrite_confirmed: bool) {
        let Some(t) = self.template.as_mut() else {
            return cx.notice("Incomplete", "Add at least one component before saving.");
        };
        if t.components.is_empty() {
            return cx.notice("Incomplete", "Add at least one component before saving.");
        }
        let name = sanitize_template_name(&self.template_name);
        self.template_name = name.clone();
        t.template_name = name.clone();
        t.module_similarity_threshold = self.module_threshold;

        if !overwrite_confirmed && cx.templates.path_for(&name).exists() {
            self.confirm_overwrite = true;
            return;
        }
        let default = cx.settings.golden_image_dir.join(format!("{name}.png"));
        let _ = std::fs::create_dir_all(&cx.settings.golden_image_dir);
        let Some(mut dest) = rfd::FileDialog::new()
            .set_title("Save Golden Image As")
            .set_directory(&cx.settings.golden_image_dir)
            .set_file_name(default.file_name().unwrap().to_string_lossy())
            .add_filter("PNG Image", &["png"])
            .add_filter("JPEG Image", &["jpg", "jpeg"])
            .add_filter("Bitmap", &["bmp"])
            .save_file()
        else {
            return cx.notice("Cancelled", "Master Template was not saved (no Golden Image location chosen).");
        };
        if dest.extension().is_none() {
            dest.set_extension("png");
        }
        let result = (|| -> anyhow::Result<PathBuf> {
            store_golden_image(Path::new(&t.golden_image_path), &dest)?;
            t.golden_image_path = dest.to_string_lossy().into_owned();
            cx.templates.save(t)
        })();
        match result {
            Ok(path) => {
                cx.notice(
                    "Saved",
                    format!("Master Template saved to {}\nGolden Image saved to {}", path.display(), dest.display()),
                );
                cx.actions.push(Action::TemplateSaved(t.template_name.clone()));
            }
            Err(e) => cx.notice("Save Failed", format!("Could not save the Master Template:\n{e:#}")),
        }
    }

    // ---------------------------------------------------------------- ui
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        self.poll_build(cx);
        egui::SidePanel::right("training_side").min_width(340.0).default_width(380.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.side_panel(ui, cx));
        });
        egui::CentralPanel::default().show_inside(ui, |ui| self.canvas(ui, cx));
        self.dialogs(cx);
    }

    fn side_panel(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        theme::card(ui, "Golden Image", |ui| {
            ui.label(format!("Reference images loaded: {}", self.reference_paths.len()));
            ui.label(theme::muted("Or upload a ready-made golden image from the I/O Paths tab."));
            ui.horizontal(|ui| {
                if ui.button("Add Image(s)").clicked() {
                    self.add_references();
                }
                if ui.button("Clear Images").clicked() {
                    self.reference_paths.clear();
                }
            });
            if self.building.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Building Golden Image…");
                });
            } else if ui.add(theme::primary("Build Golden Image")).clicked() {
                self.build_golden(cx);
            }
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("load_tpl")
                    .selected_text(self.load_choice.clone().unwrap_or_else(|| "(no saved templates)".into()))
                    .show_ui(ui, |ui| {
                        for n in &self.known_templates {
                            ui.selectable_value(&mut self.load_choice, Some(n.clone()), n);
                        }
                    });
                if ui.button("Load Template").clicked() {
                    match self.load_choice.clone() {
                        Some(n) => self.load_template(&n, cx),
                        None => cx.notice("No Templates", "No saved Master Templates were found."),
                    }
                }
            });
            egui::Grid::new("tpl_form").num_columns(2).show(ui, |ui| {
                ui.label("Template Name:");
                ui.text_edit_singleline(&mut self.template_name);
                ui.end_row();
                ui.label("Module Threshold (%):");
                ui.add(egui::DragValue::new(&mut self.module_threshold).range(0.0..=100.0).speed(0.5));
                ui.end_row();
            });
        });

        ui.add_space(6.0);
        theme::card(ui, "Draw Settings", |ui| {
            egui::Grid::new("draw_form").num_columns(2).show(ui, |ui| {
                ui.label("Mode:");
                ui.horizontal(|ui| {
                    if ui.selectable_value(&mut self.mode, Mode::Draw, "Draw").clicked() {
                        self.select(Selection::None);
                    }
                    ui.selectable_value(&mut self.mode, Mode::Edit, "Edit");
                });
                ui.end_row();
                ui.label("Annotation Type:");
                egui::ComboBox::from_id_salt("ann_type")
                    .selected_text(match self.ann_type {
                        AnnType::Component => "Component (Pass/Fail)",
                        AnnType::CodeRegion => "Code Region (QR/Barcode/OCR)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.ann_type, AnnType::Component, "Component (Pass/Fail)");
                        ui.selectable_value(&mut self.ann_type, AnnType::CodeRegion, "Code Region (QR/Barcode/OCR)");
                    });
                ui.end_row();
                ui.label("Shape:");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.shape, Shape::Rect, "Rectangle");
                    ui.selectable_value(&mut self.shape, Shape::Circle, "Circle");
                });
                ui.end_row();
                ui.label("New Box Thickness:");
                ui.add(egui::DragValue::new(&mut self.new_line_width).range(1..=10));
                ui.end_row();
                ui.label("New Text Size:");
                ui.add(egui::DragValue::new(&mut self.new_font_size).range(6..=36));
                ui.end_row();
            });
            ui.label("Green = Component (pass/fail). Orange = Code Region (naming only, optional).\nIn Edit mode click a shape to edit it; drag to move, drag a corner to resize.");
        });

        ui.add_space(6.0);
        ui.label(egui::RichText::new("Registered Components").strong());
        let mut clicked: Option<Selection> = None;
        if let Some(t) = &self.template {
            for c in &t.components {
                let on = self.selection == Selection::Component(c.component_id.clone());
                if ui.selectable_label(on, format!("{}  ({:.0}%)", c.name, c.similarity_threshold)).clicked() {
                    clicked = Some(Selection::Component(c.component_id.clone()));
                }
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Registered Code Regions").strong());
            for r in &t.code_regions {
                let on = self.selection == Selection::Region(r.region_id.clone());
                let label = format!("{}{}", r.code_type, if r.enabled { "" } else { " (naming off)" });
                if ui.selectable_label(on, label).clicked() {
                    clicked = Some(Selection::Region(r.region_id.clone()));
                }
            }
        }
        if let Some(s) = clicked {
            self.select(s);
        }

        self.component_editor(ui, cx);
        self.region_editor(ui, cx);

        ui.add_space(8.0);
        if ui.add_sized([ui.available_width(), 36.0], theme::primary("Save Master Template")).clicked() {
            self.save_template(cx, false);
        }
    }

    fn component_editor(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        let Some(e) = self.edit_comp.as_mut() else { return };
        let (mut apply, mut delete, mut close) = (false, false, false);
        ui.add_space(6.0);
        theme::card(ui, "Edit Selected Component", |ui| {
            egui::Grid::new("edit_comp").num_columns(2).show(ui, |ui| {
                ui.label("Name:");
                ui.text_edit_singleline(&mut e.name);
                ui.end_row();
                ui.label("Threshold (%):");
                ui.add(egui::DragValue::new(&mut e.similarity_threshold).range(0.0..=100.0).speed(0.5));
                ui.end_row();
                ui.label("X / Y:");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut e.x).range(0..=99999));
                    ui.add(egui::DragValue::new(&mut e.y).range(0..=99999));
                });
                ui.end_row();
                ui.label("Width / Height:");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut e.w).range(1..=99999));
                    ui.add(egui::DragValue::new(&mut e.h).range(1..=99999));
                });
                ui.end_row();
                ui.label("Line Thickness:");
                ui.add(egui::DragValue::new(&mut e.line_width).range(1..=10));
                ui.end_row();
                ui.label("Text Size:");
                ui.add(egui::DragValue::new(&mut e.font_size).range(6..=36));
                ui.end_row();
            });
            ui.horizontal(|ui| {
                apply = ui.button("Apply Changes").clicked();
                delete = ui.button("Delete Component").clicked();
                close = ui.button("Close").clicked();
            });
        });
        let e = e.clone();
        if apply {
            let Some(t) = self.template.as_mut() else { return };
            let name = e.name.trim().to_string();
            if name.is_empty() {
                return cx.notice("Invalid Name", "A component needs a name.");
            }
            if t.components.iter().any(|c| c.name == name && c.component_id != e.component_id) {
                return cx.notice("Duplicate Name", format!("A component named '{name}' already exists."));
            }
            if let Some(c) = t.components.iter_mut().find(|c| c.component_id == e.component_id) {
                *c = ComponentAnnotation { name, ..e.clone() };
            }
        }
        if delete {
            if let Some(t) = self.template.as_mut() {
                t.components.retain(|c| c.component_id != e.component_id);
            }
            self.select(Selection::None);
        }
        if close {
            self.select(Selection::None);
        }
    }

    fn region_editor(&mut self, ui: &mut egui::Ui, _cx: &mut Ctx) {
        let Some(e) = self.edit_region.as_mut() else { return };
        let (mut apply, mut delete, mut close) = (false, false, false);
        ui.add_space(6.0);
        theme::card(ui, "Edit Selected Code Region", |ui| {
            egui::Grid::new("edit_region").num_columns(2).show(ui, |ui| {
                ui.label("Code Type:");
                egui::ComboBox::from_id_salt("region_type").selected_text(e.code_type.clone()).show_ui(ui, |ui| {
                    for t in CODE_TYPES {
                        ui.selectable_value(&mut e.code_type, t.to_string(), t);
                    }
                });
                ui.end_row();
                ui.label("X / Y:");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut e.x).range(0..=99999));
                    ui.add(egui::DragValue::new(&mut e.y).range(0..=99999));
                });
                ui.end_row();
                ui.label("Width / Height:");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut e.w).range(1..=99999));
                    ui.add(egui::DragValue::new(&mut e.h).range(1..=99999));
                });
                ui.end_row();
                ui.label("Line Thickness:");
                ui.add(egui::DragValue::new(&mut e.line_width).range(1..=10));
                ui.end_row();
            });
            ui.checkbox(&mut e.enabled, "Use this Code Region for file naming");
            ui.horizontal(|ui| {
                apply = ui.button("Apply Changes").clicked();
                delete = ui.button("Delete Code Region").clicked();
                close = ui.button("Close").clicked();
            });
        });
        let e = e.clone();
        if apply {
            if let Some(t) = self.template.as_mut() {
                if let Some(r) = t.code_regions.iter_mut().find(|r| r.region_id == e.region_id) {
                    *r = e.clone();
                }
            }
        }
        if delete {
            if let Some(t) = self.template.as_mut() {
                t.code_regions.retain(|r| r.region_id != e.region_id);
            }
            self.select(Selection::None);
        }
        if close {
            self.select(Selection::None);
        }
    }

    fn dialogs(&mut self, cx: &mut Ctx) {
        let ctx = cx.egui.clone();
        let mut finish: Option<bool> = None; // Some(true)=OK, Some(false)=cancel
        if let Some(p) = self.pending.as_mut() {
            egui::Window::new(match p {
                Pending::Component { .. } => "Component Name",
                Pending::Region { .. } => "Code Region Type",
            })
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(&ctx, |ui| {
                match p {
                    Pending::Component { name, threshold, .. } => {
                        ui.label("Enter a unique name for this component:");
                        let r = ui.text_edit_singleline(name);
                        r.request_focus();
                        ui.horizontal(|ui| {
                            ui.label("Acceptable similarity %:");
                            ui.add(egui::DragValue::new(threshold).range(0.0..=100.0).speed(0.5));
                        });
                    }
                    Pending::Region { code_type, .. } => {
                        ui.label("What should be read from this marked area?");
                        egui::ComboBox::from_id_salt("pending_type").selected_text(code_type.clone()).show_ui(ui, |ui| {
                            for t in CODE_TYPES {
                                ui.selectable_value(code_type, t.to_string(), t);
                            }
                        });
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        finish = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        finish = Some(false);
                    }
                });
            });
        }
        if let Some(ok) = finish {
            if let Some(p) = self.pending.take() {
                if ok {
                    self.commit_pending(p, cx);
                }
            }
        }

        if self.confirm_overwrite {
            let mut answer = None;
            egui::Window::new("Overwrite Template?")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label(format!(
                        "A Master Template named '{}' already exists. Overwrite it?",
                        self.template_name
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Overwrite").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            if let Some(yes) = answer {
                self.confirm_overwrite = false;
                if yes {
                    self.save_template(cx, true);
                }
            }
        }
    }

    fn commit_pending(&mut self, p: Pending, cx: &mut Ctx) {
        let (lw, fs, shape) = (self.new_line_width, self.new_font_size, self.shape);
        let Some(t) = self.template.as_mut() else {
            return cx.notice("No Template", "Build or upload a Golden Image first.");
        };
        match p {
            Pending::Component { name, threshold, rect } => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return;
                }
                if t.has_component_named(&name) {
                    return cx.notice(
                        "Duplicate Name",
                        format!("A component named '{name}' already exists. Please draw it again with a different name."),
                    );
                }
                let mut c = ComponentAnnotation::new(name, rect.0, rect.1, rect.2, rect.3);
                c.similarity_threshold = threshold;
                c.shape = shape.as_str().into();
                c.line_width = lw;
                c.font_size = fs;
                let id = c.component_id.clone();
                t.components.push(c);
                if self.mode == Mode::Edit {
                    self.select(Selection::Component(id));
                }
            }
            Pending::Region { code_type, rect } => {
                let mut r = CodeRegionAnnotation::new(code_type, rect.0, rect.1, rect.2, rect.3);
                r.shape = shape.as_str().into();
                r.line_width = lw;
                let id = r.region_id.clone();
                t.code_regions.push(r);
                if self.mode == Mode::Edit {
                    self.select(Selection::Region(id));
                }
            }
        }
    }

    // ------------------------------------------------------------ canvas
    fn canvas(&mut self, ui: &mut egui::Ui, _cx: &mut Ctx) {
        let avail = ui.available_size();
        let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
        painter.rect_filled(resp.rect, 6.0, theme::FIELD);
        let Some(tex) = self.texture.0.clone() else {
            painter.text(
                resp.rect.center(),
                Align2::CENTER_CENTER,
                "Build or upload a Golden Image to start",
                FontId::proportional(18.0),
                theme::MUTED,
            );
            return;
        };
        let (iw, ih) = (self.img_size.0 as f32, self.img_size.1 as f32);
        let scale = (resp.rect.width() / iw).min(resp.rect.height() / ih);
        let size = Vec2::new(iw * scale, ih * scale);
        let origin = resp.rect.center() - size / 2.0;
        let img_rect = Rect::from_min_size(origin, size);
        painter.image(tex.id(), img_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

        let to_screen = |x: f32, y: f32| Pos2::new(origin.x + x * scale, origin.y + y * scale);
        let to_img = |p: Pos2| ((p.x - origin.x) / scale, (p.y - origin.y) / scale);
        let (iwi, ihi) = (self.img_size.0 as i32, self.img_size.1 as i32);

        // ---- interaction ----
        let pointer = resp.interact_pointer_pos();
        if resp.drag_started() {
            if let Some(p) = pointer {
                let ip = to_img(p);
                match self.mode {
                    Mode::Draw if img_rect.contains(p) => {
                        self.drag = Some(Drag {
                            handle: None,
                            sel: Selection::None,
                            start_pointer: ip,
                            start_rect: (0, 0, 0, 0),
                            current: (ip.0 as i32, ip.1 as i32, 0, 0),
                        });
                    }
                    Mode::Edit => {
                        if let Some((sel, handle)) = self.hit_test(ip, scale) {
                            if sel != self.selection {
                                self.select(sel.clone());
                            }
                            let r = self.item_rect(&sel).unwrap_or((0, 0, 1, 1));
                            self.drag = Some(Drag { handle: Some(handle), sel, start_pointer: ip, start_rect: r, current: r });
                        }
                    }
                    _ => {}
                }
            }
        }
        if resp.dragged() {
            if let (Some(p), Some(d)) = (pointer, self.drag.as_mut()) {
                let ip = to_img(p);
                match d.handle {
                    None => {
                        let (sx, sy) = (d.start_pointer.0.clamp(0.0, iw), d.start_pointer.1.clamp(0.0, ih));
                        d.current = norm_rect((sx, sy), (ip.0.clamp(0.0, iw), ip.1.clamp(0.0, ih)));
                    }
                    Some(h) => {
                        let (dx, dy) = ((ip.0 - d.start_pointer.0).round() as i32, (ip.1 - d.start_pointer.1).round() as i32);
                        let (x, y, w, hh) = d.start_rect;
                        let new = match h {
                            Handle::Move => ((x + dx).clamp(0, (iwi - w).max(0)), (y + dy).clamp(0, (ihi - hh).max(0)), w, hh),
                            Handle::Corner(c) => {
                                let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + w, y + hh);
                                if c % 2 == 0 { x0 += dx } else { x1 += dx }
                                if c < 2 { y0 += dy } else { y1 += dy }
                                let (x0, x1) = (x0.min(x1 - MIN_SIZE), x1.max(x0 + MIN_SIZE));
                                let (y0, y1) = (y0.min(y1 - MIN_SIZE), y1.max(y0 + MIN_SIZE));
                                clamp_rect((x0, y0, x1 - x0, y1 - y0), iwi, ihi)
                            }
                        };
                        d.current = new;
                    }
                }
                if let Some(Drag { handle: Some(_), sel, current, .. }) = &self.drag {
                    let (sel, cur) = (sel.clone(), *current);
                    self.set_item_rect(&sel, cur);
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(d) = self.drag.take() {
                if d.handle.is_none() {
                    let r = clamp_rect(d.current, iwi, ihi);
                    if d.current.2 >= MIN_SIZE && d.current.3 >= MIN_SIZE {
                        self.pending = Some(match self.ann_type {
                            AnnType::Component => {
                                let n = self.template.as_ref().map(|t| t.components.len() + 1).unwrap_or(1);
                                Pending::Component { name: format!("C{n}"), threshold: 95.0, rect: r }
                            }
                            AnnType::CodeRegion => Pending::Region { code_type: "QR".into(), rect: r },
                        });
                    }
                }
            }
        }
        if resp.clicked() && self.mode == Mode::Edit {
            if let Some(p) = pointer {
                let sel = self.hit_test(to_img(p), scale).map(|(s, _)| s).unwrap_or(Selection::None);
                self.select(sel);
            }
        }

        // ---- render annotations ----
        if let Some(t) = &self.template {
            for c in &t.components {
                let on = self.selection == Selection::Component(c.component_id.clone());
                let rect = (c.x, c.y, c.w, c.h);
                draw_item(&painter, &to_screen, rect, c.shape(), COMPONENT_COLOR, c.line_width, &c.name, on);
            }
            for r in &t.code_regions {
                let on = self.selection == Selection::Region(r.region_id.clone());
                let label = format!("{}{}", r.code_type, if r.enabled { "" } else { " (off)" });
                draw_item(&painter, &to_screen, (r.x, r.y, r.w, r.h), r.shape(), REGION_COLOR, r.line_width, &label, on);
            }
        }
        if let Some(Drag { handle: None, current, .. }) = &self.drag {
            let color = if self.ann_type == AnnType::Component { COMPONENT_COLOR } else { REGION_COLOR };
            draw_item(&painter, &to_screen, *current, self.shape, color, 2, "", false);
        }
        if self.mode == Mode::Edit {
            if let Some(r) = self.item_rect(&self.selection) {
                for c in 0..4u8 {
                    let p = corner_pos(r, c);
                    let hr = Rect::from_center_size(to_screen(p.0, p.1), Vec2::splat(HANDLE_PX * 2.0));
                    painter.rect_filled(hr, 1.0, SELECT_COLOR);
                    painter.rect_stroke(hr, 1.0, Stroke::new(1.0_f32, Color32::BLACK), StrokeKind::Middle);
                }
            }
        }
    }

    /// Finds the handle or shape under an image-space point (topmost first).
    fn hit_test(&self, p: (f32, f32), scale: f32) -> Option<(Selection, Handle)> {
        let tol = HANDLE_PX / scale;
        if let Some(r) = self.item_rect(&self.selection) {
            for c in 0..4u8 {
                let cp = corner_pos(r, c);
                if (p.0 - cp.0).abs() <= tol && (p.1 - cp.1).abs() <= tol {
                    return Some((self.selection.clone(), Handle::Corner(c)));
                }
            }
        }
        let t = self.template.as_ref()?;
        let inside = |r: IRect| {
            p.0 >= r.0 as f32 && p.0 <= (r.0 + r.2) as f32 && p.1 >= r.1 as f32 && p.1 <= (r.1 + r.3) as f32
        };
        for r in t.code_regions.iter().rev() {
            if inside((r.x, r.y, r.w, r.h)) {
                return Some((Selection::Region(r.region_id.clone()), Handle::Move));
            }
        }
        for c in t.components.iter().rev() {
            if inside((c.x, c.y, c.w, c.h)) {
                return Some((Selection::Component(c.component_id.clone()), Handle::Move));
            }
        }
        None
    }
}

fn corner_pos(r: IRect, c: u8) -> (f32, f32) {
    let x = if c % 2 == 0 { r.0 } else { r.0 + r.2 };
    let y = if c < 2 { r.1 } else { r.1 + r.3 };
    (x as f32, y as f32)
}

#[allow(clippy::too_many_arguments)]
fn draw_item(
    painter: &egui::Painter,
    to_screen: &impl Fn(f32, f32) -> Pos2,
    r: IRect,
    shape: Shape,
    color: Color32,
    line: u32,
    label: &str,
    selected: bool,
) {
    let a = to_screen(r.0 as f32, r.1 as f32);
    let b = to_screen((r.0 + r.2) as f32, (r.1 + r.3) as f32);
    let rect = Rect::from_min_max(a, b);
    let stroke = Stroke::new(line as f32 + if selected { 1.0 } else { 0.0 }, if selected { SELECT_COLOR } else { color });
    match shape {
        Shape::Rect => {
            painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Middle);
        }
        Shape::Circle => {
            painter.add(egui::Shape::ellipse_stroke(rect.center(), rect.size() / 2.0, stroke));
        }
    }
    if !label.is_empty() {
        painter.text(a + Vec2::new(2.0, -2.0), Align2::LEFT_BOTTOM, label, FontId::proportional(13.0), color);
    }
}

/// Copies the golden image to its chosen location; re-encodes when the file
/// type changes so the extension always matches the content.
fn store_golden_image(src: &Path, dst: &Path) -> anyhow::Result<()> {
    if std::path::absolute(src)? == std::path::absolute(dst)? {
        return Ok(());
    }
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let ext = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    if ext(src) == ext(dst) {
        std::fs::copy(src, dst)?;
    } else {
        write_image(dst, &read_image_checked(src)?)?;
    }
    Ok(())
}
