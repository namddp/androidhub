//! QTV-style vertical sidebar toolbar for `AndroidHubPhoneFrame`.
//!
//! Renders 4 rounded dark pill capsules with crisp GDI+ anti-aliased vector icons:
//!   1. Pin (Always-on-top) + Keyboard/Paste
//!   2. Install APK + Add Photos/Videos + Camera + Screenshot
//!   3. Mute Audio + Volume Up + Volume Down + Quick Settings Menu
//!   4. Back (<) + Home (□) + Recents (≡)
//!
//! All slow operations (APK install, media push, screenshot capture) execute asynchronously on
//! worker threads so the 60 FPS phone frame never stalls.

#[cfg(windows)]
use crate::adb;
use std::path::PathBuf;

pub const TOOLBAR_WIDTH: i32 = 48;
pub const TOOLBAR_COLLAPSED_WIDTH: i32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    Pin,
    Keyboard,
    InstallApk,
    AddMedia,
    Camera,
    Screenshot,
    MuteToggle,
    VolumeUp,
    VolumeDown,
    Settings,
    Back,
    Home,
    Recents,
    ToggleCollapse,
}

#[derive(Debug, Clone, Copy)]
pub struct ToolbarButtonRect {
    pub action: ToolbarAction,
    pub x: i32,
    pub y: i32,
    pub size: i32,
}

impl ToolbarAction {
    pub fn tooltip(self, pinned: bool, muted: bool, collapsed: bool) -> &'static str {
        match self {
            ToolbarAction::Pin => {
                if pinned {
                    "Bỏ ghim cửa sổ"
                } else {
                    "Ghim cửa sổ luôn nổi lên trên"
                }
            }
            ToolbarAction::Keyboard => "Bàn phím ảo & dán nhanh (Ctrl+V)",
            ToolbarAction::InstallApk => "Cài file APK vào máy này",
            ToolbarAction::AddMedia => "Thêm ảnh hoặc video vào Thư viện máy",
            ToolbarAction::Camera => "Mở Camera",
            ToolbarAction::Screenshot => "Chụp màn hình (lưu vào Pictures\\AndroidHub)",
            ToolbarAction::MuteToggle => {
                if muted {
                    "Đang tắt tiếng • bấm để bật lại"
                } else {
                    "Tắt tiếng máy này"
                }
            }
            ToolbarAction::VolumeUp => "Tăng âm lượng",
            ToolbarAction::VolumeDown => "Giảm âm lượng",
            ToolbarAction::Settings => "Cài đặt nhanh & tiện ích",
            ToolbarAction::Back => "Quay lại (Back)",
            ToolbarAction::Home => "Màn hình chính (Home)",
            ToolbarAction::Recents => "Ứng dụng gần đây (Recents)",
            ToolbarAction::ToggleCollapse => {
                if collapsed {
                    "Hiện thanh công cụ (Ctrl+B)"
                } else {
                    "Ẩn thanh công cụ (Ctrl+B)"
                }
            }
        }
    }
}

/// Computes exact pixel rectangles (in toolbar-local coordinates `0..TOOLBAR_WIDTH, 0..height`)
/// for all 13 vertical buttons arranged into 4 QTV-style pill capsules.
pub fn compute_button_layout(height: i32, collapsed: bool) -> Vec<ToolbarButtonRect> {
    if collapsed {
        return vec![ToolbarButtonRect {
            action: ToolbarAction::ToggleCollapse,
            x: 0,
            y: (height / 2 - 28).max(8),
            size: 56,
        }];
    }
    let btn_size = 34;
    let bx = (TOOLBAR_WIDTH - btn_size) / 2; // centered: 7px
    let step = 40;

    // Group 1: Pin, Keyboard (top)
    let g1_y = 12;
    // Group 2: APK, Media, Camera, Screenshot
    let g2_y = g1_y + step * 2 + 16;
    // Group 3: Mute, Vol+, Vol-, Settings
    let g3_y = g2_y + step * 4 + 16;
    // Group 4: Back, Home, Recents (anchored near bottom, never colliding with Group 3)
    let g4_min_y = g3_y + step * 4 + 14;
    let g4_bottom_y = height - (step * 3) - 10;
    let g4_y = g4_bottom_y.max(g4_min_y);

    vec![
        ToolbarButtonRect { action: ToolbarAction::Pin, x: bx, y: g1_y, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::Keyboard, x: bx, y: g1_y + step, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::InstallApk, x: bx, y: g2_y, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::AddMedia, x: bx, y: g2_y + step, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::Camera, x: bx, y: g2_y + step * 2, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::Screenshot, x: bx, y: g2_y + step * 3, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::MuteToggle, x: bx, y: g3_y, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::VolumeUp, x: bx, y: g3_y + step, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::VolumeDown, x: bx, y: g3_y + step * 2, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::Settings, x: bx, y: g3_y + step * 3, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::Back, x: bx, y: g4_y, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::Home, x: bx, y: g4_y + step, size: btn_size },
        ToolbarButtonRect { action: ToolbarAction::Recents, x: bx, y: g4_y + step * 2, size: btn_size },
    ]
}

