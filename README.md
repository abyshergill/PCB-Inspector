# PCB Inspector (Rust)

A desktop 2D PCB inspection station written in Rust. Train a Master Template from a golden image, then inspect boards from a camera, a PLC trigger over Ethernet, or saved images. Each result is saved to a Pass or Fail folder, optionally named after a QR / barcode / OCR serial number, and can be logged to CSV.

This is a full rewrite of the original Python/PySide6/OpenCV application. Existing Master Template JSON files load unchanged.

## Build and run

```
cargo run --release          # build and start the GUI
cargo test                   # run the test suite
cargo build --release --no-default-features   # without camera support
```

Requires a recent stable Rust toolchain. The app is a single native binary with its SVG icon (`assets/icon.svg`) and splash embedded, and needs no Python, OpenCV or Qt. Runtime folders (`output/`, `logs/`, `templates/`, `golden_images/`) are created in the working directory, or in `PCB_INSPECTOR_HOME` if that variable is set.

OCR is optional and uses an external [Tesseract](https://github.com/tesseract-ocr/tesseract) executable, either the path set in the **I/O Paths** tab or `tesseract` on `PATH`. QR and barcode reading is built in.

## Workflow

1. **Training:** add reference photos and press *Build Golden Image*. Several photos are aligned and averaged to reduce noise. You can also upload a ready-made golden image from the I/O Paths tab.
2. Draw **Components** (pass/fail regions with their own similarity threshold) and optional **Code Regions** (QR / Barcode / OCR / Auto, used for file naming). Switch to *Edit* mode to select, move, resize, rename or delete them. Then press *Save Master Template*.
3. **Live Inspection:** pick a template and start CSV logging if needed.
4. Trigger inspections from **Live Capture** (preview, manual capture, auto capture), from **Hardware Sync**, or with batch testing of an image or folder.

A board passes when the whole-module similarity reaches the module threshold and every component reaches its own threshold.

## Hardware sync

* **Mode 1, software-dominant:** the app sends `TRIGGER\n` to the PLC over TCP or UDP on an interval, and captures on each successful send.
* **Mode 2, hardware-dominant:** the app listens on a TCP or UDP port, and each received packet triggers a capture.

Live triggers are skipped while 4 or more inspections are pending, so a fast PLC cannot build up unbounded work. See [COMMUNICATION_ARCHITECTURE.md](COMMUNICATION_ARCHITECTURE.md) for the protocol details.

## Layout

```
src/
  main.rs, lib.rs
  config.rs  settings.rs  models.rs  template_manager.rs
  image_utils.rs  engine.rs  golden.rs  naming.rs  logger.rs
  camera.rs  net.rs  worker.rs
  app/  (mod.rs, training.rs, inspection.rs, live.rs, paths.rs, hardware.rs)
tests/  engine, misc (templates, naming, QR, logger, golden), net, pipeline
```

## Differences from the Python version

* The EasyOCR fallback is gone; OCR needs Tesseract.
* Golden-image alignment uses a coarse-to-fine translation search instead of OpenCV's ECC affine alignment, and the extra non-local-means denoise is dropped. Averaging already reduces noise, and a single reference image is kept exactly as supplied.
* Camera capture runs on its own thread, so a slow camera never freezes the UI.
* Batch folders are decoded and inspected on a bounded worker pool, so they don't load every image into memory at once.
* Network triggers run on background threads with a non-blocking TCP connect timeout.

## Creator

Created by [abyshergill](https://github.com/abyshergill). The creator's name and link appear in the app (status bar, About window and splash screen), in the package metadata, and in the output of `pcb_inspector --about`.
