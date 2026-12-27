#![windows_subsystem = "windows"]

mod arena;
mod audio;
mod clock;
mod governor;
mod kwall;
mod memory;
mod proxy;
mod shader;
mod shell;
mod telemetry;
mod video;
mod web;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process::{Command as Process, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use kinetikwall_shared::{
    ALL_DISPLAYS, CatalogDownloadEntry, CatalogDownloadState, ClockSettings, Command, Config,
    Display, HotkeyPreset, Kind, PerfSettings, RESUME_MESSAGE, Reply, Scaling, Snapshot, Wallpaper,
    append_log, catalog, catalog_item_in_library, config_dir, config_path, displays, dpi_awareness,
    listen, read_message, send, set_startup,
    shaders::{MAX_SHADER_BYTES, read_hlsl},
    startup_enabled, validate_local_file, validate_safe_id, validate_thumbnail_path, write_message,
};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows::Win32::System::{
    Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
    Threading::{
        CreateMutexW, GetCurrentThread, ReleaseMutex, SetThreadPriority,
        THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
    },
};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
            UnregisterHotKey, VK_N, VK_RIGHT, VK_W,
        },
        WindowsAndMessaging::*,
    },
};
use windows::core::w;

const HOTKEY: i32 = 1;

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let message = info.to_string();
        append_log("daemon.log", "PANIC", &message);
        kinetikwall_shared::diagnostics::record_pending_crash("daemon", "PANIC", &message);
    }));
    dpi_awareness();
    if let Err(error) = run() {
        let detail = format!("{error:#}");
        log_error(&detail);
        kinetikwall_shared::diagnostics::record_pending_crash("daemon", "ERROR", &detail);
        let _ = writeln!(std::io::stderr(), "{detail}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("--enable-startup") => {
            set_startup(Some(std::env::current_exe()?.as_path()))?;
            return Ok(());
        }
        Some("--disable-startup") => {
            set_startup(None)?;
            return Ok(());
        }
        Some("--status") => {
            let _ = writeln!(
                std::io::stdout(),
                "{}",
                serde_json::to_string_pretty(&send(&Command::Status)?)?
            );
            return Ok(());
        }
        Some("--command-file") => {
            let path = args.next().context("A JSON command file is required")?;
            let validated = validate_local_file(Path::new(&path), Some(2 * 1024 * 1024))?;
            let cmd = serde_json::from_slice(&fs::read(validated)?)?;
            let _ = writeln!(
                std::io::stdout(),
                "{}",
                serde_json::to_string_pretty(&send(&cmd)?)?
            );
            return Ok(());
        }
        Some("--exit") => {
            let _ = send(&Command::Exit);
            return Ok(());
        }
        Some(_) => bail!("Unknown Kinetik Wall command"),
        None => {}
    }
    // Enforce a single daemon instance cleanly so logon + Studio launches never race on the pipe.
    // SAFETY: Creates or opens a per-session named mutex for the daemon lifetime.
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\KinetikWallDaemon")) }
        .context("Create Kinetik Wall daemon singleton")?;
    struct MutexGuard(windows::Win32::Foundation::HANDLE);
    impl Drop for MutexGuard {
        fn drop(&mut self) {
            // SAFETY: Releases and closes the mutex acquired above.
            unsafe {
                let _ = ReleaseMutex(self.0);
                let _ = CloseHandle(self.0);
            }
        }
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let _ = unsafe { CloseHandle(mutex) };
        let wait_until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < wait_until {
            if send(&Command::Status).is_ok() {
                append_log(
                    "daemon.log",
                    "INFO",
                    "Daemon already running and responsive; exiting duplicate launch",
                );
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100));
        }
        append_log(
            "daemon.log",
            "WARN",
            "Daemon singleton mutex is held but Status pipe did not respond within 2s",
        );
        return Ok(());
    }
    let _mutex_guard = MutexGuard(mutex);
    // Initialize COM as STA on the daemon UI/message thread BEFORE Media Foundation
    // so embedded Microsoft Edge WebView2 controllers always initialize cleanly.
    struct ComStaGuard(bool);
    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Paired with CoInitializeEx on the same thread.
                unsafe { CoUninitialize() };
            }
        }
    }
    // SAFETY: Called once on the main daemon thread before COM/WebView2/MF usage.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com_sta = ComStaGuard(com_hr.is_ok());
    let listener = match listen() {
        Ok(listener) => listener,
        Err(_) if send(&Command::Status).is_ok() => return Ok(()),
        Err(error) => return Err(error).context("Start Kinetik Wall named pipe"),
    };
    let _media = video::MediaRuntime::start()
        .map_err(|error| log_error(&format!("Video startup: {error:#}")))
        .ok();
    let config_missing = config_path().map(|path| !path.exists()).unwrap_or(false);
    let config = Config::load()?;
    // Apply user-selected process priority (defaults to BelowNormal so games & desktop stay snappy).
    memory::apply_process_priority(config.process_priority);
    // Re-write the logon task when it already exists so upgraded installs
    // pick up new task settings without reinstalling.
    if startup_enabled()
        && let Err(error) = set_startup(Some(std::env::current_exe()?.as_path()))
    {
        log_error(&format!("Could not refresh the logon task: {error:#}"));
    }
    let events = shell::Events::new()?;
    let hwnd = events.window.0;
    let (tx, rx) = mpsc::channel();
    let endpoint = Endpoint {
        target: hwnd.0 as isize,
        tx,
    };
    let tray = Tray::new(endpoint.clone(), !config.library.is_empty())?;
    let proxy_endpoint = endpoint.clone();
    let startup_endpoint = endpoint.clone();
    let seed_endpoint = endpoint.clone();
    let pipe_endpoint = endpoint.clone();
    thread::spawn(move || pipe_loop(listener, pipe_endpoint));
    let (proxy_tx, proxy_rx) = mpsc::channel();
    let proxy_paused = Arc::new(AtomicBool::new(false));
    let worker_paused = proxy_paused.clone();
    thread::Builder::new()
        .name("Kinetik Wall proxy".into())
        .spawn(move || {
            while let Ok(job) = proxy_rx.recv() {
                // Debounce a burst of jobs once, then build the whole batch
                // back to back instead of waiting again for every job.
                let mut batch = vec![job];
                let deadline = Instant::now() + Duration::from_secs(20);
                loop {
                    match proxy_rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    {
                        Ok(job) => batch.push(job),
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                for job in batch {
                    // Defer background transcoding while a fullscreen game or app is running
                    // so we never compete with games or recording software for NVENC/QuickSync.
                    while worker_paused.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_secs(2));
                    }
                    // SAFETY: This worker changes only its own scheduling priority.
                    let background = unsafe {
                        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN).is_ok()
                    };
                    let result = proxy::build(&job).map_err(|error| format!("{error:#}"));
                    if background {
                        // SAFETY: Ends the background mode started above on this thread.
                        let _ = unsafe {
                            SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END)
                        };
                    }
                    proxy_endpoint.post(Request::ProxyReady(job, result));
                }
            }
        })?;
    let bundled_examples_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("shaders").join("examples")));
    let bundled_names = BUNDLED_EXAMPLES;
    let retired_examples = RETIRED_EXAMPLES;
    let has_all_bundled = bundled_names.iter().all(|target| {
        config.library.iter().any(|item| {
            item.path
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(target))
        })
    });
    let has_stale_examples = bundled_examples_dir.as_deref().is_some_and(|dir| {
        let dir_lc = dir.to_string_lossy().to_ascii_lowercase();
        config.library.iter().any(|item| {
            item.path.as_deref().is_some_and(|p| {
                let p_lc = p.to_string_lossy().to_ascii_lowercase();
                p_lc.starts_with(&dir_lc)
                    && retired_examples.iter().any(|old| p_lc.ends_with(old))
            })
        })
    });
    let needs_seed =
        !config.seeded_examples || config_missing || !has_all_bundled || has_stale_examples;
    let existing_paths: HashSet<String> = config
        .library
        .iter()
        .filter_map(|item| {
            item.path
                .as_ref()
                .map(|path| path.to_string_lossy().to_ascii_lowercase())
        })
        .collect();
    let mut daemon = Daemon::new(config, hwnd, proxy_tx, proxy_paused, endpoint.clone());
    daemon.update_hotkey();
    daemon.refresh();
    thread::spawn(move || startup_endpoint.post(Request::Startup(startup_enabled())));
    if needs_seed {
        let _ = thread::Builder::new()
            .name("Kinetik Wall seed".into())
            .spawn(move || {
                if let Some((items, dir_present)) = seed_example_items(&existing_paths) {
                    seed_endpoint.post(Request::SeedExamples { items, dir_present });
                }
            });
    }
    let mut running = true;
    let mut tray_paused = false;
    let mut tray_muted = false;
    let mut tray_clock = false;
    let mut tray_has_wallpapers = !daemon.config.library.is_empty();
    // Logon storms Explorer with setting/display changes; coalesce the burst
    // into a single engine refresh instead of rebuilding over and over.
    let mut refresh_at: Option<Instant> = None;
    while running {
        let mut message = MSG::default();
        // SAFETY: This process owns the message queue and its windows.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                match message.message {
                    WM_QUIT => running = false,
                    shell::REFRESH => {
                        refresh_at
                            .get_or_insert_with(|| Instant::now() + Duration::from_millis(800));
                    }
                    WM_HOTKEY if message.wParam.0 == HOTKEY as usize => {
                        let _ = daemon.run_command(Command::Next);
                    }
                    _ => {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
        }
        if let Some(at) = refresh_at
            && Instant::now() >= at
        {
            refresh_at = None;
            daemon.refresh();
        }
        for request in rx.try_iter() {
            match request {
                Request::Pipe(command, reply) => {
                    let result = daemon.run_command(command);
                    let _ = reply.send(daemon.reply(result));
                }
                Request::Stop => running = false,
                Request::Import(result, reply) => {
                    let result =
                        result.and_then(|(items, errors)| daemon.save_import(items, errors));
                    let _ = reply.send(daemon.reply(result));
                }
                Request::CatalogImported { id, title, result } => {
                    daemon.finish_catalog_import(id, title, result);
                }
                Request::SeedExamples { items, dir_present } => {
                    daemon.seed_examples(items, dir_present);
                }
                Request::ProxyReady(job, result) => daemon.proxy_finished(job, result),
                Request::Startup(enabled) => daemon.startup = enabled,
                Request::Tray(action) => {
                    let result = match action {
                        TrayAction::Open => open_studio(),
                        TrayAction::Toggle => daemon
                            .run_command(Command::Pause(!daemon.config.paused))
                            .map(|_| ()),
                        TrayAction::Next => daemon.run_command(Command::Next).map(|_| ()),
                        TrayAction::Random => daemon.run_command(Command::Random).map(|_| ()),
                        TrayAction::ToggleMute => daemon
                            .run_command(Command::SetMuted(!daemon.config.muted))
                            .map(|_| ()),
                        TrayAction::ToggleClock => daemon
                            .run_command(Command::SetClock(ClockSettings {
                                show: !daemon.config.show_clock,
                                clock_24h: daemon.config.clock_24h,
                                show_date: daemon.config.clock_show_date,
                                show_seconds: daemon.config.clock_show_seconds,
                                position: daemon.config.clock_position,
                                layer: daemon.config.clock_layer,
                                style: daemon.config.clock_style,
                                accent_tint: daemon.config.clock_accent_tint,
                                scale: daemon.config.clock_scale,
                                opacity: daemon.config.clock_opacity,
                            }))
                            .map(|_| ()),
                        TrayAction::Exit => {
                            running = false;
                            Ok(())
                        }
                    };
                    if let Err(error) = result {
                        log_error(&format!("{error:#}"));
                    }
                }
            }
        }
        let has_wallpapers = !daemon.config.library.is_empty();
        if tray_has_wallpapers != has_wallpapers {
            tray_has_wallpapers = has_wallpapers;
            tray.toggle.set_enabled(has_wallpapers);
            tray.next.set_enabled(has_wallpapers);
            tray.random.set_enabled(has_wallpapers);
            tray.mute.set_enabled(has_wallpapers);
            tray.clock.set_enabled(has_wallpapers);
        }
        daemon.draw();
        if tray_paused != daemon.config.paused {
            tray_paused = daemon.config.paused;
            tray.toggle
                .set_text(if tray_paused { "Resume" } else { "Pause" });
        }
        if tray_muted != daemon.config.muted {
            tray_muted = daemon.config.muted;
            tray.mute
                .set_text(if tray_muted { "Unmute" } else { "Mute" });
        }
        if tray_clock != daemon.config.show_clock {
            tray_clock = daemon.config.show_clock;
            tray.clock.set_text(if tray_clock {
                "Hide Clock Overlay"
            } else {
                "Show Clock Overlay"
            });
        }
        if running {
            let mut timeout = daemon.wait();
            if let Some(at) = refresh_at {
                let until_refresh =
                    u32::try_from(at.saturating_duration_since(Instant::now()).as_millis())
                        .unwrap_or(u32::MAX);
                timeout = timeout.min(until_refresh);
            }
            // SAFETY: No handles are passed; the call wakes on input or timeout.
            unsafe {
                MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
    drop(daemon);
    drop(tray);
    tray_icon::TrayIconEvent::set_event_handler(None::<fn(tray_icon::TrayIconEvent)>);
    MenuEvent::set_event_handler(None::<fn(MenuEvent)>);
    Ok(())
}

fn log_error(error: &str) {
    append_log("daemon.log", "ERROR", error);
    if let Ok(dir) = config_dir() {
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("kinetikwall.log");
        // Keep the log bounded so it can never grow without limit.
        if fs::metadata(&path).is_ok_and(|meta| meta.len() > 1_000_000) {
            let _ = fs::rename(&path, dir.join("kinetikwall.log.old"));
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(file, "{error}");
        }
    }
}

type PipeReply = mpsc::SyncSender<Reply>;

enum Request {
    Pipe(Command, PipeReply),
    Import(Result<(Vec<Wallpaper>, Vec<String>)>, PipeReply),
    CatalogImported {
        id: String,
        title: String,
        result: Result<Wallpaper>,
    },
    SeedExamples {
        items: Vec<Wallpaper>,
        dir_present: bool,
    },
    ProxyReady(proxy::Job, std::result::Result<(), String>),
    Startup(bool),
    Tray(TrayAction),
    Stop,
}

#[derive(Clone)]
struct Endpoint {
    target: isize,
    tx: mpsc::Sender<Request>,
}

impl Endpoint {
    fn post(&self, request: Request) {
        if self.tx.send(request).is_ok() {
            // SAFETY: This is the daemon event window; a stale HWND fails at shutdown.
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(self.target as *mut _)),
                    shell::WAKE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
    }
}

fn pipe_loop(listener: interprocess::local_socket::Listener, endpoint: Endpoint) {
    use interprocess::local_socket::prelude::*;
    const MAX_CONCURRENT_CLIENTS: usize = 16;
    let active = Arc::new(AtomicUsize::new(0));
    struct ActiveGuard(Arc<AtomicUsize>);
    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }
    for stream in listener.incoming() {
        // A failed accept must never end IPC; keep serving the next client.
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if active.load(Ordering::Acquire) >= MAX_CONCURRENT_CLIENTS {
            drop(stream);
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        active.fetch_add(1, Ordering::AcqRel);
        let active_clone = active.clone();
        let endpoint = endpoint.clone();
        thread::spawn(move || {
            let _guard = ActiveGuard(active_clone);
            let Ok(command) = read_message(&stream) else {
                return;
            };
            let exit = matches!(command, Command::Exit);
            let is_import = matches!(
                command,
                Command::Import(_)
                    | Command::ImportKwallFolder(_)
                    | Command::ImportWebFolder(_)
                    | Command::ImportUrl(_)
            );
            let (tx, rx) = mpsc::sync_channel(1);
            match command {
                Command::Import(paths) => {
                    // Importing scans media and decodes thumbnails; run off-thread.
                    let import_endpoint = endpoint.clone();
                    thread::spawn(move || {
                        import_endpoint.post(Request::Import(import_files(paths), tx));
                    });
                }
                Command::ImportKwallFolder(folder) => {
                    let import_endpoint = endpoint.clone();
                    thread::spawn(move || {
                        import_endpoint.post(Request::Import(import_kwall_folder(folder), tx));
                    });
                }
                Command::ImportWebFolder(folder) => {
                    let import_endpoint = endpoint.clone();
                    thread::spawn(move || {
                        import_endpoint.post(Request::Import(import_web_folder(folder), tx));
                    });
                }
                Command::ImportUrl(url) => {
                    let import_endpoint = endpoint.clone();
                    thread::spawn(move || {
                        import_endpoint.post(Request::Import(import_url_item(url), tx));
                    });
                }
                command => endpoint.post(Request::Pipe(command, tx)),
            }
            let wait = if is_import {
                Duration::from_secs(120)
            } else {
                Duration::from_secs(30)
            };
            if let Ok(reply) = rx.recv_timeout(wait) {
                let _ = write_message(&stream, &reply);
            }
            if exit {
                endpoint.post(Request::Stop);
            }
        });
    }
}

#[derive(Clone, Copy)]
enum TrayAction {
    Open,
    Toggle,
    Next,
    Random,
    ToggleMute,
    ToggleClock,
    Exit,
}

struct Tray {
    _icon: TrayIcon,
    toggle: MenuItem,
    next: MenuItem,
    random: MenuItem,
    mute: MenuItem,
    clock: MenuItem,
}

impl Tray {
    fn new(endpoint: Endpoint, has_wallpapers: bool) -> Result<Self> {
        let menu = Menu::new();
        let open = MenuItem::new("Open Kinetik Wall", true, None);
        let toggle = MenuItem::new("Pause", has_wallpapers, None);
        let next = MenuItem::new("Next Wallpaper", has_wallpapers, None);
        let random = MenuItem::new("Random Wallpaper", has_wallpapers, None);
        let mute = MenuItem::new("Mute", has_wallpapers, None);
        let clock = MenuItem::new("Show Clock Overlay", has_wallpapers, None);
        let exit = MenuItem::new("Exit", true, None);
        menu.append_items(&[
            &open,
            &PredefinedMenuItem::separator(),
            &toggle,
            &next,
            &random,
            &PredefinedMenuItem::separator(),
            &mute,
            &clock,
            &PredefinedMenuItem::separator(),
            &exit,
        ])?;
        let actions = [
            (open.id().clone(), TrayAction::Open),
            (toggle.id().clone(), TrayAction::Toggle),
            (next.id().clone(), TrayAction::Next),
            (random.id().clone(), TrayAction::Random),
            (mute.id().clone(), TrayAction::ToggleMute),
            (clock.id().clone(), TrayAction::ToggleClock),
            (exit.id().clone(), TrayAction::Exit),
        ];
        let menu_target = endpoint.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some((_, action)) = actions.iter().find(|(id, _)| id == &event.id) {
                menu_target.post(Request::Tray(*action));
            }
        }));
        tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                tray_icon::TrayIconEvent::DoubleClick {
                    button: tray_icon::MouseButton::Left,
                    ..
                }
            ) {
                endpoint.post(Request::Tray(TrayAction::Open));
            }
        }));
        let mut reader = png::Decoder::new(Cursor::new(include_bytes!(
            "../../../assets/brand/kinetik_tray.png"
        )))
        .read_info()?;
        let mut bytes = vec![0; reader.output_buffer_size().context("Invalid tray icon")?];
        let info = reader.next_frame(&mut bytes)?;
        let icon = Icon::from_rgba(bytes, info.width, info.height)?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Kinetik Wall")
            .with_icon(icon)
            .build()?;
        Ok(Self {
            _icon: icon,
            toggle,
            next,
            random,
            mute,
            clock,
        })
    }
}

