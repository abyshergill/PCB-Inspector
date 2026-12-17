# PCB Inspector

A high-performance, desktop-based 2D Printed Circuit Board (PCB) inspection application built with **PySide6**, **OpenCV**, and hardware-accelerated (CUDA/GPU) image processing. The application supports full Master Template training, dual pass/fail thresholding, flexible hardware triggering over Ethernet, optional QR/Barcode/OCR-based serial number capture, and inspection logging — designed so any operator, regardless of technical background, can train, run, and maintain PCB inspection stations.

## Table of Contents

* Application Architecture
* Communication & Hardware Sync
* Core Features
* Configuration
* Installation
* Running the Application
* Typical Workflow
* AI-Assisted Template Setup (optional)
* Troubleshooting Notes

## Application Architecture

The application follows strict Object-Oriented Programming (OOP) patterns, with a clear separation between UI, business logic, and hardware I/O. This keeps the codebase modular, testable, and easy to extend.

### Project Structure

```
PCB_Inspector/
├── main.py                        
├── config.py                      
├── requirements.txt
├── requirements-dev.txt           # test dependencies
├── requirements-mcp.txt           # optional AI-assisted setup dependency (Pillow)
├── pcb_setup.py                   # optional MCP server + draft/approve CLI for AI-assisted setup
├── pcb_vision.py                  # optional direct vision adapters (Ollama/Claude/Gemini/OpenAI)
├── pcb_tools.json                 # MCP tool schemas
├── run.sh / run_mac.command       # Linux / macOS launcher
├── run.bat / run.ps1              # Windows launcher
├── run_tests.sh / run_tests.bat   # test runners
├── tests/                         # pytest suite
├── assets/
│   ├── icon.png                   
│   └── splash.png                 
├── core/
│   ├── models.py                  # ComponentAnnotation, CodeRegionAnnotation, MasterTemplate
│   ├── app_settings.py            # Shared mutable runtime settings (paths, OCR config)
│   ├── template_manager.py        # Master Template JSON persistence
│   ├── file_naming.py             # CodeScanner (QR/Barcode/OCR) + OutputFileNamer
│   ├── inspection_logger.py       # CSV inspection event logger (start/stop)
│   └── image_utils.py             # Frame normalization (4-channel, mono, 16-bit, Bayer)
├── training/
│   ├── golden_image_builder.py    # Multi-image ingestion, alignment, denoising -> Golden Image
│   └── annotation_canvas.py       # Interactive draw/edit canvas (components + code regions)
├── inspection/
│   ├── inspection_engine.py       # Grayscale core engine, CUDA-aware, threshold + overlay logic
│   └── inspection_worker.py       # QRunnable wrapper for QThreadPool (GIL-free execution)
├── networking/
│   ├── outbound_trigger.py        # Mode 1: software-dominant outbound trigger controller
│   └── inbound_listener.py        # Mode 2: hardware-dominant inbound trigger listener (QThread)
├── camera/
│   └── camera_interface.py        # Abstract CameraInterface + OpenCVCamera implementation
└── ui/
    ├── main_window.py             # Tab orchestration, signal wiring, top-level state
    ├── training_widget.py         # Tab 1: Training / Master Registration
    ├── inspection_widget.py       # Tab 2: Live Inspection (results, logging controls)
    ├── live_capture_widget.py     # Tab 3: Live Capture (preview, manual/auto capture)
    ├── output_paths_widget.py     # Tab 4: Output Image Path (folders, golden image, OCR config)
    ├── hardware_panel.py          # Tab 5: Hardware Sync (Mode 1/2, batch testing, instructions)
    └── splash_screen.py           
```

### Layered Design

