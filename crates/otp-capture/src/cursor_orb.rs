//! Floating non-focus-stealing Cursor Orb (`WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST`).
//!
//! Pops up gracefully near the mouse cursor when a verification code or activation link arrives.
//! Styled dynamically using the host app's live `AppTheme` & `LayoutMetrics` tokens and rendered
//! with smooth 60fps easing, soft drop shadow, countdown progress ring, and click confirmation flash.

use std::sync::Arc;

/// RGB color passed from Flectar Mail's live Slint `AppTheme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl OrbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Live visual theme mirrored from Flectar Mail's design tokens so the orb always
/// matches the user's chosen look, light/dark mode, custom theme, and motion setting.
#[derive(Debug, Clone, Copy)]
pub struct OrbTheme {
    pub surface: OrbColor,
    pub border: OrbColor,
    pub accent: OrbColor,
    pub title: OrbColor,
    pub muted: OrbColor,
    pub dark: bool,
    pub corner_radius: f32,
    pub reduced_motion: bool,
}

impl Default for OrbTheme {
    fn default() -> Self {
        Self {
            surface: OrbColor::new(24, 25, 26),
            border: OrbColor::new(58, 59, 60),
            accent: OrbColor::new(9, 105, 218),
            title: OrbColor::new(243, 243, 242),
            muted: OrbColor::new(160, 162, 168),
            dark: true,
            corner_radius: 18.0,
            reduced_motion: false,
        }
    }
}

/// Content shown inside the Cursor Orb pill/bubble.
#[derive(Debug, Clone)]
pub struct OrbPayload {
    /// Main label (e.g., `"482910"`, `"••••••"`, or `"Verify Link"`).
    pub primary_text: String,
    /// Small subtitle (e.g., `"GitHub · Click to type"`).
    pub secondary_text: String,
    /// True for activation link pills (calm review cue).
    pub is_link: bool,
    /// Visible lifetime before smooth auto-dismiss.
    pub timeout_secs: u32,
    /// Live design tokens from the host app.
    pub theme: OrbTheme,
}

/// Shows the floating Cursor Orb near the current mouse cursor on a dedicated UI thread.
/// Left-clicking calls `on_click` without stealing focus from the active input field!
#[cfg(target_os = "windows")]
pub fn show(payload: OrbPayload, on_click: Arc<dyn Fn() + Send + Sync>) {
    win::spawn_orb(payload, on_click);
}

#[cfg(not(target_os = "windows"))]
pub fn show(_payload: OrbPayload, _on_click: Arc<dyn Fn() + Send + Sync>) {}

#[cfg(target_os = "windows")]
mod win {
    use super::{OrbColor, OrbPayload};
    use std::cell::RefCell;
    use std::f32::consts::{FRAC_PI_2, TAU};
    use std::ptr;
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX,
        DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_BOLD, FW_MEDIUM, GetDC,
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC,
        SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, IDC_HAND,
        KillTimer, LoadCursorW, PM_REMOVE, PeekMessageW, PostQuitMessage, RegisterClassW,
        SW_SHOWNOACTIVATE, SetTimer, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
        WM_DESTROY, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    const TIMER_ID: usize = 1;
    const FRAME_MS: u32 = 16;
    const PAD: i32 = 16; // Room for soft drop shadow.
    const PILL_W: i32 = 228;
    const PILL_H: i32 = 58;
    const WIN_W: i32 = PILL_W + PAD * 2;
    const WIN_H: i32 = PILL_H + PAD * 2;

    static CLASS_READY: OnceLock<bool> = OnceLock::new();

    struct OrbState {
        payload: OrbPayload,
        on_click: Arc<dyn Fn() + Send + Sync>,
        started: Instant,
        clicked_at: Option<Instant>,
        closing_at: Option<Instant>,
        hovered: bool,
        win_x: i32,
        win_y: i32,
        hwnd: HWND,
    }

