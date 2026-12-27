use std::{
    cell::RefCell,
    fs::{self, File},
    io,
    path::{Component, Path, PathBuf},
    rc::Rc,
    sync::Once,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use kinetikwall_shared::{Config, Kind, Wallpaper, config_dir, validate_safe_id};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_3,
        ICoreWebView2_19, ICoreWebView2Controller, ICoreWebView2Controller2,
        ICoreWebView2Environment, ICoreWebView2Settings3,
    },
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE,
            GetClientRect, GetSystemMetrics, GetWindowLongPtrW, IsWindow, MSG, PM_REMOVE,
            PeekMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
            SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, WM_CLOSE, WNDCLASSW,
            WS_EX_NOREDIRECTIONBITMAP, WS_OVERLAPPEDWINDOW,
        },
    },
    core::{HSTRING, Interface, PCWSTR, w},
};

use crate::shell::Bounds;

const MAX_ZIP_BYTES: u64 = 250 * 1024 * 1024;
const MAX_ZIP_FILES: usize = 512;

pub fn web_packs_dir() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(config_dir()?);
    let dir = base.join("KinetikWall").join("web-packs");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn find_entry_html(folder: &Path) -> Option<PathBuf> {
    let primary = folder.join("index.html");
    if primary.is_file() {
        return Some(primary);
    }
    for name in ["wallpaper.html", "index.htm", "main.html"] {
        let p = folder.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let entries = fs::read_dir(folder).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
        {
            return Some(path);
        }
    }
    // Check one level deep (common when a zip wraps contents in a subfolder).
    let entries = fs::read_dir(folder).ok()?;
    for entry in entries.flatten() {
        let sub = entry.path();
        if sub.is_dir() && sub.join("index.html").is_file() {
            return Some(sub.join("index.html"));
        }
    }
    None
}

fn copy_dir_recursive(src: &Path, dst: &Path, remaining_bytes: &mut u64) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target, remaining_bytes)?;
        } else if ty.is_file() {
            let len = entry.metadata()?.len();
            if len > *remaining_bytes {
                bail!("Web wallpaper folder exceeds the 250 MB safety limit.");
            }
            *remaining_bytes -= len;
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn copy_preview(folder: &Path, id: &str, thumb_dir: &Path) -> Option<PathBuf> {
    let _ = fs::create_dir_all(thumb_dir);
    for name in [
        "preview.png",
        "preview.jpg",
        "preview.jpeg",
        "thumbnail.png",
        "thumb.png",
    ] {
        let src = folder.join(name);
        if src.is_file() {
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase();
            let dst = thumb_dir.join(format!("{id}.{ext}"));
            if fs::copy(&src, &dst).is_ok() {
                return Some(dst);
            }
        }
    }
    None
}

pub fn import_folder_wallpaper(folder: &Path, id: &str, thumb_dir: &Path) -> Result<Wallpaper> {
    anyhow::ensure!(validate_safe_id(id), "Invalid wallpaper id");
    if !folder.is_dir() {
        bail!("Selected path is not a folder.");
    }
    let entry = find_entry_html(folder)
        .context("Folder does not contain an index.html or .html wallpaper entry file.")?;
    let rel_entry = entry
        .strip_prefix(folder)
        .unwrap_or(entry.as_path())
        .to_path_buf();
    let dest = web_packs_dir()?.join(id);
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    let mut remaining = MAX_ZIP_BYTES;
    copy_dir_recursive(folder, &dest, &mut remaining)?;
    let title = folder
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Web Wallpaper")
        .replace(['-', '_'], " ");
    let thumb = copy_preview(folder, id, thumb_dir).or_else(|| {
        entry
            .parent()
            .and_then(|sub| copy_preview(sub, id, thumb_dir))
    });
    Ok(Wallpaper {
        id: id.to_string(),
        title,
        kind: Kind::Html,
        path: Some(dest.join(rel_entry)),
        url: None,
        favorite: false,
        width: 1920,
        height: 1080,
        fps: Some(60.0),
        thumbnail: thumb,
    })
}

pub fn import_zip_wallpaper(zip_path: &Path, id: &str, thumb_dir: &Path) -> Result<Wallpaper> {
    anyhow::ensure!(validate_safe_id(id), "Invalid wallpaper id");
    let file = File::open(zip_path).context("Open ZIP wallpaper archive")?;
    let mut archive = zip::ZipArchive::new(file).context("Read ZIP archive")?;
    if archive.len() > MAX_ZIP_FILES {
        bail!("ZIP archive contains too many files (max {MAX_ZIP_FILES}).");
    }
    let dest = web_packs_dir()?.join(id);
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    fs::create_dir_all(&dest)?;

    let mut total_bytes = 0u64;
    for i in 0..archive.len() {
        let mut item = archive.by_index(i)?;
        let raw_name = item.name().to_string();
        let rel = Path::new(&raw_name);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
        {
            continue;
        }
        let out_path = dest.join(rel);
        if item.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            total_bytes = total_bytes.saturating_add(item.size());
            if total_bytes > MAX_ZIP_BYTES {
                let _ = fs::remove_dir_all(&dest);
                bail!("ZIP wallpaper exceeds the 250 MB safety limit.");
            }
            let mut out = File::create(&out_path)?;
            io::copy(&mut item, &mut out)?;
        }
    }
    let entry = find_entry_html(&dest).context("ZIP archive is missing index.html.")?;
    let title = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Web Wallpaper")
        .replace(['-', '_'], " ");
    let thumb = copy_preview(&dest, id, thumb_dir).or_else(|| {
        entry
            .parent()
            .and_then(|sub| copy_preview(sub, id, thumb_dir))
    });
    Ok(Wallpaper {
        id: id.to_string(),
        title,
        kind: Kind::Zip,
        path: Some(entry),
        url: None,
        favorite: false,
        width: 1920,
        height: 1080,
        fps: Some(60.0),
        thumbnail: thumb,
    })
}

