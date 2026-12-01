use eframe::egui;
use image::{ImageBuffer, Rgba, RgbaImage};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

use opsis_pipeline_demo::engine::PipelineEngine;
use opsis_pipeline_demo::state::{EditState, FreehandStroke, Sticker};
use opsis_pipeline_demo::sticker_extractor::{
    extract_fallback_region_grow, EdgeSamCache, ExtractedSticker, YoloDetectionCache,
};

use arboard::{Clipboard, ImageData};
use std::borrow::Cow;
use std::sync::OnceLock;

fn copy_rgba_to_clipboard(img: &RgbaImage) -> Result<(), arboard::Error> {
    let mut cb = Clipboard::new()?;
    cb.set_image(ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: Cow::Borrowed(img.as_raw()),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolMode {
    ExtractSticker,
    DrawStroke,
    PlaceSticker,
}

struct ActiveOverlay {
    bounds_norm: (f32, f32, f32, f32),
    texture: egui::TextureHandle,
}

struct StickerAsset {
    label: String,
    image: RgbaImage,
}

struct LiveBenchApp {
    proxy_source: RgbaImage,
    rendered_size: (u32, u32),
    edgesam_cache: OnceLock<Option<EdgeSamCache>>,
    yolo_cache: OnceLock<Option<YoloDetectionCache>>,
    state: EditState,
    texture: Option<egui::TextureHandle>,
    last_render_time: Duration,
    needs_recompute: bool,
    temperature_control: f32,
    extraction_status: Option<String>,

    // Active canvas interaction mode
    tool_mode: ToolMode,

    // Freehand drawing state
    brush_color: [u8; 4],
    brush_thickness: u32,
    is_drawing: bool,

    // Sticker extraction state
    is_holding_sticker: bool,
    active_overlay: Option<ActiveOverlay>,
    extracted_sticker: Option<ExtractedSticker>,
    sticker_preview_texture: Option<egui::TextureHandle>,
    yolo_preview_texture: Option<egui::TextureHandle>,
    sam_extract_ms: Option<f64>,
    yolo_extract_ms: Option<f64>,
    yolo_empty_msg: &'static str,

    // Sticker placement state
    active_place_sticker: Option<StickerAsset>,
    place_preview_texture: Option<egui::TextureHandle>,
    sticker_scale: f32,
    dragging_sticker_idx: Option<usize>,
    saved_sticker_paths: Vec<PathBuf>,
}

impl LiveBenchApp {
    fn new(image_path: &str) -> Self {
        let proxy_source = if let Ok(img) = image::open(image_path) {
            PipelineEngine::create_preview_buffer(&img.to_rgba8(), 1080)
        } else {
            println!(
                "No valid image found at '{}'. Generating synthetic 1920x1080 gradient test buffer...",
                image_path
            );
            ImageBuffer::from_fn(1920, 1080, |x, y| {
                let r = ((x as f32 / 1920.0) * 255.0) as u8;
                let g = ((y as f32 / 1080.0) * 255.0) as u8;
                let b = (((x + y) as f32 / 3000.0) * 255.0) as u8;
                Rgba([r, g, b, 255])
            })
        };

        let rendered_size = proxy_source.dimensions();
        let saved_sticker_paths = Self::scan_saved_stickers();

        Self {
            proxy_source,
            rendered_size,
            edgesam_cache: OnceLock::new(),
            yolo_cache: OnceLock::new(),
            state: EditState::default(),
            texture: None,
            last_render_time: Duration::ZERO,
            needs_recompute: true,
            temperature_control: 0.0,
            extraction_status: None,
            tool_mode: ToolMode::ExtractSticker,
            brush_color: [255, 64, 64, 255],
            brush_thickness: 8,
            is_drawing: false,
            is_holding_sticker: false,
            active_overlay: None,
            extracted_sticker: None,
            sticker_preview_texture: None,
            yolo_preview_texture: None,
            sam_extract_ms: None,
            yolo_extract_ms: None,
            yolo_empty_msg: "No YOLO cutout",
            active_place_sticker: None,
            place_preview_texture: None,
            sticker_scale: 1.0,
            dragging_sticker_idx: None,
            saved_sticker_paths,
        }
    }

    fn scan_saved_stickers() -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Ok(entries) = fs::read_dir("./stickers") {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png"))
                    .unwrap_or(false)
                {
                    paths.push(path);
                }
            }
        }
        paths.sort();
        paths
    }

    fn set_place_sticker(&mut self, ctx: &egui::Context, label: String, image: RgbaImage) {
        let size = [image.width() as usize, image.height() as usize];
        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        match &mut self.place_preview_texture {
            Some(tex) => tex.set(color_img, egui::TextureOptions::LINEAR),
            None => {
                self.place_preview_texture = Some(ctx.load_texture(
                    "place_sticker_preview_tex",
                    color_img,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        self.active_place_sticker = Some(StickerAsset { label, image });
    }

    fn pointer_to_image_coords(
        &self,
        pointer: egui::Pos2,
        image_rect: egui::Rect,
    ) -> (i32, i32) {
        let u = ((pointer.x - image_rect.left()) / image_rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pointer.y - image_rect.top()) / image_rect.height().max(1.0)).clamp(0.0, 1.0);
        let (rw, rh) = self.rendered_size;
        let ix = (u * (rw.saturating_sub(1)) as f32).round() as i32;
        let iy = (v * (rh.saturating_sub(1)) as f32).round() as i32;
        (ix, iy)
    }

    fn sticker_scaled_dims(&self, image: &RgbaImage) -> (u32, u32) {
        let w = (image.width() as f32 * self.sticker_scale).round().max(4.0) as u32;
        let h = (image.height() as f32 * self.sticker_scale).round().max(4.0) as u32;
        (w, h)
    }

    /// Creates a copy of the sticker with a crisp white silhouette border for the hold overlay
    fn build_outlined_overlay(sticker: &RgbaImage, border_px: i32) -> RgbaImage {
        let (w, h) = sticker.dimensions();
        let pad = border_px.max(1) as u32;
        let out_w = w + pad * 2;
        let out_h = h + pad * 2;
        let mut out = RgbaImage::from_pixel(out_w, out_h, Rgba([0, 0, 0, 0]));

        // Pass 1: Draw white border around any opaque sticker pixel
        for y in 0..h {
            for x in 0..w {
                if sticker.get_pixel(x, y)[3] > 32 {
                    for dy in -border_px..=border_px {
                        for dx in -border_px..=border_px {
                            if dx * dx + dy * dy <= border_px * border_px {
                                let ox = (x + pad) as i32 + dx;
                                let oy = (y + pad) as i32 + dy;
                                if ox >= 0 && ox < out_w as i32 && oy >= 0 && oy < out_h as i32 {
                                    out.put_pixel(ox as u32, oy as u32, Rgba([255, 255, 255, 255]));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: Composite original sticker pixels on top
        for y in 0..h {
            for x in 0..w {
                let p = *sticker.get_pixel(x, y);
                if p[3] > 32 {
                    out.put_pixel(x + pad, y + pad, p);
                }
            }
        }

        out
    }
}

impl eframe::App for LiveBenchApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::SidePanel::left("controls_panel")
            .min_width(420.0)
            .max_width(480.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Module 3 Live Bench");
                    ui.separator();

                    // Live Telemetry Readout
                    let ms = self.last_render_time.as_secs_f64() * 1000.0;
                    let fps = if ms > 0.0 { 1000.0 / ms } else { 0.0 };
                    ui.label(format!("Render Time: {:.2} ms ({:.0} FPS)", ms, fps));

                    let budget_ratio = (ms / 16.66) as f32;
                    ui.add(
                        egui::ProgressBar::new(budget_ratio.clamp(0.0, 1.0)).text(format!(
                            "{:.0}% of 16.6ms (60 FPS) budget",
                            budget_ratio * 100.0
                        )),
                    );
                    ui.separator();

                    // Sliders
                    let mut changed = false;

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.state.exposure, -3.0..=3.0)
                                .text("Exposure (EV)"),
                        )
                        .changed();

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.state.brightness, -0.5..=0.5)
                                .text("Brightness"),
                        )
                        .changed();

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.state.contrast, 0.0..=2.0).text("Contrast"),
                        )
                        .changed();

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.state.saturation, 0.0..=2.0)
                                .text("Saturation"),
                        )
                        .changed();

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.state.vibrance, -1.0..=1.0)
                                .text("Vibrance"),
                        )
                        .changed();

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.temperature_control, -1.0..=1.0)
                                .text("Temperature")
                                .step_by(0.01)
                                .fixed_decimals(2),
                        )
                        .changed();
                    if changed {
                        self.state.temperature = if self.temperature_control < 0.0 {
                            6500.0 + self.temperature_control * 4500.0
                        } else {
                            6500.0 + self.temperature_control * 5500.0
                        };
                    }

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.state.tint, -1.0..=1.0).text("Tint"),
                        )
                        .changed();

                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.state.rotation_degrees, -180.0..=180.0)
                                .text("Rotation (°)"),
                        )
                        .changed();

                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Revert (ED-05)").clicked() {
                            self.state = EditState::default();
                            self.temperature_control = 0.0;
                            self.extraction_status = None;
                            self.active_overlay = None;
                            self.extracted_sticker = None;
                            self.sticker_preview_texture = None;
                            self.yolo_preview_texture = None;
                            self.sam_extract_ms = None;
                            self.yolo_extract_ms = None;
                            self.is_drawing = false;
                            self.dragging_sticker_idx = None;
                            changed = true;
                        }

                        if ui.button("Copy Edited Image").clicked() {
                            let rendered = PipelineEngine::render(&self.proxy_source, &self.state);
                            match copy_rgba_to_clipboard(&rendered) {
                                Ok(_) => {
                                    self.extraction_status =
                                        Some("Copied edited image to clipboard.".to_string());
                                }
                                Err(e) => {
                                    self.extraction_status =
                                        Some(format!("Clipboard copy failed: {}", e));
                                }
                            }
                        }
                    });

                    ui.separator();
                    ui.heading("Canvas Tool");
                    ui.horizontal(|ui| {
                        ui.selectable_value(
                            &mut self.tool_mode,
                            ToolMode::ExtractSticker,
                            "Extract",
                        );
                        ui.selectable_value(
                            &mut self.tool_mode,
                            ToolMode::DrawStroke,
                            "Draw",
                        );
                        ui.selectable_value(
                            &mut self.tool_mode,
                            ToolMode::PlaceSticker,
                            "Place Sticker",
                        );
                    });

                    ui.separator();
                    match self.tool_mode {
                        ToolMode::ExtractSticker => {
                            ui.heading("Sticker Extractor");
                            ui.label("Press and hold on the image to compare SAM vs YOLO.");

                            ui.columns(2, |cols| {
                                let render_preview_box =
                                    |ui: &mut egui::Ui,
                                     title: &str,
                                     ms_opt: Option<f64>,
                                     tex_opt: &Option<egui::TextureHandle>,
                                     empty_text: &str| {
                                        let header = match ms_opt {
                                            Some(ms) => format!("{title} ({ms:.1} ms)"),
                                            None => title.to_string(),
                                        };
                                        ui.strong(header);
                                        egui::Frame::group(ui.style())
                                            .fill(egui::Color32::from_gray(24))
                                            .stroke(egui::Stroke::new(
                                                1.0_f32,
                                                egui::Color32::from_gray(70),
                                            ))
                                            .inner_margin(8.0)
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                ui.set_min_height(150.0);

                                                if let Some(preview_tex) = tex_opt {
                                                    ui.centered_and_justified(|ui| {
                                                        ui.add(
                                                            egui::Image::new(preview_tex)
                                                                .max_size(egui::vec2(180.0, 150.0))
                                                                .shrink_to_fit(),
                                                        );
                                                    });
                                                } else {
                                                    ui.centered_and_justified(|ui| {
                                                        ui.weak(empty_text);
                                                    });
                                                }
                                            });
                                    };

                                render_preview_box(
                                    &mut cols[0],
                                    "SAM (EdgeSAM)",
                                    self.sam_extract_ms,
                                    &self.sticker_preview_texture,
                                    "No SAM cutout",
                                );
                                render_preview_box(
                                    &mut cols[1],
                                    "YOLO (11n-seg)",
                                    self.yolo_extract_ms,
                                    &self.yolo_preview_texture,
                                    self.yolo_empty_msg,
                                );
                            });

                            if let Some(sticker) = self.extracted_sticker.clone() {
                                if ui.button("Place on Canvas ->").clicked() {
                                    self.set_place_sticker(
                                        ctx,
                                        "Extracted cutout".to_string(),
                                        sticker.image.clone(),
                                    );
                                    self.tool_mode = ToolMode::PlaceSticker;
                                    self.extraction_status = Some(
                                        "Click or drag on the image to place sticker.".to_string(),
                                    );
                                }

                                if ui.button("Save PNG to ./stickers").clicked() {
                                    if fs::create_dir_all("./stickers").is_ok() {
                                        let path =
                                            format!("./stickers/sticker-{}.png", Uuid::new_v4());
                                        match sticker.image.save(&path) {
                                            Ok(_) => {
                                                self.saved_sticker_paths =
                                                    Self::scan_saved_stickers();
                                                self.extraction_status =
                                                    Some(format!("Saved: {}", path));
                                            }
                                            Err(e) => {
                                                self.extraction_status =
                                                    Some(format!("Save failed: {}", e));
                                            }
                                        }
                                    }
                                }

                                if ui.button("Copy image to Windows clipboard").clicked() {
                                    match copy_rgba_to_clipboard(&sticker.image) {
                                        Ok(_) => {
                                            self.extraction_status =
                                                Some("Copied sticker to clipboard.".to_string());
                                        }
                                        Err(e) => {
                                            self.extraction_status =
                                                Some(format!("Clipboard copy failed: {}", e));
                                        }
                                    }
                                }
                            }
                        }
                        ToolMode::DrawStroke => {
                            ui.heading("Freehand Draw");
                            ui.label("Click and drag on the image to draw strokes.");

                            ui.horizontal(|ui| {
                                ui.label("Color:");
                                ui.color_edit_button_srgba_unmultiplied(&mut self.brush_color);
                            });

                            ui.horizontal(|ui| {
                                let swatches: &[([u8; 4], &str)] = &[
                                    ([255, 64, 64, 255], "Red"),
                                    ([255, 210, 48, 255], "Yellow"),
                                    ([64, 210, 110, 255], "Green"),
                                    ([56, 176, 255, 255], "Blue"),
                                    ([255, 255, 255, 255], "White"),
                                    ([20, 20, 20, 255], "Black"),
                                ];
                                for &(rgba, name) in swatches {
                                    let color = egui::Color32::from_rgba_unmultiplied(
                                        rgba[0], rgba[1], rgba[2], rgba[3],
                                    );
                                    let btn = egui::Button::new("").fill(color).min_size(egui::vec2(20.0, 20.0));
                                    if ui.add(btn).on_hover_text(name).clicked() {
                                        self.brush_color = rgba;
                                    }
                                }
                            });

                            ui.add(
                                egui::Slider::new(&mut self.brush_thickness, 2..=48)
                                    .text("Thickness (px)"),
                            );

                            ui.label(format!("Strokes: {}", self.state.strokes.len()));
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.state.strokes.is_empty(),
                                        egui::Button::new("Undo Stroke"),
                                    )
                                    .clicked()
                                {
                                    self.state.strokes.pop();
                                    changed = true;
                                }
                                if ui
                                    .add_enabled(
                                        !self.state.strokes.is_empty(),
                                        egui::Button::new("Clear Strokes"),
                                    )
                                    .clicked()
                                {
                                    self.state.strokes.clear();
                                    changed = true;
                                }
                            });
                        }
                        ToolMode::PlaceSticker => {
                            ui.heading("Place Sticker");
                            ui.label("Click (or click & drag) on the image to place a sticker.");

                            egui::Frame::group(ui.style())
                                .fill(egui::Color32::from_gray(24))
                                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_gray(70)))
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.set_min_height(120.0);

                                    if let Some(preview_tex) = &self.place_preview_texture {
                                        ui.centered_and_justified(|ui| {
                                            ui.add(
                                                egui::Image::new(preview_tex)
                                                    .max_size(egui::vec2(220.0, 130.0))
                                                    .shrink_to_fit(),
                                            );
                                        });
                                    } else {
                                        ui.centered_and_justified(|ui| {
                                            ui.weak(
                                                "No sticker selected.\nExtract one or load from ./stickers.",
                                            );
                                        });
                                    }
                                });

                            if let Some(asset) = &self.active_place_sticker {
                                ui.label(format!("Active: {}", asset.label));
                            } else if ui.button("Go to Extract Sticker").clicked() {
                                self.tool_mode = ToolMode::ExtractSticker;
                            }

                            ui.add(
                                egui::Slider::new(&mut self.sticker_scale, 0.1..=3.0)
                                    .text("Scale")
                                    .fixed_decimals(2),
                            );

                            ui.label(format!("Placed stickers: {}", self.state.stickers.len()));
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.state.stickers.is_empty(),
                                        egui::Button::new("Undo Sticker"),
                                    )
                                    .clicked()
                                {
                                    self.state.stickers.pop();
                                    changed = true;
                                }
                                if ui
                                    .add_enabled(
                                        !self.state.stickers.is_empty(),
                                        egui::Button::new("Clear Stickers"),
                                    )
                                    .clicked()
                                {
                                    self.state.stickers.clear();
                                    changed = true;
                                }
                            });

                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label("Saved in ./stickers:");
                                if ui.button("Refresh").clicked() {
                                    self.saved_sticker_paths = Self::scan_saved_stickers();
                                }
                            });

                            if self.saved_sticker_paths.is_empty() {
                                ui.weak("No PNGs in ./stickers yet.");
                            } else {
                                let mut path_to_load: Option<PathBuf> = None;
                                for path in &self.saved_sticker_paths {
                                    let file_name = path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("sticker.png");
                                    if ui.button(file_name).clicked() {
                                        path_to_load = Some(path.clone());
                                    }
                                }
                                if let Some(path) = path_to_load {
                                    match image::open(&path) {
                                        Ok(img) => {
                                            let label = path
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or("sticker.png")
                                                .to_string();
                                            self.set_place_sticker(ctx, label.clone(), img.to_rgba8());
                                            self.extraction_status =
                                                Some(format!("Loaded sticker: {}", label));
                                        }
                                        Err(e) => {
                                            self.extraction_status =
                                                Some(format!("Failed to load sticker: {}", e));
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if let Some(status) = &self.extraction_status {
                        ui.separator();
                        ui.label(status);
                    }

                    if changed {
                        self.needs_recompute = true;
                    }
                });
            });

        // Re-run Rayon pipeline ONLY when sliders/state change
        if self.needs_recompute {
            let start = Instant::now();
            let rendered = PipelineEngine::render(&self.proxy_source, &self.state);
            self.last_render_time = start.elapsed();
            self.rendered_size = rendered.dimensions();

            let size = [rendered.width() as usize, rendered.height() as usize];
            let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rendered.as_raw());

            match &mut self.texture {
                Some(tex) => tex.set(color_image, egui::TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture(
                        "preview_tex",
                        color_image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            self.needs_recompute = false;
        }

        // Main viewport displaying the rendered image
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(tex) = &self.texture {
                let response = ui.add(
                    egui::Image::new(tex)
                        .shrink_to_fit()
                        .sense(egui::Sense::click_and_drag()),
                );

                let is_pressed_on_image = response.is_pointer_button_down_on();
                let primary_down = ctx.input(|i| i.pointer.primary_down());

                // Reset inactive interaction states when switching tools
                if self.tool_mode != ToolMode::ExtractSticker {
                    self.is_holding_sticker = false;
                    self.active_overlay = None;
                }
                if self.tool_mode != ToolMode::DrawStroke {
                    self.is_drawing = false;
                }
                if self.tool_mode != ToolMode::PlaceSticker {
                    self.dragging_sticker_idx = None;
                }

                match self.tool_mode {
                    ToolMode::ExtractSticker => {
                        if is_pressed_on_image && !self.is_holding_sticker {
                            // Pointer just pressed down: extract once and show overlay + left preview
                            self.is_holding_sticker = true;

                            if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                                let u = ((pointer.x - response.rect.left())
                                    / response.rect.width())
                                .clamp(0.0, 1.0);
                                let v = ((pointer.y - response.rect.top())
                                    / response.rect.height())
                                .clamp(0.0, 1.0);

                                let sam_start = Instant::now();
                                let sam_cache = self
                                    .edgesam_cache
                                    .get_or_init(|| EdgeSamCache::build(&self.proxy_source));
                                let sam_opt = match sam_cache {
                                    Some(edgesam) => edgesam.extract_at(&self.proxy_source, u, v),
                                    None => extract_fallback_region_grow(
                                        &self.proxy_source,
                                        u,
                                        v,
                                        40,
                                        70,
                                    ),
                                };
                                self.sam_extract_ms =
                                    Some(sam_start.elapsed().as_secs_f64() * 1000.0);

                                let yolo_start = Instant::now();
                                let yolo_cache = self
                                    .yolo_cache
                                    .get_or_init(|| YoloDetectionCache::build(&self.proxy_source));
                                let yolo_opt = match yolo_cache {
                                    Some(yolo) => {
                                        let res = yolo.extract_at(&self.proxy_source, u, v);
                                        if res.is_none() {
                                            self.yolo_empty_msg = "No YOLO class at point";
                                        }
                                        res
                                    }
                                    None => {
                                        self.yolo_empty_msg = "YOLO: 0 detections / unavailable";
                                        None
                                    }
                                };
                                self.yolo_extract_ms =
                                    Some(yolo_start.elapsed().as_secs_f64() * 1000.0);

                                let update_tex = |slot: &mut Option<egui::TextureHandle>,
                                                  tex_name: &str,
                                                  res: &Option<ExtractedSticker>| {
                                    if let Some(extracted) = res {
                                        let prev_size = [
                                            extracted.image.width() as usize,
                                            extracted.image.height() as usize,
                                        ];
                                        let prev_color_img =
                                            egui::ColorImage::from_rgba_unmultiplied(
                                                prev_size,
                                                extracted.image.as_raw(),
                                            );
                                        match slot {
                                            Some(t) => t.set(
                                                prev_color_img,
                                                egui::TextureOptions::LINEAR,
                                            ),
                                            None => {
                                                *slot = Some(ctx.load_texture(
                                                    tex_name,
                                                    prev_color_img,
                                                    egui::TextureOptions::LINEAR,
                                                ));
                                            }
                                        }
                                    } else {
                                        *slot = None;
                                    }
                                };

                                update_tex(
                                    &mut self.sticker_preview_texture,
                                    "sticker_preview_tex",
                                    &sam_opt,
                                );
                                update_tex(
                                    &mut self.yolo_preview_texture,
                                    "yolo_preview_tex",
                                    &yolo_opt,
                                );

                                match sam_opt.or(yolo_opt) {
                                    Some(extracted) => {
                                        // 2. Build temporary white-bordered overlay texture
                                        let outlined =
                                            Self::build_outlined_overlay(&extracted.image, 3);
                                        let ov_size = [
                                            outlined.width() as usize,
                                            outlined.height() as usize,
                                        ];
                                        let ov_color_img = egui::ColorImage::from_rgba_unmultiplied(
                                            ov_size,
                                            outlined.as_raw(),
                                        );
                                        let ov_tex = ctx.load_texture(
                                            "sticker_hold_overlay_tex",
                                            ov_color_img,
                                            egui::TextureOptions::LINEAR,
                                        );

                                        self.active_overlay = Some(ActiveOverlay {
                                            bounds_norm: extracted.bounds_norm,
                                            texture: ov_tex,
                                        });
                                        // Also stage as active sticker for placement
                                        self.set_place_sticker(
                                            ctx,
                                            "Extracted cutout".to_string(),
                                            extracted.image.clone(),
                                        );
                                        self.extracted_sticker = Some(extracted);
                                        self.extraction_status = Some(
                                            "Sticker extracted. Switch to 'Place Sticker' to stamp it."
                                                .to_string(),
                                        );
                                    }
                                    None => {
                                        self.active_overlay = None;
                                        self.extracted_sticker = None;
                                        self.extraction_status = Some(
                                            "No distinct region found at that point.".to_string(),
                                        );
                                    }
                                }
                            }
                        } else if !is_pressed_on_image && self.is_holding_sticker {
                            // Pointer released: remove the overlay immediately, keep left preview
                            self.is_holding_sticker = false;
                            self.active_overlay = None;
                        }

                        // Paint temporary overlay ONLY while holding click
                        if self.is_holding_sticker {
                            if let Some(overlay) = &self.active_overlay {
                                let (bx, by, bw, bh) = overlay.bounds_norm;
                                let overlay_rect = egui::Rect::from_min_size(
                                    egui::pos2(
                                        response.rect.left() + bx * response.rect.width(),
                                        response.rect.top() + by * response.rect.height(),
                                    ),
                                    egui::vec2(
                                        bw * response.rect.width(),
                                        bh * response.rect.height(),
                                    ),
                                );

                                // Draw outlined sticker cutout
                                ui.painter().image(
                                    overlay.texture.id(),
                                    overlay_rect,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    egui::Color32::WHITE,
                                );

                                // Draw crisp white bounding frame around selection
                                ui.painter().rect_stroke(
                                    overlay_rect,
                                    2.0,
                                    egui::Stroke::new(1.5_f32, egui::Color32::WHITE),
                                );
                            }
                        }
                    }
                    ToolMode::DrawStroke => {
                        if is_pressed_on_image && primary_down && !self.is_drawing {
                            if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                                let pt = self.pointer_to_image_coords(pointer, response.rect);
                                self.state.strokes.push(FreehandStroke {
                                    points: vec![pt],
                                    color: self.brush_color,
                                    thickness: self.brush_thickness,
                                });
                                self.is_drawing = true;
                                self.needs_recompute = true;
                            }
                        } else if self.is_drawing && primary_down {
                            if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                                let pt = self.pointer_to_image_coords(pointer, response.rect);
                                if let Some(stroke) = self.state.strokes.last_mut() {
                                    let should_push = stroke
                                        .points
                                        .last()
                                        .map(|&(lx, ly)| {
                                            let dx = pt.0 - lx;
                                            let dy = pt.1 - ly;
                                            dx * dx + dy * dy >= 4
                                        })
                                        .unwrap_or(true);
                                    if should_push {
                                        stroke.points.push(pt);
                                        self.needs_recompute = true;
                                    }
                                }
                            }
                        } else if self.is_drawing && !primary_down {
                            self.is_drawing = false;
                        }

                        // Subtle brush cursor preview when hovering over image
                        if let Some(hover_pos) = response.hover_pos() {
                            let scale =
                                response.rect.width() / self.rendered_size.0.max(1) as f32;
                            let radius = ((self.brush_thickness as f32 / 2.0) * scale).max(2.0);
                            let preview_color = egui::Color32::from_rgba_unmultiplied(
                                self.brush_color[0],
                                self.brush_color[1],
                                self.brush_color[2],
                                200,
                            );
                            ui.painter().circle_stroke(
                                hover_pos,
                                radius,
                                egui::Stroke::new(1.5_f32, preview_color),
                            );
                        }
                    }
                    ToolMode::PlaceSticker => {
                        if is_pressed_on_image
                            && primary_down
                            && self.dragging_sticker_idx.is_none()
                        {
                            if let (Some(pointer), Some(asset)) = (
                                ctx.input(|i| i.pointer.interact_pos()),
                                &self.active_place_sticker,
                            ) {
                                let (ix, iy) =
                                    self.pointer_to_image_coords(pointer, response.rect);
                                let (w, h) = self.sticker_scaled_dims(&asset.image);
                                let sticker = Sticker {
                                    x: ix - (w as i32 / 2),
                                    y: iy - (h as i32 / 2),
                                    width: w,
                                    height: h,
                                    color: [0, 0, 0, 0],
                                    image: Some(asset.image.as_raw().clone()),
                                    image_width: asset.image.width(),
                                    image_height: asset.image.height(),
                                };
                                self.state.stickers.push(sticker);
                                self.dragging_sticker_idx = Some(self.state.stickers.len() - 1);
                                self.needs_recompute = true;
                            }
                        } else if let Some(idx) = self.dragging_sticker_idx {
                            if primary_down {
                                if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                                    let (ix, iy) =
                                        self.pointer_to_image_coords(pointer, response.rect);
                                    if let Some(sticker) = self.state.stickers.get_mut(idx) {
                                        let new_x = ix - (sticker.width as i32 / 2);
                                        let new_y = iy - (sticker.height as i32 / 2);
                                        if sticker.x != new_x || sticker.y != new_y {
                                            sticker.x = new_x;
                                            sticker.y = new_y;
                                            self.needs_recompute = true;
                                        }
                                    }
                                }
                            } else {
                                self.dragging_sticker_idx = None;
                            }
                        }

                        // Ghost preview while hovering before clicking
                        if self.dragging_sticker_idx.is_none() {
                            if let (Some(hover_pos), Some(asset), Some(prev_tex)) = (
                                response.hover_pos(),
                                &self.active_place_sticker,
                                &self.place_preview_texture,
                            ) {
                                let (sw, sh) = self.sticker_scaled_dims(&asset.image);
                                let scale_x =
                                    response.rect.width() / self.rendered_size.0.max(1) as f32;
                                let scale_y =
                                    response.rect.height() / self.rendered_size.1.max(1) as f32;
                                let ghost_rect = egui::Rect::from_center_size(
                                    hover_pos,
                                    egui::vec2(sw as f32 * scale_x, sh as f32 * scale_y),
                                );
                                ui.painter().image(
                                    prev_tex.id(),
                                    ghost_rect,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 175),
                                );
                                ui.painter().rect_stroke(
                                    ghost_rect,
                                    0.0,
                                    egui::Stroke::new(
                                        1.0_f32,
                                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 160),
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "cli_output.jpg".to_string());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 720.0])
            .with_title("Opsis Module 3 - Real-Time Slider Benchmark"),
        ..Default::default()
    };

    eframe::run_native(
        "Opsis Module 3 - Real-Time Slider Benchmark",
        options,
        Box::new(|_cc| Ok(Box::new(LiveBenchApp::new(&img_path)))),
    )
}
