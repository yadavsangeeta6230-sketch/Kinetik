use std::{os::windows::process::CommandExt, process::Command as Process, time::Duration};

use eframe::egui::{
    self, Align2, Button, Color32, ComboBox, CornerRadius, Key, Rect, RichText, ScrollArea, Sense,
    Slider, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};
use kinetikwall_shared::{
    AccentColor, CatalogDownloadState, ClockLayer, ClockPosition, ClockSettings, ClockStyle,
    Command, Fps, HotkeyPreset, KwallMood, PerfSettings, PerformanceProfile, ProcessPriority,
    RamCacheLimit, Scaling, ShaderQuality, ThemeMode, Wallpaper, catalog, catalog_item_in_library,
    config_dir, system_executable, validate_local_file,
};

use crate::{
    Dialog, Filter, Page, Studio, UpdateState,
    style::{self, ACCENT, MUTED, TEXT, Tone, button, child, icon, rect, tag, text, toggle},
};

impl Studio {
    pub(super) fn content(&mut self, ui: &mut Ui, bounds: Rect) {
        let (x, y, w) = (bounds.left(), bounds.top(), bounds.width());
        text(
            ui.painter(),
            pos2(x, y + 1.0),
            Align2::LEFT_TOP,
            self.page.title(),
            26.0,
            TEXT,
        );
        match self.page {
            Page::Library | Page::Shaders => self.library(ui, bounds),
            Page::Discover => self.discover(ui, bounds),
            Page::Audio | Page::Displays | Page::Performance | Page::Settings => {
                let area = Rect::from_min_max(pos2(x, y + 46.0), bounds.max);
                let mut body = child(ui, area, "tools");
                ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .max_height(area.height())
                    .show(&mut body, |ui| {
                        ui.set_min_width(w - 10.0);
                        match self.page {
                            Page::Audio => self.audio(ui),
                            Page::Displays => self.displays(ui),
                            Page::Performance => self.performance(ui),
                            Page::Settings => self.settings(ui),
                            _ => {}
                        }
                        ui.add_space(44.0);
                    });
            }
        }
    }

    fn discover(&mut self, ui: &mut Ui, bounds: Rect) {
        let (x, y, width) = (bounds.left(), bounds.top(), bounds.width());
        let top_y = y + 45.0;
        let refresh_label = if self.catalog_loading {
            "Refreshing…"
        } else {
            "Refresh"
        };
        if button(
            ui,
            rect(x, top_y, 112.0, 34.0),
            refresh_label,
            Some("search"),
            Tone::Primary,
        )
        .clicked()
        {
            let ctx = ui.ctx().clone();
            self.trigger_catalog_fetch(true, &ctx);
        }
        text(
            ui.painter(),
            pos2(x + 124.0, top_y + 17.0),
            Align2::LEFT_CENTER,
            "Kinetik Store — curated live wallpapers verified with SHA-256",
            12.0,
            MUTED,
        );

        let y_grid = top_y + 50.0;
        let mut grid = child(
            ui,
            Rect::from_min_max(pos2(x - 2.0, y_grid), bounds.max),
            "discover_grid",
        );
        ScrollArea::vertical()
            .max_height(bounds.bottom() - y_grid)
            .auto_shrink([false; 2])
            .show(&mut grid, |ui| {
                if let Some(err) = self.catalog_error.as_deref() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("Could not load catalog: {err}"))
                            .color(Color32::from_rgb(245, 158, 11)),
                    );
                    ui.add_space(8.0);
                }
                if self.catalog_loading && self.catalog_items.is_empty() {
                    ui.add_space(22.0);
                    ui.label(RichText::new("Loading Kinetik Store…").color(MUTED));
                    return;
                }
                if self.catalog_items.is_empty() {
                    ui.add_space(22.0);
                    ui.label(
                        RichText::new("Kinetik Store is offline in this local build.")
                            .size(16.0)
                            .color(TEXT),
                    );
                    ui.label(
                        RichText::new(
                            "Connect your own catalog server anytime, or import local videos and shaders from Library.",
                        )
                        .color(MUTED),
                    );
                    return;
                }

                let gap = 10.0;
                let card_width = (width - 2.0 * gap - 1.0) / 3.0;
                let preview_height = card_width * 0.5625;
                let height = preview_height + 96.0;
                let items = self.catalog_items.clone();
                let (allocated, _) = ui.allocate_exact_size(
                    vec2(width, items.len().div_ceil(3) as f32 * (height + gap)),
                    Sense::hover(),
                );
                let mut to_download = None;
                let mut to_dismiss = None;
                for (index, item) in items.iter().enumerate() {
                    let row = (index / 3) as f32;
                    let col = (index % 3) as f32;
                    let card = Rect::from_min_size(
                        allocated.min + vec2(col * (card_width + gap), row * (height + gap)),
                        vec2(card_width, height),
                    );
                    let mut card_ui = child(ui, card, &item.id);
                    let preview = Rect::from_min_size(card.min, vec2(card_width, preview_height));
                    let p = card_ui.painter();
                    style::panel(p, card, 8);
                    p.rect_filled(
                        preview,
                        CornerRadius::same(7),
                        Color32::from_rgb(28, 22, 47),
                    );
                    if let Some(bytes) = self.catalog_thumbs.get(&item.id) {
                        let ext = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
                            "jpg"
                        } else {
                            "png"
                        };
                        egui::Image::from_bytes(
                            format!("bytes://m7-cat-{}.{ext}", item.id),
                            bytes.clone(),
                        )
                        .corner_radius(CornerRadius::same(7))
                        .fit_to_exact_size(preview.size())
                        .paint_at(&card_ui, preview);
                    } else {
                        icon(
                            &card_ui,
                            Rect::from_center_size(preview.center(), Vec2::splat(26.0)),
                            if item.kind == "shader" {
                                "shaders"
                            } else {
                                "play"
                            },
                        );
                    }
                    let tag_w = tag(
                        &mut card_ui,
                        pos2(card.left() + 8.0, preview.bottom() + 7.0),
                        &item.kind.to_uppercase(),
                        9.5,
                    );
                    let p = card_ui.painter();
                    style::clipped_text(
                        p,
                        rect(
                            card.left() + 8.0 + tag_w,
                            preview.bottom() + 6.0,
                            (card_width - 16.0 - tag_w).max(36.0),
                            22.0,
                        ),
                        &item.title,
                        12.5,
                        TEXT,
                    );

                    let dl_state = self
                        .snapshot
                        .catalog_downloads
                        .iter()
                        .find(|entry| entry.id == item.id)
                        .map(|entry| &entry.state);
                    let is_starting = self.catalog_starting.contains(&item.id);
                    let in_library = catalog_item_in_library(
                        &self.snapshot.config.library,
                        &item.id,
                        &item.title,
                    );

                    let meta_rect = rect(
                        card.left() + 8.0,
                        preview.bottom() + 31.0,
                        card_width - 16.0,
                        18.0,
                    );
                    if let Some(CatalogDownloadState::Failed { message }) = dl_state {
                        let short = if message.chars().count() > 34 {
                            let prefix: String = message.chars().take(33).collect();
                            format!("{prefix}…")
                        } else {
                            message.clone()
                        };
                        card_ui
                            .interact(
                                meta_rect,
                                card_ui.scope_id().with("cat-err"),
                                Sense::hover(),
                            )
                            .on_hover_text(message);
                        style::clipped_text(
                            card_ui.painter(),
                            meta_rect,
                            &format!("Error: {short}"),
                            10.5,
                            Color32::from_rgb(248, 113, 113),
                        );
                    } else {
                        style::clipped_text(
                            card_ui.painter(),
                            meta_rect,
                            &format!(
                                "{} · {}",
                                item.resolution,
                                catalog::format_bytes(item.size_bytes)
                            ),
                            11.0,
                            MUTED,
                        );
                    }

