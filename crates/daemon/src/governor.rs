// Steps FPS down under GPU pressure and tracks fullscreen, occlusion, and battery hold.

use std::{
    ffi::c_void,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{
                DWMSBT_AUTO, DWMSBT_NONE, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
                DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_HOSTBACKDROPBRUSH, DwmGetWindowAttribute,
            },
            Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFOEXW,
                MonitorFromRect, MonitorFromWindow,
            },
        },
        System::{
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::{
            Shell::{
                QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
                SHQueryUserNotificationState,
            },
            WindowsAndMessaging::{
                EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetForegroundWindow,
                GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
                IsWindowVisible, IsZoomed, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
            },
        },
    },
    core::{BOOL, PWSTR},
};

/// Allow overloaded GPUs to step down to 1/3 rate so weak PCs never stay pinned at 100%.
const FLOOR: f32 = 0.33;
/// Throttle Win32/DWM/power polling to avoid CPU spikes in tight message loops.
const HOLD_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// Ignore transient GPU/frame spikes right after exiting a fullscreen game.
const RESUME_GRACE: Duration = Duration::from_secs(4);
/// Consecutive stressed intervals required before stepping FPS down.
const STRESSED_STREAK_TO_DROP: u8 = 2;

pub struct Governor {
    /// Multiplier applied to the configured FPS; 1.0 is the full rate.
    scale: f32,
    #[allow(clippy::option_option)]
    last_adjust: Option<Instant>,
    last_hold_check: Option<Instant>,
    resume_grace_until: Option<Instant>,
    stressed_streak: u8,
    /// True while a fullscreen app is holding the wallpaper.
    pub fullscreen: bool,
    /// True while a maximized app window is holding the wallpaper.
    pub maximized: bool,
    /// True while battery state is holding the wallpaper.
    pub battery: bool,
    /// True while total 3D GPU load exceeded the user threshold.
    pub gpu_capped: bool,
}

impl Default for Governor {
    fn default() -> Self {
        Self::new()
    }
}

