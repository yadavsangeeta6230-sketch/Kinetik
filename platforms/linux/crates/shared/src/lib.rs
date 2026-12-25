pub mod catalog;
pub mod diagnostics;
pub mod updater;

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ALL_DISPLAYS: &str = "";
pub const RESUME_MESSAGE: &str = "Wallpaper playing";
const MAX_MESSAGE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SHADER_BYTES: u64 = 2 * 1024 * 1024;
const MAX_VIDEO_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Fps {
    #[default]
    Auto,
    Thirty,
    Sixty,
}

impl Fps {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Thirty, Self::Sixty];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Thirty => "30 FPS",
            Self::Sixty => "60 FPS",
        }
    }

    pub fn cap_hz(self) -> u32 {
        match self {
            Self::Auto => 60,
            Self::Thirty => 30,
            Self::Sixty => 60,
        }
    }

    /// Lower default video decode rate on `Auto` to avoid excessive CPU/pipe bandwidth.
    pub fn video_cap_hz(self) -> u32 {
        match self {
            Self::Auto | Self::Thirty => 30,
            Self::Sixty => 60,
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

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Kind {
    Builtin,
    Wgsl,
    Glsl,
    Mp4,
    Webm,
    Mkv,
}

impl Kind {
    pub fn from_path(path: &Path) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "wgsl" => Ok(Self::Wgsl),
            "glsl" | "frag" => Ok(Self::Glsl),
            "mp4" => Ok(Self::Mp4),
            "webm" => Ok(Self::Webm),
            "mkv" => Ok(Self::Mkv),
            _ => bail!("Choose an MP4, WebM, MKV, WGSL, or GLSL file."),
        }
    }

    pub fn shader(self) -> bool {
        matches!(self, Self::Builtin | Self::Wgsl | Self::Glsl)
    }

    pub fn video(self) -> bool {
        matches!(self, Self::Mp4 | Self::Webm | Self::Mkv)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "Built-in",
            Self::Wgsl => "WGSL",
            Self::Glsl => "GLSL",
            Self::Mp4 => "MP4",
            Self::Webm => "WebM",
            Self::Mkv => "MKV",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DisplayServer {
    WaylandLayerShell,
    GnomeWayland,
    X11,
    Headless,
}

impl DisplayServer {
    pub fn detect() -> Self {
        let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        Self::detect_from_env(&session, &desktop, has_wayland, has_x11)
    }

    pub fn detect_from_env(
        session_type: &str,
        desktop: &str,
        has_wayland: bool,
        has_x11: bool,
    ) -> Self {
        let session = session_type.to_ascii_lowercase();
        let desktop = desktop.to_ascii_lowercase();
        if (session == "wayland" || has_wayland) && session != "x11" {
            if desktop.contains("gnome") && !desktop.contains("pop") {
                return Self::GnomeWayland;
            }
            return Self::WaylandLayerShell;
        }
        if has_x11 || session == "x11" {
            return Self::X11;
        }
        Self::Headless
    }

    pub fn os_tag(self) -> &'static str {
        match self {
            Self::WaylandLayerShell | Self::GnomeWayland => "wayland",
            Self::X11 => "x11",
            Self::Headless => "headless",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WaylandLayerShell => "Wayland (wlr-layer-shell)",
            Self::GnomeWayland => "GNOME Wayland (needs helper)",
            Self::X11 => "X11 (EWMH Desktop)",
            Self::Headless => "No display detected",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DisplayInfo {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub primary: bool,
}

impl DisplayInfo {
    pub fn label(&self) -> String {
        if self.primary {
            format!("{} ({}x{} Primary)", self.name, self.width, self.height)
        } else {
            format!("{} ({}x{})", self.name, self.width, self.height)
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Wallpaper {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub path: Option<PathBuf>,
    pub shader_id: Option<String>,
    pub favorite: bool,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f32>,
    pub thumbnail: Option<PathBuf>,
}

impl Wallpaper {
    pub fn resolution(&self) -> String {
        if self.kind.shader() {
            "Native".to_owned()
        } else if self.width > 0 && self.height > 0 {
            format!("{}x{}", self.width, self.height)
        } else {
            "Unknown".to_owned()
        }
    }

    pub fn frame_rate(&self) -> String {
        match self.fps {
            Some(fps) if fps.is_finite() && fps > 0.0 => format!("{} FPS", fps.round() as u32),
            _ => "Auto".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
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
    pub pause_fullscreen: bool,
    pub pause_battery: bool,
    pub diagnostics_enabled: bool,
    pub diagnostics_prompt_shown: bool,
    #[serde(default = "default_true")]
    pub auto_update: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            library: builtin_wallpapers(),
            current: "ronin_storm".to_owned(),
            assignments: BTreeMap::new(),
            paused: false,
            muted: true,
            volume: 60,
            fps: Fps::Auto,
            scaling: Scaling::Fill,
            audio_reactive: false,
            audio_gain: 1.0,
            shader_speed: 1.0,
            shader_color: [255, 255, 255],
            pause_fullscreen: true,
            pause_battery: true,
            diagnostics_enabled: false,
            diagnostics_prompt_shown: false,
            auto_update: true,
        }
    }
}

pub fn builtin_wallpapers() -> Vec<Wallpaper> {
    [
        ("ronin_storm", "Ronin Storm"),
        ("void_singularity", "Void Singularity"),
        ("koi_eclipse", "Koi Eclipse"),
    ]
    .into_iter()
    .map(|(id, title)| Wallpaper {
        id: id.to_owned(),
        title: title.to_owned(),
        kind: Kind::Builtin,
        path: None,
        shader_id: Some(id.to_owned()),
        favorite: false,
        width: 1920,
        height: 1080,
        fps: None,
        thumbnail: None,
    })
    .collect()
}

impl Config {
    pub fn wallpaper(&self, id: &str) -> Option<&Wallpaper> {
        self.library.iter().find(|item| item.id == id)
    }

    pub fn assigned(&self, display_id: &str) -> &str {
        self.assignments
            .get(display_id)
            .map(String::as_str)
            .unwrap_or(self.current.as_str())
    }

    pub fn sanitize(&mut self) -> bool {
        let mut changed = false;
        let vol = self.volume.min(100);
        if vol != self.volume {
            self.volume = vol;
            changed = true;
        }
        let gain = if self.audio_gain.is_finite() {
            self.audio_gain.clamp(0.0, 3.0)
        } else {
            1.0
        };
        if (gain - self.audio_gain).abs() > f32::EPSILON || !self.audio_gain.is_finite() {
            self.audio_gain = gain;
            changed = true;
        }
        let speed = if self.shader_speed.is_finite() {
            self.shader_speed.clamp(0.1, 3.0)
        } else {
            1.0
        };
        if (speed - self.shader_speed).abs() > f32::EPSILON || !self.shader_speed.is_finite() {
            self.shader_speed = speed;
            changed = true;
        }
        let before = self.library.len();
        self.library.retain_mut(|item| {
            if item.kind == Kind::Builtin
                && matches!(
                    item.id.as_str(),
                    "anime_multiverse" | "nebula_drift" | "synthwave_grid"
                )
            {
                return false;
            }
            if !validate_safe_id(&item.id) {
                return false;
            }
            let title: String = item.title.trim().chars().take(100).collect();
            if title.is_empty() {
                return false;
            }
            if title != item.title {
                item.title = title;
                changed = true;
            }
            if item.kind != Kind::Builtin {
                let Some(path) = item.path.as_deref() else {
                    return false;
                };
                if !is_safe_syntactic_path(path) || Kind::from_path(path).ok() != Some(item.kind) {
                    return false;
                }
            }
            true
        });
        if self.library.len() != before {
            changed = true;
        }
        for builtin in builtin_wallpapers() {
            if !self.library.iter().any(|item| item.id == builtin.id) {
                self.library.push(builtin);
                changed = true;
            }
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
            self.current = "ronin_storm".to_owned();
            changed = true;
        }
        changed
    }

    pub fn load() -> Result<Self> {
        let path = config_path()?;
        let mut config = match File::open(&path) {
            Ok(file) => {
                if file.metadata().is_ok_and(|m| m.len() > 16 * 1024 * 1024) {
                    let _ = fs::copy(&path, path.with_extension("json.corrupt"));
                    Self::default()
                } else {
                    match serde_json::from_reader(file) {
                        Ok(cfg) => cfg,
                        Err(_) => {
                            let _ = fs::copy(&path, path.with_extension("json.corrupt"));
                            Self::default()
                        }
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => return Err(err).with_context(|| format!("Open {}", path.display())),
        };
        if config.sanitize() {
            config.save()?;
        }
        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        let dir = config_dir()?;
        fs::create_dir_all(&dir)?;
        let mut tmp = NamedTempFile::new_in(&dir)?;
        serde_json::to_writer_pretty(&mut tmp, self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(dir.join("config.json"))?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Telemetry {
    pub status: String,
    pub error: Option<String>,
    pub cpu: Option<f64>,
    pub ram_mb: Option<f64>,
    pub audio: [f32; 4],
    pub display_server: String,
    pub on_battery: bool,
    pub fullscreen_paused: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    pub config: Config,
    pub displays: Vec<DisplayInfo>,
    pub telemetry: Telemetry,
    pub autostart: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Command {
    Status,
    Import(Vec<PathBuf>),
    Apply { id: String, display: String },
    ClearAssignment(String),
    Favorite(String),
    Rename { id: String, title: String },
    Remove(String),
    Pause(bool),
    SetMuted(bool),
    SetVolume(u8),
    SetFps(Fps),
    SetScaling(Scaling),
    SetAudio(bool),
    SetAudioGain(f32),
    SetShaderSpeed(f32),
    SetShaderColor([u8; 3]),
    SetFullscreenPause(bool),
    SetBatteryPause(bool),
    SetAutostart(bool),
    SetDiagnostics(bool),
    DismissDiagnosticsPrompt,
    SetAutoUpdate(bool),
    NextWallpaper,
    Exit,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Reply {
    pub snapshot: Snapshot,
    pub message: Option<String>,
    pub error: Option<String>,
}

pub fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("M7WALL_CONFIG_DIR")
        && !dir.is_empty()
    {
        return Ok(PathBuf::from(dir));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Ok(PathBuf::from(xdg).join("m7wall"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".config").join("m7wall"))
}

pub fn config_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.json"))
}

pub fn logs_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("logs"))
}

pub fn thumbnails_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("thumbnails"))
}

pub fn socket_path() -> Result<PathBuf> {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR")
        && !runtime.is_empty()
    {
        return Ok(PathBuf::from(runtime).join("m7wall.sock"));
    }
    Ok(config_dir()?.join("m7wall.sock"))
}

pub fn append_log(file_name: &str, level: &str, message: &str) {
    if file_name.is_empty() || file_name.contains(['/', '\\', '\0']) {
        return;
    }
    let Ok(dir) = logs_dir() else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(file_name);
    if fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000) {
        let _ = fs::rename(&path, dir.join(format!("{file_name}.old")));
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{secs}] [{level}] {}", message.replace('\n', " "));
    }
}

pub fn validate_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn has_control_or_nul(path: &Path) -> bool {
    path.to_string_lossy()
        .chars()
        .any(|ch| ch < ' ' || ch == '\x7f')
}

fn is_safe_syntactic_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !has_control_or_nul(path)
        && path.is_absolute()
        && !path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
}

pub fn validate_local_file(path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        bail!("File path is empty");
    }
    if has_control_or_nul(path) {
        bail!("File path contains invalid control characters");
    }
    let kind = Kind::from_path(path)?;
    let canonical = fs::canonicalize(path)
        .with_context(|| format!("The file is unavailable: {}", path.display()))?;
    let meta = fs::metadata(&canonical)
        .with_context(|| format!("Cannot read metadata for {}", canonical.display()))?;
    if !meta.is_file() {
        bail!("Selected path is not a regular file");
    }
    if meta.len() == 0 {
        bail!("Selected file is empty");
    }
    let limit = if kind.shader() {
        MAX_SHADER_BYTES
    } else {
        MAX_VIDEO_BYTES
    };
    if meta.len() > limit {
        bail!("File exceeds the maximum allowed size of {limit} bytes");
    }
    Ok(canonical)
}

pub fn redact_user_paths(raw: &str) -> String {
    let mut text = raw.to_owned();
    if let Ok(home) = std::env::var("HOME")
        && home.len() >= 2
    {
        text = text.replace(&home, "~");
    }
    if let Ok(user) = std::env::var("USER")
        && user.len() >= 2
    {
        text = text.replace(&user, "<user>");
    }
    text
}

fn os_release_pretty_name() -> String {
    let Ok(text) = fs::read_to_string("/etc/os-release") else {
        return "Linux".to_owned();
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
            let trimmed = rest.trim().trim_matches('"').trim();
            if !trimmed.is_empty() {
                return trimmed.chars().take(80).collect();
            }
        }
    }
    "Linux".to_owned()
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

pub fn build_support_report(snapshot: Option<&Snapshot>) -> String {
    let mut out = String::new();
    out.push_str("M7Wallpaper Linux Diagnostic Report\n");
    out.push_str("===================================\n");
    out.push_str(&format!("App Version : v{APP_VERSION}\n"));
    out.push_str(&format!("OS          : {}\n", os_release_pretty_name()));
    out.push_str(&format!("Arch        : {}\n", std::env::consts::ARCH));
    out.push_str(&format!(
        "Display     : {}\n",
        DisplayServer::detect().label()
    ));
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
            "Settings    : fps={:?}, scaling={:?}, paused={}, audio={}, auto_update={}, library={}\n",
            snap.config.fps,
            snap.config.scaling,
            snap.config.paused,
            snap.config.audio_reactive,
            snap.config.auto_update,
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
                        "{}x{} @ {:.1}x{}",
                        d.width,
                        d.height,
                        d.scale,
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
        for name in ["daemon.log", "studio.log"] {
            let lines = tail_log_lines(&dir.join(name), 25);
            out.push_str(&format!("\n--- {name} (last {} lines) ---\n", lines.len()));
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
    redact_user_paths(&out)
}

// Inside an AppImage the daemon lives in a temporary mount that disappears on
// exit, so autostart must point at the AppImage itself.
fn autostart_exec_line(daemon_exe: &Path) -> String {
    if let Some(image) = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
    {
        return format!(
            "\"{}\" --daemon",
            image.to_string_lossy().replace('"', "\\\"")
        );
    }
    format!("\"{}\"", daemon_exe.to_string_lossy().replace('"', "\\\""))
}

pub fn autostart_path() -> Result<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Ok(PathBuf::from(xdg).join("autostart").join("m7wall.desktop"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home)
        .join(".config")
        .join("autostart")
        .join("m7wall.desktop"))
}

pub fn autostart_enabled() -> bool {
    autostart_path().is_ok_and(|path| path.is_file())
}

pub fn set_autostart(daemon_exe: Option<&Path>) -> Result<()> {
    let path = autostart_path()?;
    match daemon_exe {
        Some(exe) => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let entry = format!(
                "[Desktop Entry]\n\
                 Type=Application\n\
                 Name=M7Wallpaper Daemon\n\
                 Exec={}\n\
                 Terminal=false\n\
                 X-GNOME-Autostart-enabled=true\n",
                autostart_exec_line(exe)
            );
            fs::write(&path, entry)?;
        }
        None => {
            if path.exists() {
                fs::remove_file(&path)?;
            }
        }
    }
    Ok(())
}

pub fn listen_ipc() -> Result<UnixListener> {
    let path = socket_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    let listener =
        UnixListener::bind(&path).with_context(|| format!("Bind IPC socket {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(listener)
}

pub fn write_ipc_json<T: Serialize>(stream: &mut UnixStream, value: &T) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    stream.flush()?;
    Ok(())
}

pub fn read_ipc_json<T: for<'de> Deserialize<'de>>(stream: &mut UnixStream) -> Result<T> {
    let mut line = String::new();
    let mut reader = BufReader::new(stream.take(MAX_MESSAGE_BYTES));
    reader.read_line(&mut line)?;
    if line.trim().is_empty() {
        bail!("Empty IPC message");
    }
    Ok(serde_json::from_str(&line)?)
}

pub fn send_command(command: &Command) -> Result<Reply> {
    let path = socket_path()?;
    let mut stream = UnixStream::connect(&path)
        .with_context(|| format!("Connect to daemon socket {}", path.display()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    write_ipc_json(&mut stream, command)?;
    read_ipc_json(&mut stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_linux_display_servers() {
        assert_eq!(
            DisplayServer::detect_from_env("wayland", "Hyprland", true, false),
            DisplayServer::WaylandLayerShell
        );
        assert_eq!(
            DisplayServer::detect_from_env("wayland", "KDE", true, true),
            DisplayServer::WaylandLayerShell
        );
        assert_eq!(
            DisplayServer::detect_from_env("wayland", "ubuntu:GNOME", true, true),
            DisplayServer::GnomeWayland
        );
        assert_eq!(
            DisplayServer::detect_from_env("x11", "XFCE", false, true),
            DisplayServer::X11
        );
        assert_eq!(
            DisplayServer::detect_from_env("", "", false, false),
            DisplayServer::Headless
        );
    }

    #[test]
    fn config_sanitize_clamps_and_restores_builtins() {
        let mut cfg = Config {
            library: Vec::new(),
            current: "missing".to_owned(),
            volume: 250,
            audio_gain: f32::NAN,
            shader_speed: 9.0,
            ..Default::default()
        };
        assert!(cfg.sanitize());
        assert_eq!(cfg.volume, 100);
        assert_eq!(cfg.audio_gain, 1.0);
        assert_eq!(cfg.shader_speed, 3.0);
        assert_eq!(cfg.current, "ronin_storm");
        assert_eq!(cfg.library.len(), 3);
    }

    #[test]
    fn kind_accepts_linux_video_and_shader_extensions() {
        assert_eq!(Kind::from_path(Path::new("/a/b.mp4")).unwrap(), Kind::Mp4);
        assert_eq!(Kind::from_path(Path::new("/a/b.WGSL")).unwrap(), Kind::Wgsl);
        assert_eq!(Kind::from_path(Path::new("/a/b.frag")).unwrap(), Kind::Glsl);
        assert!(Kind::from_path(Path::new("/a/b.exe")).is_err());
    }
}
