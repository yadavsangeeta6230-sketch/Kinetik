use std::{
    collections::HashMap,
    path::PathBuf,
    process::{Command as ProcessCommand, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};
use m7wall_linux_shared::{
    ALL_DISPLAYS, APP_VERSION, Command, DisplayServer, Fps, Kind, Scaling, Snapshot, Wallpaper,
    build_support_report,
    catalog::{self, CatalogItem},
    send_command,
    updater::{self, UpdateInfo},
};

const BG_DARK: Color32 = Color32::from_rgb(16, 17, 28);
const BG_CARD: Color32 = Color32::from_rgb(31, 29, 44);
const BG_SIDEBAR: Color32 = Color32::from_rgb(22, 22, 34);
const ACCENT: Color32 = Color32::from_rgb(124, 58, 237);
const TEXT_MUTED: Color32 = Color32::from_rgb(156, 163, 175);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(48, 46, 68);
const WARN_AMBER: Color32 = Color32::from_rgb(245, 158, 11);

#[derive(Clone, Copy, Eq, PartialEq)]
enum Tab {
    Library,
    Discover,
    Shaders,
    Audio,
    Displays,
    Settings,
}

impl Tab {
    const ALL: [Self; 6] = [
        Self::Library,
        Self::Discover,
        Self::Shaders,
        Self::Audio,
        Self::Displays,
        Self::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Discover => "Discover",
            Self::Shaders => "Shaders",
            Self::Audio => "Audio",
            Self::Displays => "Displays",
            Self::Settings => "Settings",
        }
    }
}

enum CatalogMsg {
    Loaded(Result<Vec<CatalogItem>, String>),
    Thumb(String, Vec<u8>),
    Progress {
        id: String,
        done: u64,
        total: u64,
    },
    Downloaded {
        id: String,
        title: String,
        path: PathBuf,
    },
    DownloadFailed {
        id: String,
        message: String,
    },
}

enum UpdateMsg {
    SilentSkip,
    UpToDate,
    Available(UpdateInfo),
    Progress(u64, u64),
    Ready(UpdateInfo, PathBuf),
    Error { msg: String, manual: bool },
}

enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        done: u64,
        total: u64,
    },
    Ready {
        info: UpdateInfo,
        path: PathBuf,
    },
    Failed(String),
}