/// Frameless native Microsoft Edge WebView2 wallpaper host.
/// Embeds directly into our child `HWND` inside `Progman`/`WorkerW` — ZERO browser
/// titlebar, ZERO window border, ZERO white flash, and auto-stripped webpage chrome!
pub struct DesktopWeb {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    last_visual_key: String,
    last_low_mem: bool,
    paused: bool,
}

impl Drop for DesktopWeb {
    fn drop(&mut self) {
        // SAFETY: Releases the embedded WebView2 controller cleanly on its owning STA thread.
        unsafe {
            let _ = self.controller.Close();
        }
    }
}

impl DesktopWeb {
    pub fn new(hwnd: HWND, bounds: Bounds, item: &Wallpaper, config: &Config) -> Result<Self> {
        let user_data = config_dir()
            .unwrap_or_else(|_| std::env::temp_dir().join("KinetikWall"))
            .join("webview2-cache");
        fs::create_dir_all(&user_data)?;

        // Ensure parent host window uses standard redirection for smooth WebView2 DirectComposition.
        // SAFETY: hwnd is a live daemon-owned child window on this thread.
        unsafe {
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let stripped = ex_style & !(WS_EX_NOREDIRECTIONBITMAP.0 as isize);
            if stripped != ex_style {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, stripped);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }

        let env_slot: Rc<RefCell<Option<Result<ICoreWebView2Environment>>>> =
            Rc::new(RefCell::new(None));
        let env_out = env_slot.clone();
        let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |hr, env| {
                if let Err(err) = hr {
                    *env_out.borrow_mut() = Some(Err(anyhow::anyhow!(
                        "WebView2 Runtime unavailable or failed to initialize ({err}). Install Microsoft Edge WebView2 Runtime to play HTML/ZIP/URL wallpapers."
                    )));
                } else if let Some(env) = env {
                    *env_out.borrow_mut() = Some(Ok(env));
                } else {
                    *env_out.borrow_mut() = Some(Err(anyhow::anyhow!("WebView2 returned no environment")));
                }
                Ok(())
            },
        ));

        let user_data_w = HSTRING::from(user_data.as_os_str());
        // SAFETY: Runs on the daemon STA thread while pumping Win32 messages until ready.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &user_data_w,
                None,
                &env_handler,
            )
            .context("WebView2 Runtime is unavailable on this Windows installation.")?;
        }
        let env = pump_until_ready(&env_slot, Duration::from_secs(10))
            .context("Timed out initializing WebView2 environment")??;

        let ctrl_slot: Rc<RefCell<Option<Result<ICoreWebView2Controller>>>> =
            Rc::new(RefCell::new(None));
        let ctrl_out = ctrl_slot.clone();
        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |hr, ctrl| {
                if let Err(err) = hr {
                    *ctrl_out.borrow_mut() = Some(Err(anyhow::anyhow!(
                        "WebView2 controller creation failed ({err})"
                    )));
                } else if let Some(ctrl) = ctrl {
                    *ctrl_out.borrow_mut() = Some(Ok(ctrl));
                } else {
                    *ctrl_out.borrow_mut() = Some(Err(anyhow::anyhow!("WebView2 returned no controller")));
                }
                Ok(())
            },
        ));
        // SAFETY: Creates the frameless child WebView2 directly inside our wallpaper HWND.
        unsafe {
            env.CreateCoreWebView2Controller(hwnd, &ctrl_handler)
                .context("Create frameless WebView2 controller")?;
        }
        let controller = pump_until_ready(&ctrl_slot, Duration::from_secs(10))
            .context("Timed out creating WebView2 controller")??;

        let webview = unsafe { controller.CoreWebView2()? };

        // Lock down all browser chrome/context menus/zoom/dev-tools for a pure wallpaper feel.
        // SAFETY: Standard WebView2 configuration calls on our newly created controller.
        unsafe {
            if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
                let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    R: 12,
                    G: 10,
                    B: 8,
                });
            }
            let _ = controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: bounds.width.max(1) as i32,
                bottom: bounds.height.max(1) as i32,
            });
            let _ = controller.SetIsVisible(true);

            if let Ok(settings) = webview.Settings() {
                let _ = settings.SetAreDefaultContextMenusEnabled(false);
                let _ = settings.SetAreDevToolsEnabled(false);
                let _ = settings.SetIsStatusBarEnabled(false);
                let _ = settings.SetIsZoomControlEnabled(false);
                let _ = settings.SetIsBuiltInErrorPageEnabled(false);
                if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                    let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
                }
            }
            // Register clean desktop stylesheet + filter helper before page scripts run.
            let preload = HSTRING::from(PRELOAD_SCRIPT);
            let _ = webview.AddScriptToExecuteOnDocumentCreated(&preload, None);
        }

        // Navigate via secure virtual host mapping for local HTML/ZIP packs (zero file:// CORS bugs).
        let target_url = if item.kind == Kind::Url {
            let url = item
                .url
                .as_deref()
                .filter(|u| u.starts_with("https://"))
                .context("Web wallpaper URL must start with https://")?;
            url.to_string()
        } else {
            let entry = item
                .path
                .as_deref()
                .context("HTML/ZIP wallpaper entry path is missing")?;
            let folder = entry
                .parent()
                .context("HTML wallpaper must live inside a folder")?;
            let file_name = entry
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("index.html");
            let folder_w = HSTRING::from(folder.as_os_str());
            // SAFETY: Maps a read-only local wallpaper folder onto a virtual HTTPS origin.
            unsafe {
                let wv3: ICoreWebView2_3 = webview
                    .cast()
                    .context("WebView2 virtual host mapping unavailable")?;
                wv3.SetVirtualHostNameToFolderMapping(
                    &HSTRING::from("kinetikwall.local"),
                    &folder_w,
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
                )?;
            }
            format!("https://kinetikwall.local/{}", file_name.replace(' ', "%20"))
        };

        // SAFETY: Navigates the embedded wallpaper frame to the validated target URL.
        unsafe {
            let _ = webview.Navigate(&HSTRING::from(target_url));
        }

        let mut this = Self {
            controller,
            webview,
            last_visual_key: String::new(),
            last_low_mem: false,
            paused: false,
        };
        this.apply_memory_target(config.memory_saver);
        this.apply_visuals(config);
        Ok(this)
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        // SAFETY: Suspends/resumes the invisible WebView2 frame when a game/app covers the screen.
        unsafe {
            let _ = self.controller.SetIsVisible(!paused);
            if let Ok(wv19) = self.webview.cast::<ICoreWebView2_19>() {
                let level = if paused {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                };
                let _ = wv19.SetMemoryUsageTargetLevel(level);
            }
        }
    }

    fn apply_memory_target(&mut self, low: bool) {
        if self.last_low_mem == low {
            return;
        }
        self.last_low_mem = low;
        // SAFETY: Requests lower Chromium memory footprint in eco/memory-saver mode.
        unsafe {
            if let Ok(wv19) = self.webview.cast::<ICoreWebView2_19>() {
                let level = if low {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                };
                let _ = wv19.SetMemoryUsageTargetLevel(level);
            }
        }
    }

    pub fn apply_visuals(&mut self, config: &Config) {
        let key = format!(
            "{:.2}|{:.2}|{:.2}|{:.0}|{:.1}|{:.2}|{}|{}",
            config.brightness,
            config.contrast,
            config.saturation,
            config.hue_shift,
            config.blur,
            config.vignette,
            config.clean_web_mode,
            config.show_clock,
        );
        if key == self.last_visual_key {
            return;
        }
        self.last_visual_key = key;
        let script = format!(
            "window.__kinetikApply && window.__kinetikApply({:.3},{:.3},{:.3},{:.1},{:.2},{:.3},{},{});",
            config.brightness,
            config.contrast,
            config.saturation,
            config.hue_shift,
            config.blur,
            config.vignette,
            config.clean_web_mode,
            config.show_clock,
        );
        // SAFETY: Injects fixed numeric CSS filter values into our embedded wallpaper frame.
        unsafe {
            let _ = self.webview.ExecuteScript(&HSTRING::from(script), None);
        }
    }

    pub fn reload(&mut self) {
        self.last_visual_key.clear();
        // SAFETY: Reloads the active desktop WebView2 so newly saved localStorage settings apply live.
        unsafe {
            let _ = self.webview.Reload();
        }
    }

    pub fn draw(&mut self, config: &Config) -> Result<()> {
        self.apply_memory_target(config.memory_saver);
        self.apply_visuals(config);
        Ok(())
    }
}

