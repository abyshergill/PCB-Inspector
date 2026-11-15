mod common;
use image::{GrayImage, Luma, Rgb};
use pcb_inspector::engine::{region_similarity, InspectionEngine};
use pcb_inspector::models::*;
use pcb_inspector::naming::CodeScanner;
use pcb_inspector::image_utils::write_image;
use std::sync::Arc;

fn engine_with(components: Vec<ComponentAnnotation>, dir: &std::path::Path) -> InspectionEngine {
    let golden = common::board(120, 90);
    let p = dir.join("golden.png");
    write_image(&p, &golden).unwrap();
    let mut t = MasterTemplate::new("t", p.to_string_lossy(), 90.0);
    t.components = components;
    InspectionEngine::new(t, Arc::new(CodeScanner::new(None))).unwrap()
}

#[test]
fn identical_regions_score_100_and_inverted_score_0() {
    let a = GrayImage::from_fn(10, 10, |x, y| Luma([(x * 20 + y * 3) as u8]));
    assert!((region_similarity(&a, &a) - 100.0).abs() < 1e-6);
    let inv = GrayImage::from_fn(10, 10, |x, y| Luma([255 - (x * 20 + y * 3) as u8]));
    assert!(region_similarity(&a, &inv) < 1.0);
}

#[test]
fn flat_regions_do_not_produce_nan() {
    let a = GrayImage::from_pixel(8, 8, Luma([100]));
    let b = GrayImage::from_pixel(8, 8, Luma([100]));
    let c = GrayImage::from_pixel(8, 8, Luma([200]));
    assert_eq!(region_similarity(&a, &b), 100.0);
    let s = region_similarity(&a, &c);
    assert!(s.is_finite() && s < 100.0 && s > 0.0);
}

#[test]
fn identical_image_passes_all() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine_with(vec![ComponentAnnotation::new("U1", 10, 10, 30, 30)], dir.path());
    let r = e.inspect(&common::board(120, 90));
    assert!(r.module_passed);
    assert!(r.component_results[0].passed);
    assert!(r.module_similarity > 99.9);
}

#[test]
fn damaged_component_fails_module() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine_with(
        vec![ComponentAnnotation::new("U1", 10, 10, 30, 30), ComponentAnnotation::new("U2", 70, 40, 30, 30)],
        dir.path(),
    );
    let mut img = common::board(120, 90);
    for y in 10..40 {
        for x in 10..40 {
            img.put_pixel(x, y, Rgb([0, 0, 0]));
        }
    }
    let r = e.inspect(&img);
    assert!(!r.component_results[0].passed);
    assert!(r.component_results[1].passed);
    assert!(!r.module_passed);
}

#[test]
fn box_outside_image_scores_zero_and_partial_box_is_clipped() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine_with(
        vec![ComponentAnnotation::new("out", 500, 500, 10, 10), ComponentAnnotation::new("edge", -10, -10, 40, 40)],
        dir.path(),
    );
    let r = e.inspect(&common::board(120, 90));
    assert_eq!(r.component_results[0].similarity, 0.0);
    assert!(r.component_results[1].passed, "negative origin must be clipped, not wrapped");
}

#[test]
fn different_sized_input_is_resized_and_overlays_are_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = ComponentAnnotation::new("R1", 20, 20, 30, 30);
    c.shape = "circle".into();
    let e = engine_with(vec![c], dir.path());
    let r = e.inspect(&common::board(240, 180));
    assert_eq!(r.annotated_image.dimensions(), (120, 90));
    assert_eq!(r.monochrome_image.dimensions(), (120, 90));
    assert_ne!(r.annotated_image, common::board(120, 90), "overlay should modify the image");
}
