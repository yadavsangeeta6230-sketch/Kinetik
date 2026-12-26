#![windows_subsystem = "windows"]

use std::{
    fs::{self, File},
    io::{self, Cursor},
    os::windows::process::CommandExt,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Image, Mesh, Painter, Rect, Sense,
    Stroke, StrokeKind, TextEdit, Ui, Vec2, ViewportCommand, pos2, vec2,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND},
        Graphics::Dwm::{
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE,
            REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW,
            RegSetValueExW,
        },
    },
    core::{PCWSTR, w},
};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const PAYLOAD_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zip"));
const LOGO_PNG: &[u8] = include_bytes!("../../../assets/brand/kinetik_logo_512.png");
const UNINSTALL_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\KinetikWall";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const BG_DARK: Color32 = Color32::from_rgb(15, 12, 10);
const PANEL_DARK: Color32 = Color32::from_rgb(26, 20, 15);
const EDGE_AMBER: Color32 = Color32::from_rgb(82, 58, 34);
const TEXT: Color32 = Color32::from_rgb(248, 244, 238);
const MUTED: Color32 = Color32::from_rgb(180, 168, 152);
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const AMBER_DEEP: Color32 = Color32::from_rgb(180, 83, 9);
const EMERALD: Color32 = Color32::from_rgb(16, 185, 129);
const RED_SOFT: Color32 = Color32::from_rgb(248, 113, 113);

#[derive(Clone, Debug)]
struct Args {
    uninstall: bool,
    silent: bool,
    relaunch: bool,
    dir: Option<PathBuf>,
}

impl Args {
    fn parse() -> Self {
        let mut uninstall = false;
        let mut silent = false;
        let mut relaunch = false;
        let mut dir = None;

        let raw: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < raw.len() {
            let arg = raw[i].as_str();
            let lc = arg.to_ascii_lowercase();
            if lc == "--uninstall" || lc == "/uninstall" {
                uninstall = true;
            } else if lc == "--silent" || lc == "/verysilent" || lc == "/silent" || lc == "/suppressmsgboxes" {
                silent = true;
            } else if lc == "--relaunch" || lc == "/relaunchstudio=1" {
                relaunch = true;
            } else if lc == "--dir" || lc == "/dir" {
                if let Some(next) = raw.get(i + 1) {
                    dir = Some(PathBuf::from(next.trim_matches('"')));
                    i += 1;
                }
            } else if let Some(val) = arg.strip_prefix("--dir=") {
                dir = Some(PathBuf::from(val.trim_matches('"')));
            } else if let Some(val) = arg.strip_prefix("/DIR=").or_else(|| arg.strip_prefix("/dir=")) {
                dir = Some(PathBuf::from(val.trim_matches('"')));
            }
            i += 1;
        }
        Self {
            uninstall,
            silent,
            relaunch,
            dir,
        }
    }
}

fn default_install_dir() -> PathBuf {
    if let Some(existing) = read_reg_install_location()
        && !existing.as_os_str().is_empty()
    {
        return existing;
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && !local.is_empty()
    {
        return PathBuf::from(local).join("Programs").join("KinetikWall");
    }
    PathBuf::from("C:\\KinetikWall")
}

fn desktop_shortcut_path() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE")?;
    Some(PathBuf::from(profile).join("Desktop").join("Kinetik Wall.lnk"))
}

fn start_menu_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Kinetik Wall"),
    )
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_reg_install_location() -> Option<PathBuf> {
    let subkey = wide(UNINSTALL_SUBKEY);
    let name = wide("InstallLocation");
    let mut key = HKEY::default();
    // SAFETY: Standard HKCU read-only registry query.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), Some(0), KEY_READ, &mut key)
            != ERROR_SUCCESS
        {
            return None;
        }
        let mut size = 0u32;
        let ok = RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        ) == ERROR_SUCCESS
            && size >= 2;
        if !ok {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let res = RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if res != ERROR_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]).trim().to_owned();
        (!text.is_empty()).then(|| PathBuf::from(text))
    }
}