const SETTINGS_CLASS: PCWSTR = w!("KinetikWallWebSettings");
static REGISTER_SETTINGS_CLASS: Once = Once::new();

unsafe extern "system" fn settings_wnd(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLOSE {
        // SAFETY: Destroying the popup only closes the settings window, never the daemon.
        let _ = unsafe { DestroyWindow(hwnd) };
        return LRESULT(0);
    }
    // SAFETY: Pass-through default handler for our interactive settings window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Interactive popup hosting the *exact* same WebView2 wallpaper & `webview2-cache`
/// `localStorage` as the desktop layer, with mouse/keyboard focus enabled and the
/// wallpaper's own settings drawer opened automatically. Closing it reloads the desktop.
pub struct WebSettingsPopup {
    hwnd: HWND,
    controller: ICoreWebView2Controller,
    last_rect: (i32, i32),
}

impl Drop for WebSettingsPopup {
    fn drop(&mut self) {
        // SAFETY: Cleans up the WebView2 controller and popup HWND on the daemon STA thread.
        unsafe {
            let _ = self.controller.Close();
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

impl WebSettingsPopup {
    pub fn open(item: &Wallpaper) -> Result<Self> {
        let mut class_err: Option<windows::core::Error> = None;
        REGISTER_SETTINGS_CLASS.call_once(|| {
            // SAFETY: Registers the popup window class once for the daemon lifetime.
            unsafe {
                let module = match GetModuleHandleW(None) {
                    Ok(m) => m,
                    Err(e) => {
                        class_err = Some(e);
                        return;
                    }
                };
                if RegisterClassW(&WNDCLASSW {
                    hInstance: module.into(),
                    lpfnWndProc: Some(settings_wnd),
                    lpszClassName: SETTINGS_CLASS,
                    ..Default::default()
                }) == 0
                {
                    let err = windows::core::Error::from_win32();
                    if err.code().0 as u32 != 0x8007_0582 {
                        class_err = Some(err);
                    }
                }
            }
        });
        if let Some(err) = class_err {
            return Err(err.into());
        }

        // SAFETY: Creates a centered interactive top-level window owned by the daemon thread.
        let (hwnd, w, h) = unsafe {
            let module = GetModuleHandleW(None)?;
            let sw = GetSystemMetrics(SM_CXSCREEN).max(1024);
            let sh = GetSystemMetrics(SM_CYSCREEN).max(720);
            let ww = (sw - 120).clamp(880, 1280);
            let wh = (sh - 120).clamp(560, 760);
            let wx = ((sw - ww) / 2).max(0);
            let wy = ((sh - wh) / 2).max(0);
            let title = HSTRING::from(format!(
                "Kinetik Wall — {} Settings (Close window to apply)",
                item.title
            ));
            let hwnd = CreateWindowExW(
                Default::default(),
                SETTINGS_CLASS,
                &title,
                WS_OVERLAPPEDWINDOW,
                wx,
                wy,
                ww,
                wh,
                None,
                None,
                Some(module.into()),
                None,
            )?;
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            (
                hwnd,
                (rc.right - rc.left).max(1),
                (rc.bottom - rc.top).max(1),
            )
        };

        let user_data = config_dir()
            .unwrap_or_else(|_| std::env::temp_dir().join("KinetikWall"))
            .join("webview2-cache");
        fs::create_dir_all(&user_data)?;

        let env_slot: Rc<RefCell<Option<Result<ICoreWebView2Environment>>>> =
            Rc::new(RefCell::new(None));
        let env_out = env_slot.clone();
        let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |hr, env| {
                if let Err(err) = hr {
                    *env_out.borrow_mut() = Some(Err(anyhow::anyhow!(
                        "WebView2 Runtime unavailable ({err})"
                    )));
                } else if let Some(env) = env {
                    *env_out.borrow_mut() = Some(Ok(env));
                } else {
                    *env_out.borrow_mut() =
                        Some(Err(anyhow::anyhow!("WebView2 returned no environment")));
                }
                Ok(())
            },
        ));
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(user_data.as_os_str()),
                None,
                &env_handler,
            )?;
        }
        let env = pump_until_ready(&env_slot, Duration::from_secs(10))
            .context("Timed out initializing WebView2 for settings")??;

        let ctrl_slot: Rc<RefCell<Option<Result<ICoreWebView2Controller>>>> =
            Rc::new(RefCell::new(None));
        let ctrl_out = ctrl_slot.clone();
        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |hr, ctrl| {
                if let Err(err) = hr {
                    *ctrl_out.borrow_mut() = Some(Err(anyhow::anyhow!(
                        "WebView2 settings controller failed ({err})"
                    )));
                } else if let Some(ctrl) = ctrl {
                    *ctrl_out.borrow_mut() = Some(Ok(ctrl));
                } else {
                    *ctrl_out.borrow_mut() =
                        Some(Err(anyhow::anyhow!("WebView2 returned no controller")));
                }
                Ok(())
            },
        ));
        unsafe {
            env.CreateCoreWebView2Controller(hwnd, &ctrl_handler)?;
        }
        let controller = pump_until_ready(&ctrl_slot, Duration::from_secs(10))
            .context("Timed out creating WebView2 settings window")??;
        let webview = unsafe { controller.CoreWebView2()? };

        unsafe {
            if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
                let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    R: 12,
                    G: 10,
                    B: 8,
                });
            }
            let _ = controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            });
            let _ = controller.SetIsVisible(true);
            // Automatically open the wallpaper's own built-in settings drawer (e.g. DOOM/Spider-Man).
            let auto_open = HSTRING::from(AUTO_OPEN_SETTINGS_SCRIPT);
            let _ = webview.AddScriptToExecuteOnDocumentCreated(&auto_open, None);
        }

        let target_url = if item.kind == Kind::Url {
            item.url
                .as_deref()
                .filter(|u| u.starts_with("https://"))
                .context("Web wallpaper URL must start with https://")?
                .to_string()
        } else {
            let entry = item
                .path
                .as_deref()
                .context("HTML/ZIP wallpaper entry path is missing")?;
            let folder = entry
                .parent()
                .context("HTML wallpaper must live inside a folder")?;
            let file_name = entry
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("index.html");
            unsafe {
                let wv3: ICoreWebView2_3 = webview
                    .cast()
                    .context("WebView2 virtual host mapping unavailable")?;
                wv3.SetVirtualHostNameToFolderMapping(
                    &HSTRING::from("kinetikwall.local"),
                    &HSTRING::from(folder.as_os_str()),
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
                )?;
            }
            format!("https://kinetikwall.local/{}", file_name.replace(' ', "%20"))
        };
        unsafe {
            let _ = webview.Navigate(&HSTRING::from(target_url));
        }

        Ok(Self {
            hwnd,
            controller,
            last_rect: (w, h),
        })
    }

    pub fn is_alive(&self) -> bool {
        // SAFETY: Checks whether the popup window has been closed by the user.
        unsafe { IsWindow(Some(self.hwnd)).as_bool() }
    }

    pub fn sync_bounds(&mut self) {
        if !self.is_alive() {
            return;
        }
        let mut rc = RECT::default();
        // SAFETY: Resizes the embedded settings WebView2 to follow user window resizing.
        unsafe {
            if GetClientRect(self.hwnd, &mut rc).is_ok() {
                let w = (rc.right - rc.left).max(1);
                let h = (rc.bottom - rc.top).max(1);
                if (w, h) != self.last_rect {
                    self.last_rect = (w, h);
                    let _ = self.controller.SetBounds(RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    });
                }
            }
        }
    }
}