struct StudioApp {
    tab: Tab,
    snapshot: Option<Snapshot>,
    status_toast: Option<(String, Instant)>,
    error_toast: Option<(String, Instant)>,
    selected_display: String,
    search: String,
    favorites_only: bool,
    rename_target: Option<(String, String)>,
    last_poll: Instant,
    connected: bool,
    display_server: DisplayServer,
    thumbs: HashMap<String, egui::TextureHandle>,
    update_tx: Sender<UpdateMsg>,
    update_rx: Receiver<UpdateMsg>,
    update_state: UpdateState,
    auto_check_started: bool,
    draft_gain: f32,
    draft_speed: f32,
    draft_color: [u8; 3],
    drafts_initialized: bool,
    catalog_tx: Sender<CatalogMsg>,
    catalog_rx: Receiver<CatalogMsg>,
    catalog_items: Vec<CatalogItem>,
    catalog_loading: bool,
    catalog_loaded_once: bool,
    catalog_error: Option<String>,
    catalog_thumbs: HashMap<String, egui::TextureHandle>,
    catalog_thumb_requested: std::collections::HashSet<String>,
    catalog_downloads: HashMap<String, (u64, u64)>,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_dark_theme(&cc.egui_ctx);
        updater::cleanup_old_updates();
        let (update_tx, update_rx) = mpsc::channel();
        let (catalog_tx, catalog_rx) = mpsc::channel();
        let mut app = Self {
            tab: Tab::Library,
            snapshot: None,
            status_toast: None,
            error_toast: None,
            selected_display: ALL_DISPLAYS.to_owned(),
            search: String::new(),
            favorites_only: false,
            rename_target: None,
            last_poll: Instant::now() - Duration::from_secs(5),
            connected: false,
            display_server: DisplayServer::detect(),
            thumbs: HashMap::new(),
            update_tx,
            update_rx,
            update_state: UpdateState::Idle,
            auto_check_started: false,
            draft_gain: 1.0,
            draft_speed: 1.0,
            draft_color: [255, 255, 255],
            drafts_initialized: false,
            catalog_tx,
            catalog_rx,
            catalog_items: Vec::new(),
            catalog_loading: false,
            catalog_loaded_once: false,
            catalog_error: None,
            catalog_thumbs: HashMap::new(),
            catalog_thumb_requested: std::collections::HashSet::new(),
            catalog_downloads: HashMap::new(),
        };
        app.ensure_daemon_and_poll();
        app
    }

    fn trigger_catalog_fetch(&mut self, force_refresh: bool) {
        if self.catalog_loading {
            return;
        }
        self.catalog_loading = true;
        self.catalog_error = None;
        let tx = self.catalog_tx.clone();
        std::thread::spawn(move || {
            let res = catalog::fetch_catalog(force_refresh).map_err(|e| e.to_string());
            let _ = tx.send(CatalogMsg::Loaded(res));
        });
    }

    fn trigger_catalog_download(&mut self, item: CatalogItem) {
        if self.catalog_downloads.contains_key(&item.id) {
            return;
        }
        self.catalog_downloads
            .insert(item.id.clone(), (0, item.size_bytes));
        let tx = self.catalog_tx.clone();
        std::thread::spawn(move || {
            let id = item.id.clone();
            let title = item.title.clone();
            let prog_tx = tx.clone();
            let prog_id = id.clone();
            match catalog::download_verified(&item, move |done, total| {
                let _ = prog_tx.send(CatalogMsg::Progress {
                    id: prog_id.clone(),
                    done,
                    total,
                });
            }) {
                Ok(path) => {
                    let _ = tx.send(CatalogMsg::Downloaded { id, title, path });
                }
                Err(err) => {
                    let _ = tx.send(CatalogMsg::DownloadFailed {
                        id,
                        message: err.to_string(),
                    });
                }
            }
        });
    }

    fn drain_catalog_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.catalog_rx.try_recv() {
            match ev {
                CatalogMsg::Loaded(Ok(items)) => {
                    self.catalog_loading = false;
                    self.catalog_loaded_once = true;
                    self.catalog_error = None;
                    for item in &items {
                        if !item.thumb_url.is_empty()
                            && self.catalog_thumb_requested.insert(item.id.clone())
                        {
                            let tx = self.catalog_tx.clone();
                            let it = item.clone();
                            std::thread::spawn(move || {
                                if let Ok(bytes) = catalog::fetch_thumbnail(&it) {
                                    let _ = tx.send(CatalogMsg::Thumb(it.id, bytes));
                                }
                            });
                        }
                    }
                    self.catalog_items = items;
                }
                CatalogMsg::Loaded(Err(err)) => {
                    self.catalog_loading = false;
                    self.catalog_loaded_once = true;
                    self.catalog_error = Some(err);
                }
                CatalogMsg::Thumb(id, bytes) => {
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                        let handle = ctx.load_texture(
                            format!("cat_{id}"),
                            color,
                            egui::TextureOptions::LINEAR,
                        );
                        self.catalog_thumbs.insert(id, handle);
                    }
                }
                CatalogMsg::Progress { id, done, total } => {
                    self.catalog_downloads.insert(id, (done, total));
                }
                CatalogMsg::Downloaded { id, title, path } => {
                    self.catalog_downloads.remove(&id);
                    self.dispatch(Command::Import(vec![path]));
                    self.status_toast = Some((format!("Imported {title}"), Instant::now()));
                }
                CatalogMsg::DownloadFailed { id, message } => {
                    self.catalog_downloads.remove(&id);
                    self.error_toast =
                        Some((format!("Download failed: {message}"), Instant::now()));
                }
            }
        }
    }

    fn start_update_check(&mut self, manual: bool) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. }
        ) {
            return;
        }
        self.update_state = UpdateState::Checking;
        let tx = self.update_tx.clone();
        std::thread::spawn(move || match updater::check_latest() {
            Ok(Some(info)) => {
                if !manual && updater::recently_failed(&info.version) {
                    let _ = tx.send(UpdateMsg::SilentSkip);
                    return;
                }
                let _ = tx.send(UpdateMsg::Available(info));
            }
            Ok(None) => {
                let msg = if manual {
                    UpdateMsg::UpToDate
                } else {
                    UpdateMsg::SilentSkip
                };
                let _ = tx.send(msg);
            }
            Err(err) => {
                let _ = tx.send(UpdateMsg::Error {
                    msg: err.to_string(),
                    manual,
                });
            }
        });
    }

    fn start_update_download(&mut self, info: UpdateInfo) {
        if matches!(self.update_state, UpdateState::Downloading { .. }) {
            return;
        }
        updater::record_attempt(&info.version);
        self.update_state = UpdateState::Downloading {
            done: 0,
            total: info.asset_size,
            info: info.clone(),
        };
        let tx = self.update_tx.clone();
        std::thread::spawn(move || {
            let tx_prog = tx.clone();
            match updater::download_and_verify(&info, |done, total| {
                let _ = tx_prog.send(UpdateMsg::Progress(done, total));
            }) {
                Ok(path) => {
                    let _ = tx.send(UpdateMsg::Ready(info, path));
                }
                Err(err) => {
                    let _ = tx.send(UpdateMsg::Error {
                        msg: err.to_string(),
                        manual: true,
                    });
                }
            }
        });
    }

    fn drain_update_events(&mut self) {
        while let Ok(msg) = self.update_rx.try_recv() {
            match msg {
                UpdateMsg::SilentSkip => self.update_state = UpdateState::Idle,
                UpdateMsg::UpToDate => self.update_state = UpdateState::UpToDate,
                UpdateMsg::Available(info) => {
                    self.status_toast = Some((
                        format!("Update available: v{}", info.version),
                        Instant::now(),
                    ));
                    self.update_state = UpdateState::Available(info);
                }
                UpdateMsg::Progress(done, total) => {
                    if let UpdateState::Downloading { info, .. } = &self.update_state {
                        self.update_state = UpdateState::Downloading {
                            info: info.clone(),
                            done,
                            total,
                        };
                    }
                }
                UpdateMsg::Ready(info, path) => {
                    self.status_toast = Some((
                        format!("v{} verified (SHA-256) and ready", info.version),
                        Instant::now(),
                    ));
                    self.update_state = UpdateState::Ready { info, path };
                }
                UpdateMsg::Error { msg, manual } => {
                    if manual {
                        self.error_toast =
                            Some((format!("Update check failed: {msg}"), Instant::now()));
                        self.update_state = UpdateState::Failed(msg);
                    } else {
                        self.update_state = UpdateState::Idle;
                    }
                }
            }
        }
    }

    fn ensure_daemon_and_poll(&mut self) {
        if self.send(Command::Status).is_ok() {
            return;
        }
        spawn_daemon();
        std::thread::sleep(Duration::from_millis(250));
        let _ = self.send(Command::Status);
    }

    fn send(&mut self, cmd: Command) -> anyhow::Result<()> {
        match send_command(&cmd) {
            Ok(reply) => {
                self.connected = true;
                // drop GPU thumbnails for deleted items
                let ids: Vec<String> = reply
                    .snapshot
                    .config
                    .library
                    .iter()
                    .map(|w| w.id.clone())
                    .collect();
                self.thumbs.retain(|k, _| ids.contains(k));
                if !self.drafts_initialized {
                    self.draft_gain = reply.snapshot.config.audio_gain;
                    self.draft_speed = reply.snapshot.config.shader_speed;
                    self.draft_color = reply.snapshot.config.shader_color;
                    self.drafts_initialized = true;
                }
                self.snapshot = Some(reply.snapshot);
                if let Some(msg) = reply.message {
                    self.status_toast = Some((msg, Instant::now()));
                }
                if let Some(err) = reply.error {
                    self.error_toast = Some((err, Instant::now()));
                }
                Ok(())
            }
            Err(err) => {
                self.connected = false;
                Err(err)
            }
        }
    }

    fn dispatch(&mut self, cmd: Command) {
        if let Err(err) = self.send(cmd) {
            self.error_toast = Some((format!("Daemon unreachable: {err}"), Instant::now()));
        }
    }

    fn load_thumbnail(&mut self, ctx: &egui::Context, wp: &Wallpaper) -> Option<egui::TextureId> {
        if let Some(tex) = self.thumbs.get(&wp.id) {
            return Some(tex.id());
        }
        let path = wp.thumbnail.as_deref()?;
        let img = image::open(path).ok()?.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let handle = ctx.load_texture(&wp.id, color_image, egui::TextureOptions::LINEAR);
        let id = handle.id();
        self.thumbs.insert(wp.id.clone(), handle);
        Some(id)
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() {
            self.dispatch(Command::Import(dropped));
        }
    }

    fn pick_files(&mut self) {
        let files = rfd::FileDialog::new()
            .add_filter(
                "Media & Shaders",
                &["mp4", "webm", "mkv", "wgsl", "glsl", "frag"],
            )
            .pick_files();
        if let Some(paths) = files {
            let clean: Vec<PathBuf> = paths
                .into_iter()
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            if !clean.is_empty() {
                self.dispatch(Command::Import(clean));
            }
        }
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_dropped_files(ctx);
        self.drain_update_events();
        self.drain_catalog_events(ctx);
        if self.tab == Tab::Discover && !self.catalog_loaded_once && !self.catalog_loading {
            self.trigger_catalog_fetch(false);
        }
        if !self.auto_check_started
            && let Some(snap) = self.snapshot.as_ref()
        {
            self.auto_check_started = true;
            if snap.config.auto_update {
                self.start_update_check(false);
            }
        }
        let audio_live = self.tab == Tab::Audio
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.config.audio_reactive && !s.config.paused);
        let update_active = matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. }
        );
        let poll_interval = if audio_live || update_active {
            Duration::from_millis(120)
        } else {
            Duration::from_millis(1500)
        };
        if self.last_poll.elapsed() >= poll_interval {
            let _ = self.send(Command::Status);
            self.last_poll = Instant::now();
        }
        ctx.request_repaint_after(poll_interval);

        // Sidebar
        egui::SidePanel::left("m7wall_sidebar")
            .resizable(false)
            .exact_width(214.0)
            .frame(Frame::new().fill(BG_SIDEBAR).inner_margin(Margin::same(16)))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("M7Wallpaper")
                        .size(20.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.label(
                    RichText::new(format!("Linux Studio v{APP_VERSION}"))
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(18.0);

                for tab in Tab::ALL {
                    let active = self.tab == tab;
                    let fill = if active { ACCENT } else { Color32::TRANSPARENT };
                    let text_col = if active {
                        Color32::WHITE
                    } else {
                        Color32::from_rgb(209, 213, 219)
                    };
                    let btn =
                        egui::Button::new(RichText::new(tab.label()).color(text_col).size(14.0))
                            .fill(fill)
                            .min_size(Vec2::new(ui.available_width(), 34.0))
                            .corner_radius(CornerRadius::same(8));
                    if ui.add(btn).clicked() {
                        self.tab = tab;
                    }
                    ui.add_space(4.0);
                }

                ui.add_space(16.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("+ Add Wallpaper").color(Color32::WHITE))
                            .fill(Color32::from_rgb(49, 46, 75))
                            .min_size(Vec2::new(ui.available_width(), 36.0))
                            .corner_radius(CornerRadius::same(8)),
                    )
                    .clicked()
                {
                    self.pick_files();
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    if let Some(snap) = self.snapshot.as_ref() {
                        let paused = snap.config.paused;
                        let pause_lbl = if paused { "Resume" } else { "Pause" };
                        let cpu = snap
                            .telemetry
                            .cpu
                            .map(|c| format!("{c:.1}% CPU"))
                            .unwrap_or_else(|| "— CPU".to_owned());
                        let ram = snap
                            .telemetry
                            .ram_mb
                            .map(|m| format!("{m:.0} MB"))
                            .unwrap_or_else(|| "— MB".to_owned());
                        let status = snap.telemetry.status.clone();
                        ui.horizontal(|ui| {
                            if ui.button(pause_lbl).clicked() {
                                self.dispatch(Command::Pause(!paused));
                            }
                            if ui.button("Next").clicked() {
                                self.dispatch(Command::NextWallpaper);
                            }
                        });
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("{cpu} · {ram}"))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                        ui.label(
                            RichText::new(format!("{} · {}", self.display_server.os_tag(), status))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Daemon offline").size(11.0).color(WARN_AMBER));
                            if ui.small_button("Start").clicked() {
                                spawn_daemon();
                            }
                        });
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG_DARK).inner_margin(Margin::same(22)))
            .show(ctx, |ui| {
                if self.display_server == DisplayServer::GnomeWayland {
                    Frame::new()
                        .fill(Color32::from_rgb(56, 40, 16))
                        .stroke(Stroke::new(1.0, WARN_AMBER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    "GNOME Wayland lacks wlr-layer-shell. Switch to \
                                     GNOME on X11, or see packaging/gnome-wayland-note.md.",
                                )
                                .color(Color32::from_rgb(254, 243, 199))
                                .size(12.0),
                            );
                        });
                    ui.add_space(10.0);
                }

                let show_prompt = self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| !s.config.diagnostics_prompt_shown);
                if show_prompt {
                    Frame::new()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("Help improve M7Wallpaper?")
                                            .strong()
                                            .color(Color32::WHITE),
                                    );
                                    ui.label(
                                        RichText::new(
                                            "Optional anonymous health & crash counts (OFF by \
                                             default). No file paths, names, or screenshots.",
                                        )
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("No thanks").clicked() {
                                            self.dispatch(Command::DismissDiagnosticsPrompt);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new("Enable")
                                                    .fill(ACCENT)
                                                    .corner_radius(CornerRadius::same(6)),
                                            )
                                            .clicked()
                                        {
                                            self.dispatch(Command::SetDiagnostics(true));
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(10.0);
                }

                if let Some((msg, at)) = self.status_toast.clone() {
                    if at.elapsed() < Duration::from_secs(4) {
                        ui.label(RichText::new(msg).color(Color32::from_rgb(134, 239, 172)));
                    } else {
                        self.status_toast = None;
                    }
                }
                if let Some((err, at)) = self.error_toast.clone() {
                    if at.elapsed() < Duration::from_secs(6) {
                        ui.label(RichText::new(err).color(Color32::from_rgb(252, 165, 165)));
                    } else {
                        self.error_toast = None;
                    }
                }

                match self.tab {
                    Tab::Library => self.ui_library(ui, ctx, false),
                    Tab::Discover => self.ui_discover(ui),
                    Tab::Shaders => self.ui_library(ui, ctx, true),
                    Tab::Audio => self.ui_audio(ui),
                    Tab::Displays => self.ui_displays(ui),
                    Tab::Settings => self.ui_settings(ui, ctx),
                }
            });
    }
}

