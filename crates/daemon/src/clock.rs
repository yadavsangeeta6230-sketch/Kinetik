use std::{ffi::c_void, sync::Once};

use anyhow::{Result, bail};
use kinetikwall_shared::{ClockPosition, Config};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS,
            DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DeleteDC, DeleteObject,
            DrawTextW, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY,
            GetDC, HGDIOBJ, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, HWND_TOP,
            RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetParent,
            SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WS_CHILD,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_CLIPSIBLINGS,
        },
    },
    core::{PCWSTR, w},
};

use crate::shell::{Bounds, DesktopSlot};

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

const CLOCK_CLASS: PCWSTR = w!("KinetikWallClock");
static REGISTER_CLASS: Once = Once::new();

unsafe extern "system" fn clock_wnd(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Pass-through default handler for our click-through layered window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub struct ClockOverlay {
    hwnd: HWND,
    bounds: Bounds,
    last_key: String,
    visible: bool,
}

impl Drop for ClockOverlay {
    fn drop(&mut self) {
        // SAFETY: Owned child window destroyed on the daemon thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

impl ClockOverlay {
    pub fn new(host: HWND, slot: DesktopSlot, bounds: Bounds) -> Result<Self> {
        let mut class_err = None;
        REGISTER_CLASS.call_once(|| {
            // SAFETY: Class name and proc remain valid for process lifetime.
            unsafe {
                let module = match GetModuleHandleW(None) {
                    Ok(m) => m,
                    Err(e) => {
                        class_err = Some(e);
                        return;
                    }
                };
                RegisterClassW(&WNDCLASSW {
                    hInstance: module.into(),
                    lpfnWndProc: Some(clock_wnd),
                    lpszClassName: CLOCK_CLASS,
                    ..Default::default()
                });
            }
        });
        if let Some(err) = class_err {
            return Err(err.into());
        }
        // SAFETY: Creates a click-through, non-activating layered window inside the desktop slot.
        let hwnd = unsafe {
            let module = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                CLOCK_CLASS,
                w!("KinetikWall clock"),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                bounds.width.max(1) as i32,
                bounds.height.max(1) as i32,
                Some(host),
                None,
                Some(module.into()),
                None,
            )?;
            let parent = slot.hwnd();
            let mut origin = POINT::default();
            if !ClientToScreen(parent, &mut origin).as_bool() {
                let _ = DestroyWindow(hwnd);
                bail!("Explorer desktop layer unavailable for clock overlay");
            }
            SetParent(hwnd, Some(parent))?;
            let x = bounds.x - origin.x;
            let y = bounds.y - origin.y;
            let insert_after = match slot {
                DesktopSlot::WorkerW(_) => HWND_TOP,
                DesktopSlot::Raised { .. } => {
                    FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None)
                        .unwrap_or(HWND_TOP)
                }
            };
            let _ = SetWindowPos(
                hwnd,
                Some(insert_after),
                x,
                y,
                bounds.width.max(1) as i32,
                bounds.height.max(1) as i32,
                SWP_NOACTIVATE,
            );
            hwnd
        };
        Ok(Self {
            hwnd,
            bounds,
            last_key: String::new(),
            visible: false,
        })
    }

    pub fn update(&mut self, slot: DesktopSlot, config: &Config) {
        if !config.show_clock {
            if self.visible {
                // SAFETY: Hides our own window when user disables clock.
                let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
                self.visible = false;
                self.last_key.clear();
            }
            return;
        }
        let mut st = WinSystemTime::default();
        // SAFETY: Valid stack pointer for Win32 GetLocalTime.
        unsafe { GetLocalTime(&mut st) };
        let key = format!(
            "{:04}-{:02}-{:02}-{:02}:{:02}|{}|{}|{:?}|{:.2}|{:.2}",
            st.year,
            st.month,
            st.day,
            st.hour,
            st.minute,
            config.clock_24h,
            config.clock_show_date,
            config.clock_position,
            config.clock_scale,
            config.clock_opacity,
        );
        if key == self.last_key && self.visible {
            return;
        }
        self.last_key = key;

        let (time_text, date_text) = format_clock(&st, config.clock_24h, config.clock_show_date);
        let scale = config.clock_scale.clamp(0.5, 2.0);
        let opacity = config.clock_opacity.clamp(0.2, 1.0);
        let box_w = (540.0 * scale).round().clamp(240.0, self.bounds.width as f32) as i32;
        let box_h = (190.0 * scale).round().clamp(96.0, self.bounds.height as f32) as i32;
        let pad_x = (48.0 * scale).round() as i32;
        let pad_y = (42.0 * scale).round() as i32;

        let (win_x, win_y, align) = match config.clock_position {
            ClockPosition::TopLeft => (self.bounds.x + pad_x, self.bounds.y + pad_y, DT_LEFT),
            ClockPosition::TopCenter => (
                self.bounds.x + (self.bounds.width as i32 - box_w) / 2,
                self.bounds.y + pad_y,
                DT_CENTER,
            ),
            ClockPosition::TopRight => (
                self.bounds.x + self.bounds.width as i32 - box_w - pad_x,
                self.bounds.y + pad_y,
                DT_RIGHT,
            ),
            ClockPosition::Center => (
                self.bounds.x + (self.bounds.width as i32 - box_w) / 2,
                self.bounds.y + (self.bounds.height as i32 - box_h) / 2,
                DT_CENTER,
            ),
            ClockPosition::BottomLeft => (
                self.bounds.x + pad_x,
                self.bounds.y + self.bounds.height as i32 - box_h - pad_y - 54,
                DT_LEFT,
            ),
            ClockPosition::BottomRight => (
                self.bounds.x + self.bounds.width as i32 - box_w - pad_x,
                self.bounds.y + self.bounds.height as i32 - box_h - pad_y - 54,
                DT_RIGHT,
            ),
        };

        let _ = self.render_layered(
            slot,
            win_x,
            win_y,
            box_w,
            box_h,
            scale,
            opacity,
            &time_text,
            date_text.as_deref(),
            align.0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_layered(
        &mut self,
        slot: DesktopSlot,
        screen_x: i32,
        screen_y: i32,
        w: i32,
        h: i32,
        scale: f32,
        opacity: f32,
        time_text: &str,
        date_text: Option<&str>,
        align: u32,
    ) -> Result<()> {
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        // SAFETY: All GDI objects created here are deleted before returning.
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
            let old_bmp = SelectObject(mem_dc, HGDIOBJ(dib.0));
            SetBkMode(mem_dc, TRANSPARENT);

            let pixel_count = (w as usize) * (h as usize);
            let slice = std::slice::from_raw_parts_mut(bits as *mut u32, pixel_count);
            slice.fill(0);

            // Render crisp white text onto black DIB for shadow mask first, then main text.
            let time_px = -(92.0 * scale).round() as i32;
            let date_px = -(24.0 * scale).round() as i32;
            let time_font = CreateFontW(
                time_px,
                0,
                0,
                0,
                600,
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
                date_px,
                0,
                0,
                0,
                400,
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

            let time_h = (104.0 * scale).round() as i32;
            let flags = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                align | DT_SINGLELINE.0 | DT_NOPREFIX.0,
            );

            // Pass 1: subtle drop shadow offset (+3, +4) encoded into luminance.
            let mut shadow_mask = vec![0u8; pixel_count];
            let old_font = SelectObject(mem_dc, HGDIOBJ(time_font.0));
            SetTextColor(mem_dc, COLORREF(0x00FF_FFFF));
            let mut tr_s = windows::Win32::Foundation::RECT {
                left: 6,
                top: 8,
                right: w - 2,
                bottom: time_h + 8,
            };
            DrawTextW(mem_dc, &mut time_wide, &mut tr_s, flags);
            if !date_wide.is_empty() {
                SelectObject(mem_dc, HGDIOBJ(date_font.0));
                let mut dr_s = windows::Win32::Foundation::RECT {
                    left: 6,
                    top: time_h + 8,
                    right: w - 2,
                    bottom: h,
                };
                DrawTextW(mem_dc, &mut date_wide, &mut dr_s, flags);
            }
            for (i, px) in slice.iter().enumerate() {
                shadow_mask[i] = (*px & 0xFF) as u8;
            }

            // Pass 2: crisp foreground text.
            slice.fill(0);
            SelectObject(mem_dc, HGDIOBJ(time_font.0));
            let mut tr = windows::Win32::Foundation::RECT {
                left: 4,
                top: 4,
                right: w - 4,
                bottom: time_h + 4,
            };
            DrawTextW(mem_dc, &mut time_wide, &mut tr, flags);
            if !date_wide.is_empty() {
                SelectObject(mem_dc, HGDIOBJ(date_font.0));
                let mut dr = windows::Win32::Foundation::RECT {
                    left: 4,
                    top: time_h + 4,
                    right: w - 4,
                    bottom: h,
                };
                DrawTextW(mem_dc, &mut date_wide, &mut dr, flags);
            }

            // Composite warm-white premultiplied ARGB text over soft black shadow.
            for (i, px) in slice.iter_mut().enumerate() {
                let fg_lum = ((*px >> 16) & 0xFF).max((*px >> 8) & 0xFF).max(*px & 0xFF) as f32 / 255.0;
                let sh_lum = shadow_mask[i] as f32 / 255.0 * 0.58;
                let fa = (fg_lum * opacity).clamp(0.0, 1.0);
                let sa = (sh_lum * opacity).clamp(0.0, 1.0);
                let out_a = (fa + sa * (1.0 - fa)).clamp(0.0, 1.0);
                let r = (255.0 * fa).round() as u32;
                let g = (250.0 * fa).round() as u32;
                let b = (242.0 * fa).round() as u32;
                let a = (out_a * 255.0).round() as u32;
                *px = (a << 24) | (r << 16) | (g << 8) | b;
            }

            let parent = slot.hwnd();
            let mut origin = POINT::default();
            let _ = ClientToScreen(parent, &mut origin);
            let dst_pt = POINT {
                x: screen_x - origin.x,
                y: screen_y - origin.y,
            };
            let dst_size = SIZE { cx: w, cy: h };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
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
            let insert_after = match slot {
                DesktopSlot::WorkerW(_) => HWND_TOP,
                DesktopSlot::Raised { .. } => {
                    FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None)
                        .unwrap_or(HWND_TOP)
                }
            };
            let _ = SetWindowPos(
                self.hwnd,
                Some(insert_after),
                dst_pt.x,
                dst_pt.y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            self.visible = true;

            SelectObject(mem_dc, old_font);
            let _ = DeleteObject(HGDIOBJ(time_font.0));
            let _ = DeleteObject(HGDIOBJ(date_font.0));
            SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
        Ok(())
    }
}

fn format_clock(st: &WinSystemTime, h24: bool, show_date: bool) -> (String, Option<String>) {
    let time = if h24 {
        format!("{:02}:{:02}", st.hour, st.minute)
    } else {
        let h = match st.hour % 12 {
            0 => 12,
            n => n,
        };
        let suffix = if st.hour < 12 { "AM" } else { "PM" };
        format!("{h}:{:02} {suffix}", st.minute)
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
        Some(format!("{weekday}, {month} {}", st.day))
    } else {
        None
    };
    (time, date)
}
