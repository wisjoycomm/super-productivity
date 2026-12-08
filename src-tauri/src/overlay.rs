use crate::runtime_state::RuntimeState;
use chrono::Utc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;

pub const HUD_WIDTH: usize = 332;
pub const HUD_HEIGHT: usize = 42;

pub fn format_timer_ms(ms: u64) -> String {
    let total_sec = ms / 1000;
    let h = total_sec / 3600;
    let m = (total_sec % 3600) / 60;
    let s = total_sec % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[inline]
pub fn blend_premultiplied(dst: &mut [u8], r: u8, g: u8, b: u8, a: u8) {
    if a == 0 {
        return;
    }
    let alpha = a as u32;
    let inv = 255 - alpha;
    let src_b = (b as u32 * alpha + 127) / 255;
    let src_g = (g as u32 * alpha + 127) / 255;
    let src_r = (r as u32 * alpha + 127) / 255;

    dst[0] = (src_b + (dst[0] as u32 * inv + 127) / 255).min(255) as u8;
    dst[1] = (src_g + (dst[1] as u32 * inv + 127) / 255).min(255) as u8;
    dst[2] = (src_r + (dst[2] as u32 * inv + 127) / 255).min(255) as u8;
    dst[3] = (alpha + (dst[3] as u32 * inv + 127) / 255).min(255) as u8;
}

pub fn draw_rounded_pill(
    buf: &mut [u8],
    w: usize,
    h: usize,
    radius: f32,
    fill: [u8; 4],
    border: [u8; 4],
) {
    let half_w = (w as f32) * 0.5;
    let half_h = (h as f32) * 0.5;
    let inner_x = (half_w - radius - 0.5).max(0.0);
    let inner_y = (half_h - radius - 0.5).max(0.0);

    for y in 0..h {
        let py = (y as f32 + 0.5 - half_h).abs();
        for x in 0..w {
            let px = (x as f32 + 0.5 - half_w).abs();
            let qx = (px - inner_x).max(0.0);
            let qy = (py - inner_y).max(0.0);
            let dist = (qx * qx + qy * qy).sqrt() - radius;

            let idx = (y * w + x) * 4;
            buf[idx..idx + 4].fill(0);

            // Outer anti-aliased edge
            let fill_cov = (0.5 - dist).clamp(0.0, 1.0);
            if fill_cov > 0.0 {
                let fa = (fill[3] as f32 * fill_cov).round() as u8;
                blend_premultiplied(&mut buf[idx..idx + 4], fill[0], fill[1], fill[2], fa);
            }

            // Crisp 1px border near dist in [-1.2, 0.2]
            let border_cov = (1.0 - (dist + 0.5).abs()).clamp(0.0, 1.0);
            if border_cov > 0.0 {
                let ba = (border[3] as f32 * border_cov).round() as u8;
                blend_premultiplied(&mut buf[idx..idx + 4], border[0], border[1], border[2], ba);
            }
        }
    }
}

pub fn draw_circle(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    color: [u8; 4],
) {
    let min_x = ((cx - r - 1.5).floor().max(0.0)) as usize;
    let max_x = ((cx + r + 1.5).ceil().min(w as f32)) as usize;
    let min_y = ((cy - r - 1.5).floor().max(0.0)) as usize;
    let max_y = ((cy + r + 1.5).ceil().min(h as f32)) as usize;

    for y in min_y..max_y {
        for x in min_x..max_x {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt() - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let idx = (y * w + x) * 4;
                let a = (color[3] as f32 * cov).round() as u8;
                blend_premultiplied(&mut buf[idx..idx + 4], color[0], color[1], color[2], a);
            }
        }
    }
}

#[derive(Clone)]
pub struct OverlayController {
    visible: Arc<AtomicBool>,
    click_through: Arc<AtomicBool>,
    hwnd: Arc<AtomicIsize>,
}

