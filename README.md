<div align="center">

<img src="assets/icon.svg" alt="PCB Inspector logo" width="120">

# PCB Inspector

**Automated visual inspection for printed circuit boards, written in Rust.**

Train a golden template, inspect boards from a camera, a PLC trigger or saved images, and get Pass/Fail results with logs.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey.svg)

</div>

---

## Contents

- [Features](#features)
- [Getting started](#getting-started)
- [How it works](#how-it-works)
- [Workflow](#workflow)
- [Hardware sync (PLC triggering)](#hardware-sync-plc-triggering)
- [Configuration](#configuration)
- [Output files and logs](#output-files-and-logs)
- [Project structure](#project-structure)
- [Development](#development)
- [Troubleshooting](#troubleshooting)
- [Coming from the Python version](#coming-from-the-python-version)
- [License](#license)
- [Author](#author)

## Features

- **Golden-image training:** build a baseline from one or more reference photos. Several photos are aligned and averaged to reduce noise.
- **Component and module checks:** draw rectangular or circular components, each with its own similarity threshold, plus an overall module threshold.
- **Code reading:** QR codes and barcodes are decoded natively. OCR is available through Tesseract. A decoded value can name the saved image file.
- **Several ways to trigger:** live camera (manual or timed), Ethernet triggers over TCP/UDP in both directions, or batch testing of images and folders.
- **Annotated results:** colour and monochrome views with per-component similarity, saved into Pass and Fail folders.
- **CSV logging:** one row per component result, with timestamps and file names.
- **Responsive UI:** the camera, network and inspection work all run on background threads, so the window never freezes.
- **Single native binary:** no Python, OpenCV or Qt needed. Icon and splash are embedded.

## Getting started

### Requirements

- A recent stable [Rust toolchain](https://rustup.rs)
- A USB/UVC camera (optional, only for live capture)
- [Tesseract](https://github.com/tesseract-ocr/tesseract) (optional, only for OCR)

### Build and run

```bash
git clone https://github.com/abyshergill/PCB-Inspector.git
cd PCB-Inspector
git checkout Rust_Rewrite

cargo run --release
```

Other useful commands:

```bash
cargo build --release                         # binary at target/release/pcb_inspector
cargo build --release --no-default-features   # without camera support
cargo run --release -- --about                # print version and creator, then exit
cargo test                                    # run the test suite
```

On macOS the first live capture asks for camera permission.

## How it works

For each inspection the frame is compared with the golden image:

1. The frame is converted to 8-bit RGB (grayscale, alpha and 16-bit images are handled) and resized to the golden image if needed.
2. Each **component** region is scored by normalized correlation against the same region of the golden image, mapped to a 0–100% similarity. Flat regions fall back to an intensity comparison.
3. The **whole image** gets a module similarity score the same way.
4. A board **passes** only if the module score reaches the module threshold **and** every component reaches its own threshold.
5. Any **code regions** are read, and the annotated image is saved to the Pass or Fail folder.

## Workflow

1. **Training tab**
   - Add reference photos and press *Build Golden Image*, or upload a ready-made image from the I/O Paths tab.
   - Draw components (pass/fail) and optional code regions (QR / Barcode / OCR / Auto).
   - Switch to *Edit* mode to select, move, resize, rename or delete shapes.
   - Press *Save Master Template*.
2. **Live Inspection tab:** pick a template and start CSV logging if you want a record.
3. **Live Capture tab:** run a live preview, capture manually, or capture automatically at an interval.
4. **Hardware Sync tab:** trigger from a PLC, or run a single image or a whole folder through the pipeline.

## Hardware sync (PLC triggering)

| Mode | Direction | Behaviour |
|------|-----------|-----------|
| **Mode 1: software-dominant** | App → PLC | Sends `TRIGGER\n` over TCP or UDP at a set interval and captures on each successful send. Reconnects automatically after a failure. |
| **Mode 2: hardware-dominant** | PLC → App | Listens on a TCP or UDP port. Every received packet triggers one capture and inspection. |

If 4 or more inspections are already pending, new live triggers are skipped, so a fast trigger rate cannot build up unbounded work. See [COMMUNICATION_ARCHITECTURE.md](COMMUNICATION_ARCHITECTURE.md) for protocol details and client examples.

## Configuration

Folders are created automatically. They default to the current working directory, or to `PCB_INSPECTOR_HOME` if that environment variable is set.

| Folder | Purpose |
|--------|---------|
| `templates/` | Saved Master Templates (JSON) |
| `golden_images/` | Golden image files |
| `output/pass/`, `output/fail/` | Annotated result images |
| `logs/` | CSV inspection logs |

Pass/Fail, golden image, logging and Tesseract locations can all be changed in the **I/O Paths** tab.

## Output files and logs

Result images are named `[Code]_[YYYYMMDD_HHMMSS_mmm]_[Pass|Fail].jpg`. The code part appears only when an enabled code region was read. A numeric suffix is added instead of overwriting an existing file.

Log files are written to `logs/inspection_log_<timestamp>.csv` with these columns:

```
timestamp, saved_filename, module_similarity, module_result,
component_name, component_similarity, component_result
```

## Project structure

```
src/
  main.rs, lib.rs, about.rs, assets.rs
  config.rs  settings.rs  models.rs  template_manager.rs
  image_utils.rs  engine.rs  golden.rs  naming.rs  logger.rs
  camera.rs  net.rs  worker.rs
  app/   mod.rs  theme.rs  training.rs  inspection.rs
         live.rs  paths.rs  hardware.rs
assets/  icon.svg  splash.png
tests/   engine, templates/naming/QR/logger/golden, networking, pipeline
```

## Development

```bash
cargo test            # unit and integration tests, including loopback network tests
cargo build --release
```

The inspection core (engine, naming, logging, templates, networking) is a library crate with no GUI dependency, so it is straightforward to reuse or test on its own.

## Troubleshooting

- **No camera found or access denied:** check the camera is not in use by another app, and on macOS grant camera permission to your terminal or the app.
- **OCR does nothing:** install Tesseract and put it on `PATH`, or set its path in the I/O Paths tab. QR and barcodes work without it.
- **Listener fails to start:** the port is probably already in use. Pick another port.
- **Triggers are skipped:** inspections are taking longer than the trigger rate. Lower the trigger rate or reduce the number of code regions.
- **A template will not load:** the golden image file it points to was moved or deleted. Re-save the template from the Training tab.

## Coming from the Python version

Existing Master Template JSON files load unchanged. Differences:

- OCR needs Tesseract (the EasyOCR fallback was removed).
- Golden-image alignment uses a translation search instead of OpenCV's affine ECC alignment, and no extra denoise step is applied. A single reference image is kept exactly as supplied.

## License

Released under the [MIT License](LICENSE). You may use, modify and distribute this software, provided the copyright notice and licence text are kept.

## Author

Created by **[abyshergill](https://github.com/abyshergill)**.
