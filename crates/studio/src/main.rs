#![windows_subsystem = "windows"]

mod live_preview;
mod style;
mod video_preview;
mod views;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{self, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command as Process, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align2, Color32, Context, Image, Rect, Ui, Vec2, ViewportCommand, pos2, vec2,
};
use kinetikwall_shared::{
    CatalogDownloadState, Command, Config, Reply, Snapshot, Wallpaper, append_log, catalog,
    catalog_item_in_library, config_dir, diagnostics, dpi_awareness, send, updater,
    validate_thumbnail_path,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM},
    Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmIsCompositionEnabled,
        DwmSetWindowAttribute,
    },
    System::Threading::{
        CreateMutexW, GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, ReleaseMutex,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, MB_ICONERROR, MB_ICONINFORMATION,
        MB_OK, MessageBoxW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    },
};
use windows::core::{BOOL, PWSTR, w};

use style::{MUTED, TEXT, Tone, button, child, icon, rect, text};

fn main() {
    dpi_awareness();
    install_panic_hook();
    if let Err(error) = launch() {
        let message = error.to_string();
        append_log("studio.log", "ERROR", &format!("launch failed: {message}"));
        if let Ok(dir) = config_dir() {
            let _ = fs::create_dir_all(&dir);
            let _ = fs::write(dir.join("studio-error.log"), &message);
        }
        let _ = writeln!(io::stderr(), "{message}");
        show_fatal_error(&format!(
            "Kinetik Wall could not start.\n\n{message}\n\nCheck %APPDATA%\\KinetikWall\\logs\\studio.log for details."
        ));
    }
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let message = format!("panic: {info}");
        append_log("studio.log", "PANIC", &message);
        diagnostics::record_pending_crash("studio", "PANIC", &message);
        if let Ok(dir) = config_dir() {
            let _ = fs::create_dir_all(&dir);
            let _ = fs::write(dir.join("studio-error.log"), &message);
        }
        let _ = writeln!(io::stderr(), "{message}");
    }));
}

fn show_fatal_error(message: &str) {
    show_message_box(message, MB_OK | MB_ICONERROR);
}

fn show_info_message(message: &str) {
    show_message_box(message, MB_OK | MB_ICONINFORMATION);
}

fn show_message_box(
    message: &str,
    flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE,
) {
    let title: Vec<u16> = "Kinetik Wall\0".encode_utf16().collect();
    let mut body: Vec<u16> = message.encode_utf16().collect();
    body.push(0);
    // SAFETY: Both pointers reference null-terminated UTF-16 buffers valid for the call.
    unsafe {
        let _ = MessageBoxW(
            None,
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(title.as_ptr()),
            flags,
        );
    }
}

fn dwm_composition_enabled() -> bool {
    // SAFETY: Standard Win32 DWM query with no caller pointers.
    unsafe { DwmIsCompositionEnabled() }
        .map(|enabled| enabled.as_bool())
        .unwrap_or(false)
}

