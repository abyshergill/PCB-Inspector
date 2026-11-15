//! Template data model. The JSON layout is identical to the original Python
//! application, so previously saved Master Templates keep loading.

use serde::{Deserialize, Serialize};

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn d_threshold() -> f64 {
    95.0
}
fn d_module_threshold() -> f64 {
    90.0
}
fn d_shape() -> String {
    "rect".into()
}
fn d_line() -> u32 {
    2
}
fn d_font() -> u32 {
    10
}
fn d_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Rect,
    Circle,
}

impl Shape {
    pub fn from_str(s: &str) -> Shape {
        if s.eq_ignore_ascii_case("circle") {
            Shape::Circle
        } else {
            Shape::Rect
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Shape::Rect => "rect",
            Shape::Circle => "circle",
        }
    }
}

/// Spatial + textual metadata for one critical component.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ComponentAnnotation {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default = "new_id")]
    pub component_id: String,
    #[serde(default = "d_threshold")]
    pub similarity_threshold: f64,
    #[serde(default = "d_shape")]
    pub shape: String,
    #[serde(default = "d_line")]
    pub line_width: u32,
    #[serde(default = "d_font")]
    pub font_size: u32,
}

impl ComponentAnnotation {
    pub fn new(name: impl Into<String>, x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            name: name.into(),
            x,
            y,
            w,
            h,
            component_id: new_id(),
            similarity_threshold: d_threshold(),
            shape: d_shape(),
            line_width: d_line(),
            font_size: d_font(),
        }
    }
    pub fn shape(&self) -> Shape {
        Shape::from_str(&self.shape)
    }
}

/// A marked area used to locate a QR / Barcode / OCR serial number for
/// output file naming. It is not compared for pass/fail.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CodeRegionAnnotation {
    /// "QR", "Barcode", "OCR" or "Auto"
    pub code_type: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default = "new_id")]
    pub region_id: String,
    #[serde(default = "d_shape")]
    pub shape: String,
    #[serde(default = "d_line")]
    pub line_width: u32,
    /// Whether this region is used to derive the saved filename.
    #[serde(default = "d_true")]
    pub enabled: bool,
}

impl CodeRegionAnnotation {
    pub fn new(code_type: impl Into<String>, x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            code_type: code_type.into(),
            x,
            y,
            w,
            h,
            region_id: new_id(),
            shape: d_shape(),
            line_width: d_line(),
            enabled: true,
        }
    }
    pub fn shape(&self) -> Shape {
        Shape::from_str(&self.shape)
    }
}

pub const CODE_TYPES: [&str; 4] = ["QR", "Barcode", "OCR", "Auto"];

/// The saved golden-image baseline plus all annotations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MasterTemplate {
    pub template_name: String,
    pub golden_image_path: String,
    #[serde(default = "d_module_threshold")]
    pub module_similarity_threshold: f64,
    #[serde(default)]
    pub components: Vec<ComponentAnnotation>,
    #[serde(default)]
    pub code_regions: Vec<CodeRegionAnnotation>,
}

impl MasterTemplate {
    pub fn new(name: impl Into<String>, golden_image_path: impl Into<String>, module_threshold: f64) -> Self {
        Self {
            template_name: name.into(),
            golden_image_path: golden_image_path.into(),
            module_similarity_threshold: module_threshold,
            components: vec![],
            code_regions: vec![],
        }
    }
    pub fn has_component_named(&self, name: &str) -> bool {
        self.components.iter().any(|c| c.name == name)
    }
}