* **`core/`** — Pure data models and shared services with no UI dependencies (`ComponentAnnotation`, `CodeRegionAnnotation`, `MasterTemplate`, file naming, logging, image normalization). These are reused by both the Training and Inspection layers.
* **`training/`** — Everything needed to build a Golden Image baseline and annotate it interactively.
* **`inspection/`** — The comparison engine and its threaded execution wrapper. Fully decoupled from the UI; it accepts a `MasterTemplate` and a frame, and returns a structured `InspectionResult`.
* **`networking/` & `camera/`** — Hardware I/O abstractions. `CameraInterface` is an abstract base class so real vendor SDKs (Basler/FLIR/GigE Vision) can be swapped in without touching any other layer.
* **`ui/`** — PySide6 widgets, one per tab, each communicating with `MainWindow` exclusively through **Qt signals/slots** — no direct cross-widget coupling.

### Data Model

* **`ComponentAnnotation`** — a single inspectable region: name, position/size, shape (rectangle/circle), line thickness, label text size, and its own similarity acceptance threshold.
* **`CodeRegionAnnotation`** — a marked area used only to read a QR code, Barcode, or OCR serial number for output file naming. Never affects pass/fail. Each region has an `enabled` flag so it can be marked but optionally excluded from naming.
* **`MasterTemplate`** — the saved unit of training: Golden Image path, module-level similarity threshold, and the full lists of `ComponentAnnotation` and `CodeRegionAnnotation`. Persisted as JSON via `MasterTemplateManager`.

## Communication & Hardware Sync

The **Hardware Sync** tab supports two independent Ethernet-based trigger modes (TCP or UDP), plus offline batch testing and built-in setup instructions.

### Mode 1 — Outbound Trigger (Software Dominant)

* The application manages a configurable capture interval (in milliseconds).
* On every interval tick, `OutboundTriggerController` sends a `TRIGGER` packet to a configured Host/IP and Port over TCP or UDP, then fires a camera capture and runs it through the inspection pipeline.
* A **"Send Test Trigger Now"** button fires a single packet on demand, so operators can confirm PLC/camera connectivity before starting continuous triggering.
* A live status label reports Running/Stopped and the timestamp of the last trigger sent.

### Mode 2 — Inbound Trigger (Hardware Dominant)

* `InboundListenerThread` runs as a dedicated `QThread`, blocking on a TCP or UDP socket bound to a configurable host/port — this keeps the GUI fully responsive while waiting indefinitely for hardware signals.
* Any inbound signal from a PLC or physical sensor immediately triggers a camera capture and starts the inspection pipeline.
* A **"Send Simulated Signal (Self-Test)"** button lets operators simulate a PLC signal locally (loopback) to validate the listen → capture → inspect pipeline before wiring real hardware.
* A live status label reports Listening/Not Listening and the timestamp of the last signal received.

### Batch Testing Mode (Offline)

* Upload a single image or an entire folder of PCB images to validate Master Template logic and thresholds without any live camera or network connection.

### Built-In Setup Instructions

* A **"How to Sync Hardware (Instructions)"** button opens an in-app dialog explaining exact configuration steps for both modes, TCP-vs-UDP behavior, firewall/port considerations, and troubleshooting tips — so new users don't need external documentation to get connected.

## Core Features

### 1. Training Module & Master Registration

* Ingests reference images either one at a time or in a batch; there is no hard minimum — if fewer than 5 images are supplied, the Golden Image is still built, with a non-blocking notice recommending 5+ for best accuracy.
* `GoldenImageBuilder` aligns reference frames (ECC-based) and applies `fastNlMeansDenoisingColored` to synthesize a noise-reduced Golden Image baseline.
* Users can also **upload an existing Golden Image** directly (from the Output Image Path tab) instead of building a new one from reference photos.
* Interactive **Annotation Canvas** supports drawing both **rectangles and circles**, with adjustable line thickness and label text size set before drawing.
* Every drawn Component prompts for a unique name and its own acceptance threshold (%).
* **Edit Mode**: switching Mode to "Edit" reveals drag-to-resize corner handles on any shape; clicking a shape (or its entry in the component/code-region list) opens a dedicated editor panel (only one at a time, kept hidden otherwise to avoid UI clutter) to rename, reposition, resize, restyle, or delete it.
* **Code Regions** (optional): a separate annotation type (shown in orange) marking areas to be read as QR, Barcode, OCR, or Auto-detect — used purely for output file naming and never compared for pass/fail. Any number of regions can be marked; each has its own "use for file naming" toggle so operators can mark candidates without committing to naming behavior immediately.