impl OverlayController {
    pub fn start(state: RuntimeState) -> Self {
        let controller = Self {
            visible: Arc::new(AtomicBool::new(false)),
            click_through: Arc::new(AtomicBool::new(true)),
            hwnd: Arc::new(AtomicIsize::new(0)),
        };

        #[cfg(windows)]
        {
            let ctl = controller.clone();
            std::thread::Builder::new()
                .name("sp-hud-overlay".to_string())
                .spawn(move || win32::run_overlay_thread(state, ctl))
                .ok();
        }
        #[cfg(not(windows))]
        {
            let _ = state;
        }

        controller
    }

    pub fn show(&self) {
        self.visible.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        win32::post_sync(&self.hwnd);
    }

    pub fn hide(&self) {
        self.visible.store(false, Ordering::SeqCst);
        #[cfg(windows)]
        win32::post_sync(&self.hwnd);
    }

    pub fn toggle(&self) {
        let prev = self.visible.load(Ordering::SeqCst);
        if prev {
            self.hide();
        } else {
            self.show();
        }
    }

    pub fn is_click_through(&self) -> bool {
        self.click_through.load(Ordering::SeqCst)
    }

    pub fn set_click_through(&self, locked: bool) {
        self.click_through.store(locked, Ordering::SeqCst);
        #[cfg(windows)]
        win32::post_sync(&self.hwnd);
    }

    pub fn refresh(&self) {
        #[cfg(windows)]
        win32::post_refresh(&self.hwnd);
    }
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
        GetDC, ReleaseDC, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER,
        ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
        CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_END_ELLIPSIS,
        DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_BOLD,
        FW_NORMAL, HBITMAP, HDC, HFONT, OUT_DEFAULT_PRECIS, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics,
        GetWindowLongPtrW, PostMessageW, RegisterClassExW, SendMessageW, SetTimer,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow,
        GWL_EXSTYLE, HTCAPTION, MSG, SM_CXSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_DESTROY,
        WM_LBUTTONDOWN, WM_NCLBUTTONDOWN, WM_TIMER, WM_USER, WNDCLASSEXW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    const WM_APP_REFRESH: u32 = WM_USER + 1;
    const WM_APP_SYNC: u32 = WM_USER + 2;
    const TIMER_ID: usize = 1;

    struct ThreadCtx {
        state: RuntimeState,
        ctl: OverlayController,
    }

