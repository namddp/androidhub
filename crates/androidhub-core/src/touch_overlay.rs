//! Click-through per-pixel alpha layered touch trail & ripple overlay for `AndroidHubPhoneFrame`.
//!
//! Matches QTV Hub's `ProfManagPhoneTouchOverlay` architecture & visual equations:
//! - Owned popup window (`WS_POPUP | WS_CLIPSIBLINGS`,
//!   `WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW`) locked cleanly over
//!   the phone display viewport so it NEVER steals focus, clicks, or our custom fingertip cursor.
//! - Renders directly into a 32-bit `PixelFormat32bppPARGB` (`0x000E200B`) DIB section via GDI+
//!   anti-aliasing (`SmoothingModeHighQuality`) and presents with `UpdateLayeredWindow` (`ULW_ALPHA`).
//! - Visual layers:
//!   1. Tapered frosted white swipe/drag comet trail (`0.16s` fade, interpolated along fast flicks).
//!   2. Expanding tap/touchdown ripple ring (`0.32s` cubic ease-out, `1.0R -> 1.8R`).
//!   3. Live finger contact frosted disc + dark contrast ring + bright inner ring (`0.09s` press-in,
//!      `0.23s` release fade-out).
//!   4. Animated curved thumb swipe trail on mouse-wheel flicks + dual-finger support for `Ctrl+Drag` pinch.
//! - Auto-hides (`SW_HIDE`) when idle -> 0% CPU overhead when not touching.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const TRAIL_LIFETIME_SEC: f64 = 0.16;
const RIPPLE_LIFETIME_SEC: f64 = 0.32;
const PRESS_SPRING_SEC: f64 = 0.09;
const RELEASE_FADE_SEC: f64 = 0.23;
const MAX_TRAIL_POINTS: usize = 160;
const MAX_RIPPLES: usize = 12;

#[derive(Clone, Copy)]
struct TrailPoint {
    slot: u8,
    x: f64,
    y: f64,
    at: Instant,
}

#[derive(Clone, Copy)]
struct RippleRing {
    x: f64,
    y: f64,
    at: Instant,
}

#[derive(Clone, Copy)]
struct FingerContact {
    active: bool,
    visible: bool,
    x: f64,
    y: f64,
    down_at: Instant,
    up_at: Option<Instant>,
}

impl Default for FingerContact {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            active: false,
            visible: false,
            x: 0.5,
            y: 0.5,
            down_at: now,
            up_at: None,
        }
    }
}

#[derive(Clone, Copy)]
struct WheelFlickAnim {
    start_at: Instant,
    dur_sec: f64,
    p0x: f64,
    p0y: f64,
    p1x: f64,
    p1y: f64,
    p2x: f64,
    p2y: f64,
    p3x: f64,
    p3y: f64,
    last_x: f64,
    last_y: f64,
}

struct OverlayState {
    fingers: [FingerContact; 2],
    trail: VecDeque<TrailPoint>,
    ripples: VecDeque<RippleRing>,
    wheel_anim: Option<WheelFlickAnim>,
    dirty: bool,
}

impl OverlayState {
    fn new() -> Self {
        Self {
            fingers: [FingerContact::default(), FingerContact::default()],
            trail: VecDeque::with_capacity(MAX_TRAIL_POINTS),
            ripples: VecDeque::with_capacity(MAX_RIPPLES),
            wheel_anim: None,
            dirty: false,
        }
    }

    fn push_trail_segment(&mut self, slot: u8, from_x: f64, from_y: f64, to_x: f64, to_y: f64, now: Instant) {
        let dx = to_x - from_x;
        let dy = to_y - from_y;
        let dist = (dx * dx + dy * dy).sqrt();
        // Interpolate dense samples along fast drags so fast swipes render a silky continuous comet trail.
        let steps = ((dist / 0.008).ceil() as usize).clamp(1, 20);
        for i in 1..=steps {
            let t = (i as f64) / (steps as f64);
            if self.trail.len() >= MAX_TRAIL_POINTS {
                self.trail.pop_front();
            }
            self.trail.push_back(TrailPoint {
                slot,
                x: from_x + dx * t,
                y: from_y + dy * t,
                at: now,
            });
        }
    }

