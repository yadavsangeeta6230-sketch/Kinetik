mod arena;
mod audio;
mod display;
mod media;
mod power;
mod renderer;

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::ErrorKind,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use m7wall_linux_shared::{
    ALL_DISPLAYS, Command, Config, DisplayInfo, DisplayServer, Kind, RESUME_MESSAGE, Reply,
    Snapshot, Telemetry, Wallpaper, append_log, autostart_enabled, diagnostics, listen_ipc,
    read_ipc_json, send_command, set_autostart, thumbnails_dir, validate_local_file,
    write_ipc_json,
};

use crate::{
    audio::AudioLevels,
    display::DisplayBackend,
    media::{
        VideoDecoder, build_proxy, extract_thumbnail, needs_proxy, probe_video, remove_proxy_cache,
        resolve_playback_path,
    },
    power::{
        FrameGovernor, is_on_battery, lower_process_priority, process_cpu_percent, process_ram_mb,
    },
    renderer::{GpuContext, SurfaceRenderer, WallpaperUniforms, compute_geometry},
};

const MAX_CONCURRENT_IPC: usize = 8;

struct ProxyJob {
    id: String,
    source: PathBuf,
    target_w: u32,
    target_h: u32,
}

struct DaemonState {
    config: Config,
    displays: Vec<DisplayInfo>,
    telemetry: Telemetry,
    message: Option<String>,
    error: Option<String>,
    quit: bool,
}