    thread_local! {
        static ACTIVE_ORB: RefCell<Option<OrbState>> = const { RefCell::new(None) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn ensure_class() -> Vec<u16> {
        let name = wide("FlectarSmartCaptureOrb");
        CLASS_READY.get_or_init(|| unsafe {
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: GetModuleHandleW(ptr::null()),
                hIcon: ptr::null_mut(),
                hCursor: LoadCursorW(ptr::null_mut(), IDC_HAND),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: name.as_ptr(),
            };
            RegisterClassW(&wc) != 0
        });
        name
    }

    pub fn spawn_orb(payload: OrbPayload, on_click: Arc<dyn Fn() + Send + Sync>) {
        std::thread::Builder::new()
            .name("otp-cursor-orb".into())
            .spawn(move || unsafe {
                let class_name = ensure_class();
                let (win_x, win_y) = compute_cursor_pos();

                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    class_name.as_ptr(),
                    ptr::null(),
                    WS_POPUP,
                    win_x,
                    win_y,
                    WIN_W,
                    WIN_H,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    GetModuleHandleW(ptr::null()),
                    ptr::null(),
                );
                if hwnd.is_null() {
                    return;
                }

                let state = OrbState {
                    payload,
                    on_click,
                    started: Instant::now(),
                    clicked_at: None,
                    closing_at: None,
                    hovered: false,
                    win_x,
                    win_y,
                    hwnd,
                };
                render_frame(&state);
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                SetTimer(hwnd, TIMER_ID, FRAME_MS, None);
                ACTIVE_ORB.with(|slot| *slot.borrow_mut() = Some(state));

                let mut msg = std::mem::zeroed();
                loop {
                    let has_msg = PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE);
                    if has_msg != 0 {
                        if msg.message == 0x0012 {
                            // WM_QUIT
                            break;
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    } else {
                        std::thread::sleep(Duration::from_millis(8));
                    }
                }
                ACTIVE_ORB.with(|slot| *slot.borrow_mut() = None);
            })
            .ok();
    }