                    let btn_rect = rect(
                        card.left() + 8.0,
                        preview.bottom() + 56.0,
                        card_width - 16.0,
                        28.0,
                    );
                    if in_library {
                        let p = card_ui.painter();
                        p.rect_filled(
                            btn_rect,
                            CornerRadius::same(7),
                            Color32::from_rgba_unmultiplied(16, 185, 129, 36),
                        );
                        p.rect_stroke(
                            btn_rect,
                            CornerRadius::same(7),
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(52, 211, 153, 120)),
                            StrokeKind::Inside,
                        );
                        text(
                            p,
                            btn_rect.center(),
                            Align2::CENTER_CENTER,
                            "✓ Downloaded",
                            12.0,
                            Color32::from_rgb(110, 231, 183),
                        );
                    } else if let Some(state) = dl_state {
                        match state {
                            CatalogDownloadState::Downloading { done, total } => {
                                let ratio = if *total > 0 {
                                    (*done as f32 / *total as f32).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let p = card_ui.painter();
                                p.rect_filled(
                                    btn_rect,
                                    CornerRadius::same(7),
                                    Color32::from_rgb(33, 27, 52),
                                );
                                if ratio > 0.0 {
                                    let fill = Rect::from_min_size(
                                        btn_rect.min,
                                        vec2((btn_rect.width() * ratio).max(6.0), btn_rect.height()),
                                    );
                                    p.rect_filled(
                                        fill,
                                        CornerRadius::same(7),
                                        Color32::from_rgb(109, 74, 212),
                                    );
                                }
                                let label = format!("Downloading {:.0}%", ratio * 100.0);
                                card_ui
                                    .interact(
                                        btn_rect,
                                        card_ui.scope_id().with("cat-dl"),
                                        Sense::hover(),
                                    )
                                    .on_hover_text(format!(
                                        "{} / {} — continues in background even if you switch tabs or close Studio",
                                        catalog::format_bytes(*done),
                                        catalog::format_bytes(*total),
                                    ));
                                text(p, btn_rect.center(), Align2::CENTER_CENTER, &label, 12.0, TEXT);
                            }
                            CatalogDownloadState::Verifying => {
                                let p = card_ui.painter();
                                p.rect_filled(
                                    btn_rect,
                                    CornerRadius::same(7),
                                    Color32::from_rgb(80, 56, 156),
                                );
                                text(
                                    p,
                                    btn_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Verifying SHA-256…",
                                    11.5,
                                    TEXT,
                                );
                            }
                            CatalogDownloadState::Importing => {
                                let p = card_ui.painter();
                                p.rect_filled(
                                    btn_rect,
                                    CornerRadius::same(7),
                                    Color32::from_rgb(47, 89, 130),
                                );
                                text(
                                    p,
                                    btn_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Adding to Library…",
                                    11.5,
                                    TEXT,
                                );
                            }
                            CatalogDownloadState::Failed { .. } => {
                                let dismiss_w = 28.0;
                                let retry_rect = rect(
                                    btn_rect.left(),
                                    btn_rect.top(),
                                    (btn_rect.width() - dismiss_w - 6.0).max(60.0),
                                    btn_rect.height(),
                                );
                                let dismiss_rect = rect(
                                    retry_rect.right() + 6.0,
                                    btn_rect.top(),
                                    dismiss_w,
                                    btn_rect.height(),
                                );
                                if button(&mut card_ui, retry_rect, "Retry", None, Tone::Primary)
                                    .clicked()
                                {
                                    to_download = Some(item.clone());
                                }
                                if button(&mut card_ui, dismiss_rect, "×", None, Tone::Neutral)
                                    .on_hover_text("Dismiss error")
                                    .clicked()
                                {
                                    to_dismiss = Some(item.id.clone());
                                }
                            }
                        }
                    } else if is_starting {
                        let p = card_ui.painter();
                        p.rect_filled(
                            btn_rect,
                            CornerRadius::same(7),
                            Color32::from_rgb(56, 42, 98),
                        );
                        text(
                            p,
                            btn_rect.center(),
                            Align2::CENTER_CENTER,
                            "Starting…",
                            12.0,
                            TEXT,
                        );
                    } else if button(&mut card_ui, btn_rect, "Download", None, Tone::Primary)
                        .clicked()
                    {
                        to_download = Some(item.clone());
                    }
                }
                if let Some(id) = to_dismiss {
                    self.command(Command::DismissCatalogError(id));
                }
                if let Some(item) = to_download {
                    self.trigger_catalog_download(item);
                }
            });
    }

    fn library(&mut self, ui: &mut Ui, bounds: Rect) {
        let shaders = self.page == Page::Shaders;
        let (x, y, width) = (bounds.left(), bounds.top(), bounds.width());
        let mut cursor_y = y + 42.0;

        // Live Hero Stage Banner on Library (flagship v2.0.0 focal piece).
        if !shaders
            && let Some(active_item) = self
                .snapshot
                .config
                .wallpaper(&self.snapshot.config.current)
                .cloned()
        {
            let hero_h = 98.0;
            let hero = rect(x, cursor_y, width, hero_h);
            let p = ui.painter();
            p.rect(
                hero,
                10,
                Color32::from_rgba_unmultiplied(24, 18, 13, 240),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 158, 11, 75)),
                StrokeKind::Inside,
            );
            let thumb_r = rect(hero.left() + 10.0, hero.top() + 10.0, 140.0, hero_h - 20.0);
            self.preview(ui, thumb_r, &active_item, CornerRadius::same(7));
            let is_playing = self.snapshot.telemetry.status == kinetikwall_shared::RESUME_MESSAGE;
            let info_x = thumb_r.right() + 14.0;
            let badge_bg = if is_playing {
                Color32::from_rgb(6, 78, 59)
            } else {
                Color32::from_rgb(92, 64, 32)
            };
            style::badge(
                ui.painter(),
                pos2(info_x, hero.top() + 12.0),
                if is_playing { "NOW PLAYING" } else { "PAUSED" },
                badge_bg,
                if is_playing {
                    Color32::from_rgb(167, 243, 208)
                } else {
                    Color32::from_rgb(253, 230, 138)
                },
            );
            style::clipped_text(
                ui.painter(),
                rect(info_x, hero.top() + 34.0, (hero.right() - info_x - 14.0).max(80.0), 22.0),
                &active_item.title,
                16.5,
                TEXT,
            );
            let hz_label = if self.snapshot.telemetry.monitor_hz > 0 {
                format!(" · {} Hz", self.snapshot.telemetry.monitor_hz)
            } else {
                String::new()
            };
            style::clipped_text(
                ui.painter(),
                rect(info_x, hero.top() + 56.0, (hero.right() - info_x - 14.0).max(80.0), 16.0),
                &format!(
                    "{} · {} · {}{}",
                    active_item.kind.label(),
                    active_item.resolution(),
                    self.snapshot.config.fps.label(),
                    hz_label
                ),
                11.0,
                MUTED,
            );
            let paused = self.snapshot.config.paused;
            let muted = self.snapshot.config.muted;
            let show_clock = self.snapshot.config.show_clock;
            let ctrl_y = hero.bottom() - 27.0;
            let mut bx = info_x;
            for (bw, lbl, sym, tone, act) in [
                (
                    68.0,
                    if paused { "Play" } else { "Pause" },
                    Some(if paused { "play" } else { "pause" }),
                    Tone::Primary,
                    0u8,
                ),
                (58.0, "Next", None, Tone::Neutral, 1u8),
                (68.0, "Random", None, Tone::Neutral, 2u8),
                (
                    30.0,
                    "",
                    Some(if muted { "volume_mute" } else { "volume_high" }),
                    Tone::Neutral,
                    3u8,
                ),
                (
                    58.0,
                    "Clock",
                    None,
                    if show_clock {
                        Tone::Selected
                    } else {
                        Tone::Neutral
                    },
                    4u8,
                ),
            ] {
                if bx + bw <= hero.right() - 10.0 {
                    let resp = button(ui, rect(bx, ctrl_y, bw, 22.0), lbl, sym, tone);
                    if resp.clicked() {
                        match act {
                            0 => self.command(Command::Pause(!paused)),
                            1 => self.command(Command::Next),
                            2 => self.command(Command::Random),
                            3 => self.command(Command::SetMuted(!muted)),
                            _ => {
                                let c = &self.snapshot.config;
                                self.command(Command::SetClock(ClockSettings {
                                    show: !c.show_clock,
                                    clock_24h: c.clock_24h,
                                    show_date: c.clock_show_date,
                                    show_seconds: c.clock_show_seconds,
                                    position: c.clock_position,
                                    layer: c.clock_layer,
                                    style: c.clock_style,
                                    accent_tint: c.clock_accent_tint,
                                    scale: c.clock_scale,
                                    opacity: c.clock_opacity,
                                }));
                            }
                        }
                    }
                    bx += bw + 6.0;
                }
            }
            cursor_y += hero_h + 10.0;
        }

        // Row 1: Full-width search bar (never clips at 960px min window width).
        let search = rect(x, cursor_y, width, 32.0);
        style::panel(ui.painter(), search, 6);
        icon(ui, rect(x + 10.0, cursor_y + 8.0, 16.0, 16.0), "search");
        let search_resp = ui.put(
            rect(x + 32.0, cursor_y + 3.0, width - 39.0, 26.0),
            TextEdit::singleline(&mut self.search)
                .hint_text("Search wallpapers… (Ctrl+F)")
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .align(Align2::LEFT_CENTER),
        );
        if self.focus_search {
            search_resp.request_focus();
            self.focus_search = false;
        }
        cursor_y += 40.0;

        // Row 2: Action buttons.
        let label = if self.importing {
            "Importing…"
        } else if shaders {
            "Add Shader"
        } else {
            "Add File"
        };
        if button(
            ui,
            rect(x, cursor_y, 94.0, 30.0),
            label,
            Some("plus"),
            Tone::Primary,
        )
        .on_hover_text("Import MP4, WebM, MKV, WGSL, HLSL, HTML, ZIP, or .kwall pack")
        .clicked()
        {
            self.pick(shaders);
        }
        if !shaders {
            let mut ax = x + 100.0;
            if button(
                ui,
                rect(ax, cursor_y, 98.0, 30.0),
                "Import Pack",
                Some("folder_open"),
                Tone::Neutral,
            )
            .on_hover_text("Import a native .kwall pack or data.js texture-shader folder")
            .clicked()
            {
                self.pick_pack_folder();
            }
            ax += 104.0;
            if button(
                ui,
                rect(ax, cursor_y, 96.0, 30.0),
                "Web Folder",
                Some("folder_open"),
                Tone::Neutral,
            )
            .on_hover_text("Import a local HTML/CSS/JS interactive wallpaper folder")
            .clicked()
            {
                self.pick_web_folder();
            }
            ax += 102.0;
            if button(
                ui,
                rect(ax, cursor_y, 82.0, 30.0),
                "Web URL",
                Some("bolt"),
                Tone::Neutral,
            )
            .on_hover_text("Add a frameless https:// interactive web wallpaper")
            .clicked()
            {
                self.open_url_dialog();
            }
            ax += 88.0;
            if ax + 76.0 <= bounds.right()
                && button(
                    ui,
                    rect(ax, cursor_y, 76.0, 30.0),
                    "Random",
                    None,
                    Tone::Neutral,
                )
                .on_hover_text("Switch to a random wallpaper from your library")
                .clicked()
            {
                self.command(Command::Random);
            }
            cursor_y += 38.0;

            // Row 3: Clean filter chips.
            let filters = [
                (Filter::All, "All", None, 44.0),
                (Filter::Videos, "Videos", Some("play"), 70.0),
                (Filter::Shaders, "Shaders", Some("shaders"), 76.0),
                (Filter::Packs, "Packs", Some("displays"), 66.0),
                (Filter::Web, "Web", Some("bolt"), 60.0),
                (Filter::Favorites, "Favs", Some("star_outline"), 58.0),
            ];
            let mut next = x;
            for (filter, flabel, symbol, button_width) in filters {
                let tone = if self.filter == filter {
                    Tone::Selected
                } else {
                    Tone::Neutral
                };
                if button(
                    ui,
                    rect(next, cursor_y, button_width, 26.0),
                    flabel,
                    symbol,
                    tone,
                )
                .clicked()
                {
                    self.filter = filter;
                }
                next += button_width + 6.0;
            }
            cursor_y += 36.0;
        } else {
            text(
                ui.painter(),
                pos2(x + 108.0, cursor_y + 15.0),
                Align2::LEFT_CENTER,
                "WGSL & HLSL GPU Shaders",
                12.0,
                style::muted(),
            );
            cursor_y += 40.0;
        }

        let y_grid = cursor_y;
        let mut grid = child(
            ui,
            Rect::from_min_max(pos2(x - 2.0, y_grid), bounds.max),
            "gallery",
        );
        let query = self.search.trim().to_lowercase();
        let items: Vec<_> = self
            .snapshot
            .config
            .library
            .iter()
            .filter(|item| {
                let format = if shaders {
                    item.kind.shader()
                } else {
                    match self.filter {
                        Filter::All => true,
                        Filter::Videos => item.kind.video(),
                        Filter::Shaders => item.kind.shader(),
                        Filter::Packs => item.kind.native_pack(),
                        Filter::Web => item.kind.web(),
                        Filter::Favorites => item.favorite,
                    }
                };
                format
                    && (query.is_empty()
                        || item.title.to_lowercase().contains(&query)
                        || item.kind.label().to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        ScrollArea::vertical()
            .max_height(bounds.bottom() - y_grid)
            .auto_shrink([false; 2])
            .show(&mut grid, |ui| {
                if items.is_empty() {
                    ui.add_space(22.0);
                    if self.snapshot.config.library.is_empty() && !shaders {
                        ui.label(
                            RichText::new("Your library is empty")
                                .size(18.0)
                                .color(TEXT),
                        );
                        ui.label(
                            RichText::new("Add a video or custom shader to get started.")
                                .color(MUTED),
                        );
                    } else {
                        ui.label(
                            RichText::new(
                                if query.is_empty() && self.filter == Filter::Favorites {
                                    "Star a wallpaper to see it here."
                                } else if shaders && self.snapshot.config.library.is_empty() {
                                    "No shaders added yet."
                                } else {
                                    "No matching wallpapers"
                                },
                            )
                            .color(MUTED),
                        );
                    }
                    return;
                }
                let gap = 9.0;
                let card_width = (width - 2.0 * gap - 1.0) / 3.0;
                let preview_height = card_width * 0.625;
                let height = preview_height + 54.0;
                let (allocated, _) = ui.allocate_exact_size(
                    vec2(width, items.len().div_ceil(3) as f32 * (height + gap)),
                    Sense::hover(),
                );
                for (row, cards) in items.chunks(3).enumerate() {
                    for (column, item) in cards.iter().enumerate() {
                        let x = allocated.left() + 2.0 + column as f32 * (card_width + gap);
                        let y = allocated.top() + 2.0 + row as f32 * (height + gap);
                        let r = rect(x, y, card_width, height);
                        if ui.clip_rect().intersects(r) {
                            self.card(&mut child(ui, r, &item.id), r, preview_height, item);
                        }
                    }
                }
                ui.add_space(44.0);
            });
    }

    fn card(&mut self, ui: &mut Ui, r: Rect, preview_height: f32, item: &Wallpaper) {
        let selected = self.selected == item.id;
        let applied = self.snapshot.config.current == item.id
            || self
                .snapshot
                .config
                .assignments
                .values()
                .any(|id| id == &item.id);
        let active = applied && self.snapshot.telemetry.status == kinetikwall_shared::RESUME_MESSAGE;
        style::panel(ui.painter(), r, 10);
        let image = rect(
            r.left() + 1.0,
            r.top() + 1.0,
            r.width() - 2.0,
            preview_height,
        );
        let target = ui
            .interact(image, ui.scope_id().with("preview"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        target.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected, &item.title)
        });
        let radius = CornerRadius {
            nw: 9,
            ne: 9,
            sw: 0,
            se: 0,
        };
        let popup_open = egui::Popup::is_any_open(ui.ctx());
        let live = !popup_open
            && self.dialog.is_none()
            && ui.rect_contains_pointer(r)
            && self
                .live
                .as_mut()
                .is_some_and(|preview| preview.paint(ui, image, radius, item, &self.snapshot));
        if !live {
            self.preview(ui, image, item, radius);
        }
        if target.clicked() {
            self.select_or_apply(item.id.clone(), true);
        }
        if active {
            style::active(ui.painter(), pos2(r.left() + 8.0, r.top() + 8.0));
        }
        let (pill_label, pill_bg, pill_fg, pill_w) = if item.kind.native_pack() {
            (
                "KWALL",
                Color32::from_rgba_unmultiplied(16, 185, 129, 215),
                Color32::WHITE,
                50.0,
            )
        } else if item.kind.web() {
            (
                "WEB",
                Color32::from_rgba_unmultiplied(124, 58, 237, 220),
                Color32::WHITE,
                38.0,
            )
        } else if item.kind.shader() {
            (
                "SHADER",
                Color32::from_rgba_unmultiplied(245, 158, 11, 225),
                Color32::from_rgb(20, 14, 6),
                56.0,
            )
        } else {
            (
                "VIDEO",
                Color32::from_rgba_unmultiplied(14, 165, 233, 215),
                Color32::WHITE,
                48.0,
            )
        };
        style::badge(
            ui.painter(),
            pos2(r.right() - pill_w - 8.0, r.top() + 8.0),
            pill_label,
            pill_bg,
            pill_fg,
        );
        let title = rect(r.left() + 9.0, image.bottom() + 3.0, r.width() - 18.0, 23.0);
        style::clipped_text(ui.painter(), title, &item.title, 15.0, style::fg());
        if ui
            .interact(title, ui.scope_id().with("title"), Sense::click())
            .clicked()
        {
            self.select_or_apply(item.id.clone(), true);
        }
        let small = r.width() < 173.0;
        let meta_y = r.bottom() - 25.0;
        let resolution = if small && item.width >= 3800 {
            "4K".into()
        } else {
            item.resolution()
        };
        let meta_x = r.left() + 7.0;
        let offset = tag(
            ui,
            pos2(meta_x, meta_y),
            &resolution,
            if small { 9.8 } else { 10.5 },
        );
        let fps = item.frame_rate();
        if !small || resolution == "4K" {
            tag(ui, pos2(meta_x + offset, meta_y), &fps, 10.5);
        }
        let star = rect(r.right() - 50.0, meta_y - 1.0, 22.0, 22.0);
        let star_resp = button(
            ui,
            star,
            "",
            Some(if item.favorite {
                "star_filled"
            } else {
                "star_outline"
            }),
            Tone::Bare,
        )
        .on_hover_text(if item.favorite {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        });
        if star_resp.clicked() {
            self.command(Command::Favorite(item.id.clone()));
        }
        let menu = button(
            ui,
            rect(r.right() - 26.0, meta_y - 1.0, 22.0, 22.0),
            "",
            Some("more_dots"),
            Tone::Bare,
        )
        .on_hover_text("Wallpaper options");
        let menu_id = menu.id;
        egui::Popup::menu(&menu)
            .id(menu_id.with("menu"))
            .show(|ui| {
                if ui.button("Rename").clicked() {
                    self.dialog = Some(Dialog::Rename {
                        id: item.id.clone(),
                        title: item.title.clone(),
                    });
                    ui.close();
                }
                if let Some(path) = &item.path
                    && ui.button("Open file location").clicked()
                {
                    let result = system_executable("explorer.exe").and_then(|explorer| {
                        let safe_path = validate_local_file(path, None)?;
                        let display_path = kinetikwall_shared::regular_path(&safe_path);
                        let arg = display_path
                            .to_str()
                            .filter(|s| !s.contains('"'))
                            .ok_or_else(|| anyhow::anyhow!("Invalid file path"))?;
                        Process::new(explorer)
                            .raw_arg(format!("/select,\"{arg}\""))
                            .spawn()
                            .map_err(anyhow::Error::from)
                    });
                    if let Err(error) = result {
                        self.external_error(error.to_string());
                    }
                    ui.close();
                }
                if ui.button("Remove from library").clicked() {
                    self.dialog = Some(Dialog::Remove {
                        id: item.id.clone(),
                        title: item.title.clone(),
                    });
                    ui.close();
                }
            });
        let card_hovered = !popup_open
            && self.dialog.is_none()
            && ui.rect_contains_pointer(r)
            && !star_resp.hovered()
            && !menu.hovered();
        if selected {
            ui.painter().rect_stroke(
                r,
                10,
                Stroke::new(2.0, style::accent_color()),
                StrokeKind::Inside,
            );
        } else if card_hovered {
            ui.painter()
                .rect_stroke(r, 10, Stroke::new(1.0, style::muted()), StrokeKind::Inside);
        }
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui, bounds: Rect) {
        let mut scroll = child(ui, bounds, "inspector-scroll");
        ScrollArea::vertical()
            .max_height(bounds.height())
            .auto_shrink([false; 2])
            .show(&mut scroll, |ui| {
                let w = bounds.width();
                let item = self.snapshot.config.wallpaper(&self.selected).cloned();
                let preview_space = if item.is_some() { 64.0 } else { 0.0 };
                let content_height = if item.is_some() {
                    preview_space + 212.0
                } else {
                    250.0
                };
                let (stack, _) = ui.allocate_exact_size(vec2(w, content_height), Sense::hover());
                let selected_item = item.clone();
                {
                    let ui = &mut child(ui, stack, "sections");
                    if let Some(item) = item {
                        let r = rect(stack.left(), stack.top(), w, preview_space);
                        let title_y = r.top();
                        let active = self.snapshot.config.assigned(&self.target) == item.id
                            && self.snapshot.telemetry.status == kinetikwall_shared::RESUME_MESSAGE;
                        style::clipped_text(
                            ui.painter(),
                            rect(r.left(), title_y, w - if active { 68.0 } else { 1.0 }, 25.0),
                            &item.title,
                            21.5,
                            style::fg(),
                        );
                        if active {
                            style::active(ui.painter(), pos2(r.right() - 59.0, title_y + 2.0));
                        }
                        let mut x = r.left();
                        let y = title_y + 30.0;
                        for label in [
                            item.kind.label().into(),
                            item.resolution(),
                            item.frame_rate(),
                        ] {
                            x += tag(ui, pos2(x, y), &label, 11.2);
                        }
                        let playback = rect(stack.left(), stack.top() + preview_space, w, 202.0);
                        self.playback(ui, playback);
                    } else {
                        style::panel(ui.painter(), stack, 10);
                        let logo = rect(stack.center().x - 42.0, stack.top() + 30.0, 84.0, 84.0);
                        ui.put(
                            logo,
                            egui::Image::from_bytes(
                                "bytes://kinetikwall-empty-brand.png",
                                include_bytes!("../../../assets/brand/kinetik_logo_512.png"),
                            )
                            .fit_to_exact_size(logo.size()),
                        );
                        text(
                            ui.painter(),
                            pos2(stack.center().x, stack.top() + 139.0),
                            Align2::CENTER_CENTER,
                            "No wallpaper selected",
                            16.0,
                            style::fg(),
                        );
                        text(
                            ui.painter(),
                            pos2(stack.center().x, stack.top() + 169.0),
                            Align2::CENTER_CENTER,
                            "Add a video, shader, or native .kwall pack.",
                            12.0,
                            style::muted(),
                        );
                    }
                }
                if let Some(item) = selected_item {
                    ui.add_space(10.0);
                    ui.set_width(w);
                    self.customize_panel(ui, &item);
                    ui.add_space(20.0);
                }
            });
    }

    fn playback(&mut self, ui: &mut Ui, r: Rect) {
        style::panel(ui.painter(), r, 10);
        section_heading(ui, r, "play", "Playback & Performance");
        let (x, y) = (r.left() + 10.0, r.top());
        let config = self.snapshot.config.clone();
        let paused = config.paused;
        let volume = self.volume;
        if button(
            ui,
            rect(x, y + 36.0, 50.0, 32.0),
            "",
            Some(if paused { "play" } else { "pause" }),
            Tone::Primary,
        )
        .on_hover_text(if paused {
            "Resume wallpaper"
        } else {
            "Pause wallpaper"
        })
        .clicked()
        {
            self.command(Command::Pause(!paused));
        }
        if button(
            ui,
            rect(x + 63.0, y + 36.0, 31.0, 32.0),
            "",
            Some(if config.muted {
                "volume_mute"
            } else {
                "volume_high"
            }),
            Tone::Bare,
        )
        .on_hover_text(if config.muted { "Unmute" } else { "Mute" })
        .clicked()
        {
            self.command(Command::SetMuted(!config.muted));
        }
        let vol_width = (r.width() - 150.0).max(70.0);
        let mut vol_ui = child(ui, rect(x + 102.0, y + 43.0, vol_width, 24.0), "volume");
        vol_ui.spacing_mut().slider_width = vol_width;
        let change = vol_ui
            .add(Slider::new(&mut self.volume, 0..=100).show_value(false))
            .on_hover_text("Volume");
        if slider_commit(ui, &change) && self.volume != config.volume {
            self.command(Command::SetVolume(self.volume));
        }
        text(
            ui.painter(),
            pos2(r.right() - 10.0, y + 52.0),
            Align2::RIGHT_CENTER,
            &format!("{volume}%"),
            11.0,
            MUTED,
        );
        let control_x = x + 83.0;
        let control_width = r.right() - control_x - 9.0;
        let row = |at: f32| rect(control_x, y + at, control_width, 27.0);
        for (label, offset) in [("FPS Limiter", 80.0), ("Scaling", 117.0)] {
            text(
                ui.painter(),
                pos2(x, y + offset + 13.5),
                Align2::LEFT_CENTER,
                label,
                12.8,
                TEXT,
            );
        }
        let fps_row = row(80.0);
        let quick_fps = [Fps::Auto, Fps::Thirty, Fps::Sixty, Fps::Monitor];
        for (i, fps) in quick_fps.into_iter().enumerate() {
            if segment(ui, fps_row, i, quick_fps.len(), fps.label(), config.fps == fps) {
                self.command(Command::SetFps(fps));
            }
        }
        let scaling_row = row(117.0);
        for (i, scaling) in Scaling::ALL.into_iter().enumerate() {
            if segment(
                ui,
                scaling_row,
                i,
                4,
                scaling.label(),
                config.scaling == scaling,
            ) {
                self.command(Command::SetScaling(scaling));
            }
        }
        icon(ui, rect(x + 1.0, y + 157.0, 17.0, 17.0), "displays");
        text(
            ui.painter(),
            pos2(x + 25.0, y + 166.0),
            Align2::LEFT_CENTER,
            "Displays",
            12.8,
            TEXT,
        );
        let mut select = child(ui, row(153.0), "display-target");
        let total = self.snapshot.displays.len();
        let all = format!("All Monitors ({total})");
        let display_label = self
            .snapshot
            .displays
            .iter()
            .find(|display| display.id == self.target)
            .map_or(all.as_str(), |display| display.label());
        ComboBox::from_id_salt("target")
            .selected_text(display_label)
            .width(control_width)
            .show_ui(&mut select, |ui| {
                ui.selectable_value(&mut self.target, String::new(), &all);
                for display in &self.snapshot.displays {
                    ui.selectable_value(&mut self.target, display.id.clone(), display.label());
                }
            });
    }

    fn customize_panel(&mut self, ui: &mut Ui, item: &Wallpaper) {
        let cfg = self.snapshot.config.clone();
        group(ui, "Interactive & overlay", |ui| {
            let interactive = cfg.mouse_interactive;
            if setting(ui, "Mouse parallax & clicks", interactive) {
                self.command(Command::SetMouseInteractive(!interactive));
            }
            if item.kind.web() {
                ui.add_space(4.0);
                if ui
                    .add_sized(
                        vec2(ui.available_width(), 32.0),
                        Button::new(
                            RichText::new("Open Wallpaper's Own Settings")
                                .strong()
                                .color(Color32::from_rgb(20, 12, 4)),
                        )
                        .fill(ACCENT)
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .on_hover_text(
                        "Open this wallpaper's built-in controls (Mood, Date, Clock, Effects). Closing that window updates your desktop live.",
                    )
                    .clicked()
                {
                    self.command(Command::OpenWebSettings(item.id.clone()));
                }
                ui.add_space(2.0);
                let clean = cfg.clean_web_mode;
                if setting(ui, "Hide floating hint & gear on desktop", clean) {
                    self.command(Command::SetCleanWebMode(!clean));
                }
            }
            if item.kind.native_pack() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Mood");
                    ComboBox::from_id_salt("kwall_mood")
                        .selected_text(cfg.kwall_mood.label())
                        .show_ui(ui, |ui| {
                            for mood in KwallMood::ALL {
                                if ui
                                    .selectable_label(cfg.kwall_mood == mood, mood.label())
                                    .clicked()
                                    && cfg.kwall_mood != mood
                                {
                                    self.command(Command::SetKwallMood(mood));
                                }
                            }
                        });
                });
            }
            let send_clock = |this: &mut Self, next: ClockSettings| {
                this.command(Command::SetClock(next));
            };
            let current_clock = |this: &Self, c: &kinetikwall_shared::Config| ClockSettings {
                show: c.show_clock,
                clock_24h: c.clock_24h,
                show_date: c.clock_show_date,
                show_seconds: c.clock_show_seconds,
                position: c.clock_position,
                layer: c.clock_layer,
                style: c.clock_style,
                accent_tint: c.clock_accent_tint,
                scale: this.clock_scale,
                opacity: this.clock_opacity,
            };
            let show_clock = cfg.show_clock;
            if setting(ui, "Desktop clock overlay", show_clock) {
                let mut next = current_clock(self, &cfg);
                next.show = !show_clock;
                send_clock(self, next);
            }
            if show_clock {
                ui.horizontal(|ui| {
                    ui.label("Layer");
                    ComboBox::from_id_salt("clock_layer")
                        .selected_text(cfg.clock_layer.label())
                        .show_ui(ui, |ui| {
                            for layer in ClockLayer::ALL {
                                if ui
                                    .selectable_label(cfg.clock_layer == layer, layer.label())
                                    .clicked()
                                    && cfg.clock_layer != layer
                                {
                                    let mut next = current_clock(self, &cfg);
                                    next.show = true;
                                    next.layer = layer;
                                    send_clock(self, next);
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Style");
                    ComboBox::from_id_salt("clock_style")
                        .selected_text(cfg.clock_style.label())
                        .show_ui(ui, |ui| {
                            for st in ClockStyle::ALL {
                                if ui
                                    .selectable_label(cfg.clock_style == st, st.label())
                                    .clicked()
                                    && cfg.clock_style != st
                                {
                                    let mut next = current_clock(self, &cfg);
                                    next.show = true;
                                    next.style = st;
                                    send_clock(self, next);
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Position");
                    ComboBox::from_id_salt("clock_position")
                        .selected_text(cfg.clock_position.label())
                        .show_ui(ui, |ui| {
                            for pos in ClockPosition::ALL {
                                if ui
                                    .selectable_label(cfg.clock_position == pos, pos.label())
                                    .clicked()
                                    && cfg.clock_position != pos
                                {
                                    let mut next = current_clock(self, &cfg);
                                    next.show = true;
                                    next.position = pos;
                                    send_clock(self, next);
                                }
                            }
                        });
                });
                let c24 = cfg.clock_24h;
                if setting(ui, "24-hour clock format", c24) {
                    let mut next = current_clock(self, &cfg);
                    next.show = true;
                    next.clock_24h = !c24;
                    send_clock(self, next);
                }
                let show_sec = cfg.clock_show_seconds;
                if setting(ui, "Show seconds", show_sec) {
                    let mut next = current_clock(self, &cfg);
                    next.show = true;
                    next.show_seconds = !show_sec;
                    send_clock(self, next);
                }
                let show_date = cfg.clock_show_date;
                if setting(ui, "Show date line", show_date) {
                    let mut next = current_clock(self, &cfg);
                    next.show = true;
                    next.show_date = !show_date;
                    send_clock(self, next);
                }
                let tint = cfg.clock_accent_tint;
                if setting(ui, "Accent color tint", tint) {
                    let mut next = current_clock(self, &cfg);
                    next.show = true;
                    next.accent_tint = !tint;
                    send_clock(self, next);
                }
                let mut clock_changed = false;
                let sc = ui.add(
                    Slider::new(&mut self.clock_scale, 0.5..=2.0)
                        .fixed_decimals(2)
                        .suffix("×")
                        .text("Size"),
                );
                clock_changed |= slider_commit(ui, &sc);
                let op = ui.add(
                    Slider::new(&mut self.clock_opacity, 0.2..=1.0)
                        .fixed_decimals(2)
                        .text("Opacity"),
                );
                clock_changed |= slider_commit(ui, &op);
                if clock_changed {
                    let mut next = current_clock(self, &cfg);
                    next.show = true;
                    send_clock(self, next);
                }
            }
        });
        ui.add_space(8.0);
        group(ui, "Visual tuning", |ui| {
            let mut changed = false;
            let b = ui.add(Slider::new(&mut self.brightness, 0.2..=2.0).fixed_decimals(2).text("Brightness"));
            changed |= slider_commit(ui, &b);
            let c = ui.add(Slider::new(&mut self.contrast, 0.2..=2.0).fixed_decimals(2).text("Contrast"));
            changed |= slider_commit(ui, &c);
            let s = ui.add(Slider::new(&mut self.saturation, 0.0..=2.5).fixed_decimals(2).text("Saturation"));
            changed |= slider_commit(ui, &s);
            let h = ui.add(Slider::new(&mut self.hue_shift, -180.0..=180.0).fixed_decimals(0).suffix("°").text("Hue"));
            changed |= slider_commit(ui, &h);
            let bl = ui.add(Slider::new(&mut self.blur, 0.0..=20.0).fixed_decimals(1).suffix("px").text("Blur"));
            changed |= slider_commit(ui, &bl);
            let v = ui.add(Slider::new(&mut self.vignette, 0.0..=1.0).fixed_decimals(2).text("Vignette"));
            changed |= slider_commit(ui, &v);
            ui.label(
                RichText::new("Live grading & blur apply to .kwall packs and Web wallpapers.")
                    .size(11.0)
                    .color(style::muted()),
            );
            if changed {
                self.command(Command::SetVisuals {
                    brightness: self.brightness,
                    contrast: self.contrast,
                    saturation: self.saturation,
                    hue_shift: self.hue_shift,
                    blur: self.blur,
                    vignette: self.vignette,
                });
            }
            if ui.button("Reset visuals").clicked() {
                self.brightness = 1.0;
                self.contrast = 1.0;
                self.saturation = 1.0;
                self.hue_shift = 0.0;
                self.blur = 0.0;
                self.vignette = 0.0;
                self.speed = 1.0;
                self.color = [255; 3];
                self.command(Command::ResetVisuals);
            }
        });
    }

    fn audio(&mut self, ui: &mut Ui) {
        group(ui, "System audio", |ui| {
            let enabled = self.snapshot.config.audio_reactive;
            if setting(ui, "WASAPI loopback", enabled) {
                self.command(Command::SetAudio(!enabled));
            }
            ui.label(
                RichText::new("Send playback-device audio levels to wallpaper shaders.")
                    .color(MUTED),
            );
            let response = ui.add(
                Slider::new(&mut self.gain, 0.0..=3.0)
                    .fixed_decimals(2)
                    .text("Reactivity gain"),
            );
            if slider_commit(ui, &response) && self.gain != self.snapshot.config.audio_gain {
                self.command(Command::SetAudioGain(self.gain));
            }
        });
        group(ui, "Live audio levels", |ui| {
            for (label, value) in ["Bass", "Mid", "Treble"]
                .into_iter()
                .zip(self.snapshot.telemetry.audio)
            {
                let level = if value.is_finite() {
                    value.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.label(label);
                ui.add(
                    egui::ProgressBar::new(level)
                        .fill(ACCENT)
                        .desired_width(ui.available_width() - 8.0),
                );
            }
        });
    }

    fn performance(&mut self, ui: &mut Ui) {
        let cfg = self.snapshot.config.clone();
        let gpu_label = if !self.snapshot.telemetry.gpu_name.is_empty() {
            self.snapshot.telemetry.gpu_name.as_str()
        } else {
            self.gpu_vendor_name.as_str()
        };
        let hz_str = if self.snapshot.telemetry.monitor_hz > 0 {
            format!("{} Hz", self.snapshot.telemetry.monitor_hz)
        } else {
            "Auto Hz".into()
        };
        let ram_str = self
            .snapshot
            .telemetry
            .ram_mb
            .map_or_else(|| "—".into(), |r| format!("{r:.0} MB RAM"));
        let hw_line = format!(
            "{gpu_label}  ·  {}  ·  {hz_str}  ·  {ram_str}",
            self.gpu_backend_name
        );

        group(ui, "Hardware & live budget", |ui| {
            ui.label(RichText::new(hw_line).size(13.0).color(TEXT));
            ui.label(
                RichText::new("Every performance & memory control is unlocked — pick a preset or customize every knob.")
                    .color(MUTED),
            );
            ui.add_space(6.0);
            let mut chosen_preset = None;
            ui.horizontal_wrapped(|ui| {
                for preset in PerformanceProfile::ALL {
                    let selected = cfg.performance_profile == preset;
                    let fill = if selected {
                        Color32::from_rgba_unmultiplied(245, 158, 11, 46)
                    } else {
                        Color32::from_rgb(22, 18, 14)
                    };
                    let stroke = if selected {
                        ACCENT
                    } else {
                        style::edge()
                    };
                    let resp = egui::Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(if selected { 1.6 } else { 1.0 }, stroke))
                        .corner_radius(8)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_min_width(142.0);
                            ui.label(
                                RichText::new(preset.label())
                                    .size(13.0)
                                    .strong()
                                    .color(if selected { TEXT } else { MUTED }),
                            );
                            ui.label(RichText::new(preset.subtitle()).size(10.5).color(MUTED));
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() && preset != PerformanceProfile::Custom {
                        chosen_preset = Some(preset);
                    }
                }
            });
            if let Some(preset) = chosen_preset {
                let perf = match preset {
                    PerformanceProfile::Eco => PerfSettings {
                        profile: preset,
                        fps: Fps::TwentyFour,
                        render_scale: 75,
                        shader_quality: ShaderQuality::Low,
                        memory_saver: true,
                        pause_fullscreen: true,
                        pause_maximized: true,
                        pause_battery: true,
                        gpu_pause_threshold: 75,
                        process_priority: ProcessPriority::Low,
                        hardware_decode: true,
                        ram_cache_limit: RamCacheLimit::Minimal,
                        full_resolution: false,
                    },
                    PerformanceProfile::Balanced => PerfSettings {
                        profile: preset,
                        fps: Fps::Thirty,
                        render_scale: 100,
                        shader_quality: ShaderQuality::Medium,
                        memory_saver: true,
                        pause_fullscreen: true,
                        pause_maximized: false,
                        pause_battery: true,
                        gpu_pause_threshold: 0,
                        process_priority: ProcessPriority::BelowNormal,
                        hardware_decode: true,
                        ram_cache_limit: RamCacheLimit::Standard,
                        full_resolution: true,
                    },
                    _ => PerfSettings {
                        profile: PerformanceProfile::Ultra,
                        fps: Fps::Sixty,
                        render_scale: 100,
                        shader_quality: ShaderQuality::High,
                        memory_saver: false,
                        pause_fullscreen: true,
                        pause_maximized: false,
                        pause_battery: false,
                        gpu_pause_threshold: 0,
                        process_priority: ProcessPriority::Normal,
                        hardware_decode: true,
                        ram_cache_limit: RamCacheLimit::Generous,
                        full_resolution: true,
                    },
                };
                self.render_scale = perf.render_scale;
                self.gpu_pause_threshold = perf.gpu_pause_threshold;
                self.command(Command::SetPerformance(perf));
            }
        });

        let current_perf = |this: &Self, c: &kinetikwall_shared::Config| PerfSettings {
            profile: PerformanceProfile::Custom,
            fps: c.fps,
            render_scale: this.render_scale,
            shader_quality: c.shader_quality,
            memory_saver: c.memory_saver,
            pause_fullscreen: c.pause_fullscreen,
            pause_maximized: c.pause_maximized,
            pause_battery: c.pause_battery,
            gpu_pause_threshold: this.gpu_pause_threshold,
            process_priority: c.process_priority,
            hardware_decode: c.hardware_decode,
            ram_cache_limit: c.ram_cache_limit,
            full_resolution: c.full_resolution,
        };

        group(ui, "Framerate, resolution & shaders", |ui| {
            ui.label("FPS Cap");
            ui.horizontal_wrapped(|ui| {
                for fps in Fps::ALL {
                    if ui.selectable_label(cfg.fps == fps, fps.label()).clicked() && cfg.fps != fps
                    {
                        let mut p = current_perf(self, &cfg);
                        p.fps = fps;
                        self.command(Command::SetPerformance(p));
                    }
                }
            });
            ui.add_space(4.0);
            let rs = ui.add(
                Slider::new(&mut self.render_scale, 50..=125)
                    .suffix("%")
                    .text("Render Scale"),
            );
            if slider_commit(ui, &rs) && self.render_scale != cfg.render_scale {
                let mut p = current_perf(self, &cfg);
                p.render_scale = self.render_scale;
                self.command(Command::SetPerformance(p));
            }
            ui.horizontal(|ui| {
                ui.label("Shader Quality");
                for q in ShaderQuality::ALL {
                    if ui
                        .selectable_label(cfg.shader_quality == q, q.label())
                        .clicked()
                        && cfg.shader_quality != q
                    {
                        let mut p = current_perf(self, &cfg);
                        p.shader_quality = q;
                        self.command(Command::SetPerformance(p));
                    }
                }
            });
            if setting(ui, "Allow full native resolution (disable 720p cap)", cfg.full_resolution) {
                let mut p = current_perf(self, &cfg);
                p.full_resolution = !cfg.full_resolution;
                self.command(Command::SetPerformance(p));
            }
        });

        group(ui, "Memory & smart pausing", |ui| {
            if setting(ui, "Memory Saver Mode (trim RAM & lower WebView footprint)", cfg.memory_saver)
            {
                let mut p = current_perf(self, &cfg);
                p.memory_saver = !cfg.memory_saver;
                self.command(Command::SetPerformance(p));
            }
            if setting(ui, "Pause for fullscreen apps & games", cfg.pause_fullscreen) {
                let mut p = current_perf(self, &cfg);
                p.pause_fullscreen = !cfg.pause_fullscreen;
                self.command(Command::SetPerformance(p));
            }
            if setting(ui, "Pause when any window is maximized", cfg.pause_maximized) {
                let mut p = current_perf(self, &cfg);
                p.pause_maximized = !cfg.pause_maximized;
                self.command(Command::SetPerformance(p));
            }
            if setting(ui, "Pause on battery saver", cfg.pause_battery) {
                let mut p = current_perf(self, &cfg);
                p.pause_battery = !cfg.pause_battery;
                self.command(Command::SetPerformance(p));
            }
            let gt = ui.add(
                Slider::new(&mut self.gpu_pause_threshold, 0..=95)
                    .suffix("%")
                    .text("GPU Auto-Pause (0 = Off)"),
            );
            if slider_commit(ui, &gt) && self.gpu_pause_threshold != cfg.gpu_pause_threshold {
                let mut p = current_perf(self, &cfg);
                p.gpu_pause_threshold =
                    if self.gpu_pause_threshold > 0 && self.gpu_pause_threshold < 50 {
                        50
                    } else {
                        self.gpu_pause_threshold
                    };
                self.gpu_pause_threshold = p.gpu_pause_threshold;
                self.command(Command::SetPerformance(p));
            }
            ui.horizontal(|ui| {
                ui.label("Process Priority");
                ComboBox::from_id_salt("proc_prio")
                    .selected_text(cfg.process_priority.label())
                    .show_ui(ui, |ui| {
                        for pr in ProcessPriority::ALL {
                            if ui
                                .selectable_label(cfg.process_priority == pr, pr.label())
                                .clicked()
                                && cfg.process_priority != pr
                            {
                                let mut p = current_perf(self, &cfg);
                                p.process_priority = pr;
                                self.command(Command::SetPerformance(p));
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("RAM Cache Limit");
                ComboBox::from_id_salt("ram_cache")
                    .selected_text(cfg.ram_cache_limit.label())
                    .show_ui(ui, |ui| {
                        for lim in RamCacheLimit::ALL {
                            if ui
                                .selectable_label(cfg.ram_cache_limit == lim, lim.label())
                                .clicked()
                                && cfg.ram_cache_limit != lim
                            {
                                let mut p = current_perf(self, &cfg);
                                p.ram_cache_limit = lim;
                                self.command(Command::SetPerformance(p));
                            }
                        }
                    });
            });
            if setting(ui, "Prefer hardware video decode (DXVA/D3D11VA)", cfg.hardware_decode) {
                let mut p = current_perf(self, &cfg);
                p.hardware_decode = !cfg.hardware_decode;
                self.command(Command::SetPerformance(p));
            }
            ui.add_space(6.0);
            if ui.button("Optimize RAM Now").clicked() {
                if let Some(live) = &mut self.live {
                    live.drop_cache();
                }
                self.command(Command::TrimMemoryNow);
            }
        });
    }

    fn displays(&mut self, ui: &mut Ui) {
        let config = self.snapshot.config.clone();
        group(ui, "Wallpaper layout", |ui| {
            let spanning = config.scaling == Scaling::Span;
            if setting(ui, "Span across monitors", spanning) {
                self.command(Command::SetScaling(if spanning {
                    Scaling::Fill
                } else {
                    Scaling::Span
                }));
            }
        });
        if self.snapshot.displays.is_empty() {
            ui.label(RichText::new("Waiting for display information").color(MUTED));
        }
        for display in self.snapshot.displays.clone() {
            let title = if display.primary {
                format!("{} · Primary", display.label())
            } else {
                display.label().to_string()
            };
            group(ui, &title, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} × {}  ·  {} DPI",
                        display.width, display.height, display.dpi
                    ))
                    .color(MUTED),
                );
                let id = config.assigned(&display.id);
                let assigned = config
                    .wallpaper(id)
                    .map_or("No wallpaper", |item| item.title.as_str());
                ComboBox::from_id_salt(&display.id)
                    .selected_text(assigned)
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for item in &config.library {
                            if ui.selectable_label(id == item.id, &item.title).clicked() {
                                self.target = display.id.clone();
                                self.select_or_apply(item.id.clone(), true);
                            }
                        }
                    });
                if config.assignments.contains_key(&display.id)
                    && ui.button("Use all-monitor wallpaper").clicked()
                {
                    self.command(Command::ClearAssignment(display.id));
                }
            });
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        if self.remote_flags.banner_enabled && !self.remote_flags.banner_text.is_empty() {
            group(ui, "Notice", |ui| {
                ui.label(RichText::new(&self.remote_flags.banner_text).color(TEXT));
            });
        }
        group(ui, "Quality & resolution", |ui| {
            let full_res = self.snapshot.config.full_resolution;
            if setting(
                ui,
                "Always use full native resolution (no 720p cap)",
                full_res,
            ) {
                self.command(Command::SetFullResolution(!full_res));
            }
            ui.label(
                RichText::new(
                    "ON keeps videos and shaders sharp at your monitor's native 1080p/1440p/4K resolution. Turn OFF on low-power GPUs to save resources.",
                )
                .color(MUTED),
            );
        });
        group(ui, "Appearance", |ui| {
            let current_theme = self.snapshot.config.theme;
            ui.horizontal(|ui| {
                ui.label("Theme");
                for mode in ThemeMode::ALL {
                    if ui
                        .selectable_label(current_theme == mode, mode.label())
                        .clicked()
                        && current_theme != mode
                    {
                        self.command(Command::SetTheme(mode));
                    }
                }
            });
            let current_accent = self.snapshot.config.accent;
            ui.horizontal(|ui| {
                ui.label("Accent");
                for swatch in AccentColor::ALL {
                    let [r, g, b] = swatch.rgb();
                    let col = Color32::from_rgb(r, g, b);
                    let selected = current_accent == swatch;
                    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    ui.painter().circle_filled(rect.center(), 9.0, col);
                    if selected {
                        ui.painter().circle_stroke(
                            rect.center(),
                            11.5,
                            Stroke::new(2.0, TEXT),
                        );
                    }
                    if resp.on_hover_text(swatch.label()).clicked() && !selected {
                        self.command(Command::SetAccent(swatch));
                    }
                }
            });
        });
        group(ui, "Windows integration", |ui| {
            let startup = self.snapshot.startup;
            if setting(ui, "Start Kinetik Wall with Windows", startup) {
                self.command(Command::SetStartup(!startup));
            }
            let hotkey = self.snapshot.config.hotkey;
            let current_preset = self.snapshot.config.hotkey_preset;
            if setting(
                ui,
                &format!("Next wallpaper hotkey · {}", current_preset.label()),
                hotkey,
            ) {
                self.command(Command::SetHotkey(!hotkey));
            }
            ui.horizontal(|ui| {
                ui.label("Shortcut");
                ComboBox::from_id_salt("hotkey_preset")
                    .selected_text(current_preset.label())
                    .show_ui(ui, |ui| {
                        for preset in HotkeyPreset::ALL {
                            if ui
                                .selectable_label(current_preset == preset, preset.label())
                                .clicked()
                                && current_preset != preset
                            {
                                self.command(Command::SetHotkeyPreset(preset));
                            }
                        }
                    });
            });
            let rotate = self.snapshot.config.auto_rotate_minutes;
            let rotate_label = if rotate == 0 {
                "Off".to_string()
            } else {
                format!("{rotate} min")
            };
            ui.horizontal(|ui| {
                ui.label("Auto-rotate playlist");
                ComboBox::from_id_salt("auto_rotate")
                    .selected_text(rotate_label)
                    .show_ui(ui, |ui| {
                        for mins in [0u32, 5, 15, 30, 60] {
                            let label = if mins == 0 {
                                "Off".to_string()
                            } else {
                                format!("{mins} min")
                            };
                            if ui.selectable_label(rotate == mins, label).clicked()
                                && rotate != mins
                            {
                                self.command(Command::SetAutoRotate(mins));
                            }
                        }
                    });
            });
            let shuffle = self.snapshot.config.shuffle;
            if setting(ui, "Shuffle playlist order", shuffle) {
                self.command(Command::SetShuffle(!shuffle));
            }
            ui.horizontal(|ui| {
                if ui.button("Open configuration folder").clicked()
                    && let Err(error) = config_dir().and_then(|path| {
                        std::fs::create_dir_all(&path)?;
                        let explorer = system_executable("explorer.exe")?;
                        Process::new(explorer).arg(path).spawn()?;
                        Ok(())
                    })
                {
                    self.external_error(error.to_string());
                }
                if ui.button("Open diagnostic logs").clicked()
                    && let Err(error) = kinetikwall_shared::logs_dir().and_then(|path| {
                        std::fs::create_dir_all(&path)?;
                        let explorer = system_executable("explorer.exe")?;
                        Process::new(explorer).arg(path).spawn()?;
                        Ok(())
                    })
                {
                    self.external_error(error.to_string());
                }
                if ui.button("Copy bug report").clicked() {
                    let snap = self.connected.then_some(&self.snapshot);
                    let report = kinetikwall_shared::build_support_report(
                        kinetikwall_shared::updater::CURRENT_VERSION,
                        snap,
                    );
                    ui.ctx().copy_text(report);
                    self.notice = Some((
                        "Bug report copied (paths redacted).".into(),
                        false,
                        std::time::Instant::now(),
                    ));
                }
            });
        });
        group(ui, "Updates", |ui| {
            let auto_update = self.snapshot.config.auto_update;
            if setting(
                ui,
                "Check & install updates automatically on launch",
                auto_update,
            ) {
                self.command(Command::SetAutoUpdate(!auto_update));
            }
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Installed version: v{}",
                    kinetikwall_shared::updater::CURRENT_VERSION
                ));
                let busy = matches!(
                    self.update_state,
                    UpdateState::Checking
                        | UpdateState::Downloading { .. }
                        | UpdateState::Installing { .. }
                );
                if ui
                    .add_enabled(!busy, egui::Button::new("Check for updates"))
                    .clicked()
                {
                    self.trigger_update_check(true, self.snapshot.config.auto_update);
                }
            });
            match &self.update_state {
                UpdateState::Idle => {}
                UpdateState::Checking => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking GitHub releases for updates...");
                    });
                }
                UpdateState::Downloading {
                    version,
                    downloaded,
                    total,
                } => {
                    let fraction = if *total > 0 {
                        (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.label(format!(
                        "Downloading v{version} ({:.1} / {:.1} MiB)...",
                        *downloaded as f64 / (1024.0 * 1024.0),
                        (*total).max(1) as f64 / (1024.0 * 1024.0),
                    ));
                    ui.add(egui::ProgressBar::new(fraction).show_percentage());
                }
                UpdateState::Installing { version } => {
                    ui.label(format!("Installing verified update v{version}..."));
                }
                UpdateState::UpToDate => {
                    ui.label("You are running the latest Kinetik Wall release.");
                }
                UpdateState::PortableAvailable { version } => {
                    ui.label(format!(
                        "Update v{version} is available on GitHub (run KinetikWall-Setup.exe to upgrade portable builds)."
                    ));
                }
                UpdateState::Failed(message) => {
                    ui.colored_label(Color32::from_rgb(245, 130, 130), message);
                }
            }
        });
        group(ui, "About Kinetik Wall", |ui| {
            ui.label(
                RichText::new(format!(
                    "Kinetik Wall v{} · by Kinetik Labs",
                    kinetikwall_shared::updater::CURRENT_VERSION
                ))
                .color(TEXT),
            );
            ui.label(
                RichText::new("Native live wallpapers for Windows. Signed GitHub updates verified with SHA-256.")
                    .color(MUTED),
            );
        });
        group(ui, "Automatic pausing", |ui| {
            let fullscreen = self.snapshot.config.pause_fullscreen;
            if setting(ui, "Pause for fullscreen apps", fullscreen) {
                self.command(Command::SetFullscreenPause(!fullscreen));
            }
            ui.label(
                RichText::new("Hold playback while a game or video owns the whole screen.")
                    .color(MUTED),
            );
            let clean_web = self.snapshot.config.clean_web_mode;
            if setting(
                ui,
                "Clean desktop mode (strip webpage hints & duplicate clocks)",
                clean_web,
            ) {
                self.command(Command::SetCleanWebMode(!clean_web));
            }
            let battery = self.snapshot.config.pause_battery;
            if setting(ui, "Pause on battery", battery) {
                self.command(Command::SetBatteryPause(!battery));
            }
        });
        group(ui, "Shader playback", |ui| {
            let speed = ui.add(
                Slider::new(&mut self.speed, 0.1..=3.0)
                    .fixed_decimals(2)
                    .suffix("×")
                    .text("Speed"),
            );
            if slider_commit(ui, &speed) && self.speed != self.snapshot.config.shader_speed {
                self.command(Command::SetShaderSpeed(self.speed));
            }
            ui.horizontal(|ui| {
                ui.label("Tint");
                let response = ui.color_edit_button_srgb(&mut self.color);
                // Commit once, when the picker is released or closed, instead of
                // writing the configuration file on every frame of a drag.
                if slider_commit(ui, &response) && self.color != self.snapshot.config.shader_color {
                    self.command(Command::SetShaderColor(self.color));
                }
                if ui.button("Reset tint").clicked() {
                    self.color = [255; 3];
                    self.command(Command::SetShaderColor(self.color));
                }
            });
        });
    }

    pub(super) fn draw_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let heading = match dialog {
            Dialog::Rename { .. } => "Rename wallpaper",
            Dialog::Remove { .. } => "Remove wallpaper",
            Dialog::AddUrl { .. } => "Add interactive web URL",
        };
        let mut keep = true;
        let mut confirmed = None;
        egui::Window::new(heading)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                match &mut dialog {
                    Dialog::Rename { id, title } => {
                        let field = ui.add(TextEdit::singleline(title).desired_width(275.0));
                        if ui
                            .add_enabled(!title.trim().is_empty(), Button::new("Save name"))
                            .clicked()
                            || (field.lost_focus()
                                && ui.input(|i| i.key_pressed(Key::Enter))
                                && !title.trim().is_empty())
                        {
                            confirmed = Some(Command::Rename {
                                id: id.clone(),
                                title: title.clone(),
                            });
                        }
                    }
                    Dialog::Remove { id, title } => {
                        ui.label(format!("Remove {title} from your library?"));
                        if ui.button("Remove wallpaper").clicked() {
                            confirmed = Some(Command::Remove(id.clone()));
                        }
                    }
                    Dialog::AddUrl { url } => {
                        ui.label("Paste a frameless https:// interactive wallpaper URL:");
                        let field = ui.add(
                            TextEdit::singleline(url)
                                .hint_text("https://example.com/wallpaper")
                                .desired_width(320.0),
                        );
                        let valid = url.trim().starts_with("https://") && url.trim().len() > 10;
                        if ui
                            .add_enabled(valid, Button::new("Add Web Wallpaper"))
                            .clicked()
                            || (field.lost_focus()
                                && ui.input(|i| i.key_pressed(Key::Enter))
                                && valid)
                        {
                            confirmed = Some(Command::ImportUrl(url.trim().to_string()));
                        }
                    }
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    keep = false;
                }
            });
        if let Some(command) = confirmed {
            self.command(command);
        } else if keep {
            self.dialog = Some(dialog);
        }
    }

    pub(super) fn draw_diagnostics_prompt(&mut self, ctx: &egui::Context) {
        if !self.connected
            || self.snapshot.config.diagnostics_prompt_shown
            || self.snapshot.config.diagnostics_enabled
            || self.dialog.is_some()
            || matches!(self.update_state, UpdateState::Installing { .. })
        {
            return;
        }
        let mut action: Option<Command> = None;
        egui::Window::new("Anonymous diagnostics")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -56.0))
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(
                    RichText::new("Help improve Kinetik Wall?")
                        .size(14.5)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Share optional anonymous crash reports and OS/GPU info (paths and filenames redacted) to fix issues faster. You can change this anytime in Settings.",
                    )
                    .size(12.0)
                    .color(MUTED),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Allow").clicked() {
                        action = Some(Command::SetDiagnostics(true));
                    }
                    if ui.button("No thanks").clicked() {
                        action = Some(Command::DismissDiagnosticsPrompt);
                    }
                });
            });
        if let Some(cmd) = action {
            self.command(cmd);
        }
    }

    pub(super) fn notifications(&mut self, ui: &mut Ui, area: Rect) {
        let fallback = if self.connected {
            self.snapshot
                .telemetry
                .error
                .as_deref()
                .map(|error| (error, true))
        } else if let Some(error) = self.connection_error.as_deref() {
            Some((error, true))
        } else {
            Some(("Connecting to the wallpaper daemon…", false))
        };
        let dismissible = self.notice.as_ref().is_some_and(|(_, error, time)| {
            time.elapsed() < Duration::from_secs(if *error { 14 } else { 4 })
        });
        let current = self
            .notice
            .as_ref()
            .and_then(|(message, error, time)| {
                (time.elapsed() < Duration::from_secs(if *error { 14 } else { 4 }))
                    .then_some((message.as_str(), *error))
            })
            .or(fallback);
        if let Some((message, error)) = current {
            let r = rect(
                area.left() + 16.0,
                area.bottom() - 46.0,
                area.width() - 32.0,
                34.0,
            );
            let mut top = child(ui, r, "notice");
            top.set_clip_rect(r);
            top.painter().rect(
                r,
                8,
                if style::is_light() {
                    Color32::from_rgb(255, 255, 255)
                } else {
                    Color32::from_rgb(31, 24, 19)
                },
                Stroke::new(1.0, style::edge()),
                StrokeKind::Inside,
            );
            let text_rect = rect(
                r.left() + 11.0,
                r.top() + 1.0,
                r.width() - if dismissible { 42.0 } else { 22.0 },
                r.height() - 2.0,
            );
            style::clipped_text(
                top.painter(),
                text_rect,
                message,
                12.0,
                if error {
                    Color32::from_rgb(247, 171, 177)
                } else {
                    TEXT
                },
            );
            let mut dismiss = false;
            if dismissible {
                let close_rect = rect(r.right() - 28.0, r.top() + 5.0, 24.0, 24.0);
                if button(&mut top, close_rect, "", Some("win_close"), Tone::Bare)
                    .on_hover_text("Dismiss")
                    .clicked()
                {
                    dismiss = true;
                }
            }
            top.interact(text_rect, top.scope_id().with("message"), Sense::hover())
                .on_hover_text(message);
            if dismiss {
                self.notice = None;
            }
        }
    }

    pub(super) fn external_error(&mut self, message: String) {
        self.notice = Some((message, true, std::time::Instant::now()));
    }
}