impl DaemonState {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            config: self.config.clone(),
            displays: self.displays.clone(),
            telemetry: self.telemetry.clone(),
            autostart: autostart_enabled(),
        }
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = info.to_string();
        append_log("daemon.log", "PANIC", &msg);
        diagnostics::record_pending_crash("PANIC", &msg);
    }));

    if let Err(err) = run() {
        let msg = format!("{err:#}");
        append_log("daemon.log", "ERROR", &msg);
        diagnostics::record_pending_crash("ERROR", &msg);
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!("m7wall-linux-daemon: {msg}\n"),
        );
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    if send_command(&Command::Status).is_ok() {
        return Ok(());
    }
    lower_process_priority();

    let server = DisplayServer::detect();
    let config = Config::load().unwrap_or_default();
    let listener = listen_ipc()?;
    listener.set_nonblocking(true)?;

    let audio = AudioLevels::new();
    audio.set_enabled(config.audio_reactive && !config.paused);
    audio.start_worker();

    let mut backend = DisplayBackend::open(server)?;
    let displays = backend.displays();

    let gpu = match GpuContext::init() {
        Ok(ctx) => Some(ctx),
        Err(err) => {
            append_log("daemon.log", "ERROR", &format!("GPU init failed: {err:#}"));
            None
        }
    };

    let mut renderers: Vec<SurfaceRenderer> = Vec::new();
    if let Some(gpu_ctx) = gpu.as_ref() {
        for target in backend.targets() {
            match unsafe {
                SurfaceRenderer::new(
                    gpu_ctx,
                    target.info.id.clone(),
                    target.raw_display,
                    target.raw_window,
                    target.info.width,
                    target.info.height,
                )
            } {
                Ok(r) => renderers.push(r),
                Err(err) => {
                    append_log(
                        "daemon.log",
                        "ERROR",
                        &format!("Surface init failed for {}: {err:#}", target.info.name),
                    );
                }
            }
        }
    }

    let initial_status = match server {
        DisplayServer::GnomeWayland => {
            "GNOME Wayland requires desktop helper extension or X11 session".to_owned()
        }
        DisplayServer::Headless => "No active display server detected".to_owned(),
        _ if gpu.is_none() => "No Vulkan/GLES GPU adapter found".to_owned(),
        _ if config.paused => "Paused".to_owned(),
        _ => RESUME_MESSAGE.to_owned(),
    };

    let state = Arc::new(Mutex::new(DaemonState {
        config: config.clone(),
        displays: displays.clone(),
        telemetry: Telemetry {
            status: initial_status,
            display_server: server.label().to_owned(),
            ..Default::default()
        },
        message: None,
        error: None,
        quit: false,
    }));

    if config.diagnostics_enabled {
        let (vendor, backend_name) = gpu
            .as_ref()
            .map(|g| (g.vendor.clone(), g.backend.clone()))
            .unwrap_or_else(|| ("unknown".to_owned(), "unknown".to_owned()));
        if let Ok(guard) = state.lock() {
            diagnostics::spawn_background_sync(guard.snapshot(), vendor, backend_name);
        }
    }

    // Background low-priority proxy transcoder for 4K / high-bitrate videos.
    let (proxy_tx, proxy_rx) = mpsc::channel::<ProxyJob>();
    let proxy_paused = Arc::new(AtomicBool::new(false));
    let worker_paused = proxy_paused.clone();
    let proxy_pending = Arc::new(Mutex::new(HashSet::<String>::new()));
    let proxy_failed = Arc::new(Mutex::new(HashMap::<String, Instant>::new()));
    let pending_worker = proxy_pending.clone();
    let failed_worker = proxy_failed.clone();
    let _ = thread::Builder::new()
        .name("m7wall-proxy".into())
        .spawn(move || {
            while let Ok(job) = proxy_rx.recv() {
                while worker_paused.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_secs(2));
                }
                let res = build_proxy(&job.id, &job.source, job.target_w, job.target_h);
                if let Err(err) = res {
                    let msg = format!("Proxy build failed for {}: {err:#}", job.id);
                    append_log("daemon.log", "WARN", &msg);
                    if let Ok(mut failed) = failed_worker.lock() {
                        failed.insert(job.id.clone(), Instant::now() + Duration::from_secs(600));
                    }
                }
                if let Ok(mut pending) = pending_worker.lock() {
                    pending.remove(&job.id);
                }
            }
        });

    let stop = Arc::new(AtomicBool::new(false));
    let ipc_active = Arc::new(AtomicUsize::new(0));
    let ipc_state = state.clone();
    let ipc_audio = audio.clone();
    let ipc_stop = stop.clone();
    let ipc_count = ipc_active.clone();
    thread::Builder::new()
        .name("m7wall-ipc".into())
        .spawn(move || {
            while !ipc_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if ipc_count.load(Ordering::Acquire) >= MAX_CONCURRENT_IPC {
                            drop(stream);
                            thread::sleep(Duration::from_millis(20));
                            continue;
                        }
                        ipc_count.fetch_add(1, Ordering::AcqRel);
                        let st = ipc_state.clone();
                        let au = ipc_audio.clone();
                        let cnt = ipc_count.clone();
                        let _ =
                            thread::Builder::new()
                                .name("m7wall-ipc-req".into())
                                .spawn(move || {
                                    struct Guard(Arc<AtomicUsize>);
                                    impl Drop for Guard {
                                        fn drop(&mut self) {
                                            self.0.fetch_sub(1, Ordering::AcqRel);
                                        }
                                    }
                                    let _guard = Guard(cnt);
                                    let _ = handle_client(stream, &st, &au);
                                });
                    }
                    Err(err) if err.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(45));
                    }
                    Err(err) => {
                        append_log("daemon.log", "WARN", &format!("IPC accept error: {err}"));
                        thread::sleep(Duration::from_millis(120));
                    }
                }
            }
        })?;

    let mut decoders: HashMap<String, (PathBuf, u32, VideoDecoder)> = HashMap::new();
    let mut governor = FrameGovernor::new();
    let mut arena = arena::Arena::new();
    let mut last_arena_tick = Instant::now();
    let start_instant = Instant::now();
    let mut last_power_check = Instant::now() - Duration::from_secs(10);
    let mut on_battery = false;
    let mut fullscreen_paused = false;
    let mut cpu_sample: Option<f64> = None;
    let mut ram_sample: Option<f64> = None;

    loop {
        let frame_start = Instant::now();
        backend.poll_events();
        // Drop wgpu::Surface renderers BEFORE destroying underlying Wayland surfaces (prevents UAF).
        let removed_ids = backend.take_removed_ids();
        if !removed_ids.is_empty() {
            renderers.retain(|r| !removed_ids.iter().any(|id| id == &r.display_id));
            decoders.retain(|key, _| {
                !removed_ids
                    .iter()
                    .any(|id| key.ends_with(&format!("@{id}")))
            });
            backend.destroy_removed_surfaces();
        }
        let current_displays = backend.displays();
        if !current_displays.is_empty() {
            renderers.retain(|r| current_displays.iter().any(|d| d.id == r.display_id));
        }
        // Attach renderers dynamically for hotplugged outputs.
        if let Some(gpu_ctx) = gpu.as_ref() {
            for target in backend.targets() {
                if renderers.iter().any(|r| r.display_id == target.info.id) {
                    continue;
                }
                match unsafe {
                    SurfaceRenderer::new(
                        gpu_ctx,
                        target.info.id.clone(),
                        target.raw_display,
                        target.raw_window,
                        target.info.width,
                        target.info.height,
                    )
                } {
                    Ok(r) => renderers.push(r),
                    Err(err) => append_log(
                        "daemon.log",
                        "ERROR",
                        &format!(
                            "Hotplug surface init failed for {}: {err:#}",
                            target.info.name
                        ),
                    ),
                }
            }
        }

        let (check_fs, _) = state
            .lock()
            .map(|g| (g.config.pause_fullscreen, g.config.pause_battery))
            .unwrap_or((false, false));
        if last_power_check.elapsed() >= Duration::from_secs(2) {
            on_battery = is_on_battery();
            fullscreen_paused = check_fs && backend.has_fullscreen_window();
            cpu_sample = process_cpu_percent();
            ram_sample = process_ram_mb();
            last_power_check = Instant::now();
        }

        let (cfg, quit) = match state.lock() {
            Ok(mut guard) => {
                if !current_displays.is_empty() {
                    guard.displays = current_displays.clone();
                }
                guard.telemetry.on_battery = on_battery;
                guard.telemetry.fullscreen_paused = fullscreen_paused;
                guard.telemetry.ram_mb = ram_sample;
                if cpu_sample.is_some() {
                    guard.telemetry.cpu = cpu_sample;
                }
                guard.telemetry.audio = audio.read();
                if matches!(
                    server,
                    DisplayServer::WaylandLayerShell | DisplayServer::X11
                ) && gpu.is_some()
                {
                    guard.telemetry.status = if guard.config.paused {
                        "Paused".to_owned()
                    } else if guard.config.pause_fullscreen && fullscreen_paused {
                        "Paused (fullscreen app)".to_owned()
                    } else if guard.config.pause_battery && on_battery {
                        "Paused (on battery)".to_owned()
                    } else {
                        RESUME_MESSAGE.to_owned()
                    };
                }
                let quit = guard.quit;
                let cfg = guard.config.clone();
                (cfg, quit)
            }
            Err(_) => break,
        };
        if quit {
            break;
        }

        let effective_pause = cfg.paused
            || (cfg.pause_battery && on_battery)
            || (cfg.pause_fullscreen && fullscreen_paused);
        proxy_paused.store(effective_pause, Ordering::Release);
        audio.set_enabled(cfg.audio_reactive && !effective_pause);

        let base_fps = cfg.fps.cap_hz();
        let target_fps = governor.effective_fps(base_fps);
        let budget = if effective_pause {
            Duration::from_millis(300)
        } else {
            Duration::from_secs_f64(1.0 / target_fps as f64)
        };

        if let Some(gpu_ctx) = gpu.as_ref()
            && !effective_pause
        {
            let elapsed_s = start_instant.elapsed().as_secs_f32() * cfg.shader_speed;
            let raw_audio = audio.read();
            let gain = cfg.audio_gain;
            let scaled_audio = [
                (raw_audio[0] * gain).clamp(0.0, 1.0),
                (raw_audio[1] * gain).clamp(0.0, 1.0),
                (raw_audio[2] * gain).clamp(0.0, 1.0),
                (raw_audio[3] * gain).clamp(0.0, 1.0),
            ];
            let tint = [
                cfg.shader_color[0] as f32 / 255.0,
                cfg.shader_color[1] as f32 / 255.0,
                cfg.shader_color[2] as f32 / 255.0,
                1.0,
            ];

            let mut active_video_ids = Vec::new();
            let mut last_shader_err: Option<String> = None;

            for renderer in &mut renderers {
                if let Some(disp) = current_displays
                    .iter()
                    .find(|d| d.id == renderer.display_id)
                {
                    renderer.resize(gpu_ctx, disp.width, disp.height);
                }
                let assigned_id = cfg.assigned(&renderer.display_id);
                let Some(wp) = cfg.wallpaper(assigned_id) else {
                    continue;
                };
                renderer.set_wallpaper(gpu_ctx, wp);
                if let Some(err) = renderer.last_shader_error.clone() {
                    last_shader_err = Some(err);
                }

                let (media_w, media_h) = if wp.kind.video() {
                    if let Some(source_path) = wp.path.as_ref() {
                        // One decoder per display: two monitors showing the same
                        // video must not fight over a single frame slot.
                        let video_key = format!("{}@{}", wp.id, renderer.display_id);
                        active_video_ids.push(video_key.clone());
                        if needs_proxy(source_path, wp.width, wp.height) {
                            let (cap_w, cap_h) = if gpu_ctx.lite {
                                (1280, 720)
                            } else {
                                (1920, 1080)
                            };
                            let target_w = renderer.width.clamp(640, cap_w);
                            let target_h = renderer.height.clamp(360, cap_h);
                            maybe_queue_proxy(
                                &wp.id,
                                source_path,
                                target_w,
                                target_h,
                                &proxy_tx,
                                &proxy_pending,
                                &proxy_failed,
                            );
                        }
                        let play_path = resolve_playback_path(&wp.id, source_path);
                        let (decode_w, decode_h) = fit_decode_dimensions(
                            wp.width,
                            wp.height,
                            if gpu_ctx.lite {
                                renderer.width.min(1280)
                            } else {
                                renderer.width
                            },
                            if gpu_ctx.lite {
                                renderer.height.min(720)
                            } else {
                                renderer.height
                            },
                        );
                        let video_fps = governor.effective_fps(cfg.fps.video_cap_hz());
                        let needs_spawn = decoders
                            .get(&video_key)
                            .is_none_or(|(p, fps, _)| p != &play_path || *fps != video_fps);
                        if needs_spawn {
                            let decoder = VideoDecoder::start(
                                play_path.clone(),
                                decode_w,
                                decode_h,
                                video_fps,
                            );
                            decoders.insert(video_key.clone(), (play_path, video_fps, decoder));
                        }
                        if let Some((_, _, dec)) = decoders.get(&video_key)
                            && let Some(frame) = dec.take_frame()
                        {
                            renderer.upload_video_frame(
                                gpu_ctx,
                                frame.width,
                                frame.height,
                                &frame.rgba,
                            );
                            dec.recycle_frame(frame.rgba);
                        }
                    }
                    (wp.width.max(1), wp.height.max(1))
                } else {
                    (renderer.width, renderer.height)
                };

                let pointer = current_displays
                    .iter()
                    .find(|d| d.id == renderer.display_id)
                    .map(|d| backend.pointer_for(d))
                    .unwrap_or_default();

                let uniforms = WallpaperUniforms {
                    viewport: [
                        renderer.width as f32,
                        renderer.height as f32,
                        elapsed_s,
                        renderer.width as f32 / renderer.height.max(1) as f32,
                    ],
                    tint,
                    audio: scaled_audio,
                    geometry: compute_geometry(
                        renderer.width,
                        renderer.height,
                        media_w,
                        media_h,
                        cfg.scaling,
                    ),
                    mouse: [pointer.u, pointer.v, pointer.pressed, pointer.inside],
                };
                let arena_uniforms =
                    if wp.kind == Kind::Builtin && wp.shader_id.as_deref() == Some("ronin_storm") {
                        let dt = last_arena_tick.elapsed().as_secs_f32();
                        last_arena_tick = Instant::now();
                        let aspect = renderer.width as f32 / renderer.height.max(1) as f32;
                        Some(arena.step(
                            dt,
                            aspect,
                            [pointer.u, 1.0 - pointer.v, pointer.pressed, pointer.inside],
                        ))
                    } else {
                        None
                    };
                if let Err(err) = renderer.render(gpu_ctx, &uniforms, arena_uniforms.as_ref()) {
                    append_log("daemon.log", "WARN", &format!("Render frame error: {err}"));
                }
            }
            decoders.retain(|id, _| active_video_ids.contains(id));

            if let Ok(mut guard) = state.lock() {
                guard.telemetry.error = last_shader_err;
            }
            governor.feed(frame_start.elapsed(), budget);
        } else if !decoders.is_empty() && effective_pause {
            decoders.clear();
        }

        if let Some(remain) = budget.checked_sub(frame_start.elapsed()) {
            thread::sleep(remain);
        }
    }

    stop.store(true, Ordering::Release);
    audio.shutdown();
    decoders.clear();
    if let Ok(sock) = m7wall_linux_shared::socket_path() {
        let _ = fs::remove_file(sock);
    }
    Ok(())
}

