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

## Description on how to use the code

### Prerequisites

Install [Rust and Cargo](https://rustup.rs/). On first build, `ort` will
download ONNX Runtime binaries automatically (configured via `ort` features in
`Cargo.toml`).

### 1. Command-line interface (CLI)

Pass `--input` (or `-i`) and any combination of edit flags:

```bash
cargo run --release -- --input photo.jpg --output edited.jpg \
  --rotate 15 --exposure 0.3 --contrast 1.2 --saturation 1.4
```

Run `cargo run -- --help` to list all options. Key flags:

- `-i, --input <path>`: input image (also accepted as a positional argument).
- `-o, --output <path>`: output image path (defaults to `cli_output.jpg`).
- `--preview <pixels>`: resize the input so its longest edge is at most `<pixels>` before rendering.
- `--preset <name>`: apply a built-in color preset.
- `--crop x,y,w,h`: crop to a pixel rectangle.
- `--rotate <degrees>`: rotate around the image center.
- `--exposure <value>`: exposure in EV (`-3` to `3`).
- `--contrast <value>`: contrast multiplier (`0.1` to `2`, default `1`).
- `--brightness <value>`: brightness offset (`-0.5` to `0.5`).
- `--saturation <value>`: saturation multiplier (`0` to `2`, default `1`).
- `--vibrance <value>`: vibrance (`-1` to `1`).
- `--temperature <kelvin>`: color temperature (`2000` to `12000`, default `6500`).
- `--tint <value>`: green/magenta tint (`-1` to `1`, default `0`).
- `--stroke x,y:x,y`: add a red freehand stroke.
- `--sticker x,y,w,h,r,g,b,a`: add a colored RGBA rectangle sticker.
- `--session <id>`: load saved edit state from `app_cache/<id>.json`.
- `--save-session <id>`: save edit state and a 1080p preview to `app_cache/`.

If you run `cargo run --release` with no arguments, it runs the built-in demo
workflow (`run_demo` in [src/main.rs](src/main.rs)), which exercises preview
rendering, session saving, full-resolution copy export, and revert.

### 2. Interactive live preview & sticker extractor (`egui`)

Run the `live_sliders` example to open a desktop window with real-time sliders,
preset buttons, and click-to-extract sticker testing:

```bash
cargo run --release --example live_sliders -- path/to/photo.jpg
```

If no path is passed (or the file cannot be opened), it falls back to
`cli_output.jpg` or generates a synthetic 1920x1080 test image. Extracted
stickers can be copied to the clipboard or saved as PNGs into `./stickers/`.

### 3. Using as a Rust library

The core types are exposed from [src/lib.rs](src/lib.rs):

- **Direct rendering**: build an [`EditState`](src/state.rs) and call
  [`PipelineEngine::render(&image, &state)`](src/engine.rs).
- **Interactive proxy session**: create an [`EditorSession::new(path)`](src/session.rs)
  to keep a 1080p proxy buffer in memory for fast `render_preview(&state)` calls,
  `extract_sticker(seed_u, seed_v)` queries, and full-resolution
  `export_master(&state)`.
- **Persistence & export**: use [`ImageLifecycleManager`](src/lifecycle.rs)
  (`handle_save`, `load_state`, `handle_save_as_copy`, `handle_revert`) to
  manage JSON state files, cached previews, and UUID-named exports.

### 4. Tauri IPC & Vue frontend

Optional Tauri command bindings (`init_editor`, `render_live_preview`,
`extract_sticker`, `save_sticker`, `copy_sticker_to_clipboard`, `close_editor`)
live in [src/commands.rs](src/commands.rs) behind the `tauri-ipc` Cargo feature:

```bash
cargo check --features tauri-ipc
```

A matching reference Vue component is provided in
[frontend/EditorCanvas.vue](frontend/EditorCanvas.vue).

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

Run the unit test suite (covers rendering, color precision, cropping, rotation,
presets, strokes, lifecycle persistence, and sticker extraction):

```bash
cargo test
```
