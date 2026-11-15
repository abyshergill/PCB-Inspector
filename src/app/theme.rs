//! Visual identity: deep-navy surfaces with a red accent, matching the logo.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, TextStyle};

pub const BG: Color32 = Color32::from_rgb(24, 27, 32);
pub const PANEL: Color32 = Color32::from_rgb(30, 34, 40);
pub const CARD: Color32 = Color32::from_rgb(36, 41, 48);
pub const FIELD: Color32 = Color32::from_rgb(20, 23, 27);
pub const BORDER: Color32 = Color32::from_rgb(58, 65, 76);
pub const TEXT: Color32 = Color32::from_rgb(225, 230, 237);
pub const MUTED: Color32 = Color32::from_rgb(138, 148, 163);
pub const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(96, 156, 255);
pub const PASS: Color32 = Color32::from_rgb(46, 160, 100);
pub const FAIL: Color32 = Color32::from_rgb(214, 69, 65);

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    let v = &mut style.visuals;
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = Color32::from_rgb(33, 37, 44);
    v.hyperlink_color = Color32::from_rgb(110, 165, 255);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.window_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 16, spread: 0, color: Color32::from_black_alpha(90) };

    let r = CornerRadius::same(5);
    for (w, fill, stroke) in [
        (&mut v.widgets.noninteractive, PANEL, BORDER),
        (&mut v.widgets.inactive, Color32::from_rgb(46, 52, 61), BORDER),
        (&mut v.widgets.hovered, Color32::from_rgb(58, 66, 78), Color32::from_rgb(110, 120, 136)),
        (&mut v.widgets.active, Color32::from_rgb(66, 76, 90), ACCENT),
        (&mut v.widgets.open, Color32::from_rgb(58, 66, 78), BORDER),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0_f32, stroke);
        w.corner_radius = r;
        w.fg_stroke = Stroke::new(1.0_f32, TEXT);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);

    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(8.0, 7.0);
    s.button_padding = egui::vec2(12.0, 6.0);
    s.interact_size.y = 28.0;
    s.window_margin = Margin::same(16);
    s.menu_margin = Margin::same(8);

    style.text_styles = [
        (TextStyle::Heading, FontId::new(22.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.5, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_style(style);
}

/// A titled, rounded surface used to group related controls.
pub fn card<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title.to_uppercase()).size(11.5).strong().color(MUTED));
            ui.add_space(2.0);
            ui.separator();
            ui.add_space(2.0);
            add(ui)
        })
        .inner
}

pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
        .fill(ACCENT)
        .stroke(Stroke::NONE)
}

pub fn muted(text: &str) -> RichText {
    RichText::new(text).color(MUTED).size(13.5)
}

/// PASS / FAIL pill.
pub fn badge(ui: &mut egui::Ui, passed: bool, size: f32) {
    let (txt, col) = if passed { ("PASS", PASS) } else { ("FAIL", FAIL) };
    egui::Frame::new()
        .fill(col)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(16, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(txt).size(size).strong().color(Color32::WHITE));
        });
}

pub fn small_badge(ui: &mut egui::Ui, passed: bool) {
    let (txt, col) = if passed { ("PASS", PASS) } else { ("FAIL", FAIL) };
    egui::Frame::new()
        .fill(col.gamma_multiply(0.25))
        .stroke(Stroke::new(1.0_f32, col))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(txt).size(12.5).strong().color(col));
        });
}