### 2. Intelligent File Naming & Output Logic

* Two configurable output directories — **Pass Folder** and **Fail Folder** — set from the Output Image Path tab.
* Before saving, the app scans any **enabled** Code Regions for a QR code, Barcode, or OCR text.
* **Case A (Code found):** `[Code]_[YYYYMMDD_HHMMSS_mmm]_[Pass-or-Fail].jpg`
* **Case B (No code, or no enabled region, or nothing decoded):** `[YYYYMMDD_HHMMSS_mmm]_[Pass-or-Fail].jpg`
* During live inspection, each Code Region's decoded value and detected type are shown directly on the image overlay (e.g. `QR: SN-00231`, `Barcode: 84920011`, `OCR: LOT-4471`) and in the results list, so operators can immediately verify what was read — not just after the file is saved.

### 3. OCR Engine Flexibility (Tesseract / EasyOCR)

* The Output Image Path tab includes a **Tesseract executable path** field.
* If a valid Tesseract path is configured, OCR uses `pytesseract`.
* If no valid path is set (or Tesseract fails), the app **automatically falls back to EasyOCR** — a pure-Python OCR engine with no external binary dependency — so OCR-based serial number reading works out of the box for any user, with or without Tesseract installed.
* A live status indicator in both the Output Image Path tab and the Code Region editor shows which backend is currently active.

### 4. Execution Modes & Hardware Triggering

* Mode 1 (Outbound) and Mode 2 (Inbound) as described above, each independently configurable over TCP or UDP.
* **Manual Capture**: a dedicated "Capture Now" button on the Live Capture tab grabs a single frame on demand and runs it through inspection.
* **Auto Capture**: a configurable interval (ms) drives a local timer that automatically captures and inspects frames — independent of, and usable alongside, either network trigger mode.
* **Live Preview**: a continuously refreshed camera feed on the Live Capture tab, so operators can frame the PCB correctly before capturing.

`Note:` If you want integrate this applicaiton with PLC or Other Computer, reae [COMMUNICATION_ARCHITECTURE.md](./COMMUNICATION_ARCHITECTURE.md)

### 5. Core Inspection Engine & Performance

* Internally converts every frame to grayscale for fast comparison; the UI defaults to the original color view with a toggle to switch to the Algorithm (Monochrome) view — both views show identical pass/fail overlays and Code Region labels.
* `InspectionEngine` auto-detects CUDA (`cv2.cuda.getCudaEnabledDeviceCount()`) and offloads grayscale conversion to GPU when available, falling back to CPU otherwise.
* Frame normalization (`core/image_utils.py`) transparently handles 4-channel (BGRA/RGBA), single-channel (mono8), 16-bit, and raw Bayer camera outputs before they reach the comparison logic — so any camera/SDK output format is supported.
* Each inspection runs inside a `QRunnable` submitted to `QThreadPool`, using NumPy/OpenCV C-extensions that release the GIL — enabling true multi-core parallel execution without blocking the UI thread.

### 6. Thresholding & Visual Annotation

* **Dual-level thresholds**: an individual similarity percentage per Component, plus a separate Module-level (whole-image) similarity percentage.
* **Visual overlays**: passed components are enclosed in a green box/circle with their name and score; failed components are enclosed in red. Code Regions are always shown in orange with their decoded value.
* An image passes only if the module-level similarity meets its threshold **and** every individual component passes; any single component failure routes the image to the Fail Folder.

### 7. Inspection Logging

* Start/Stop Logging controls on the Live Inspection tab write every inspection event to a timestamped CSV file (`inspection_log_YYYYMMDD_HHMMSS.csv`).
* Each row captures the timestamp, saved filename, module similarity/result, and per-component name/similarity/result.
* The logging output folder is configured on the Output Image Path tab and can be changed at any time while logging is stopped.

### 8. Usability & Branding