fn slider_commit(ui: &Ui, response: &egui::Response) -> bool {
    response.drag_stopped() || (response.changed() && !ui.input(|input| input.pointer.any_down()))
}

fn segment(ui: &mut Ui, r: Rect, index: usize, count: usize, label: &str, selected: bool) -> bool {
    let w = (r.width() - (count - 1) as f32 * 4.0) / count as f32;
    let r = rect(r.left() + index as f32 * (w + 4.0), r.top(), w, r.height());
    let response = ui.put(
        r,
        Button::new(RichText::new(label).color(Color32::TRANSPARENT))
            .min_size(r.size())
            .frame(false)
            .truncate(),
    );
    if selected {
        style::purple(ui.painter(), r, 6, false);
    } else {
        style::panel(ui.painter(), r, 6);
    }
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(r, 6, Color32::from_white_alpha(17));
    }
    text(
        ui.painter(),
        r.center(),
        Align2::CENTER_CENTER,
        label,
        11.5,
        if selected { Color32::WHITE } else { style::fg() },
    );
    response.clicked()
}

fn section_heading(ui: &Ui, r: Rect, symbol: &str, title: &str) {
    icon(
        ui,
        rect(r.left() + 10.0, r.top() + 12.0, 17.0, 17.0),
        symbol,
    );
    text(
        ui.painter(),
        pos2(r.left() + 36.0, r.top() + 20.0),
        Align2::LEFT_CENTER,
        title,
        14.5,
        style::fg(),
    );
}