    fn prune_and_step(&mut self, now: Instant) -> bool {
        // Advance animated mouse-wheel thumb flick if running
        if let Some(mut anim) = self.wheel_anim {
            let elapsed = now.saturating_duration_since(anim.start_at).as_secs_f64();
            let raw_t = (elapsed / anim.dur_sec).clamp(0.0, 1.0);
            let t = 0.28 * raw_t + 0.72 * (1.0 - (1.0 - raw_t) * (1.0 - raw_t));
            let u = 1.0 - t;
            let bx = u * u * u * anim.p0x
                + 3.0 * u * u * t * anim.p1x
                + 3.0 * u * t * t * anim.p2x
                + t * t * t * anim.p3x;
            let by = u * u * u * anim.p0y
                + 3.0 * u * u * t * anim.p1y
                + 3.0 * u * t * t * anim.p2y
                + t * t * t * anim.p3y;
            self.push_trail_segment(0, anim.last_x, anim.last_y, bx, by, now);
            anim.last_x = bx;
            anim.last_y = by;
            self.fingers[0].x = bx;
            self.fingers[0].y = by;
            if raw_t >= 1.0 {
                self.fingers[0].active = false;
                self.fingers[0].up_at = Some(now);
                self.wheel_anim = None;
            } else {
                self.wheel_anim = Some(anim);
            }
            self.dirty = true;
        }

        while let Some(front) = self.trail.front() {
            if now.saturating_duration_since(front.at).as_secs_f64() > TRAIL_LIFETIME_SEC {
                self.trail.pop_front();
            } else {
                break;
            }
        }
        while let Some(front) = self.ripples.front() {
            if now.saturating_duration_since(front.at).as_secs_f64() > RIPPLE_LIFETIME_SEC {
                self.ripples.pop_front();
            } else {
                break;
            }
        }
        for f in &mut self.fingers {
            if !f.active && f.visible {
                if let Some(up) = f.up_at {
                    if now.saturating_duration_since(up).as_secs_f64() > RELEASE_FADE_SEC {
                        f.visible = false;
                        f.up_at = None;
                    }
                }
            }
        }

        self.wheel_anim.is_some()
            || !self.trail.is_empty()
            || !self.ripples.is_empty()
            || self.fingers.iter().any(|f| f.visible)
    }
}

/// Thread-safe handle pushed into `ActiveFrameEntry` so `mouse_ll_proc` can drive the overlay in `<5µs`.
#[derive(Clone)]
pub struct TouchOverlayHandle {
    state: Arc<Mutex<OverlayState>>,
}