    unsafe fn compute_cursor_pos() -> (i32, i32) {
        let mut pt = POINT { x: 400, y: 300 };
        unsafe { GetCursorPos(&mut pt) };
        let mut x = pt.x + 18 - PAD;
        let mut y = pt.y + 18 - PAD;

        let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        if !monitor.is_null() {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1040,
                },
                dwFlags: 0,
            };
            if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
                let w = info.rcWork;
                if x + WIN_W > w.right {
                    x = pt.x - 18 - PILL_W - PAD;
                }
                if y + WIN_H > w.bottom {
                    y = pt.y - 18 - PILL_H - PAD;
                }
                x = x.clamp(w.left, (w.right - WIN_W).max(w.left));
                y = y.clamp(w.top, (w.bottom - WIN_H).max(w.top));
            }
        }
        (x, y)
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEMOVE => {
                ACTIVE_ORB.with(|slot| {
                    if let Some(state) = slot.borrow_mut().as_mut()
                        && !state.hovered
                    {
                        state.hovered = true;
                        unsafe { render_frame(state) };
                    }
                });
                0
            }
            WM_LBUTTONUP => {
                let callback = ACTIVE_ORB.with(|slot| {
                    let mut borrow = slot.borrow_mut();
                    let state = borrow.as_mut()?;
                    if state.clicked_at.is_some() {
                        return None;
                    }
                    state.clicked_at = Some(Instant::now());
                    state.closing_at = Some(Instant::now() + Duration::from_millis(240));
                    unsafe { render_frame(state) };
                    Some(Arc::clone(&state.on_click))
                });
                if let Some(cb) = callback {
                    std::thread::spawn(move || cb());
                }
                0
            }
            WM_RBUTTONUP => {
                ACTIVE_ORB.with(|slot| {
                    if let Some(state) = slot.borrow_mut().as_mut()
                        && state.closing_at.is_none()
                    {
                        state.closing_at = Some(Instant::now() + Duration::from_millis(120));
                    }
                });
                0
            }
            WM_TIMER => {
                let mut should_destroy = false;
                ACTIVE_ORB.with(|slot| {
                    if let Some(state) = slot.borrow_mut().as_mut() {
                        if unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE)) } < 0
                            && state.closing_at.is_none()
                        {
                            state.closing_at = Some(Instant::now() + Duration::from_millis(100));
                        }
                        let elapsed = state.started.elapsed().as_secs_f32();
                        let timeout = state.payload.timeout_secs.max(4) as f32;
                        if elapsed >= timeout && state.closing_at.is_none() {
                            state.closing_at = Some(Instant::now() + Duration::from_millis(160));
                        }
                        if let Some(close_at) = state.closing_at
                            && Instant::now() >= close_at
                        {
                            should_destroy = true;
                        } else {
                            unsafe { render_frame(state) };
                        }
                    }
                });
                if should_destroy {
                    unsafe {
                        KillTimer(hwnd, TIMER_ID);
                        DestroyWindow(hwnd);
                    }
                }
                0
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe fn render_frame(state: &OrbState) {
        let elapsed = state.started.elapsed().as_secs_f32();
        let timeout = state.payload.timeout_secs.max(4) as f32;
        let remaining_frac = (1.0 - elapsed / timeout).clamp(0.0, 1.0);

        // Smooth ease-out pop-in (respects Reduce Motion).
        let enter_t = (elapsed / 0.22).clamp(0.0, 1.0);
        let ease_out = 1.0 - (1.0 - enter_t).powi(3);
        let mut alpha_mul = ease_out;
        let mut scale = if state.payload.theme.reduced_motion {
            1.0
        } else {
            0.88 + 0.12 * ease_out
        };

        if let Some(close_at) = state.closing_at {
            let left = close_at
                .saturating_duration_since(Instant::now())
                .as_secs_f32();
            let fade = (left / 0.16).clamp(0.0, 1.0);
            alpha_mul *= fade;
            if !state.payload.theme.reduced_motion {
                scale *= 0.94 + 0.06 * fade;
            }
        }

        let theme = state.payload.theme;
        let is_done = state.clicked_at.is_some();
        let accent = if is_done {
            OrbColor::new(34, 160, 107) // Crisp green check confirmation.
        } else {
            theme.accent
        };

        // 32-bit premultiplied BGRA pixel buffer.
        let mut pixels = vec![0_u32; (WIN_W * WIN_H) as usize];
        let cx = WIN_W as f32 / 2.0;
        let cy = WIN_H as f32 / 2.0;
        let half_w = (PILL_W as f32 / 2.0) * scale;
        let half_h = (PILL_H as f32 / 2.0) * scale;
        let radius = half_h.min(theme.corner_radius.max(10.0) * 1.45);

        // Pass 1: Soft ambient drop shadow + rounded pill body + hover-lit border.
        for py in 0..WIN_H {
            for px in 0..WIN_W {
                let x = px as f32 + 0.5 - cx;
                let y = py as f32 + 0.5 - cy;
                let d_shadow = rounded_rect_sdf(x, y - 4.0, half_w, half_h, radius);
                let d_body = rounded_rect_sdf(x, y, half_w, half_h, radius);

                let mut out_a = 0.0_f32;
                let mut out_r = 0.0_f32;
                let mut out_g = 0.0_f32;
                let mut out_b = 0.0_f32;

                // Soft shadow underneath.
                if d_shadow > 0.0 && d_shadow < 15.0 {
                    let s_a =
                        (1.0 - d_shadow / 15.0).powi(2) * (if theme.dark { 0.45 } else { 0.22 });
                    out_a = s_a;
                }

                // Body fill + crisp 1.25px anti-aliased border.
                if d_body < 1.5 {
                    let cov = (1.0 - (d_body - 0.5).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                    let border_cov = if d_body > -1.4 {
                        ((d_body + 1.4) / 1.4).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let fill = theme.surface;
                    let border = if state.hovered || is_done {
                        accent
                    } else {
                        theme.border
                    };
                    let r = fill.r as f32 * (1.0 - border_cov) + border.r as f32 * border_cov;
                    let g = fill.g as f32 * (1.0 - border_cov) + border.g as f32 * border_cov;
                    let b = fill.b as f32 * (1.0 - border_cov) + border.b as f32 * border_cov;
                    let a = 0.97_f32 * cov;
                    let inv = 1.0 - a;
                    out_r = r * a + out_r * inv;
                    out_g = g * a + out_g * inv;
                    out_b = b * a + out_b * inv;
                    out_a = a + out_a * inv;
                }

                // Countdown progress ring around the left icon badge.
                let ring_cx = -half_w + 30.0 * scale;
                let ring_cy = 0.0;
                let ring_r = 16.5 * scale;
                let dx = x - ring_cx;
                let dy = y - ring_cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < ring_r + 2.0 {
                    // Subtle accent circle tint inside the badge.
                    let inner_cov = (ring_r - 2.2 - dist + 0.5).clamp(0.0, 1.0);
                    if inner_cov > 0.0 {
                        let a = (if is_done { 0.25 } else { 0.16 }) * inner_cov;
                        let inv = 1.0 - a;
                        out_r = accent.r as f32 * a + out_r * inv;
                        out_g = accent.g as f32 * a + out_g * inv;
                        out_b = accent.b as f32 * a + out_b * inv;
                        out_a = a + out_a * inv;
                    }
                    // Thin arc stroke representing remaining time.
                    let ring_stroke = (1.15 - (dist - ring_r).abs()).clamp(0.0, 1.0);
                    if ring_stroke > 0.0 {
                        let mut ang = dy.atan2(dx) + FRAC_PI_2;
                        if ang < 0.0 {
                            ang += TAU;
                        }
                        let arc_cov = if is_done || ang <= remaining_frac * TAU {
                            1.0
                        } else {
                            0.16
                        };
                        let a = ring_stroke * arc_cov * 0.95;
                        let inv = 1.0 - a;
                        out_r = accent.r as f32 * a + out_r * inv;
                        out_g = accent.g as f32 * a + out_g * inv;
                        out_b = accent.b as f32 * a + out_b * inv;
                        out_a = a + out_a * inv;
                    }
                }

                // Draw crisp checkmark or key glyph in center of badge.
                let px_i = (x - ring_cx) / scale;
                let py_i = (y - ring_cy) / scale;
                let glyph_cov = if is_done {
                    let s1 = segment_dist(px_i, py_i, -5.0, 0.2, -1.5, 4.0);
                    let s2 = segment_dist(px_i, py_i, -1.5, 4.0, 5.8, -4.0);
                    (1.4 - s1.min(s2)).clamp(0.0, 1.0)
                } else {
                    // Clean key icon (ring + stem + tooth).
                    let bow = ((px_i + 3.0).powi(2) + py_i.powi(2)).sqrt() - 3.6;
                    let bow_stroke = (1.2 - bow.abs()).clamp(0.0, 1.0);
                    let stem = segment_dist(px_i, py_i, 0.5, 0.0, 6.2, 0.0);
                    let tooth1 = segment_dist(px_i, py_i, 4.2, 0.0, 4.2, 2.8);
                    let tooth2 = segment_dist(px_i, py_i, 6.0, 0.0, 6.0, 2.2);
                    bow_stroke.max((1.15 - stem.min(tooth1).min(tooth2)).clamp(0.0, 1.0))
                };
                if glyph_cov > 0.0 {
                    let a = glyph_cov * 0.96;
                    let inv = 1.0 - a;
                    out_r = accent.r as f32 * a + out_r * inv;
                    out_g = accent.g as f32 * a + out_g * inv;
                    out_b = accent.b as f32 * a + out_b * inv;
                    out_a = a + out_a * inv;
                }

                // Finalize premultiplied BGRA with global fade.
                let fa = (out_a * alpha_mul).clamp(0.0, 1.0);
                let fr = (out_r * alpha_mul).clamp(0.0, 255.0) as u32;
                let fg = (out_g * alpha_mul).clamp(0.0, 255.0) as u32;
                let fb = (out_b * alpha_mul).clamp(0.0, 255.0) as u32;
                let a8 = (fa * 255.0) as u32;
                pixels[(py * WIN_W + px) as usize] = (a8 << 24) | (fr << 16) | (fg << 8) | fb;
            }
        }

        // Pass 2: Composite crisp GDI text (primary code + secondary label) via alpha mask.
        let primary = if is_done {
            "✓ Done"
        } else {
            &state.payload.primary_text
        };
        let secondary = if is_done {
            "Injected cleanly"
        } else {
            &state.payload.secondary_text
        };
        let text_left = PAD + 56;
        let text_right = WIN_W - PAD - 12;
        unsafe {
            blend_text_line(
                &mut pixels,
                primary,
                text_left,
                PAD + 10,
                text_right,
                PAD + 34,
                19,
                FW_BOLD as i32,
                theme.title,
                alpha_mul,
            );
            blend_text_line(
                &mut pixels,
                secondary,
                text_left,
                PAD + 33,
                text_right,
                PAD + 51,
                12,
                FW_MEDIUM as i32,
                theme.muted,
                alpha_mul,
            );
        }

        // Upload to UpdateLayeredWindow.
        unsafe {
            let screen_dc = GetDC(ptr::null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: WIN_W,
                    biHeight: -WIN_H, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [Default::default(); 1],
            };
            let mut bits: *mut std::ffi::c_void = ptr::null_mut();
            let hbm = CreateDIBSection(
                screen_dc,
                &bi,
                DIB_RGB_COLORS,
                &mut bits,
                ptr::null_mut(),
                0,
            );
            if !hbm.is_null() && !bits.is_null() {
                ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
                let old = SelectObject(mem_dc, hbm);
                let dst = POINT {
                    x: state.win_x,
                    y: state.win_y,
                };
                let size = SIZE {
                    cx: WIN_W,
                    cy: WIN_H,
                };
                let src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    state.hwnd, screen_dc, &dst, &size, mem_dc, &src, 0, &blend, ULW_ALPHA,
                );
                SelectObject(mem_dc, old);
                DeleteObject(hbm);
            }
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn blend_text_line(
        dst: &mut [u32],
        text: &str,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        px_size: i32,
        weight: i32,
        color: OrbColor,
        alpha_mul: f32,
    ) {
        let w = (right - left).max(1);
        let h = (bottom - top).max(1);
        let screen_dc = unsafe { GetDC(ptr::null_mut()) };
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default(); 1],
        };
        let mut bits: *mut std::ffi::c_void = ptr::null_mut();
        let hbm = unsafe {
            CreateDIBSection(
                screen_dc,
                &bi,
                DIB_RGB_COLORS,
                &mut bits,
                ptr::null_mut(),
                0,
            )
        };
        if !hbm.is_null() && !bits.is_null() {
            let old_bm = unsafe { SelectObject(mem_dc, hbm) };
            let font_name = wide("Segoe UI");
            let font = unsafe {
                CreateFontW(
                    -px_size,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    4, // ANTIALIASED_QUALITY
                    0,
                    font_name.as_ptr(),
                )
            };
            let old_font = unsafe { SelectObject(mem_dc, font) };
            unsafe {
                SetBkMode(mem_dc, TRANSPARENT as i32);
                SetTextColor(mem_dc, COLORREF::from(0x00FF_FFFF_u32)); // white mask on black
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            let mut wide_text = wide(text);
            unsafe {
                DrawTextW(
                    mem_dc,
                    wide_text.as_mut_ptr(),
                    (wide_text.len() - 1) as i32,
                    &mut rect,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            let src = unsafe { std::slice::from_raw_parts(bits.cast::<u32>(), (w * h) as usize) };
            for y in 0..h {
                for x in 0..w {
                    let s = src[(y * w + x) as usize];
                    let lum = (((s >> 16) & 0xFF) + ((s >> 8) & 0xFF) + (s & 0xFF)) as f32
                        / (3.0 * 255.0);
                    let a = (lum * alpha_mul).clamp(0.0, 1.0);
                    if a <= 0.004 {
                        continue;
                    }
                    let dy = top + y;
                    let dx = left + x;
                    if !(0..WIN_W).contains(&dx) || !(0..WIN_H).contains(&dy) {
                        continue;
                    }
                    let idx = (dy * WIN_W + dx) as usize;
                    let d = dst[idx];
                    let da = ((d >> 24) & 0xFF) as f32 / 255.0;
                    let dr = ((d >> 16) & 0xFF) as f32;
                    let dg = ((d >> 8) & 0xFF) as f32;
                    let db = (d & 0xFF) as f32;
                    let inv = 1.0 - a;
                    let oa = (a + da * inv).clamp(0.0, 1.0);
                    let or = (color.r as f32 * a + dr * inv).clamp(0.0, 255.0) as u32;
                    let og = (color.g as f32 * a + dg * inv).clamp(0.0, 255.0) as u32;
                    let ob = (color.b as f32 * a + db * inv).clamp(0.0, 255.0) as u32;
                    dst[idx] = (((oa * 255.0) as u32) << 24) | (or << 16) | (og << 8) | ob;
                }
            }
            unsafe {
                SelectObject(mem_dc, old_font);
                DeleteObject(font);
                SelectObject(mem_dc, old_bm);
                DeleteObject(hbm);
            }
        }
        unsafe {
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
        }
    }

    fn rounded_rect_sdf(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
        let qx = px.abs() - (half_w - radius);
        let qy = py.abs() - (half_h - radius);
        let out_d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        let in_d = qx.max(qy).min(0.0);
        out_d + in_d - radius
    }

    fn segment_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
        let pax = px - ax;
        let pay = py - ay;
        let bax = bx - ax;
        let bay = by - ay;
        let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
        ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
    }
}