fn poll_ready_future<F: std::future::Future>(future: F) -> F::Output {
    use std::pin::pin;
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

    fn noop(_: *const ()) {}
    fn clone(data: *const ()) -> RawWaker {
        RawWaker::new(data, &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);

    // SAFETY: The raw waker uses static no-op vtable functions and null data.
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

fn probe_wgpu_backends(safe_gpu: bool) -> wgpu::Backends {
    let make_instance = |backends: wgpu::Backends| {
        let mut desc =
            eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle().instance_descriptor;
        desc.backends = backends;
        wgpu::Instance::new(desc)
    };

    // Probe DX12 alone first so broken Vulkan ICDs or overlay hooks
    // (RTSS, Overwolf, ReShade, stale drivers) cannot segfault before startup.
    if !safe_gpu {
        let dx12 = make_instance(wgpu::Backends::DX12);
        let dx12_adapters = poll_ready_future(dx12.enumerate_adapters(wgpu::Backends::DX12));
        if !dx12_adapters.is_empty() {
            return wgpu::Backends::DX12;
        }
        append_log(
            "studio.log",
            "WARN",
            "No DX12 adapters found; probing Vulkan and GL backends",
        );
    }

    let fallback = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    let instance = make_instance(fallback);
    let adapters = poll_ready_future(instance.enumerate_adapters(fallback));
    if !adapters.is_empty() {
        let has_vulkan = adapters
            .iter()
            .any(|adapter| adapter.get_info().backend == wgpu::Backend::Vulkan);
        let has_gl = adapters
            .iter()
            .any(|adapter| adapter.get_info().backend == wgpu::Backend::Gl);
        if has_vulkan && has_gl {
            wgpu::Backends::VULKAN | wgpu::Backends::GL
        } else if has_vulkan {
            wgpu::Backends::VULKAN
        } else {
            wgpu::Backends::GL
        }
    } else {
        append_log(
            "studio.log",
            "WARN",
            "No Vulkan or GL adapters found; falling back to all wgpu backends",
        );
        wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::GL
    }
}

fn select_best_adapter(
    adapters: &[wgpu::Adapter],
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let compatible: Vec<&wgpu::Adapter> = adapters
        .iter()
        .filter(|adapter| surface.is_none_or(|surf| adapter.is_surface_supported(surf)))
        .collect();
    let pool = if compatible.is_empty() {
        adapters.iter().collect::<Vec<_>>()
    } else {
        compatible
    };
    let score = |adapter: &&wgpu::Adapter| -> u8 {
        let info = adapter.get_info();
        let hardware_bonus = match info.device_type {
            wgpu::DeviceType::IntegratedGpu => 30,
            wgpu::DeviceType::DiscreteGpu => 25,
            wgpu::DeviceType::VirtualGpu => 15,
            wgpu::DeviceType::Other => 10,
            wgpu::DeviceType::Cpu => 0,
        };
        let backend_bonus = match info.backend {
            wgpu::Backend::Dx12 => 4,
            wgpu::Backend::Vulkan => 2,
            _ => 0,
        };
        hardware_bonus + backend_bonus
    };
    pool.into_iter()
        .max_by_key(score)
        .cloned()
        .ok_or_else(|| "No compatible graphics adapter found for Kinetik Wall".to_string())
}

fn launch() -> eframe::Result {
    let force_opaque = std::env::args().any(|arg| arg == "--opaque");
    let safe_gpu = std::env::args().any(|arg| arg == "--safe-gpu");
    append_log(
        "studio.log",
        "INFO",
        &format!(
            "Studio starting (version={}, opaque={}, safe_gpu={})",
            updater::CURRENT_VERSION,
            force_opaque,
            safe_gpu
        ),
    );
    // The daemon and Studio use separate singleton mutexes.
    let mutex = match unsafe { CreateMutexW(None, true, w!("Local\\KinetikWallStudio")) } {
        Ok(handle) => handle,
        Err(error) => {
            let message = format!("Could not initialize Studio singleton lock: {error}");
            append_log("studio.log", "ERROR", &message);
            show_fatal_error(&format!("Kinetik Wall could not start.\n\n{message}"));
            return Ok(());
        }
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let focused = focus_existing_studio();
        let _ = unsafe { CloseHandle(mutex) };
        if !focused {
            append_log(
                "studio.log",
                "WARN",
                "Existing Studio mutex held, but no Kinetik Wall window was found",
            );
            show_info_message(
                "Kinetik Wall is already running in the background.\n\n\
                 If the window does not appear, end kinetikwall-studio.exe in Task Manager and try again.",
            );
        }
        return Ok(());
    }

    let remote_flags = diagnostics::load_cached_remote_flags();
    let dwm_enabled = dwm_composition_enabled();
    let want_transparent = !force_opaque && !remote_flags.disable_acrylic_default && dwm_enabled;
    append_log(
        "studio.log",
        "INFO",
        &format!(
            "Probing graphics backends (transparent={}, dwm_enabled={}, safe_gpu={})",
            want_transparent, dwm_enabled, safe_gpu
        ),
    );
    let backends = probe_wgpu_backends(safe_gpu);
    append_log(
        "studio.log",
        "INFO",
        &format!(
            "Launching Studio window (version={}, transparent={}, backends={:?})",
            updater::CURRENT_VERSION,
            want_transparent,
            backends
        ),
    );

    let result = run_studio(want_transparent, backends, remote_flags);
    // SAFETY: Release the singleton mutex before either exiting or spawning a fallback child
    // (winit forbids creating a second EventLoop in the same process).
    unsafe {
        let _ = ReleaseMutex(mutex);
        let _ = CloseHandle(mutex);
    }

    if let Err(ref error) = result {
        if want_transparent {
            append_log(
                "studio.log",
                "WARN",
                &format!("Transparent Studio launch failed, spawning --opaque fallback: {error}"),
            );
            match std::env::current_exe() {
                Ok(exe) => {
                    let mut cmd = std::process::Command::new(exe);
                    cmd.arg("--opaque");
                    if safe_gpu {
                        cmd.arg("--safe-gpu");
                    }
                    match cmd.spawn() {
                        Ok(_) => return Ok(()),
                        Err(spawn_err) => append_log(
                            "studio.log",
                            "ERROR",
                            &format!("Could not spawn --opaque fallback: {spawn_err}"),
                        ),
                    }
                }
                Err(exe_err) => append_log(
                    "studio.log",
                    "ERROR",
                    &format!("Could not resolve Studio path for fallback: {exe_err}"),
                ),
            }
        } else if !safe_gpu {
            append_log(
                "studio.log",
                "WARN",
                &format!("DX12 Studio launch failed, spawning --safe-gpu fallback: {error}"),
            );
            match std::env::current_exe() {
                Ok(exe) => {
                    let mut cmd = std::process::Command::new(exe);
                    cmd.arg("--opaque").arg("--safe-gpu");
                    match cmd.spawn() {
                        Ok(_) => return Ok(()),
                        Err(spawn_err) => append_log(
                            "studio.log",
                            "ERROR",
                            &format!("Could not spawn --safe-gpu fallback: {spawn_err}"),
                        ),
                    }
                }
                Err(exe_err) => append_log(
                    "studio.log",
                    "ERROR",
                    &format!("Could not resolve Studio path for safe-gpu fallback: {exe_err}"),
                ),
            }
        }
    }
    result
}

fn build_native_options(transparent: bool, backends: wgpu::Backends) -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 680.0])
            .with_min_inner_size([960.0, 600.0])
            .with_resizable(true)
            .with_maximize_button(true)
            .with_decorations(false)
            .with_transparent(transparent)
            .with_drag_and_drop(true),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut create_new) =
        options.wgpu_options.wgpu_setup
    {
        create_new.instance_descriptor.backends = backends;
        create_new.power_preference = wgpu::PowerPreference::LowPower;
        create_new.native_adapter_selector = Some(Arc::new(|adapters, surface| {
            select_best_adapter(adapters, surface)
        }));
        let base_descriptor = create_new.device_descriptor.clone();
        create_new.device_descriptor = Arc::new(move |adapter| {
            let mut desc = base_descriptor(adapter);
            if adapter
                .features()
                .contains(wgpu::Features::PASSTHROUGH_SHADERS)
            {
                desc.required_features |= wgpu::Features::PASSTHROUGH_SHADERS;
                // SAFETY: Passthrough shaders only run validated local HLSL via D3DCompile.
                desc.experimental_features = unsafe { wgpu::ExperimentalFeatures::enabled() };
            }
            desc
        });
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!(
        "../../../assets/brand/kinetik_logo_512.png"
    )) {
        options.viewport = options.viewport.with_icon(icon);
    }
    options
}

fn run_studio(
    transparent: bool,
    backends: wgpu::Backends,
    remote_flags: diagnostics::RemoteFlags,
) -> eframe::Result {
    let options = build_native_options(transparent, backends);
    eframe::run_native(
        "Kinetik Wall",
        options,
        Box::new(move |cc| {
            style::style(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            if transparent {
                let _ = window_vibrancy::apply_acrylic(cc, Some((18, 15, 28, 215)));
            }
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                // SAFETY: eframe owns this HWND; DWM copies the preference.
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
            Ok(Box::new(Studio::new(
                &cc.egui_ctx,
                cc.wgpu_render_state.clone(),
                transparent,
                remote_flags,
            )))
        }),
    )
}

fn is_existing_studio_process(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: `pid` and `buf` are valid stack-allocated outputs for process inspection.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return false;
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(process);
        if !ok || len == 0 {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/'])
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("kinetikwall-studio.exe"))
    }
}

fn find_existing_studio_window() -> Option<HWND> {
    let mut found = HWND::default();
    unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let mut buf = [0u16; 64];
        // SAFETY: `buf` is a writable stack buffer of length 64.
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if len <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        if title == "Kinetik Wall" && is_existing_studio_process(hwnd) {
            // SAFETY: `lparam` points to `found` for the duration of `EnumWindows`.
            unsafe {
                *(lparam.0 as *mut HWND) = hwnd;
            }
            return BOOL(0);
        }
        BOOL(1)
    }
    // SAFETY: `found` lives on the stack across the synchronous `EnumWindows` call.
    unsafe {
        let _ = EnumWindows(Some(enum_window), LPARAM(&mut found as *mut HWND as isize));
    }
    (!found.0.is_null()).then_some(found)
}

