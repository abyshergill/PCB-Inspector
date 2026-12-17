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
- [AI-assisted template setup](#ai-assisted-template-setup-optional)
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
examples/pcb_mcp.rs   native MCP server for AI-assisted setup
pcb_tools.json        MCP tool schemas
pcb_setup.py, pcb_vision.py   optional Python vision wizard
```

## Development

```bash
cargo test            # unit and integration tests, including loopback network tests
cargo test --example pcb_mcp   # AI-assisted setup (MCP server) tests
cargo build --release
```

The inspection core (engine, naming, logging, templates, networking) is a library crate with no GUI dependency, so it is straightforward to reuse or test on its own.

## AI-assisted template setup (optional)

An AI model can **propose** a Master Template from a photo of a known-good board: component regions, serial-code regions and trial thresholds. The AI connects through the **Model Context Protocol (MCP)**, the standard way LLM apps call local tools. An operator reviews the annotated preview and approves it, and the result is saved as a normal template in `templates/` and `golden_images/`. The AI never publishes templates, drives the camera, starts inspections or touches the PLC.

### 1. Build and generate the MCP configuration

The MCP server is native Rust, so the MCP mode needs no Python:

```bash
cargo test --example pcb_mcp
cargo build --release --example pcb_mcp
./target/release/examples/pcb_mcp init        # Windows: target\release\examples\pcb_mcp.exe init
```

Run `init` with the same `PCB_INSPECTOR_HOME` (or working directory) as the desktop app. It creates `ai_inbox/` and prints a ready-to-paste entry with the absolute binary path:

```json
{
  "mcpServers": {
    "pcb-inspector": {
      "command": "/path/to/pcb_inspector/target/release/examples/pcb_mcp",
      "args": ["serve"],
      "env": { "PCB_INSPECTOR_HOME": "/path/to/station" }
    }
  }
}
```

Always use the values `init` prints for your machine, not the example above.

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
claude mcp add pcb-inspector --scope user -e PCB_INSPECTOR_HOME=/path/to/station -- /path/to/pcb_inspector/target/release/examples/pcb_mcp serve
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
./target/release/examples/pcb_mcp approve DRAFT_ID    # or: python pcb_setup.py approve DRAFT_ID
```

Type the template name to confirm. Publishing never overwrites existing files, so use unique, revisioned names such as `CTRL_R2_TOP`. Then select the template in the **Inspection** tab. **Stop live triggers first:** the app auto-selects the newest template.

### 5. Optional: direct provider wizard (no MCP host)

Without an MCP host, the optional Python wizard calls a vision model directly (Python 3.10+, `pip install -r requirements-mcp.txt`; it honours `PCB_INSPECTOR_HOME`, or pass `--home PATH` before `wizard`):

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

**Before production:** validate every AI-drafted template with Batch Testing on independent labelled pass/fail images and real camera captures. A single photo can't establish production thresholds. `ai_inbox/` and `ai_drafts/` are git-ignored and hold full-size board photos, so treat them as sensitive. Tests: `cargo test --example pcb_mcp` (server) and `python -m pytest test_pcb_setup.py` (Python wizard).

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
