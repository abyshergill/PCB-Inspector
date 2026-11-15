mod common;
use image::{DynamicImage, ImageBuffer, Luma, RgbImage};
use pcb_inspector::golden::{estimate_shift, GoldenImageBuilder};
use pcb_inspector::image_utils::*;
use pcb_inspector::logger::InspectionLogger;
use pcb_inspector::models::*;
use pcb_inspector::naming::*;
use pcb_inspector::template_manager::*;
use std::sync::Arc;

#[test]
fn ensure_rgb_handles_gray_alpha_and_16bit() {
    let g = DynamicImage::ImageLuma8(ImageBuffer::from_pixel(4, 4, Luma([7u8])));
    assert_eq!(ensure_rgb(g).get_pixel(0, 0).0, [7, 7, 7]);
    let wide: ImageBuffer<Luma<u16>, Vec<u16>> =
        ImageBuffer::from_fn(2, 1, |x, _| Luma([if x == 0 { 1000u16 } else { 5000 }]));
    let out = ensure_rgb(DynamicImage::ImageLuma16(wide));
    assert_eq!(out.get_pixel(0, 0).0[0], 0);
    assert_eq!(out.get_pixel(1, 0).0[0], 255);
    let constant: ImageBuffer<Luma<u16>, Vec<u16>> = ImageBuffer::from_pixel(2, 2, Luma([4000u16]));
    assert_eq!(ensure_rgb(DynamicImage::ImageLuma16(constant)).get_pixel(0, 0).0[0], 255);
}

#[test]
fn image_roundtrip_and_unicode_path() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("плата_板.png");
    let img = common::board(20, 10);
    write_image(&p, &img).unwrap();
    assert_eq!(read_image(&p).unwrap(), img);
    assert!(read_image(dir.path().join("missing.png")).is_none());
    assert!(write_image(dir.path().join("noext"), &img).is_err());
}

#[test]
fn sanitize_template_names() {
    let s = sanitize_template_name("../../etc/passwd");
    assert!(!s.contains('/') && !s.starts_with('.'));
    assert_eq!(sanitize_template_name("   "), "UnnamedTemplate");
    assert_eq!(sanitize_template_name("a:b*c"), "a_b_c");
    assert_eq!(sanitize_template_name(&"x".repeat(300)).len(), 100);
}

#[test]
fn template_save_load_list_and_legacy_python_json() {
    let dir = tempfile::tempdir().unwrap();
    let m = MasterTemplateManager::new(Some(dir.path().to_path_buf())).unwrap();
    let mut t = MasterTemplate::new("Board A/1", "golden.png", 88.0);
    t.components.push(ComponentAnnotation::new("U1", 1, 2, 3, 4));
    t.code_regions.push(CodeRegionAnnotation::new("QR", 5, 6, 7, 8));
    let path = m.save(&mut t).unwrap();
    assert!(path.starts_with(dir.path()));
    assert_eq!(t.template_name, "Board A_1");
    let back = m.load("Board A/1").unwrap();
    assert_eq!(back.components, t.components);
    assert_eq!(back.module_similarity_threshold, 88.0);
    assert_eq!(m.list_templates(), vec!["Board A_1".to_string()]);

    // JSON written by the original Python app, with an unknown key and missing optional fields.
    std::fs::write(
        dir.path().join("legacy.json"),
        r#"{"template_name":"legacy","golden_image_path":"/g.png","future_key":1,
            "components":[{"name":"C1","x":1,"y":2,"w":3,"h":4,"extra":true}],
            "code_regions":[{"code_type":"OCR","x":0,"y":0,"w":5,"h":5}]}"#,
    )
    .unwrap();
    let l = m.load("legacy").unwrap();
    assert_eq!(l.module_similarity_threshold, 90.0);
    assert_eq!(l.components[0].similarity_threshold, 95.0);
    assert_eq!(l.components[0].shape(), Shape::Rect);
    assert!(l.code_regions[0].enabled);
    assert!(!l.components[0].component_id.is_empty());
    assert!(m.load("nope").is_err());
}

#[test]
fn filenames_are_unique_sanitized_and_routed() {
    let dir = tempfile::tempdir().unwrap();
    let n = OutputFileNamer::new(dir.path().join("p"), dir.path().join("f"), Arc::new(CodeScanner::new(None))).unwrap();
    let img = common::board(16, 16);
    let a = n.save(&img, true, Some("SN/12 3*")).unwrap();
    let name = a.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("SN123_") && name.ends_with("_Pass.jpg"), "{name}");
    assert!(a.starts_with(dir.path().join("p")));
    let f = n.save(&img, false, Some("")).unwrap();
    assert!(f.starts_with(dir.path().join("f")));
    assert!(f.file_name().unwrap().to_string_lossy().ends_with("_Fail.jpg"));
    // same-millisecond collisions never overwrite
    let mut paths = std::collections::HashSet::new();
    for _ in 0..20 {
        assert!(paths.insert(n.save(&img, true, Some("X")).unwrap()));
    }
    assert_eq!(OutputFileNamer::sanitize(&"a".repeat(100)).len(), 64);
}