fn focus_existing_studio() -> bool {
    for _ in 0..20 {
        if let Some(window) = find_existing_studio_window() {
            // SAFETY: `window` was verified to belong to another `kinetikwall-studio.exe` process.
            unsafe {
                let _ = ShowWindow(window, SW_RESTORE);
                let _ = SetForegroundWindow(window);
            }
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Library,
    Discover,
    Shaders,
    Audio,
    Displays,
    Performance,
    Settings,
}

impl Page {
    const ITEMS: [(Self, &'static str, &'static str); 6] = [
        (Self::Library, "Library", "library"),
        (Self::Discover, "Kinetik Store", "search"),
        (Self::Shaders, "HLSL Shaders", "shaders"),
        (Self::Audio, "Audio Reactive", "audio"),
        (Self::Displays, "Displays", "displays"),
        (Self::Performance, "Performance", "bolt"),
    ];

    fn title(self) -> &'static str {
        if self == Self::Settings {
            return "Settings";
        }
        Self::ITEMS
            .iter()
            .find(|item| item.0 == self)
            .map_or("", |item| item.1)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Videos,
    Shaders,
    Packs,
    Web,
    Favorites,
}

enum Dialog {
    Rename { id: String, title: String },
    Remove { id: String, title: String },
    AddUrl { url: String },
}

#[allow(dead_code)]
enum UpdateState {
    Idle,
    Checking,
    Downloading {
        version: String,
        downloaded: u64,
        total: u64,
    },
    Installing {
        version: String,
    },
    UpToDate,
    PortableAvailable {
        version: String,
    },
    Failed(String),
}

enum UpdateEvent {
    Checking,
    Downloading {
        version: String,
        downloaded: u64,
        total: u64,
    },
    ReadyToInstall {
        version: String,
        installer_path: PathBuf,
    },
    UpToDate {
        manual: bool,
    },
    PortableAvailable {
        version: String,
    },
    Failed {
        manual: bool,
        message: String,
    },
}

enum CatalogEvent {
    Cached(Vec<catalog::CatalogItem>),
    Loaded(Result<Vec<catalog::CatalogItem>, String>),
    Thumb(String, Vec<u8>),
    LibraryThumb(String, Vec<u8>),
}

struct Studio {
    page: Page,
    filter: Filter,
    search: String,
    selected: String,
    target: String,
    snapshot: Snapshot,
    connected: bool,
    connection_error: Option<String>,
    importing: bool,
    notice: Option<(String, bool, Instant)>,
    dialog: Option<Dialog>,
    previews: HashMap<String, Arc<[u8]>>,
    catalog_items: Vec<catalog::CatalogItem>,
    catalog_loading: bool,
    catalog_loaded_once: bool,
    catalog_error: Option<String>,
    catalog_thumbs: HashMap<String, Arc<[u8]>>,
    catalog_starting: HashSet<String>,
    library_thumb_loading: HashSet<String>,
    catalog_rx: mpsc::Receiver<CatalogEvent>,
    catalog_tx: mpsc::Sender<CatalogEvent>,
    fast_poll: Arc<AtomicBool>,
    live: Option<live_preview::Preview>,
    requests: mpsc::Sender<Command>,
    replies: mpsc::Receiver<(bool, anyhow::Result<Reply>)>,
    update_cmds: mpsc::Sender<(bool, bool)>,
    update_events: mpsc::Receiver<UpdateEvent>,
    update_state: UpdateState,
    auto_check_sent: bool,
    diag_sync_sent: bool,
    remote_flags: diagnostics::RemoteFlags,
    gpu_backend_name: String,
    gpu_vendor_name: String,
    started_at: Instant,
    pending_install: Option<(String, PathBuf, Instant)>,
    volume: u8,
    gain: f32,
    speed: f32,
    color: [u8; 3],
    brightness: f32,
    contrast: f32,
    saturation: f32,
    hue_shift: f32,
    blur: f32,
    vignette: f32,
    clock_scale: f32,
    clock_opacity: f32,
    render_scale: u8,
    gpu_pause_threshold: u8,
    focus_search: bool,
    transparent: bool,
}

impl Studio {
    fn new(
        ctx: &Context,
        render: Option<eframe::egui_wgpu::RenderState>,
        transparent: bool,
        remote_flags: diagnostics::RemoteFlags,
    ) -> Self {
        updater::cleanup_old_updates();
        let (gpu_backend_name, gpu_vendor_name) = render
            .as_ref()
            .map(|r| {
                let info = r.adapter.get_info();
                (format!("{:?}", info.backend), info.name.clone())
            })
            .unwrap_or_else(|| ("unknown".to_owned(), "unknown".to_owned()));
        let config = Config::default();
        let (requests, input) = mpsc::channel();
        let (output, replies) = mpsc::channel();
        let fast_poll = Arc::new(AtomicBool::new(false));
        let conn_fast_poll = fast_poll.clone();
        let conn_ctx = ctx.clone();
        thread::spawn(move || connection(input, output, conn_fast_poll, conn_ctx));
        let (update_cmds, update_rx) = mpsc::channel();
        let (update_tx, update_events) = mpsc::channel();
        let update_ctx = ctx.clone();
        thread::spawn(move || update_worker(update_rx, update_tx, update_ctx));
        let (catalog_tx, catalog_rx) = mpsc::channel();
        // Warm cached Discover items & thumbnails off-thread so opening Discover feels instant.
        let warm_tx = catalog_tx.clone();
        let warm_ctx = ctx.clone();
        thread::spawn(move || {
            if let Some(items) = catalog::load_cached_catalog_stale_ok() {
                let thumbs_to_send: Vec<(String, Vec<u8>)> = items
                    .iter()
                    .filter_map(|item| {
                        catalog::read_cached_thumbnail(&item.id).map(|b| (item.id.clone(), b))
                    })
                    .collect();
                let _ = warm_tx.send(CatalogEvent::Cached(items));
                for (id, bytes) in thumbs_to_send {
                    let _ = warm_tx.send(CatalogEvent::Thumb(id, bytes));
                }
                warm_ctx.request_repaint();
            }
        });
        Self {
            page: Page::Library,
            filter: Filter::All,
            search: String::new(),
            selected: config.current.clone(),
            target: String::new(),
            volume: config.volume,
            gain: config.audio_gain,
            speed: config.shader_speed,
            color: config.shader_color,
            brightness: config.brightness,
            contrast: config.contrast,
            saturation: config.saturation,
            hue_shift: config.hue_shift,
            blur: config.blur,
            vignette: config.vignette,
            clock_scale: config.clock_scale,
            clock_opacity: config.clock_opacity,
            render_scale: config.render_scale,
            gpu_pause_threshold: config.gpu_pause_threshold,
            focus_search: false,
            snapshot: Snapshot {
                config,
                ..Default::default()
            },
            connected: false,
            connection_error: None,
            importing: false,
            notice: None,
            dialog: None,
            previews: HashMap::new(),
            catalog_items: Vec::new(),
            catalog_loading: false,
            catalog_loaded_once: false,
            catalog_error: None,
            catalog_thumbs: HashMap::new(),
            catalog_starting: HashSet::new(),
            library_thumb_loading: HashSet::new(),
            catalog_rx,
            catalog_tx,
            fast_poll,
            live: render.map(live_preview::Preview::new),
            requests,
            replies,
            update_cmds,
            update_events,
            update_state: UpdateState::Idle,
            auto_check_sent: false,
            diag_sync_sent: false,
            remote_flags,
            gpu_backend_name,
            gpu_vendor_name,
            started_at: Instant::now(),
            pending_install: None,
            transparent,
        }
    }

    fn trigger_catalog_fetch(&mut self, force: bool, ctx: &Context) {
        if self.catalog_loading {
            return;
        }
        self.catalog_loading = true;
        self.catalog_error = None;
        let tx = self.catalog_tx.clone();
        let rep = ctx.clone();
        let existing_thumbs: HashSet<String> = self.catalog_thumbs.keys().cloned().collect();
        thread::spawn(move || {
            if !force && let Some(cached) = catalog::load_cached_catalog_stale_ok() {
                for item in &cached {
                    if !existing_thumbs.contains(&item.id)
                        && let Some(bytes) = catalog::read_cached_thumbnail(&item.id)
                    {
                        let _ = tx.send(CatalogEvent::Thumb(item.id.clone(), bytes));
                    }
                }
                let _ = tx.send(CatalogEvent::Cached(cached));
                rep.request_repaint();
            }
            let res = catalog::fetch_catalog(force).map_err(|e| e.to_string());
            let items_for_thumbs = res.as_ref().ok().cloned().unwrap_or_default();
            let _ = tx.send(CatalogEvent::Loaded(res));
            rep.request_repaint();

            // Emit any disk-cached thumbnails immediately before parallel network fetches.
            let mut missing = VecDeque::new();
            for item in items_for_thumbs {
                if let Some(bytes) = catalog::read_cached_thumbnail(&item.id) {
                    let _ = tx.send(CatalogEvent::Thumb(item.id, bytes));
                    rep.request_repaint();
                } else if !item.thumb_url.is_empty() {
                    missing.push_back(item);
                }
            }
            let worker_count = missing.len().min(4);
            if worker_count == 0 {
                return;
            }
            let queue = Arc::new(Mutex::new(missing));
            let mut handles = Vec::with_capacity(worker_count);
            for _ in 0..worker_count {
                let q = queue.clone();
                let t = tx.clone();
                let r = rep.clone();
                handles.push(thread::spawn(move || {
                    loop {
                        let next = q.lock().ok().and_then(|mut g| g.pop_front());
                        let Some(item) = next else {
                            break;
                        };
                        if let Some(bytes) = catalog::fetch_thumbnail_cached(&item) {
                            let _ = t.send(CatalogEvent::Thumb(item.id, bytes));
                            r.request_repaint();
                        }
                    }
                }));
            }
            for h in handles {
                let _ = h.join();
            }
        });
    }

    fn trigger_catalog_download(&mut self, item: catalog::CatalogItem) {
        if catalog_item_in_library(&self.snapshot.config.library, &item.id, &item.title) {
            return;
        }
        if self
            .snapshot
            .catalog_downloads
            .iter()
            .any(|entry| entry.id == item.id && entry.state.is_active())
            || self.catalog_starting.contains(&item.id)
        {
            return;
        }
        if !self.connected {
            self.notice = Some((
                "Waiting for the wallpaper daemon".into(),
                true,
                Instant::now(),
            ));
            return;
        }
        self.catalog_starting.insert(item.id.clone());
        self.fast_poll.store(true, Ordering::Release);
        self.command(Command::DownloadCatalog(item));
    }

    fn preload_library_thumbs(&mut self, ctx: &Context) {
        let mut jobs = Vec::new();
        for item in &self.snapshot.config.library {
            if self.previews.contains_key(&item.id) || self.library_thumb_loading.contains(&item.id)
            {
                continue;
            }
            if let Some(path) = item.thumbnail.as_deref() {
                self.library_thumb_loading.insert(item.id.clone());
                jobs.push((item.id.clone(), path.to_path_buf()));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let tx = self.catalog_tx.clone();
        let rep = ctx.clone();
        thread::spawn(move || {
            for (id, path) in jobs {
                let bytes = validate_thumbnail_path(&path)
                    .filter(|p| fs::metadata(p).is_ok_and(|meta| meta.len() <= 10 * 1024 * 1024))
                    .and_then(|p| fs::read(p).ok())
                    .unwrap_or_default();
                let _ = tx.send(CatalogEvent::LibraryThumb(id, bytes));
                rep.request_repaint();
            }
        });
    }

    fn trigger_update_check(&mut self, manual: bool, auto_update: bool) {
        if matches!(
            self.update_state,
            UpdateState::Checking
                | UpdateState::Downloading { .. }
                | UpdateState::Installing { .. }
        ) {
            return;
        }
        if self.update_cmds.send((manual, auto_update)).is_err() && manual {
            self.update_state = UpdateState::Failed("Update worker stopped".into());
        }
    }

    fn draw_update_overlay(&self, ctx: &Context) {
        let UpdateState::Installing { version } = &self.update_state else {
            return;
        };
        egui::Window::new("Installing Update")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.add_space(10.0);
                    ui.heading(format!("Installing Kinetik Wall v{version}..."));
                });
                ui.add_space(6.0);
                ui.label(
                    "Applying verified update in the background. Studio will reopen automatically.",
                );
            });
    }

    fn command(&mut self, command: Command) {
        if !self.connected {
            self.notice = Some((
                "Waiting for the wallpaper daemon".into(),
                true,
                Instant::now(),
            ));
            return;
        }
        if matches!(
            command,
            Command::Import(_)
                | Command::ImportKwallFolder(_)
                | Command::ImportWebFolder(_)
                | Command::ImportUrl(_)
        ) {
            self.importing = true;
        }
        if self.requests.send(command).is_err() {
            self.importing = false;
            self.notice = Some(("The daemon connection closed".into(), true, Instant::now()));
        }
    }

    fn pick(&mut self, shaders: bool) {
        if self.importing {
            return;
        }
        let picker = rfd::FileDialog::new().set_title("Add wallpaper");
        let picker = if shaders {
            picker.add_filter("Shaders", &["wgsl", "hlsl"])
        } else {
            picker.add_filter(
                "All Wallpapers",
                &[
                    "mp4", "webm", "mkv", "wgsl", "hlsl", "kwall", "json", "html", "htm", "zip",
                ],
            )
        };
        if let Some(paths) = picker.pick_files() {
            let paths: Vec<_> = paths
                .into_iter()
                .filter(|path| !path.as_os_str().is_empty())
                .collect();
            if !paths.is_empty() {
                self.command(Command::Import(paths));
            }
        }
    }

    fn pick_pack_folder(&mut self) {
        if self.importing {
            return;
        }
        if let Some(folder) = rfd::FileDialog::new()
            .set_title("Select native .kwall pack or data.js texture-shader folder")
            .pick_folder()
            && !folder.as_os_str().is_empty()
        {
            self.command(Command::ImportKwallFolder(folder));
        }
    }

    fn pick_web_folder(&mut self) {
        if self.importing {
            return;
        }
        if let Some(folder) = rfd::FileDialog::new()
            .set_title("Select HTML/JS interactive wallpaper folder")
            .pick_folder()
            && !folder.as_os_str().is_empty()
        {
            self.command(Command::ImportWebFolder(folder));
        }
    }

    fn open_url_dialog(&mut self) {
        self.dialog = Some(Dialog::AddUrl {
            url: "https://".into(),
        });
    }

    fn select_or_apply(&mut self, id: String, apply: bool) {
        self.selected = id.clone();
        if apply {
            self.command(Command::Apply {
                id,
                display: self.target.clone(),
            });
        }
    }

    fn receive(&mut self, ctx: &Context, ui_active: bool) {
        while let Ok((import, reply)) = self.replies.try_recv() {
            if import {
                self.importing = false;
            }
            match reply {
                Ok(reply) => {
                    let config = &reply.snapshot.config;
                    if config.library.len() < self.snapshot.config.library.len() {
                        self.previews.retain(|id, _| {
                            if config.wallpaper(id).is_some() {
                                return true;
                            }
                            ctx.forget_image(&format!("bytes://m7-preview-{id}.png"));
                            false
                        });
                        if config.library.is_empty()
                            && let Some(live) = &mut self.live
                        {
                            live.clear();
                        }
                    }
                    if config.wallpaper(&self.selected).is_none() {
                        self.selected = if config.wallpaper(&config.current).is_some() {
                            config.current.clone()
                        } else {
                            config
                                .library
                                .first()
                                .map_or_else(String::new, |item| item.id.clone())
                        };
                    }
                    if !self.target.is_empty()
                        && !reply
                            .snapshot
                            .displays
                            .iter()
                            .any(|display| display.id == self.target)
                    {
                        self.target.clear();
                    }
                    if !self.connected || !ui_active {
                        self.volume = config.volume;
                        self.gain = config.audio_gain;
                        self.speed = config.shader_speed;
                        self.color = config.shader_color;
                        self.brightness = config.brightness;
                        self.contrast = config.contrast;
                        self.saturation = config.saturation;
                        self.hue_shift = config.hue_shift;
                        self.blur = config.blur;
                        self.vignette = config.vignette;
                        self.clock_scale = config.clock_scale;
                        self.clock_opacity = config.clock_opacity;
                        self.render_scale = config.render_scale;
                        self.gpu_pause_threshold = config.gpu_pause_threshold;
                    }
                    self.connected = true;
                    self.connection_error = None;
                    let auto_update = reply.snapshot.config.auto_update;
                    let any_active_download = reply
                        .snapshot
                        .catalog_downloads
                        .iter()
                        .any(|entry| entry.state.is_active());
                    self.fast_poll.store(any_active_download, Ordering::Release);
                    self.catalog_starting.retain(|id| {
                        let in_lib =
                            self.catalog_items
                                .iter()
                                .find(|c| &c.id == id)
                                .is_some_and(|c| {
                                    catalog_item_in_library(
                                        &reply.snapshot.config.library,
                                        &c.id,
                                        &c.title,
                                    )
                                });
                        let tracked = reply.snapshot.catalog_downloads.iter().any(|e| &e.id == id);
                        !in_lib && !tracked
                    });
                    if let Some(err) = reply.error.as_deref()
                        && err.to_lowercase().contains("download")
                    {
                        self.catalog_starting.clear();
                    }
                    self.snapshot = reply.snapshot;
                    self.preload_library_thumbs(ctx);
                    if !self.diag_sync_sent && self.snapshot.config.diagnostics_enabled {
                        self.diag_sync_sent = true;
                        diagnostics::spawn_background_sync(
                            self.snapshot.clone(),
                            updater::CURRENT_VERSION.to_owned(),
                            self.gpu_backend_name.clone(),
                            self.gpu_vendor_name.clone(),
                        );
                    }
                    if !self.auto_check_sent {
                        self.auto_check_sent = true;
                        if auto_update && !self.remote_flags.pause_auto_update {
                            self.trigger_update_check(false, true);
                        }
                    }
                    if let Some(error) = reply.error {
                        self.notice = Some((error, true, Instant::now()));
                    } else if let Some(message) = reply.message {
                        self.notice = Some((message, false, Instant::now()));
                    }
                }
                Err(error) => {
                    let message = format!("Daemon connection lost. {error}");
                    if self.connected || import {
                        self.notice = Some((message.clone(), true, Instant::now()));
                    }
                    self.connection_error = Some(message);
                    self.connected = false;
                }
            }
        }
    }

    fn preview(&mut self, ui: &Ui, r: Rect, item: &Wallpaper, radius: egui::CornerRadius) {
        ui.painter()
            .rect_filled(r, radius, Color32::from_rgb(28, 22, 47));
        let bytes = self.previews.entry(item.id.clone()).or_insert_with(|| {
            item.thumbnail
                .as_deref()
                .and_then(validate_thumbnail_path)
                .filter(|path| fs::metadata(path).is_ok_and(|meta| meta.len() <= 10 * 1024 * 1024))
                .and_then(|path| fs::read(path).ok())
                .map(Arc::<[u8]>::from)
                .unwrap_or_default()
        });
        if !bytes.is_empty() {
            let ratio = r.width() / r.height();
            let source_ratio = if item.kind.shader() {
                16.0 / 9.0
            } else {
                item.width as f32 / item.height.max(1) as f32
            };
            let factor = ratio / source_ratio;
            let uv = Rect::from_center_size(
                pos2(0.5, 0.5),
                vec2(factor.min(1.0), factor.recip().min(1.0)),
            );
            Image::from_bytes(format!("bytes://m7-preview-{}.png", item.id), bytes.clone())
                .uv(uv)
                .corner_radius(radius)
                .paint_at(ui, r);
        } else {
            icon(
                ui,
                Rect::from_center_size(r.center(), Vec2::splat(30.0)),
                if item.kind.native_pack() {
                    "displays"
                } else if item.kind.web() {
                    "bolt"
                } else if item.kind.shader() {
                    "shaders"
                } else {
                    "play"
                },
            );
        }
    }

    fn header(&self, ui: &mut Ui, r: Rect) {
        let size = 27.0;
        let mark = rect(r.left() + 18.0, r.center().y - size * 0.5, size, size);
        ui.put(
            mark,
            Image::from_bytes(
                "bytes://kinetikwall-brand-header.png",
                include_bytes!("../../../assets/brand/kinetik_logo_512.png"),
            )
            .fit_to_exact_size(mark.size())
            .corner_radius(7),
        );
        ui.put(
            rect(r.left() + 54.0, r.center().y - 13.0, 157.0, 26.0),
            egui::Label::new(
                egui::RichText::new("Kinetik Wall")
                    .size(20.0)
                    .strong()
                    .color(style::fg()),
            )
            .selectable(false),
        );

        let p = ui.painter();
        let t = &self.snapshot.telemetry;
        let pill = Rect::from_center_size(r.center(), vec2(397.0, 30.0));
        style::panel(p, pill, 8);
        let online = if self.connected {
            Color32::from_rgb(67, 228, 146)
        } else {
            MUTED
        };
        p.circle_filled(pos2(pill.left() + 15.0, pill.center().y), 3.5, online);
        let fmt = |value: Option<f64>, unit: &str, precision| {
            value.map_or("—".into(), |v| format!("{v:.precision$}{unit}"))
        };
        let values = [
            format!("CPU {}", fmt(t.cpu, "%", 1)),
            format!("GPU {}", fmt(t.gpu, "%", 1)),
            format!("VRAM {}", fmt(t.vram_mb, " MB", 0)),
            format!("RAM {}", fmt(t.ram_mb, " MB", 0)),
        ];
        for (i, label) in values.iter().enumerate() {
            let x = pill.left() + 26.0 + i as f32 * 92.0;
            if i != 0 {
                p.line_segment(
                    [
                        pos2(x - 9.0, pill.top() + 8.0),
                        pos2(x - 9.0, pill.bottom() - 8.0),
                    ],
                    egui::Stroke::new(1.0, style::EDGE),
                );
            }
            text(
                p,
                pos2(x, pill.center().y),
                Align2::LEFT_CENTER,
                label,
                12.5,
                style::fg(),
            );
        }
        let button_width = 42.0;
        let pause_pill = match t.status.as_str() {
            "Paused for fullscreen app" => Some((
                "Paused · Fullscreen",
                Color32::from_rgba_unmultiplied(180, 83, 9, 210),
                Color32::from_rgb(254, 243, 199),
            )),
            "Paused for maximized window" => Some((
                "Paused · Maximized",
                Color32::from_rgba_unmultiplied(180, 83, 9, 210),
                Color32::from_rgb(254, 243, 199),
            )),
            "Paused (GPU threshold)" => Some((
                "Paused · GPU Limit",
                Color32::from_rgba_unmultiplied(194, 65, 12, 215),
                Color32::from_rgb(255, 237, 213),
            )),
            "Paused on battery" => Some((
                "Paused · Battery",
                Color32::from_rgba_unmultiplied(180, 83, 9, 210),
                Color32::from_rgb(254, 243, 199),
            )),
            "Paused" => Some((
                "Paused · Manual",
                Color32::from_rgba_unmultiplied(92, 64, 32, 200),
                Color32::from_rgb(253, 230, 138),
            )),
            "Playback unavailable" => Some((
                "Playback Error",
                Color32::from_rgba_unmultiplied(153, 27, 27, 220),
                Color32::from_rgb(254, 226, 226),
            )),
            _ => None,
        };
        if let Some((status_label, bg, fg)) = pause_pill {
            let status_rect = rect(
                r.right() - button_width * 3.0 - 150.0,
                r.center().y - 12.0,
                138.0,
                24.0,
            );
            p.rect_filled(status_rect, 7, bg);
            text(
                p,
                status_rect.center(),
                Align2::CENTER_CENTER,
                status_label,
                11.0,
                fg,
            );
        }
        let maximized = ui
            .ctx()
            .input(|i| i.viewport().maximized.unwrap_or(false));
        style::drag_region(
            ui,
            rect(
                r.left(),
                r.top(),
                r.width() - button_width * 3.0 - 4.0,
                r.height(),
            ),
        );
        let chrome = [
            ("win_minimize", "Minimize", ViewportCommand::Minimized(true)),
            (
                if maximized {
                    "win_restore"
                } else {
                    "win_maximize"
                },
                if maximized { "Restore" } else { "Maximize" },
                ViewportCommand::Maximized(!maximized),
            ),
            ("win_close", "Close Studio", ViewportCommand::Close),
        ];
        for (i, (symbol, tip, command)) in chrome.into_iter().enumerate() {
            let r = rect(
                r.right() - (3 - i) as f32 * button_width,
                r.top() + 2.0,
                button_width,
                r.height() - 4.0,
            );
            if button(ui, r, "", Some(symbol), Tone::Bare)
                .on_hover_text(tip)
                .clicked()
            {
                ui.ctx().send_viewport_cmd(command);
            }
        }
    }
}

