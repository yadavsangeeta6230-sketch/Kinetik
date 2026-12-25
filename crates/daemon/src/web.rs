use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Component, Path, PathBuf},
    process::{Child, Command as Process, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use kinetikwall_shared::{Config, Kind, Wallpaper, system_executable, validate_safe_id};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_STYLE, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId,
            IsWindowVisible, MoveWindow, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_NOZORDER, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_CAPTION,
            WS_CHILD, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        },
    },
    core::BOOL,
};

use crate::shell::Bounds;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_WEB_ARCHIVE_BYTES: u64 = 300 * 1024 * 1024;

pub fn web_root_dir() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(kinetikwall_shared::config_dir()?);
    let dir = base.join("KinetikWall").join("web-wallpapers");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn find_browser() -> Option<PathBuf> {
    let candidates = [
        std::env::var_os("ProgramFiles(x86)")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Edge\Application\msedge.exe")),
        std::env::var_os("ProgramFiles")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Edge\Application\msedge.exe")),
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Edge\Application\msedge.exe")),
        std::env::var_os("ProgramFiles")
            .map(|p| PathBuf::from(p).join(r"Google\Chrome\Application\chrome.exe")),
        std::env::var_os("ProgramFiles(x86)")
            .map(|p| PathBuf::from(p).join(r"Google\Chrome\Application\chrome.exe")),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

fn find_entry_html(root: &Path) -> Option<PathBuf> {
    let direct = root.join("index.html");
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(root).ok()?;
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.eq_ignore_ascii_case("kinetik_host.html"))
        {
            return Some(p);
        }
        if p.is_dir() {
            dirs.push(p);
        }
    }
    for dir in dirs {
        let nested = dir.join("index.html");
        if nested.is_file() {
            return Some(nested);
        }
    }
    None
}

fn find_preview_image(root: &Path) -> Option<PathBuf> {
    for name in [
        "preview.png",
        "preview.jpg",
        "preview.jpeg",
        "thumbnail.png",
        "thumbnail.jpg",
        "thumb.png",
    ] {
        let p = root.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir()
                && let Some(found) = find_preview_image(&p)
            {
                return Some(found);
            }
        }
    }
    None
}

