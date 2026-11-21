use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct CropArea {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct NormalizedCrop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedCrop {
    /// Scales normalized [0.0, 1.0] coordinates to pixel dimensions for proxy or master rendering.
    pub fn to_crop_area(self, img_width: u32, img_height: u32) -> CropArea {
        let x = (self.x.clamp(0.0, 1.0) * img_width as f32).round() as u32;
        let y = (self.y.clamp(0.0, 1.0) * img_height as f32).round() as u32;
        let width = (self.width.clamp(0.0, 1.0) * img_width as f32)
            .round()
            .max(1.0) as u32;
        let height = (self.height.clamp(0.0, 1.0) * img_height as f32)
            .round()
            .max(1.0) as u32;
        CropArea {
            x,
            y,
            width,
            height,
        }
    }
}

impl From<CropArea> for NormalizedCrop {
    fn from(c: CropArea) -> Self {
        Self {
            x: c.x as f32,
            y: c.y as f32,
            width: c.width as f32,
            height: c.height as f32,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FreehandStroke {
    pub points: Vec<(i32, i32)>,
    pub color: [u8; 4],
    pub thickness: u32,
}

#[allow(dead_code)]
pub type LineStroke = FreehandStroke;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Sticker {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub color: [u8; 4],
    #[serde(default)]
    pub image: Option<Vec<u8>>,
    #[serde(default)]
    pub image_width: u32,
    #[serde(default)]
    pub image_height: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub enum Preset {
    #[default]
    None,
    NaturalClean,
    VividLandscape,
    WarmSunlight,
    SoftPastel,
    Vintage90s,
    CinematicCool,
    CyberStreet,
    DarkMoody,
    ClassicBw,
    NoirDramatic,
    Sepia,
    Vintage,
    Monochrome,
}

impl Preset {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "natural_clean" => Some(Self::NaturalClean),
            "vivid_landscape" => Some(Self::VividLandscape),
            "warm_sunlight" => Some(Self::WarmSunlight),
            "soft_pastel" => Some(Self::SoftPastel),
            "vintage_90s" => Some(Self::Vintage90s),
            "cinematic_cool" => Some(Self::CinematicCool),
            "cyber_street" => Some(Self::CyberStreet),
            "dark_moody" => Some(Self::DarkMoody),
            "classic_bw" => Some(Self::ClassicBw),
            "noir_dramatic" => Some(Self::NoirDramatic),
            "sepia" => Some(Self::Sepia),
            "vintage" => Some(Self::Vintage),
            "monochrome" | "mono" | "bw" => Some(Self::Monochrome),
            _ => None,
        }
    }

    pub fn apply(&self, state: &mut EditState) {
        state.preset = *self;
        match self {
            Self::None | Self::Sepia | Self::Vintage | Self::Monochrome => {}
            Self::NaturalClean => apply_slider_preset(state, 5.0, 0.0, 0.0, 10.0, 5.0, 10.0, 10.0),
            Self::VividLandscape => {
                apply_slider_preset(state, 10.0, 5.0, 0.0, 15.0, 0.0, 25.0, 20.0)
            }
            Self::WarmSunlight => {
                apply_slider_preset(state, 10.0, 20.0, 5.0, -5.0, 10.0, -5.0, 15.0)
            }
            Self::SoftPastel => {
                apply_slider_preset(state, 15.0, 10.0, 10.0, -15.0, 15.0, -10.0, 5.0)
            }
            Self::Vintage90s => {
                apply_slider_preset(state, -10.0, 30.0, 15.0, -20.0, 15.0, -25.0, -15.0)
            }
            Self::CinematicCool => {
                apply_slider_preset(state, -5.0, -25.0, -10.0, 20.0, -5.0, -10.0, 10.0)
            }
            Self::CyberStreet => {
                apply_slider_preset(state, 5.0, -15.0, 20.0, 30.0, -10.0, 20.0, 30.0)
            }
            Self::DarkMoody => {
                apply_slider_preset(state, -20.0, -10.0, 0.0, 15.0, -15.0, -20.0, -10.0)
            }
            Self::ClassicBw => {
                apply_slider_preset(state, 0.0, 0.0, 0.0, 25.0, 0.0, -100.0, -100.0)
            }
            Self::NoirDramatic => {
                apply_slider_preset(state, -10.0, 0.0, 0.0, 45.0, -10.0, -100.0, -100.0)
            }
        }
    }
}

/// Maps [-100, +100] theory-matrix slider values onto `EditState` parameters.
fn apply_slider_preset(
    state: &mut EditState,
    exposure: f32,
    temp: f32,
    tint: f32,
    contrast: f32,
    brightness: f32,
    saturation: f32,
    vibrance: f32,
) {
    state.exposure = exposure / 50.0;
    state.temperature = 6500.0 + (temp / 100.0) * 4500.0;
    state.tint = tint / 100.0;
    state.contrast = 1.0 + (contrast / 100.0);
    state.brightness = (brightness / 100.0) * 0.5;
    state.saturation = 1.0 + (saturation / 100.0);
    state.vibrance = vibrance / 100.0;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EditState {
    #[serde(default)]
    pub image_id: String,

    #[serde(default)]
    pub crop: Option<CropArea>,

    #[serde(default)]
    pub normalized_crop: Option<NormalizedCrop>,

    #[serde(default)]
    pub exposure: f32,

    #[serde(default = "default_temperature")]
    pub temperature: f32,

    #[serde(default)]
    pub tint: f32,

    #[serde(default)]
    pub brightness: f32,

    #[serde(default = "default_contrast")]
    pub contrast: f32,

    #[serde(default = "default_saturation")]
    pub saturation: f32,

    #[serde(default)]
    pub vibrance: f32,

    #[serde(default)]
    pub rotation_degrees: f32,

    #[serde(default)]
    pub preset: Preset,

    #[serde(default)]
    pub strokes: Vec<FreehandStroke>,

    #[serde(default)]
    pub stickers: Vec<Sticker>,
}

fn default_temperature() -> f32 {
    6500.0
}

fn default_contrast() -> f32 {
    1.0
}

fn default_saturation() -> f32 {
    1.0
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            image_id: String::new(),
            crop: None,
            normalized_crop: None,
            exposure: 0.0,
            temperature: 6500.0,
            tint: 0.0,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            vibrance: 0.0,
            rotation_degrees: 0.0,
            preset: Preset::None,
            strokes: Vec::new(),
            stickers: Vec::new(),
        }
    }
}