fn fit_decode_dimensions(media_w: u32, media_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let mw = media_w.max(1) as f64;
    let mh = media_h.max(1) as f64;
    let tw = max_w.clamp(320, 1920) as f64;
    let th = max_h.clamp(180, 1080) as f64;
    let scale = (tw / mw).min(th / mh).min(1.0);
    let w = ((mw * scale).round() as u32).clamp(160, 1920) & !1;
    let h = ((mh * scale).round() as u32).clamp(90, 1080) & !1;
    (w.max(160), h.max(90))
}

fn maybe_queue_proxy(
    id: &str,
    source: &Path,
    target_w: u32,
    target_h: u32,
    tx: &mpsc::Sender<ProxyJob>,
    pending: &Arc<Mutex<HashSet<String>>>,
    failed: &Arc<Mutex<HashMap<String, Instant>>>,
) {
    if let Ok(cache) = media::proxy_path_for(id)
        && cache.is_file()
    {
        return;
    }
    if let Ok(mut f) = failed.lock()
        && let Some(retry_at) = f.get(id)
    {
        if Instant::now() < *retry_at {
            return;
        }
        f.remove(id);
    }
    let Ok(mut p) = pending.lock() else {
        return;
    };
    if !p.insert(id.to_owned()) {
        return;
    }
    if tx
        .send(ProxyJob {
            id: id.to_owned(),
            source: source.to_path_buf(),
            target_w,
            target_h,
        })
        .is_err()
    {
        p.remove(id);
    }
}

