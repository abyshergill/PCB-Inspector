//! Inspection engine: per-component and whole-module similarity against the
//! golden image, plus live code-region reading and annotated overlays.

use crate::image_utils::{ensure_rgb, read_image_checked, to_gray};
use crate::models::{CodeRegionAnnotation, ComponentAnnotation, MasterTemplate, Shape};
use crate::naming::{clip_box, CodeScanner};
use ab_glyph::{FontRef, PxScale};
use anyhow::Result;
use image::{GrayImage, Rgb, RgbImage};
use imageproc::drawing::{draw_hollow_ellipse_mut, draw_hollow_rect_mut, draw_text_mut};
use imageproc::rect::Rect;
use std::sync::Arc;

/// Below this standard deviation a region is "flat", where correlation is
/// undefined; an intensity comparison is used instead.
const FLAT_STD: f64 = 1e-3;

const GREEN: Rgb<u8> = Rgb([0, 200, 0]);
const RED: Rgb<u8> = Rgb([255, 0, 0]);
const ORANGE: Rgb<u8> = Rgb([255, 165, 0]);

#[derive(Debug, Clone)]
pub struct ComponentResult {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub similarity: f64,
    pub passed: bool,
}

#[derive(Debug, Clone)]
pub struct CodeRegionResult {
    pub region_id: String,
    pub configured_type: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub decoded_text: Option<String>,
    pub detected_type: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct InspectionResult {
    pub module_similarity: f64,
    pub module_passed: bool,
    pub component_results: Vec<ComponentResult>,
    pub code_region_results: Vec<CodeRegionResult>,
    pub annotated_image: RgbImage,
    pub monochrome_image: RgbImage,
}

impl InspectionResult {
    /// Text of the first enabled Code Region that was read successfully.
    pub fn first_enabled_code(&self) -> Option<&str> {
        self.code_region_results
            .iter()
            .find(|r| r.enabled && r.decoded_text.is_some())
            .and_then(|r| r.decoded_text.as_deref())
    }
}

/// Similarity (0–100) of two equally sized gray regions. Pearson correlation
/// mapped from [-1, 1] to [0, 100]; flat regions fall back to mean intensity
/// difference.
pub fn region_similarity(golden: &GrayImage, test: &GrayImage) -> f64 {
    let (gw, gh) = golden.dimensions();
    if gw == 0 || gh == 0 || test.width() == 0 || test.height() == 0 {
        return 0.0;
    }
    let resized;
    let test = if test.dimensions() != golden.dimensions() {
        resized = image::imageops::resize(test, gw, gh, image::imageops::FilterType::Triangle);
        &resized
    } else {
        test
    };
    similarity_raw(golden.as_raw(), test.as_raw())
}

fn similarity_raw(g: &[u8], t: &[u8]) -> f64 {
    let n = g.len() as f64;
    if n == 0.0 {
        return 0.0;
    }
    let (mut sg, mut st) = (0f64, 0f64);
    for (&a, &b) in g.iter().zip(t) {
        sg += a as f64;
        st += b as f64;
    }
    let (mg, mt) = (sg / n, st / n);
    let (mut vg, mut vt, mut cov, mut abs) = (0f64, 0f64, 0f64, 0f64);
    for (&a, &b) in g.iter().zip(t) {
        let (da, db) = (a as f64 - mg, b as f64 - mt);
        vg += da * da;
        vt += db * db;
        cov += da * db;
        abs += (a as f64 - b as f64).abs();
    }
    if (vg / n).sqrt() < FLAT_STD || (vt / n).sqrt() < FLAT_STD {
        return (100.0 - abs / n / 255.0 * 100.0).clamp(0.0, 100.0);
    }
    let score = cov / (vg.sqrt() * vt.sqrt());
    if !score.is_finite() {
        return 0.0;
    }
    (score.clamp(-1.0, 1.0) + 1.0) / 2.0 * 100.0
}

fn font() -> &'static FontRef<'static> {
    use std::sync::OnceLock;
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).expect("embedded font is valid"))
}

fn draw_shape(img: &mut RgbImage, shape: Shape, x: i32, y: i32, w: i32, h: i32, line: u32, color: Rgb<u8>) {
    let (w, h) = (w.max(1), h.max(1));
    for i in 0..line.max(1) as i32 {
        let (rw, rh) = (w - 2 * i, h - 2 * i);
        if rw < 1 || rh < 1 {
            break;
        }
        match shape {
            Shape::Rect => draw_hollow_rect_mut(img, Rect::at(x + i, y + i).of_size(rw as u32, rh as u32), color),
            Shape::Circle => {
                draw_hollow_ellipse_mut(img, (x + w / 2, y + h / 2), (rw / 2).max(1), (rh / 2).max(1), color)
            }
        }
    }
}

