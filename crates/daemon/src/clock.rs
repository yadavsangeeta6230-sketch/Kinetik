use std::{ffi::c_void, sync::Once};

use anyhow::{Result, bail};
use kinetikwall_shared::{ClockLayer, ClockPosition, ClockStyle, Config};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DT_CENTER,
            DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
            DrawTextW, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY,
            GetDC, HGDIOBJ, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, GW_HWNDPREV, GetWindow,
            HTTRANSPARENT, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, MA_NOACTIVATE, RegisterClassW,
            SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_MOUSEACTIVATE,
            WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::{PCWSTR, w},
};

use crate::shell::Bounds;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

unsafe extern "system" {
    fn GetLocalTime(lp_system_time: *mut WinSystemTime);
}

const CLOCK_CLASS: PCWSTR = w!("KinetikWallClockV2");
static REGISTER_CLASS: Once = Once::new();

unsafe extern "system" fn clock_wnd(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: Pass-through default handler for our click-through layered popup window.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Bulletproof native Windows 10/11 (incl. Build 26300) click-through desktop clock.
/// Uses a top-level `WS_POPUP` + `WS_EX_LAYERED` window owned directly by the daemon
/// thread — zero fragile cross-process `SetParent` / `WS_CHILD` clipping!
pub struct ClockOverlay {
    hwnd: HWND,
    bounds: Bounds,
    last_key: String,
    visible: bool,
    topmost: bool,
    last_error_logged: bool,
}

impl Drop for ClockOverlay {
    fn drop(&mut self) {
        // SAFETY: Owned top-level popup window destroyed on the daemon thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

impl ClockOverlay {
    pub fn new(bounds: Bounds) -> Result<Self> {
        let mut class_err: Option<windows::core::Error> = None;
        REGISTER_CLASS.call_once(|| {
            // SAFETY: Class name and wndproc remain valid for the process lifetime.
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
                    lpfnWndProc: Some(clock_wnd),
                    lpszClassName: CLOCK_CLASS,
                    ..Default::default()
                }) == 0
                {
                    let err = windows::core::Error::from_win32();
                    // Ignore ERROR_CLASS_ALREADY_EXISTS (1410).
                    if err.code().0 as u32 != 0x8007_0582 {
                        class_err = Some(err);
                    }
                }
            }
        });
        if let Some(err) = class_err {
            return Err(err.into());
        }
        // SAFETY: Top-level click-through, non-activating layered window owned by our process.
        let hwnd = unsafe {
            let module = GetModuleHandleW(None)?;
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                CLOCK_CLASS,
                w!("Kinetik Wall Clock"),
                WS_POPUP,
                bounds.x + 48,
                bounds.y + 42,
                320,
                140,
                None,
                None,
                Some(module.into()),
                None,
            )?
        };
        Ok(Self {
            hwnd,
            bounds,
            last_key: String::new(),
            visible: false,
            topmost: false,
            last_error_logged: false,
        })
    }

    pub fn hide(&mut self) {
        if self.visible {
            // SAFETY: Hides our own window when paused or fullscreen game is running.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.visible = false;
        }
    }

    /// Re-assert correct Z-order so Desktop clocks stay behind normal app windows
    /// and AlwaysOnTop clocks remain above everything (always 100% click-through).
    pub fn maintain_zorder(&mut self, config: &Config) {
        if !self.visible || !config.show_clock {
            return;
        }
        let want_top = config.clock_layer == ClockLayer::AlwaysOnTop;
        // SAFETY: Read-only style sync and non-activating Z-order placement on our HWND.
        unsafe {
            if want_top != self.topmost {
                self.topmost = want_top;
                let insert_after = if want_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(insert_after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            if !want_top {
                let insert_after = desktop_insert_after(self.hwnd);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(insert_after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn update(&mut self, config: &Config, held: bool) {
        if !config.show_clock || held {
            self.hide();
            return;
        }
        let mut st = WinSystemTime::default();
        // SAFETY: Valid stack pointer for Win32 GetLocalTime.
        unsafe { GetLocalTime(&mut st) };
        let sec_bucket = if config.clock_show_seconds {
            st.second
        } else {
            0
        };
        let key = format!(
            "{:04}-{:02}-{:02}-{:02}:{:02}:{:02}|{}|{}|{}|{:?}|{:?}|{:?}|{}|{:?}|{:.2}|{:.2}",
            st.year,
            st.month,
            st.day,
            st.hour,
            st.minute,
            sec_bucket,
            config.clock_24h,
            config.clock_show_date,
            config.clock_show_seconds,
            config.clock_position,
            config.clock_layer,
            config.clock_style,
            config.clock_accent_tint,
            config.accent,
            config.clock_scale,
            config.clock_opacity,
        );
        if key == self.last_key && self.visible {
            self.maintain_zorder(config);
            return;
        }
        self.last_key = key;

        let (time_text, date_text) = format_clock(
            &st,
            config.clock_24h,
            config.clock_show_date,
            config.clock_show_seconds,
        );
        let scale = config.clock_scale.clamp(0.5, 2.0);
        let opacity = config.clock_opacity.clamp(0.2, 1.0);
        let extra_w = if config.clock_show_seconds { 110.0 } else { 0.0 };
        let (base_w, base_h) = match config.clock_style {
            ClockStyle::GlassPill => (420.0 + extra_w, 152.0),
            ClockStyle::Minimal => (480.0 + extra_w, 168.0),
            ClockStyle::Editorial => (500.0 + extra_w, 148.0),
        };
        let box_w = (base_w * scale).round().clamp(220.0, self.bounds.width as f32) as i32;
        let box_h = (base_h * scale).round().clamp(88.0, self.bounds.height as f32) as i32;
        let pad_x = (44.0 * scale).round() as i32;
        let pad_y = (38.0 * scale).round() as i32;
        let taskbar_clear = 58;

        let (win_x, win_y, align) = match config.clock_position {
            ClockPosition::TopLeft => (self.bounds.x + pad_x, self.bounds.y + pad_y, DT_LEFT.0),
            ClockPosition::TopCenter => (
                self.bounds.x + (self.bounds.width as i32 - box_w) / 2,
                self.bounds.y + pad_y,
                DT_CENTER.0,
            ),
            ClockPosition::TopRight => (
                self.bounds.x + self.bounds.width as i32 - box_w - pad_x,
                self.bounds.y + pad_y,
                DT_RIGHT.0,
            ),
            ClockPosition::Center => (
                self.bounds.x + (self.bounds.width as i32 - box_w) / 2,
                self.bounds.y + (self.bounds.height as i32 - box_h) / 2,
                DT_CENTER.0,
            ),
            ClockPosition::BottomLeft => (
                self.bounds.x + pad_x,
                self.bounds.y + self.bounds.height as i32 - box_h - pad_y - taskbar_clear,
                DT_LEFT.0,
            ),
            ClockPosition::BottomRight => (
                self.bounds.x + self.bounds.width as i32 - box_w - pad_x,
                self.bounds.y + self.bounds.height as i32 - box_h - pad_y - taskbar_clear,
                DT_RIGHT.0,
            ),
        };

        let accent = if config.clock_accent_tint {
            config.accent.rgb()
        } else {
            [245, 240, 234]
        };

        match self.render_layered(
            win_x,
            win_y,
            box_w,
            box_h,
            scale,
            opacity,
            config.clock_style,
            config.clock_layer,
            accent,
            &time_text,
            date_text.as_deref(),
            align,
        ) {
            Ok(()) => {
                self.last_error_logged = false;
            }
            Err(error) => {
                if !self.last_error_logged {
                    self.last_error_logged = true;
                    kinetikwall_shared::append_log(
                        "daemon.log",
                        "ERROR",
                        &format!("Clock overlay render failed: {error:#}"),
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_layered(
        &mut self,
        screen_x: i32,
        screen_y: i32,
        w: i32,
        h: i32,
        scale: f32,
        opacity: f32,
        style: ClockStyle,
        layer: ClockLayer,
        accent: [u8; 3],
        time_text: &str,
        date_text: Option<&str>,
        align: u32,
    ) -> Result<()> {
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        let pixel_count = (w as usize) * (h as usize);
        let mut out_pixels = vec![0u32; pixel_count];

        // Layer 1: Anti-aliased translucent capsule background for GlassPill.
        if style == ClockStyle::GlassPill {
            let inset = (6.0 * scale).round();
            let radius = (22.0 * scale).min((h as f32 * 0.5) - inset);
            let cx = w as f32 * 0.5;
            let cy = h as f32 * 0.5;
            let half_w = cx - inset - radius;
            let half_h = cy - inset - radius;
            for py in 0..h {
                let dy = (py as f32 + 0.5 - cy).abs() - half_h;
                for px in 0..w {
                    let dx = (px as f32 + 0.5 - cx).abs() - half_w;
                    let qx = dx.max(0.0);
                    let qy = dy.max(0.0);
                    let dist = (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - radius;
                    if dist > 2.0 {
                        continue;
                    }
                    let fill_a = ((0.5 - dist).clamp(0.0, 1.0)) * 0.62 * opacity;
                    let rim = (1.0 - (dist + 0.5).abs()).clamp(0.0, 1.0) * 0.50 * opacity;
                    let total_a = (fill_a + rim * (1.0 - fill_a)).clamp(0.0, 1.0);
                    let r = 18.0 * fill_a + accent[0] as f32 * rim * (1.0 - fill_a);
                    let g = 14.0 * fill_a + accent[1] as f32 * rim * (1.0 - fill_a);
                    let b = 12.0 * fill_a + accent[2] as f32 * rim * (1.0 - fill_a);
                    let a_u = (total_a * 255.0).round() as u32;
                    let r_u = r.round().min(a_u as f32) as u32;
                    let g_u = g.round().min(a_u as f32) as u32;
                    let b_u = b.round().min(a_u as f32) as u32;
                    out_pixels[(py * w + px) as usize] = (a_u << 24) | (r_u << 16) | (g_u << 8) | b_u;
                }
            }
        }

        // SAFETY: All GDI objects created here are restored and deleted before returning.
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                bail!("CreateDIBSection returned null buffer");
            }
            let old_bmp = SelectObject(mem_dc, HGDIOBJ(dib.0));
            SetBkMode(mem_dc, TRANSPARENT);
            SetTextColor(mem_dc, COLORREF(0x00FF_FFFF));

            let slice = std::slice::from_raw_parts_mut(bits as *mut u32, pixel_count);
            slice.fill(0);

            let (time_pt, date_pt, weight) = match style {
                ClockStyle::GlassPill => (72.0 * scale, 18.0 * scale, 600),
                ClockStyle::Minimal => (88.0 * scale, 21.0 * scale, 600),
                ClockStyle::Editorial => (84.0 * scale, 19.0 * scale, 700),
            };
            let time_font = CreateFontW(
                -(time_pt.round() as i32),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                FONT_CHARSET(0),
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                FONT_QUALITY(4), // ANTIALIASED_QUALITY
                0,
                w!("Segoe UI"),
            );
            let date_font = CreateFontW(
                -(date_pt.round() as i32),
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                FONT_CHARSET(0),
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                FONT_QUALITY(4),
                0,
                w!("Segoe UI"),
            );

            let mut time_wide: Vec<u16> = time_text.encode_utf16().collect();
            let mut date_wide: Vec<u16> = date_text
                .map(|s| s.encode_utf16().collect())
                .unwrap_or_default();

            let pad = (if style == ClockStyle::GlassPill { 28.0 } else { 10.0 } * scale).round() as i32;
            let text_align = if style == ClockStyle::GlassPill {
                DT_CENTER.0
            } else {
                align
            };
            let flags = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                text_align | DT_SINGLELINE.0 | DT_NOPREFIX.0 | DT_VCENTER.0,
            );

            let old_font = SelectObject(mem_dc, HGDIOBJ(time_font.0));
            let split_y = if date_wide.is_empty() {
                h - pad / 2
            } else {
                (h as f32 * 0.66).round() as i32
            };

            let mut tr = RECT {
                left: pad,
                top: (8.0 * scale).round() as i32,
                right: w - pad,
                bottom: split_y,
            };
            DrawTextW(mem_dc, &mut time_wide, &mut tr, flags);
            if !date_wide.is_empty() {
                SelectObject(mem_dc, HGDIOBJ(date_font.0));
                let mut dr = RECT {
                    left: pad,
                    top: split_y - (4.0 * scale).round() as i32,
                    right: w - pad,
                    bottom: h - (10.0 * scale).round() as i32,
                };
                DrawTextW(mem_dc, &mut date_wide, &mut dr, flags);
            }

            // Copy white text luminance into a soft mask for crisp shadow + foreground blend.
            let mut text_mask = vec![0u8; pixel_count];
            for (i, px) in slice.iter().enumerate() {
                let b = (*px & 0xFF) as u8;
                let g = ((*px >> 8) & 0xFF) as u8;
                let r = ((*px >> 16) & 0xFF) as u8;
                text_mask[i] = r.max(g).max(b);
            }

            // Draw thin accent underline bar for Editorial style.
            let bar_y = split_y - (2.0 * scale).round() as i32;
            let bar_h = (2.5 * scale).round().max(2.0) as i32;
            let bar_x0 = pad + (6.0 * scale).round() as i32;
            let bar_x1 = w - pad - (6.0 * scale).round() as i32;

            // Composite soft multi-tap shadow + warm-white text onto `out_pixels`, then write to DIB.
            let sh_off_x = (2.0 * scale).round().max(1.0) as usize;
            let sh_off_y = (3.0 * scale).round().max(1.0) as usize;
            for py in 0..(h as usize) {
                for px in 0..(w as usize) {
                    let idx = py * (w as usize) + px;
                    let base = out_pixels[idx];
                    let ba = ((base >> 24) & 0xFF) as f32 / 255.0;
                    let br = ((base >> 16) & 0xFF) as f32;
                    let bg = ((base >> 8) & 0xFF) as f32;
                    let bb = (base & 0xFF) as f32;

                    let fg = text_mask[idx] as f32 / 255.0 * opacity;
                    let sh_src = if py >= sh_off_y && px >= sh_off_x {
                        text_mask[(py - sh_off_y) * (w as usize) + (px - sh_off_x)] as f32 / 255.0
                    } else {
                        0.0
                    };
                    let sa = sh_src * (if style == ClockStyle::GlassPill { 0.35 } else { 0.62 }) * opacity;

                    // Start with background (already premultiplied).
                    let mut a = ba;
                    let mut r = br;
                    let mut g = bg;
                    let mut b = bb;

                    // Blend shadow (black) behind text.
                    r *= 1.0 - sa;
                    g *= 1.0 - sa;
                    b *= 1.0 - sa;
                    a = sa + a * (1.0 - sa);

                    // Blend Editorial accent hairline between time & date.
                    if style == ClockStyle::Editorial
                        && !date_wide.is_empty()
                        && (py as i32) >= bar_y
                        && (py as i32) < bar_y + bar_h
                        && (px as i32) >= bar_x0
                        && (px as i32) < bar_x1
                    {
                        let la = 0.85 * opacity;
                        r = accent[0] as f32 * la + r * (1.0 - la);
                        g = accent[1] as f32 * la + g * (1.0 - la);
                        b = accent[2] as f32 * la + b * (1.0 - la);
                        a = la + a * (1.0 - la);
                    }

                    // Blend foreground text (warm ivory on top; faint accent tint on date row).
                    let is_date = !date_wide.is_empty() && (py as i32) >= split_y;
                    let (tr_c, tg_c, tb_c) = if is_date {
                        (
                            accent[0] as f32 * 0.45 + 245.0 * 0.55,
                            accent[1] as f32 * 0.45 + 240.0 * 0.55,
                            accent[2] as f32 * 0.45 + 232.0 * 0.55,
                        )
                    } else {
                        (252.0, 248.0, 242.0)
                    };
                    r = tr_c * fg + r * (1.0 - fg);
                    g = tg_c * fg + g * (1.0 - fg);
                    b = tb_c * fg + b * (1.0 - fg);
                    a = fg + a * (1.0 - fg);

                    let a_u = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
                    let r_u = r.round().clamp(0.0, a_u as f32) as u32;
                    let g_u = g.round().clamp(0.0, a_u as f32) as u32;
                    let b_u = b.round().clamp(0.0, a_u as f32) as u32;
                    slice[idx] = (a_u << 24) | (r_u << 16) | (g_u << 8) | b_u;
                }
            }

            let dst_pt = POINT {
                x: screen_x,
                y: screen_y,
            };
            let dst_size = SIZE { cx: w, cy: h };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ulw_res = UpdateLayeredWindow(
                self.hwnd,
                Some(screen_dc),
                Some(&dst_pt),
                Some(&dst_size),
                Some(mem_dc),
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );

            SelectObject(mem_dc, old_font);
            let _ = DeleteObject(HGDIOBJ(time_font.0));
            let _ = DeleteObject(HGDIOBJ(date_font.0));
            SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);

            ulw_res?;

            let want_top = layer == ClockLayer::AlwaysOnTop;
            self.topmost = want_top;
            let insert_after = if want_top {
                HWND_TOPMOST
            } else {
                desktop_insert_after(self.hwnd)
            };
            let _ = SetWindowPos(
                self.hwnd,
                Some(insert_after),
                screen_x,
                screen_y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            self.visible = true;
        }
        Ok(())
    }
}

/// On Windows 11 (incl. Build 26300), `HWND_BOTTOM` drops a top-level `WS_POPUP` window
/// *under* `Progman` so it disappears behind the wallpaper. Placing it immediately above
/// `Progman` (below the lowest normal app window above `Progman`) keeps it always visible
/// on the desktop while staying behind open apps.
unsafe fn desktop_insert_after(self_hwnd: HWND) -> HWND {
    // SAFETY: Read-only Win32 Z-order lookup.
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), None)
            && !progman.0.is_null()
        {
            let mut above = GetWindow(progman, GW_HWNDPREV).unwrap_or_default();
            while above == self_hwnd && !above.0.is_null() {
                above = GetWindow(above, GW_HWNDPREV).unwrap_or_default();
            }
            if !above.0.is_null() {
                return above;
            }
        }
        HWND_TOP
    }
}

fn format_clock(
    st: &WinSystemTime,
    h24: bool,
    show_date: bool,
    show_seconds: bool,
) -> (String, Option<String>) {
    let time = if h24 {
        if show_seconds {
            format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
        } else {
            format!("{:02}:{:02}", st.hour, st.minute)
        }
    } else {
        let h = match st.hour % 12 {
            0 => 12,
            n => n,
        };
        let suffix = if st.hour < 12 { "AM" } else { "PM" };
        if show_seconds {
            format!("{h}:{:02}:{:02} {suffix}", st.minute, st.second)
        } else {
            format!("{h}:{:02} {suffix}", st.minute)
        }
    };
    let date = if show_date {
        let weekday = match st.day_of_week {
            0 => "SUNDAY",
            1 => "MONDAY",
            2 => "TUESDAY",
            3 => "WEDNESDAY",
            4 => "THURSDAY",
            5 => "FRIDAY",
            _ => "SATURDAY",
        };
        let month = match st.month {
            1 => "JAN",
            2 => "FEB",
            3 => "MAR",
            4 => "APR",
            5 => "MAY",
            6 => "JUN",
            7 => "JUL",
            8 => "AUG",
            9 => "SEP",
            10 => "OCT",
            11 => "NOV",
            _ => "DEC",
        };
        Some(format!("{weekday}  ·  {month} {}", st.day))
    } else {
        None
    };
    (time, date)
}