* A **splash screen** displays at startup while the application initializes.
* A custom **application icon** is applied at the `QApplication` level, so the main window and all dialogs consistently carry the same branding.
* Edit panels for Components and Code Regions are hidden by default and only appear when a shape is explicitly selected, keeping the training screen uncluttered for non-technical operators.

## Configuration

All default paths and constants live in `config.py`:

| Setting | Purpose |
|---|---|
| `PASS_DIR` / `FAIL_DIR` | Default output folders for passed/failed inspection images |
| `GOLDEN_IMAGE_DIR` | Default folder offered when saving a new Golden Image |
| `LOGGING_DIR` | Default folder for CSV inspection logs |
| `CAMERA_DEVICE_INDEX` | OpenCV camera device index for the development/test camera |
| `TESSERACT_PATH` | Optional path to `tesseract.exe`; blank triggers automatic EasyOCR fallback |
| `ICON_PATH` / `SPLASH_PATH` | Branding assets shown at startup |
| `LIVE_PREVIEW_INTERVAL_MS` | Refresh rate for the Live Capture preview feed |
| `TEMPLATES_DIR` | Folder where Master Template JSON files are stored |
| `MAX_PENDING_LIVE_INSPECTIONS` | Live triggers are skipped while this many inspections are still queued |
| `NETWORK_CONNECT_TIMEOUT_S` | TCP connect timeout for Mode 1 |

All default folders are resolved relative to the project folder, so the app behaves the same whichever directory it is started from.

All of the above (except splash/icon) can also be changed at runtime from the **Output Image Path** tab without editing code, and are held in a shared `AppSettings` object referenced by every tab that needs them.

## Installation

```bash
pip install -r requirements.txt
```

`requirements.txt`:
```
PySide6>=6.6.0
opencv-contrib-python>=4.9.0
numpy>=1.26.0
pyzbar>=0.1.9
pytesseract>=0.3.10
easyocr>=1.7.0
```

Python 3.10 or newer is required. Install only **one** OpenCV wheel (`opencv-contrib-python`). `opencv-python`, `opencv-python-headless` and `opencv-contrib-python` all provide the same `cv2` module and overwrite each other.

**Notes:**
* `opencv-contrib-python` from pip is CPU-only. For true CUDA acceleration, build OpenCV from source with `-D WITH_CUDA=ON`. The engine automatically falls back to CPU if CUDA is unavailable.
* `pyzbar` requires the native `zbar` shared library on the OS (e.g. Visual C++ Redistributable 2013 x64 on Windows, or `libzbar0` on Linux).
* `pytesseract` requires the Tesseract OCR binary installed separately and its path configured in the Output Image Path tab — if skipped, EasyOCR is used automatically with no extra setup.
* EasyOCR downloads its recognition model on first use (one-time internet connection required).

## Running the Application

### With the launcher scripts (recommended)

The scripts create a `.venv` virtual environment on first run, install the dependencies (again only when `requirements.txt` changes), then start the app.

| Platform | Start the app | Run the tests |
|---|---|---|
| Windows | double-click `run.bat`, or `run.bat` / `.\run.ps1` in a terminal | `run_tests.bat` |
| Linux | `./run.sh` | `./run_tests.sh` |
| macOS | `./run.sh`, or double-click `run_mac.command` in Finder | `./run_tests.sh` |

Options (all scripts): `--test` runs the test suite, `--skip-install` skips the dependency check, and `--no-easyocr` skips the large optional EasyOCR/PyTorch download. Set `PYTHON` to choose a specific interpreter (e.g. `PYTHON=python3.12 ./run.sh`).

On macOS install the barcode library with `brew install zbar`; on Linux use `sudo apt install libzbar0`. QR codes are still read without it, through OpenCV.

### Manually

```bash
python main.py
```

This shows the splash screen, then opens the main window with five tabs: Training / Master Registration, Live Inspection, Live Capture, Output Image Path, and Hardware Sync.

## Testing

```bash
pip install -r requirements-dev.txt
QT_QPA_PLATFORM=offscreen python -m pytest tests
```