    fn to_utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn post_refresh(hwnd_atomic: &AtomicIsize) {
        let raw = hwnd_atomic.load(Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                PostMessageW(raw as HWND, WM_APP_REFRESH, 0, 0);
            }
        }
    }

    pub fn post_sync(hwnd_atomic: &AtomicIsize) {
        let raw = hwnd_atomic.load(Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                PostMessageW(raw as HWND, WM_APP_SYNC, 0, 0);
            }
        }
    }

    pub fn run_overlay_thread(state: RuntimeState, ctl: OverlayController) {
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_name = to_utf16("SuperProductivityLiteHudOverlay");

            let mut wc: WNDCLASSEXW = zeroed();
            wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
            wc.lpfnWndProc = Some(wnd_proc);
            wc.hInstance = hinst;
            wc.lpszClassName = class_name.as_ptr();
            RegisterClassExW(&wc);

            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let x = (screen_w - HUD_WIDTH as i32 - 20).max(20);
            let y = 16;

            let boxed = Box::new(ThreadCtx {
                state,
                ctl: ctl.clone(),
            });
            let ctx_ptr = Box::into_raw(boxed);

            let title = to_utf16("Super Productivity HUD");
            let ex_style = WS_EX_LAYERED
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_TRANSPARENT;

            let hwnd = CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                x,
                y,
                HUD_WIDTH as i32,
                HUD_HEIGHT as i32,
                null_mut(),
                null_mut(),
                hinst,
                ctx_ptr as *const c_void,
            );

            if hwnd.is_null() {
                drop(Box::from_raw(ctx_ptr));
                return;
            }

            ctl.hwnd.store(hwnd as isize, Ordering::SeqCst);
            SetTimer(hwnd, TIMER_ID, 1000, None);
            sync_window_state(hwnd, &ctl);
            render_hud(hwnd, &(*ctx_ptr).state);

            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            ctl.hwnd.store(0, Ordering::SeqCst);
            drop(Box::from_raw(ctx_ptr));
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        const GWLP_USERDATA: i32 = -21;

        match msg {
            windows_sys::Win32::UI::WindowsAndMessaging::WM_CREATE => {
                let cs = &*(lparam
                    as *const windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
                0
            }
            WM_TIMER | WM_APP_REFRESH => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ThreadCtx;
                if !ptr.is_null() && (*ptr).ctl.visible.load(Ordering::SeqCst) {
                    render_hud(hwnd, &(*ptr).state);
                }
                0
            }
            WM_APP_SYNC => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ThreadCtx;
                if !ptr.is_null() {
                    sync_window_state(hwnd, &(*ptr).ctl);
                    if (*ptr).ctl.visible.load(Ordering::SeqCst) {
                        render_hud(hwnd, &(*ptr).state);
                    }
                }
                0
            }
            WM_LBUTTONDOWN => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ThreadCtx;
                if !ptr.is_null() && !(*ptr).ctl.click_through.load(Ordering::SeqCst) {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
                }
                0
            }
            WM_DESTROY => 0,
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn sync_window_state(hwnd: HWND, ctl: &OverlayController) {
        let locked = ctl.click_through.load(Ordering::SeqCst);
        let cur_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let next_style = if locked {
            cur_style | WS_EX_TRANSPARENT
        } else {
            cur_style & !WS_EX_TRANSPARENT
        };
        if next_style != cur_style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_style as isize);
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }

        if ctl.visible.load(Ordering::SeqCst) {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            ShowWindow(hwnd, SW_HIDE);
        }
    }

    unsafe fn create_dib_32(
        hdc: HDC,
        w: usize,
        h: usize,
    ) -> Option<(HBITMAP, *mut u8)> {
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w as i32;
        bmi.bmiHeader.biHeight = -(h as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if hbm.is_null() || bits.is_null() {
            return None;
        }
        Some((hbm, bits as *mut u8))
    }

    unsafe fn draw_text_overlay(
        mem_dc: HDC,
        dst_buf: &mut [u8],
        text: &str,
        font: HFONT,
        rect: RECT,
        flags: u32,
        color: [u8; 3],
    ) {
        let Some((scratch_bm, scratch_ptr)) = create_dib_32(mem_dc, HUD_WIDTH, HUD_HEIGHT) else {
            return;
        };
        let scratch_slice =
            std::slice::from_raw_parts_mut(scratch_ptr, HUD_WIDTH * HUD_HEIGHT * 4);
        scratch_slice.fill(0);

        let old_bm = SelectObject(mem_dc, scratch_bm);
        let old_font = SelectObject(mem_dc, font);
        SetBkMode(mem_dc, TRANSPARENT as i32);
        SetTextColor(mem_dc, 0x00FF_FFFF);

        let mut wtext: Vec<u16> = text.encode_utf16().collect();
        let mut rc = rect;
        DrawTextW(mem_dc, wtext.as_mut_ptr(), wtext.len() as i32, &mut rc, flags);

        for i in 0..(HUD_WIDTH * HUD_HEIGHT) {
            let idx = i * 4;
            let cov = scratch_slice[idx].max(scratch_slice[idx + 1]).max(scratch_slice[idx + 2]);
            if cov > 0 {
                blend_premultiplied(
                    &mut dst_buf[idx..idx + 4],
                    color[0],
                    color[1],
                    color[2],
                    cov,
                );
            }
        }

        SelectObject(mem_dc, old_font);
        SelectObject(mem_dc, old_bm);
        DeleteObject(scratch_bm);
    }

    unsafe fn render_hud(hwnd: HWND, state: &RuntimeState) {
        let summary = state.summary();
        let now_ms = Utc::now().timestamp_millis();
        let elapsed_ms = if summary.is_tracking {
            let delta = summary
                .snapshot_at_ms
                .map(|ts| (now_ms - ts).max(0) as u64)
                .unwrap_or(0);
            summary.current_task_time_spent_ms + delta
        } else {
            summary.current_task_time_spent_ms
        };

        let title_text = if summary.is_tracking {
            summary
                .current_task_title
                .unwrap_or_else(|| "Tracking...".to_string())
        } else if summary.is_focus_active {
            "Focus Mode Active".to_string()
        } else {
            "Super Productivity — Idle".to_string()
        };
        let timer_text = format_timer_ms(elapsed_ms);

        let screen_dc = GetDC(null_mut());
        let mem_dc = CreateCompatibleDC(screen_dc);

        let Some((hud_bm, hud_ptr)) = create_dib_32(screen_dc, HUD_WIDTH, HUD_HEIGHT) else {
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
            return;
        };

        let buf = std::slice::from_raw_parts_mut(hud_ptr, HUD_WIDTH * HUD_HEIGHT * 4);
        draw_rounded_pill(
            buf,
            HUD_WIDTH,
            HUD_HEIGHT,
            20.0,
            [16, 19, 27, 212],
            [110, 125, 155, 155],
        );

        let (glow_color, dot_color) = if summary.is_tracking {
            ([34, 197, 94, 70], [34, 197, 94, 255])
        } else if summary.is_focus_active {
            ([245, 158, 11, 70], [245, 158, 11, 255])
        } else {
            ([107, 114, 128, 30], [107, 114, 128, 220])
        };
        draw_circle(buf, HUD_WIDTH, HUD_HEIGHT, 20.0, 21.0, 7.5, glow_color);
        draw_circle(buf, HUD_WIDTH, HUD_HEIGHT, 20.0, 21.0, 4.2, dot_color);

        let segoe = to_utf16("Segoe UI");
        let consolas = to_utf16("Consolas");
        let title_font = CreateFontW(
            -14,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            segoe.as_ptr(),
        );
        let timer_font = CreateFontW(
            -15,
            0,
            0,
            0,
            FW_BOLD as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            consolas.as_ptr(),
        );

        draw_text_overlay(
            mem_dc,
            buf,
            &title_text,
            title_font,
            RECT {
                left: 34,
                top: 0,
                right: (HUD_WIDTH as i32) - 82,
                bottom: HUD_HEIGHT as i32,
            },
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            [243, 244, 246],
        );

        draw_text_overlay(
            mem_dc,
            buf,
            &timer_text,
            timer_font,
            RECT {
                left: (HUD_WIDTH as i32) - 80,
                top: 0,
                right: (HUD_WIDTH as i32) - 16,
                bottom: HUD_HEIGHT as i32,
            },
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            if summary.is_tracking {
                [147, 197, 253]
            } else {
                [156, 163, 175]
            },
        );

        DeleteObject(title_font);
        DeleteObject(timer_font);

        let old_bm = SelectObject(mem_dc, hud_bm);
        let sz = SIZE {
            cx: HUD_WIDTH as i32,
            cy: HUD_HEIGHT as i32,
        };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        UpdateLayeredWindow(
            hwnd,
            screen_dc,
            null(),
            &sz,
            mem_dc,
            &pt_src,
            0,
            &blend,
            ULW_ALPHA,
        );

        SelectObject(mem_dc, old_bm);
        DeleteObject(hud_bm);
        DeleteDC(mem_dc);
        ReleaseDC(null_mut(), screen_dc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_mm_ss_and_h_mm_ss() {
        assert_eq!(format_timer_ms(0), "00:00");
        assert_eq!(format_timer_ms(65_000), "01:05");
        assert_eq!(format_timer_ms(3_661_000), "1:01:01");
    }

    #[test]
    fn pill_has_transparent_corners_and_translucent_center() {
        let mut buf = vec![0u8; HUD_WIDTH * HUD_HEIGHT * 4];
        draw_rounded_pill(
            &mut buf,
            HUD_WIDTH,
            HUD_HEIGHT,
            20.0,
            [16, 19, 27, 212],
            [110, 125, 155, 155],
        );
        // Top-left corner (0,0) is outside rounded pill
        assert_eq!(buf[3], 0);
        // Center pixel has non-zero alpha
        let center_idx = ((HUD_HEIGHT / 2) * HUD_WIDTH + (HUD_WIDTH / 2)) * 4;
        assert!(buf[center_idx + 3] >= 200);
    }
}
