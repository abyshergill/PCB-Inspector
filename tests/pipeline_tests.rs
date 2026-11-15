mod common;
use pcb_inspector::engine::InspectionEngine;
use pcb_inspector::image_utils::write_image;
use pcb_inspector::models::*;
use pcb_inspector::naming::{CodeScanner, OutputFileNamer};
use pcb_inspector::worker::{run_inspection, WorkerMessage};
use std::sync::Arc;

#[test]
fn end_to_end_pass_and_fail_are_saved_to_the_right_folders() {
    let dir = tempfile::tempdir().unwrap();
    let golden = common::board(100, 80);
    let gp = dir.path().join("g.png");
    write_image(&gp, &golden).unwrap();
    let mut t = MasterTemplate::new("e2e", gp.to_string_lossy(), 90.0);
    t.components.push(ComponentAnnotation::new("U1", 10, 10, 40, 40));
    let scanner = Arc::new(CodeScanner::new(None));
    let engine = InspectionEngine::new(t, scanner.clone()).unwrap();
    let namer = OutputFileNamer::new(dir.path().join("pass"), dir.path().join("fail"), scanner).unwrap();

    match run_inspection(&engine, &namer, &golden) {
        WorkerMessage::Finished(r, p) => {
            assert!(r.module_passed);
            assert!(p.starts_with(dir.path().join("pass")) && p.exists());
        }
        _ => panic!("expected success"),
    }
    let mut bad = golden.clone();
    for p in bad.pixels_mut() {
        p.0 = [255 - p.0[0], p.0[1], p.0[2]];
    }
    match run_inspection(&engine, &namer, &bad) {
        WorkerMessage::Finished(r, p) => {
            assert!(!r.module_passed);
            assert!(p.starts_with(dir.path().join("fail")) && p.exists());
        }
        _ => panic!("expected success"),
    }
}

#[test]
fn missing_golden_image_is_a_clear_error() {
    let t = MasterTemplate::new("x", "/definitely/not/here.png", 90.0);
    let e = InspectionEngine::new(t, Arc::new(CodeScanner::new(None)));
    assert!(e.err().unwrap().to_string().contains("not/here.png"));
}