const AUTO_OPEN_SETTINGS_SCRIPT: &str = r#"
(function(){
  const tryOpen = () => {
    try {
      if (typeof window.togglePanel === 'function') {
        window.togglePanel(true);
        return true;
      }
      const panel = document.getElementById('panel');
      if (panel) {
        panel.classList.add('open');
        return true;
      }
      const gear = document.getElementById('gear');
      if (gear) {
        gear.click();
        return true;
      }
    } catch (e) {}
    return false;
  };
  document.addEventListener('DOMContentLoaded', () => {
    let tries = 0;
    const id = setInterval(() => {
      tries++;
      if (tryOpen() || tries > 15) clearInterval(id);
    }, 300);
  });
})();
"#;

fn pump_until_ready<T>(slot: &Rc<RefCell<Option<T>>>, timeout: Duration) -> Result<T> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(val) = slot.borrow_mut().take() {
            return Ok(val);
        }
        if Instant::now() >= deadline {
            bail!("Operation timed out");
        }
        let mut msg = MSG::default();
        // SAFETY: Pumps daemon STA messages so WebView2 async callbacks complete cleanly.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

const PRELOAD_SCRIPT: &str = r#"
(function(){
  const ensure = () => {
    if (!document.head) return null;
    let st = document.getElementById('__kinetik_style');
    if (!st) {
      st = document.createElement('style');
      st.id = '__kinetik_style';
      document.head.appendChild(st);
    }
    return st;
  };
  const ensureVig = () => {
    if (!document.body) return null;
    let v = document.getElementById('__kinetik_vignette');
    if (!v) {
      v = document.createElement('div');
      v.id = '__kinetik_vignette';
      v.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483640;transition:opacity 0.2s;';
      document.body.appendChild(v);
    }
    return v;
  };
  window.__kinetikApply = (b, c, s, h, bl, vig, clean, hideClock) => {
    const st = ensure();
    if (st) {
      let css = 'html,body{margin:0!important;padding:0!important;overflow:hidden!important;user-select:none!important;-webkit-user-select:none!important;background:#0c0a08!important;}::-webkit-scrollbar{display:none!important;}';
      if (clean) {
        css += '#hint,#gear,.hint,.gear,.controls,.settings-btn,.hud,[data-hud],.toolbar,.overlay-hint{display:none!important;opacity:0!important;pointer-events:none!important;}';
      }
      if (hideClock) {
        css += '#clock,.clock,.time-overlay,.digital-clock{display:none!important;opacity:0!important;}';
      }
      st.textContent = css;
    }
    const root = document.documentElement;
    if (root) {
      root.style.filter = `brightness(${b}) contrast(${c}) saturate(${s}) hue-rotate(${h}deg)` + (bl > 0.05 ? ` blur(${bl}px)` : '');
    }
    const v = ensureVig();
    if (v) {
      v.style.background = `radial-gradient(ellipse at center, transparent 42%, rgba(0,0,0,${Math.min(1, Math.max(0, vig)).toFixed(3)}) 100%)`;
    }
  };
  document.addEventListener('DOMContentLoaded', () => window.__kinetikApply(1,1,1,0,0,0,true,false));
})();
"#;
