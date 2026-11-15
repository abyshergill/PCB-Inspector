//! Camera access. The device lives on its own thread (many camera backends
//! are not `Send`), and the UI exchanges tagged capture requests/responses
//! with it, so a slow camera never freezes the interface.

use anyhow::{anyhow, Result};
use image::RgbImage;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::{self, JoinHandle};

/// A frame source. Implement this for a vendor SDK (Basler/Pylon, FLIR, ...).
pub trait Camera {
    fn capture(&mut self) -> Result<RgbImage>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    /// Frame for the live preview only.
    Preview,
    /// Frame to be inspected; `live` frames are dropped when the pipeline is busy.
    Inspect { live: bool },
}

pub struct CaptureResponse {
    pub kind: CaptureKind,
    pub frame: Result<RgbImage>,
}

pub struct CameraHandle {
    tx: Option<Sender<CaptureKind>>,
    pub responses: Receiver<CaptureResponse>,
    thread: Option<JoinHandle<()>>,
}

impl CameraHandle {
    /// Opens the camera produced by `factory` on a dedicated thread and
    /// waits for the open result.
    pub fn open<F>(factory: F) -> Result<Self>
    where
        F: FnOnce() -> Result<Box<dyn Camera>> + Send + 'static,
    {
        let (req_tx, req_rx) = channel::<CaptureKind>();
        let (resp_tx, resp_rx) = channel::<CaptureResponse>();
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let thread = thread::spawn(move || {
            let mut cam = match factory() {
                Ok(c) => {
                    let _ = ready_tx.send(Ok(()));
                    c
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
            };
            while let Ok(kind) = req_rx.recv() {
                let frame = cam.capture();
                if resp_tx.send(CaptureResponse { kind, frame }).is_err() {
                    break;
                }
            }
        });
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self { tx: Some(req_tx), responses: resp_rx, thread: Some(thread) }),
            Ok(Err(e)) => Err(anyhow!(e)),
            Err(_) => Err(anyhow!("camera thread terminated unexpectedly")),
        }
    }

    pub fn open_default(index: u32) -> Result<Self> {
        Self::open(move || open_device(index))
    }

    pub fn request(&self, kind: CaptureKind) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(kind);
        }
    }
}

impl Drop for CameraHandle {
    fn drop(&mut self) {
        self.tx.take(); // closes the channel; the thread exits after its current frame
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(feature = "camera")]
fn open_device(index: u32) -> Result<Box<dyn Camera>> {
    use nokhwa::pixel_format::RgbFormat;
    use nokhwa::utils::{CameraIndex, RequestedFormat, RequestedFormatType};

    struct UsbCamera(nokhwa::Camera);
    impl Camera for UsbCamera {
        fn capture(&mut self) -> Result<RgbImage> {
            let frame = self.0.frame().map_err(|e| anyhow!("Frame capture failed: {e}"))?;
            let buf = frame.decode_image::<RgbFormat>().map_err(|e| anyhow!("Frame decode failed: {e}"))?;
            RgbImage::from_raw(buf.width(), buf.height(), buf.into_raw())
                .ok_or_else(|| anyhow!("Frame has unexpected size"))
        }
    }

    // macOS needs the user to grant camera access first.
    nokhwa::nokhwa_initialize(|_| {});
    let fmt = RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
    let mut cam = nokhwa::Camera::new(CameraIndex::Index(index), fmt)
        .map_err(|e| anyhow!("Cannot open camera at index {index}: {e}"))?;
    cam.open_stream().map_err(|e| anyhow!("Cannot start camera at index {index}: {e}"))?;
    Ok(Box::new(UsbCamera(cam)))
}

#[cfg(not(feature = "camera"))]
fn open_device(index: u32) -> Result<Box<dyn Camera>> {
    Err(anyhow!("This build has no camera support (rebuild with the `camera` feature). Index {index}."))
}