fn reg_set_sz(key: HKEY, name: &str, value: &str) {
    let n = wide(name);
    let v = wide(value);
    // SAFETY: Valid null-terminated UTF-16 buffers written to open HKCU key.
    unsafe {
        let _ = RegSetValueExW(
            key,
            PCWSTR(n.as_ptr()),
            Some(0),
            REG_SZ,
            Some(std::slice::from_raw_parts(
                v.as_ptr().cast::<u8>(),
                v.len() * 2,
            )),
        );
    }
}

fn reg_set_dword(key: HKEY, name: &str, value: u32) {
    let n = wide(name);
    // SAFETY: Valid 4-byte DWORD value written to open HKCU key.
    unsafe {
        let _ = RegSetValueExW(
            key,
            PCWSTR(n.as_ptr()),
            Some(0),
            REG_DWORD,
            Some(&value.to_le_bytes()),
        );
    }
}

fn write_uninstall_entry(app_dir: &Path, total_bytes: u64) -> Result<()> {
    let subkey = wide(UNINSTALL_SUBKEY);
    let mut key = HKEY::default();
    // SAFETY: Creates/updates per-user uninstall metadata under HKCU (no admin required).
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        bail!("Could not register Installed Apps entry (code {:?})", status);
    }
    let dir_s = app_dir.to_string_lossy();
    let studio_exe = app_dir.join("kinetikwall-studio.exe");
    let unins_exe = app_dir.join("unins.exe");
    reg_set_sz(key, "DisplayName", "Kinetik Wall");
    reg_set_sz(key, "DisplayVersion", APP_VERSION);
    reg_set_sz(key, "Publisher", "Kinetik Labs");
    reg_set_sz(key, "DisplayIcon", &format!("{},0", studio_exe.display()));
    reg_set_sz(key, "InstallLocation", &dir_s);
    reg_set_sz(
        key,
        "UninstallString",
        &format!("\"{}\" --uninstall", unins_exe.display()),
    );
    reg_set_sz(
        key,
        "QuietUninstallString",
        &format!("\"{}\" --uninstall --silent", unins_exe.display()),
    );
    reg_set_dword(key, "NoModify", 1);
    reg_set_dword(key, "NoRepair", 1);
    let kb = (total_bytes / 1024).min(u32::MAX as u64) as u32;
    reg_set_dword(key, "EstimatedSize", kb.max(1));
    // SAFETY: Paired with RegCreateKeyExW above.
    unsafe {
        let _ = RegCloseKey(key);
    }
    Ok(())
}

fn delete_uninstall_entry() {
    let subkey = wide(UNINSTALL_SUBKEY);
    // SAFETY: Removes our own HKCU uninstall key during uninstall.
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()));
    }
}

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