fn open_studio() -> Result<()> {
    Process::new(std::env::current_exe()?.with_file_name("kinetikwall-studio.exe"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Launch Kinetik Wall")?;
    Ok(())
}

struct Daemon {
    config: Config,
    display_list: Vec<Display>,
    engine: Option<Engine>,
    audio: Option<audio::Audio>,
    sampler: telemetry::Sampler,
    governor: governor::Governor,
    error: Option<String>,
    status: &'static str,
    retry: Option<Instant>,
    retry_failures: u32,
    last_watchdog: Instant,
    shell_request: Option<Instant>,
    legacy_shell_request: bool,
    hwnd: HWND,
    hotkey_registered: bool,
    registered_preset: HotkeyPreset,
    last_rotate: Instant,
    startup: bool,
    proxy_tx: mpsc::Sender<proxy::Job>,
    proxy_paused: Arc<AtomicBool>,
    proxy_pending: HashSet<PathBuf>,
    proxy_failed: HashMap<PathBuf, Instant>,
    proxy_ready_pending: bool,
    was_held: bool,
    endpoint: Endpoint,
    catalog_downloads: Arc<Mutex<Vec<CatalogDownloadEntry>>>,
    shared_gpu: Option<Arc<shader::Gpu>>,
    monitor_hz: u32,
    web_settings: Option<web::WebSettingsPopup>,
}

impl Daemon {
    fn new(
        config: Config,
        hwnd: HWND,
        proxy_tx: mpsc::Sender<proxy::Job>,
        proxy_paused: Arc<AtomicBool>,
        endpoint: Endpoint,
    ) -> Self {
        let registered_preset = config.hotkey_preset;
        Self {
            config,
            display_list: Vec::new(),
            engine: None,
            audio: None,
            sampler: telemetry::Sampler::new(),
            governor: governor::Governor::new(),
            error: None,
            status: "Starting",
            retry: None,
            retry_failures: 0,
            last_watchdog: Instant::now(),
            shell_request: None,
            legacy_shell_request: false,
            hwnd,
            hotkey_registered: false,
            registered_preset,
            last_rotate: Instant::now(),
            startup: false,
            proxy_tx,
            proxy_paused,
            proxy_pending: HashSet::new(),
            proxy_failed: HashMap::new(),
            proxy_ready_pending: false,
            was_held: false,
            endpoint,
            catalog_downloads: Arc::new(Mutex::new(Vec::new())),
            shared_gpu: None,
            monitor_hz: governor::primary_monitor_hz(),
            web_settings: None,
        }
    }

    fn refresh(&mut self) {
        let current = displays();
        let layout_changed = current != self.display_list;
        self.display_list = current;
        self.monitor_hz = governor::primary_monitor_hz();
        let status = if self.config.paused {
            "Paused"
        } else {
            RESUME_MESSAGE
        };
        let changed = self.status != status;
        self.status = status;
        if status != RESUME_MESSAGE || !self.config.has_selection(&self.display_list) {
            self.engine.take();
            self.audio.take();
            self.proxy_ready_pending = false;
            self.retry = None;
            self.retry_failures = 0;
            self.error = None;
            return;
        }
        if layout_changed {
            self.retry_failures = 0;
        }
        // Watchdog: re-attach when a wallpaper window ends up outside the
        // desktop slot, hidden, or out of Z-order (Explorer restarts, sleep/resume, DPI changes).
        let unhealthy = self.engine.as_ref().is_some_and(|e| !e.healthy());
        if layout_changed || unhealthy {
            self.engine.take();
        }
        if self.engine.is_none()
            && (changed || layout_changed || self.retry.is_none_or(|at| Instant::now() >= at))
        {
            match Engine::new(
                &self.config,
                &self.display_list,
                self.hwnd,
                &mut self.shared_gpu,
            ) {
                Ok(mut engine) => {
                    self.queue_proxy_jobs(engine.take_proxy_jobs());
                    self.engine = Some(engine);
                    self.proxy_ready_pending = false;
                    self.retry = None;
                    self.retry_failures = 0;
                    self.error = None;
                }
                Err(error) => {
                    let detail = format!("{error:#}");
                    if detail.to_ascii_lowercase().contains("lost")
                        || detail.to_ascii_lowercase().contains("device")
                    {
                        self.shared_gpu = None;
                    }
                    if self.error.as_ref() != Some(&detail) {
                        log_error(&detail);
                    }
                    self.error = Some(detail.clone());
                    let now = Instant::now();
                    let delay = if detail.contains("Explorer") && !detail.contains("elevated") {
                        if self
                            .shell_request
                            .is_none_or(|at| now - at >= Duration::from_secs(2))
                        {
                            shell::request_desktop(self.legacy_shell_request);
                            self.legacy_shell_request = !self.legacy_shell_request;
                            self.shell_request = Some(now);
                        }
                        Duration::from_millis(350)
                    } else {
                        self.retry_failures = self.retry_failures.saturating_add(1);
                        let secs = match self.retry_failures {
                            1 => 3,
                            2 => 8,
                            3 => 20,
                            _ => 60,
                        };
                        append_log(
                            "daemon.log",
                            "INFO",
                            &format!(
                                "Retrying wallpaper engine in {secs}s (attempt {})",
                                self.retry_failures
                            ),
                        );
                        Duration::from_secs(secs)
                    };
                    self.retry = Some(Instant::now() + delay);
                }
            }
        }
        let has_shader = self.engine.as_ref().is_some_and(Engine::has_shader);
        if self.config.audio_reactive && has_shader {
            self.audio.get_or_insert_with(audio::Audio::start);
        } else {
            self.audio.take();
        }
    }

    fn queue_proxy_jobs(&mut self, jobs: Vec<proxy::Job>) {
        for job in jobs {
            let cache = job.cache.clone();
            if let Some(retry_at) = self.proxy_failed.get(&cache) {
                if Instant::now() < *retry_at {
                    continue;
                }
                self.proxy_failed.remove(&cache);
            }
            if !self.proxy_pending.insert(cache.clone()) {
                continue;
            }
            if self.proxy_tx.send(job).is_err() {
                self.proxy_pending.remove(&cache);
                let retry_at = Instant::now() + Duration::from_secs(600);
                self.proxy_failed.insert(cache.clone(), retry_at);
                log_error(&format!(
                    "Could not queue playback proxy {}.",
                    cache.display()
                ));
            }
        }
    }

    fn proxy_finished(&mut self, job: proxy::Job, result: std::result::Result<(), String>) {
        self.proxy_pending.remove(&job.cache);
        if let Err(error) = result {
            // Retry the same proxy after a cooldown instead of giving up forever.
            self.proxy_failed
                .insert(job.cache.clone(), Instant::now() + Duration::from_secs(600));
            log_error(&format!(
                "Playback proxy for {} failed; original video remains active: {error}",
                job.source.display()
            ));
            return;
        }
        if !self.proxy_active(&job.wallpaper_id) || self.status != RESUME_MESSAGE {
            return;
        }
        // Avoid tearing down an actively playing wallpaper mid-playback (which stalls
        // heavy videos). Swap seamlessly on resume from hold or the next refresh/apply.
        if self.engine.is_some() && !self.was_held {
            self.proxy_ready_pending = true;
            append_log(
                "daemon.log",
                "INFO",
                &format!(
                    "Playback proxy ready for {}; deferring swap until hold resume or next apply.",
                    job.source.display()
                ),
            );
            return;
        }

        match Engine::new(
            &self.config,
            &self.display_list,
            self.hwnd,
            &mut self.shared_gpu,
        ) {
            Ok(mut engine) => {
                self.queue_proxy_jobs(engine.take_proxy_jobs());
                self.engine = Some(engine);
                self.proxy_ready_pending = false;
                self.retry = None;
                self.error = None;
            }
            Err(error) => {
                self.proxy_ready_pending = false;
                self.proxy_failed
                    .insert(job.cache, Instant::now() + Duration::from_secs(600));
                log_error(&format!(
                    "Verified playback proxy could not be opened; keeping the current wallpaper: {error:#}"
                ));
            }
        }
    }

    fn proxy_active(&self, wallpaper_id: &str) -> bool {
        if self.config.scaling == Scaling::Span {
            return self.config.current == wallpaper_id;
        }
        self.display_list.iter().any(|display| {
            self.config
                .wallpaper(self.config.assigned(&display.id))
                .is_some_and(|item| item.id == wallpaper_id)
        })
    }

    fn draw(&mut self) {
        if let Some(popup) = &mut self.web_settings {
            if !popup.is_alive() {
                self.web_settings = None;
                if let Some(engine) = &mut self.engine {
                    engine.reload_web();
                }
            } else {
                popup.sync_bounds();
            }
        }
        let now = Instant::now();
        if self.retry.is_some_and(|at| now >= at) {
            self.refresh();
        } else if now.duration_since(self.last_watchdog) >= Duration::from_secs(2) {
            self.last_watchdog = now;
            if self.engine.as_ref().is_some_and(|e| !e.healthy()) {
                self.refresh();
            }
        }
        if self.engine.is_none() {
            return;
        }
        // Hold the last frame while a fullscreen app owns the screen or the
        // battery policy says so — media engines and background proxy encoding
        // park so GPU/encoder headroom stays 100% free for games and recorders.
        let hold = self.governor.should_hold_ext(
            self.config.pause_fullscreen,
            self.config.pause_maximized,
            self.config.pause_battery,
            self.config.gpu_pause_threshold,
            self.sampler.render_gpu(),
        );
        let proxy_busy = hold
            || self.sampler.render_gpu().is_some_and(|g| g > 65.0)
            || self.governor.scale() < 1.0;
        self.proxy_paused.store(proxy_busy, Ordering::Release);
        if !hold && self.was_held && self.proxy_ready_pending {
            self.proxy_ready_pending = false;
            match Engine::new(
                &self.config,
                &self.display_list,
                self.hwnd,
                &mut self.shared_gpu,
            ) {
                Ok(mut next) => {
                    append_log(
                        "daemon.log",
                        "INFO",
                        "Swapped to verified playback proxy on resume from hold.",
                    );
                    self.queue_proxy_jobs(next.take_proxy_jobs());
                    self.engine = Some(next);
                    self.retry = None;
                    self.error = None;
                }
                Err(error) => {
                    log_error(&format!(
                        "Deferred playback proxy could not be opened on resume; keeping current wallpaper: {error:#}"
                    ));
                }
            }
        }
        if self.config.auto_rotate_minutes > 0
            && !self.config.paused
            && !hold
            && self.config.library.len() > 1
            && now.saturating_duration_since(self.last_rotate)
                >= Duration::from_secs(u64::from(self.config.auto_rotate_minutes) * 60)
        {
            self.last_rotate = now;
            let _ = self.run_command(Command::Next);
            return;
        }
        let Some(engine) = &mut self.engine else {
            return;
        };
        if hold {
            let entering_hold = !self.was_held;
            self.was_held = true;
            engine.hold_until(now + Duration::from_millis(500));
            engine.update_clocks(&self.config, true);
            if let Some(audio) = &self.audio {
                audio.set_paused(true);
            }
            for layer in &mut engine.layers {
                match &mut layer.kind {
                    LayerKind::Video(video, _) => video.set_paused(true),
                    LayerKind::Web(web) => web.set_paused(true),
                    LayerKind::Shader(_) => {}
                }
            }
            if entering_hold && self.config.memory_saver {
                memory::trim_working_set();
            }
            return;
        }
        if self.was_held {
            self.was_held = false;
            self.governor.on_resume(now);
            engine.wake_now(now);
        }
        if let Some(audio) = &self.audio {
            audio.set_paused(false);
        }
        for layer in &mut engine.layers {
            match &mut layer.kind {
                LayerKind::Video(video, _) => video.set_paused(false),
                LayerKind::Web(web) => web.set_paused(false),
                LayerKind::Shader(_) => {}
            }
        }
        engine.update_clocks(&self.config, false);
        if now < engine.next_frame() {
            return;
        }
        let audio = self
            .audio
            .as_ref()
            .map_or([0.0; 4], |audio| audio.levels(self.config.audio_gain));
        let started = Instant::now();
        let draw_result = engine.draw(
            now,
            &self.config,
            audio,
            self.governor.scale(),
            self.monitor_hz,
        );
        let frame_period = engine.frame_period(&self.config, self.governor.scale(), self.monitor_hz);
        let _ = self.sampler.update();
        let render_gpu = self.sampler.render_gpu();
        match draw_result {
            Ok(true) => self
                .governor
                .feed(render_gpu, started.elapsed(), frame_period),
            Ok(false) => {}
            Err(error) => {
                let detail = format!("{error:#}");
                log_error(&format!("Draw error (retrying in 3s): {detail}"));
                self.error = Some(detail);
                self.engine.take();
                self.retry = Some(now + Duration::from_secs(3));
            }
        }
    }

    fn wait(&self) -> u32 {
        let at = self.engine.as_ref().map(Engine::next_frame).or(self.retry);
        let mut ms = at.map_or(u32::MAX, |at| {
            (at.saturating_duration_since(Instant::now())
                .as_micros()
                .div_ceil(1000))
            .min(u128::from(u32::MAX - 1)) as u32
        });
        if self.config.show_clock {
            let cap = if self.config.clock_show_seconds {
                1000
            } else {
                15_000
            };
            ms = ms.min(cap);
        }
        if self.web_settings.is_some() {
            ms = ms.min(150);
        }
        ms
    }

    fn update_hotkey(&mut self) {
        let (mods, vk) = hotkey_spec(self.config.hotkey_preset);
        // SAFETY: Hotkey changes run on this window's owning thread.
        unsafe {
            if self.hotkey_registered
                && (!self.config.hotkey || self.registered_preset != self.config.hotkey_preset)
            {
                let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY);
                self.hotkey_registered = false;
            }
            if self.config.hotkey && !self.hotkey_registered {
                self.hotkey_registered =
                    RegisterHotKey(Some(self.hwnd), HOTKEY, mods, vk).is_ok();
                self.registered_preset = self.config.hotkey_preset;
                if !self.hotkey_registered {
                    log_error(&format!(
                        "Could not register {}; another application may own it.",
                        self.config.hotkey_preset.label()
                    ));
                }
            }
        }
    }

    fn reply(&mut self, result: Result<Option<String>>) -> Reply {
        let mut telemetry = if self.was_held {
            self.sampler.cached().clone()
        } else {
            self.sampler.update().clone()
        };
        telemetry.status = if !self.config.has_selection(&self.display_list) {
            "No wallpaper selected"
        } else if self.governor.fullscreen {
            "Paused for fullscreen app"
        } else if self.governor.maximized {
            "Paused for maximized window"
        } else if self.governor.gpu_capped {
            "Paused (GPU threshold)"
        } else if self.governor.battery {
            "Paused on battery"
        } else if self.error.is_some() && self.engine.is_none() {
            "Playback unavailable"
        } else {
            self.status
        }
        .into();
        telemetry.gpu_name = self
            .shared_gpu
            .as_ref()
            .map(|g| g.adapter.get_info().name)
            .unwrap_or_default();
        telemetry.monitor_hz = self.monitor_hz;
        telemetry.error = self
            .error
            .clone()
            .or_else(|| self.audio.as_ref().and_then(audio::Audio::error));
        telemetry.audio = self
            .audio
            .as_ref()
            .map_or([0.0; 4], |audio| audio.levels(self.config.audio_gain));
        let (message, error) = match result {
            Ok(message) => (message, None),
            Err(error) => (None, Some(format!("{error:#}"))),
        };
        let catalog_downloads = self
            .catalog_downloads
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default();
        Reply {
            snapshot: Snapshot {
                config: self.config.clone(),
                displays: self.display_list.clone(),
                telemetry,
                startup: self.startup,
                catalog_downloads,
            },
            message,
            error,
        }
    }

    fn run_command(&mut self, command: Command) -> Result<Option<String>> {
        let mut config = self.config.clone();
        let mut rebuild = false;
        let mut hotkey_added = false;
        let mut deleted_thumbnail = None;
        let notice = match command {
            Command::Status | Command::Exit => return Ok(None),
            Command::Import(_)
            | Command::ImportKwallFolder(_)
            | Command::ImportWebFolder(_)
            | Command::ImportUrl(_) => {
                bail!("Import must be prepared by the media worker")
            }
            Command::DownloadCatalog(item) => {
                return self.start_catalog_download(item);
            }
            Command::DismissCatalogError(id) => {
                if let Ok(mut list) = self.catalog_downloads.lock() {
                    list.retain(|entry| {
                        entry.id != id
                            || !matches!(entry.state, CatalogDownloadState::Failed { .. })
                    });
                }
                return Ok(None);
            }
            Command::Apply { id, display } => {
                if !validate_safe_id(&id) {
                    bail!("Invalid wallpaper identifier");
                }
                config
                    .wallpaper(&id)
                    .context("Wallpaper no longer exists")?;
                if display == ALL_DISPLAYS {
                    config.current = id;
                    config.assignments.clear();
                } else {
                    if !self.display_list.iter().any(|item| item.id == display) {
                        bail!("Display is disconnected");
                    }
                    if config.scaling == Scaling::Span {
                        config.scaling = Scaling::Fill;
                    }
                    config.assignments.insert(display, id);
                }
                config.paused = false;
                rebuild = true;
                Some("Wallpaper applied".into())
            }
            Command::Rename { id, title } => {
                if !validate_safe_id(&id) {
                    bail!("Invalid wallpaper identifier");
                }
                let title = title.trim();
                if title.is_empty() || title.chars().count() > 100 {
                    bail!("Enter a name between 1 and 100 characters.");
                }
                item_mut(&mut config, &id)?.title = title.into();
                None
            }
            Command::Favorite(id) => {
                if !validate_safe_id(&id) {
                    bail!("Invalid wallpaper identifier");
                }
                let wallpaper = item_mut(&mut config, &id)?;
                wallpaper.favorite = !wallpaper.favorite;
                None
            }
            Command::Remove(id) => {
                if !validate_safe_id(&id) {
                    bail!("Invalid wallpaper identifier");
                }
                let index = config
                    .library
                    .iter()
                    .position(|item| item.id == id)
                    .context("Wallpaper no longer exists")?;
                let removed = config.library.remove(index);
                deleted_thumbnail = removed.thumbnail;
                rebuild =
                    config.current == id || config.assignments.values().any(|item| item == &id);
                config.assignments.retain(|_, selected| selected != &id);
                if config.current == id {
                    config.current = config
                        .library
                        .first()
                        .map(|item| item.id.clone())
                        .unwrap_or_default();
                }
                Some("Wallpaper removed from library".into())
            }
            Command::Pause(paused) => {
                config.paused = paused;
                None
            }
            Command::Next => {
                let next = config.next().context("The library is empty")?;
                return self.run_command(Command::Apply {
                    id: next,
                    display: ALL_DISPLAYS.into(),
                });
            }
            Command::Random => {
                let next = config.random().context("The library is empty")?;
                return self.run_command(Command::Apply {
                    id: next,
                    display: ALL_DISPLAYS.into(),
                });
            }
            Command::SetVolume(value) => {
                config.volume = value.min(100);
                None
            }
            Command::SetMuted(value) => {
                config.muted = value;
                None
            }
            Command::SetFps(value) => {
                config.fps = value;
                None
            }
            Command::SetScaling(value) => {
                rebuild = (config.scaling == Scaling::Span) != (value == Scaling::Span);
                if value == Scaling::Span
                    && config.current.is_empty()
                    && let Some(id) = self
                        .display_list
                        .iter()
                        .find_map(|d| config.assignments.get(&d.id))
                {
                    config.current.clone_from(id);
                }
                config.scaling = value;
                None
            }
            Command::SetAudio(value) => {
                if value {
                    self.audio.take();
                }
                config.audio_reactive = value;
                None
            }
            Command::SetAudioGain(value) => {
                if !value.is_finite() {
                    bail!("Audio reactivity gain must be a finite number.");
                }
                config.audio_gain = value.clamp(0.0, 3.0);
                None
            }
            Command::SetShaderSpeed(value) => {
                if !value.is_finite() {
                    bail!("Shader speed must be a finite number.");
                }
                config.shader_speed = value.clamp(0.1, 3.0);
                None
            }
            Command::SetShaderColor(value) => {
                config.shader_color = value;
                None
            }
            Command::SetFullscreenPause(value) => {
                config.pause_fullscreen = value;
                None
            }
            Command::SetBatteryPause(value) => {
                config.pause_battery = value;
                None
            }
            Command::SetAutoUpdate(value) => {
                config.auto_update = value;
                None
            }
            Command::SetDiagnostics(value) => {
                config.diagnostics_enabled = value;
                config.diagnostics_prompt_shown = true;
                None
            }
            Command::DismissDiagnosticsPrompt => {
                config.diagnostics_prompt_shown = true;
                None
            }
            Command::SetStartup(value) => {
                set_startup(value.then(std::env::current_exe).transpose()?.as_deref())?;
                self.startup = value;
                return Ok(None);
            }
            Command::SetHotkey(value) => {
                if value && !self.hotkey_registered {
                    let (mods, vk) = hotkey_spec(config.hotkey_preset);
                    // SAFETY: This daemon owns and dispatches the window.
                    unsafe { RegisterHotKey(Some(self.hwnd), HOTKEY, mods, vk) }.with_context(
                        || format!("{} is unavailable", config.hotkey_preset.label()),
                    )?;
                    hotkey_added = true;
                }
                config.hotkey = value;
                None
            }
            Command::SetHotkeyPreset(preset) => {
                let previous = self.registered_preset;
                if config.hotkey && previous != preset {
                    // SAFETY: This daemon owns and dispatches the window.
                    unsafe {
                        let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY);
                        let (mods, vk) = hotkey_spec(preset);
                        if let Err(err) = RegisterHotKey(Some(self.hwnd), HOTKEY, mods, vk) {
                            let (pm, pvk) = hotkey_spec(previous);
                            let _ = RegisterHotKey(Some(self.hwnd), HOTKEY, pm, pvk);
                            return Err(err)
                                .with_context(|| format!("{} is unavailable", preset.label()));
                        }
                    }
                    self.registered_preset = preset;
                    self.hotkey_registered = true;
                }
                config.hotkey_preset = preset;
                None
            }
            Command::SetTheme(value) => {
                config.theme = value;
                None
            }
            Command::SetAccent(value) => {
                config.accent = value;
                None
            }
            Command::SetAutoRotate(minutes) => {
                config.auto_rotate_minutes = minutes.min(240);
                self.last_rotate = Instant::now();
                None
            }
            Command::SetFullResolution(value) => {
                config.full_resolution = value;
                rebuild = true;
                None
            }
            Command::SetShuffle(value) => {
                config.shuffle = value;
                None
            }
            Command::SetMouseInteractive(value) => {
                config.mouse_interactive = value;
                None
            }
            Command::SetCleanWebMode(value) => {
                config.clean_web_mode = value;
                None
            }
            Command::OpenWebSettings(id) => {
                if !validate_safe_id(&id) {
                    bail!("Invalid wallpaper identifier");
                }
                let item = config
                    .wallpaper(&id)
                    .cloned()
                    .context("Wallpaper no longer exists")?;
                if !item.kind.web() {
                    bail!("Built-in wallpaper settings are only for Web / HTML / ZIP wallpapers.");
                }
                // Drop any previous popup before opening a fresh one.
                self.web_settings = None;
                let popup = web::WebSettingsPopup::open(&item)?;
                self.web_settings = Some(popup);
                return Ok(Some(format!(
                    "Opened {} settings — close that window when done to apply live.",
                    item.title
                )));
            }
            Command::SetClock(settings) => {
                config.show_clock = settings.show;
                config.clock_24h = settings.clock_24h;
                config.clock_show_date = settings.show_date;
                config.clock_show_seconds = settings.show_seconds;
                config.clock_position = settings.position;
                config.clock_layer = settings.layer;
                config.clock_style = settings.style;
                config.clock_accent_tint = settings.accent_tint;
                config.clock_scale = if settings.scale.is_finite() {
                    settings.scale.clamp(0.5, 2.0)
                } else {
                    1.0
                };
                config.clock_opacity = if settings.opacity.is_finite() {
                    settings.opacity.clamp(0.2, 1.0)
                } else {
                    0.92
                };
                None
            }
            Command::SetPerformance(perf) => {
                let scale_clamped = perf.render_scale.clamp(50, 125);
                let gpu_thr = if perf.gpu_pause_threshold == 0 {
                    0
                } else {
                    perf.gpu_pause_threshold.clamp(50, 95)
                };
                if config.render_scale != scale_clamped
                    || config.full_resolution != perf.full_resolution
                    || config.hardware_decode != perf.hardware_decode
                {
                    rebuild = true;
                }
                config.performance_profile = perf.profile;
                config.fps = perf.fps;
                config.render_scale = scale_clamped;
                config.shader_quality = perf.shader_quality;
                config.memory_saver = perf.memory_saver;
                config.pause_fullscreen = perf.pause_fullscreen;
                config.pause_maximized = perf.pause_maximized;
                config.pause_battery = perf.pause_battery;
                config.gpu_pause_threshold = gpu_thr;
                config.process_priority = perf.process_priority;
                config.hardware_decode = perf.hardware_decode;
                config.ram_cache_limit = perf.ram_cache_limit;
                config.full_resolution = perf.full_resolution;
                memory::apply_process_priority(config.process_priority);
                if config.memory_saver {
                    memory::trim_working_set();
                }
                None
            }
            Command::TrimMemoryNow => {
                memory::trim_working_set();
                return Ok(Some("Background RAM optimized".into()));
            }
            Command::SetKwallMood(mood) => {
                config.kwall_mood = mood;
                None
            }
            Command::SetVisuals {
                brightness,
                contrast,
                saturation,
                hue_shift,
                blur,
                vignette,
            } => {
                config.brightness = brightness.clamp(0.2, 2.0);
                config.contrast = contrast.clamp(0.2, 2.0);
                config.saturation = saturation.clamp(0.0, 2.5);
                config.hue_shift = hue_shift.clamp(-180.0, 180.0);
                config.blur = blur.clamp(0.0, 20.0);
                config.vignette = vignette.clamp(0.0, 1.0);
                None
            }
            Command::ResetVisuals => {
                config.brightness = 1.0;
                config.contrast = 1.0;
                config.saturation = 1.0;
                config.hue_shift = 0.0;
                config.blur = 0.0;
                config.vignette = 0.0;
                config.shader_color = [255; 3];
                config.shader_speed = 1.0;
                None
            }
            Command::ClearAssignment(value) => {
                rebuild = config.assignments.remove(&value).is_some();
                None
            }
        };
        let mut replacement_jobs = Vec::new();
        let replacement = if rebuild && !config.paused && config.has_selection(&self.display_list) {
            let mut engine =
                Engine::new(&config, &self.display_list, self.hwnd, &mut self.shared_gpu)?;
            replacement_jobs = engine.take_proxy_jobs();
            Some(engine)
        } else {
            None
        };
        if let Err(error) = config.save() {
            if hotkey_added {
                // SAFETY: Rolls back this command's hotkey on the owning thread.
                let _ = unsafe { UnregisterHotKey(Some(self.hwnd), HOTKEY) };
            }
            return Err(error);
        }
        self.hotkey_registered |= hotkey_added;
        self.config = config;
        if rebuild {
            self.engine = replacement;
            self.proxy_ready_pending = false;
            self.retry = None;
            self.retry_failures = 0;
            self.error = None;
        }
        self.queue_proxy_jobs(replacement_jobs);
        if let Some(path) = deleted_thumbnail
            && let Some(safe) = validate_thumbnail_path(&path)
        {
            let _ = fs::remove_file(safe);
        }
        self.update_hotkey();
        self.refresh();
        if let Some(engine) = &mut self.engine {
            engine.update_clocks(&self.config, self.was_held);
        }
        Ok(notice)
    }

    fn save_import(
        &mut self,
        items: Vec<Wallpaper>,
        errors: Vec<String>,
    ) -> Result<Option<String>> {
        let mut config = self.config.clone();
        let mut accepted = Vec::new();
        for item in items {
            if library_contains_path(&config.library, item.path.as_deref()) {
                if let Some(path) = item.thumbnail {
                    let _ = fs::remove_file(path);
                }
            } else {
                accepted.push(item.clone());
                config.library.push(item);
            }
        }
        if let Err(error) = config.save() {
            clear_thumbnails(&accepted);
            return Err(error);
        }
        self.config = config;
        if accepted.is_empty() && !errors.is_empty() {
            bail!("{}", errors.join("\n"));
        }
        Ok(Some(if accepted.is_empty() {
            "Already in your library".into()
        } else if errors.is_empty() {
            format!("Added {} wallpaper(s)", accepted.len())
        } else {
            format!(
                "Added {} wallpaper(s); {} failed: {}",
                accepted.len(),
                errors.len(),
                errors.join("; ")
            )
        }))
    }

    fn start_catalog_download(&mut self, item: catalog::CatalogItem) -> Result<Option<String>> {
        if !catalog::is_valid_safe_id(&item.id) {
            bail!("Invalid catalog item identifier");
        }
        if !catalog::is_trusted_download_url(&item.download_url) {
            bail!("Untrusted catalog download URL");
        }
        if !catalog::is_valid_sha256_hex(&item.sha256) {
            bail!("Invalid catalog item checksum");
        }
        if catalog_item_in_library(&self.config.library, &item.id, &item.title) {
            if let Ok(mut list) = self.catalog_downloads.lock() {
                list.retain(|entry| entry.id != item.id);
            }
            return Ok(Some(format!(
                "\"{}\" is already in your Library",
                item.title
            )));
        }
        {
            let mut list = self
                .catalog_downloads
                .lock()
                .map_err(|_| anyhow::anyhow!("Download queue lock poisoned"))?;
            if let Some(existing) = list.iter_mut().find(|entry| entry.id == item.id) {
                if existing.state.is_active() {
                    return Ok(Some(format!("Already downloading \"{}\"", item.title)));
                }
                existing.title = item.title.clone();
                existing.state = CatalogDownloadState::Downloading {
                    done: 0,
                    total: item.size_bytes,
                };
            } else {
                if list.iter().filter(|e| e.state.is_active()).count() >= 4 {
                    bail!("Too many concurrent downloads (max 4). Wait for one to finish.");
                }
                list.push(CatalogDownloadEntry {
                    id: item.id.clone(),
                    title: item.title.clone(),
                    state: CatalogDownloadState::Downloading {
                        done: 0,
                        total: item.size_bytes,
                    },
                });
            }
        }

        let state = self.catalog_downloads.clone();
        let endpoint = self.endpoint.clone();
        let id_for_thread = item.id.clone();
        let title_for_thread = item.title.clone();
        let reply_title = item.title.clone();
        thread::Builder::new()
            .name("Kinetik Wall download".into())
            .spawn(move || {
                let set_state = |next: CatalogDownloadState| {
                    if let Ok(mut list) = state.lock()
                        && let Some(entry) = list.iter_mut().find(|e| e.id == id_for_thread)
                    {
                        entry.state = next;
                    }
                };
                let mut last_report = Instant::now();
                let mut last_bytes = 0u64;
                let download_res =
                    catalog::download_catalog_item_with_phase(&item, |phase| match phase {
                        catalog::DownloadPhase::Progress { done, total } => {
                            if done == 0
                                || done >= total
                                || done.saturating_sub(last_bytes) >= 64 * 1024
                                || last_report.elapsed() >= Duration::from_millis(100)
                            {
                                last_bytes = done;
                                last_report = Instant::now();
                                set_state(CatalogDownloadState::Downloading { done, total });
                            }
                        }
                        catalog::DownloadPhase::Verifying => {
                            set_state(CatalogDownloadState::Verifying);
                        }
                    });
                let path = match download_res {
                    Ok(path) => path,
                    Err(err) => {
                        let msg = format!("{err:#}");
                        log_error(&format!("Catalog download failed ({}): {msg}", item.id));
                        set_state(CatalogDownloadState::Failed { message: msg });
                        return;
                    }
                };

                set_state(CatalogDownloadState::Importing);
                let import_res = (|| -> Result<Wallpaper> {
                    let thumb_dir = config_dir()?.join("thumbnails");
                    fs::create_dir_all(&thumb_dir)?;
                    let _media = if item.kind == "video" {
                        Some(video::MediaRuntime::start()?)
                    } else {
                        None
                    };
                    let mut wp = prepare_item(&path, &thumb_dir)?;
                    let clean_title: String = item.title.trim().chars().take(100).collect();
                    if !clean_title.is_empty() {
                        wp.title = clean_title;
                    }
                    Ok(wp)
                })();
                endpoint.post(Request::CatalogImported {
                    id: id_for_thread,
                    title: title_for_thread,
                    result: import_res,
                });
            })
            .context("Start background download worker")?;

        Ok(Some(format!(
            "Downloading \"{}\" in background…",
            reply_title
        )))
    }

    fn finish_catalog_import(&mut self, id: String, title: String, result: Result<Wallpaper>) {
        match result {
            Ok(item) => {
                if let Err(err) = self.save_import(vec![item], Vec::new()) {
                    let msg = format!("{err:#}");
                    log_error(&format!("Catalog import save failed ({id}): {msg}"));
                    if let Ok(mut list) = self.catalog_downloads.lock()
                        && let Some(entry) = list.iter_mut().find(|e| e.id == id)
                    {
                        entry.state = CatalogDownloadState::Failed { message: msg };
                    }
                } else {
                    append_log(
                        "daemon.log",
                        "INFO",
                        &format!("Downloaded & imported catalog wallpaper \"{title}\" ({id})"),
                    );
                    if let Ok(mut list) = self.catalog_downloads.lock() {
                        list.retain(|entry| entry.id != id);
                    }
                }
            }
            Err(err) => {
                let msg = format!("{err:#}");
                log_error(&format!("Catalog import failed ({id}): {msg}"));
                if let Ok(mut list) = self.catalog_downloads.lock()
                    && let Some(entry) = list.iter_mut().find(|e| e.id == id)
                {
                    entry.state = CatalogDownloadState::Failed { message: msg };
                }
            }
        }
    }

    fn seed_examples(&mut self, items: Vec<Wallpaper>, dir_present: bool) {
        if !dir_present && items.is_empty() {
            return;
        }
        let mut config = self.config.clone();
        // Prune retired bundled shaders only from our own app examples directory
        // (never touch user-imported shaders located elsewhere).
        if let Some(examples_dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("shaders").join("examples")))
        {
            let dir_lc = examples_dir.to_string_lossy().to_ascii_lowercase();
            let retired = RETIRED_EXAMPLES;
            let mut removed_thumbs = Vec::new();
            config.library.retain(|item| {
                let Some(path) = item.path.as_deref() else {
                    return true;
                };
                let p_lc = path.to_string_lossy().to_ascii_lowercase();
                let is_retired =
                    p_lc.starts_with(&dir_lc) && retired.iter().any(|old| p_lc.ends_with(old));
                if is_retired {
                    if let Some(thumb) = &item.thumbnail {
                        removed_thumbs.push(thumb.clone());
                    }
                    if config.current == item.id {
                        config.current.clear();
                    }
                    config.assignments.retain(|_, v| v != &item.id);
                    false
                } else {
                    true
                }
            });
            for thumb in removed_thumbs {
                if let Some(safe) = validate_thumbnail_path(&thumb) {
                    let _ = fs::remove_file(safe);
                }
            }
        }
        let mut accepted = Vec::new();
        for item in items {
            if library_contains_path(&config.library, item.path.as_deref()) {
                if let Some(path) = item.thumbnail {
                    let _ = fs::remove_file(path);
                }
            } else {
                accepted.push(item.clone());
                config.library.push(item);
            }
        }
        config.seeded_examples = true;
        if let Err(error) = config.save() {
            clear_thumbnails(&accepted);
            log_error(&format!("Could not save seeded example shaders: {error:#}"));
            return;
        }
        self.config = config;
        self.refresh();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if self.hotkey_registered {
            // SAFETY: This process registered this window's hotkey.
            let _ = unsafe { UnregisterHotKey(Some(self.hwnd), HOTKEY) };
        }
    }
}