/// Label above the box, or just inside it when the box touches the top edge.
fn draw_label(img: &mut RgbImage, x: i32, y: i32, text: &str, px: f32, color: Rgb<u8>) {
    let mut ty = y - px as i32 - 4;
    if ty < 0 {
        ty = y + 4;
    }
    draw_text_mut(img, color, x.max(0), ty, PxScale::from(px), font(), text);
}

fn draw_component(img: &mut RgbImage, c: &ComponentAnnotation, color: Rgb<u8>, similarity: f64) {
    draw_shape(img, c.shape(), c.x, c.y, c.w, c.h, c.line_width, color);
    let px = (c.font_size as f32 * 1.6).max(10.0);
    draw_label(img, c.x, c.y, &format!("{}: {:.1}%", c.name, similarity), px, color);
}

fn draw_code_region(img: &mut RgbImage, r: &CodeRegionAnnotation, text: Option<&str>, kind: Option<&str>) {
    let label = match text {
        Some(t) => format!("{}: {}", kind.unwrap_or(&r.code_type), t),
        None => format!("{}: Not Found", r.code_type),
    };
    draw_shape(img, r.shape(), r.x, r.y, r.w, r.h, r.line_width, ORANGE);
    draw_label(img, r.x, r.y, &label, 16.0, ORANGE);
}

pub struct InspectionEngine {
    pub template: MasterTemplate,
    pub golden_rgb: RgbImage,
    pub golden_gray: GrayImage,
    scanner: Arc<CodeScanner>,
}

impl InspectionEngine {
    pub fn new(template: MasterTemplate, scanner: Arc<CodeScanner>) -> Result<Self> {
        let golden_rgb = read_image_checked(&template.golden_image_path)?;
        let golden_gray = to_gray(&golden_rgb);
        Ok(Self { template, golden_rgb, golden_gray, scanner })
    }

    pub fn inspect(&self, image: &RgbImage) -> InspectionResult {
        let mut image = ensure_rgb(image.clone().into());
        if image.dimensions() != self.golden_rgb.dimensions() {
            image = image::imageops::resize(
                &image,
                self.golden_rgb.width(),
                self.golden_rgb.height(),
                image::imageops::FilterType::Triangle,
            );
        }
        let test_gray = to_gray(&image);
        let mut annotated = image.clone();
        let mut mono = image::DynamicImage::ImageLuma8(test_gray.clone()).to_rgb8();

        let (iw, ih) = self.golden_gray.dimensions();
        let mut component_results = Vec::new();
        for c in &self.template.components {
            let similarity = match clip_box(c.x, c.y, c.w, c.h, iw, ih) {
                None => 0.0, // box completely outside the image
                Some((x, y, w, h)) => {
                    let g = image::imageops::crop_imm(&self.golden_gray, x, y, w, h).to_image();
                    let t = image::imageops::crop_imm(&test_gray, x, y, w, h).to_image();
                    region_similarity(&g, &t)
                }
            };
            let passed = similarity >= c.similarity_threshold;
            component_results.push(ComponentResult {
                name: c.name.clone(),
                x: c.x,
                y: c.y,
                w: c.w,
                h: c.h,
                similarity,
                passed,
            });
            let color = if passed { GREEN } else { RED };
            draw_component(&mut annotated, c, color, similarity);
            draw_component(&mut mono, c, color, similarity);
        }

        let mut code_region_results = Vec::new();
        for r in &self.template.code_regions {
            let read = self.scanner.scan_region(&image, r);
            draw_code_region(&mut annotated, r, read.text.as_deref(), read.detected_type.as_deref());
            draw_code_region(&mut mono, r, read.text.as_deref(), read.detected_type.as_deref());
            code_region_results.push(CodeRegionResult {
                region_id: r.region_id.clone(),
                configured_type: r.code_type.clone(),
                x: r.x,
                y: r.y,
                w: r.w,
                h: r.h,
                decoded_text: read.text,
                detected_type: read.detected_type,
                enabled: r.enabled,
            });
        }

        let module_similarity = region_similarity(&self.golden_gray, &test_gray);
        let module_passed = module_similarity >= self.template.module_similarity_threshold
            && component_results.iter().all(|c| c.passed);

        InspectionResult {
            module_similarity,
            module_passed,
            component_results,
            code_region_results,
            annotated_image: annotated,
            monochrome_image: mono,
        }
    }
}