#[test]
fn qr_code_round_trip() {
    use rxing::{BarcodeFormat, MultiFormatWriter, Writer};
    let matrix = MultiFormatWriter::default()
        .encode("PCB-SN-0042", &BarcodeFormat::QR_CODE, 200, 200)
        .unwrap();
    let mut img = RgbImage::from_pixel(260, 260, image::Rgb([255, 255, 255]));
    for y in 0..matrix.getHeight() {
        for x in 0..matrix.getWidth() {
            if matrix.get(x, y) {
                img.put_pixel(x + 30, y + 30, image::Rgb([0, 0, 0]));
            }
        }
    }
    let scanner = CodeScanner::new(None);
    let whole = scanner.scan(&img, &[]);
    assert_eq!(whole.text.as_deref(), Some("PCB-SN-0042"));
    assert_eq!(whole.detected_type.as_deref(), Some("QR"));
    let region = CodeRegionAnnotation::new("QR", 20, 20, 220, 220);
    assert_eq!(scanner.scan_region(&img, &region).text.as_deref(), Some("PCB-SN-0042"));
    let blank = CodeRegionAnnotation::new("QR", 0, 0, 10, 10);
    assert!(scanner.scan_region(&img, &blank).text.is_none());
    let off = CodeRegionAnnotation::new("QR", 900, 900, 10, 10);
    assert!(scanner.scan_region(&img, &off).text.is_none());
}

#[test]
fn logger_writes_header_and_rows() {
    use pcb_inspector::engine::*;
    let dir = tempfile::tempdir().unwrap();
    let mut l = InspectionLogger::new(dir.path());
    let r = InspectionResult {
        module_similarity: 91.234,
        module_passed: true,
        component_results: vec![
            ComponentResult { name: "U1".into(), x: 0, y: 0, w: 1, h: 1, similarity: 99.0, passed: true },
            ComponentResult { name: "U2".into(), x: 0, y: 0, w: 1, h: 1, similarity: 10.0, passed: false },
        ],
        code_region_results: vec![],
        annotated_image: RgbImage::new(1, 1),
        monochrome_image: RgbImage::new(1, 1),
    };
    l.log(&r, std::path::Path::new("x.jpg")).unwrap(); // inactive: no-op
    let p = l.start().unwrap();
    let p2 = l.start().unwrap(); // restart must not clobber or leak
    assert_ne!(p, p2);
    l.log(&r, std::path::Path::new("/a/b/x.jpg")).unwrap();
    l.stop();
    assert!(!l.is_active());
    let text = std::fs::read_to_string(&p2).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].starts_with("timestamp,saved_filename"));
    assert!(lines[1].ends_with("x.jpg,91.23,PASS,U1,99.00,PASS") || lines[1].contains(",x.jpg,91.23,PASS,U1,99.00,PASS"));
    assert!(lines[2].ends_with("U2,10.00,FAIL"));
}

#[test]
fn golden_builder_aligns_shifted_references() {
    let dir = tempfile::tempdir().unwrap();
    let base = common::board(160, 120);
    let shifted = RgbImage::from_fn(160, 120, |x, y| *base.get_pixel((x + 3).min(159), (y + 2).min(119)));
    let shift = estimate_shift(&to_gray(&base), &to_gray(&shifted));
    assert_eq!(shift, (-3, -2).into_pair());
    let (a, b) = (dir.path().join("a.png"), dir.path().join("b.png"));
    write_image(&a, &base).unwrap();
    write_image(&b, &shifted).unwrap();
    let golden = GoldenImageBuilder::new(&[&a, &b]).unwrap().build().unwrap();
    // After alignment the interior should match the reference closely.
    let mut max = 0i32;
    for y in 10..100 {
        for x in 10..140 {
            let d = (golden.get_pixel(x, y).0[0] as i32 - base.get_pixel(x, y).0[0] as i32).abs();
            max = max.max(d);
        }
    }
    assert!(max <= 1, "max deviation {max}");
    assert!(GoldenImageBuilder::new(&[] as &[&str]).is_err());
    let missing = GoldenImageBuilder::new(&[dir.path().join("zzz.png")]).unwrap();
    assert!(missing.build().is_err());
}

trait IntoPair {
    fn into_pair(self) -> (i32, i32);
}
impl IntoPair for (i32, i32) {
    fn into_pair(self) -> (i32, i32) {
        self
    }
}

#[test]
fn svg_icon_renders_with_transparent_corners() {
    let px = pcb_inspector::assets::render_svg_straight(pcb_inspector::assets::ICON_SVG, 128).unwrap();
    assert_eq!(px.len(), 128 * 128 * 4);
    assert_eq!(px[3], 0, "outer corner must be transparent");
    let center = (64 * 128 + 64) * 4;
    assert_eq!(px[center + 3], 255);
    if let Ok(dir) = std::env::var("PCBI_ICON_PREVIEW") {
        image::RgbaImage::from_raw(128, 128, px).unwrap().save(dir).unwrap();
    }
}
