use std::{
    ffi::c_void,
    num::NonZeroU32,
    process::Command,
    ptr::NonNull,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use m7wall_linux_shared::{DisplayInfo, DisplayServer, append_log};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle, XcbDisplayHandle,
    XcbWindowHandle,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    protocol::{
        wl_compositor::WlCompositor,
        wl_output::{self, WlOutput},
        wl_registry::{self, WlRegistry},
        wl_surface::WlSurface,
    },
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};
use x11rb::{
    connection::Connection as X11Conn,
    protocol::{
        randr,
        xproto::{self, AtomEnum, ConnectionExt, CreateWindowAux, PropMode, WindowClass},
    },
    wrapper::ConnectionExt as WrapperConnectionExt,
    xcb_ffi::XCBConnection,
};

pub struct SurfaceTarget {
    pub info: DisplayInfo,
    pub raw_display: RawDisplayHandle,
    pub raw_window: RawWindowHandle,
}

#[derive(Clone, Copy, Debug)]
pub struct PointerState {
    pub u: f32,
    pub v: f32,
    pub pressed: f32,
    pub inside: f32,
}

impl Default for PointerState {
    fn default() -> Self {
        Self {
            u: 0.5,
            v: 0.5,
            pressed: 0.0,
            inside: 0.0,
        }
    }
}

pub enum DisplayBackend {
    Wayland(WaylandBackend),
    X11(X11Backend),
    GnomeWayland,
    Headless,
}

impl DisplayBackend {
    pub fn open(server: DisplayServer) -> Result<Self> {
        match server {
            DisplayServer::WaylandLayerShell => match WaylandBackend::init() {
                Ok(wl) => Ok(Self::Wayland(wl)),
                Err(err) => {
                    append_log(
                        "daemon.log",
                        "WARN",
                        &format!("Wayland layer-shell unavailable: {err}"),
                    );
                    Ok(Self::Headless)
                }
            },
            DisplayServer::X11 => match X11Backend::init() {
                Ok(x11) => Ok(Self::X11(x11)),
                Err(err) => {
                    append_log("daemon.log", "WARN", &format!("X11 init failed: {err}"));
                    Ok(Self::Headless)
                }
            },
            DisplayServer::GnomeWayland => Ok(Self::GnomeWayland),
            DisplayServer::Headless => Ok(Self::Headless),
        }
    }

    pub fn displays(&self) -> Vec<DisplayInfo> {
        match self {
            Self::Wayland(wl) => wl.displays(),
            Self::X11(x11) => x11.displays(),
            Self::GnomeWayland | Self::Headless => Vec::new(),
        }
    }

    pub fn targets(&self) -> Vec<SurfaceTarget> {
        match self {
            Self::Wayland(wl) => wl.targets(),
            Self::X11(x11) => x11.targets(),
            Self::GnomeWayland | Self::Headless => Vec::new(),
        }
    }

    pub fn take_removed_ids(&mut self) -> Vec<String> {
        match self {
            Self::Wayland(wl) => wl.take_removed_ids(),
            Self::X11(_) | Self::GnomeWayland | Self::Headless => Vec::new(),
        }
    }

    /// Destroy Wayland layer/wl surfaces only AFTER matching `wgpu::Surface`s are dropped.
    pub fn destroy_removed_surfaces(&mut self) {
        match self {
            Self::Wayland(wl) => wl.destroy_pending_surfaces(),
            Self::X11(_) | Self::GnomeWayland | Self::Headless => {}
        }
    }

    pub fn poll_events(&mut self) {
        match self {
            Self::Wayland(wl) => wl.poll(),
            Self::X11(_) | Self::GnomeWayland | Self::Headless => {}
        }
    }

    pub fn pointer_for(&self, info: &DisplayInfo) -> PointerState {
        match self {
            Self::X11(x11) => x11.query_pointer_for(info),
            Self::Wayland(_) | Self::GnomeWayland | Self::Headless => PointerState::default(),
        }
    }

    pub fn has_fullscreen_window(&self) -> bool {
        match self {
            Self::X11(x11) => x11.has_fullscreen_window(),
            Self::Wayland(_) => wayland_compositor_fullscreen(),
            Self::GnomeWayland | Self::Headless => false,
        }
    }
}