impl Governor {
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            last_adjust: Some(Instant::now()),
            last_hold_check: None,
            resume_grace_until: None,
            stressed_streak: 0,
            fullscreen: false,
            maximized: false,
            battery: false,
            gpu_capped: false,
        }
    }

    /// Multiply the configured FPS by this to get the current target.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Reset FPS throttling and arm a short grace window after exiting a
    /// fullscreen game or battery saver hold so teardown spikes never cause lag.
    pub fn on_resume(&mut self, now: Instant) {
        self.scale = 1.0;
        self.stressed_streak = 0;
        self.last_adjust = Some(now);
        self.resume_grace_until = Some(now + RESUME_GRACE);
    }

    // Adjust FPS scale based on 3D render GPU load and frame time.
    pub fn feed(&mut self, gpu_busy: Option<f64>, frame_cost: Duration, frame_period: Duration) {
        let now = Instant::now();
        self.feed_at(now, gpu_busy, frame_cost, frame_period);
    }

    fn feed_at(
        &mut self,
        now: Instant,
        gpu_busy: Option<f64>,
        frame_cost: Duration,
        frame_period: Duration,
    ) {
        if self.resume_grace_until.is_some_and(|until| now < until) {
            self.stressed_streak = 0;
            return;
        }
        let Some(last) = self.last_adjust else {
            self.last_adjust = Some(now);
            return;
        };
        if now.duration_since(last) < Duration::from_secs(2) {
            return;
        }
        // `gpu_busy` is strictly 3D/render utilization for this daemon (VideoDecode excluded).
        let critical = gpu_busy.is_some_and(|gpu| gpu > 80.0);
        let stressed =
            critical || gpu_busy.is_some_and(|gpu| gpu > 55.0) || frame_cost > frame_period * 2;
        let idle = gpu_busy.is_none_or(|gpu| gpu < 25.0) && frame_cost < frame_period;
        if stressed {
            self.stressed_streak = self.stressed_streak.saturating_add(1);
            let needed = if critical { 1 } else { STRESSED_STREAK_TO_DROP };
            if self.stressed_streak >= needed && self.scale > FLOOR {
                self.scale = (self.scale * 0.55).max(FLOOR);
                self.stressed_streak = 0;
                self.last_adjust = Some(now);
            }
        } else {
            self.stressed_streak = 0;
            if idle && self.scale < 1.0 && now.duration_since(last) >= Duration::from_secs(4) {
                self.scale = (self.scale * 2.0).min(1.0);
                self.last_adjust = Some(now);
            }
        }
    }

    /// Update and report the hold state (fullscreen / maximized / battery / GPU threshold).
    pub fn should_hold_ext(
        &mut self,
        pause_fullscreen: bool,
        pause_maximized: bool,
        pause_battery: bool,
        gpu_threshold: u8,
        gpu_load: Option<f64>,
    ) -> bool {
        let needs_poll = self
            .last_hold_check
            .is_none_or(|at| at.elapsed() >= HOLD_POLL_INTERVAL)
            || (!pause_fullscreen && self.fullscreen)
            || (!pause_maximized && self.maximized)
            || (!pause_battery && self.battery)
            || (gpu_threshold == 0 && self.gpu_capped);
        if needs_poll {
            let prev_fs = self.fullscreen;
            let prev_max = self.maximized;
            let prev_bat = self.battery;
            self.fullscreen = pause_fullscreen && fullscreen_app_running();
            self.maximized = pause_maximized && maximized_app_running();
            self.battery = pause_battery && battery_saver_on();
            self.gpu_capped =
                gpu_threshold >= 50 && gpu_load.is_some_and(|g| g >= f64::from(gpu_threshold));
            if self.fullscreen != prev_fs {
                kinetikwall_shared::append_log(
                    "daemon.log",
                    "INFO",
                    if self.fullscreen {
                        "Wallpaper paused: fullscreen app detected"
                    } else {
                        "Wallpaper resumed: fullscreen app exited"
                    },
                );
            }
            if self.maximized != prev_max {
                kinetikwall_shared::append_log(
                    "daemon.log",
                    "INFO",
                    if self.maximized {
                        "Wallpaper paused: maximized window detected"
                    } else {
                        "Wallpaper resumed: maximized window closed"
                    },
                );
            }
            if self.battery != prev_bat {
                kinetikwall_shared::append_log(
                    "daemon.log",
                    "INFO",
                    if self.battery {
                        "Wallpaper paused: battery saver enabled"
                    } else {
                        "Wallpaper resumed: battery saver disabled"
                    },
                );
            }
            self.last_hold_check = Some(Instant::now());
        }
        self.fullscreen || self.maximized || self.battery || self.gpu_capped
    }

    #[allow(dead_code)]
    pub fn should_hold(&mut self, pause_fullscreen: bool, pause_battery: bool) -> bool {
        self.should_hold_ext(pause_fullscreen, false, pause_battery, 0, None)
    }
}

fn maximized_app_running() -> bool {
    // SAFETY: Read-only Win32 foreground window state & class queries.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }
        if !IsZoomed(fg).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return false;
        }
        let mut buf = [0u16; 64];
        let len = GetClassNameW(fg, &mut buf) as usize;
        if len > 0 {
            let class = String::from_utf16_lossy(&buf[..len]);
            if matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return false;
            }
        }
        true
    }
}

pub fn primary_monitor_hz() -> u32 {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: Reads current primary monitor refresh rate cleanly.
    if unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool()
        && dm.dmDisplayFrequency >= 24
        && dm.dmDisplayFrequency <= 480
    {
        dm.dmDisplayFrequency
    } else {
        60
    }
}