fn item_mut<'a>(config: &'a mut Config, id: &str) -> Result<&'a mut Wallpaper> {
    config
        .library
        .iter_mut()
        .find(|item| item.id == id)
        .context("Wallpaper no longer exists")
}

fn library_contains_path(library: &[Wallpaper], candidate: Option<&Path>) -> bool {
    let Some(candidate) = candidate else {
        return false;
    };
    let candidate = kinetikwall_shared::regular_path(candidate)
        .to_string_lossy()
        .into_owned();
    library.iter().any(|existing| {
        existing.path.as_ref().is_some_and(|path| {
            kinetikwall_shared::regular_path(path)
                .to_string_lossy()
                .eq_ignore_ascii_case(&candidate)
        })
    })
}

fn clear_thumbnails(items: &[Wallpaper]) {
    for path in items.iter().filter_map(|item| item.thumbnail.as_deref()) {
        let _ = fs::remove_file(path);
    }
}

fn import_files(paths: Vec<PathBuf>) -> Result<(Vec<Wallpaper>, Vec<String>)> {
    let paths: Vec<PathBuf> = paths
        .into_iter()
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    if paths.is_empty() || paths.len() > 30 {
        bail!("Add between 1 and 30 wallpapers at a time.");
    }
    let directory = config_dir()?.join("thumbnails");
    fs::create_dir_all(&directory)?;
    let mut media: Option<std::result::Result<video::MediaRuntime, String>> = None;
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        if Kind::from_path(&path).is_ok_and(Kind::video) {
            let state = media.get_or_insert_with(|| {
                video::MediaRuntime::start()
                    .context(
                        "Windows Media Foundation is unavailable. Install the Windows Media Feature Pack to use video wallpapers.",
                    )
                    .map_err(|error| format!("{error:#}"))
            });
            if let Err(msg) = state {
                errors.push(format!("Import {}: {msg}", path.display()));
                continue;
            }
        }
        match prepare_item(&path, &directory).with_context(|| format!("Import {}", path.display()))
        {
            Ok(item) => items.push(item),
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    if items.is_empty() {
        bail!("{}", errors.join("\n"));
    }
    Ok((items, errors))
}

fn hotkey_spec(preset: HotkeyPreset) -> (HOT_KEY_MODIFIERS, u32) {
    match preset {
        HotkeyPreset::CtrlAltRight => {
            (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(VK_RIGHT.0))
        }
        HotkeyPreset::CtrlAltN => (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(VK_N.0)),
        HotkeyPreset::CtrlShiftRight => (
            MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
            u32::from(VK_RIGHT.0),
        ),
        HotkeyPreset::CtrlShiftW => (MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, u32::from(VK_W.0)),
    }
}

fn import_kwall_folder(folder: PathBuf) -> Result<(Vec<Wallpaper>, Vec<String>)> {
    let thumb_dir = config_dir()?.join("thumbnails");
    fs::create_dir_all(&thumb_dir)?;
    let id = format!(
        "kwall-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    );
    let item = kwall::import_kwall_folder(&folder, &id, &thumb_dir)?;
    Ok((vec![item], Vec::new()))
}

fn import_web_folder(folder: PathBuf) -> Result<(Vec<Wallpaper>, Vec<String>)> {
    let thumb_dir = config_dir()?.join("thumbnails");
    fs::create_dir_all(&thumb_dir)?;
    let id = format!(
        "web-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    );
    let item = web::import_folder_wallpaper(&folder, &id, &thumb_dir)?;
    Ok((vec![item], Vec::new()))
}

fn import_url_item(raw_url: String) -> Result<(Vec<Wallpaper>, Vec<String>)> {
    let url = raw_url.trim().to_string();
    if !url.starts_with("https://") || url.len() > 2048 || url.contains(['\0', '\r', '\n', ' ']) {
        bail!("Enter a valid https:// web wallpaper URL.");
    }
    let host = url
        .trim_start_matches("https://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("Web Wallpaper");
    let title: String = if host.is_empty() {
        "Web Wallpaper".into()
    } else {
        host.chars().take(100).collect()
    };
    let id = format!(
        "url-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    );
    Ok((
        vec![Wallpaper {
            id,
            title,
            kind: Kind::Url,
            path: None,
            url: Some(url),
            favorite: false,
            width: 1920,
            height: 1080,
            fps: Some(60.0),
            thumbnail: None,
        }],
        Vec::new(),
    ))
}

const BUNDLED_EXAMPLES: [&str; 12] = [
    "ronin_storm.hlsl",
    "ronin_eclipse.hlsl",
    "void_singularity.hlsl",
    "koi_eclipse.hlsl",
    "kinetik_pulse.hlsl",
    "solar_aurora.hlsl",
    "amber_ember.hlsl",
    "cyber_rain.hlsl",
    "ocean_biolum.hlsl",
    "starfield_warp.hlsl",
    "minimal_waves.hlsl",
    "kinetik_constellation.html",
];

const RETIRED_EXAMPLES: [&str; 3] = [
    "anime_multiverse.hlsl",
    "nebula_drift.hlsl",
    "synthwave_grid.hlsl",
];

fn seed_example_items(existing_paths: &HashSet<String>) -> Option<(Vec<Wallpaper>, bool)> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let examples_dir = exe_dir.join("shaders").join("examples");
    if !examples_dir.is_dir() {
        return Some((Vec::new(), false));
    }
    let thumb_dir = match config_dir() {
        Ok(dir) => dir.join("thumbnails"),
        Err(error) => {
            log_error(&format!("Example seeding config dir: {error:#}"));
            return None;
        }
    };
    if let Err(error) = fs::create_dir_all(&thumb_dir) {
        log_error(&format!("Example seeding thumbnails dir: {error:#}"));
        return None;
    }
    let mut items = Vec::new();
    for name in BUNDLED_EXAMPLES {
        let candidate = examples_dir.join(name);
        if !candidate.is_file() {
            continue;
        }
        let path = match validate_local_file(&candidate, Some(MAX_SHADER_BYTES)) {
            Ok(path) => path,
            Err(error) => {
                log_error(&format!(
                    "Skip invalid example shader {}: {error:#}",
                    candidate.display()
                ));
                continue;
            }
        };
        if existing_paths.contains(&path.to_string_lossy().to_ascii_lowercase()) {
            continue;
        }
        if name.ends_with(".hlsl")
            && let Err(error) = read_hlsl(&path)
        {
            log_error(&format!(
                "Skip invalid example shader {}: {error:#}",
                path.display()
            ));
            continue;
        }
        match prepare_item(&path, &thumb_dir) {
            Ok(item) => items.push(item),
            Err(error) => {
                log_error(&format!(
                    "Example shader thumbnail for {} unavailable (seeding without thumbnail): {error:#}",
                    path.display()
                ));
                match prepare_item_metadata(&path, &thumb_dir) {
                    Ok((item, _)) => items.push(item),
                    Err(meta_err) => log_error(&format!(
                        "Could not seed example shader {}: {meta_err:#}",
                        path.display()
                    )),
                }
            }
        }
    }
    Some((items, true))
}

fn prepare_item_metadata(path: &Path, directory: &Path) -> Result<(Wallpaper, tempfile::TempPath)> {
    const MAX_VIDEO_BYTES: u64 = 4 * 1024 * 1024 * 1024;
    let kind = Kind::from_path(path)?;
    let max_bytes = if kind.shader() {
        MAX_SHADER_BYTES
    } else {
        MAX_VIDEO_BYTES
    };
    let path = validate_local_file(path, Some(max_bytes))?;
    let title: String = path
        .file_stem()
        .context("The wallpaper needs a filename")?
        .to_string_lossy()
        .trim()
        .chars()
        .take(100)
        .collect();
    if title.is_empty() {
        bail!("The wallpaper needs a filename");
    }
    let thumbnail = tempfile::Builder::new()
        .prefix("wall-")
        .suffix(".png")
        .tempfile_in(directory)?
        .into_temp_path();
    let id = thumbnail
        .file_stem()
        .context("Missing generated ID")?
        .to_string_lossy()
        .into_owned();
    let item = Wallpaper {
        id,
        title,
        kind,
        path: Some(path),
        url: None,
        favorite: false,
        width: 3840,
        height: 2160,
        fps: None,
        thumbnail: None,
    };
    Ok((item, thumbnail))
}

fn prepare_item(path: &Path, directory: &Path) -> Result<Wallpaper> {
    let kind = Kind::from_path(path)?;
    if kind.native_pack() {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent()
                .context("Native pack file must live inside a folder")?
        };
        let id = format!(
            "kwall-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis())
        );
        return kwall::import_kwall_folder(folder, &id, directory);
    }
    if kind == Kind::Zip {
        let id = format!(
            "zip-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis())
        );
        return web::import_zip_wallpaper(path, &id, directory);
    }
    let (mut item, thumbnail) = prepare_item_metadata(path, directory)?;
    if item.kind == Kind::Html {
        item.width = 1920;
        item.height = 1080;
        item.fps = Some(60.0);
        item.thumbnail = None;
        return Ok(item);
    }
    let source = item
        .path
        .as_deref()
        .context("Wallpaper source file is unavailable")?;
    if item.kind.shader() {
        shader::thumbnail(&item, &thumbnail)?;
    } else {
        (item.width, item.height, item.fps) = video::thumbnail(source, &thumbnail)?;
    }
    item.thumbnail = Some(thumbnail.keep()?);
    Ok(item)
}

enum LayerKind {
    Shader(Box<shader::DesktopShader>),
    Video(Box<video::DesktopVideo>, Option<f32>),
    Web(Box<web::DesktopWeb>),
}

struct Layer {
    kind: LayerKind,
    window: shell::Window,
    next_frame: Instant,
    bounds: shell::Bounds,
}

struct Engine {
    slot: shell::DesktopSlot,
    layers: Vec<Layer>,
    clocks: Vec<clock::ClockOverlay>,
    proxy_jobs: Vec<proxy::Job>,
    /// Weak-GPU profile: lower proxy ceiling and a 30 FPS cap.
    lite: bool,
}

impl Engine {
    fn new(
        config: &Config,
        displays: &[Display],
        host: HWND,
        shared_gpu: &mut Option<Arc<shader::Gpu>>,
    ) -> Result<Self> {
        let slot = shell::ensure_desktop_slot()?;
        let slot_desc = match slot {
            shell::DesktopSlot::WorkerW(_) => "WorkerW",
            shell::DesktopSlot::Raised {
                expect_worker: true,
                ..
            } => "Raised(WorkerW)",
            shell::DesktopSlot::Raised {
                expect_worker: false,
                ..
            } => "Raised(Fallback)",
        };
        append_log(
            "daemon.log",
            "INFO",
            &format!(
                "Attaching engine using desktop slot {slot_desc} across {} display(s)",
                displays.len()
            ),
        );
        let lite = video::is_lite_gpu();
        let mut layers = Vec::new();
        let mut proxy_jobs = Vec::new();
        if config.scaling == Scaling::Span {
            let bounds = shell::span(displays).context("No connected display")?;
            let item = config
                .wallpaper(&config.current)
                .context("No wallpaper selected")?;
            let (layer, job) =
                Self::layer(host, slot, bounds, config, item, true, lite, shared_gpu)?;
            layers.push(layer);
            proxy_jobs.extend(job);
        } else {
            let mut sound = false;
            for display in displays {
                if let Some(item) = config.wallpaper(config.assigned(&display.id)) {
                    let audio = item.kind.video() && !sound;
                    let (layer, job) = Self::layer(
                        host,
                        slot,
                        display.into(),
                        config,
                        item,
                        audio,
                        lite,
                        shared_gpu,
                    )?;
                    layers.push(layer);
                    proxy_jobs.extend(job);
                    sound |= audio;
                }
            }
        }
        if layers.is_empty() {
            bail!("No wallpaper or display is available");
        }
        for layer in &mut layers {
            // SAFETY: All layers are attached, rendered, and own their child windows.
            let _ = unsafe { ShowWindow(layer.window.0, SW_SHOWNOACTIVATE) };
            shell::ensure_zorder(&layer.window, slot, layer.bounds);
            if let LayerKind::Video(video, _) = &mut layer.kind {
                video.invalidate_frame();
            }
        }
        let mut clocks = Vec::new();
        for display in displays {
            match clock::ClockOverlay::new(display.into()) {
                Ok(mut overlay) => {
                    overlay.update(config, false);
                    clocks.push(overlay);
                }
                Err(error) => {
                    log_error(&format!(
                        "Clock overlay unavailable on {}: {error:#}",
                        display.label()
                    ));
                }
            }
        }
        Ok(Self {
            slot,
            layers,
            clocks,
            proxy_jobs,
            lite,
        })
    }

    fn update_clocks(&mut self, config: &Config, held: bool) {
        for overlay in &mut self.clocks {
            overlay.update(config, held);
        }
    }

    fn reload_web(&mut self) {
        for layer in &mut self.layers {
            if let LayerKind::Web(web) = &mut layer.kind {
                web.reload();
            }
        }
    }

    fn healthy(&self) -> bool {
        self.layers
            .iter()
            .all(|layer| shell::slot_healthy(self.slot, &layer.window, layer.bounds))
    }

    #[allow(clippy::too_many_arguments)]
    fn layer(
        host: HWND,
        slot: shell::DesktopSlot,
        bounds: shell::Bounds,
        config: &Config,
        item: &Wallpaper,
        audio: bool,
        lite: bool,
        shared_gpu: &mut Option<Arc<shader::Gpu>>,
    ) -> Result<(Layer, Option<proxy::Job>)> {
        let window = shell::wallpaper_window(host, bounds)?;
        shell::attach(&window, slot, bounds)?;

        let (kind, proxy_job) = if item.kind.web() {
            let desktop_web = web::DesktopWeb::new(window.0, bounds, item, config)?;
            (LayerKind::Web(Box::new(desktop_web)), None)
        } else {
            let is_shader_like = item.kind.shader() || item.kind.native_pack();
            let raw_source = item.path.as_deref().context(if is_shader_like {
                "Wallpaper source file is unavailable"
            } else {
                "Video has no file path"
            })?;
            let max_bytes = is_shader_like.then_some(MAX_SHADER_BYTES);
            let source = validate_local_file(raw_source, max_bytes)?;

            if is_shader_like {
                let (desktop_shader, gpu) = shader::DesktopShader::new(
                    shared_gpu.as_ref(),
                    window.0,
                    bounds,
                    item,
                    config.render_scale,
                    lite && !config.full_resolution,
                )?;
                if shared_gpu.is_none() {
                    *shared_gpu = Some(gpu);
                }
                (LayerKind::Shader(Box::new(desktop_shader)), None)
            } else {
                // Weak GPUs only cap proxies to 720p when full-resolution mode is turned off.
                let (plan_w, plan_h) = if lite && !config.full_resolution {
                    proxy::fit_bounds(bounds.width, bounds.height, 1280, 720)
                } else {
                    (bounds.width, bounds.height)
                };
                let plan = proxy::plan(
                    &item.id,
                    &source,
                    item.width,
                    item.height,
                    plan_w,
                    plan_h,
                    item.fps,
                    lite,
                );
                let (playback_path, proxy_job) = plan.map_or_else(
                    || (source.clone(), None),
                    |plan| (plan.playback_path, plan.job),
                );
                let open = |path: &Path| {
                    video::DesktopVideo::new(
                        window.0,
                        bounds.width,
                        bounds.height,
                        item,
                        path,
                        config,
                        audio,
                    )
                };
                let video = match open(&playback_path) {
                    Err(_) if playback_path != source => {
                        // The cached proxy is unreadable; remove it so it is rebuilt
                        // from the source instead of stalling every retry.
                        let _ = fs::remove_file(&playback_path);
                        open(&source)?
                    }
                    result => result?,
                };
                (LayerKind::Video(Box::new(video), item.fps), proxy_job)
            }
        };
        Ok((
            Layer {
                kind,
                window,
                next_frame: Instant::now(),
                bounds,
            },
            proxy_job,
        ))
    }

    fn take_proxy_jobs(&mut self) -> Vec<proxy::Job> {
        std::mem::take(&mut self.proxy_jobs)
    }

    fn next_frame(&self) -> Instant {
        self.layers
            .iter()
            .map(|layer| layer.next_frame)
            .min()
            .unwrap_or_else(Instant::now)
    }

    /// Push the next due frame out while the wallpaper is held, so the
    /// message loop sleeps instead of spinning.
    fn hold_until(&mut self, at: Instant) {
        for layer in &mut self.layers {
            layer.next_frame = at.max(layer.next_frame);
        }
    }

    /// Wake all layers immediately after leaving a fullscreen game or battery hold.
    fn wake_now(&mut self, now: Instant) {
        for layer in &mut self.layers {
            layer.next_frame = now;
        }
    }

    fn has_shader(&self) -> bool {
        self.layers
            .iter()
            .any(|layer| matches!(layer.kind, LayerKind::Shader(_)))
    }

    fn layer_period(&self, layer: &Layer, config: &Config, scale: f32, monitor_hz: u32) -> Duration {
        let hz = f64::from(monitor_hz.max(30));
        let default_fps = match layer.kind {
            LayerKind::Shader(_) => 30.0,
            LayerKind::Video(_, fps) => f64::from(fps.unwrap_or(30.0).clamp(1.0, 60.0)),
            LayerKind::Web(_) => 4.0, // WebView2 animates internally; daemon only syncs CSS/memory.
        };
        let mut target = config.fps.target(default_fps, hz);
        if matches!(config.fps, kinetikwall_shared::Fps::Auto) && self.lite && !config.full_resolution {
            target = target.min(30.0);
        }
        let fps = if matches!(layer.kind, LayerKind::Web(_)) {
            4.0
        } else {
            target * f64::from(scale.max(1.0 / 6.0))
        };
        Duration::from_secs_f64(fps.clamp(1.0, 240.0).recip())
    }

    fn frame_period(&self, config: &Config, scale: f32, monitor_hz: u32) -> Duration {
        self.layers
            .iter()
            .map(|layer| self.layer_period(layer, config, scale, monitor_hz))
            .min()
            .unwrap_or_else(|| Duration::from_secs_f64(1.0 / 30.0))
    }

    fn draw(
        &mut self,
        now: Instant,
        config: &Config,
        audio: [f32; 4],
        scale: f32,
        monitor_hz: u32,
    ) -> Result<bool> {
        let mut drew = false;
        let hz = f64::from(monitor_hz.max(30));
        let lite = self.lite;
        for layer in &mut self.layers {
            if now < layer.next_frame {
                continue;
            }
            let default_fps = match layer.kind {
                LayerKind::Shader(_) => 30.0,
                LayerKind::Video(_, fps) => f64::from(fps.unwrap_or(30.0).clamp(1.0, 60.0)),
                LayerKind::Web(_) => 4.0,
            };
            let mut target = config.fps.target(default_fps, hz);
            if matches!(config.fps, kinetikwall_shared::Fps::Auto) && lite && !config.full_resolution
            {
                target = target.min(30.0);
            }
            let fps = if matches!(layer.kind, LayerKind::Web(_)) {
                4.0
            } else {
                target * f64::from(scale.max(1.0 / 6.0))
            };
            let period = Duration::from_secs_f64(fps.clamp(1.0, 240.0).recip());
            let next = layer.next_frame + period;
            layer.next_frame = if next > now { next } else { now + period };
            drew = true;
            match &mut layer.kind {
                LayerKind::Shader(shader) => shader.draw(config, audio)?,
                LayerKind::Video(video, _) => video.draw(config)?,
                LayerKind::Web(web) => web.draw(config)?,
            }
        }
        Ok(drew)
    }
}