// Fullscreen check via hyprctl/swaymsg only when that compositor env var is set.
fn wayland_compositor_fullscreen() -> bool {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let Ok(out) = Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
        else {
            return false;
        };
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            return text.contains("\"fullscreen\": 2")
                || text.contains("\"fullscreen\":2")
                || text.contains("\"fullscreen\": true")
                || text.contains("\"fullscreen\":true");
        }
        return false;
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        let Ok(out) = Command::new("swaymsg").args(["-t", "get_tree"]).output() else {
            return false;
        };
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            return text.contains("\"fullscreen_mode\": 1")
                || text.contains("\"fullscreen_mode\":1");
        }
    }
    false
}

struct WaylandOutput {
    id: String,
    name: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: i32,
    wl_output: WlOutput,
    wl_surface: Option<WlSurface>,
    layer_surface: Option<ZwlrLayerSurfaceV1>,
}

struct WaylandState {
    compositor: Option<WlCompositor>,
    layer_shell: Option<ZwlrLayerShellV1>,
    outputs: Vec<WaylandOutput>,
    /// Queue removed/closed outputs so `wgpu::Surface` drops BEFORE `wl_surface::destroy()`.
    pending_destroy: Vec<WaylandOutput>,
    removed_ids: Vec<String>,
}

impl Dispatch<WlRegistry, ()> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::GlobalRemove { name } = event {
            // Defer destroying wl_surface/layer_surface until main loop drops its wgpu::Surface.
            if let Some(index) = state
                .outputs
                .iter()
                .position(|o| o.id == format!("wl-{name}"))
            {
                let removed = state.outputs.remove(index);
                state.removed_ids.push(removed.id.clone());
                state.pending_destroy.push(removed);
            }
            return;
        }
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor =
                        Some(registry.bind::<WlCompositor, _, _>(name, version.min(5), qh, ()));
                }
                "zwlr_layer_shell_v1" => {
                    state.layer_shell =
                        Some(registry.bind::<ZwlrLayerShellV1, _, _>(name, version.min(4), qh, ()));
                }
                "wl_output" => {
                    let output = registry.bind::<WlOutput, _, _>(name, version.min(4), qh, name);
                    let idx = state.outputs.len();
                    state.outputs.push(WaylandOutput {
                        id: format!("wl-{name}"),
                        name: format!("Display {}", idx + 1),
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                        scale: 1,
                        wl_output: output,
                        wl_surface: None,
                        layer_surface: None,
                    });
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlCompositor, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &WlCompositor,
        _: <WlCompositor as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrLayerShellV1, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &ZwlrLayerShellV1,
        _: <ZwlrLayerShellV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSurface, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &WlSurface,
        _: <WlSurface as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlOutput, u32> for WaylandState {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        global_name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = format!("wl-{global_name}");
        let Some(out) = state.outputs.iter_mut().find(|o| o.id == id) else {
            return;
        };
        match event {
            wl_output::Event::Geometry { x, y, .. } => {
                out.x = x;
                out.y = y;
            }
            wl_output::Event::Mode {
                width,
                height,
                flags,
                ..
            } => {
                let is_current = matches!(
                    flags,
                    wayland_client::WEnum::Value(f)
                        if f.contains(wl_output::Mode::Current)
                );
                if is_current && width > 0 && height > 0 {
                    out.width = width as u32;
                    out.height = height as u32;
                }
            }
            wl_output::Event::Scale { factor } => {
                out.scale = factor.max(1);
            }
            wl_output::Event::Name { name } => {
                if !name.is_empty() {
                    out.name = name;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, String> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        output_id: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                proxy.ack_configure(serial);
                if let Some(out) = state.outputs.iter_mut().find(|o| o.id == *output_id) {
                    if width > 0 && height > 0 {
                        out.width = width;
                        out.height = height;
                    }
                    if let Some(surf) = out.wl_surface.as_ref() {
                        surf.commit();
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                // Defer destroying handles until main loop drops matching wgpu::Surface.
                if let Some(index) = state.outputs.iter().position(|o| o.id == *output_id) {
                    let removed = state.outputs.remove(index);
                    state.removed_ids.push(removed.id.clone());
                    state.pending_destroy.push(removed);
                }
            }
            _ => {}
        }
    }
}

pub struct WaylandBackend {
    conn: Connection,
    queue: EventQueue<WaylandState>,
    state: WaylandState,
    last_roundtrip: Instant,
}

impl WaylandBackend {
    fn init() -> Result<Self> {
        let conn = Connection::connect_to_env().context("Connect to Wayland compositor")?;
        let display = conn.display();
        let mut queue = conn.new_event_queue::<WaylandState>();
        let qh = queue.handle();
        let _registry = display.get_registry(&qh, ());

        let mut state = WaylandState {
            compositor: None,
            layer_shell: None,
            outputs: Vec::new(),
            pending_destroy: Vec::new(),
            removed_ids: Vec::new(),
        };
        queue.roundtrip(&mut state)?;
        queue.roundtrip(&mut state)?;

        let compositor = state
            .compositor
            .clone()
            .context("Compositor missing wl_compositor")?;
        let layer_shell = state
            .layer_shell
            .clone()
            .context("Compositor does not support zwlr_layer_shell_v1")?;

        attach_missing_surfaces(&mut state, &compositor, &layer_shell, &qh);
        queue.roundtrip(&mut state)?;

        Ok(Self {
            conn,
            queue,
            state,
            last_roundtrip: Instant::now(),
        })
    }

    fn take_removed_ids(&mut self) -> Vec<String> {
        std::mem::take(&mut self.state.removed_ids)
    }

    fn destroy_pending_surfaces(&mut self) {
        for mut removed in self.state.pending_destroy.drain(..) {
            if let Some(layer) = removed.layer_surface.take() {
                layer.destroy();
            }
            if let Some(surface) = removed.wl_surface.take() {
                surface.destroy();
            }
        }
        let _ = self.conn.flush();
    }

    fn poll(&mut self) {
        let _ = self.queue.dispatch_pending(&mut self.state);
        let _ = self.conn.flush();
        // New events can only arrive through a socket read. A 2 Hz roundtrip keeps
        // hotplug/configure events flowing without fd plumbing in the render loop.
        if self.last_roundtrip.elapsed() >= Duration::from_millis(500) {
            self.last_roundtrip = Instant::now();
            let _ = self.queue.roundtrip(&mut self.state);
            if let (Some(compositor), Some(layer_shell)) = (
                self.state.compositor.clone(),
                self.state.layer_shell.clone(),
            ) {
                let qh = self.queue.handle();
                if attach_missing_surfaces(&mut self.state, &compositor, &layer_shell, &qh) {
                    let _ = self.queue.roundtrip(&mut self.state);
                }
            }
        }
    }

    fn displays(&self) -> Vec<DisplayInfo> {
        self.state
            .outputs
            .iter()
            .filter(|o| o.wl_surface.is_some())
            .enumerate()
            .map(|(i, o)| DisplayInfo {
                id: o.id.clone(),
                name: o.name.clone(),
                x: o.x,
                y: o.y,
                width: o.width,
                height: o.height,
                scale: o.scale as f32,
                primary: i == 0,
            })
            .collect()
    }

    fn targets(&self) -> Vec<SurfaceTarget> {
        let Some(display_ptr) = NonNull::new(self.conn.backend().display_ptr() as *mut c_void)
        else {
            return Vec::new();
        };
        let raw_display = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display_ptr));
        self.state
            .outputs
            .iter()
            .enumerate()
            .filter_map(|(i, o)| {
                let surf = o.wl_surface.as_ref()?;
                let surf_ptr = NonNull::new(surf.id().as_ptr() as *mut c_void)?;
                let raw_window = RawWindowHandle::Wayland(WaylandWindowHandle::new(surf_ptr));
                Some(SurfaceTarget {
                    info: DisplayInfo {
                        id: o.id.clone(),
                        name: o.name.clone(),
                        x: o.x,
                        y: o.y,
                        width: o.width,
                        height: o.height,
                        scale: o.scale as f32,
                        primary: i == 0,
                    },
                    raw_display,
                    raw_window,
                })
            })
            .collect()
    }
}

fn attach_missing_surfaces(
    state: &mut WaylandState,
    compositor: &WlCompositor,
    layer_shell: &ZwlrLayerShellV1,
    qh: &QueueHandle<WaylandState>,
) -> bool {
    let mut attached = false;
    for out in &mut state.outputs {
        if out.wl_surface.is_some() {
            continue;
        }
        let wl_surface = compositor.create_surface(qh, ());
        let layer_surface = layer_shell.get_layer_surface(
            &wl_surface,
            Some(&out.wl_output),
            Layer::Background,
            "m7wall".to_string(),
            qh,
            out.id.clone(),
        );
        layer_surface.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
        layer_surface.set_exclusive_zone(-1);
        layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer_surface.set_size(0, 0);
        wl_surface.commit();
        out.wl_surface = Some(wl_surface);
        out.layer_surface = Some(layer_surface);
        attached = true;
    }
    attached
}

struct X11Window {
    info: DisplayInfo,
    window: u32,
}

pub struct X11Backend {
    conn: XCBConnection,
    screen_num: usize,
    root: u32,
    windows: Vec<X11Window>,
    atom_active: u32,
    atom_wm_state: u32,
    atom_fullscreen: u32,
}

impl X11Backend {
    fn init() -> Result<Self> {
        let (conn, screen_num) = XCBConnection::connect(None).context("Connect to X11 server")?;
        let screen = conn
            .setup()
            .roots
            .get(screen_num)
            .context("No X11 screen available")?;
        let root = screen.root;
        let root_visual = screen.root_visual;

        let atom_wm_type = intern(&conn, b"_NET_WM_WINDOW_TYPE")?;
        let atom_desktop = intern(&conn, b"_NET_WM_WINDOW_TYPE_DESKTOP")?;
        let atom_wm_state = intern(&conn, b"_NET_WM_STATE")?;
        let atom_below = intern(&conn, b"_NET_WM_STATE_BELOW")?;
        let atom_sticky = intern(&conn, b"_NET_WM_STATE_STICKY")?;
        let atom_skip_taskbar = intern(&conn, b"_NET_WM_STATE_SKIP_TASKBAR")?;
        let atom_skip_pager = intern(&conn, b"_NET_WM_STATE_SKIP_PAGER")?;
        let atom_fullscreen = intern(&conn, b"_NET_WM_STATE_FULLSCREEN")?;
        let atom_active = intern(&conn, b"_NET_ACTIVE_WINDOW")?;

        let infos =
            enumerate_x11_displays(&conn, root, screen.width_in_pixels, screen.height_in_pixels);
        if infos.is_empty() {
            bail!("No X11 outputs detected");
        }

        let mut windows = Vec::new();
        for info in infos {
            let win = conn.generate_id()?;
            let create_aux = CreateWindowAux::new().background_pixel(0);
            conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                win,
                root,
                info.x as i16,
                info.y as i16,
                info.width.min(u16::MAX as u32) as u16,
                info.height.min(u16::MAX as u32) as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                root_visual,
                &create_aux,
            )?;
            conn.change_property32(
                PropMode::REPLACE,
                win,
                atom_wm_type,
                AtomEnum::ATOM,
                &[atom_desktop],
            )?;
            conn.change_property32(
                PropMode::REPLACE,
                win,
                atom_wm_state,
                AtomEnum::ATOM,
                &[atom_below, atom_sticky, atom_skip_taskbar, atom_skip_pager],
            )?;
            conn.map_window(win)?;
            conn.configure_window(
                win,
                &xproto::ConfigureWindowAux::new().stack_mode(xproto::StackMode::BELOW),
            )?;
            windows.push(X11Window { info, window: win });
        }
        conn.flush()?;

        Ok(Self {
            conn,
            screen_num,
            root,
            windows,
            atom_active,
            atom_wm_state,
            atom_fullscreen,
        })
    }

    fn displays(&self) -> Vec<DisplayInfo> {
        self.windows.iter().map(|w| w.info.clone()).collect()
    }

    fn targets(&self) -> Vec<SurfaceTarget> {
        let conn_ptr = NonNull::new(self.conn.get_raw_xcb_connection() as *mut c_void);
        let raw_display =
            RawDisplayHandle::Xcb(XcbDisplayHandle::new(conn_ptr, self.screen_num as i32));
        self.windows
            .iter()
            .filter_map(|w| {
                let id = NonZeroU32::new(w.window)?;
                let raw_window = RawWindowHandle::Xcb(XcbWindowHandle::new(id));
                Some(SurfaceTarget {
                    info: w.info.clone(),
                    raw_display,
                    raw_window,
                })
            })
            .collect()
    }

    fn query_pointer_for(&self, info: &DisplayInfo) -> PointerState {
        let Ok(cookie) = self.conn.query_pointer(self.root) else {
            return PointerState::default();
        };
        let Ok(reply) = cookie.reply() else {
            return PointerState::default();
        };
        let rx = reply.root_x as i32;
        let ry = reply.root_y as i32;
        let w = info.width.max(1) as i32;
        let h = info.height.max(1) as i32;
        let inside = rx >= info.x && ry >= info.y && rx < info.x + w && ry < info.y + h;
        if !inside {
            return PointerState::default();
        }
        let u = ((rx - info.x) as f32 / w as f32).clamp(0.0, 1.0);
        let v = (1.0 - (ry - info.y) as f32 / h as f32).clamp(0.0, 1.0);
        let left_down = reply.mask.contains(xproto::KeyButMask::BUTTON1);
        PointerState {
            u,
            v,
            pressed: if left_down { 1.0 } else { 0.0 },
            inside: 1.0,
        }
    }

    fn has_fullscreen_window(&self) -> bool {
        let Ok(cookie) =
            self.conn
                .get_property(false, self.root, self.atom_active, AtomEnum::WINDOW, 0, 1)
        else {
            return false;
        };
        let Ok(reply) = cookie.reply() else {
            return false;
        };
        let Some(active) = reply.value32().and_then(|mut it| it.next()) else {
            return false;
        };
        if active == 0 || self.windows.iter().any(|w| w.window == active) {
            return false;
        }
        let Ok(state_cookie) =
            self.conn
                .get_property(false, active, self.atom_wm_state, AtomEnum::ATOM, 0, 16)
        else {
            return false;
        };
        let Ok(state_reply) = state_cookie.reply() else {
            return false;
        };
        state_reply
            .value32()
            .is_some_and(|mut it| it.any(|atom| atom == self.atom_fullscreen))
    }
}