// True when locked/away or a zoomed opaque window fully covers the monitor.
pub(crate) fn is_hwnd_occluded(wallpaper_hwnd: HWND) -> bool {
    // SAFETY: Read-only shell notification state and Win32 window queries.
    unsafe {
        if matches!(SHQueryUserNotificationState(), Ok(QUNS_NOT_PRESENT)) {
            return true;
        }
        let mut rect = RECT::default();
        if GetWindowRect(wallpaper_hwnd, &mut rect).is_err() {
            return false;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return true;
        }
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONULL);
        let target_rect = if !monitor.0.is_null() {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
                let mon = info.monitorInfo.rcMonitor;
                let single_monitor = rect.left >= mon.left
                    && rect.top >= mon.top
                    && rect.right <= mon.right
                    && rect.bottom <= mon.bottom;
                if single_monitor {
                    info.monitorInfo.rcWork
                } else {
                    rect
                }
            } else {
                rect
            }
        } else {
            rect
        };

        struct Search {
            wallpaper_hwnd: HWND,
            target: RECT,
            occluded: bool,
        }

        let mut search = Search {
            wallpaper_hwnd,
            target: target_rect,
            occluded: false,
        };

        unsafe extern "system" fn check_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: `lparam` points to stack-owned `Search` for the duration of `EnumWindows`.
            let search = unsafe { &mut *(lparam.0 as *mut Search) };
            if hwnd == search.wallpaper_hwnd || is_kinetik_window(hwnd) {
                return BOOL(1);
            }
            if is_desktop_shell_window(hwnd) {
                // Reached the desktop layer; anything below it cannot occlude the wallpaper.
                return BOOL(0);
            }
            // SAFETY: Read-only Win32 window visibility and style queries.
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    return BOOL(1);
                }
                if is_cloaked(hwnd) {
                    return BOOL(1);
                }
                let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let skip_ex = (WS_EX_LAYERED.0
                    | WS_EX_TRANSPARENT.0
                    | WS_EX_TOOLWINDOW.0
                    | WS_EX_NOACTIVATE.0
                    | WS_EX_NOREDIRECTIONBITMAP.0) as isize;
                if (ex_style & skip_ex) != 0 {
                    return BOOL(1);
                }
                if is_ignored_system_overlay(hwnd) || has_system_backdrop(hwnd) {
                    return BOOL(1);
                }
                let Some(win_rect) = extended_frame_bounds(hwnd) else {
                    return BOOL(1);
                };
                let covers_target = win_rect.left <= search.target.left
                    && win_rect.top <= search.target.top
                    && win_rect.right >= search.target.right
                    && win_rect.bottom >= search.target.bottom;
                if covers_target && IsZoomed(hwnd).as_bool() {
                    search.occluded = true;
                    return BOOL(0);
                }
            }
            BOOL(1)
        }

        let _ = EnumWindows(
            Some(check_window),
            LPARAM(&mut search as *mut Search as isize),
        );
        search.occluded
    }
}

fn is_desktop_shell_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    // SAFETY: `buf` is a writable stack buffer of length 64.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..len]);
    matches!(name.as_str(), "Progman" | "WorkerW")
}

fn is_ignored_system_overlay(hwnd: HWND) -> bool {
    let mut buf = [0u16; 128];
    // SAFETY: `buf` is a writable stack buffer of length 128.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..len]);
    matches!(
        name.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "Shell_InputSwitchTopLevelWindow"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "TaskListThumbnailWnd"
            | "Xaml_WindowedPopupClass"
            | "Windows.UI.Core.CoreWindow"
            | "ApplicationFrameWindow"
    )
}