impl Default for TouchOverlayHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl TouchOverlayHandle {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(OverlayState::new())),
        }
    }

    pub fn on_down(&self, x_4095: i32, y_4095: i32, pinch: bool) {
        let Ok(mut st) = self.state.try_lock() else {
            return;
        };
        let now = Instant::now();
        let nx = (x_4095 as f64 / 4095.0).clamp(0.0, 1.0);
        let ny = (y_4095 as f64 / 4095.0).clamp(0.0, 1.0);
        st.wheel_anim = None;
        st.fingers[0] = FingerContact {
            active: true,
            visible: true,
            x: nx,
            y: ny,
            down_at: now,
            up_at: None,
        };
        if st.ripples.len() >= MAX_RIPPLES {
            st.ripples.pop_front();
        }
        st.ripples.push_back(RippleRing { x: nx, y: ny, at: now });
        if st.trail.len() >= MAX_TRAIL_POINTS {
            st.trail.pop_front();
        }
        st.trail.push_back(TrailPoint { slot: 0, x: nx, y: ny, at: now });

        if pinch {
            let mx = (1.0 - nx).clamp(0.0, 1.0);
            let my = (1.0 - ny).clamp(0.0, 1.0);
            st.fingers[1] = FingerContact {
                active: true,
                visible: true,
                x: mx,
                y: my,
                down_at: now,
                up_at: None,
            };
            if st.ripples.len() >= MAX_RIPPLES {
                st.ripples.pop_front();
            }
            st.ripples.push_back(RippleRing { x: mx, y: my, at: now });
            st.trail.push_back(TrailPoint { slot: 1, x: mx, y: my, at: now });
        }
        st.dirty = true;
    }

    pub fn on_move(&self, x_4095: i32, y_4095: i32, pinch: bool) {
        let Ok(mut st) = self.state.try_lock() else {
            return;
        };
        let now = Instant::now();
        let nx = (x_4095 as f64 / 4095.0).clamp(0.0, 1.0);
        let ny = (y_4095 as f64 / 4095.0).clamp(0.0, 1.0);
        let (px, py) = (st.fingers[0].x, st.fingers[0].y);
        st.push_trail_segment(0, px, py, nx, ny, now);
        st.fingers[0].x = nx;
        st.fingers[0].y = ny;
        st.fingers[0].active = true;
        st.fingers[0].visible = true;

        if pinch {
            let mx = (1.0 - nx).clamp(0.0, 1.0);
            let my = (1.0 - ny).clamp(0.0, 1.0);
            let (pmx, pmy) = (st.fingers[1].x, st.fingers[1].y);
            st.push_trail_segment(1, pmx, pmy, mx, my, now);
            st.fingers[1].x = mx;
            st.fingers[1].y = my;
            st.fingers[1].active = true;
            st.fingers[1].visible = true;
        }
        st.dirty = true;
    }

    pub fn on_up(&self, x_4095: i32, y_4095: i32) {
        let Ok(mut st) = self.state.try_lock() else {
            return;
        };
        let now = Instant::now();
        let nx = (x_4095 as f64 / 4095.0).clamp(0.0, 1.0);
        let ny = (y_4095 as f64 / 4095.0).clamp(0.0, 1.0);
        if st.fingers[0].active {
            let (px, py) = (st.fingers[0].x, st.fingers[0].y);
            st.push_trail_segment(0, px, py, nx, ny, now);
            st.fingers[0].x = nx;
            st.fingers[0].y = ny;
            st.fingers[0].active = false;
            st.fingers[0].up_at = Some(now);
        }
        if st.fingers[1].active {
            let mx = (1.0 - nx).clamp(0.0, 1.0);
            let my = (1.0 - ny).clamp(0.0, 1.0);
            let (pmx, pmy) = (st.fingers[1].x, st.fingers[1].y);
            st.push_trail_segment(1, pmx, pmy, mx, my, now);
            st.fingers[1].x = mx;
            st.fingers[1].y = my;
            st.fingers[1].active = false;
            st.fingers[1].up_at = Some(now);
        }
        st.dirty = true;
    }

    pub fn on_wheel_flick(&self, cx_4095: i32, cy_4095: i32, dy_4095: i32, dur_ms: i32) {
        let Ok(mut st) = self.state.try_lock() else {
            return;
        };
        let now = Instant::now();
        let y1 = (cy_4095 - dy_4095 / 2).clamp(420, 3680) as f64 / 4095.0;
        let y2 = ((cy_4095 - dy_4095 / 2).clamp(420, 3680) + dy_4095).clamp(280, 3820) as f64 / 4095.0;
        let x0 = cx_4095.clamp(500, 3600) as f64 / 4095.0;
        let arc_x = if dy_4095 < 0 { 0.022 } else { -0.022 };
        let dy = y2 - y1;

        st.fingers[0] = FingerContact {
            active: true,
            visible: true,
            x: x0,
            y: y1,
            down_at: now,
            up_at: None,
        };
        if st.ripples.len() >= MAX_RIPPLES {
            st.ripples.pop_front();
        }
        st.ripples.push_back(RippleRing { x: x0, y: y1, at: now });
        st.trail.push_back(TrailPoint { slot: 0, x: x0, y: y1, at: now });
        st.wheel_anim = Some(WheelFlickAnim {
            start_at: now,
            dur_sec: (dur_ms.clamp(80, 400) as f64) / 1000.0,
            p0x: x0,
            p0y: y1,
            p1x: (x0 + arc_x).clamp(0.05, 0.95),
            p1y: y1 + dy * 0.30,
            p2x: (x0 + arc_x * 0.6).clamp(0.05, 0.95),
            p2y: y1 + dy * 0.72,
            p3x: x0,
            p3y: y2,
            last_x: x0,
            last_y: y1,
        });
        st.dirty = true;
    }

    pub fn is_animating(&self) -> bool {
        self.state
            .try_lock()
            .map(|st| {
                st.dirty
                    || st.wheel_anim.is_some()
                    || !st.trail.is_empty()
                    || !st.ripples.is_empty()
                    || st.fingers.iter().any(|f| f.visible)
            })
            .unwrap_or(false)
    }
}