fn copy_dir_safe(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_safe(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Validates every extracted entry stays strictly within `dest` (Zip-Slip guard).
fn validate_extracted_tree(dest: &Path) -> Result<()> {
    let mut stack = vec![dest.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let ft = entry.file_type()?;
            if ft.is_symlink() {
                let _ = fs::remove_file(&path);
                continue;
            }
            for comp in path.strip_prefix(dest)?.components() {
                if matches!(comp, Component::ParentDir | Component::Prefix(_)) {
                    bail!("Archive contains unsafe relative path");
                }
            }
            if ft.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok(())
}

/// Extracts a `.zip` live wallpaper pack safely into `%LOCALAPPDATA%\KinetikWall\web-wallpapers\<id>\`.
pub fn import_zip_wallpaper(zip_path: &Path, id: &str, thumb_dir: &Path) -> Result<Wallpaper> {
    anyhow::ensure!(validate_safe_id(id), "Invalid wallpaper id");
    let meta = fs::metadata(zip_path).context("Read zip metadata")?;
    if meta.len() > MAX_WEB_ARCHIVE_BYTES {
        bail!("ZIP wallpaper archive exceeds 300 MB limit.");
    }
    let dest = web_root_dir()?.join(id);
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    fs::create_dir_all(&dest)?;

    let tar = system_executable("tar.exe")?;
    let status = Process::new(tar)
        .args(["-xf"])
        .arg(zip_path)
        .arg("-C")
        .arg(&dest)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("Run Windows tar.exe to extract ZIP wallpaper")?;
    if !status.success() {
        let _ = fs::remove_dir_all(&dest);
        bail!("Could not extract ZIP archive.");
    }
    if let Err(err) = validate_extracted_tree(&dest) {
        let _ = fs::remove_dir_all(&dest);
        return Err(err);
    }
    let Some(entry) = find_entry_html(&dest) else {
        let _ = fs::remove_dir_all(&dest);
        bail!("ZIP archive does not contain an index.html or .html wallpaper file.");
    };
    let thumb = find_preview_image(&dest).and_then(|src| {
        let _ = fs::create_dir_all(thumb_dir);
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase();
        let target = thumb_dir.join(format!("{id}.{ext}"));
        fs::copy(src, &target).ok()?;
        Some(target)
    });
    let title = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Interactive Wallpaper")
        .replace(['-', '_'], " ");
    Ok(Wallpaper {
        id: id.to_string(),
        title,
        kind: Kind::Html,
        path: Some(entry),
        url: None,
        favorite: false,
        width: 1920,
        height: 1080,
        fps: Some(60.0),
        thumbnail: thumb,
    })
}

/// Imports an extracted interactive HTML/WebGL folder (such as a downloaded live wallpaper folder).
pub fn import_folder_wallpaper(folder: &Path, id: &str, thumb_dir: &Path) -> Result<Wallpaper> {
    anyhow::ensure!(validate_safe_id(id), "Invalid wallpaper id");
    if !folder.is_dir() {
        bail!("Selected path is not a folder.");
    }
    if find_entry_html(folder).is_none() {
        bail!("Folder does not contain an index.html or .html wallpaper file.");
    }
    let dest = web_root_dir()?.join(id);
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    copy_dir_safe(folder, &dest)?;
    let entry = find_entry_html(&dest).context("Missing HTML entry after copy")?;
    let thumb = find_preview_image(&dest).and_then(|src| {
        let _ = fs::create_dir_all(thumb_dir);
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase();
        let target = thumb_dir.join(format!("{id}.{ext}"));
        fs::copy(src, &target).ok()?;
        Some(target)
    });
    let title = folder
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Interactive Wallpaper")
        .replace(['-', '_'], " ");
    Ok(Wallpaper {
        id: id.to_string(),
        title,
        kind: Kind::Html,
        path: Some(entry),
        url: None,
        favorite: false,
        width: 1920,
        height: 1080,
        fps: Some(60.0),
        thumbnail: thumb,
    })
}

fn file_url(path: &Path) -> String {
    let raw = kinetikwall_shared::regular_path(path)
        .to_string_lossy()
        .replace('\\', "/");
    let encoded = raw
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F");
    format!("file:///{encoded}")
}

/// Generates a lightweight local host HTML wrapper that applies Kinetik Wall's live
/// visual tuning (brightness, contrast, saturation, hue, blur, vignette) and optional
/// floating digital clock overlay cleanly around any HTML/ZIP/URL wallpaper.
fn build_host_page(target_url: &str, config: &Config, id: &str) -> Result<PathBuf> {
    let host_dir = web_root_dir()?.join("_hosts");
    fs::create_dir_all(&host_dir)?;
    let host_path = host_dir.join(format!("{id}.html"));
    let escaped_url = target_url
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let filter_css = format!(
        "brightness({:.2}) contrast({:.2}) saturate({:.2}) hue-rotate({:.0}deg) blur({:.1}px)",
        config.brightness, config.contrast, config.saturation, config.hue_shift, config.blur
    );
    let vignette_opacity = config.vignette.clamp(0.0, 1.0);
    let pointer_events = if config.mouse_interactive {
        "auto"
    } else {
        "none"
    };
    let clock_display = if config.show_clock { "flex" } else { "none" };
    let clock_24 = if config.clock_24h { "true" } else { "false" };
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>KinetikWallHost-{id}</title>
<style>
  html,body{{margin:0;padding:0;width:100%;height:100%;overflow:hidden;background:#080605;}}
  iframe{{position:fixed;inset:0;width:100%;height:100%;border:0;filter:{filter_css};pointer-events:{pointer_events};}}
  #vig{{position:fixed;inset:0;pointer-events:none;background:radial-gradient(ellipse at center,transparent 48%,rgba(0,0,0,{vignette_opacity:.2}) 100%);}}
  #clock{{position:fixed;left:42px;top:36px;display:{clock_display};flex-direction:column;gap:2px;pointer-events:none;
    color:rgba(255,250,242,0.92);font-family:"Segoe UI",system-ui,sans-serif;text-shadow:0 4px 24px rgba(0,0,0,0.55);}}
  #clock-time{{font-size:68px;font-weight:600;letter-spacing:-0.03em;line-height:1;}}
  #clock-date{{font-size:18px;font-weight:400;opacity:0.8;letter-spacing:0.04em;text-transform:uppercase;}}
</style></head><body>
<iframe src="{escaped_url}" allow="autoplay; fullscreen"></iframe>
<div id="vig"></div>
<div id="clock"><div id="clock-time"></div><div id="clock-date"></div></div>
<script>
  const H24={clock_24};
  const te=document.getElementById('clock-time'),de=document.getElementById('clock-date');
  function tick(){{
    const d=new Date();
    te.textContent=d.toLocaleTimeString([],{{hour:'2-digit',minute:'2-digit',hour12:!H24}});
    de.textContent=d.toLocaleDateString([],{{weekday:'long',month:'short',day:'numeric'}});
  }}
  tick();setInterval(tick,1000);
</script></body></html>"#
    );
    fs::write(&host_path, html)?;
    Ok(host_path)
}

/// Opens a standalone interactive controls popup for an HTML/ZIP/URL wallpaper
/// so users can tweak the wallpaper's own built-in settings (moods, bloom, parallax, etc.).
#[allow(dead_code)]
pub fn open_interactive_popup(item: &Wallpaper) -> Result<()> {
    let browser = find_browser().context("Microsoft Edge or Google Chrome is required for interactive web wallpapers.")?;
    let target = if item.kind == Kind::Url {
        item.url.clone().context("Wallpaper URL is missing")?
    } else {
        let path = item.path.as_deref().context("HTML wallpaper path is missing")?;
        file_url(path)
    };
    let profile = web_root_dir()?.join("interactive-profile");
    let _ = fs::create_dir_all(&profile);
    Process::new(browser)
        .arg(format!("--app={target}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--window-size=1100,660")
        .arg("--autoplay-policy=no-user-gesture-required")
        .spawn()
        .context("Launch interactive wallpaper controls")?;
    Ok(())
}

struct FindData {
    pid: u32,
    title_needle: String,
    found: Option<HWND>,
}

unsafe extern "system" fn find_window_by_pid(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: Caller passes a valid pointer to FindData on this thread.
    let data = unsafe { &mut *(lparam.0 as *mut FindData) };
    if !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return BOOL(1);
    }
    let mut pid = 0u32;
    // SAFETY: Standard Win32 query for hwnd.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == data.pid {
        data.found = Some(hwnd);
        return BOOL(0);
    }
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len > 0 {
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        if title.contains(&data.title_needle) {
            data.found = Some(hwnd);
            return BOOL(0);
        }
    }
    BOOL(1)
}

pub struct DesktopWeb {
    child: Child,
    profile_dir: PathBuf,
    web_hwnd: Option<HWND>,
    parent: HWND,
    bounds: Bounds,
    attached_at: Instant,
    visual_key: String,
    item_id: String,
    target_url: String,
}

impl DesktopWeb {
    pub fn new(hwnd: HWND, bounds: Bounds, item: &Wallpaper, config: &Config) -> Result<Self> {
        let browser = find_browser().context(
            "Microsoft Edge or Google Chrome is required to run HTML/ZIP/URL live wallpapers.",
        )?;
        let target_url = if item.kind == Kind::Url {
            let u = item.url.as_deref().context("Wallpaper URL is missing")?;
            if !u.starts_with("https://") {
                bail!("Only HTTPS web wallpaper URLs are allowed.");
            }
            u.to_string()
        } else {
            let entry = item
                .path
                .as_deref()
                .context("HTML wallpaper entry file is missing")?;
            file_url(entry)
        };
        let host_path = build_host_page(&target_url, config, &item.id)?;
        let host_url = file_url(&host_path);
        let profile_dir = web_root_dir()?.join(format!("profile-{}", item.id));
        let _ = fs::create_dir_all(&profile_dir);

        let child = Process::new(browser)
            .arg(format!("--app={host_url}"))
            .arg(format!("--user-data-dir={}", profile_dir.display()))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-background-timer-throttling")
            .arg("--disable-renderer-backgrounding")
            .arg("--disable-extensions")
            .arg("--autoplay-policy=no-user-gesture-required")
            .arg(format!("--window-size={},{}", bounds.width, bounds.height))
            .arg("--window-position=0,0")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Launch embedded web wallpaper renderer")?;

        let visual_key = Self::make_visual_key(config);
        Ok(Self {
            child,
            profile_dir,
            web_hwnd: None,
            parent: hwnd,
            bounds,
            attached_at: Instant::now(),
            visual_key,
            item_id: item.id.clone(),
            target_url,
        })
    }

    fn make_visual_key(config: &Config) -> String {
        format!(
            "{:.2}|{:.2}|{:.2}|{:.0}|{:.1}|{:.2}|{}|{}|{}",
            config.brightness,
            config.contrast,
            config.saturation,
            config.hue_shift,
            config.blur,
            config.vignette,
            config.show_clock,
            config.clock_24h,
            config.mouse_interactive
        )
    }

    pub fn draw(&mut self, config: &Config) -> Result<()> {
        if self.web_hwnd.is_none() && self.attached_at.elapsed() <= Duration::from_secs(12) {
            let mut data = FindData {
                pid: self.child.id(),
                title_needle: format!("KinetikWallHost-{}", self.item_id),
                found: None,
            };
            // SAFETY: EnumWindows invokes callback synchronously on this thread.
            unsafe {
                let _ = EnumWindows(
                    Some(find_window_by_pid),
                    LPARAM(&mut data as *mut FindData as isize),
                );
            }
            if let Some(child_hwnd) = data.found {
                // SAFETY: Reparents the isolated Edge/Chrome app window inside our desktop slot window.
                unsafe {
                    let style = GetWindowLongPtrW(child_hwnd, GWL_STYLE) as u32;
                    let stripped = style
                        & !(WS_CAPTION.0
                            | WS_THICKFRAME.0
                            | WS_MINIMIZEBOX.0
                            | WS_MAXIMIZEBOX.0
                            | WS_SYSMENU.0
                            | WS_POPUP.0);
                    SetWindowLongPtrW(child_hwnd, GWL_STYLE, (stripped | WS_CHILD.0) as isize);
                    let _ = SetParent(child_hwnd, Some(self.parent));
                    let _ = MoveWindow(
                        child_hwnd,
                        0,
                        0,
                        self.bounds.width as i32,
                        self.bounds.height as i32,
                        true,
                    );
                    let _ = SetWindowPos(
                        child_hwnd,
                        None,
                        0,
                        0,
                        self.bounds.width as i32,
                        self.bounds.height as i32,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                    let _ = ShowWindow(child_hwnd, SW_SHOWNOACTIVATE);
                }
                self.web_hwnd = Some(child_hwnd);
                thread::sleep(Duration::from_millis(10));
            }
        }
        let next_key = Self::make_visual_key(config);
        if next_key != self.visual_key {
            self.visual_key = next_key;
            let _ = build_host_page(&self.target_url, config, &self.item_id);
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn set_paused(&mut self, _paused: bool) {
        // Lightweight stub; full teardown/relaunch happens on Daemon pause.
    }
}

impl Drop for DesktopWeb {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.profile_dir);
    }
}