impl StudioApp {
    fn ui_discover(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Discover")
                    .size(22.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let lbl = if self.catalog_loading {
                    "Refreshing…"
                } else {
                    "Refresh"
                };
                if ui
                    .add_enabled(!self.catalog_loading, egui::Button::new(lbl))
                    .clicked()
                {
                    self.trigger_catalog_fetch(true);
                }
            });
        });
        ui.label(
            RichText::new("Curated online wallpapers — verified with SHA-256 before importing.")
                .size(12.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(12.0);

        if self.catalog_loading && self.catalog_items.is_empty() {
            ui.label(RichText::new("Loading online catalog…").color(TEXT_MUTED));
            return;
        }
        if let Some(err) = self.catalog_error.as_deref()
            && self.catalog_items.is_empty()
        {
            ui.label(
                RichText::new(format!("Could not load catalog: {err}"))
                    .color(Color32::from_rgb(252, 165, 165)),
            );
            return;
        }
        if self.catalog_items.is_empty() {
            ui.label(
                RichText::new("No online wallpapers published yet. Add items in Admin → Catalog.")
                    .color(TEXT_MUTED),
            );
            return;
        }

        let items = self.catalog_items.clone();
        let mut to_download = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for item in items {
                    let in_library = self.snapshot.as_ref().is_some_and(|s| {
                        s.config.library.iter().any(|w| {
                            w.title.eq_ignore_ascii_case(&item.title) || w.id.contains(&item.id)
                        })
                    });
                    ui.push_id(&item.id, |ui| {
                        Frame::new()
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_width(236.0);
                                if let Some(tex) = self.catalog_thumbs.get(&item.id) {
                                    ui.image(egui::load::SizedTexture::new(
                                        tex.id(),
                                        Vec2::new(236.0, 128.0),
                                    ));
                                } else {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(236.0, 128.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(6),
                                        Color32::from_rgb(28, 22, 47),
                                    );
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        item.kind.to_uppercase(),
                                        egui::FontId::proportional(13.0),
                                        TEXT_MUTED,
                                    );
                                }
                                ui.add_space(8.0);
                                ui.label(RichText::new(&item.title).strong().color(Color32::WHITE));
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {} · {}",
                                        item.kind.to_uppercase(),
                                        item.resolution,
                                        catalog::format_bytes(item.size_bytes)
                                    ))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(8.0);
                                if let Some((done, total)) = self.catalog_downloads.get(&item.id) {
                                    let pct = if *total > 0 {
                                        ((*done as f32 / *total as f32) * 100.0).clamp(0.0, 100.0)
                                    } else {
                                        0.0
                                    };
                                    ui.add_enabled(false, egui::Button::new(format!("{pct:.0}%")));
                                } else if in_library {
                                    ui.add_enabled(false, egui::Button::new("Downloaded"));
                                } else if ui
                                    .add(
                                        egui::Button::new("Download")
                                            .fill(ACCENT)
                                            .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    to_download = Some(item.clone());
                                }
                            });
                    });
                }
            });
        });
        if let Some(item) = to_download {
            self.trigger_catalog_download(item);
        }
    }

    fn ui_library(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, shaders_only: bool) {
        let heading = if shaders_only { "Shaders" } else { "Library" };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(heading)
                    .size(22.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.add_space(14.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search wallpapers…")
                    .desired_width(210.0),
            );
            if !self.search.is_empty() && ui.small_button("×").clicked() {
                self.search.clear();
            }
            ui.toggle_value(&mut self.favorites_only, "★ Favorites");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Drop files or Add").clicked() {
                    self.pick_files();
                }
            });
        });
        ui.add_space(12.0);

        let Some(snap) = self.snapshot.clone() else {
            ui.label(RichText::new("Waiting for m7wall-linux-daemon…").color(TEXT_MUTED));
            return;
        };
        let query = self.search.trim().to_ascii_lowercase();
        let items: Vec<Wallpaper> = snap
            .config
            .library
            .into_iter()
            .filter(|w| !shaders_only || w.kind.shader())
            .filter(|w| !self.favorites_only || w.favorite)
            .filter(|w| query.is_empty() || w.title.to_ascii_lowercase().contains(&query))
            .collect();

        if items.is_empty() {
            ui.label(RichText::new("No matching wallpapers yet.").color(TEXT_MUTED));
            return;
        }

        let current_id = snap.config.current;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for wp in items {
                    let is_active = wp.id == current_id;
                    let stroke = if is_active {
                        Stroke::new(2.0, ACCENT)
                    } else {
                        Stroke::new(1.0, BORDER_SUBTLE)
                    };
                    Frame::new()
                        .fill(BG_CARD)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(236.0);
                            if let Some(tex_id) = self.load_thumbnail(ctx, &wp) {
                                let sized =
                                    egui::load::SizedTexture::new(tex_id, Vec2::new(236.0, 128.0));
                                ui.image(sized);
                            } else {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(236.0, 128.0),
                                    egui::Sense::hover(),
                                );
                                draw_shader_card_preview(ui.painter(), rect, &wp);
                            }
                            ui.add_space(8.0);
                            ui.label(RichText::new(&wp.title).strong().color(Color32::WHITE));
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {}",
                                    wp.kind.label(),
                                    wp.resolution(),
                                    wp.frame_rate()
                                ))
                                .size(11.0)
                                .color(TEXT_MUTED),
                            );
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                let lbl = if is_active { "Active" } else { "Apply" };
                                if ui
                                    .add(
                                        egui::Button::new(lbl)
                                            .fill(if is_active {
                                                ACCENT
                                            } else {
                                                Color32::from_rgb(50, 46, 74)
                                            })
                                            .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    self.dispatch(Command::Apply {
                                        id: wp.id.clone(),
                                        display: self.selected_display.clone(),
                                    });
                                }
                                let fav = if wp.favorite { "★" } else { "☆" };
                                if ui.button(fav).clicked() {
                                    self.dispatch(Command::Favorite(wp.id.clone()));
                                }
                                if wp.kind != Kind::Builtin {
                                    if ui.button("Rename").clicked() {
                                        self.rename_target =
                                            Some((wp.id.clone(), wp.title.clone()));
                                    }
                                    if ui.button("Remove").clicked() {
                                        self.dispatch(Command::Remove(wp.id.clone()));
                                    }
                                }
                            });
                        });
                }
            });
        });

        if let Some((id, mut draft)) = self.rename_target.take() {
            let mut keep_open = true;
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            egui::Window::new("Rename wallpaper")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    let resp = ui.text_edit_singleline(&mut draft);
                    let enter = resp.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() || enter {
                            self.dispatch(Command::Rename {
                                id: id.clone(),
                                title: draft.clone(),
                            });
                            keep_open = false;
                        }
                        if ui.button("Cancel").clicked() || esc {
                            keep_open = false;
                        }
                    });
                });
            if keep_open && !esc {
                self.rename_target = Some((id, draft));
            }
        }
    }

    fn ui_audio(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Audio Reactivity")
                .size(22.0)
                .strong()
                .color(Color32::WHITE),
        );
        ui.label(
            RichText::new("Uses PipeWire / PulseAudio monitor output (parec or pw-record).")
                .size(12.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(14.0);

        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let mut enabled = snap.config.audio_reactive;
        if ui
            .checkbox(&mut enabled, "Enable audio-reactive shaders")
            .changed()
        {
            self.dispatch(Command::SetAudio(enabled));
        }
        let gain_resp =
            ui.add(egui::Slider::new(&mut self.draft_gain, 0.0..=3.0).text("Sensitivity"));
        if gain_resp.drag_stopped() || gain_resp.lost_focus() {
            self.dispatch(Command::SetAudioGain(self.draft_gain));
        }
        ui.add_space(14.0);
        for (name, val) in [
            ("Bass", snap.telemetry.audio[0]),
            ("Mid", snap.telemetry.audio[1]),
            ("Treble", snap.telemetry.audio[2]),
            ("Overall", snap.telemetry.audio[3]),
        ] {
            ui.horizontal(|ui| {
                ui.set_min_width(320.0);
                ui.label(format!("{name:<8}"));
                ui.add(egui::ProgressBar::new(val.clamp(0.0, 1.0)).desired_width(240.0));
            });
        }
    }

    fn ui_displays(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Displays")
                .size(22.0)
                .strong()
                .color(Color32::WHITE),
        );
        ui.add_space(12.0);
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        ui.label(
            RichText::new(format!("Session: {}", snap.telemetry.display_server)).color(TEXT_MUTED),
        );
        ui.add_space(10.0);

        egui::ComboBox::from_id_salt("target_display")
            .selected_text(if self.selected_display == ALL_DISPLAYS {
                "All displays"
            } else {
                self.selected_display.as_str()
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.selected_display,
                    ALL_DISPLAYS.to_owned(),
                    "All displays",
                );
                for d in &snap.displays {
                    ui.selectable_value(&mut self.selected_display, d.id.clone(), d.label());
                }
            });
        ui.add_space(12.0);

        for d in &snap.displays {
            Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(d.label()).strong().color(Color32::WHITE));
                            ui.label(
                                RichText::new(format!(
                                    "Position ({}, {}) · Scale {:.1}x",
                                    d.x, d.y, d.scale
                                ))
                                .size(11.0)
                                .color(TEXT_MUTED),
                            );
                        });
                        if snap.config.assignments.contains_key(&d.id) {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Reset to shared").clicked() {
                                        self.dispatch(Command::ClearAssignment(d.id.clone()));
                                    }
                                },
                            );
                        }
                    });
                });
            ui.add_space(6.0);
        }
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            RichText::new("Settings")
                .size(22.0)
                .strong()
                .color(Color32::WHITE),
        );
        ui.add_space(12.0);
        let Some(snap) = self.snapshot.clone() else {
            return;
        };

        egui::ComboBox::from_id_salt("fps_select")
            .selected_text(snap.config.fps.label())
            .show_ui(ui, |ui| {
                for fps in Fps::ALL {
                    if ui
                        .selectable_label(snap.config.fps == fps, fps.label())
                        .clicked()
                    {
                        self.dispatch(Command::SetFps(fps));
                    }
                }
            });

        egui::ComboBox::from_id_salt("scaling_select")
            .selected_text(snap.config.scaling.label())
            .show_ui(ui, |ui| {
                for scaling in Scaling::ALL {
                    if ui
                        .selectable_label(snap.config.scaling == scaling, scaling.label())
                        .clicked()
                    {
                        self.dispatch(Command::SetScaling(scaling));
                    }
                }
            });

        ui.add_space(8.0);
        let speed_resp =
            ui.add(egui::Slider::new(&mut self.draft_speed, 0.1..=3.0).text("Shader speed"));
        if speed_resp.drag_stopped() || speed_resp.lost_focus() {
            self.dispatch(Command::SetShaderSpeed(self.draft_speed));
        }

        let mut rgb = [
            self.draft_color[0] as f32 / 255.0,
            self.draft_color[1] as f32 / 255.0,
            self.draft_color[2] as f32 / 255.0,
        ];
        ui.horizontal(|ui| {
            ui.label("Shader tint");
            let color_resp = ui.color_edit_button_rgb(&mut rgb);
            let next_rgb = [
                (rgb[0] * 255.0).round() as u8,
                (rgb[1] * 255.0).round() as u8,
                (rgb[2] * 255.0).round() as u8,
            ];
            if color_resp.changed() {
                self.draft_color = next_rgb;
            }
            if (color_resp.drag_stopped() || color_resp.lost_focus())
                && self.draft_color != snap.config.shader_color
            {
                self.dispatch(Command::SetShaderColor(self.draft_color));
            }
            if ui.small_button("Reset").clicked() {
                self.draft_color = [255, 255, 255];
                self.dispatch(Command::SetShaderColor(self.draft_color));
            }
        });

        ui.add_space(10.0);
        let mut pause_fs = snap.config.pause_fullscreen;
        if ui
            .checkbox(
                &mut pause_fs,
                "Pause on fullscreen app (X11, Hyprland, Sway)",
            )
            .changed()
        {
            self.dispatch(Command::SetFullscreenPause(pause_fs));
        }
        let mut pause_bat = snap.config.pause_battery;
        if ui
            .checkbox(&mut pause_bat, "Pause on battery power")
            .changed()
        {
            self.dispatch(Command::SetBatteryPause(pause_bat));
        }
        let mut autostart = snap.autostart;
        if ui
            .checkbox(&mut autostart, "Launch daemon at login (XDG autostart)")
            .changed()
        {
            self.dispatch(Command::SetAutostart(autostart));
        }
        let mut auto_update = snap.config.auto_update;
        if ui
            .checkbox(&mut auto_update, "Auto-check updates (GitHub Releases)")
            .changed()
        {
            self.dispatch(Command::SetAutoUpdate(auto_update));
        }
        let mut diag = snap.config.diagnostics_enabled;
        if ui
            .checkbox(&mut diag, "Share anonymous diagnostics (opt-in)")
            .changed()
        {
            self.dispatch(Command::SetDiagnostics(diag));
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let busy = matches!(
                self.update_state,
                UpdateState::Checking | UpdateState::Downloading { .. }
            );
            let check_lbl = if matches!(self.update_state, UpdateState::Checking) {
                "Checking…"
            } else {
                "Check for updates"
            };
            if ui
                .add_enabled(!busy, egui::Button::new(check_lbl))
                .clicked()
            {
                self.start_update_check(true);
            }
            if ui.button("Copy bug report (redacted)").clicked() {
                let report = build_support_report(self.snapshot.as_ref());
                ctx.copy_text(report);
                self.status_toast = Some(("Copied redacted report".to_owned(), Instant::now()));
            }
            if ui.button("Stop daemon").clicked() {
                self.dispatch(Command::Exit);
            }
        });

        self.ui_update_status(ui, ctx);
    }

    fn ui_update_status(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut download_req: Option<UpdateInfo> = None;
        let mut install_req: Option<(UpdateInfo, PathBuf)> = None;
        let mut open_url_req: Option<String> = None;

        ui.add_space(8.0);
        match &self.update_state {
            UpdateState::Idle => {}
            UpdateState::Checking => {
                ui.label(
                    RichText::new("Checking GitHub Releases for Linux updates…")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            }
            UpdateState::UpToDate => {
                ui.label(
                    RichText::new(format!("Up to date (v{APP_VERSION})"))
                        .size(12.0)
                        .color(Color32::from_rgb(134, 239, 172)),
                );
            }
            UpdateState::Available(info) => {
                Frame::new()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, ACCENT))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Update available: v{} ({})",
                                info.version, info.asset_name
                            ))
                            .strong()
                            .color(Color32::WHITE),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if info.is_appimage && updater::running_appimage_path().is_some() {
                                if ui.button("Download update").clicked() {
                                    download_req = Some(info.clone());
                                }
                            } else if ui.button("Download & verify").clicked() {
                                download_req = Some(info.clone());
                            }
                            if ui.button("Open Release").clicked() {
                                open_url_req = Some(info.release_url.clone());
                            }
                        });
                    });
            }
            UpdateState::Downloading { info, done, total } => {
                let frac = if *total > 0 {
                    (*done as f32 / *total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.label(
                    RichText::new(format!(
                        "Downloading v{} ({:.1} / {:.1} MB)…",
                        info.version,
                        *done as f64 / (1024.0 * 1024.0),
                        *total as f64 / (1024.0 * 1024.0),
                    ))
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add(egui::ProgressBar::new(frac).desired_width(280.0));
            }
            UpdateState::Ready { info, path } => {
                Frame::new()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, Color32::from_rgb(34, 197, 94)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("v{} verified (SHA-256)", info.version))
                                .color(Color32::from_rgb(134, 239, 172)),
                        );
                        ui.horizontal(|ui| {
                            if info.is_appimage && updater::running_appimage_path().is_some() {
                                if ui.button("Update & Restart").clicked() {
                                    install_req = Some((info.clone(), path.clone()));
                                }
                            } else if ui.button("Open Release").clicked() {
                                open_url_req = Some(info.release_url.clone());
                            }
                        });
                        if !(info.is_appimage && updater::running_appimage_path().is_some()) {
                            ui.label(
                                RichText::new(format!("Saved to: {}", path.display()))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
            }
            UpdateState::Failed(err) => {
                ui.label(
                    RichText::new(format!("Update failed: {err}"))
                        .size(12.0)
                        .color(Color32::from_rgb(252, 165, 165)),
                );
            }
        }

        if let Some(info) = download_req {
            self.start_update_download(info);
        }
        if let Some(url) = open_url_req {
            updater::open_url(&url);
        }
        if let Some((_, path)) = install_req {
            match updater::apply_appimage_and_relaunch(&path) {
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(err) => {
                    self.error_toast =
                        Some((format!("Could not install update: {err}"), Instant::now()));
                }
            }
        }
    }
}