The suite under `tests/` covers image normalization, template persistence, file naming, the inspection engine, the golden image builder, CSV logging, TCP/UDP triggering over loopback, smoke tests of the Qt widgets, and the AI-assisted setup add-on (MCP protocol, draft/approve, provider adapters with mocks). It needs no camera, network hardware or display.

## Typical Workflow

1. **Output Image Path tab** — set Pass/Fail folders, Golden Image folder, logging folder, and optionally a Tesseract path (or leave blank for EasyOCR).
2. **Training tab** — build a Golden Image from 5+ reference photos (or upload an existing one, or use **Load Existing Template...** to edit a saved one), draw Components with names and thresholds, optionally mark Code Regions for QR/Barcode/OCR, then save the Master Template (choosing where the Golden Image itself is stored).
3. **Hardware Sync tab** — configure Mode 1 or Mode 2 for live production, or use Batch Testing to validate the template offline first. Use the built-in instructions and test-signal buttons to confirm connectivity.
4. **Live Capture tab** — use Live Preview to frame the PCB, then Manual Capture or Auto Capture as needed.
5. **Live Inspection tab** — choose the **Active Template** (the template you saved most recently is selected automatically), review Color/Algorithm views with pass/fail overlays and decoded Code Region values; start logging to record results to CSV.

## AI-Assisted Template Setup (optional)

An AI model can **propose** a Master Template from a photo of a known-good board: component regions, serial-code regions and trial thresholds. The AI connects through the **Model Context Protocol (MCP)**, the standard way LLM apps call local tools. An operator reviews the annotated preview and approves it, and the result is saved as a normal template in `templates/` and `golden_images/`. The AI never publishes templates, drives the camera, starts inspections or touches the PLC.

### 1. Install and generate the MCP configuration

From the project folder, with the virtual environment active (`run.sh` / `run.bat` create `.venv` on first launch):

```bash
pip install -r requirements-mcp.txt
python pcb_setup.py init
```

`init` creates `ai_inbox/` and prints a ready-to-paste entry that uses your real Python executable and the absolute project path:

```json
{
  "mcpServers": {
    "pcb-inspector": {
      "command": "/path/to/PCB_Inspector/.venv/bin/python",
      "args": ["/path/to/PCB_Inspector/pcb_setup.py", "--home", "/path/to/PCB_Inspector", "serve"]
    }
  }
}
```

On Windows the command is `...\.venv\Scripts\python.exe`. Always use the values `init` prints for your machine, not the example above.

### 2. Connect your LLM app (MCP host)

The server talks JSON-RPC over local **stdio**. The LLM app starts it as a child process, and nothing listens on the network. Use a host that supports local stdio MCP servers **and image results**. Merge the `pcb-inspector` entry into the host's existing configuration (don't overwrite other servers), then fully restart the host.