/// Returns the button under local toolbar coordinate `(lx, ly)`, if any.
pub fn hit_test_toolbar(lx: i32, ly: i32, height: i32, collapsed: bool) -> Option<ToolbarAction> {
    if collapsed {
        if (0..=TOOLBAR_COLLAPSED_WIDTH).contains(&lx) && ly >= 0 && ly <= height {
            return Some(ToolbarAction::ToggleCollapse);
        }
        return None;
    }
    for btn in compute_button_layout(height, false) {
        if lx >= btn.x - 2
            && lx <= btn.x + btn.size + 2
            && ly >= btn.y - 2
            && ly <= btn.y + btn.size + 2
        {
            return Some(btn.action);
        }
    }
    None
}

/// Builds the default screenshot destination directory (`Pictures\AndroidHub`).
pub fn screenshot_output_dir() -> PathBuf {
    if let Some(ud) = directories::UserDirs::new() {
        if let Some(pic) = ud.picture_dir() {
            return pic.join("AndroidHub");
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        return PathBuf::from(home).join("Pictures").join("AndroidHub");
    }
    PathBuf::from("screenshots")
}

#[cfg(windows)]
pub mod win_bar {
    use super::*;
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, HDC, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenu, MF_SEPARATOR, MF_STRING,
        TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN,
    };

    // Minimal GDI+ flat C API bindings for razor-sharp anti-aliased pills & vector icons (built into Windows)
    #[repr(C)]
    struct GdiplusStartupInput {
        gdiplus_version: u32,
        debug_event_callback: *const c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PointF {
        x: f32,
        y: f32,
    }

    #[link(name = "gdiplus")]
    extern "system" {
        fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32;
        fn GdipCreateFromHDC(hdc: *mut c_void, graphics: *mut *mut c_void) -> i32;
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
        fn GdipDrawLines(graphics: *mut c_void, pen: *mut c_void, points: *const PointF, count: i32) -> i32;
        fn GdipCreatePath(brush_mode: i32, path: *mut *mut c_void) -> i32;
        fn GdipDeletePath(path: *mut c_void) -> i32;
        fn GdipAddPathArc(path: *mut c_void, x: f32, y: f32, w: f32, h: f32, start_angle: f32, sweep_angle: f32) -> i32;
        fn GdipClosePathFigure(path: *mut c_void) -> i32;
        fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
        fn GdipDrawPath(graphics: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32;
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

    unsafe fn make_pen(argb: u32, width: f32) -> *mut c_void {
        let mut pen: *mut c_void = std::ptr::null_mut();
        let _ = GdipCreatePen1(argb, width, 2 /* UnitPixel */, &mut pen);
        if !pen.is_null() {
            let _ = GdipSetPenStartCap(pen, 2 /* LineCapRound */);
            let _ = GdipSetPenEndCap(pen, 2 /* LineCapRound */);
            let _ = GdipSetPenLineJoin(pen, 2 /* LineJoinRound */);
        }
        pen
    }

    unsafe fn draw_rounded_rect(
        g: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        fill_argb: Option<u32>,
        stroke_argb: Option<(u32, f32)>,
    ) {
        let mut path: *mut c_void = std::ptr::null_mut();
        if GdipCreatePath(0, &mut path) != 0 || path.is_null() {
            return;
        }
        let d = (r * 2.0).min(w).min(h);
        let _ = GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        let _ = GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        let _ = GdipClosePathFigure(path);

        if let Some(fc) = fill_argb {
            let mut br: *mut c_void = std::ptr::null_mut();
            if GdipCreateSolidFill(fc, &mut br) == 0 && !br.is_null() {
                let _ = GdipFillPath(g, br, path);
                let _ = GdipDeleteBrush(br);
            }
        }
        if let Some((sc, sw)) = stroke_argb {
            let pen = make_pen(sc, sw);
            if !pen.is_null() {
                let _ = GdipDrawPath(g, pen, path);
                let _ = GdipDeletePen(pen);
            }
        }
        let _ = GdipDeletePath(path);
    }

    unsafe fn draw_circle(g: *mut c_void, cx: f32, cy: f32, rad: f32, fill_argb: u32, ring_argb: Option<u32>) {
        let mut br: *mut c_void = std::ptr::null_mut();
        if GdipCreateSolidFill(fill_argb, &mut br) == 0 && !br.is_null() {
            let _ = GdipFillEllipse(g, br, cx - rad, cy - rad, rad * 2.0, rad * 2.0);
            let _ = GdipDeleteBrush(br);
        }
        if let Some(rc) = ring_argb {
            let pen = make_pen(rc, 1.25);
            if !pen.is_null() {
                let _ = GdipDrawEllipse(g, pen, cx - rad, cy - rad, rad * 2.0, rad * 2.0);
                let _ = GdipDeletePen(pen);
            }
        }
    }

    unsafe fn draw_icon(g: *mut c_void, action: ToolbarAction, cx: f32, cy: f32, color: u32, muted: bool) {
        let pen = make_pen(color, 1.65);
        if pen.is_null() {
            return;
        }
        let mut br: *mut c_void = std::ptr::null_mut();
        let _ = GdipCreateSolidFill(color, &mut br);

        match action {
            ToolbarAction::Pin => {
                // Crisp pushpin matching QTV top icon
                let pts = [
                    PointF { x: cx - 4.0, y: cy - 6.0 },
                    PointF { x: cx + 4.0, y: cy - 6.0 },
                    PointF { x: cx + 2.5, y: cy - 1.5 },
                    PointF { x: cx + 5.0, y: cy + 2.0 },
                    PointF { x: cx - 5.0, y: cy + 2.0 },
                    PointF { x: cx - 2.5, y: cy - 1.5 },
                    PointF { x: cx - 4.0, y: cy - 6.0 },
                ];
                let _ = GdipDrawLines(g, pen, pts.as_ptr(), pts.len() as i32);
                let _ = GdipDrawLine(g, pen, cx, cy + 2.0, cx, cy + 7.2);
            }
            ToolbarAction::Keyboard => {
                draw_rounded_rect(g, cx - 7.5, cy - 5.0, 15.0, 10.0, 2.2, None, Some((color, 1.5)));
                if !br.is_null() {
                    for row in 0..2 {
                        for col in 0..4 {
                            let kx = cx - 4.8 + col as f32 * 3.1;
                            let ky = cy - 2.6 + row as f32 * 2.8;
                            let _ = GdipFillEllipse(g, br, kx - 0.85, ky - 0.85, 1.7, 1.7);
                        }
                    }
                }
                let _ = GdipDrawLine(g, pen, cx - 3.6, cy + 2.6, cx + 3.6, cy + 2.6);
            }
            ToolbarAction::InstallApk => {
                // Download arrow into tray (emerald)
                let _ = GdipDrawLine(g, pen, cx, cy - 6.5, cx, cy + 2.2);
                let arrow = [
                    PointF { x: cx - 3.8, y: cy - 1.2 },
                    PointF { x: cx, y: cy + 2.6 },
                    PointF { x: cx + 3.8, y: cy - 1.2 },
                ];
                let _ = GdipDrawLines(g, pen, arrow.as_ptr(), 3);
                let tray = [
                    PointF { x: cx - 6.2, y: cy + 2.8 },
                    PointF { x: cx - 6.2, y: cy + 6.0 },
                    PointF { x: cx + 6.2, y: cy + 6.0 },
                    PointF { x: cx + 6.2, y: cy + 2.8 },
                ];
                let _ = GdipDrawLines(g, pen, tray.as_ptr(), 4);
            }
            ToolbarAction::AddMedia => {
                // Gallery frame + sun + mountain (rose-pink)
                draw_rounded_rect(g, cx - 7.0, cy - 5.6, 14.0, 11.2, 2.2, None, Some((color, 1.55)));
                if !br.is_null() {
                    let _ = GdipFillEllipse(g, br, cx + 1.8, cy - 3.6, 2.4, 2.4);
                }
                let mtn = [
                    PointF { x: cx - 5.2, y: cy + 4.2 },
                    PointF { x: cx - 1.4, y: cy - 0.8 },
                    PointF { x: cx + 1.4, y: cy + 2.0 },
                    PointF { x: cx + 3.4, y: cy + 0.2 },
                    PointF { x: cx + 5.6, y: cy + 4.2 },
                ];
                let _ = GdipDrawLines(g, pen, mtn.as_ptr(), 5);
            }
            ToolbarAction::Camera => {
                // Camera body + top notch + lens (sky-cyan)
                draw_rounded_rect(g, cx - 7.2, cy - 4.2, 14.4, 10.0, 2.4, None, Some((color, 1.55)));
                let top = [
                    PointF { x: cx - 3.2, y: cy - 4.2 },
                    PointF { x: cx - 2.0, y: cy - 6.4 },
                    PointF { x: cx + 2.0, y: cy - 6.4 },
                    PointF { x: cx + 3.2, y: cy - 4.2 },
                ];
                let _ = GdipDrawLines(g, pen, top.as_ptr(), 4);
                let _ = GdipDrawEllipse(g, pen, cx - 2.8, cy - 2.0, 5.6, 5.6);
            }
            ToolbarAction::Screenshot => {
                // 4 corner viewfinder brackets + center circle
                let d = 6.2f32;
                let a = 3.0f32;
                let corners = [
                    [PointF { x: cx - d, y: cy - d + a }, PointF { x: cx - d, y: cy - d }, PointF { x: cx - d + a, y: cy - d }],
                    [PointF { x: cx + d - a, y: cy - d }, PointF { x: cx + d, y: cy - d }, PointF { x: cx + d, y: cy - d + a }],
                    [PointF { x: cx + d, y: cy + d - a }, PointF { x: cx + d, y: cy + d }, PointF { x: cx + d - a, y: cy + d }],
                    [PointF { x: cx - d + a, y: cy + d }, PointF { x: cx - d, y: cy + d }, PointF { x: cx - d, y: cy + d - a }],
                ];
                for c in &corners {
                    let _ = GdipDrawLines(g, pen, c.as_ptr(), 3);
                }
                let _ = GdipDrawEllipse(g, pen, cx - 2.2, cy - 2.2, 4.4, 4.4);
            }
            ToolbarAction::MuteToggle => {
                // Microphone: crisp un-slashed when active, diagonal slash when muted
                draw_rounded_rect(g, cx - 2.6, cy - 6.4, 5.2, 7.6, 2.5, None, Some((color, 1.55)));
                let _ = GdipDrawLine(g, pen, cx - 4.8, cy + 0.5, cx - 4.8, cy + 2.2);
                let _ = GdipDrawLine(g, pen, cx + 4.8, cy + 0.5, cx + 4.8, cy + 2.2);
                let _ = GdipDrawLine(g, pen, cx - 4.8, cy + 2.2, cx + 4.8, cy + 2.2);
                let _ = GdipDrawLine(g, pen, cx, cy + 2.2, cx, cy + 6.0);
                let _ = GdipDrawLine(g, pen, cx - 3.2, cy + 6.0, cx + 3.2, cy + 6.0);
                if muted {
                    let _ = GdipDrawLine(g, pen, cx - 6.0, cy - 5.5, cx + 6.0, cy + 5.8);
                }
            }
            ToolbarAction::VolumeUp => {
                let spk = [
                    PointF { x: cx - 6.5, y: cy - 2.2 },
                    PointF { x: cx - 3.8, y: cy - 2.2 },
                    PointF { x: cx - 0.6, y: cy - 5.2 },
                    PointF { x: cx - 0.6, y: cy + 5.2 },
                    PointF { x: cx - 3.8, y: cy + 2.2 },
                    PointF { x: cx - 6.5, y: cy + 2.2 },
                    PointF { x: cx - 6.5, y: cy - 2.2 },
                ];
                let _ = GdipDrawLines(g, pen, spk.as_ptr(), spk.len() as i32);
                let _ = GdipDrawLine(g, pen, cx + 2.4, cy, cx + 7.0, cy);
                let _ = GdipDrawLine(g, pen, cx + 4.7, cy - 2.3, cx + 4.7, cy + 2.3);
            }
            ToolbarAction::VolumeDown => {
                let spk = [
                    PointF { x: cx - 6.5, y: cy - 2.2 },
                    PointF { x: cx - 3.8, y: cy - 2.2 },
                    PointF { x: cx - 0.6, y: cy - 5.2 },
                    PointF { x: cx - 0.6, y: cy + 5.2 },
                    PointF { x: cx - 3.8, y: cy + 2.2 },
                    PointF { x: cx - 6.5, y: cy + 2.2 },
                    PointF { x: cx - 6.5, y: cy - 2.2 },
                ];
                let _ = GdipDrawLines(g, pen, spk.as_ptr(), spk.len() as i32);
                let _ = GdipDrawLine(g, pen, cx + 2.4, cy, cx + 7.0, cy);
            }
            ToolbarAction::Settings => {
                // Crisp 8-tooth gear
                let _ = GdipDrawEllipse(g, pen, cx - 2.6, cy - 2.6, 5.2, 5.2);
                let _ = GdipDrawEllipse(g, pen, cx - 5.2, cy - 5.2, 10.4, 10.4);
                for i in 0..8 {
                    let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let c = ang.cos();
                    let s = ang.sin();
                    let _ = GdipDrawLine(g, pen, cx + c * 5.0, cy + s * 5.0, cx + c * 7.2, cy + s * 7.2);
                }
            }
            ToolbarAction::Back => {
                let chev = [
                    PointF { x: cx + 2.8, y: cy - 5.8 },
                    PointF { x: cx - 3.2, y: cy },
                    PointF { x: cx + 2.8, y: cy + 5.8 },
                ];
                let _ = GdipDrawLines(g, pen, chev.as_ptr(), 3);
            }
            ToolbarAction::Home => {
                draw_rounded_rect(g, cx - 5.8, cy - 5.8, 11.6, 11.6, 3.2, None, Some((color, 1.7)));
            }
            ToolbarAction::Recents => {
                let _ = GdipDrawLine(g, pen, cx - 6.0, cy - 4.4, cx + 6.0, cy - 4.4);
                let _ = GdipDrawLine(g, pen, cx - 6.0, cy, cx + 6.0, cy);
                let _ = GdipDrawLine(g, pen, cx - 6.0, cy + 4.4, cx + 6.0, cy + 4.4);
            }
            ToolbarAction::ToggleCollapse => {
                let chev = [
                    PointF { x: cx + 2.0, y: cy - 4.5 },
                    PointF { x: cx - 2.2, y: cy },
                    PointF { x: cx + 2.0, y: cy + 4.5 },
                ];
                let _ = GdipDrawLines(g, pen, chev.as_ptr(), 3);
            }
        }

        if !br.is_null() {
            let _ = GdipDeleteBrush(br);
        }
        let _ = GdipDeletePen(pen);
    }

    pub struct ToolbarRenderParams {
        pub x_offset: i32,
        pub height: i32,
        pub hovered: Option<ToolbarAction>,
        pub pressed: Option<ToolbarAction>,
        pub pinned: bool,
        pub muted: bool,
        pub collapsed: bool,
    }

    /// Paints the complete QTV-style dark sidebar directly onto `hdc` (call inside double-buffered WM_PAINT).
    pub unsafe fn paint_toolbar(hdc: HDC, p: &ToolbarRenderParams) {
        ensure_gdiplus();
        let w = if p.collapsed { TOOLBAR_COLLAPSED_WIDTH } else { TOOLBAR_WIDTH };
        let rc = RECT {
            left: p.x_offset,
            top: 0,
            right: p.x_offset + w,
            bottom: p.height,
        };
        // Deep dark rail background #12151C (COLORREF 0x001C1512)
        let bg = CreateSolidBrush(COLORREF(0x001C1512));
        let _ = FillRect(hdc, &rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));

        let mut g: *mut c_void = std::ptr::null_mut();
        if GdipCreateFromHDC(hdc.0, &mut g) != 0 || g.is_null() {
            return;
        }
        let _ = GdipSetSmoothingMode(g, 4 /* SmoothingModeAntiAlias */);

        // Subtle 1px vertical separator on left edge of rail
        let sep_pen = make_pen(0xFF222734, 1.0);
        if !sep_pen.is_null() {
            let _ = GdipDrawLine(g, sep_pen, p.x_offset as f32 + 0.5, 0.0, p.x_offset as f32 + 0.5, p.height as f32);
            let _ = GdipDeletePen(sep_pen);
        }

        if p.collapsed {
            let cy = (p.height as f32) * 0.5;
            let cx = p.x_offset as f32 + (TOOLBAR_COLLAPSED_WIDTH as f32) * 0.5;
            let is_hov = p.hovered == Some(ToolbarAction::ToggleCollapse);
            let pill_fill = if is_hov { 0xFF283142 } else { 0xFF1B1F2A };
            draw_rounded_rect(
                g,
                p.x_offset as f32 + 2.0,
                cy - 24.0,
                8.0,
                48.0,
                4.0,
                Some(pill_fill),
                Some((0xFF333B4F, 1.0)),
            );
            draw_icon(g, ToolbarAction::ToggleCollapse, cx, cy, if is_hov { 0xFFF8FAFC } else { 0xFF94A3B8 }, false);
            let _ = GdipDeleteGraphics(g);
            return;
        }

        let btns = compute_button_layout(p.height, false);
        let pill_x = p.x_offset as f32 + 4.0;
        let pill_w = (TOOLBAR_WIDTH - 8) as f32;

        // Draw 4 sleek rounded pill capsules (#1A1E29 fill + #2A3040 border) matching QTV Hub
        let groups: [(usize, usize); 4] = [(0, 2), (2, 4), (6, 4), (10, 3)];
        for (start, count) in groups {
            let first = &btns[start];
            let last = &btns[start + count - 1];
            let py = (first.y - 5) as f32;
            let ph = ((last.y + last.size + 5) - (first.y - 5)) as f32;
            draw_rounded_rect(
                g,
                pill_x,
                py,
                pill_w,
                ph,
                pill_w * 0.5,
                Some(0xFF1A1E29),
                Some((0xFF2B3142, 1.0)),
            );
        }

        // Draw each circular button + anti-aliased vector icon
        for btn in &btns {
            let cx = p.x_offset as f32 + btn.x as f32 + btn.size as f32 * 0.5;
            let cy = btn.y as f32 + btn.size as f32 * 0.5;
            let is_hov = p.hovered == Some(btn.action);
            let is_prs = p.pressed == Some(btn.action);

            let (base_bg, icon_col, ring): (Option<u32>, u32, Option<u32>) = match btn.action {
                ToolbarAction::Pin => {
                    if p.pinned {
                        (Some(0xFF1E3A5F), 0xFF38BDF8, Some(0xFF38BDF8))
                    } else {
                        (Some(0xFF23293A), 0xFF93C5FD, None)
                    }
                }
                ToolbarAction::Keyboard => (Some(0xFF163235), 0xFF5EEAD4, None),
                ToolbarAction::InstallApk => (Some(0xFF153128), 0xFF4ADE80, None),
                ToolbarAction::AddMedia => (Some(0xFF351D2B), 0xFFF472B6, None),
                ToolbarAction::Camera => (Some(0xFF172F40), 0xFF38BDF8, None),
                ToolbarAction::Screenshot => (Some(0xFF202B40), 0xFF7DD3FC, None),
                ToolbarAction::MuteToggle => {
                    if p.muted {
                        (Some(0xFF3A1E24), 0xFFFB7185, Some(0x66FB7185))
                    } else {
                        (Some(0xFF17322A), 0xFF4ADE80, None)
                    }
                }
                ToolbarAction::VolumeUp => (Some(0xFF272D3C), 0xFFE2E8F0, None),
                ToolbarAction::VolumeDown => (None, 0xFF94A3B8, None),
                ToolbarAction::Settings => (Some(0xFF1C2C43), 0xFF60A5FA, None),
                ToolbarAction::Back | ToolbarAction::Home | ToolbarAction::Recents => {
                    (None, 0xFFF1F5F9, None)
                }
                ToolbarAction::ToggleCollapse => (None, 0xFF94A3B8, None),
            };

            let rad = 16.0;
            if is_prs {
                draw_circle(g, cx, cy, rad, base_bg.unwrap_or(0xFF2B3345), Some(0x99FFFFFF));
            } else if is_hov {
                draw_circle(g, cx, cy, rad, base_bg.unwrap_or(0xFF2A3142), Some(0x66E2E8F0));
            } else if let Some(bgc) = base_bg {
                draw_circle(g, cx, cy, rad, bgc, ring);
            }

            draw_icon(g, btn.action, cx, cy, icon_col, p.muted);
        }

        let _ = GdipDeleteGraphics(g);
    }

    // Native Windows File Open Dialog via comdlg32.dll (zero extra Cargo deps)
    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    }

    fn to_wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Opens a native Windows File Open dialog and returns selected file paths.
    pub fn pick_files_native(owner: HWND, title: &str, filter_pairs: &[(&str, &str)], multi: bool) -> Vec<PathBuf> {
        let mut filter_w: Vec<u16> = Vec::new();
        for (label, pat) in filter_pairs {
            filter_w.extend(label.encode_utf16());
            filter_w.push(0);
            filter_w.extend(pat.encode_utf16());
            filter_w.push(0);
        }
        filter_w.push(0);

        let title_w = to_wide_z(title);
        let mut buf = vec![0u16; 16384];
        const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
        const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
        const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
        const OFN_EXPLORER: u32 = 0x0008_0000;
        const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;

        let mut flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
        if multi {
            flags |= OFN_ALLOWMULTISELECT;
        }

        let mut ofn = OpenFileNameW {
            l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
            hwnd_owner: owner.0,
            h_instance: std::ptr::null_mut(),
            lpstr_filter: filter_w.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: buf.as_mut_ptr(),
            n_max_file: buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title_w.as_ptr(),
            flags,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: std::ptr::null(),
            l_cust_data: 0,
            lpfn_hook: std::ptr::null(),
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok == 0 {
            return Vec::new();
        }

        // Parse double-null terminated list: either single full path or [dir, file1, file2, ...]
        let mut parts: Vec<String> = Vec::new();
        let mut start = 0usize;
        while start < buf.len() {
            if buf[start] == 0 {
                break;
            }
            let mut end = start;
            while end < buf.len() && buf[end] != 0 {
                end += 1;
            }
            parts.push(String::from_utf16_lossy(&buf[start..end]));
            start = end + 1;
        }
        if parts.is_empty() {
            return Vec::new();
        }
        if parts.len() == 1 {
            return vec![PathBuf::from(&parts[0])];
        }
        let dir = PathBuf::from(&parts[0]);
        parts[1..].iter().map(|f| dir.join(f)).collect()
    }

    pub const MENU_ANDROID_SETTINGS: u32 = 101;
    pub const MENU_ROTATE_TOGGLE: u32 = 102;
    pub const MENU_PASTE_CLIPBOARD: u32 = 103;
    pub const MENU_OPEN_SCREENSHOTS: u32 = 104;
    pub const MENU_TOGGLE_TOOLBAR: u32 = 105;

    /// Shows the quick settings popup menu anchored near `(screen_x, screen_y)` and returns chosen ID.
    pub unsafe fn show_settings_popup(owner: HWND, screen_pt: POINT) -> u32 {
        let Ok(hmenu) = CreatePopupMenu() else {
            return 0;
        };
        let add_item = |id: u32, label: &str| {
            let w = to_wide_z(label);
            let _ = AppendMenuW(hmenu, MF_STRING, id as usize, windows::core::PCWSTR(w.as_ptr()));
        };
        add_item(MENU_ANDROID_SETTINGS, "Mở Cài đặt Android (Settings)");
        add_item(MENU_ROTATE_TOGGLE, "Xoay màn hình (Dọc / Ngang)");
        add_item(MENU_PASTE_CLIPBOARD, "Dán văn bản từ Clipboard (Ctrl+V)");
        add_item(MENU_OPEN_SCREENSHOTS, "Mở thư mục ảnh chụp màn hình");
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        add_item(MENU_TOGGLE_TOOLBAR, "Ẩn thanh công cụ (Ctrl+B)");

        let cmd = TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            screen_pt.x,
            screen_pt.y,
            Some(0),
            owner,
            None,
        );
        let _ = DestroyMenu(hmenu);
        cmd.0 as u32
    }

    /// Captures a PNG screenshot from `serial` into `Pictures\AndroidHub\` and returns saved path.
    pub fn capture_screenshot_to_pictures(serial: &str, phone_name: &str) -> Result<PathBuf, String> {
        let adb_bin = adb::find_adb()?;
        let out_dir = screenshot_output_dir();
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        let safe_name: String = phone_name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let out_path = out_dir.join(format!("{safe_name}_{ts}.png"));

        let mut cmd = adb::hidden_command(&adb_bin);
        cmd.args(["-s", serial, "exec-out", "screencap", "-p"]);
        let out = adb::run_command_with_timeout(&mut cmd, 10)?;
        if !out.status.success() || out.stdout.len() < 64 {
            return Err("Không chụp được màn hình máy ảo".into());
        }
        std::fs::write(&out_path, &out.stdout).map_err(|e| e.to_string())?;
        Ok(out_path)
    }

    /// Pushes photos/videos into `/sdcard/DCIM/Camera/` and triggers Android MediaScanner.
    pub fn push_media_files_to_phone(serial: &str, files: &[PathBuf]) -> Result<usize, String> {
        let adb_bin = adb::find_adb()?;
        let _ = adb::adb_shell_timeout(serial, &["mkdir", "-p", "/sdcard/DCIM/Camera"], 5);
        let mut ok_count = 0usize;
        for f in files {
            let Some(fname) = f.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let remote = format!("/sdcard/DCIM/Camera/{fname}");
            let mut push = adb::hidden_command(&adb_bin);
            push.args(["-s", serial, "push", &f.to_string_lossy(), &remote]);
            if adb::run_command_with_timeout(&mut push, 60)
                .map(|o| o.status.success())
                .unwrap_or(false)
            {
                let uri = format!("file://{remote}");
                let _ = adb::adb_shell_timeout(
                    serial,
                    &[
                        "am",
                        "broadcast",
                        "-a",
                        "android.intent.action.MEDIA_SCANNER_SCAN_FILE",
                        "-d",
                        &uri,
                    ],
                    6,
                );
                ok_count += 1;
            }
        }
        Ok(ok_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_layout_has_13_non_overlapping_buttons_and_hit_tests() {
        let layout = compute_button_layout(660, false);
        assert_eq!(layout.len(), 13);
        assert_eq!(layout[0].action, ToolbarAction::Pin);
        assert_eq!(layout[2].action, ToolbarAction::InstallApk);
        assert_eq!(layout[5].action, ToolbarAction::Screenshot);
        assert_eq!(layout[10].action, ToolbarAction::Back);
        assert_eq!(layout[11].action, ToolbarAction::Home);
        assert_eq!(layout[12].action, ToolbarAction::Recents);

        for i in 1..layout.len() {
            assert!(
                layout[i].y >= layout[i - 1].y + layout[i - 1].size,
                "Button {i} overlapped previous button"
            );
        }

        // Hit-test center of Pin and Back buttons
        let pin = &layout[0];
        assert_eq!(
            hit_test_toolbar(pin.x + 17, pin.y + 17, 660, false),
            Some(ToolbarAction::Pin)
        );
        let back = &layout[10];
        assert_eq!(
            hit_test_toolbar(back.x + 17, back.y + 17, 660, false),
            Some(ToolbarAction::Back)
        );
        assert_eq!(
            hit_test_toolbar(4, 330, 660, true),
            Some(ToolbarAction::ToggleCollapse)
        );
    }
}
