//! Unified native Win32 phone frame + real-phone touch bridge (`ah.touch` -> `/dev/uinput` `sec_touchscreen`).
//!
//! Responsibilities:
//! 1. Shared persistent `TCP_NODELAY` `TouchBridge` pool keyed by `touch_port` (`127.0.0.1:34100+`),
//!    usable both by live interactive mouse/finger gestures and by API/MCP `human_touch` automation.
//! 2. Unified `AndroidHubPhoneFrame` window:
//!    - Opens immediately when starting a phone and displays a smooth, double-buffered QTV-style
//!      boot progress bar (`0%..100%`) with live Vietnamese milestone stage text & elapsed time.
//!    - Seamlessly embeds the 60 FPS hardware-decoded `scrcpy` display inside the exact same frame
//!      (zero window flicker, single taskbar entry) once the phone finishes booting.
//!    - Intercepts mouse clicks, drags, scroll-wheel flicks, 2-finger Ctrl+drag pinch, right-click Back,
//!      and middle-click Home inside the phone screen and streams them in `<1ms` to guest `ah-touchd`
//!      (`/dev/uinput` `sec_touchscreen` with `ABS_MT_PRESSURE`, `ABS_MT_TOUCH_MAJOR`, `ABS_MT_TOUCH_MINOR`).

use crate::adb;
use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Extracts the deterministic `ah.touch` TCP port (`34100..34299`) for a `qemu-redroid` serial (`127.0.0.1:6300..6499`).
pub fn touch_port_from_serial(serial: &str) -> Option<u16> {
    let (host, port_s) = serial.trim().rsplit_once(':')?;
    if host != "127.0.0.1" && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let adb_port: u16 = port_s.parse().ok()?;
    if (6300..=6499).contains(&adb_port) {
        Some(crate::qemu_runner::default_touch_port_for_adb(adb_port))
    } else {
        None
    }
}

/// Maps pixel coordinate `(val / screen_max)` into `ah-touchd` `sec_touchscreen` range `[0, 4095]`.
pub fn map_to_touch_4095(val: f64, screen_max: i32) -> i32 {
    if screen_max <= 0 {
        return 0;
    }
    let ratio = (val / (screen_max as f64)).clamp(0.0, 1.0);
    (ratio * 4095.0).round() as i32
}

struct TouchPool {
    streams: HashMap<u16, TcpStream>,
}

fn global_touch_pool() -> &'static Mutex<TouchPool> {
    static POOL: OnceLock<Mutex<TouchPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        Mutex::new(TouchPool {
            streams: HashMap::new(),
        })
    })
}