impl eframe::App for Studio {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        if self.transparent {
            [0.0; 4]
        } else if style::is_light() {
            [241.0 / 255.0, 243.0 / 255.0, 246.0 / 255.0, 1.0]
        } else {
            [15.0 / 255.0, 12.0 / 255.0, 10.0 / 255.0, 1.0]
        }
    }

    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().minimized == Some(true) || !i.focused)
            && let Some(live) = &mut self.live
        {
            if self.snapshot.config.memory_saver {
                live.drop_cache();
            } else {
                live.clear();
            }
        } else if ctx.input(|i| i.pointer.hover_pos().is_none())
            && let Some(live) = &mut self.live
        {
            live.clear();
        }
        self.receive(ctx, ctx.input(|i| i.pointer.any_down()));
        if !self.auto_check_sent && self.started_at.elapsed() >= Duration::from_secs(3) {
            self.auto_check_sent = true;
            let auto_update = self.snapshot.config.auto_update;
            if auto_update && !self.remote_flags.pause_auto_update {
                self.trigger_update_check(false, true);
            }
        }
        while let Ok(event) = self.update_events.try_recv() {
            match event {
                UpdateEvent::Checking => {
                    self.update_state = UpdateState::Checking;
                }
                UpdateEvent::Downloading {
                    version,
                    downloaded,
                    total,
                } => {
                    self.update_state = UpdateState::Downloading {
                        version,
                        downloaded,
                        total,
                    };
                }
                UpdateEvent::ReadyToInstall {
                    version,
                    installer_path,
                } => {
                    self.update_state = UpdateState::Installing {
                        version: version.clone(),
                    };
                    self.pending_install = Some((version, installer_path, Instant::now()));
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                UpdateEvent::UpToDate { manual } => {
                    self.update_state = UpdateState::UpToDate;
                    if manual {
                        self.notice =
                            Some(("Kinetik Wall is up to date.".into(), false, Instant::now()));
                    }
                }
                UpdateEvent::PortableAvailable { version } => {
                    self.update_state = UpdateState::PortableAvailable { version };
                }
                UpdateEvent::Failed { manual, message } => {
                    if manual {
                        self.update_state = UpdateState::Failed(message.clone());
                        self.notice = Some((
                            format!("Update check failed: {message}"),
                            true,
                            Instant::now(),
                        ));
                    } else {
                        // Keep automatic offline/network failures silent in the UI; they are logged.
                        self.update_state = UpdateState::Idle;
                    }
                }
            }
        }
        while let Ok(event) = self.catalog_rx.try_recv() {
            match event {
                CatalogEvent::Cached(items) => {
                    if self.catalog_items.is_empty() {
                        self.catalog_items = items;
                    }
                }
                CatalogEvent::Loaded(Ok(items)) => {
                    self.catalog_loading = false;
                    self.catalog_loaded_once = true;
                    self.catalog_error = None;
                    self.catalog_items = items;
                }
                CatalogEvent::Loaded(Err(err)) => {
                    self.catalog_loading = false;
                    self.catalog_loaded_once = true;
                    self.catalog_error = Some(err);
                }
                CatalogEvent::Thumb(id, bytes) => {
                    self.catalog_thumbs.insert(id, Arc::from(bytes));
                }
                CatalogEvent::LibraryThumb(id, bytes) => {
                    self.library_thumb_loading.remove(&id);
                    self.previews.insert(id, Arc::from(bytes));
                }
            }
        }
        if self.page == Page::Discover && !self.catalog_loaded_once && !self.catalog_loading {
            self.trigger_catalog_fetch(false, ctx);
        }
        if let Some((version, installer_path, queued_at)) = self.pending_install.clone() {
            if queued_at.elapsed() >= Duration::from_millis(180) {
                self.pending_install = None;
                append_log(
                    "studio.log",
                    "INFO",
                    &format!("Handing off to silent installer for v{version}"),
                );
                match updater::launch_silent_installer(&installer_path) {
                    Ok(()) => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(error) => {
                        let message = format!("Could not start update installer: {error}");
                        append_log("studio.log", "ERROR", &message);
                        self.update_state = UpdateState::Failed(message.clone());
                        self.notice = Some((message, true, Instant::now()));
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if self.dialog.is_none() {
            let (ctrl_f, esc) = ctx.input(|i| {
                (
                    i.modifiers.command && i.key_pressed(egui::Key::F),
                    i.key_pressed(egui::Key::Escape),
                )
            });
            if ctrl_f {
                if !matches!(self.page, Page::Library | Page::Shaders) {
                    self.page = Page::Library;
                }
                self.focus_search = true;
            } else if esc && !self.search.is_empty() {
                self.search.clear();
            }
        }
        let drops = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_owned())
                .filter(|path| !path.as_os_str().is_empty())
                .collect::<Vec<_>>()
        });
        if !drops.is_empty() && !self.importing {
            let (folders, files): (Vec<_>, Vec<_>) = drops.into_iter().partition(|p| p.is_dir());
            if !files.is_empty() {
                self.command(Command::Import(files));
            }
            for folder in folders.into_iter().take(5) {
                let is_kwall =
                    folder.join("data.js").is_file() || folder.join("kwall.json").is_file();
                let is_web = folder.join("index.html").is_file()
                    || fs::read_dir(&folder).is_ok_and(|entries| {
                        entries.flatten().any(|e| {
                            e.path()
                                .extension()
                                .and_then(|x| x.to_str())
                                .is_some_and(|x| {
                                    x.eq_ignore_ascii_case("html") || x.eq_ignore_ascii_case("htm")
                                })
                        })
                    });
                if is_kwall {
                    self.command(Command::ImportKwallFolder(folder));
                } else if is_web {
                    self.command(Command::ImportWebFolder(folder));
                } else {
                    self.command(Command::ImportKwallFolder(folder));
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let root = ui.max_rect();
        let nav_width = (root.width() * 0.154).clamp(148.0, 190.0);
        let inspector_width = (root.width() * 0.278).clamp(278.0, 325.0);
        let header = rect(root.left(), root.top(), root.width(), 46.0);
        let nav = rect(
            root.left(),
            header.bottom(),
            nav_width,
            root.height() - header.height(),
        );
        let inspector = rect(
            root.right() - inspector_width,
            nav.top(),
            inspector_width,
            nav.height(),
        );
        let content = Rect::from_min_max(
            pos2(nav.right(), nav.top()),
            pos2(inspector.left(), root.bottom()),
        );
        style::apply_if_changed(
            ui.ctx(),
            self.snapshot.config.theme,
            self.snapshot.config.accent,
        );
        style::background(ui.painter(), root, nav, inspector, header);
        self.header(&mut child(ui, header, "header"), header);
        let mut nav_ui = child(ui, nav, "nav");
        for (i, (page, title, symbol)) in Page::ITEMS.into_iter().enumerate() {
            let r = rect(
                nav.left() + 9.0,
                nav.top() + 25.0 + i as f32 * 44.0,
                nav.width() - 18.0,
                38.0,
            );
            if style::navigation(&mut nav_ui, r, title, symbol, self.page == page).clicked() {
                self.page = page;
            }
        }
        let active_dl: Vec<_> = self
            .snapshot
            .catalog_downloads
            .iter()
            .filter(|e| e.state.is_active())
            .collect();
        let failed_dl_count = self
            .snapshot
            .catalog_downloads
            .iter()
            .filter(|e| matches!(e.state, CatalogDownloadState::Failed { .. }))
            .count();
        let settings = rect(
            nav.left() + 9.0,
            nav.bottom() - 48.0,
            nav.width() - 18.0,
            38.0,
        );
        if self.page != Page::Discover && (!active_dl.is_empty() || failed_dl_count > 0) {
            let pill = rect(
                nav.left() + 9.0,
                settings.top() - 42.0,
                nav.width() - 18.0,
                30.0,
            );
            let (label, is_err) = if let Some(first) = active_dl.first() {
                match &first.state {
                    CatalogDownloadState::Downloading { done, total } => {
                        let pct = if *total > 0 {
                            ((*done as f32 / *total as f32) * 100.0).clamp(0.0, 100.0)
                        } else {
                            0.0
                        };
                        (
                            if active_dl.len() > 1 {
                                format!("Downloading {} · {pct:.0}%", active_dl.len())
                            } else {
                                format!("Downloading · {pct:.0}%")
                            },
                            false,
                        )
                    }
                    CatalogDownloadState::Verifying => ("Verifying download…".into(), false),
                    CatalogDownloadState::Importing => ("Adding to Library…".into(), false),
                    CatalogDownloadState::Failed { .. } => ("Download failed".into(), true),
                }
            } else {
                (
                    format!(
                        "{failed_dl_count} download{} failed",
                        if failed_dl_count == 1 { "" } else { "s" }
                    ),
                    true,
                )
            };
            let bg = if is_err {
                Color32::from_rgba_unmultiplied(127, 29, 29, 175)
            } else {
                Color32::from_rgba_unmultiplied(8, 145, 178, 165)
            };
            let resp = nav_ui
                .interact(
                    pill,
                    nav_ui.scope_id().with("bg-dl-pill"),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Open Discover to view download status");
            nav_ui
                .painter()
                .rect_filled(pill, egui::CornerRadius::same(7), bg);
            style::clipped_text(
                nav_ui.painter(),
                pill.shrink2(vec2(8.0, 4.0)),
                &label,
                11.0,
                TEXT,
            );
            if resp.clicked() {
                self.page = Page::Discover;
            }
        }
        if style::navigation(
            &mut nav_ui,
            settings,
            "Settings",
            "settings",
            self.page == Page::Settings,
        )
        .clicked()
        {
            self.page = Page::Settings;
        }
        let center = content.shrink2(vec2(18.0, 16.0));
        self.content(&mut child(ui, center, self.page.title()), center);
        if let Some(live) = &mut self.live {
            live.finish_frame();
        }
        let right = inspector.shrink2(vec2(14.0, 15.0));
        self.inspector(&mut child(ui, right, "inspector"), right);
        self.draw_dialog(ui.ctx());
        self.draw_diagnostics_prompt(ui.ctx());
        self.draw_update_overlay(ui.ctx());
        self.notifications(ui, content);
    }
}

fn connection(
    commands: mpsc::Receiver<Command>,
    replies: mpsc::Sender<(bool, anyhow::Result<Reply>)>,
    fast_poll: Arc<AtomicBool>,
    ctx: Context,
) {
    let mut first = true;
    let mut poll_at = Instant::now();
    let mut restart_at = Instant::now();
    loop {
        let command = match commands.recv_timeout(poll_at.saturating_duration_since(Instant::now()))
        {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let interval = if fast_poll.load(Ordering::Acquire) {
                    Duration::from_millis(250)
                } else {
                    Duration::from_secs(2)
                };
                poll_at = Instant::now() + interval;
                Command::Status
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let importing = matches!(
            command,
            Command::Import(_)
                | Command::ImportKwallFolder(_)
                | Command::ImportWebFolder(_)
                | Command::ImportUrl(_)
        );
        let mut reply = send(&command);
        // Restart the daemon whenever it is unreachable, not just once, so a
        // crashed wallpaper engine comes back on its own. Cooldown prevents
        // process-spawn spam while it is starting up.
        if reply.is_err() && (first || restart_at.elapsed() >= Duration::from_secs(5)) {
            restart_at = Instant::now();
            reply = start_daemon().and_then(|mut child| {
                let until = Instant::now() + Duration::from_secs(8);
                loop {
                    match send(&Command::Status) {
                        Ok(status) => {
                            if matches!(command, Command::Status) {
                                break Ok(status);
                            }
                            break send(&command);
                        }
                        Err(_) => {
                            if let Ok(Some(exit)) = child.try_wait() {
                                let detail = last_daemon_log()
                                    .map(|line| format!(": {line}"))
                                    .unwrap_or_default();
                                anyhow::bail!("Wallpaper daemon exited ({exit}){detail}");
                            }
                            if Instant::now() >= until {
                                anyhow::bail!("Timed out waiting for the wallpaper daemon.");
                            }
                            thread::sleep(Duration::from_millis(150));
                        }
                    }
                }
            });
        }
        first = false;
        if replies.send((importing, reply)).is_err() {
            break;
        }
        ctx.request_repaint();
    }
}

fn start_daemon() -> anyhow::Result<Child> {
    let exe = std::env::current_exe()?.with_file_name("kinetikwall-daemon.exe");
    let child = Process::new(exe)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child)
}

fn last_daemon_log() -> Option<String> {
    let path: PathBuf = config_dir().ok()?.join("kinetikwall.log");
    let contents = fs::read_to_string(path).ok()?;
    contents
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_owned())
}

fn update_worker(
    commands: mpsc::Receiver<(bool, bool)>,
    events: mpsc::Sender<UpdateEvent>,
    ctx: Context,
) {
    while let Ok((mut manual, mut auto_update)) = commands.recv() {
        while let Ok((next_manual, next_auto)) = commands.try_recv() {
            manual |= next_manual;
            auto_update |= next_auto;
        }
        if !manual && !auto_update {
            continue;
        }
        let _ = events.send(UpdateEvent::Checking);
        ctx.request_repaint();

        match updater::check_latest() {
            Ok(None) => {
                let _ = events.send(UpdateEvent::UpToDate { manual });
            }
            Ok(Some(info)) => {
                append_log(
                    "studio.log",
                    "INFO",
                    &format!("Found GitHub release update v{}", info.version),
                );
                if !updater::is_installed_copy() {
                    let _ = events.send(UpdateEvent::PortableAvailable {
                        version: info.version,
                    });
                    ctx.request_repaint();
                    continue;
                }
                if !manual && updater::recently_failed(&info.version) {
                    append_log(
                        "studio.log",
                        "WARN",
                        &format!(
                            "Skipping auto-update to v{} due to recent failed attempt",
                            info.version
                        ),
                    );
                    let _ = events.send(UpdateEvent::UpToDate { manual: false });
                    ctx.request_repaint();
                    continue;
                }

                updater::record_attempt(&info.version);
                let _ = events.send(UpdateEvent::Downloading {
                    version: info.version.clone(),
                    downloaded: 0,
                    total: info.installer_size,
                });
                ctx.request_repaint();

                let mut last_report = Instant::now();
                let mut last_bytes = 0u64;
                let download_result = updater::download_and_verify(&info, |downloaded, total| {
                    if downloaded.saturating_sub(last_bytes) >= 128 * 1024
                        || last_report.elapsed() >= Duration::from_millis(120)
                        || (total > 0 && downloaded >= total)
                    {
                        last_bytes = downloaded;
                        last_report = Instant::now();
                        let _ = events.send(UpdateEvent::Downloading {
                            version: info.version.clone(),
                            downloaded,
                            total,
                        });
                        ctx.request_repaint();
                    }
                });

                match download_result {
                    Ok(installer_path) => {
                        append_log(
                            "studio.log",
                            "INFO",
                            &format!(
                                "Downloaded and verified installer for v{} at {}",
                                info.version,
                                installer_path.display()
                            ),
                        );
                        let _ = events.send(UpdateEvent::ReadyToInstall {
                            version: info.version,
                            installer_path,
                        });
                    }
                    Err(error) => {
                        append_log(
                            "studio.log",
                            "ERROR",
                            &format!("Update download/verification failed: {error:#}"),
                        );
                        let _ = events.send(UpdateEvent::Failed {
                            manual,
                            message: error.to_string(),
                        });
                    }
                }
            }
            Err(error) => {
                append_log(
                    "studio.log",
                    "WARN",
                    &format!("Update check failed: {error:#}"),
                );
                let _ = events.send(UpdateEvent::Failed {
                    manual,
                    message: error.to_string(),
                });
            }
        }
        ctx.request_repaint();
    }
}