fn create_shortcut(lnk_path: &Path, target: &Path, args: &str, work_dir: &Path, desc: &str) {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let script = format!(
        "$w=New-Object -ComObject WScript.Shell;\
         $s=$w.CreateShortcut('{}');\
         $s.TargetPath='{}';\
         $s.Arguments='{}';\
         $s.WorkingDirectory='{}';\
         $s.IconLocation='{},0';\
         $s.Description='{}';\
         $s.Save()",
        ps_escape(&lnk_path.to_string_lossy()),
        ps_escape(&target.to_string_lossy()),
        ps_escape(args),
        ps_escape(&work_dir.to_string_lossy()),
        ps_escape(&target.to_string_lossy()),
        ps_escape(desc),
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn stop_running_instances(app_dir: &Path) {
    let daemon = app_dir.join("kinetikwall-daemon.exe");
    if daemon.is_file() {
        let _ = Command::new(&daemon)
            .arg("--exit")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    for proc_name in ["kinetikwall-studio.exe", "kinetikwall-daemon.exe"] {
        let _ = Command::new("taskkill.exe")
            .args(["/F", "/IM", proc_name])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    thread::sleep(Duration::from_millis(350));
}

#[derive(Clone)]
struct InstallOpts {
    dir: PathBuf,
    desktop_shortcut: bool,
    start_with_windows: bool,
    start_menu_shortcut: bool,
}

enum Progress {
    Status(f32, String),
    Done,
    Error(String),
}

fn perform_install(opts: &InstallOpts, mut on_progress: impl FnMut(f32, String)) -> Result<()> {
    on_progress(0.05, "Preparing installation folder…".into());
    stop_running_instances(&opts.dir);
    fs::create_dir_all(&opts.dir)
        .with_context(|| format!("Cannot create {}", opts.dir.display()))?;

    let cursor = Cursor::new(PAYLOAD_ZIP);
    let mut archive = zip::ZipArchive::new(cursor).context("Corrupted installer payload")?;
    let total = archive.len().max(1);
    let mut total_bytes = 0u64;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let raw_name = entry.name().replace('\\', "/");
        let rel = Path::new(&raw_name);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
        {
            continue;
        }
        let out_path = opts.dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&out_path)
                .with_context(|| format!("Could not write {}", out_path.display()))?;
            let copied = io::copy(&mut entry, &mut out)?;
            total_bytes = total_bytes.saturating_add(copied);
        }
        let frac = 0.08 + 0.68 * ((i + 1) as f32 / total as f32);
        let short = rel
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file");
        on_progress(frac, format!("Installing {short} ({}/{})…", i + 1, total));
    }

    on_progress(0.80, "Copying uninstaller…".into());
    if let Ok(self_exe) = std::env::current_exe() {
        let unins = opts.dir.join("unins.exe");
        if self_exe != unins {
            let _ = fs::copy(&self_exe, &unins);
            if let Ok(m) = fs::metadata(&unins) {
                total_bytes = total_bytes.saturating_add(m.len());
            }
        }
    }

    let studio = opts.dir.join("kinetikwall-studio.exe");
    let daemon = opts.dir.join("kinetikwall-daemon.exe");
    let unins = opts.dir.join("unins.exe");

    on_progress(0.86, "Creating shortcuts…".into());
    if opts.desktop_shortcut
        && let Some(lnk) = desktop_shortcut_path()
    {
        create_shortcut(&lnk, &studio, "", &opts.dir, "Kinetik Wall — Live Wallpapers");
    }
    if opts.start_menu_shortcut
        && let Some(sm) = start_menu_dir()
    {
        create_shortcut(
            &sm.join("Kinetik Wall.lnk"),
            &studio,
            "",
            &opts.dir,
            "Kinetik Wall — Live Wallpapers",
        );
        create_shortcut(
            &sm.join("Uninstall Kinetik Wall.lnk"),
            &unins,
            "--uninstall",
            &opts.dir,
            "Uninstall Kinetik Wall",
        );
    }

    on_progress(0.92, "Configuring Windows startup…".into());
    if opts.start_with_windows && daemon.is_file() {
        let _ = Command::new(&daemon)
            .arg("--enable-startup")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else if daemon.is_file() {
        let _ = Command::new(&daemon)
            .arg("--disable-startup")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    on_progress(0.96, "Registering application…".into());
    write_uninstall_entry(&opts.dir, total_bytes)?;
    on_progress(1.0, "Installation complete.".into());
    Ok(())
}

fn remove_dir_except_self(dir: &Path, self_exe: Option<&Path>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if self_exe.is_some_and(|me| p.eq(me)) {
            continue;
        }
        if p.is_dir() {
            remove_dir_except_self(&p, self_exe);
            let _ = fs::remove_dir(&p);
        } else {
            let _ = fs::remove_file(&p);
        }
    }
}

fn perform_uninstall(app_dir: &Path, mut on_progress: impl FnMut(f32, String)) -> Result<()> {
    on_progress(0.15, "Stopping Kinetik Wall…".into());
    stop_running_instances(app_dir);

    on_progress(0.35, "Removing startup entry…".into());
    let daemon = app_dir.join("kinetikwall-daemon.exe");
    if daemon.is_file() {
        let _ = Command::new(&daemon)
            .arg("--disable-startup")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    on_progress(0.55, "Removing shortcuts & registry entry…".into());
    if let Some(lnk) = desktop_shortcut_path() {
        let _ = fs::remove_file(lnk);
    }
    if let Some(sm) = start_menu_dir() {
        let _ = fs::remove_dir_all(sm);
    }
    delete_uninstall_entry();

    on_progress(0.78, "Deleting application files…".into());
    let self_exe = std::env::current_exe().ok();
    remove_dir_except_self(app_dir, self_exe.as_deref());

    // Schedule clean removal of unins.exe and the empty install folder after exit.
    let dir_str = app_dir.to_string_lossy();
    let cmd = format!(
        "ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"",
        dir_str.replace('"', "")
    );
    let _ = Command::new("cmd.exe")
        .args(["/C", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    on_progress(1.0, "Uninstall complete.".into());
    Ok(())
}

fn launch_studio(app_dir: &Path) {
    let studio = app_dir.join("kinetikwall-studio.exe");
    if studio.is_file() {
        let _ = Command::new(studio)
            .current_dir(app_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

enum Screen {
    Configure,
    Running { fraction: f32, status: String },
    Done,
    Error(String),
    ConfirmUninstall,
    Uninstalled,
}

struct WizardApp {
    uninstall_mode: bool,
    dir_text: String,
    desktop_shortcut: bool,
    start_with_windows: bool,
    start_menu_shortcut: bool,
    launch_after: bool,
    screen: Screen,
    rx: Option<mpsc::Receiver<Progress>>,
}

impl WizardApp {
    fn new(args: &Args) -> Self {
        let install_dir = args
            .dir
            .clone()
            .or_else(|| {
                if args.uninstall {
                    std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(Path::to_path_buf))
                } else {
                    None
                }
            })
            .unwrap_or_else(default_install_dir);
        Self {
            uninstall_mode: args.uninstall,
            dir_text: install_dir.to_string_lossy().into_owned(),
            desktop_shortcut: true,
            start_with_windows: true,
            start_menu_shortcut: true,
            launch_after: true,
            screen: if args.uninstall {
                Screen::ConfirmUninstall
            } else {
                Screen::Configure
            },
            rx: None,
        }
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        let opts = InstallOpts {
            dir: PathBuf::from(self.dir_text.trim()),
            desktop_shortcut: self.desktop_shortcut,
            start_with_windows: self.start_with_windows,
            start_menu_shortcut: self.start_menu_shortcut,
        };
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.screen = Screen::Running {
            fraction: 0.02,
            status: "Starting installation…".into(),
        };
        let rep = ctx.clone();
        thread::spawn(move || {
            let res = perform_install(&opts, |f, s| {
                let _ = tx.send(Progress::Status(f, s));
                rep.request_repaint();
            });
            match res {
                Ok(()) => {
                    let _ = tx.send(Progress::Done);
                }
                Err(e) => {
                    let _ = tx.send(Progress::Error(format!("{e:#}")));
                }
            }
            rep.request_repaint();
        });
    }

    fn start_uninstall(&mut self, ctx: &egui::Context) {
        let dir = PathBuf::from(self.dir_text.trim());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.screen = Screen::Running {
            fraction: 0.05,
            status: "Preparing uninstall…".into(),
        };
        let rep = ctx.clone();
        thread::spawn(move || {
            let res = perform_uninstall(&dir, |f, s| {
                let _ = tx.send(Progress::Status(f, s));
                rep.request_repaint();
            });
            match res {
                Ok(()) => {
                    let _ = tx.send(Progress::Done);
                }
                Err(e) => {
                    let _ = tx.send(Progress::Error(format!("{e:#}")));
                }
            }
            rep.request_repaint();
        });
    }
}

fn draw_amber_gradient_rect(p: &Painter, r: Rect, radius: u8) {
    p.rect_filled(r, radius, AMBER_DEEP);
    let mut mesh = Mesh::default();
    let steps = 10u32;
    let c = radius as f32;
    for s in 0..=steps {
        let v = s as f32 / steps as f32;
        let d = (c - (v * r.height()).min((1.0 - v) * r.height())).max(0.0);
        let inset = c - (c * c - d * d).max(0.0).sqrt();
        let col = Color32::from_rgb(
            (245.0 * (1.0 - v) + 190.0 * v) as u8,
            (158.0 * (1.0 - v) + 88.0 * v) as u8,
            (11.0 * (1.0 - v) + 10.0 * v) as u8,
        );
        let y = r.top() + v * r.height();
        mesh.colored_vertex(pos2(r.left() + inset, y), col);
        mesh.colored_vertex(pos2(r.right() - inset, y), col);
        if s < steps {
            let i = s * 2;
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 3, i + 2);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.rect_stroke(
        r,
        radius,
        Stroke::new(1.0, Color32::from_white_alpha(45)),
        StrokeKind::Inside,
    );
}

fn draw_sidebar(ui: &mut Ui, r: Rect) {
    let p = ui.painter();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(r.left_top(), Color32::from_rgb(18, 13, 10));
    mesh.colored_vertex(r.right_top(), Color32::from_rgb(22, 15, 11));
    mesh.colored_vertex(r.left_bottom(), Color32::from_rgb(48, 26, 10));
    mesh.colored_vertex(r.right_bottom(), Color32::from_rgb(60, 32, 11));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    p.add(egui::Shape::mesh(mesh));
    p.line_segment(
        [r.right_top(), r.right_bottom()],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 158, 11, 140)),
    );
    let logo_center = pos2(r.center().x, r.top() + 132.0);
    p.circle_filled(logo_center, 66.0, Color32::from_rgba_unmultiplied(245, 158, 11, 26));
    p.circle_filled(logo_center, 52.0, Color32::from_rgba_unmultiplied(245, 158, 11, 34));
    let logo_r = Rect::from_center_size(logo_center, Vec2::splat(92.0));
    Image::from_bytes("bytes://kinetik-installer-logo.png", LOGO_PNG)
        .corner_radius(CornerRadius::same(18))
        .paint_at(ui, logo_r);
    p.text(
        pos2(r.center().x, r.top() + 206.0),
        Align2::CENTER_CENTER,
        "KINETIK WALL",
        FontId::new(16.0, FontFamily::Proportional),
        TEXT,
    );
    p.text(
        pos2(r.center().x, r.top() + 228.0),
        Align2::CENTER_CENTER,
        format!("v{APP_VERSION}"),
        FontId::new(12.0, FontFamily::Proportional),
        AMBER,
    );
    p.text(
        pos2(r.center().x, r.bottom() - 28.0),
        Align2::CENTER_CENTER,
        "by Kinetik Labs",
        FontId::new(11.0, FontFamily::Proportional),
        MUTED,
    );
}

fn primary_btn(ui: &mut Ui, label: &str, w: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    draw_amber_gradient_rect(ui.painter(), r, 7);
    if resp.hovered() {
        ui.painter()
            .rect_filled(r, 7, Color32::from_white_alpha(24));
    }
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(13.5, FontFamily::Proportional),
        Color32::from_rgb(20, 12, 4),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn ghost_btn(ui: &mut Ui, label: &str, w: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    ui.painter().rect(
        r,
        7,
        PANEL_DARK,
        Stroke::new(1.0, EDGE_AMBER),
        StrokeKind::Inside,
    );
    if resp.hovered() {
        ui.painter()
            .rect_filled(r, 7, Color32::from_white_alpha(16));
    }
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(13.0, FontFamily::Proportional),
        TEXT,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl eframe::App for WizardApp {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [15.0 / 255.0, 12.0 / 255.0, 10.0 / 255.0, 1.0]
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut clear_rx = false;
        if let Some(rx) = &self.rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    Progress::Status(fraction, status) => {
                        self.screen = Screen::Running { fraction, status };
                    }
                    Progress::Done => {
                        clear_rx = true;
                        self.screen = if self.uninstall_mode {
                            Screen::Uninstalled
                        } else {
                            Screen::Done
                        };
                    }
                    Progress::Error(e) => {
                        clear_rx = true;
                        self.screen = Screen::Error(e);
                    }
                }
            }
        }
        if clear_rx {
            self.rx = None;
        }
        if matches!(self.screen, Screen::Running { .. }) {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let root = ui.max_rect();
        let p = ui.painter();
        p.rect_filled(root, 0.0, BG_DARK);
        p.rect_stroke(
            root,
            0.0,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 158, 11, 55)),
            StrokeKind::Inside,
        );

        let side_w = if self.uninstall_mode { 0.0 } else { 196.0 };
        if side_w > 0.0 {
            draw_sidebar(ui, Rect::from_min_max(root.min, pos2(root.left() + side_w, root.bottom())));
        }

        let main_r = Rect::from_min_max(pos2(root.left() + side_w, root.top()), root.max);
        let drag_r = Rect::from_min_max(main_r.min, pos2(main_r.right() - 74.0, main_r.top() + 38.0));
        let drag = ui.interact(drag_r, ui.scope_id().with("wiz-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }

        // Minimal frameless window controls (Minimize / Close).
        let min_r = Rect::from_min_size(pos2(main_r.right() - 70.0, main_r.top() + 8.0), vec2(28.0, 24.0));
        let cls_r = Rect::from_min_size(pos2(main_r.right() - 36.0, main_r.top() + 8.0), vec2(28.0, 24.0));
        let min_resp = ui.interact(min_r, ui.scope_id().with("wiz-min"), Sense::click());
        let cls_resp = ui.interact(cls_r, ui.scope_id().with("wiz-cls"), Sense::click());
        if min_resp.hovered() {
            ui.painter().rect_filled(min_r, 5, Color32::from_white_alpha(20));
        }
        if cls_resp.hovered() {
            ui.painter().rect_filled(cls_r, 5, Color32::from_rgb(185, 28, 28));
        }
        ui.painter().text(min_r.center(), Align2::CENTER_CENTER, "—", FontId::proportional(13.0), TEXT);
        ui.painter().text(cls_r.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), TEXT);
        if min_resp.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if cls_resp.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }

        let content = Rect::from_min_max(
            pos2(main_r.left() + 28.0, main_r.top() + 42.0),
            pos2(main_r.right() - 28.0, main_r.bottom() - 24.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(content).id_salt("wiz-body"));
        let ctx = ui.ctx().clone();

        match &mut self.screen {
            Screen::Configure => {
                child.label(egui::RichText::new("Install Kinetik Wall").size(22.0).strong().color(TEXT));
                child.add_space(4.0);
                child.label(
                    egui::RichText::new("Native live wallpapers, frameless interactive WebView2, and Intel UHD optimized playback.")
                        .size(12.0)
                        .color(MUTED),
                );
                child.add_space(22.0);
                child.label(egui::RichText::new("Install location").size(12.5).strong().color(TEXT));
                child.add_space(4.0);
                child.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.dir_text)
                            .desired_width(content.width() - 96.0)
                            .margin(vec2(8.0, 7.0)),
                    );
                    if ghost_btn(ui, "Browse…", 84.0)
                        && let Some(folder) = rfd::FileDialog::new()
                            .set_title("Choose Kinetik Wall install folder")
                            .pick_folder()
                    {
                        self.dir_text = folder.to_string_lossy().into_owned();
                    }
                });
                child.add_space(18.0);
                child.checkbox(
                    &mut self.desktop_shortcut,
                    egui::RichText::new("Create Desktop shortcut").size(13.0).color(TEXT),
                );
                child.add_space(4.0);
                child.checkbox(
                    &mut self.start_with_windows,
                    egui::RichText::new("Start Kinetik Wall with Windows").size(13.0).color(TEXT),
                );
                child.add_space(4.0);
                child.checkbox(
                    &mut self.start_menu_shortcut,
                    egui::RichText::new("Create Start Menu shortcut").size(13.0).color(TEXT),
                );

                let footer_y = content.bottom() - 38.0;
                let mut start = false;
                let mut cancel = false;
                child.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_max(
                        pos2(content.left(), footer_y),
                        content.max,
                    )),
                    |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_btn(ui, "Install", 122.0) && !self.dir_text.trim().is_empty() {
                                start = true;
                            }
                            ui.add_space(8.0);
                            if ghost_btn(ui, "Cancel", 86.0) {
                                cancel = true;
                            }
                        });
                    },
                );
                if start {
                    self.start_install(&ctx);
                } else if cancel {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            Screen::Running { fraction, status } => {
                child.add_space(44.0);
                child.label(
                    egui::RichText::new(if self.uninstall_mode {
                        "Removing Kinetik Wall…"
                    } else {
                        "Installing Kinetik Wall…"
                    })
                    .size(21.0)
                    .strong()
                    .color(TEXT),
                );
                child.add_space(18.0);
                let (bar_r, _) = child.allocate_exact_size(vec2(content.width(), 12.0), Sense::hover());
                child.painter().rect_filled(bar_r, 6, PANEL_DARK);
                let fw = (bar_r.width() * fraction.clamp(0.02, 1.0)).max(12.0);
                let fill_r = Rect::from_min_size(bar_r.min, vec2(fw, bar_r.height()));
                draw_amber_gradient_rect(child.painter(), fill_r, 6);
                child.add_space(12.0);
                child.label(egui::RichText::new(status.as_str()).size(12.5).color(MUTED));
            }
            Screen::Done => {
                child.add_space(28.0);
                child.label(egui::RichText::new("✓  Ready to go!").size(24.0).strong().color(EMERALD));
                child.add_space(8.0);
                child.label(
                    egui::RichText::new(format!(
                        "Kinetik Wall v{APP_VERSION} has been installed to:\n{}",
                        self.dir_text.trim()
                    ))
                    .size(12.5)
                    .color(MUTED),
                );
                child.add_space(26.0);
                child.checkbox(
                    &mut self.launch_after,
                    egui::RichText::new("Launch Kinetik Wall now").size(13.5).color(TEXT),
                );
                let footer_y = content.bottom() - 38.0;
                child.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_max(
                        pos2(content.left(), footer_y),
                        content.max,
                    )),
                    |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_btn(ui, "Finish", 122.0) {
                                if self.launch_after {
                                    launch_studio(Path::new(self.dir_text.trim()));
                                }
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                        });
                    },
                );
            }
            Screen::Error(err) => {
                child.add_space(22.0);
                child.label(egui::RichText::new("Something went wrong").size(21.0).strong().color(RED_SOFT));
                child.add_space(10.0);
                child.label(egui::RichText::new(err.as_str()).size(12.0).color(MUTED));
                let footer_y = content.bottom() - 38.0;
                let mut retry = false;
                child.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_max(
                        pos2(content.left(), footer_y),
                        content.max,
                    )),
                    |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_btn(ui, "Close", 104.0) {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                            if !self.uninstall_mode {
                                ui.add_space(8.0);
                                if ghost_btn(ui, "Back", 86.0) {
                                    retry = true;
                                }
                            }
                        });
                    },
                );
                if retry {
                    self.screen = Screen::Configure;
                }
            }
            Screen::ConfirmUninstall => {
                child.label(egui::RichText::new("Uninstall Kinetik Wall").size(21.0).strong().color(TEXT));
                child.add_space(10.0);
                child.label(
                    egui::RichText::new(format!(
                        "Remove Kinetik Wall from:\n{}\n\nYour imported wallpapers and preferences in %APPDATA%\\KinetikWall will be kept.",
                        self.dir_text.trim()
                    ))
                    .size(12.5)
                    .color(MUTED),
                );
                let footer_y = content.bottom() - 38.0;
                let mut go = false;
                child.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_max(
                        pos2(content.left(), footer_y),
                        content.max,
                    )),
                    |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_btn(ui, "Uninstall", 118.0) {
                                go = true;
                            }
                            ui.add_space(8.0);
                            if ghost_btn(ui, "Cancel", 86.0) {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                        });
                    },
                );
                if go {
                    self.start_uninstall(&ctx);
                }
            }
            Screen::Uninstalled => {
                child.add_space(28.0);
                child.label(egui::RichText::new("Kinetik Wall removed").size(21.0).strong().color(TEXT));
                child.add_space(8.0);
                child.label(
                    egui::RichText::new("All application files, shortcuts, and startup entries have been cleaned up.")
                        .size(12.5)
                        .color(MUTED),
                );
                let footer_y = content.bottom() - 38.0;
                child.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_max(
                        pos2(content.left(), footer_y),
                        content.max,
                    )),
                    |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_btn(ui, "Close", 104.0) {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                        });
                    },
                );
            }
        }
    }
}