fn draw_shader_card_preview(painter: &egui::Painter, rect: egui::Rect, wp: &Wallpaper) {
    let (top, bot, accent) = match wp.shader_id.as_deref() {
        Some("ronin_storm") => (
            Color32::from_rgb(14, 18, 28),
            Color32::from_rgb(36, 12, 18),
            Color32::from_rgb(220, 48, 56),
        ),
        Some("void_singularity") => (
            Color32::from_rgb(8, 10, 18),
            Color32::from_rgb(28, 14, 6),
            Color32::from_rgb(245, 168, 82),
        ),
        Some("koi_eclipse") => (
            Color32::from_rgb(10, 32, 34),
            Color32::from_rgb(18, 46, 44),
            Color32::from_rgb(235, 92, 52),
        ),
        _ => (
            Color32::from_rgb(38, 34, 62),
            Color32::from_rgb(22, 26, 40),
            Color32::from_rgb(148, 163, 184),
        ),
    };
    painter.rect_filled(rect, CornerRadius::same(6), top);
    let bottom_half = egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.center().y), rect.max);
    painter.rect_filled(bottom_half, CornerRadius::same(6), bot);
    painter.circle_filled(
        egui::pos2(rect.center().x, rect.center().y - 6.0),
        18.0,
        accent.linear_multiply(0.55),
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        wp.kind.label(),
        egui::FontId::proportional(14.0),
        Color32::WHITE,
    );
}

fn spawn_daemon() {
    let exe = std::env::current_exe().ok();
    let sibling = exe
        .as_deref()
        .and_then(|p| p.parent())
        .map(|d| d.join("m7wall-linux-daemon"));
    let cmd_path = sibling
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("m7wall-linux-daemon"));
    let _ = ProcessCommand::new(cmd_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn apply_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_DARK;
    visuals.window_fill = BG_CARD;
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(38, 36, 56);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(56, 52, 82);
    visuals.selection.bg_fill = ACCENT;
    ctx.set_visuals(visuals);
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([860.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "M7Wallpaper Studio",
        options,
        Box::new(|cc| Ok(Box::new(StudioApp::new(cc)))),
    )
}