impl Drop for X11Backend {
    fn drop(&mut self) {
        for w in &self.windows {
            let _ = self.conn.destroy_window(w.window);
        }
        let _ = self.conn.flush();
    }
}

fn intern(conn: &XCBConnection, name: &[u8]) -> Result<u32> {
    let reply = conn.intern_atom(false, name)?.reply()?;
    Ok(reply.atom)
}

fn enumerate_x11_displays(
    conn: &XCBConnection,
    root: u32,
    fallback_w: u16,
    fallback_h: u16,
) -> Vec<DisplayInfo> {
    let mut out = Vec::new();
    if let Ok(res_cookie) = randr::get_screen_resources_current(conn, root)
        && let Ok(res) = res_cookie.reply()
    {
        let primary = randr::get_output_primary(conn, root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.output)
            .unwrap_or(0);
        for output in res.outputs {
            let Ok(info_cookie) = randr::get_output_info(conn, output, res.config_timestamp) else {
                continue;
            };
            let Ok(info) = info_cookie.reply() else {
                continue;
            };
            if info.crtc == 0 || info.connection != randr::Connection::CONNECTED {
                continue;
            }
            let Ok(crtc_cookie) = randr::get_crtc_info(conn, info.crtc, res.config_timestamp)
            else {
                continue;
            };
            let Ok(crtc) = crtc_cookie.reply() else {
                continue;
            };
            if crtc.width == 0 || crtc.height == 0 {
                continue;
            }
            let name = String::from_utf8_lossy(&info.name).into_owned();
            out.push(DisplayInfo {
                id: format!("x11-{output}"),
                name: if name.is_empty() {
                    format!("Display {}", out.len() + 1)
                } else {
                    name
                },
                x: crtc.x as i32,
                y: crtc.y as i32,
                width: crtc.width as u32,
                height: crtc.height as u32,
                scale: 1.0,
                primary: output == primary || out.is_empty(),
            });
        }
    }
    if out.is_empty() {
        out.push(DisplayInfo {
            id: "x11-primary".to_owned(),
            name: "Primary Display".to_owned(),
            x: 0,
            y: 0,
            width: fallback_w.max(1) as u32,
            height: fallback_h.max(1) as u32,
            scale: 1.0,
            primary: true,
        });
    }
    out
}