fn connect_touch_stream(port: u16) -> Result<TcpStream, String> {
    let addr: SocketAddr = format!("127.0.0.1:{port}")
        .parse()
        .map_err(|_| format!("Port touch không hợp lệ: {port}"))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(160))
        .map_err(|e| format!("Không kết nối được ah.touch :{port}: {e}"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    Ok(stream)
}

/// Sends one newline-terminated command to `ah-touchd` over the persistent `TCP_NODELAY` socket.
pub fn send_touch_line(port: u16, line: &str) -> Result<(), String> {
    let payload = if line.ends_with('\n') {
        line.to_string()
    } else {
        format!("{line}\n")
    };
    let mut guard = global_touch_pool().lock().unwrap();
    if let Some(stream) = guard.streams.get_mut(&port) {
        if stream.write_all(payload.as_bytes()).is_ok() {
            return Ok(());
        }
        guard.streams.remove(&port);
    }
    let mut stream = connect_touch_stream(port)?;
    stream
        .write_all(payload.as_bytes())
        .map_err(|e| format!("Gửi lệnh cảm ứng lỗi: {e}"))?;
    guard.streams.insert(port, stream);
    Ok(())
}

/// Drops any cached TCP connection for `port` (e.g. when a VM stops).
pub fn disconnect_touch_port(port: u16) {
    if let Ok(mut guard) = global_touch_pool().lock() {
        if let Some(mut s) = guard.streams.remove(&port) {
            let _ = s.write_all(b"R\n");
        }
    }
}

/// Maps a Windows Virtual-Key code (`VK_*`) + `lparam` to a Linux `input-event-codes.h` keycode
/// for our guest `/dev/uinput` `Keyboard K380`.
/// Both top-row digits (`0x30..=0x39`) and Numpad digits (`VK_NUMPAD0..=VK_NUMPAD9`) map directly
/// to Linux `KEY_0..KEY_9` so typing numbers ALWAYS works regardless of Android NumLock state.
pub fn win_vk_to_linux_key(vk: u32, lparam: isize) -> Option<u16> {
    let is_ext = ((lparam >> 24) & 1) != 0;
    let scancode = ((lparam >> 16) & 0xFF) as u16;
    match vk {
        // Top-row digits 0..9 AND Numpad digits 0..9 -> Linux KEY_0..KEY_9
        0x30 | 0x60 => Some(11), // KEY_0
        0x31 | 0x61 => Some(2),  // KEY_1
        0x32 | 0x62 => Some(3),  // KEY_2
        0x33 | 0x63 => Some(4),  // KEY_3
        0x34 | 0x64 => Some(5),  // KEY_4
        0x35 | 0x65 => Some(6),  // KEY_5
        0x36 | 0x66 => Some(7),  // KEY_6
        0x37 | 0x67 => Some(8),  // KEY_7
        0x38 | 0x68 => Some(9),  // KEY_8
        0x39 | 0x69 => Some(10), // KEY_9
        // Alphabet A..Z
        0x41 => Some(30), // KEY_A
        0x42 => Some(48), // KEY_B
        0x43 => Some(46), // KEY_C
        0x44 => Some(32), // KEY_D
        0x45 => Some(18), // KEY_E
        0x46 => Some(33), // KEY_F
        0x47 => Some(34), // KEY_G
        0x48 => Some(35), // KEY_H
        0x49 => Some(23), // KEY_I
        0x4A => Some(36), // KEY_J
        0x4B => Some(37), // KEY_K
        0x4C => Some(38), // KEY_L
        0x4D => Some(50), // KEY_M
        0x4E => Some(49), // KEY_N
        0x4F => Some(24), // KEY_O
        0x50 => Some(25), // KEY_P
        0x51 => Some(16), // KEY_Q
        0x52 => Some(19), // KEY_R
        0x53 => Some(31), // KEY_S
        0x54 => Some(20), // KEY_T
        0x55 => Some(22), // KEY_U
        0x56 => Some(47), // KEY_V
        0x57 => Some(17), // KEY_W
        0x58 => Some(45), // KEY_X
        0x59 => Some(21), // KEY_Y
        0x5A => Some(44), // KEY_Z
        // Editing & Navigation
        0x08 => Some(14),  // KEY_BACKSPACE
        0x09 => Some(15),  // KEY_TAB
        0x0D => Some(28),  // KEY_ENTER
        0x1B => Some(1),   // KEY_ESC
        0x20 => Some(57),  // KEY_SPACE
        0x21 => Some(104), // KEY_PAGEUP
        0x22 => Some(109), // KEY_PAGEDOWN
        0x23 => Some(107), // KEY_END
        0x24 => Some(102), // KEY_HOME
        0x25 => Some(105), // KEY_LEFT
        0x26 => Some(103), // KEY_UP
        0x27 => Some(106), // KEY_RIGHT
        0x28 => Some(108), // KEY_DOWN
        0x2D => Some(110), // KEY_INSERT
        0x2E => Some(111), // KEY_DELETE
        // Numpad operators
        0x6A => Some(55), // KEY_KPASTERISK
        0x6B => Some(78), // KEY_KPPLUS
        0x6D => Some(12), // KEY_MINUS
        0x6E => Some(52), // KEY_DOT
        0x6F => Some(53), // KEY_SLASH
        // Punctuation (US QWERTY OEM keys)
        0xBA => Some(39), // KEY_SEMICOLON
        0xBB => Some(13), // KEY_EQUAL
        0xBC => Some(51), // KEY_COMMA
        0xBD => Some(12), // KEY_MINUS
        0xBE => Some(52), // KEY_DOT
        0xBF => Some(53), // KEY_SLASH
        0xC0 => Some(41), // KEY_GRAVE
        0xDB => Some(26), // KEY_LEFTBRACE
        0xDC => Some(43), // KEY_BACKSLASH
        0xDD => Some(27), // KEY_RIGHTBRACE
        0xDE => Some(40), // KEY_APOSTROPHE
        // Modifiers
        0x10 => Some(if scancode == 0x36 { 54 } else { 42 }), // RSHIFT / LSHIFT
        0xA0 => Some(42),                                     // LSHIFT
        0xA1 => Some(54),                                     // RSHIFT
        0x11 => Some(if is_ext { 97 } else { 29 }),           // RCTRL / LCTRL
        0xA2 => Some(29),                                     // LCTRL
        0xA3 => Some(97),                                     // RCTRL
        0x12 => Some(if is_ext { 100 } else { 56 }),          // RALT / LALT
        0xA4 => Some(56),                                     // LALT
        0xA5 => Some(100),                                    // RALT
        0x14 => Some(58),                                     // KEY_CAPSLOCK
        _ => None,
    }
}

/// Maps a printable ASCII character to `(linux_keycode, needs_shift)` for instant `Ctrl+V` paste.
pub fn ascii_char_to_linux_key(ch: char) -> Option<(u16, bool)> {
    match ch {
        'a'..='z' => {
            let vk = (ch as u8 - b'a' + 0x41) as u32;
            win_vk_to_linux_key(vk, 0).map(|k| (k, false))
        }
        'A'..='Z' => {
            let vk = (ch as u8 - b'A' + 0x41) as u32;
            win_vk_to_linux_key(vk, 0).map(|k| (k, true))
        }
        '0'..='9' => {
            let vk = (ch as u8 - b'0' + 0x30) as u32;
            win_vk_to_linux_key(vk, 0).map(|k| (k, false))
        }
        ' ' => Some((57, false)),
        '\n' | '\r' => Some((28, false)),
        '\t' => Some((15, false)),
        '-' => Some((12, false)),
        '_' => Some((12, true)),
        '=' => Some((13, false)),
        '+' => Some((13, true)),
        '[' => Some((26, false)),
        '{' => Some((26, true)),
        ']' => Some((27, false)),
        '}' => Some((27, true)),
        '\\' => Some((43, false)),
        '|' => Some((43, true)),
        ';' => Some((39, false)),
        ':' => Some((39, true)),
        '\'' => Some((40, false)),
        '"' => Some((40, true)),
        '`' => Some((41, false)),
        '~' => Some((41, true)),
        ',' => Some((51, false)),
        '<' => Some((51, true)),
        '.' => Some((52, false)),
        '>' => Some((52, true)),
        '/' => Some((53, false)),
        '?' => Some((53, true)),
        '!' => Some((2, true)),
        '@' => Some((3, true)),
        '#' => Some((4, true)),
        '$' => Some((5, true)),
        '%' => Some((6, true)),
        '^' => Some((7, true)),
        '&' => Some((8, true)),
        '*' => Some((9, true)),
        '(' => Some((10, true)),
        ')' => Some((11, true)),
        _ => None,
    }
}

/// Checks quickly whether `ah.touch` TCP server on `port` is reachable.
pub fn probe_touch_port(port: u16) -> bool {
    send_touch_line(port, "PING").is_ok()
}

/// Handle to a live native `AndroidHubPhoneFrame` window (progress splash -> live embedded 60 FPS phone).
#[derive(Clone)]
pub struct PhoneFrameHandle {
    percent: Arc<AtomicU8>,
    stage: Arc<Mutex<String>>,
    ready_title: Arc<Mutex<String>>,
    attach_req: Arc<Mutex<Option<(u32, Option<u16>, String)>>>,
    close_flag: Arc<AtomicBool>,
    anchor_pos: Arc<Mutex<Option<(i32, i32)>>>,
}

impl PhoneFrameHandle {
    pub fn update_progress(&self, pct: u8, stage_text: &str) {
        self.percent.store(pct.min(100), Ordering::SeqCst);
        if let Ok(mut g) = self.stage.lock() {
            *g = stage_text.to_string();
        }
    }

    pub fn attach_scrcpy(&self, scrcpy_pid: u32, touch_port: Option<u16>, title_ready: &str) {
        self.percent.store(100, Ordering::SeqCst);
        if let Ok(mut g) = self.stage.lock() {
            *g = "Sẵn sàng!".to_string();
        }
        if let Ok(mut g) = self.ready_title.lock() {
            *g = title_ready.to_string();
        }
        if let Ok(mut req) = self.attach_req.lock() {
            *req = Some((scrcpy_pid, touch_port, title_ready.to_string()));
        }
    }

    pub fn close(&self) {
        self.close_flag.store(true, Ordering::SeqCst);
    }

    pub fn anchor_position(&self) -> Option<(i32, i32)> {
        *self.anchor_pos.lock().unwrap()
    }
}

#[cfg(windows)]
mod win_frame {
    use super::*;
    use std::sync::mpsc;
    use windows::core::{BOOL, PCWSTR};
    use windows::Win32::Foundation::{
        COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC,
        CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint,
        FillRect, InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER,
        DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, FONT_CHARSET, FONT_CLIP_PRECISION,
        FONT_OUTPUT_PRECISION, FONT_QUALITY, HGDIOBJ, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
    };
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, SetFocus, VK_CONTROL};
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRectEx, CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, EnumWindows, GetClientRect, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, LoadCursorW, LoadImageW,
        PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
        SetParent, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, SetWindowsHookExW,
        ShowWindow, SystemParametersInfoW, TranslateMessage, UnhookWindowsHookEx, WindowFromPoint,
        GWLP_USERDATA, GWL_EXSTYLE, GWL_STYLE, HHOOK, HICON, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE,
        LR_LOADFROMFILE, MSG, MSLLHOOKSTRUCT, PM_REMOVE, SPI_GETWORKAREA, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOW,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WH_MOUSE_LL, WM_APP, WM_CLOSE, WM_DESTROY,
        WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_PAINT, WM_RBUTTONDOWN,
        WM_SETFOCUS, WM_SIZE, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW, WS_CAPTION,
        WS_CHILD, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED,
        WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    const WM_APP_FOCUS_CHILD: u32 = WM_APP + 11;
    // Exact 9:20 aspect ratio (1080x2400 & 1220x2712 are both 0.450) so scrcpy fills 100% edge-to-edge
    const DEFAULT_CLIENT_W: i32 = 297;
    const DEFAULT_CLIENT_H: i32 = 660;
    const PHONE_ASPECT: f64 = 1080.0 / 2400.0;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[derive(Clone)]
    struct ActiveFrameEntry {
        frame_hwnd: isize,
        child_hwnd: isize,
        tx: mpsc::Sender<String>,
    }

    struct DragState {
        frame_hwnd: isize,
        tx: mpsc::Sender<String>,
        pinch_mode: bool,
        last_x: i32,
        last_y: i32,
        last_sent: Instant,
        seed: u32,
    }

    struct HookRegistry {
        frames: Vec<ActiveFrameEntry>,
        drag: Option<DragState>,
        last_wheel_at: Instant,
        rng: u32,
    }

    fn hook_registry() -> &'static Mutex<HookRegistry> {
        static REG: OnceLock<Mutex<HookRegistry>> = OnceLock::new();
        REG.get_or_init(|| {
            Mutex::new(HookRegistry {
                frames: Vec::new(),
                drag: None,
                last_wheel_at: Instant::now() - Duration::from_secs(1),
                rng: 0x6C8E9CF5u32,
            })
        })
    }

    fn next_rand(state: &mut u32) -> u32 {
        let mut x = *state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *state = if x == 0 { 0x9E3779B9 } else { x };
        *state
    }

    fn rand_i32(state: &mut u32, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        let span = (hi - lo + 1) as u32;
        lo + (next_rand(state) % span) as i32
    }

    fn map_screen_point_to_4095(frame_hwnd: HWND, pt: POINT) -> Option<(i32, i32, bool)> {
        unsafe {
            if !IsWindow(Some(frame_hwnd)).as_bool() || IsIconic(frame_hwnd).as_bool() {
                return None;
            }
            let mut rc = RECT::default();
            if GetClientRect(frame_hwnd, &mut rc).is_err() {
                return None;
            }
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;
            if cw <= 10 || ch <= 10 {
                return None;
            }
            let mut tl = POINT { x: rc.left, y: rc.top };
            if !ClientToScreen(frame_hwnd, &mut tl).as_bool() {
                return None;
            }
            let rx = (pt.x - tl.x) as f64;
            let ry = (pt.y - tl.y) as f64;
            let cw_f = cw as f64;
            let ch_f = ch as f64;
            // Compute exact aspect-fitted video rect inside client area so even resized windows stay pixel-accurate
            let (vx, vy, vw, vh) = if (cw_f / ch_f) > PHONE_ASPECT {
                let fit_w = ch_f * PHONE_ASPECT;
                ((cw_f - fit_w) * 0.5, 0.0, fit_w, ch_f)
            } else {
                let fit_h = cw_f / PHONE_ASPECT;
                (0.0, (ch_f - fit_h) * 0.5, cw_f, fit_h)
            };
            let inside = rx >= vx && rx < (vx + vw) && ry >= vy && ry < (vy + vh);
            let nx = (((rx - vx) / vw).clamp(0.0, 1.0) * 4095.0).round() as i32;
            let ny = (((ry - vy) / vh).clamp(0.0, 1.0) * 4095.0).round() as i32;
            Some((nx, ny, inside))
        }
    }

    fn hit_belongs_to_frame(pt: POINT, entry: &ActiveFrameEntry) -> bool {
        unsafe {
            let hit = WindowFromPoint(pt);
            let hit_raw = hit.0 as isize;
            if hit_raw == 0 {
                return false;
            }
            if hit_raw == entry.frame_hwnd || (entry.child_hwnd != 0 && hit_raw == entry.child_hwnd) {
                return true;
            }
            // Check parent in case SDL3 creates an internal child surface HWND
            let mut cur = hit;
            for _ in 0..3 {
                let p = windows::Win32::UI::WindowsAndMessaging::GetParent(cur);
                let Ok(parent) = p else { break };
                let pr = parent.0 as isize;
                if pr == 0 {
                    break;
                }
                if pr == entry.frame_hwnd || (entry.child_hwnd != 0 && pr == entry.child_hwnd) {
                    return true;
                }
                cur = parent;
            }
            false
        }
    }

    unsafe extern "system" fn mouse_ll_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code < 0 {
            return CallNextHookEx(None, code, wparam, lparam);
        }
        let msg = wparam.0 as u32;
        if msg != WM_LBUTTONDOWN
            && msg != WM_LBUTTONUP
            && msg != WM_MOUSEMOVE
            && msg != WM_MOUSEWHEEL
            && msg != WM_RBUTTONDOWN
            && msg != WM_MBUTTONDOWN
        {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let pt = info.pt;

        let Ok(mut reg) = hook_registry().try_lock() else {
            return CallNextHookEx(None, code, wparam, lparam);
        };
        if reg.frames.is_empty() && reg.drag.is_none() {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        match msg {
            WM_MOUSEMOVE => {
                if let Some(drag) = reg.drag.as_mut() {
                    let fhwnd = HWND(drag.frame_hwnd as *mut core::ffi::c_void);
                    if let Some((nx, ny, _)) = map_screen_point_to_4095(fhwnd, pt) {
                        let elapsed_ms = drag.last_sent.elapsed().as_millis();
                        let dx = (nx - drag.last_x).abs();
                        let dy = (ny - drag.last_y).abs();
                        if elapsed_ms >= 7 && (dx >= 4 || dy >= 4) {
                            let speed = ((dx * dx + dy * dy) as f64).sqrt()
                                / (elapsed_ms.max(1) as f64);
                            // Faster finger glide = slightly lighter pressure & narrower contact pad
                            let speed_drop = (speed * 2.2).clamp(0.0, 26.0) as i32;
                            let press =
                                (rand_i32(&mut drag.seed, 92, 114) - speed_drop).clamp(52, 145);
                            let maj =
                                (rand_i32(&mut drag.seed, 32, 40) - speed_drop / 3).clamp(20, 48);
                            let minv = (maj - rand_i32(&mut drag.seed, 5, 9)).clamp(14, maj);
                            let _ = drag
                                .tx
                                .send(format!("M 0 {nx} {ny} {press} {maj} {minv}"));
                            if drag.pinch_mode {
                                let mx = (4095 - nx).clamp(0, 4095);
                                let my = (4095 - ny).clamp(0, 4095);
                                let _ = drag
                                    .tx
                                    .send(format!("M 1 {mx} {my} {} {} {}", press - 3, maj - 1, minv));
                            }
                            drag.last_x = nx;
                            drag.last_y = ny;
                            drag.last_sent = Instant::now();
                        }
                    }
                }
                // Let Windows cursor move freely without eating WM_MOUSEMOVE
                return CallNextHookEx(None, code, wparam, lparam);
            }
            WM_LBUTTONUP => {
                if let Some(drag) = reg.drag.take() {
                    let _ = drag.tx.send("U 0".to_string());
                    if drag.pinch_mode {
                        let _ = drag.tx.send("U 1".to_string());
                    }
                    return LRESULT(1);
                }
                return CallNextHookEx(None, code, wparam, lparam);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL => {
                let matched = reg.frames.iter().find(|entry| {
                    let fhwnd = HWND(entry.frame_hwnd as *mut core::ffi::c_void);
                    if let Some((_, _, inside)) = map_screen_point_to_4095(fhwnd, pt) {
                        inside && hit_belongs_to_frame(pt, entry)
                    } else {
                        false
                    }
                });
                let Some(entry) = matched.cloned() else {
                    return CallNextHookEx(None, code, wparam, lparam);
                };
                let fhwnd = HWND(entry.frame_hwnd as *mut core::ffi::c_void);
                let Some((nx, ny, _)) = map_screen_point_to_4095(fhwnd, pt) else {
                    return CallNextHookEx(None, code, wparam, lparam);
                };

                match msg {
                    WM_LBUTTONDOWN => {
                        let _ = PostMessageW(Some(fhwnd), WM_APP_FOCUS_CHILD, WPARAM(0), LPARAM(0));
                        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                        let press = rand_i32(&mut reg.rng, 78, 108);
                        let maj = rand_i32(&mut reg.rng, 30, 40);
                        let minv = (maj - rand_i32(&mut reg.rng, 5, 9)).clamp(16, maj);
                        let _ = entry
                            .tx
                            .send(format!("D 0 {nx} {ny} {press} {maj} {minv}"));
                        if ctrl_down {
                            let mx = (4095 - nx).clamp(0, 4095);
                            let my = (4095 - ny).clamp(0, 4095);
                            let _ = entry
                                .tx
                                .send(format!("D 1 {mx} {my} {} {} {}", press - 4, maj - 2, minv));
                        }
                        let seed = next_rand(&mut reg.rng);
                        reg.drag = Some(DragState {
                            frame_hwnd: entry.frame_hwnd,
                            tx: entry.tx.clone(),
                            pinch_mode: ctrl_down,
                            last_x: nx,
                            last_y: ny,
                            last_sent: Instant::now(),
                            seed,
                        });
                        return LRESULT(1);
                    }
                    WM_RBUTTONDOWN => {
                        // Right-click = instant hardware Android Back (KEY_BACK = 158)
                        let _ = entry.tx.send("K 158".to_string());
                        return LRESULT(1);
                    }
                    WM_MBUTTONDOWN => {
                        // Middle-click = instant hardware Android Home (KEY_HOME = 172)
                        let _ = entry.tx.send("K 172".to_string());
                        return LRESULT(1);
                    }
                    WM_MOUSEWHEEL => {
                        // Convert mouse wheel notch into a genuine human Bezier thumb flick!
                        if reg.last_wheel_at.elapsed() >= Duration::from_millis(145) {
                            reg.last_wheel_at = Instant::now();
                            let delta = ((info.mouseData >> 16) & 0xFFFF) as i16;
                            let cx = nx.clamp(900, 3200);
                            if delta < 0 {
                                // Wheel down -> swipe finger UP (next video / scroll down)
                                let y1 = 2950 + rand_i32(&mut reg.rng, -160, 160);
                                let y2 = 1080 + rand_i32(&mut reg.rng, -160, 160);
                                let dur = rand_i32(&mut reg.rng, 185, 245);
                                let _ = entry.tx.send(format!("S {cx} {y1} {cx} {y2} {dur}"));
                            } else if delta > 0 {
                                // Wheel up -> swipe finger DOWN (previous video / scroll up)
                                let y1 = 1120 + rand_i32(&mut reg.rng, -160, 160);
                                let y2 = 2980 + rand_i32(&mut reg.rng, -160, 160);
                                let dur = rand_i32(&mut reg.rng, 185, 245);
                                let _ = entry.tx.send(format!("S {cx} {y1} {cx} {y2} {dur}"));
                            }
                        }
                        return LRESULT(1);
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        CallNextHookEx(None, code, wparam, lparam)
    }

    fn ensure_global_mouse_hook() {
        static HOOK_STARTED: OnceLock<()> = OnceLock::new();
        HOOK_STARTED.get_or_init(|| {
            std::thread::spawn(|| unsafe {
                let hinst: HINSTANCE = GetModuleHandleW(None)
                    .map(Into::into)
                    .unwrap_or_default();
                let Ok(hook): Result<HHOOK, _> =
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_ll_proc), Some(hinst), 0)
                else {
                    return;
                };
                let mut msg = MSG::default();
                while windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, None, 0, 0)
                    .as_bool()
                {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = UnhookWindowsHookEx(hook);
            });
        });
    }

    fn spawn_touch_writer(port: u16) -> mpsc::Sender<String> {
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            while let Ok(line) = rx.recv() {
                let _ = send_touch_line(port, &line);
            }
            let _ = send_touch_line(port, "R");
        });
        tx
    }

    fn find_visible_window_for_pid(pid: u32) -> Option<HWND> {
        struct Ctx {
            pid: u32,
            hwnd: Option<HWND>,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut Ctx);
            let mut wpid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut wpid));
            if wpid == ctx.pid && IsWindowVisible(hwnd).as_bool() {
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok()
                    && (rc.right - rc.left) >= 80
                    && (rc.bottom - rc.top) >= 80
                {
                    ctx.hwnd = Some(hwnd);
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let mut ctx = Ctx { pid, hwnd: None };
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
        }
        ctx.hwnd
    }

    unsafe fn read_windows_clipboard_text() -> Option<String> {
        const CF_UNICODETEXT: u32 = 13;
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut result = None;
        if let Ok(hmem) = GetClipboardData(CF_UNICODETEXT) {
            let hglobal = windows::Win32::Foundation::HGLOBAL(hmem.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while len < 4096 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                result = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(hglobal);
            }
        }
        let _ = CloseClipboard();
        result
    }

    struct FrameWndState {
        name: String,
        model_label: String,
        started: Instant,
        percent: Arc<AtomicU8>,
        stage: Arc<Mutex<String>>,
        anchor_out: Arc<Mutex<Option<(i32, i32)>>>,
        embedded_child: Option<HWND>,
        embedded_pid: Option<u32>,
        touch_port: Option<u16>,
        touch_tx: Option<mpsc::Sender<String>>,
        last_title_pct: i32,
    }

    unsafe fn paint_loading_canvas(hwnd: HWND, st: &FrameWndState) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);

        // Double-buffered offscreen bitmap for zero-flicker smooth progress animation
        let mem_dc = CreateCompatibleDC(Some(hdc));
        let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, HGDIOBJ(mem_bmp.0));

        // Background #111316 (COLORREF is 0x00BBGGRR)
        let bg = CreateSolidBrush(COLORREF(0x00161311));
        let _ = FillRect(mem_dc, &rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));

        // Centered elevated dark status card (#181C22 + subtle border #2A313D)
        let card_x = 24;
        let card_w = (w - 48).max(180);
        let card_y = (h / 2) - 135;
        let card_h = 260;
        let card_brush = CreateSolidBrush(COLORREF(0x00221C18));
        let card_pen = CreatePen(PS_SOLID, 1, COLORREF(0x003D312A));
        let old_brush = SelectObject(mem_dc, HGDIOBJ(card_brush.0));
        let old_pen = SelectObject(mem_dc, HGDIOBJ(card_pen.0));
        let _ = RoundRect(
            mem_dc,
            card_x,
            card_y,
            card_x + card_w,
            card_y + card_h,
            18,
            18,
        );
        SelectObject(mem_dc, old_brush);
        SelectObject(mem_dc, old_pen);
        let _ = DeleteObject(HGDIOBJ(card_brush.0));
        let _ = DeleteObject(HGDIOBJ(card_pen.0));

        let _ = SetBkMode(mem_dc, TRANSPARENT);
        let pct = st.percent.load(Ordering::SeqCst).min(100);
        let elapsed = st.started.elapsed().as_secs();
        let stage_text = st
            .stage
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "Đang khởi động...".to_string());

        let font_name = to_wide("Segoe UI");
        let make_font = |size: i32, weight: i32| {
            CreateFontW(
                size,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                FONT_CHARSET(1),
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                FONT_QUALITY(5),
                0,
                PCWSTR(font_name.as_ptr()),
            )
        };

        let f_name = make_font(-19, 600);
        let f_model = make_font(-12, 400);
        let f_pct = make_font(-44, 700);
        let f_stage = make_font(-13, 500);
        let f_meta = make_font(-12, 400);

        let old_font = SelectObject(mem_dc, HGDIOBJ(f_name.0));

        // Phone name
        SetTextColor(mem_dc, COLORREF(0x00F4F4F5));
        let mut r_name = RECT {
            left: card_x + 14,
            top: card_y + 20,
            right: card_x + card_w - 14,
            bottom: card_y + 48,
        };
        let mut name_u16: Vec<u16> = st.name.encode_utf16().collect();
        DrawTextW(mem_dc, &mut name_u16, &mut r_name, DT_CENTER | DT_SINGLELINE);

        // Device preset label
        SelectObject(mem_dc, HGDIOBJ(f_model.0));
        SetTextColor(mem_dc, COLORREF(0x0094A3B8));
        let mut r_model = RECT {
            left: card_x + 14,
            top: card_y + 48,
            right: card_x + card_w - 14,
            bottom: card_y + 68,
        };
        let mut model_u16: Vec<u16> = st.model_label.encode_utf16().collect();
        DrawTextW(mem_dc, &mut model_u16, &mut r_model, DT_CENTER | DT_SINGLELINE);

        // Big bold XX% readout (Emerald #10B981 -> COLORREF 0x0081B910)
        SelectObject(mem_dc, HGDIOBJ(f_pct.0));
        SetTextColor(mem_dc, COLORREF(0x0081B910));
        let mut r_pct = RECT {
            left: card_x + 14,
            top: card_y + 80,
            right: card_x + card_w - 14,
            bottom: card_y + 136,
        };
        let pct_str = format!("{pct}%");
        let mut pct_u16: Vec<u16> = pct_str.encode_utf16().collect();
        DrawTextW(
            mem_dc,
            &mut pct_u16,
            &mut r_pct,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Rounded progress bar track (#262E3B -> COLORREF 0x003B2E26)
        let bar_x = card_x + 22;
        let bar_w = (card_w - 44).max(100);
        let bar_y = card_y + 150;
        let bar_h = 10;

        let track_br = CreateSolidBrush(COLORREF(0x003B2E26));
        let track_pen = CreatePen(PS_SOLID, 1, COLORREF(0x0047382E));
        let ob = SelectObject(mem_dc, HGDIOBJ(track_br.0));
        let op = SelectObject(mem_dc, HGDIOBJ(track_pen.0));
        let _ = RoundRect(mem_dc, bar_x, bar_y, bar_x + bar_w, bar_y + bar_h, 10, 10);
        SelectObject(mem_dc, ob);
        SelectObject(mem_dc, op);
        let _ = DeleteObject(HGDIOBJ(track_br.0));
        let _ = DeleteObject(HGDIOBJ(track_pen.0));

        // Emerald progress fill (#10B981)
        let fill_w = ((bar_w as f64) * (pct as f64 / 100.0)).round() as i32;
        if fill_w >= 4 {
            let fill_br = CreateSolidBrush(COLORREF(0x0081B910));
            let fill_pen = CreatePen(PS_SOLID, 1, COLORREF(0x0099D334));
            let ob2 = SelectObject(mem_dc, HGDIOBJ(fill_br.0));
            let op2 = SelectObject(mem_dc, HGDIOBJ(fill_pen.0));
            let _ = RoundRect(
                mem_dc,
                bar_x,
                bar_y,
                bar_x + fill_w.min(bar_w),
                bar_y + bar_h,
                10,
                10,
            );
            SelectObject(mem_dc, ob2);
            SelectObject(mem_dc, op2);
            let _ = DeleteObject(HGDIOBJ(fill_br.0));
            let _ = DeleteObject(HGDIOBJ(fill_pen.0));
        }

        // Vietnamese stage label
        SelectObject(mem_dc, HGDIOBJ(f_stage.0));
        SetTextColor(mem_dc, COLORREF(0x00E4E4E7));
        let mut r_stage = RECT {
            left: card_x + 16,
            top: card_y + 174,
            right: card_x + card_w - 16,
            bottom: card_y + 216,
        };
        let mut stage_u16: Vec<u16> = stage_text.encode_utf16().collect();
        DrawTextW(mem_dc, &mut stage_u16, &mut r_stage, DT_CENTER | DT_WORDBREAK);

        // Elapsed time subtitle
        SelectObject(mem_dc, HGDIOBJ(f_meta.0));
        SetTextColor(mem_dc, COLORREF(0x0071717A));
        let mut r_meta = RECT {
            left: card_x + 16,
            top: card_y + 224,
            right: card_x + card_w - 16,
            bottom: card_y + 246,
        };
        let meta = format!("Thời gian: {elapsed}s");
        let mut meta_u16: Vec<u16> = meta.encode_utf16().collect();
        DrawTextW(mem_dc, &mut meta_u16, &mut r_meta, DT_CENTER | DT_SINGLELINE);

        SelectObject(mem_dc, old_font);
        let _ = DeleteObject(HGDIOBJ(f_name.0));
        let _ = DeleteObject(HGDIOBJ(f_model.0));
        let _ = DeleteObject(HGDIOBJ(f_pct.0));
        let _ = DeleteObject(HGDIOBJ(f_stage.0));
        let _ = DeleteObject(HGDIOBJ(f_meta.0));

        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem_dc), 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(mem_bmp.0));
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &ps);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut FrameWndState;
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_TIMER => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    if st.embedded_child.is_none() {
                        let pct = st.percent.load(Ordering::SeqCst).min(100) as i32;
                        if pct != st.last_title_pct {
                            st.last_title_pct = pct;
                            let t = to_wide(&format!("{} • {}%", st.name, pct));
                            let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
                        }
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                LRESULT(0)
            }
            WM_MOVE => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    let mut rc = RECT::default();
                    if GetWindowRect(hwnd, &mut rc).is_ok() {
                        if let Ok(mut g) = st.anchor_out.lock() {
                            *g = Some((rc.left, rc.top));
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_SIZE => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    if let Some(child) = st.embedded_child {
                        let mut rc = RECT::default();
                        if GetClientRect(hwnd, &mut rc).is_ok() {
                            let cw = (rc.right - rc.left).max(1);
                            let ch = (rc.bottom - rc.top).max(1);
                            let _ = SetWindowPos(
                                child,
                                None,
                                0,
                                0,
                                cw,
                                ch,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_APP_FOCUS_CHILD | WM_SETFOCUS => {
                if msg == WM_APP_FOCUS_CHILD {
                    let _ = SetForegroundWindow(hwnd);
                    // Focus our own same-process AndroidHubPhoneFrame so WM_KEYDOWN/WM_KEYUP
                    // always arrive reliably and stream directly to guest Keyboard K380!
                    let _ = SetFocus(Some(hwnd));
                }
                LRESULT(0)
            }
            WM_KILLFOCUS => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    if let Some(ref tx) = st.touch_tx {
                        let _ = tx.send("KR".to_string());
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    if let Some(ref tx) = st.touch_tx {
                        let vk = wparam.0 as u32;
                        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                        // Ctrl+V -> paste Windows clipboard text cleanly via Keyboard K380
                        if vk == 0x56 && ctrl_down && msg == WM_KEYDOWN {
                            if let Some(clip) = read_windows_clipboard_text() {
                                let tx_paste = tx.clone();
                                std::thread::spawn(move || {
                                    let _ = tx_paste.send("KU 29".to_string());
                                    let _ = tx_paste.send("KU 97".to_string());
                                    for ch in clip.chars().take(512) {
                                        if let Some((code, shift)) = ascii_char_to_linux_key(ch) {
                                            if shift {
                                                let _ = tx_paste.send("KD 42".to_string());
                                            }
                                            let _ = tx_paste.send(format!("KD {code}"));
                                            std::thread::sleep(Duration::from_millis(6));
                                            let _ = tx_paste.send(format!("KU {code}"));
                                            if shift {
                                                let _ = tx_paste.send("KU 42".to_string());
                                            }
                                            std::thread::sleep(Duration::from_millis(6));
                                        }
                                    }
                                });
                                return LRESULT(0);
                            }
                        }
                        if let Some(linux_code) = win_vk_to_linux_key(vk, lparam.0) {
                            let _ = tx.send(format!("KD {linux_code}"));
                            return LRESULT(0);
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_KEYUP | WM_SYSKEYUP => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    if let Some(ref tx) = st.touch_tx {
                        let vk = wparam.0 as u32;
                        if let Some(linux_code) = win_vk_to_linux_key(vk, lparam.0) {
                            let _ = tx.send(format!("KU {linux_code}"));
                            return LRESULT(0);
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_PAINT => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    if st.embedded_child.is_none() {
                        paint_loading_canvas(hwnd, st);
                        return LRESULT(0);
                    }
                }
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let bg = CreateSolidBrush(COLORREF(0x00161311));
                let _ = FillRect(hdc, &ps.rcPaint, bg);
                let _ = DeleteObject(HGDIOBJ(bg.0));
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                let raw = hwnd.0 as isize;
                if let Ok(mut reg) = hook_registry().lock() {
                    reg.frames.retain(|e| e.frame_hwnd != raw);
                    if let Some(d) = reg.drag.as_ref() {
                        if d.frame_hwnd == raw {
                            let _ = d.tx.send("R".to_string());
                            reg.drag = None;
                        }
                    }
                }
                if !ptr.is_null() {
                    let st = &*ptr;
                    if let Some(tp) = st.touch_port {
                        let _ = send_touch_line(tp, "R");
                    }
                    if let Some(pid) = st.embedded_pid {
                        adb::kill_pid(pid);
                    }
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn spawn_phone_frame_win(
        phone_name: String,
        model_label: String,
        cancel: Arc<AtomicBool>,
    ) -> PhoneFrameHandle {
        static REG: OnceLock<()> = OnceLock::new();

        let handle = PhoneFrameHandle {
            percent: Arc::new(AtomicU8::new(2)),
            stage: Arc::new(Mutex::new("Đang khởi tạo máy ảo...".to_string())),
            ready_title: Arc::new(Mutex::new(format!("{phone_name} ✓"))),
            attach_req: Arc::new(Mutex::new(None)),
            close_flag: Arc::new(AtomicBool::new(false)),
            anchor_pos: Arc::new(Mutex::new(None)),
        };

        let h_thread = handle.clone();
        std::thread::spawn(move || unsafe {
            let Ok(hmod) = GetModuleHandleW(None) else {
                return;
            };
            let hinst: HINSTANCE = hmod.into();
            let class_w = to_wide("AndroidHubPhoneFrame");
            REG.get_or_init(|| {
                let app_icon = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("app.ico")))
                    .filter(|p| p.exists())
                    .and_then(|ico| {
                        let w = to_wide(&ico.to_string_lossy());
                        LoadImageW(
                            None,
                            PCWSTR(w.as_ptr()),
                            IMAGE_ICON,
                            0,
                            0,
                            LR_LOADFROMFILE | LR_DEFAULTSIZE,
                        )
                        .ok()
                    })
                    .map(|h| HICON(h.0))
                    .unwrap_or_default();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: hinst,
                    hIcon: app_icon,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(class_w.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });

            // Create hidden first so DWM dark titlebar applies cleanly BEFORE first paint (zero white flash!)
            let style = WS_OVERLAPPED
                | WS_CAPTION
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_THICKFRAME
                | WS_CLIPCHILDREN;
            let mut win_rc = RECT {
                left: 0,
                top: 0,
                right: DEFAULT_CLIENT_W,
                bottom: DEFAULT_CLIENT_H,
            };
            let _ = AdjustWindowRectEx(&mut win_rc, style, false, Default::default());
            let w = (win_rc.right - win_rc.left).max(320);
            let h = (win_rc.bottom - win_rc.top).max(660);

            let mut work = RECT::default();
            let (x, y) = if SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut RECT as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
            {
                (
                    work.right - w - 42,
                    work.top + ((work.bottom - work.top - h).max(20)) / 2,
                )
            } else {
                (120, 80)
            };

            let title_w = to_wide(&format!("{phone_name} • 2%"));
            let Ok(hwnd) = CreateWindowExW(
                Default::default(),
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                style,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(hinst),
                None,
            ) else {
                return;
            };

            let state = Box::new(FrameWndState {
                name: phone_name,
                model_label,
                started: Instant::now(),
                percent: h_thread.percent.clone(),
                stage: h_thread.stage.clone(),
                anchor_out: h_thread.anchor_pos.clone(),
                embedded_child: None,
                embedded_pid: None,
                touch_port: None,
                touch_tx: None,
                last_title_pct: 2,
            });
            let state_ptr = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            if let Ok(mut g) = h_thread.anchor_pos.lock() {
                *g = Some((x, y));
            }

            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(20),
                &dark as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let caption_bg: u32 = 0x00202020;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(35),
                &caption_bg as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
            let caption_fg: u32 = 0x00E4E4E7;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(36),
                &caption_fg as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );

            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetTimer(Some(hwnd), 1, 150, None);

            let mut msg = MSG::default();
            let mut attached = false;
            let mut last_alive_check = Instant::now();
            let boot_deadline = Instant::now() + Duration::from_secs(180);

            loop {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        let _ = Box::from_raw(state_ptr);
                        return;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                if h_thread.close_flag.load(Ordering::SeqCst)
                    || cancel.load(Ordering::SeqCst)
                    || (!attached && Instant::now() >= boot_deadline)
                {
                    let _ = DestroyWindow(hwnd);
                    continue;
                }

                // Check for scrcpy embed handoff
                if !attached {
                    let pending = h_thread.attach_req.lock().ok().and_then(|mut g| g.take());
                    if let Some((scrcpy_pid, touch_port, title_ready)) = pending {
                        let mut found_child = None;
                        for _ in 0..120 {
                            if let Some(ch) = find_visible_window_for_pid(scrcpy_pid) {
                                found_child = Some(ch);
                                break;
                            }
                            if !adb::is_pid_alive(scrcpy_pid) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        if let Some(child_hwnd) = found_child {
                            // Strip top-level chrome & taskbar icon from scrcpy SDL3 window
                            let cur_style = GetWindowLongPtrW(child_hwnd, GWL_STYLE) as u32;
                            let strip = WS_POPUP.0
                                | WS_CAPTION.0
                                | WS_THICKFRAME.0
                                | WS_MINIMIZEBOX.0
                                | WS_MAXIMIZEBOX.0
                                | WS_SYSMENU.0;
                            let new_style = (cur_style & !strip) | WS_CHILD.0 | WS_VISIBLE.0;
                            SetWindowLongPtrW(child_hwnd, GWL_STYLE, new_style as isize);

                            let cur_ex = GetWindowLongPtrW(child_hwnd, GWL_EXSTYLE) as u32;
                            SetWindowLongPtrW(
                                child_hwnd,
                                GWL_EXSTYLE,
                                (cur_ex & !WS_EX_APPWINDOW.0) as isize,
                            );

                            let _ = SetParent(child_hwnd, Some(hwnd));

                            let mut crc = RECT::default();
                            let _ = GetClientRect(hwnd, &mut crc);
                            let cw = (crc.right - crc.left).max(1);
                            let ch = (crc.bottom - crc.top).max(1);
                            let _ = SetWindowPos(
                                child_hwnd,
                                None,
                                0,
                                0,
                                cw,
                                ch,
                                SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                            );

                            let ready_w = to_wide(&title_ready);
                            let _ = SetWindowTextW(hwnd, PCWSTR(ready_w.as_ptr()));

                            let st = &mut *state_ptr;
                            st.embedded_child = Some(child_hwnd);
                            st.embedded_pid = Some(scrcpy_pid);
                            st.touch_port = touch_port;

                            if let Some(tp) = touch_port {
                                ensure_global_mouse_hook();
                                let tx = spawn_touch_writer(tp);
                                st.touch_tx = Some(tx.clone());
                                if let Ok(mut reg) = hook_registry().lock() {
                                    let raw = hwnd.0 as isize;
                                    reg.frames.retain(|e| e.frame_hwnd != raw);
                                    reg.frames.push(ActiveFrameEntry {
                                        frame_hwnd: raw,
                                        child_hwnd: child_hwnd.0 as isize,
                                        tx,
                                    });
                                }
                            }
                            attached = true;
                            let _ = SetFocus(Some(hwnd));
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        } else {
                            // scrcpy failed to show window: close loading frame cleanly
                            let _ = DestroyWindow(hwnd);
                            continue;
                        }
                    }
                } else if last_alive_check.elapsed() >= Duration::from_millis(800) {
                    last_alive_check = Instant::now();
                    let st = &*state_ptr;
                    if let Some(pid) = st.embedded_pid {
                        if !adb::is_pid_alive(pid) {
                            let _ = DestroyWindow(hwnd);
                            continue;
                        }
                    }
                }

                std::thread::sleep(Duration::from_millis(25));
            }
        });

        handle
    }
}

#[cfg(windows)]
pub fn spawn_phone_frame(
    phone_name: String,
    model_label: String,
    cancel: Arc<AtomicBool>,
) -> PhoneFrameHandle {
    win_frame::spawn_phone_frame_win(phone_name, model_label, cancel)
}

#[cfg(not(windows))]
pub fn spawn_phone_frame(
    phone_name: String,
    _model_label: String,
    _cancel: Arc<AtomicBool>,
) -> PhoneFrameHandle {
    PhoneFrameHandle {
        percent: Arc::new(AtomicU8::new(0)),
        stage: Arc::new(Mutex::new(String::new())),
        ready_title: Arc::new(Mutex::new(format!("{phone_name} ✓"))),
        attach_req: Arc::new(Mutex::new(None)),
        close_flag: Arc::new(AtomicBool::new(false)),
        anchor_pos: Arc::new(Mutex::new(None)),
    }
}