/// Computes QTV-style base touch radius (`max(min(w, h) * 0.065, 9.0)`) and stroke (`max(R * 0.09, 1.5)`).
pub fn compute_touch_metrics(w: i32, h: i32) -> (f64, f64) {
    let base_r = ((w.min(h) as f64) * 0.065).max(9.0);
    let stroke = (base_r * 0.09).max(1.5);
    (base_r, stroke)
}

#[cfg(windows)]
pub mod win_overlay {
    use super::*;
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
        ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPV5HEADER,
        BI_COMPRESSION, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IsIconic, IsWindow,
        IsWindowVisible, RegisterClassW, ShowWindow, UpdateLayeredWindow, SW_HIDE,
        SW_SHOWNOACTIVATE, ULW_ALPHA, WNDCLASSW, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
    };

    const PHONE_ASPECT: f64 = 1080.0 / 2400.0;
    const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E200B;

    #[repr(C)]
    struct GdiplusStartupInput {
        gdiplus_version: u32,
        debug_event_callback: *const c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    #[link(name = "gdiplus")]
    extern "system" {
        fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32;
        fn GdipCreateBitmapFromScan0(
            width: i32,
            height: i32,
            stride: i32,
            format: i32,
            scan0: *mut u8,
            bitmap: *mut *mut c_void,
        ) -> i32;
        fn GdipDisposeImage(image: *mut c_void) -> i32;
        fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> i32;
        fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
        fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
        fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
        fn GdipDeleteBrush(brush: *mut c_void) -> i32;
        fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32;
        fn GdipDeletePen(pen: *mut c_void) -> i32;
        fn GdipSetPenStartCap(pen: *mut c_void, cap: i32) -> i32;
        fn GdipSetPenEndCap(pen: *mut c_void, cap: i32) -> i32;
        fn GdipSetPenLineJoin(pen: *mut c_void, join: i32) -> i32;
        fn GdipFillEllipse(graphics: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
        fn GdipDrawEllipse(graphics: *mut c_void, pen: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
        fn GdipDrawLine(graphics: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    }

    fn ensure_gdiplus() {
        static INIT: OnceLock<()> = OnceLock::new();
        INIT.get_or_init(|| unsafe {
            let mut token: usize = 0;
            let input = GdiplusStartupInput {
                gdiplus_version: 1,
                debug_event_callback: std::ptr::null(),
                suppress_background_thread: 0,
                suppress_external_codecs: 0,
            };
            let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        });
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    /// Per-frame owned Win32 layered overlay renderer living on the `AndroidHubPhoneFrame` UI thread.
    pub struct TouchOverlayWindow {
        hwnd: Option<HWND>,
        handle: TouchOverlayHandle,
        shown: bool,
        mem_dc: Option<HDC>,
        dib_bmp: Option<HBITMAP>,
        dib_bits: *mut u8,
        dib_w: i32,
        dib_h: i32,
    }

    impl TouchOverlayWindow {
        pub fn create(owner_hwnd: HWND, handle: TouchOverlayHandle) -> Self {
            static REG: OnceLock<()> = OnceLock::new();
            let hwnd = unsafe {
                let Ok(hmod) = GetModuleHandleW(None) else {
                    return Self::empty(handle);
                };
                let hinst: HINSTANCE = hmod.into();
                let cls_w = to_wide("AndroidHubTouchOverlay");
                REG.get_or_init(|| {
                    let wc = WNDCLASSW {
                        lpfnWndProc: Some(overlay_wnd_proc),
                        hInstance: hinst,
                        lpszClassName: PCWSTR(cls_w.as_ptr()),
                        ..Default::default()
                    };
                    let _ = RegisterClassW(&wc);
                });
                let empty_w = to_wide("");
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
                    PCWSTR(cls_w.as_ptr()),
                    PCWSTR(empty_w.as_ptr()),
                    WS_POPUP | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    Some(owner_hwnd),
                    None,
                    Some(hinst),
                    None,
                )
                .ok()
            };
            Self {
                hwnd,
                handle,
                shown: false,
                mem_dc: None,
                dib_bmp: None,
                dib_bits: std::ptr::null_mut(),
                dib_w: 0,
                dib_h: 0,
            }
        }

        fn empty(handle: TouchOverlayHandle) -> Self {
            Self {
                hwnd: None,
                handle,
                shown: false,
                mem_dc: None,
                dib_bmp: None,
                dib_bits: std::ptr::null_mut(),
                dib_w: 0,
                dib_h: 0,
            }
        }

        unsafe fn ensure_dib(&mut self, w: i32, h: i32) -> bool {
            if w <= 4 || h <= 4 {
                return false;
            }
            if self.dib_w == w && self.dib_h == h && self.mem_dc.is_some() && !self.dib_bits.is_null() {
                return true;
            }
            self.free_dib();

            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let mut bi = BITMAPV5HEADER::default();
            bi.bV5Size = std::mem::size_of::<BITMAPV5HEADER>() as u32;
            bi.bV5Width = w;
            bi.bV5Height = -h;
            bi.bV5Planes = 1;
            bi.bV5BitCount = 32;
            bi.bV5Compression = BI_COMPRESSION(3); // BI_BITFIELDS
            bi.bV5RedMask = 0x00FF0000;
            bi.bV5GreenMask = 0x0000FF00;
            bi.bV5BlueMask = 0x000000FF;
            bi.bV5AlphaMask = 0xFF000000;

            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(
                Some(screen_dc),
                &bi as *const BITMAPV5HEADER as *const BITMAPINFO,
                DIB_RGB_COLORS,
                &mut bits,
                None,
                0,
            );
            let _ = ReleaseDC(None, screen_dc);
            let Ok(bmp) = bmp else {
                let _ = DeleteDC(mem_dc);
                return false;
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                let _ = DeleteDC(mem_dc);
                return false;
            }
            SelectObject(mem_dc, HGDIOBJ(bmp.0));
            self.mem_dc = Some(mem_dc);
            self.dib_bmp = Some(bmp);
            self.dib_bits = bits as *mut u8;
            self.dib_w = w;
            self.dib_h = h;
            true
        }

        unsafe fn free_dib(&mut self) {
            if let Some(bmp) = self.dib_bmp.take() {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            if let Some(dc) = self.mem_dc.take() {
                let _ = DeleteDC(dc);
            }
            self.dib_bits = std::ptr::null_mut();
            self.dib_w = 0;
            self.dib_h = 0;
        }

        pub unsafe fn hide(&mut self) {
            if self.shown {
                if let Some(ovl) = self.hwnd {
                    let _ = ShowWindow(ovl, SW_HIDE);
                }
                self.shown = false;
            }
        }

        pub unsafe fn destroy(&mut self) {
            self.hide();
            self.free_dib();
            if let Some(ovl) = self.hwnd.take() {
                if IsWindow(Some(ovl)).as_bool() {
                    let _ = DestroyWindow(ovl);
                }
            }
        }

        /// Steps animation & renders one premultiplied GDI+ frame if active; returns `true` while animating.
        pub unsafe fn tick_and_render(&mut self, owner_hwnd: HWND, sidebar_w: i32) -> bool {
            let Some(ovl_hwnd) = self.hwnd else {
                return false;
            };
            if !IsWindow(Some(owner_hwnd)).as_bool()
                || !IsWindowVisible(owner_hwnd).as_bool()
                || IsIconic(owner_hwnd).as_bool()
            {
                self.hide();
                return false;
            }

            let now = Instant::now();
            let (has_visuals, trail_snap, ripple_snap, fingers_snap) = {
                let Ok(mut st) = self.handle.state.try_lock() else {
                    return self.shown;
                };
                let active = st.prune_and_step(now);
                st.dirty = false;
                if !active {
                    (false, Vec::new(), Vec::new(), [FingerContact::default(); 2])
                } else {
                    (
                        true,
                        st.trail.iter().copied().collect(),
                        st.ripples.iter().copied().collect(),
                        st.fingers,
                    )
                }
            };

            if !has_visuals {
                self.hide();
                return false;
            }

            let mut rc = RECT::default();
            if GetClientRect(owner_hwnd, &mut rc).is_err() {
                return false;
            }
            let total_cw = (rc.right - rc.left).max(1);
            let screen_w = (total_cw - sidebar_w.max(0)).max(1);
            let ch = (rc.bottom - rc.top).max(1);
            if screen_w < 32 || ch < 32 {
                return false;
            }
            let mut tl = POINT { x: rc.left, y: rc.top };
            if !ClientToScreen(owner_hwnd, &mut tl).as_bool() {
                return false;
            }

            if !self.ensure_dib(screen_w, ch) {
                return false;
            }

            // Clear premultiplied ARGB buffer to 100% transparent
            let byte_len = (screen_w as usize) * (ch as usize) * 4;
            std::ptr::write_bytes(self.dib_bits, 0, byte_len);

            // Compute exact 9:20 video viewport inside screen_w x ch (matches phone_frame.rs mapping!)
            let cw_f = screen_w as f64;
            let ch_f = ch as f64;
            let (vx, vy, vw, vh) = if (cw_f / ch_f) > PHONE_ASPECT {
                let fit_w = ch_f * PHONE_ASPECT;
                ((cw_f - fit_w) * 0.5, 0.0, fit_w, ch_f)
            } else {
                let fit_h = cw_f / PHONE_ASPECT;
                (0.0, (ch_f - fit_h) * 0.5, cw_f, fit_h)
            };

            let (base_r, stroke) = compute_touch_metrics(vw.round() as i32, vh.round() as i32);

            ensure_gdiplus();
            let mut gdip_bmp: *mut c_void = std::ptr::null_mut();
            let mut gfx: *mut c_void = std::ptr::null_mut();
            let r_bmp = GdipCreateBitmapFromScan0(
                screen_w,
                ch,
                screen_w * 4,
                PIXEL_FORMAT_32BPP_PARGB,
                self.dib_bits,
                &mut gdip_bmp,
            );
            if r_bmp == 0 && !gdip_bmp.is_null() {
                if GdipGetImageGraphicsContext(gdip_bmp, &mut gfx) == 0 && !gfx.is_null() {
                    let _ = GdipSetSmoothingMode(gfx, 4 /* SmoothingModeHighQuality */);

                    // 1. Soft tapered swipe/drag trail (connected round-cap segments + QTV frosted beads)
                    for slot in 0..=1u8 {
                        let mut prev: Option<(f32, f32, f64)> = None;
                        for pt in trail_snap.iter().filter(|p| p.slot == slot) {
                            let age = now.saturating_duration_since(pt.at).as_secs_f64();
                            let life = (1.0 - age / TRAIL_LIFETIME_SEC).clamp(0.0, 1.0);
                            if life <= 0.01 {
                                prev = None;
                                continue;
                            }
                            let px = (vx + pt.x * vw) as f32;
                            let py = (vy + pt.y * vh) as f32;

                            // Smooth continuous tapered ribbon connecting consecutive points
                            if let Some((lx, ly, _)) = prev {
                                let d2 = (px - lx) * (px - lx) + (py - ly) * (py - ly);
                                if d2 >= 1.0 && d2 <= 28000.0 {
                                    let a = (life * 0.19 * 255.0).round().clamp(0.0, 255.0) as u32;
                                    let w = (base_r * (0.42 + 0.52 * life)) as f32;
                                    let mut pen: *mut c_void = std::ptr::null_mut();
                                    if GdipCreatePen1((a << 24) | 0x00FFFFFF, w, 2, &mut pen) == 0
                                        && !pen.is_null()
                                    {
                                        let _ = GdipSetPenStartCap(pen, 2 /* Round */);
                                        let _ = GdipSetPenEndCap(pen, 2 /* Round */);
                                        let _ = GdipSetPenLineJoin(pen, 2 /* Round */);
                                        let _ = GdipDrawLine(gfx, pen, lx, ly, px, py);
                                        let _ = GdipDeletePen(pen);
                                    }
                                }
                            }
                            prev = Some((px, py, life));
                        }
                    }

                    // QTV Hub frosted trail head beads along recent path
                    for pt in &trail_snap {
                        let age = now.saturating_duration_since(pt.at).as_secs_f64();
                        let life = (1.0 - age / TRAIL_LIFETIME_SEC).clamp(0.0, 1.0);
                        if life <= 0.02 {
                            continue;
                        }
                        let a = (life * 0.14 * 255.0).round().clamp(0.0, 255.0) as u32;
                        let r = (base_r * (0.35 + 0.35 * life)) as f32;
                        let px = (vx + pt.x * vw) as f32;
                        let py = (vy + pt.y * vh) as f32;
                        let mut br: *mut c_void = std::ptr::null_mut();
                        if GdipCreateSolidFill((a << 24) | 0x00FFFFFF, &mut br) == 0 && !br.is_null() {
                            let _ = GdipFillEllipse(gfx, br, px - r, py - r, r * 2.0, r * 2.0);
                            let _ = GdipDeleteBrush(br);
                        }
                    }

                    // 2. Expanding tap / touchdown ripple rings (0.32s cubic ease-out, 1.0R -> 1.8R)
                    for rip in &ripple_snap {
                        let age = now.saturating_duration_since(rip.at).as_secs_f64();
                        let p = (age / RIPPLE_LIFETIME_SEC).clamp(0.0, 1.0);
                        if p >= 1.0 {
                            continue;
                        }
                        let ease = 1.0 - (1.0 - p).powi(3);
                        let rr = (base_r * (1.0 + 0.8 * ease)) as f32;
                        let a = ((1.0 - p) * 0.45 * 255.0).round().clamp(0.0, 255.0) as u32;
                        let rx = (vx + rip.x * vw) as f32;
                        let ry = (vy + rip.y * vh) as f32;
                        let mut pen: *mut c_void = std::ptr::null_mut();
                        if GdipCreatePen1((a << 24) | 0x00FFFFFF, stroke as f32, 2, &mut pen) == 0
                            && !pen.is_null()
                        {
                            let _ = GdipDrawEllipse(gfx, pen, rx - rr, ry - rr, rr * 2.0, rr * 2.0);
                            let _ = GdipDeletePen(pen);
                        }
                    }

                    // 3. Active finger frosted contact disc + dark outer ring + crisp white inner ring
                    for f in &fingers_snap {
                        if !f.visible {
                            continue;
                        }
                        let down_age = now.saturating_duration_since(f.down_at).as_secs_f64();
                        let press_p = (down_age / PRESS_SPRING_SEC).clamp(0.0, 1.0);
                        let press_ease = 1.0 - (1.0 - press_p).powi(3);

                        let (fade, release_grow) = if f.active {
                            (1.0f64, 0.0f64)
                        } else if let Some(up) = f.up_at {
                            let up_age = now.saturating_duration_since(up).as_secs_f64();
                            let rp = (up_age / RELEASE_FADE_SEC).clamp(0.0, 1.0);
                            let rel_ease = 1.0 - (1.0 - rp).powi(3);
                            ((1.0 - rp).clamp(0.0, 1.0), 0.35 * rel_ease)
                        } else {
                            (0.0, 0.0)
                        };
                        if fade <= 0.01 {
                            continue;
                        }

                        let rf = (base_r * (0.85 + 0.15 * press_ease + release_grow)) as f32;
                        let fx = (vx + f.x * vw) as f32;
                        let fy = (vy + f.y * vh) as f32;

                        // Frosted white center disc (alpha 0.30 * fade)
                        let a_fill = (fade * 0.30 * 255.0).round().clamp(0.0, 255.0) as u32;
                        let mut br: *mut c_void = std::ptr::null_mut();
                        if GdipCreateSolidFill((a_fill << 24) | 0x00FFFFFF, &mut br) == 0
                            && !br.is_null()
                        {
                            let _ = GdipFillEllipse(gfx, br, fx - rf, fy - rf, rf * 2.0, rf * 2.0);
                            let _ = GdipDeleteBrush(br);
                        }

                        // Dark outer contrast ring (#202020, alpha 0.40 * fade)
                        let a_dark = (fade * 0.40 * 255.0).round().clamp(0.0, 255.0) as u32;
                        let mut p_dark: *mut c_void = std::ptr::null_mut();
                        if GdipCreatePen1((a_dark << 24) | 0x00202020, stroke as f32, 2, &mut p_dark) == 0
                            && !p_dark.is_null()
                        {
                            let _ = GdipDrawEllipse(gfx, p_dark, fx - rf, fy - rf, rf * 2.0, rf * 2.0);
                            let _ = GdipDeletePen(p_dark);
                        }

                        // Crisp inner bright white ring (alpha 0.85 * fade)
                        let ri = (rf - stroke as f32).max(1.5);
                        let a_white = (fade * 0.85 * 255.0).round().clamp(0.0, 255.0) as u32;
                        let mut p_white: *mut c_void = std::ptr::null_mut();
                        if GdipCreatePen1(
                            (a_white << 24) | 0x00FFFFFF,
                            (stroke * 0.8) as f32,
                            2,
                            &mut p_white,
                        ) == 0
                            && !p_white.is_null()
                        {
                            let _ = GdipDrawEllipse(gfx, p_white, fx - ri, fy - ri, ri * 2.0, ri * 2.0);
                            let _ = GdipDeletePen(p_white);
                        }
                    }

                    let _ = GdipDeleteGraphics(gfx);
                }
                let _ = GdipDisposeImage(gdip_bmp);
            }

            let dst_pt = POINT { x: tl.x, y: tl.y };
            let src_pt = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: screen_w,
                cy: ch,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let screen_dc = GetDC(None);
            let _ = UpdateLayeredWindow(
                ovl_hwnd,
                Some(screen_dc),
                Some(&dst_pt),
                Some(&sz),
                self.mem_dc,
                Some(&src_pt),
                Default::default(),
                Some(&blend),
                ULW_ALPHA,
            );
            let _ = ReleaseDC(None, screen_dc);

            if !self.shown {
                let _ = ShowWindow(ovl_hwnd, SW_SHOWNOACTIVATE);
                self.shown = true;
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_overlay_interpolates_swipe_trail_and_computes_qtv_metrics() {
        let (r, stroke) = compute_touch_metrics(297, 660);
        assert!((r - 19.305).abs() < 0.05);
        assert!((stroke - 1.737).abs() < 0.05);

        let h = TouchOverlayHandle::new();
        assert!(!h.is_animating());
        h.on_down(2048, 3200, false);
        assert!(h.is_animating());
        h.on_move(2048, 1200, false);
        {
            let st = h.state.lock().unwrap();
            assert!(st.trail.len() >= 10, "fast swipe must interpolate dense trail points");
            assert_eq!(st.ripples.len(), 1);
            assert!(st.fingers[0].active);
        }
        h.on_up(2048, 1000);
        {
            let st = h.state.lock().unwrap();
            assert!(!st.fingers[0].active);
            assert!(st.fingers[0].visible, "finger ring stays visible for smooth 230ms fade-out");
        }
    }
}
