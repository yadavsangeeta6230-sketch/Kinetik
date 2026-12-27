use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use interprocess::local_socket::{
    GenericNamespaced, ListenerOptions, Stream, ToNsName, prelude::*,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

mod desktop;
pub use desktop::{Display, displays, dpi_awareness, set_startup, startup_enabled};
pub mod catalog;
pub mod diagnostics;
pub mod playback_cache;
pub mod shaders;
pub mod updater;

pub const PIPE_NAME: &str = "kinetikwall_ipc";
pub const ALL_DISPLAYS: &str = "";
pub const RESUME_MESSAGE: &str = "Wallpaper playing";
const MAX_MESSAGE: u64 = 2 * 1024 * 1024;
const REMOVED_STARTER_WALLPAPERS: [&str; 8] = [
    "cyber_grid",
    "aurora_borealis",
    "rain_on_glass",
    "synthwave_drive",
    "starfield",
    "pixel-cat-neighbourhood",
    "painted-little-things",
    "windowlight",
];

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub const ALL: [Self; 2] = [Self::Dark, Self::Light];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum AccentColor {
    Cyan,
    Emerald,
    #[default]
    Amber,
    Purple,
    Rose,
}

impl AccentColor {
    pub const ALL: [Self; 5] = [
        Self::Cyan,
        Self::Emerald,
        Self::Amber,
        Self::Purple,
        Self::Rose,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cyan => "Cyan",
            Self::Emerald => "Emerald",
            Self::Amber => "Amber",
            Self::Purple => "Purple",
            Self::Rose => "Rose",
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Cyan => [34, 211, 238],
            Self::Emerald => [16, 185, 129],
            Self::Amber => [245, 158, 11],
            Self::Purple => [168, 85, 247],
            Self::Rose => [244, 63, 94],
        }
    }

    pub fn gradient(self) -> ([u8; 3], [u8; 3]) {
        match self {
            Self::Cyan => ([34, 184, 212], [8, 127, 160]),
            Self::Emerald => ([16, 185, 129], [5, 122, 85]),
            Self::Amber => ([245, 158, 11], [180, 83, 9]),
            Self::Purple => ([156, 90, 255], [96, 46, 178]),
            Self::Rose => ([244, 63, 94], [190, 18, 60]),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum HotkeyPreset {
    #[default]
    CtrlAltRight,
    CtrlAltN,
    CtrlShiftRight,
    CtrlShiftW,
}

impl HotkeyPreset {
    pub const ALL: [Self; 4] = [
        Self::CtrlAltRight,
        Self::CtrlAltN,
        Self::CtrlShiftRight,
        Self::CtrlShiftW,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlAltRight => "Ctrl + Alt + Right",
            Self::CtrlAltN => "Ctrl + Alt + N",
            Self::CtrlShiftRight => "Ctrl + Shift + Right",
            Self::CtrlShiftW => "Ctrl + Shift + W",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Fps {
    #[default]
    Auto,
    Fifteen,
    TwentyFour,
    Thirty,
    FortyFive,
    Sixty,
    OneTwenty,
    Monitor,
}

impl Fps {
    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::Fifteen,
        Self::TwentyFour,
        Self::Thirty,
        Self::FortyFive,
        Self::Sixty,
        Self::OneTwenty,
        Self::Monitor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Fifteen => "15",
            Self::TwentyFour => "24",
            Self::Thirty => "30",
            Self::FortyFive => "45",
            Self::Sixty => "60",
            Self::OneTwenty => "120",
            Self::Monitor => "Max Hz",
        }
    }

    pub fn target(self, default_fps: f64, monitor_hz: f64) -> f64 {
        match self {
            Self::Auto => default_fps,
            Self::Fifteen => 15.0,
            Self::TwentyFour => 24.0,
            Self::Thirty => 30.0,
            Self::FortyFive => 45.0,
            Self::Sixty => 60.0,
            Self::OneTwenty => 120.0,
            Self::Monitor => monitor_hz.clamp(30.0, 240.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum PerformanceProfile {
    Eco,
    #[default]
    Balanced,
    Ultra,
    Custom,
}

impl PerformanceProfile {
    pub const ALL: [Self; 4] = [Self::Eco, Self::Balanced, Self::Ultra, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Eco => "Eco / Memory Saver",
            Self::Balanced => "Balanced",
            Self::Ultra => "Ultra",
            Self::Custom => "Custom",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Eco => "Lowest RAM & GPU · 20/15 FPS · 75% scale · Auto-trim",
            Self::Balanced => "Tuned for Intel UHD 730 · Native 1080p · 30 FPS",
            Self::Ultra => "Full 60 FPS · High shader detail · Native 100%",
            Self::Custom => "Full manual control over every knob",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ShaderQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl ShaderQuality {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    pub fn factor(self) -> f32 {
        match self {
            Self::Low => 0.5,
            Self::Medium => 1.0,
            Self::High => 1.5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ProcessPriority {
    Low,
    #[default]
    BelowNormal,
    Normal,
}

impl ProcessPriority {
    pub const ALL: [Self; 3] = [Self::Low, Self::BelowNormal, Self::Normal];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Idle / Low",
            Self::BelowNormal => "Below Normal",
            Self::Normal => "Normal",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum RamCacheLimit {
    Minimal,
    #[default]
    Standard,
    Generous,
}

impl RamCacheLimit {
    pub const ALL: [Self; 3] = [Self::Minimal, Self::Standard, Self::Generous];

    pub fn label(self) -> &'static str {
        match self {
            Self::Minimal => "Minimal (~25 MB)",
            Self::Standard => "Standard (~64 MB)",
            Self::Generous => "Generous (~160 MB)",
        }
    }

    pub fn preview_cache_slots(self) -> usize {
        match self {
            Self::Minimal => 4,
            Self::Standard => 12,
            Self::Generous => 32,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ClockLayer {
    #[default]
    Desktop,
    AlwaysOnTop,
}

impl ClockLayer {
    pub const ALL: [Self; 2] = [Self::Desktop, Self::AlwaysOnTop];

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop (Behind apps)",
            Self::AlwaysOnTop => "Always on top",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ClockStyle {
    #[default]
    GlassPill,
    Minimal,
    Editorial,
}

impl ClockStyle {
    pub const ALL: [Self; 3] = [Self::GlassPill, Self::Minimal, Self::Editorial];

    pub fn label(self) -> &'static str {
        match self {
            Self::GlassPill => "Glass Pill",
            Self::Minimal => "Minimal",
            Self::Editorial => "Editorial",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Scaling {
    #[default]
    Fill,
    Fit,
    Stretch,
    Span,
}

impl Scaling {
    pub const ALL: [Self; 4] = [Self::Fill, Self::Fit, Self::Stretch, Self::Span];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::Fit => "Fit",
            Self::Stretch => "Stretch",
            Self::Span => "Span",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ClockPosition {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    Center,
    BottomLeft,
    BottomRight,
}

impl ClockPosition {
    pub const ALL: [Self; 6] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::Center,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::TopCenter => "Top Center",
            Self::TopRight => "Top Right",
            Self::Center => "Center",
            Self::BottomLeft => "Bottom Left",
            Self::BottomRight => "Bottom Right",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum KwallMood {
    #[default]
    Emerald,
    Arcane,
    Gold,
    Frost,
    Blood,
}

impl KwallMood {
    pub const ALL: [Self; 5] = [
        Self::Emerald,
        Self::Arcane,
        Self::Gold,
        Self::Frost,
        Self::Blood,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Emerald => "Emerald",
            Self::Arcane => "Arcane",
            Self::Gold => "Sorcerer Gold",
            Self::Frost => "Frost",
            Self::Blood => "Blood",
        }
    }

    /// Returns `(hue_rad, saturation, light_rgb)` matching the native texture shader contract.
    pub fn params(self) -> (f32, f32, [f32; 3]) {
        match self {
            Self::Emerald => (0.0, 1.0, [0.30, 1.00, 0.45]),
            Self::Arcane => (2.6, 1.0, [0.75, 0.35, 1.00]),
            Self::Gold => (-1.6, 1.0, [1.00, 0.75, 0.25]),
            Self::Frost => (1.0, 1.0, [0.35, 0.85, 1.00]),
            Self::Blood => (-2.1, 1.0, [1.00, 0.20, 0.15]),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Kind {
    Builtin,
    Wgsl,
    Hlsl,
    Mp4,
    Webm,
    Mkv,
    Kwall,
    Html,
    Zip,
    Url,
}

impl Kind {
    pub fn from_path(path: &Path) -> Result<Self> {
        Ok(
            match path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "wgsl" => Self::Wgsl,
                "hlsl" => Self::Hlsl,
                "mp4" => Self::Mp4,
                "webm" => Self::Webm,
                "mkv" => Self::Mkv,
                "kwall" | "json" => Self::Kwall,
                "html" | "htm" => Self::Html,
                "zip" => Self::Zip,
                _ => bail!("Choose an MP4, WebM, MKV, WGSL, HLSL, HTML, ZIP, or .kwall pack file."),
            },
        )
    }

    pub fn shader(self) -> bool {
        matches!(self, Self::Wgsl | Self::Hlsl)
    }

    pub fn video(self) -> bool {
        matches!(self, Self::Mp4 | Self::Webm | Self::Mkv)
    }

    pub fn native_pack(self) -> bool {
        matches!(self, Self::Kwall)
    }

    pub fn web(self) -> bool {
        matches!(self, Self::Html | Self::Zip | Self::Url)
    }

    pub fn builtin(self) -> bool {
        matches!(self, Self::Builtin)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "Built-in",
            Self::Wgsl => "WGSL",
            Self::Hlsl => "HLSL",
            Self::Mp4 => "MP4",
            Self::Webm => "WebM",
            Self::Mkv => "MKV",
            Self::Kwall => "Native Pack",
            Self::Html => "HTML",
            Self::Zip => "Web Pack",
            Self::Url => "Web URL",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Wallpaper {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub url: Option<String>,
    pub favorite: bool,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f32>,
    pub thumbnail: Option<PathBuf>,
}

impl Wallpaper {
    pub fn resolution(&self) -> String {
        format!("{} × {}", self.width, self.height)
    }

    pub fn frame_rate(&self) -> String {
        self.fps
            .map_or_else(|| "Auto".into(), |fps| format!("{fps:.0} FPS"))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub library: Vec<Wallpaper>,
    pub current: String,
    pub assignments: BTreeMap<String, String>,
    pub paused: bool,
    pub muted: bool,
    pub volume: u8,
    pub fps: Fps,
    pub scaling: Scaling,
    pub audio_reactive: bool,
    pub audio_gain: f32,
    pub shader_speed: f32,
    pub shader_color: [u8; 3],
    pub hotkey: bool,
    /// Hold the wallpaper while a fullscreen app is in the foreground.
    pub pause_fullscreen: bool,
    /// Hold the wallpaper while the device runs on battery.
    pub pause_battery: bool,
    /// Whether bundled example shaders have been seeded on initial setup.
    #[serde(default)]
    pub seeded_examples: bool,
    /// Automatically check, download, and install verified updates on Studio launch.
    #[serde(default = "default_true")]
    pub auto_update: bool,
    /// Opt-in anonymous crash reporting and daily hardware summary (default off).
    #[serde(default)]
    pub diagnostics_enabled: bool,
    /// Whether the one-time Studio diagnostics consent prompt has been answered.
    #[serde(default)]
    pub diagnostics_prompt_shown: bool,
    /// Studio appearance mode (Dark or Light).
    #[serde(default)]
    pub theme: ThemeMode,
    /// Studio accent color swatch.
    #[serde(default)]
    pub accent: AccentColor,
    /// Automatically cycle to the next wallpaper every N minutes (0 = off).
    #[serde(default)]
    pub auto_rotate_minutes: u32,
    /// Global shortcut used to advance to the next wallpaper.
    #[serde(default)]
    pub hotkey_preset: HotkeyPreset,
    /// Disable the 720p cap on integrated/low-power GPUs and render at full native monitor resolution.
    #[serde(default = "default_true")]
    pub full_resolution: bool,
    /// Visual brightness multiplier applied to live/web wallpapers (0.2..=2.0).
    #[serde(default = "default_one")]
    pub brightness: f32,
    /// Visual contrast multiplier applied to live/web wallpapers (0.2..=2.0).
    #[serde(default = "default_one")]
    pub contrast: f32,
    /// Visual saturation multiplier applied to live/web wallpapers (0.0..=2.5).
    #[serde(default = "default_one")]
    pub saturation: f32,
    /// Hue rotation in degrees (-180..=180).
    #[serde(default)]
    pub hue_shift: f32,
    /// Optional soft backdrop blur in pixels for web wallpapers (0..=20).
    #[serde(default)]
    pub blur: f32,
    /// Optional edge vignette intensity (0.0..=1.0).
    #[serde(default)]
    pub vignette: f32,
    /// Show a native click-through desktop clock overlay above any wallpaper.
    #[serde(default)]
    pub show_clock: bool,
    /// Use 24-hour clock format when the clock overlay is enabled.
    #[serde(default)]
    pub clock_24h: bool,
    /// Show the weekday & date line beneath the clock overlay.
    #[serde(default = "default_true")]
    pub clock_show_date: bool,
    /// Screen anchor position of the native desktop clock overlay.
    #[serde(default)]
    pub clock_position: ClockPosition,
    /// Font size multiplier for the native desktop clock overlay (0.5..=2.0).
    #[serde(default = "default_one")]
    pub clock_scale: f32,
    /// Opacity for the native desktop clock overlay (0.2..=1.0).
    #[serde(default = "default_clock_opacity")]
    pub clock_opacity: f32,
    /// Active mood preset for mood-enabled native `.kwall` packs.
    #[serde(default)]
    pub kwall_mood: KwallMood,
    /// Allow mouse parallax & click reactions on interactive wallpapers.
    #[serde(default = "default_true")]
    pub mouse_interactive: bool,
    /// Shuffle playlist order during automatic rotation.
    #[serde(default)]
    pub shuffle: bool,
    /// Layer ordering for the native digital clock overlay.
    #[serde(default)]
    pub clock_layer: ClockLayer,
    /// Visual style of the native digital clock overlay.
    #[serde(default)]
    pub clock_style: ClockStyle,
    /// Show live seconds on the native digital clock overlay.
    #[serde(default)]
    pub clock_show_seconds: bool,
    /// Tint clock separators/borders with the active Studio accent color.
    #[serde(default = "default_true")]
    pub clock_accent_tint: bool,
    /// Overall performance & memory profile (Eco, Balanced, Ultra, Custom).
    #[serde(default)]
    pub performance_profile: PerformanceProfile,
    /// Internal render scale percentage (50..=125; 100 = crisp native monitor resolution).
    #[serde(default = "default_render_scale")]
    pub render_scale: u8,
    /// Shader detail quality multiplier passed to live HLSL/WGSL shaders.
    #[serde(default)]
    pub shader_quality: ShaderQuality,
    /// Aggressively trim working-set RAM and drop idle caches when paused or minimized.
    #[serde(default = "default_true")]
    pub memory_saver: bool,
    /// Automatically pause wallpaper rendering while any normal window is maximized.
    #[serde(default)]
    pub pause_maximized: bool,
    /// Optional total 3D GPU load threshold (0 = off, 50..=95%) that pauses playback.
    #[serde(default)]
    pub gpu_pause_threshold: u8,
    /// Daemon process scheduling priority.
    #[serde(default)]
    pub process_priority: ProcessPriority,
    /// Prefer hardware accelerated video decoding (DXVA2/D3D11VA).
    #[serde(default = "default_true")]
    pub hardware_decode: bool,
    /// RAM budget tier for preview textures & shader caches.
    #[serde(default)]
    pub ram_cache_limit: RamCacheLimit,
    /// Automatically strip scrollbars, hints, gears, and duplicate clocks inside WebView2 wallpapers.
    #[serde(default = "default_true")]
    pub clean_web_mode: bool,
}

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

fn default_clock_opacity() -> f32 {
    0.92
}

fn default_render_scale() -> u8 {
    100
}

impl Default for Config {
    fn default() -> Self {
        Self {
            library: Vec::new(),
            current: String::new(),
            assignments: BTreeMap::new(),
            paused: false,
            muted: false,
            volume: 80,
            fps: Fps::Auto,
            scaling: Scaling::Fill,
            audio_reactive: false,
            audio_gain: 1.0,
            shader_speed: 1.0,
            shader_color: [255; 3],
            hotkey: true,
            pause_fullscreen: true,
            pause_battery: true,
            seeded_examples: false,
            auto_update: true,
            diagnostics_enabled: false,
            diagnostics_prompt_shown: true,
            theme: ThemeMode::Dark,
            accent: AccentColor::Amber,
            auto_rotate_minutes: 0,
            hotkey_preset: HotkeyPreset::CtrlAltRight,
            full_resolution: true,
            brightness: 1.0,
            contrast: 1.0,
            saturation: 1.0,
            hue_shift: 0.0,
            blur: 0.0,
            vignette: 0.0,
            show_clock: false,
            clock_24h: false,
            clock_show_date: true,
            clock_position: ClockPosition::TopLeft,
            clock_scale: 1.0,
            clock_opacity: 0.92,
            kwall_mood: KwallMood::Emerald,
            mouse_interactive: true,
            shuffle: false,
            clock_layer: ClockLayer::Desktop,
            clock_style: ClockStyle::GlassPill,
            clock_show_seconds: false,
            clock_accent_tint: true,
            performance_profile: PerformanceProfile::Balanced,
            render_scale: 100,
            shader_quality: ShaderQuality::Medium,
            memory_saver: true,
            pause_maximized: false,
            gpu_pause_threshold: 0,
            process_priority: ProcessPriority::BelowNormal,
            hardware_decode: true,
            ram_cache_limit: RamCacheLimit::Standard,
            clean_web_mode: true,
        }
    }
}

impl Config {
    pub fn wallpaper(&self, id: &str) -> Option<&Wallpaper> {
        self.library.iter().find(|item| item.id == id)
    }

    pub fn assigned(&self, monitor: &str) -> &str {
        if self.scaling != Scaling::Span {
            return self
                .assignments
                .get(monitor)
                .map_or(&self.current, String::as_str);
        }
        &self.current
    }

    pub fn has_selection(&self, displays: &[Display]) -> bool {
        displays.iter().any(|d| !self.assigned(&d.id).is_empty())
    }

    pub fn next(&self) -> Option<String> {
        if self.library.is_empty() {
            return None;
        }
        if self.shuffle && self.library.len() > 1 {
            return self.random();
        }
        let index = self.library.iter().position(|item| item.id == self.current);
        Some(
            self.library[index.map_or(0, |i| (i + 1) % self.library.len())]
                .id
                .clone(),
        )
    }

    pub fn random(&self) -> Option<String> {
        if self.library.is_empty() {
            return None;
        }
        if self.library.len() == 1 {
            return Some(self.library[0].id.clone());
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as usize);
        let current_idx = self.library.iter().position(|item| item.id == self.current);
        let mut idx = seed % self.library.len();
        if Some(idx) == current_idx {
            idx = (idx + 1) % self.library.len();
        }
        Some(self.library[idx].id.clone())
    }

    pub fn load() -> Result<Self> {
        let path = config_path()?;
        let mut config = match File::open(&path) {
            Ok(file) => {
                let over_limit = file
                    .metadata()
                    .is_ok_and(|meta| meta.len() > 16 * 1024 * 1024);
                if over_limit {
                    let _ = fs::copy(&path, path.with_extension("json.corrupt"));
                    Self::default()
                } else {
                    match serde_json::from_reader(file) {
                        Ok(config) => config,
                        Err(_) => {
                            // A damaged settings file must never keep the daemon from
                            // starting; back it up and continue with defaults.
                            let _ = fs::copy(&path, path.with_extension("json.corrupt"));
                            Self::default()
                        }
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error).with_context(|| format!("Open {}", path.display())),
        };
        let sanitized = config.sanitize();
        let changed = config.remove_starter_wallpapers() || sanitized;
        if changed {
            config.save()?;
        }
        Ok(config)
    }

    /// Normalize and validate persisted settings to guard against tampered or
    /// non-finite values without discarding offline external-drive items.
    fn sanitize(&mut self) -> bool {
        let mut changed = false;
        let clamped_volume = self.volume.min(100);
        if clamped_volume != self.volume {
            self.volume = clamped_volume;
            changed = true;
        }
        let clean_gain = if self.audio_gain.is_finite() {
            self.audio_gain.clamp(0.0, 3.0)
        } else {
            1.0
        };
        if (clean_gain - self.audio_gain).abs() > f32::EPSILON || !self.audio_gain.is_finite() {
            self.audio_gain = clean_gain;
            changed = true;
        }
        let clean_speed = if self.shader_speed.is_finite() {
            self.shader_speed.clamp(0.1, 3.0)
        } else {
            1.0
        };
        if (clean_speed - self.shader_speed).abs() > f32::EPSILON || !self.shader_speed.is_finite()
        {
            self.shader_speed = clean_speed;
            changed = true;
        }
        let clamp_field = |val: &mut f32, default: f32, min: f32, max: f32, changed: &mut bool| {
            let clean = if val.is_finite() {
                val.clamp(min, max)
            } else {
                default
            };
            if (clean - *val).abs() > f32::EPSILON || !val.is_finite() {
                *val = clean;
                *changed = true;
            }
        };
        clamp_field(&mut self.brightness, 1.0, 0.2, 2.0, &mut changed);
        clamp_field(&mut self.contrast, 1.0, 0.2, 2.0, &mut changed);
        clamp_field(&mut self.saturation, 1.0, 0.0, 2.5, &mut changed);
        clamp_field(&mut self.hue_shift, 0.0, -180.0, 180.0, &mut changed);
        clamp_field(&mut self.blur, 0.0, 0.0, 20.0, &mut changed);
        clamp_field(&mut self.vignette, 0.0, 0.0, 1.0, &mut changed);
        clamp_field(&mut self.clock_scale, 1.0, 0.5, 2.0, &mut changed);
        clamp_field(&mut self.clock_opacity, 0.92, 0.2, 1.0, &mut changed);
        let clean_scale = self.render_scale.clamp(50, 125);
        if clean_scale != self.render_scale {
            self.render_scale = clean_scale;
            changed = true;
        }
        let clean_gpu_thr = if self.gpu_pause_threshold == 0 {
            0
        } else {
            self.gpu_pause_threshold.clamp(50, 95)
        };
        if clean_gpu_thr != self.gpu_pause_threshold {
            self.gpu_pause_threshold = clean_gpu_thr;
            changed = true;
        }
        let before_lib = self.library.len();
        self.library.retain_mut(|item| {
            if !validate_safe_id(&item.id) {
                return false;
            }
            let trimmed: String = item.title.trim().chars().take(100).collect();
            if trimmed.is_empty() {
                return false;
            }
            if trimmed != item.title {
                item.title = trimmed;
                changed = true;
            }
            let valid_fps = item
                .fps
                .filter(|fps| fps.is_finite() && *fps > 0.0 && *fps <= 240.0);
            if valid_fps != item.fps {
                item.fps = valid_fps;
                changed = true;
            }
            if item.kind == Kind::Builtin {
                if item.path.is_some() {
                    item.path = None;
                    changed = true;
                }
            } else if item.kind == Kind::Url {
                if !item
                    .url
                    .as_deref()
                    .is_some_and(|u| u.starts_with("https://") && u.len() <= 2048)
                {
                    return false;
                }
            } else {
                let Some(path) = item.path.as_deref() else {
                    return false;
                };
                let path_kind = Kind::from_path(path).ok();
                let valid_kind = path_kind == Some(item.kind)
                    || (item.kind == Kind::Zip && path_kind == Some(Kind::Html));
                if !is_safe_syntactic_local_path(path) || !valid_kind {
                    return false;
                }
            }
            if let Some(thumb) = item.thumbnail.as_deref()
                && validate_thumbnail_path(thumb).is_none()
            {
                item.thumbnail = None;
                changed = true;
            }
            true
        });
        if self.library.len() != before_lib {
            changed = true;
        }
        let before_assign = self.assignments.len();
        self.assignments.retain(|display, id| {
            !display.is_empty()
                && display.len() <= 128
                && !display.contains('\0')
                && validate_safe_id(id)
                && self.library.iter().any(|item| item.id == *id)
        });
        if self.assignments.len() != before_assign {
            changed = true;
        }
        if !self.current.is_empty()
            && (!validate_safe_id(&self.current)
                || !self.library.iter().any(|item| item.id == self.current))
        {
            self.current.clear();
            changed = true;
        }
        changed
    }

    fn remove_starter_wallpapers(&mut self) -> bool {
        let old_len = self.library.len();
        let old_current = self.current.clone();
        let old_assignments = self.assignments.len();
        self.library.retain(|item| {
            !(item.path.is_none() && REMOVED_STARTER_WALLPAPERS.contains(&item.id.as_str()))
        });
        self.assignments
            .retain(|_, id| self.library.iter().any(|item| item.id == *id));
        if !self.current.is_empty()
            && !self.library.iter().any(|item| item.id == self.current)
            && REMOVED_STARTER_WALLPAPERS.contains(&self.current.as_str())
        {
            self.current.clear();
        }
        old_len != self.library.len()
            || old_current != self.current
            || old_assignments != self.assignments.len()
    }

    pub fn save(&self) -> Result<()> {
        let directory = config_dir()?;
        fs::create_dir_all(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(directory.join("config.json"))?;
        Ok(())
    }
}

pub fn config_dir() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("KINETIK_CONFIG_DIR") {
        anyhow::ensure!(
            !path.is_empty() && !has_control_or_nul(&path),
            "Invalid KINETIK_CONFIG_DIR"
        );
        return Ok(path.into());
    }
    Ok(
        PathBuf::from(std::env::var_os("APPDATA").context("APPDATA is unavailable")?)
            .join("KinetikWall"),
    )
}

pub fn config_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.json"))
}

pub fn logs_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("logs"))
}

/// Append a bounded diagnostic log line (`<= 1 MiB` before `.old` rotation).
pub fn append_log(file_name: &str, level: &str, message: &str) {
    if file_name.is_empty() || file_name.contains(['\\', '/', ':', '\0']) {
        return;
    }
    let Ok(dir) = logs_dir() else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(file_name);
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > 1_000_000) {
        let _ = fs::rename(&path, dir.join(format!("{file_name}.old")));
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let clean: String = message
        .chars()
        .map(|ch| if ch == '\r' || ch == '\n' { ' ' } else { ch })
        .take(2000)
        .collect();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{secs}] [{level}] {clean}");
    }
}

/// Redact Windows account names and `%USERPROFILE%` paths before sharing logs.
pub fn redact_user_paths(text: &str) -> String {
    let mut out = text.to_owned();
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.is_empty()
    {
        out = replace_ascii_case_insensitive(&out, &profile, "%USERPROFILE%");
    }
    if let Ok(username) = std::env::var("USERNAME")
        && username.len() >= 2
    {
        out = replace_ascii_case_insensitive(&out, &username, "<user>");
    }
    out
}

pub(crate) fn replace_ascii_case_insensitive(
    haystack: &str,
    needle: &str,
    replacement: &str,
) -> String {
    if needle.is_empty() || !needle.is_ascii() {
        return haystack.replace(needle, replacement);
    }
    let hay_bytes = haystack.as_bytes();
    let needle_bytes = needle.as_bytes();
    if hay_bytes.len() < needle_bytes.len() {
        return haystack.to_owned();
    }
    let mut result = String::with_capacity(haystack.len());
    let mut i = 0;
    while i <= hay_bytes.len() - needle_bytes.len() {
        if haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + needle_bytes.len())
            && hay_bytes[i..i + needle_bytes.len()].eq_ignore_ascii_case(needle_bytes)
        {
            result.push_str(replacement);
            i += needle_bytes.len();
        } else {
            let ch = haystack[i..].chars().next().unwrap();
            result.push(ch);
            i += ch.len_utf8();
        }
    }
    result.push_str(&haystack[i..]);
    result
}

fn read_windows_reg_string(subkey: &[u16], value_name: &[u16]) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::PCWSTR;

    let mut size = 0u32;
    // SAFETY: Querying registry buffer size with null output pointer.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.is_err() || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: Buffer is sized to `size` bytes returned by RegGetValueW.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let val = String::from_utf16_lossy(&buf[..len]).trim().to_owned();
    (!val.is_empty()).then_some(val)
}

fn read_windows_reg_dword(subkey: &[u16], value_name: &[u16]) -> Option<u32> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::PCWSTR;

    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `value` is a valid 4-byte stack buffer matching RRF_RT_REG_DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value)
}

fn windows_version_summary() -> String {
    let subkey: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    let product_name =
        read_windows_reg_string(&subkey, &"ProductName\0".encode_utf16().collect::<Vec<_>>())
            .unwrap_or_else(|| "Windows".to_owned());
    let display_ver = read_windows_reg_string(
        &subkey,
        &"DisplayVersion\0".encode_utf16().collect::<Vec<_>>(),
    );
    let build = read_windows_reg_string(
        &subkey,
        &"CurrentBuildNumber\0".encode_utf16().collect::<Vec<_>>(),
    )
    .or_else(|| {
        read_windows_reg_string(
            &subkey,
            &"CurrentBuild\0".encode_utf16().collect::<Vec<_>>(),
        )
    });
    let ubr = read_windows_reg_dword(&subkey, &"UBR\0".encode_utf16().collect::<Vec<_>>());
    let build_str = match (build, ubr) {
        (Some(b), Some(u)) => format!("build {b}.{u}"),
        (Some(b), None) => format!("build {b}"),
        _ => "unknown build".to_owned(),
    };
    match display_ver {
        Some(ver) => format!(
            "{product_name} {ver} ({build_str}, {})",
            std::env::consts::ARCH
        ),
        None => format!("{product_name} ({build_str}, {})", std::env::consts::ARCH),
    }
}

pub(crate) fn windows_os_telemetry() -> (String, String) {
    let subkey: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    let display_ver = read_windows_reg_string(
        &subkey,
        &"DisplayVersion\0".encode_utf16().collect::<Vec<_>>(),
    );
    let build = read_windows_reg_string(
        &subkey,
        &"CurrentBuildNumber\0".encode_utf16().collect::<Vec<_>>(),
    )
    .or_else(|| {
        read_windows_reg_string(
            &subkey,
            &"CurrentBuild\0".encode_utf16().collect::<Vec<_>>(),
        )
    });
    let ubr = read_windows_reg_dword(&subkey, &"UBR\0".encode_utf16().collect::<Vec<_>>());
    let build_num = build
        .as_deref()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let family = if build_num >= 22_000 {
        match display_ver {
            Some(ref ver) => format!("Windows 11 {ver}"),
            None => "Windows 11".to_owned(),
        }
    } else if build_num >= 10_240 {
        match display_ver {
            Some(ref ver) => format!("Windows 10 {ver}"),
            None => "Windows 10".to_owned(),
        }
    } else {
        "Windows".to_owned()
    };
    let os_build = match (build, ubr) {
        (Some(b), Some(u)) => format!("{b}.{u}"),
        (Some(b), None) => b,
        _ => "unknown".to_owned(),
    };
    let family: String = family.trim().chars().take(32).collect();
    let os_build: String = os_build.trim().chars().take(48).collect();
    (
        if family.is_empty() {
            "Windows".to_owned()
        } else {
            family
        },
        if os_build.is_empty() {
            "unknown".to_owned()
        } else {
            os_build
        },
    )
}

fn tail_log_lines(path: &Path, limit: usize) -> Vec<String> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(redact_user_paths)
        .collect();
    if lines.len() > limit {
        lines.drain(0..lines.len() - limit);
    }
    lines
}

fn latest_setup_log() -> Option<(String, Vec<String>)> {
    let temp_dir = std::env::temp_dir();
    let entries = fs::read_dir(&temp_dir).ok()?;
    let newest = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("Setup Log ") && name.ends_with(".txt")
        })
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, entry.path()))
        })
        .max_by_key(|(modified, _)| *modified)?;
    let name = newest.1.file_name()?.to_string_lossy().into_owned();
    let lines = tail_log_lines(&newest.1, 15);
    (!lines.is_empty()).then_some((name, lines))
}

/// Build a privacy-safe diagnostic report (redacting usernames/paths and omitting library files)
/// ready to paste into Discord or GitHub Issues.
pub fn build_support_report(version: &str, snapshot: Option<&Snapshot>) -> String {
    let mut out = String::new();
    out.push_str("Kinetik Wall Diagnostic Report\n");
    out.push_str("===========================\n");
    out.push_str(&format!(
        "App Version : v{version} (installed: {})\n",
        updater::is_installed_copy()
    ));
    out.push_str(&format!("OS          : {}\n", windows_version_summary()));

    if let Some(snap) = snapshot {
        let err = snap
            .telemetry
            .error
            .as_deref()
            .map(redact_user_paths)
            .unwrap_or_else(|| "none".to_owned());
        out.push_str(&format!(
            "Daemon      : {} (error: {err})\n",
            snap.telemetry.status
        ));
        out.push_str(&format!(
            "Settings    : fps={:?}, scaling={:?}, paused={}, audio_reactive={}, auto_update={}, startup={}, library_items={}\n",
            snap.config.fps,
            snap.config.scaling,
            snap.config.paused,
            snap.config.audio_reactive,
            snap.config.auto_update,
            snap.startup,
            snap.config.library.len()
        ));
        if snap.displays.is_empty() {
            out.push_str("Displays    : none reported\n");
        } else {
            let summary: Vec<String> = snap
                .displays
                .iter()
                .map(|d| {
                    format!(
                        "{}x{} @ {} DPI{}",
                        d.width,
                        d.height,
                        d.dpi,
                        if d.primary { " (primary)" } else { "" }
                    )
                })
                .collect();
            out.push_str(&format!("Displays    : {}\n", summary.join(", ")));
        }
    } else {
        out.push_str("Daemon      : not connected\n");
    }

    if let Ok(dir) = logs_dir() {
        for file_name in ["studio.log", "daemon.log"] {
            let lines = tail_log_lines(&dir.join(file_name), 25);
            out.push_str(&format!(
                "\n--- {file_name} (last {} lines) ---\n",
                lines.len()
            ));
            if lines.is_empty() {
                out.push_str("(empty)\n");
            } else {
                for line in lines {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
        }
    }

    if let Some((name, lines)) = latest_setup_log() {
        out.push_str(&format!("\n--- {name} (last {} lines) ---\n", lines.len()));
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
    }

    redact_user_paths(&out)
}

/// Strip Windows verbatim (`\\?\`) and verbatim UNC prefixes for clean paths.
pub fn regular_path(path: &Path) -> PathBuf {
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    const UNC: &[u16] = &[92, 92, 63, 92, 85, 78, 67, 92];
    const VERBATIM: &[u16] = &[92, 92, 63, 92];
    if let Some(rest) = units.strip_prefix(UNC) {
        let name: Vec<_> = [92, 92].into_iter().chain(rest.iter().copied()).collect();
        PathBuf::from(std::ffi::OsString::from_wide(&name))
    } else if let Some(rest) = units.strip_prefix(VERBATIM)
        && rest.get(1) == Some(&(b':' as u16))
    {
        PathBuf::from(std::ffi::OsString::from_wide(rest))
    } else {
        path.to_owned()
    }
}

pub fn validate_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn has_control_or_nul(value: &std::ffi::OsStr) -> bool {
    value.encode_wide().any(|unit| unit < 0x20 || unit == 0x7F)
}

fn has_ads_colon(path: &Path) -> bool {
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    let skip = if units.len() >= 2
        && units[0] < 128
        && (units[0] as u8).is_ascii_alphabetic()
        && units[1] == u16::from(b':')
    {
        2
    } else {
        0
    };
    units[skip..].contains(&u16::from(b':'))
}

fn is_drive_rooted(path: &Path) -> bool {
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    units.len() >= 3
        && units[0] < 128
        && (units[0] as u8).is_ascii_alphabetic()
        && units[1] == u16::from(b':')
        && (units[2] == u16::from(b'\\') || units[2] == u16::from(b'/'))
}

fn is_safe_syntactic_local_path(path: &Path) -> bool {
    if path.as_os_str().is_empty() || has_control_or_nul(path.as_os_str()) {
        return false;
    }
    let clean = regular_path(path);
    if !is_drive_rooted(&clean) || has_ads_colon(&clean) {
        return false;
    }
    !clean
        .components()
        .any(|component| matches!(component, Component::ParentDir))
}

/// Canonicalize and validate that `path` points to a non-empty local regular
/// file (no UNC shares, Windows device namespaces, or Alternate Data Streams).
pub fn validate_local_file(path: &Path, max_bytes: Option<u64>) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        bail!("File path is empty");
    }
    if has_control_or_nul(path.as_os_str()) {
        bail!("File path contains invalid control characters");
    }
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    const DEVICE: &[u16] = &[92, 92, 46, 92];
    const VERBATIM_UNC: &[u16] = &[92, 92, 63, 92, 85, 78, 67, 92];
    const DOUBLE_SLASH: &[u16] = &[92, 92];
    if units.starts_with(DEVICE)
        || units.starts_with(VERBATIM_UNC)
        || units.starts_with(DOUBLE_SLASH) && !units.starts_with(&[92, 92, 63, 92])
    {
        bail!("Network and device paths are not supported");
    }
    let stripped_input = regular_path(path);
    if has_ads_colon(&stripped_input) {
        bail!("Alternate data streams are not allowed");
    }
    let canonical = fs::canonicalize(path)
        .with_context(|| format!("The file is unavailable: {}", path.display()))?;
    let canon_units: Vec<_> = canonical.as_os_str().encode_wide().collect();
    if canon_units.starts_with(VERBATIM_UNC) {
        bail!(
            "Network or cloud-mounted (UNC) paths are not supported. Copy the file to a local drive first."
        );
    }
    let clean = regular_path(&canonical);
    if !is_drive_rooted(&clean) || has_ads_colon(&clean) {
        bail!("Only local drive file paths are supported");
    }
    let meta = fs::metadata(&canonical)
        .with_context(|| format!("Cannot read file metadata: {}", clean.display()))?;
    if !meta.is_file() {
        bail!("The selected path is not a regular file");
    }
    if meta.len() == 0 {
        bail!("The file is empty");
    }
    if let Some(limit) = max_bytes
        && meta.len() > limit
    {
        bail!("File exceeds the maximum allowed size of {limit} bytes");
    }
    let clean_len = clean.as_os_str().encode_wide().count();
    if clean_len >= 259 {
        Ok(canonical)
    } else {
        Ok(clean)
    }
}

/// Validate that a thumbnail path stays strictly inside `<config_dir>/thumbnails`.
pub fn validate_thumbnail_path(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || has_control_or_nul(path.as_os_str()) {
        return None;
    }
    let thumb_dir = config_dir().ok()?.join("thumbnails");
    let file_name = path.file_name()?;
    let ext = path.extension().and_then(|e| e.to_str())?;
    if !matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg") {
        return None;
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let candidate = thumb_dir.join(file_name);
    let norm_path = regular_path(path).to_string_lossy().into_owned();
    let norm_candidate = regular_path(&candidate).to_string_lossy().into_owned();
    if !norm_path.eq_ignore_ascii_case(&norm_candidate) {
        return None;
    }
    if candidate.exists() {
        let canon_dir = fs::canonicalize(&thumb_dir).ok()?;
        let canon_file = fs::canonicalize(&candidate).ok()?;
        if canon_file.parent()? != canon_dir.as_path() || !fs::metadata(&canon_file).ok()?.is_file()
        {
            return None;
        }
    }
    Some(candidate)
}

/// Resolve a trusted Windows executable inside `%SystemRoot%\System32` or `%SystemRoot%`.
pub fn system_executable(name: &str) -> Result<PathBuf> {
    if name.is_empty() || name.contains(['\\', '/', ':', '\0']) || name == "." || name == ".." {
        bail!("Invalid system executable name");
    }
    let root = std::env::var_os("SystemRoot").context("SystemRoot is unavailable")?;
    let root_path = PathBuf::from(&root);
    if !root_path.is_dir() {
        bail!("SystemRoot directory is invalid");
    }
    for candidate in [root_path.join("System32").join(name), root_path.join(name)] {
        if let Ok(validated) = validate_local_file(&candidate, None) {
            return Ok(validated);
        }
    }
    bail!("Windows system executable {name} is unavailable")
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Telemetry {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub vram_mb: Option<f64>,
    pub ram_mb: Option<f64>,
    pub audio: [f32; 4],
    pub status: String,
    pub error: Option<String>,
    #[serde(default)]
    pub gpu_name: String,
    #[serde(default)]
    pub monitor_hz: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum CatalogDownloadState {
    Downloading { done: u64, total: u64 },
    Verifying,
    Importing,
    Failed { message: String },
}

impl CatalogDownloadState {
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Failed { .. })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CatalogDownloadEntry {
    pub id: String,
    pub title: String,
    pub state: CatalogDownloadState,
}

pub fn catalog_item_in_library(library: &[Wallpaper], item_id: &str, item_title: &str) -> bool {
    library.iter().any(|w| {
        if w.id.contains(item_id) || w.title.eq_ignore_ascii_case(item_title) {
            return true;
        }
        w.path
            .as_deref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case(item_id))
    })
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    pub config: Config,
    pub displays: Vec<Display>,
    pub telemetry: Telemetry,
    pub startup: bool,
    #[serde(default)]
    pub catalog_downloads: Vec<CatalogDownloadEntry>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClockSettings {
    pub show: bool,
    pub clock_24h: bool,
    pub show_date: bool,
    pub show_seconds: bool,
    pub position: ClockPosition,
    pub layer: ClockLayer,
    pub style: ClockStyle,
    pub accent_tint: bool,
    pub scale: f32,
    pub opacity: f32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PerfSettings {
    pub profile: PerformanceProfile,
    pub fps: Fps,
    pub render_scale: u8,
    pub shader_quality: ShaderQuality,
    pub memory_saver: bool,
    pub pause_fullscreen: bool,
    pub pause_maximized: bool,
    pub pause_battery: bool,
    pub gpu_pause_threshold: u8,
    pub process_priority: ProcessPriority,
    pub hardware_decode: bool,
    pub ram_cache_limit: RamCacheLimit,
    pub full_resolution: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Command {
    Status,
    Apply { id: String, display: String },
    Import(Vec<PathBuf>),
    ImportKwallFolder(PathBuf),
    ImportWebFolder(PathBuf),
    ImportUrl(String),
    DownloadCatalog(catalog::CatalogItem),
    DismissCatalogError(String),
    Rename { id: String, title: String },
    Favorite(String),
    Remove(String),
    Pause(bool),
    Next,
    Random,
    SetVolume(u8),
    SetMuted(bool),
    SetFps(Fps),
    SetScaling(Scaling),
    SetAudio(bool),
    SetAudioGain(f32),
    SetShaderSpeed(f32),
    SetShaderColor([u8; 3]),
    SetStartup(bool),
    SetHotkey(bool),
    SetHotkeyPreset(HotkeyPreset),
    SetTheme(ThemeMode),
    SetAccent(AccentColor),
    SetAutoRotate(u32),
    SetShuffle(bool),
    SetFullResolution(bool),
    SetMouseInteractive(bool),
    SetCleanWebMode(bool),
    OpenWebSettings(String),
    SetKwallMood(KwallMood),
    SetClock(ClockSettings),
    SetPerformance(PerfSettings),
    TrimMemoryNow,
    SetVisuals {
        brightness: f32,
        contrast: f32,
        saturation: f32,
        hue_shift: f32,
        blur: f32,
        vignette: f32,
    },
    ResetVisuals,
    SetFullscreenPause(bool),
    SetBatteryPause(bool),
    SetAutoUpdate(bool),
    SetDiagnostics(bool),
    DismissDiagnosticsPrompt,
    ClearAssignment(String),
    Exit,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Reply {
    pub snapshot: Snapshot,
    pub message: Option<String>,
    pub error: Option<String>,
}

fn pipe_name() -> Result<String> {
    let name = std::env::var("KINETIK_PIPE_NAME").unwrap_or_else(|_| PIPE_NAME.to_string());
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
        || name.contains("..")
    {
        bail!("Invalid KINETIK_PIPE_NAME");
    }
    Ok(name)
}

pub fn listen() -> Result<interprocess::local_socket::Listener> {
    Ok(ListenerOptions::new()
        .name(pipe_name()?.to_ns_name::<GenericNamespaced>()?)
        .create_sync()?)
}

pub fn send(command: &Command) -> Result<Reply> {
    let name = pipe_name()?.to_ns_name::<GenericNamespaced>()?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    let stream = loop {
        match Stream::connect(name.clone()) {
            Ok(stream) => break stream,
            Err(error)
                if (error.raw_os_error() == Some(231)
                    || error.kind() == std::io::ErrorKind::WouldBlock)
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error.into()),
        }
    };
    write_message(&stream, command)?;
    read_message(&stream)
}

pub fn read_message<T: DeserializeOwned>(stream: &Stream) -> Result<T> {
    let mut line = Vec::new();
    BufReader::new(stream.take(MAX_MESSAGE)).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        bail!("Incomplete or oversized IPC message");
    }
    Ok(serde_json::from_slice(&line)?)
}

pub fn write_message<T: Serialize>(mut stream: &Stream, message: &T) -> Result<()> {
    let mut data = serde_json::to_vec(message)?;
    if data.len() as u64 >= MAX_MESSAGE {
        bail!("IPC message exceeds the size limit");
    }
    data.push(b'\n');
    stream.write_all(&data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn safe_id_and_regular_path() {
        assert!(validate_safe_id("wall-123_abc"));
        assert!(!validate_safe_id(""));
        assert!(!validate_safe_id("../evil"));
        assert!(!validate_safe_id("a/b"));
        assert!(!validate_safe_id("a\\b"));
        assert_eq!(
            regular_path(Path::new(r"\\?\C:\Wallpapers\a.mp4")),
            PathBuf::from(r"C:\Wallpapers\a.mp4")
        );
    }

    #[test]
    fn validate_local_file_rejects_device_unc_and_ads() {
        assert!(validate_local_file(Path::new(""), None).is_err());
        assert!(validate_local_file(Path::new(r"\\.\NUL"), None).is_err());
        assert!(validate_local_file(Path::new(r"\\server\share\a.mp4"), None).is_err());
        assert!(validate_local_file(Path::new(r"C:\test.mp4:stream"), None).is_err());

        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        writeln!(tmp, "hello").unwrap();
        let ok = validate_local_file(tmp.path(), Some(1024)).unwrap();
        assert!(ok.is_file());
        assert!(validate_local_file(tmp.path(), Some(1)).is_err());
    }

    #[test]
    fn config_sanitize_clamps_nan_and_drops_bad_items() {
        let mut config = Config {
            volume: 250,
            audio_gain: f32::NAN,
            shader_speed: f32::INFINITY,
            current: "../bad".into(),
            library: vec![
                Wallpaper {
                    id: "../bad".into(),
                    title: "bad".into(),
                    kind: Kind::Wgsl,
                    path: Some(PathBuf::from(r"C:\good.wgsl")),
                    url: None,
                    favorite: false,
                    width: 1920,
                    height: 1080,
                    fps: None,
                    thumbnail: None,
                },
                Wallpaper {
                    id: "good-1".into(),
                    title: "  Valid  ".into(),
                    kind: Kind::Wgsl,
                    path: Some(PathBuf::from(r"C:\good.wgsl")),
                    url: None,
                    favorite: true,
                    width: 1920,
                    height: 1080,
                    fps: Some(f32::NAN),
                    thumbnail: Some(PathBuf::from(r"C:\Windows\System32\evil.png")),
                },
            ],
            ..Default::default()
        };
        assert!(config.sanitize());
        assert_eq!(config.volume, 100);
        assert_eq!(config.audio_gain, 1.0);
        assert_eq!(config.shader_speed, 1.0);
        assert!(config.current.is_empty());
        assert_eq!(config.library.len(), 1);
        assert_eq!(config.library[0].title, "Valid");
        assert_eq!(config.library[0].fps, None);
        assert_eq!(config.library[0].thumbnail, None);
    }

    #[test]
    fn hlsl_validation_blocks_includes_and_nulls() {
        assert!(
            shaders::validate_hlsl_source("float4 fs_main() : SV_Target { return 0; }").is_ok()
        );
        assert!(shaders::validate_hlsl_source("  #include \"C:/secret.txt\"").is_err());
        assert!(shaders::validate_hlsl_source("float4 x;\0").is_err());
        assert!(shaders::validate_hlsl_source("   ").is_err());
        assert_eq!(shaders::ARENA_BUFFER_BYTES, 1040);
        assert!(!shaders::uses_arena_buffer(
            "cbuffer M7Uniforms : register(b0) { float4 v; };"
        ));
        assert!(shaders::uses_arena_buffer(
            "cbuffer M7Arena : register(b1) { float4 hero; };"
        ));
    }

    #[test]
    fn config_defaults_and_config_path() {
        let cfg = Config::default();
        assert!(!cfg.seeded_examples);
        let parsed: Config = serde_json::from_str("{}").unwrap();
        assert!(!parsed.seeded_examples);
        let path = config_path().unwrap();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("config.json")
        );
    }

    #[test]
    fn find_precompiled_spirv_validates_sibling_spv() {
        let dir = tempfile::tempdir().unwrap();
        let hlsl = dir.path().join("example.hlsl");
        fs::write(&hlsl, "float4 fs_main() : SV_Target { return 0; }").unwrap();
        assert!(shaders::find_precompiled_spirv(&hlsl).is_none());

        let spv = dir.path().join("example.spv");
        // Too short (< 20 bytes)
        fs::write(&spv, &0x0723_0203u32.to_le_bytes()).unwrap();
        assert!(shaders::find_precompiled_spirv(&hlsl).is_none());

        // Wrong magic
        let mut bad_magic = vec![0u8; 20];
        bad_magic[..4].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        fs::write(&spv, &bad_magic).unwrap();
        assert!(shaders::find_precompiled_spirv(&hlsl).is_none());

        // Unaligned length
        let mut unaligned = vec![0u8; 21];
        unaligned[..4].copy_from_slice(&0x0723_0203u32.to_le_bytes());
        fs::write(&spv, &unaligned).unwrap();
        assert!(shaders::find_precompiled_spirv(&hlsl).is_none());

        // Valid 20-byte SPIR-V header
        let mut valid = vec![0u8; 20];
        valid[..4].copy_from_slice(&0x0723_0203u32.to_le_bytes());
        valid[4..8].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        fs::write(&spv, &valid).unwrap();
        let words = shaders::find_precompiled_spirv(&hlsl).unwrap();
        assert_eq!(words.len(), 5);
        assert_eq!(words[0], 0x0723_0203);
        assert_eq!(words[1], 0x0001_0000);
    }

    #[test]
    fn catalog_item_in_library_matches_id_title_and_file_stem() {
        let library = vec![Wallpaper {
            id: "wall-abc123".into(),
            title: "sharingan-edit-snapyt-app".into(),
            kind: Kind::Mp4,
            path: Some(PathBuf::from(
                r"C:\Users\Demo\AppData\Local\KinetikWall\catalog-downloads\sharingan-edit-snapyt-app.mp4",
            )),
            url: None,
            favorite: false,
            width: 1280,
            height: 720,
            fps: Some(30.0),
            thumbnail: None,
        }];
        assert!(catalog_item_in_library(
            &library,
            "sharingan-edit-snapyt-app",
            "Sharingan Edit SnapYT.App"
        ));
        assert!(catalog_item_in_library(
            &library,
            "other-id",
            "SHARINGAN-EDIT-SNAPYT-APP"
        ));
        assert!(!catalog_item_in_library(&library, "nebula-4k", "Nebula 4K"));
    }

    #[test]
    fn support_report_redacts_username_and_userprofile() {
        let mut snap = Snapshot::default();
        snap.config.library.push(Wallpaper {
            id: "secret-id".into(),
            title: "MyPrivateVideoTitle".into(),
            kind: Kind::Mp4,
            path: Some(PathBuf::from("C:\\SecretFolder\\PrivateMovie.mp4")),
            url: None,
            favorite: false,
            width: 1920,
            height: 1080,
            fps: Some(60.0),
            thumbnail: None,
        });
        snap.telemetry.status = "Wallpaper playing".into();
        let report = build_support_report("0.1.3", Some(&snap));
        assert!(report.contains("App Version : v0.1.3"));
        assert!(!report.contains("MyPrivateVideoTitle"));
        assert!(!report.contains("PrivateMovie.mp4"));
        if let Ok(user) = std::env::var("USERNAME")
            && user.len() >= 2
        {
            assert!(!report.to_lowercase().contains(&user.to_lowercase()));
        }
    }
}
