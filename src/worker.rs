//! Runs inspections off the UI thread.

use crate::engine::{InspectionEngine, InspectionResult};
use crate::naming::OutputFileNamer;
use image::RgbImage;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// Where a job's image comes from. Files are decoded on the worker thread,
/// so queuing a large batch folder does not hold every image in memory.
pub enum JobInput {
    Image(RgbImage),
    File(PathBuf),
}

pub enum WorkerMessage {
    Finished(Box<InspectionResult>, PathBuf),
    Error(String),
    /// Always sent last (success or failure), for pending-job bookkeeping.
    Done,
}

/// Inspects `image`, saves the annotated result to the pass/fail folder and
/// reports back on `tx`. `repaint` wakes the UI.
pub fn spawn_inspection(
    engine: Arc<InspectionEngine>,
    namer: Arc<OutputFileNamer>,
    input: JobInput,
    tx: Sender<WorkerMessage>,
    repaint: impl Fn() + Send + 'static,
) {
    std::thread::spawn(move || {
        let msg = match input {
            JobInput::Image(img) => run_inspection(&engine, &namer, &img),
            JobInput::File(p) => match crate::image_utils::read_image(&p) {
                Some(img) => run_inspection(&engine, &namer, &img),
                None => WorkerMessage::Error(format!("Could not read image {}", p.display())),
            },
        };
        let _ = tx.send(msg);
        let _ = tx.send(WorkerMessage::Done);
        repaint();
    });
}

pub fn run_inspection(engine: &InspectionEngine, namer: &OutputFileNamer, image: &RgbImage) -> WorkerMessage {
    let result = engine.inspect(image);
    // Reuse the already-decoded code regions for naming: an empty string
    // means "scanned, nothing found", which avoids a second whole-frame scan.
    let code = result.first_enabled_code().unwrap_or("").to_string();
    match namer.save(&result.annotated_image, result.module_passed, Some(&code)) {
        Ok(path) => WorkerMessage::Finished(Box::new(result), path),
        Err(e) => WorkerMessage::Error(format!("{e:#}")),
    }
}