fn apply_style(ctx: &egui::Context) {
    if let Some(windows) = std::env::var_os("WINDIR")
        && let Ok(font) = fs::read(PathBuf::from(windows).join("Fonts/segoeui.ttf"))
    {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "Segoe UI".into(),
            std::sync::Arc::new(egui::FontData::from_owned(font)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "Segoe UI".into());
        ctx.set_fonts(fonts);
    }
    let mut style = (*ctx.global_style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.window_fill = BG_DARK;
    style.visuals.extreme_bg_color = Color32::from_rgb(12, 9, 7);
    style.visuals.selection.bg_fill = AMBER;
    style.visuals.widgets.inactive.bg_fill = PANEL_DARK;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, EDGE_AMBER);
    ctx.set_global_style(style);
}

fn main() {
    let args = Args::parse();
    if args.silent {
        let dir = args
            .dir
            .clone()
            .or_else(|| {
                if args.uninstall {
                    std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(Path::to_path_buf))
                } else {
                    None
                }
            })
            .unwrap_or_else(default_install_dir);
        let result = if args.uninstall {
            perform_uninstall(&dir, |_, _| {})
        } else {
            let opts = InstallOpts {
                dir: dir.clone(),
                desktop_shortcut: true,
                start_with_windows: true,
                start_menu_shortcut: true,
            };
            perform_install(&opts, |_, _| {})
        };
        match result {
            Ok(()) => {
                if !args.uninstall && args.relaunch {
                    launch_studio(&dir);
                }
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
        }
    }

    let size = if args.uninstall {
        [520.0, 270.0]
    } else {
        [680.0, 440.0]
    };
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_decorations(false)
            .with_transparent(false),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    if let Ok(icon) = eframe::icon_data::from_png_bytes(LOGO_PNG) {
        options.viewport = options.viewport.with_icon(icon);
    }
    let _ = eframe::run_native(
        "Kinetik Wall Setup",
        options,
        Box::new(move |cc| {
            apply_style(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                // SAFETY: DWM copies the rounded-corner attribute for our top-level window.
                let _ = unsafe {
                    DwmSetWindowAttribute(
                        HWND(win32.hwnd.get() as *mut _),
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        (&DWMWCP_ROUND
                            as *const windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE)
                            .cast(),
                        4,
                    )
                };
            }
            Ok(Box::new(WizardApp::new(&args)))
        }),
    );
}