fn handle_client(
    mut stream: UnixStream,
    state: &Arc<Mutex<DaemonState>>,
    audio: &AudioLevels,
) -> Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let cmd: Command = read_ipc_json(&mut stream)?;

    // Run slow ffprobe / ffmpeg import work outside the Mutex<DaemonState> lock
    // so the render loop and status polling never freeze during media import.
    let prepared_import = if let Command::Import(paths) = &cmd {
        Some(prepare_import_items(paths))
    } else {
        None
    };

    let reply = {
        let mut guard = state
            .lock()
            .map_err(|_| anyhow::anyhow!("State poisoned"))?;
        guard.message = None;
        guard.error = None;
        let res = if let Some(items_res) = prepared_import {
            merge_prepared_imports(&mut guard, items_res)
        } else {
            apply_command(&mut guard, cmd, audio)
        };
        if let Err(err) = res {
            guard.error = Some(format!("{err:#}"));
        }
        Reply {
            snapshot: guard.snapshot(),
            message: guard.message.clone(),
            error: guard.error.clone(),
        }
    };
    write_ipc_json(&mut stream, &reply)?;
    Ok(())
}

fn prepare_import_items(paths: &[PathBuf]) -> Result<Vec<Wallpaper>> {
    let mut items = Vec::new();
    for raw in paths.iter().take(30) {
        if raw.as_os_str().is_empty() {
            continue;
        }
        let canonical = validate_local_file(raw)?;
        let kind = Kind::from_path(&canonical)?;
        let title = canonical
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Wallpaper")
            .chars()
            .take(80)
            .collect::<String>();
        let id = make_wallpaper_id(&title);
        let (width, height, fps, thumbnail) = if kind.video() {
            let meta = probe_video(&canonical).unwrap_or(media::VideoMetadata {
                width: 1920,
                height: 1080,
                fps: None,
            });
            let thumb = extract_thumb_for_id(&canonical, &id);
            (meta.width, meta.height, meta.fps, thumb)
        } else {
            (1920, 1080, None, None)
        };
        items.push(Wallpaper {
            id,
            title,
            kind,
            path: Some(canonical),
            shader_id: None,
            favorite: false,
            width,
            height,
            fps,
            thumbnail,
        });
    }
    Ok(items)
}

