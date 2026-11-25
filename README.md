# Opsis Pipeline Demo

## Overview

Opsis is a non-destructive image-editing pipeline written in Rust. The original
image is never modified; edits are stored in `EditState` and reapplied when
rendering previews or exporting full-resolution copies.

## Features

- Read and export JPG and PNG images.
- Crop (pixel or normalized), rotate, and adjust exposure, contrast, brightness,
  saturation, vibrance, color temperature, and tint.
- Draw freehand strokes and composite RGBA stickers.
- Extract object stickers from a clicked point using YOLO segmentation
  (`models/yolo11n-seg.onnx`) with a region-growing fallback.
- Create scaled preview buffers (e.g., 1080px max edge) for real-time editing.
- Save and load edit state as JSON, and export full-resolution copies without
  overwriting the original file.
- Built-in presets: `natural_clean`, `vivid_landscape`, `warm_sunlight`,
  `soft_pastel`, `vintage_90s`, `cinematic_cool`, `cyber_street`, `dark_moody`,
  `classic_bw`, `noir_dramatic`, `sepia`, `vintage`, and `monochrome`
  (`mono`/`bw`).
- Parallel pixel processing with `rayon`.

## Description on how to implement the code into the main framework

This crate is designed to drop into a **Tauri 2 + Vue** desktop application.

### 1. Add the crate dependency (`src-tauri/Cargo.toml`)

Point your Tauri backend at this crate with the `tauri-ipc` feature enabled so
the IPC commands in [src/commands.rs](src/commands.rs) are compiled:

```toml
[dependencies]
opsis_pipeline_demo = { path = "../Opsis-gallery", features = ["tauri-ipc"] }
```

### 2. Register state and IPC handlers (`src-tauri/src/lib.rs` or `main.rs`)

Manage `AppState` and expose the six commands from
`opsis_pipeline_demo::commands::tauri_bindings`:

```rust
use std::sync::Mutex;
use opsis_pipeline_demo::commands::tauri_bindings::{
    self, AppState,
};

pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            editor: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            tauri_bindings::init_editor,
            tauri_bindings::render_live_preview,
            tauri_bindings::extract_sticker,
            tauri_bindings::save_sticker,
            tauri_bindings::copy_sticker_to_clipboard,
            tauri_bindings::close_editor,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

What each command does:

- `init_editor(path)` — loads the master image into an [`EditorSession`](src/session.rs), builds a 1080px proxy buffer, and returns `(width, height)`.
- `render_live_preview(edit_state)` — runs `PipelineEngine::render` on the proxy buffer and returns `{ width, height, rgba }`.
- `extract_sticker(seed_u, seed_v)` — runs cached YOLO segmentation (or region-grow fallback) at normalized coordinates `[0.0, 1.0]` and returns bounds + RGBA cutout bytes.
- `save_sticker(image, width, height)` — writes an extracted sticker PNG to `./stickers/sticker-<uuid>.png`.
- `copy_sticker_to_clipboard(image, width, height)` — copies the RGBA sticker to the system clipboard via `arboard`.
- `close_editor()` — drops the active `EditorSession` from `AppState`.

### 3. Provide the ONNX segmentation model

`find_yolo_model()` in [src/sticker_extractor.rs](src/sticker_extractor.rs)
looks for the model in this order:

1. `models/yolo11n-seg.onnx`
2. `models/yolo11n-seg-int8.onnx`
3. `../models/yolo11n-seg.onnx`
4. `<CARGO_MANIFEST_DIR>/models/yolo11n-seg.onnx`

Ensure `models/yolo11n-seg.onnx` is available at one of those paths (or bundled
with your Tauri app). If no model is found, sticker extraction automatically
falls back to `extract_fallback_region_grow`.

### 4. Wire up the Vue frontend

Copy or adapt [frontend/EditorCanvas.vue](frontend/EditorCanvas.vue) into your
Vue app's components directory. It expects `@tauri-apps/api/core` (`invoke`) and
demonstrates:

- Opening an image with `init_editor` and debounced `render_live_preview` updates
  drawn onto a `<canvas>` via `ImageData`.
- Click-to-extract stickers via `extract_sticker` using normalized canvas
  coordinates (`seedU`, `seedV`).
- Sticker preview, `save_sticker`, and `copy_sticker_to_clipboard`.

### 5. Hook up full-resolution export & persistence

For Save, Save as Copy, and Revert actions in your main backend, use:

- [`EditorSession::export_master(&state)`](src/session.rs) to re-open the
  original file and render `EditState` at full resolution.
- [`ImageLifecycleManager`](src/lifecycle.rs) (`handle_save`, `load_state`,
  `handle_save_as_copy`, `handle_revert`) to persist `EditState` JSON + 1080p
  previews in `app_cache/`, export UUID-named JPGs, and notify an
  `mpsc::Sender<String>` channel for downstream AI indexing.

## Quick start (standalone CLI & live demo)

- **CLI**: `cargo run --release -- --input photo.jpg --output edited.jpg --exposure 0.3` (run `cargo run -- --help` for all flags).
- **Default demo**: `cargo run --release` (runs `run_demo` in [src/main.rs](src/main.rs)).
- **Interactive `egui` slider & sticker demo**: `cargo run --release --example live_sliders -- <image_path>`.
- **Feature check for Tauri IPC**: `cargo check --features tauri-ipc`.

## Pipeline order

When rendering, `PipelineEngine::render` applies steps in this order:

1. Crop (`normalized_crop` or pixel `crop`) if configured.
2. Rotate around the image center.
3. Adjust exposure, temperature, tint, brightness, contrast, saturation, and vibrance.
4. Draw freehand strokes.
5. Composite stickers.

## Repository layout

| Path | Purpose |
| --- | --- |
| [src/lib.rs](src/lib.rs) | Crate root and unit test suite |
| [src/main.rs](src/main.rs) | CLI entry point and default demo workflow |
| [src/cli.rs](src/cli.rs) | Parse command-line arguments |
| [src/engine.rs](src/engine.rs) | Crop, rotate, adjust color, and render images |
| [src/state.rs](src/state.rs) | Define edit state, presets, strokes, and stickers |
| [src/lifecycle.rs](src/lifecycle.rs) | Save, load, export copies, and revert state |
| [src/session.rs](src/session.rs) | Manage proxy editor sessions and master exports |
| [src/sticker_extractor.rs](src/sticker_extractor.rs) | YOLO segmentation and region-grow sticker extraction |
| [src/commands.rs](src/commands.rs) | Optional Tauri IPC command bindings (`tauri-ipc` feature) |
| [examples/live_sliders.rs](examples/live_sliders.rs) | Interactive `eframe`/`egui` live preview & sticker demo |
| [frontend/EditorCanvas.vue](frontend/EditorCanvas.vue) | Reference Vue canvas component for Tauri integration |
| [models/yolo11n-seg.onnx](models/yolo11n-seg.onnx) | ONNX segmentation model used for sticker extraction |
| [Cargo.toml](Cargo.toml) | Package and dependencies |

## Generated directories

The following paths are created when running the demo, live editor, or tests and
are ignored via `.gitignore`:

- `app_cache/`: session JSON files and previews.
- `gallery_output/`: exported image copies.
- `stickers/`: saved PNG stickers from the live editor or Tauri commands.
- `target/`: Cargo build and test output.
- `cli_output.jpg`: the CLI's default output.

## Testing

```bash
cargo test
```