fn group(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(if style::is_light() {
            Color32::from_rgb(255, 255, 255)
        } else {
            Color32::from_rgb(28, 22, 17)
        })
        .stroke(Stroke::new(1.0, style::edge()))
        .corner_radius(10)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 10.0).max(200.0));
            ui.heading(title);
            ui.add_space(5.0);
            content(ui);
        });
    ui.add_space(4.0);
}

fn setting(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let bg = ui.painter().add(egui::Shape::Noop);
    let switch = rect(r.right() - 40.0, r.center().y - 10.0, 34.0, 20.0);
    let row_area = Rect::from_min_max(r.min, pos2(switch.left() - 6.0, r.bottom()));
    let row_response = ui.interact(
        row_area,
        ui.scope_id().with(("setting-row", label)),
        Sense::click(),
    );
    text(
        ui.painter(),
        pos2(r.left() + 6.0, r.center().y),
        Align2::LEFT_CENTER,
        label,
        14.0,
        TEXT,
    );
    let switch_response = toggle(ui, switch, label, enabled);
    if row_response.hovered() || row_response.has_focus() || switch_response.hovered() {
        ui.painter().set(
            bg,
            egui::Shape::rect_filled(r, CornerRadius::same(6), Color32::from_white_alpha(10)),
        );
    }
    switch_response.clicked() || row_response.clicked()
}