fn merge_prepared_imports(state: &mut DaemonState, res: Result<Vec<Wallpaper>>) -> Result<()> {
    let items = res?;
    let mut added = 0usize;
    for item in items {
        let already = state
            .config
            .library
            .iter()
            .any(|w| w.path.as_deref() == item.path.as_deref());
        if already {
            if let Some(thumb) = item.thumbnail {
                let _ = fs::remove_file(thumb);
            }
            continue;
        }
        state.config.library.push(item);
        added += 1;
    }
    state.message = Some(if added == 0 {
        "No new wallpapers added".to_owned()
    } else {
        format!("Added {added} wallpaper(s)")
    });
    state.config.save()?;
    Ok(())
}

fn apply_command(state: &mut DaemonState, cmd: Command, audio: &AudioLevels) -> Result<()> {
    let mut dirty = true;
    match cmd {
        Command::Status => {
            dirty = false;
        }
        Command::Import(_) => {
            dirty = false;
        }
        Command::Apply { id, display } => {
            if state.config.wallpaper(&id).is_none() {
                anyhow::bail!("Wallpaper not found");
            }
            if display == ALL_DISPLAYS {
                state.config.current = id;
                state.config.assignments.clear();
            } else {
                state.config.assignments.insert(display, id);
            }
            state.config.paused = false;
            state.message = Some("Wallpaper applied".to_owned());
        }
        Command::ClearAssignment(display) => {
            state.config.assignments.remove(&display);
            state.message = Some("Display reset to shared wallpaper".to_owned());
        }
        Command::Favorite(id) => {
            if let Some(wp) = state.config.library.iter_mut().find(|w| w.id == id) {
                wp.favorite = !wp.favorite;
            }
        }
        Command::Rename { id, title } => {
            let clean: String = title.trim().chars().take(100).collect();
            if clean.is_empty() {
                anyhow::bail!("Title cannot be empty");
            }
            if let Some(wp) = state.config.library.iter_mut().find(|w| w.id == id) {
                wp.title = clean;
            }
        }
        Command::Remove(id) => {
            let idx = state.config.library.iter().position(|w| w.id == id);
            if let Some(i) = idx {
                if state.config.library[i].kind == Kind::Builtin {
                    anyhow::bail!("Built-in shaders cannot be removed");
                }
                if let Some(thumb) = state.config.library[i].thumbnail.take() {
                    let _ = fs::remove_file(thumb);
                }
                remove_proxy_cache(&id);
                state.config.library.remove(i);
                state
                    .config
                    .assignments
                    .retain(|_, assigned| assigned != &id);
                if state.config.current == id {
                    state.config.current = "ronin_storm".to_owned();
                }
                state.message = Some("Wallpaper removed".to_owned());
            }
        }
        Command::Pause(paused) => {
            state.config.paused = paused;
            audio.set_enabled(state.config.audio_reactive && !paused);
        }
        Command::SetMuted(muted) => state.config.muted = muted,
        Command::SetVolume(vol) => state.config.volume = vol.min(100),
        Command::SetFps(fps) => state.config.fps = fps,
        Command::SetScaling(scaling) => state.config.scaling = scaling,
        Command::SetAudio(on) => {
            state.config.audio_reactive = on;
            audio.set_enabled(on && !state.config.paused);
        }
        Command::SetAudioGain(gain) => {
            state.config.audio_gain = if gain.is_finite() {
                gain.clamp(0.0, 3.0)
            } else {
                1.0
            };
        }
        Command::SetShaderSpeed(speed) => {
            state.config.shader_speed = if speed.is_finite() {
                speed.clamp(0.1, 3.0)
            } else {
                1.0
            };
        }
        Command::SetShaderColor(rgb) => state.config.shader_color = rgb,
        Command::SetFullscreenPause(on) => state.config.pause_fullscreen = on,
        Command::SetBatteryPause(on) => state.config.pause_battery = on,
        Command::SetAutostart(on) => {
            let exe = on.then(|| std::env::current_exe().ok()).flatten();
            set_autostart(exe.as_deref())?;
            dirty = false;
            state.message = Some(if on {
                "Autostart enabled".to_owned()
            } else {
                "Autostart disabled".to_owned()
            });
        }
        Command::SetDiagnostics(on) => {
            state.config.diagnostics_enabled = on;
            state.config.diagnostics_prompt_shown = true;
            state.message = Some(if on {
                "Anonymous diagnostics enabled".to_owned()
            } else {
                "Anonymous diagnostics disabled".to_owned()
            });
        }
        Command::DismissDiagnosticsPrompt => {
            state.config.diagnostics_prompt_shown = true;
        }
        Command::SetAutoUpdate(on) => {
            state.config.auto_update = on;
            state.message = Some(if on {
                "Auto-update enabled".to_owned()
            } else {
                "Auto-update disabled".to_owned()
            });
        }
        Command::NextWallpaper => {
            if !state.config.library.is_empty() {
                let pos = state
                    .config
                    .library
                    .iter()
                    .position(|w| w.id == state.config.current)
                    .unwrap_or(0);
                let next = (pos + 1) % state.config.library.len();
                state.config.current = state.config.library[next].id.clone();
                state.config.assignments.clear();
            }
        }
        Command::Exit => {
            dirty = false;
            state.quit = true;
        }
    }
    if dirty {
        state.config.save()?;
    }
    Ok(())
}

fn make_wallpaper_id(title: &str) -> String {
    let slug: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let clean = slug.trim_matches('-');
    let prefix = if clean.is_empty() { "wp" } else { clean };
    format!("{prefix}-{nanos:08x}")
}

fn extract_thumb_for_id(video: &Path, id: &str) -> Option<PathBuf> {
    let dir = thumbnails_dir().ok()?;
    fs::create_dir_all(&dir).ok()?;
    let out = dir.join(format!("{id}.png"));
    extract_thumbnail(video, &out).ok()?;
    Some(out)
}