| LLM app | Where to add the server |
|---------|-------------------------|
| **Claude Desktop** | Settings → Developer → Edit Config, which opens `claude_desktop_config.json` (macOS: `~/Library/Application Support/Claude/`, Windows: `%APPDATA%\Claude\`). Paste the entry under `mcpServers`. |
| **Claude Code** | Run the `claude mcp add` command below, then check it with `claude mcp list`. |
| **Gemini CLI** | Add the entry under `mcpServers` in `~/.gemini/settings.json` (or `.gemini/settings.json` in the project), then run `/mcp` to check it. |
| **LM Studio / other MCP hosts** | Paste the entry into the host's `mcpServers` JSON (LM Studio: `mcp.json`). Hosts with a form need `command`, `args` and `env` entered separately. |
| **Ollama** | Ollama is a model runtime, not an MCP host. Run an Ollama model inside an MCP-capable host, or use the direct wizard (step 5). |

Claude Code example:

```bash
claude mcp add pcb-inspector --scope user -- /path/to/.venv/bin/python /path/to/PCB_Inspector/pcb_setup.py --home /path/to/PCB_Inspector serve
```

**Check the connection.** Ask the AI: *"List the tools from pcb-inspector."* It should show `list_boards`, `view_board` and `draft_setup`. If it doesn't:
* Make sure every path in the entry is absolute.
* Run the exact `command` + `args` in a terminal: the server should start and wait for input (Ctrl+C to quit).
* Check the host's MCP log, then restart the host fully.

### 3. Draft a template with the AI

Copy a known-good board photo into `ai_inbox/`, e.g. `good.png`. Use a simple ASCII filename, the fixed camera position, resolution and lighting, and an 8-bit RGB or grayscale PNG/JPEG with no EXIF rotation, ≤ 24 MiB and ≤ 25 MP. Only put authorized photos there: a connected AI can see and retrieve them, and cloud hosts may send them to their provider.

Example request to the AI:

> Use pcb-inspector to view good.png. Ask me to confirm reference quality, product, revision, side, critical parts, exclusions, serial area and limits. Propose regions for the components I identify. Show the draft overlay and summarize any uncertain placements. Do not publish or operate equipment.

| MCP tool | What it does |
|----------|--------------|
| `list_boards` | Lists the photo filenames in `ai_inbox/` |
| `view_board` | Returns the photo and the setup questions the AI must ask you |
| `draft_setup` | Stages an inactive proposal in `ai_drafts/<id>/` and returns an annotated preview |

There is deliberately **no publish tool**. Only the operator can publish.

### 4. Review and approve

Open `ai_drafts/DRAFT_ID/preview.png` at full resolution. **Cyan** boxes are components and **orange** boxes are serial-code regions. If something is wrong, ask the AI for a new draft, or edit `proposal.json` (boxes are `[left, top, right, bottom]` in 0–1000 units per axis). The preview is regenerated at approval.

```bash
python pcb_setup.py approve DRAFT_ID
```

Type the template name to confirm. Publishing never overwrites existing files, so use unique, revisioned names such as `CTRL_R2_TOP`. Then select the template in **Live Inspection → Active Template**. **Stop live triggers first:** the app auto-selects the newest template.

### 5. Optional: direct provider wizard (no MCP host)

Without an MCP host, the wizard calls a vision model directly:

```bash
python pcb_setup.py wizard good.png --provider ollama --model gemma3:4b
python pcb_setup.py wizard good.png --provider claude|gemini|openai|compatible --model MODEL_ID
```

| Provider | Environment variable |
|----------|---------------------|
| `ollama` | none (local, `127.0.0.1:11434`) |
| `claude` | `ANTHROPIC_API_KEY` |
| `gemini` | `GEMINI_API_KEY` |
| `openai` | `OPENAI_API_KEY` |
| `compatible` (LM Studio, custom servers) | `PCB_VISION_URL` (full `chat/completions` URL), optional `PCB_VISION_KEY` |

Keys come from the environment only. None are stored in source. Nothing is sent until you type `SEND`. For confidential boards, prefer a local model (Ollama, LM Studio) over cloud providers.

**Before production:** validate every AI-drafted template with Batch Testing on independent labelled pass/fail images and real camera captures. A single photo can't establish production thresholds. `ai_inbox/` and `ai_drafts/` are git-ignored and hold full-size board photos, so treat them as sensitive. The add-on's tests run with the rest of the suite (`tests/test_pcb_setup.py`).

## Troubleshooting Notes

* **`pyzbar` DLL errors on Windows** — usually resolved by installing the Visual C++ Redistributable 2013 (x64), or by using a Python 3.11/3.12 virtual environment instead of very new Python releases.
* **OCR not reading text** — verify the Tesseract path in the Output Image Path tab is a valid file; if left blank or invalid, EasyOCR is used automatically (no separate installation needed).
* **4-channel or unusual camera output** — handled transparently by `core/image_utils.py`; if a camera streams raw Bayer data, use `bayer_to_bgr()` explicitly in that camera's `CameraInterface` implementation with the correct Bayer pattern from its datasheet.
* **No response from Mode 1/2** — confirm the target device is reachable on the network, the correct protocol (TCP requires an already-running listener on the other end) is selected, and no firewall is blocking the configured port. Use the built-in test-trigger and simulated-signal buttons to isolate whether the issue is app-side or hardware-side.