fn is_kinetik_window(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: `pid` and `buf` are valid stack-allocated outputs for process inspection.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        if pid == GetCurrentProcessId() {
            return true;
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

fn has_system_backdrop(hwnd: HWND) -> bool {
    // SAFETY: Stack-local `u32` and `BOOL` buffers match DWM attribute sizes.
    unsafe {
        let mut backdrop = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&mut backdrop as *mut u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && backdrop != DWMSBT_AUTO.0 as u32
            && backdrop != DWMSBT_NONE.0 as u32
        {
            return true;
        }
        let mut host_backdrop = BOOL(0);
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_USE_HOSTBACKDROPBRUSH,
            (&mut host_backdrop as *mut BOOL).cast::<c_void>(),
            std::mem::size_of::<BOOL>() as u32,
        )
        .is_ok()
            && host_backdrop.as_bool()
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    // SAFETY: `cloaked` is a valid writable `u32`.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

fn extended_frame_bounds(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid writable `RECT`.
    unsafe {
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut RECT).cast::<c_void>(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            return Some(rect);
        }
        GetWindowRect(hwnd, &mut rect).ok()?;
    }
    Some(rect)
}

fn fullscreen_app_running() -> bool {
    // SAFETY: Read-only queries about shell state, foreground window, and its monitor.
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState()
            && matches!(state, QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
        {
            return true;
        }
        let foreground = GetForegroundWindow();
        if foreground.0.is_null()
            || !IsWindowVisible(foreground).as_bool()
            || IsIconic(foreground).as_bool()
            || is_kinetik_window(foreground)
        {
            return false;
        }
        if is_cloaked(foreground) || is_ignored_system_overlay(foreground) {
            return false;
        }
        let ex_style = GetWindowLongPtrW(foreground, GWL_EXSTYLE);
        let ignore_ex = (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) as isize;
        if (ex_style & ignore_ex) != 0 {
            return false;
        }
        let monitor = MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            return false;
        }
        let Some(rect) = extended_frame_bounds(foreground) else {
            return false;
        };
        let bounds = info.monitorInfo.rcMonitor;
        let covers = rect.left <= bounds.left
            && rect.top <= bounds.top
            && rect.right >= bounds.right
            && rect.bottom >= bounds.bottom;
        if !covers {
            return false;
        }
        // A borderless window covering the whole monitor (excluding desktop/shell/overlays)
        // is a fullscreen app or F11 video/game.
        let style = GetWindowLongPtrW(foreground, GWL_STYLE);
        (style & WS_CAPTION.0 as isize) != WS_CAPTION.0 as isize
    }
}

fn battery_saver_on() -> bool {
    // SAFETY: Fills a caller-owned status record.
    unsafe {
        let mut status = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut status).is_err() {
            return false;
        }
        // Only hold when Windows Battery/Energy Saver is actually active (SystemStatusFlag bit 0),
        // not merely whenever a laptop is unplugged from AC power.
        status.BatteryFlag != 255 && (status.SystemStatusFlag & 1) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_resets_scale_and_ignores_transient_spikes() {
        let mut gov = Governor::new();
        let t0 = Instant::now();
        gov.last_adjust = Some(t0);
        gov.scale = FLOOR;
        gov.on_resume(t0);
        assert_eq!(gov.scale(), 1.0);

        // Inside 4s grace window: heavy spike must NOT throttle FPS.
        gov.feed_at(
            t0 + Duration::from_secs(2),
            Some(95.0),
            Duration::from_millis(80),
            Duration::from_millis(16),
        );
        assert_eq!(gov.scale(), 1.0);

        // After grace window: requires 2 consecutive stressed windows to step down.
        let t1 = t0 + Duration::from_secs(5);
        gov.feed_at(
            t1,
            Some(80.0),
            Duration::from_millis(50),
            Duration::from_millis(16),
        );
        assert_eq!(gov.scale(), 1.0);
        gov.feed_at(
            t1 + Duration::from_secs(1),
            Some(80.0),
            Duration::from_millis(50),
            Duration::from_millis(16),
        );
        assert!((gov.scale() - 0.55).abs() < 0.01);

        // Critical >80% overload steps down quickly to FLOOR (0.33) and never below it.
        gov.feed_at(
            t1 + Duration::from_secs(4),
            Some(99.0),
            Duration::from_millis(90),
            Duration::from_millis(16),
        );
        assert!((gov.scale() - FLOOR).abs() < 0.01);
        gov.feed_at(
            t1 + Duration::from_secs(7),
            Some(99.0),
            Duration::from_millis(90),
            Duration::from_millis(16),
        );
        assert!((gov.scale() - FLOOR).abs() < 0.01);
    }
}
