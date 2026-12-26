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
use crate::phone_toolbar::{self, ToolbarAction, TOOLBAR_COLLAPSED_WIDTH, TOOLBAR_WIDTH};
use crate::touch_overlay::TouchOverlayHandle;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Real-time Master -> Slaves live mirror sync configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSyncConfig {
    pub enabled: bool,
    pub master_serial: String,
    pub slave_serials: Vec<String>,
    pub humanize: bool,
}

impl Default for LiveSyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            master_serial: String::new(),
            slave_serials: Vec::new(),
            humanize: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSyncStatus {
    pub enabled: bool,
    pub master_serial: String,
    pub slave_serials: Vec<String>,
    pub humanize: bool,
    pub active_frames: Vec<String>,
}

fn live_sync_store() -> &'static Mutex<LiveSyncConfig> {
    static STORE: OnceLock<Mutex<LiveSyncConfig>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(LiveSyncConfig::default()))
}

pub fn get_live_sync_config() -> LiveSyncConfig {
    live_sync_store().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn set_live_sync_config(mut cfg: LiveSyncConfig) -> LiveSyncConfig {
    cfg.master_serial = cfg.master_serial.trim().to_string();
    let mut dedup: Vec<String> = Vec::new();
    for s in cfg.slave_serials.into_iter() {
        let t = s.trim().to_string();
        if !t.is_empty() && t != cfg.master_serial && !dedup.contains(&t) {
            dedup.push(t);
        }
    }
    cfg.slave_serials = dedup;
    if cfg.master_serial.is_empty() || cfg.slave_serials.is_empty() {
        cfg.enabled = false;
    }
    if let Ok(mut g) = live_sync_store().lock() {
        *g = cfg.clone();
    }
    cfg
}

pub fn get_live_sync_status() -> LiveSyncStatus {
    let cfg = get_live_sync_config();
    LiveSyncStatus {
        enabled: cfg.enabled,
        master_serial: cfg.master_serial,
        slave_serials: cfg.slave_serials,
        humanize: cfg.humanize,
        active_frames: list_active_frame_serials(),
    }
}

fn live_sync_role(serial: Option<&str>) -> Option<bool> {
    let s = serial?.trim();
    if s.is_empty() {
        return None;
    }
    let g = live_sync_store().try_lock().ok()?;
    if !g.enabled {
        return None;
    }
    if g.master_serial == s {
        Some(true)
    } else if g.slave_serials.iter().any(|x| x == s) {
        Some(false)
    } else {
        None
    }
}

fn get_or_spawn_touch_writer(port: u16) -> mpsc::Sender<String> {
    static WRITERS: OnceLock<Mutex<HashMap<u16, mpsc::Sender<String>>>> = OnceLock::new();
    let map = WRITERS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = map.lock().unwrap();
    if let Some(tx) = g.get(&port) {
        return tx.clone();
    }
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        while let Ok(line) = rx.recv() {
            let _ = send_touch_line(port, &line);
        }
        let _ = send_touch_line(port, "R");
    });
    g.insert(port, tx.clone());
    tx
}

/// Resolves active live-sync slave touch writers + humanize flag when `master_serial` is the active Master.
fn resolve_live_sync_slaves(master_serial: &str) -> (bool, Vec<(String, mpsc::Sender<String>)>) {
    if master_serial.is_empty() {
        return (false, Vec::new());
    }
    let Ok(cfg) = live_sync_store().try_lock() else {
        return (false, Vec::new());
    };
    if !cfg.enabled || cfg.master_serial != master_serial || cfg.slave_serials.is_empty() {
        return (false, Vec::new());
    }
    let humanize = cfg.humanize;
    let slaves = cfg.slave_serials.clone();
    drop(cfg);

    let mut out = Vec::with_capacity(slaves.len());
    for s in slaves {
        if let Some(tp) = touch_port_from_serial(&s) {
            out.push((s, get_or_spawn_touch_writer(tp)));
        }
    }
    (humanize, out)
}

fn broadcast_line_to_slaves(master_serial: Option<&str>, line: &str) {
    let Some(ms) = master_serial else {
        return;
    };
    let (_, slaves) = resolve_live_sync_slaves(ms);
    for (_, tx) in slaves {
        let _ = tx.send(line.to_string());
    }
}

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

/// Handle to a live native `AndroidHubPhoneFrame` window (progress splash -> live embedded 60 FPS phone + QTV toolbar).
#[derive(Clone)]
pub struct PhoneFrameHandle {
    percent: Arc<AtomicU8>,
    stage: Arc<Mutex<String>>,
    ready_title: Arc<Mutex<String>>,
    attach_req: Arc<Mutex<Option<(u32, Option<u16>, Option<String>, String)>>>,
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

    pub fn attach_scrcpy(
        &self,
        scrcpy_pid: u32,
        touch_port: Option<u16>,
        serial: Option<String>,
        title_ready: &str,
    ) {
        self.percent.store(100, Ordering::SeqCst);
        if let Ok(mut g) = self.stage.lock() {
            *g = "Sẵn sàng!".to_string();
        }
        if let Ok(mut g) = self.ready_title.lock() {
            *g = title_ready.to_string();
        }
        if let Ok(mut req) = self.attach_req.lock() {
            *req = Some((scrcpy_pid, touch_port, serial, title_ready.to_string()));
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
    use windows::core::{BOOL, PCWSTR};
    use windows::Win32::Foundation::{
        COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, ClientToScreen, CreateBitmap, CreateCompatibleBitmap,
        CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush, DeleteDC,
        DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetDeviceCaps, InvalidateRect,
        ReleaseDC, RoundRect, ScreenToClient, SelectObject, SetBkMode, SetTextColor, BITMAPINFO,
        BITMAPV5HEADER, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
        FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, HGDIOBJ,
        LOGPIXELSX, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
    };
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        EnableWindow, GetAsyncKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
        VK_CONTROL,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRectEx, CallNextHookEx, CreateIconIndirect, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyWindow, DispatchMessageW, EnumWindows, GetClientRect, GetCursorPos,
        GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, LoadCursorW, LoadImageW, PeekMessageW, PostMessageW, PostQuitMessage,
        RegisterClassW, SetCursor, SetForegroundWindow, SetParent, SetTimer, SetWindowLongPtrW,
        SetWindowPos, SetWindowTextW, SetWindowsHookExW, ShowWindow, SystemParametersInfoW,
        TranslateMessage, UnhookWindowsHookEx, WindowFromPoint, GWLP_USERDATA, GWL_EXSTYLE,
        GWL_STYLE, HCURSOR, HHOOK, HICON, HWND_NOTOPMOST, HWND_TOPMOST, ICONINFO, IDC_ARROW,
        IDC_HAND, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE, MSG, MSLLHOOKSTRUCT, PM_REMOVE,
        SPI_GETWORKAREA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SWP_SHOWWINDOW, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WH_MOUSE_LL, WM_APP,
        WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_PAINT,
        WM_RBUTTONDOWN, WM_SETCURSOR, WM_SETFOCUS, WM_SIZE, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
        WNDCLASSW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    const WM_APP_FOCUS_CHILD: u32 = WM_APP + 11;
    const WM_APP_TOUCH_STATE: u32 = WM_APP + 12;
    const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
    // Exact 9:20 phone viewport (297x660) + right QTV-style sidebar (48px) = 345x660 client area
    const DEFAULT_SCREEN_W: i32 = 297;
    const DEFAULT_CLIENT_W: i32 = DEFAULT_SCREEN_W + TOOLBAR_WIDTH;
    const DEFAULT_CLIENT_H: i32 = 660;
    const PHONE_ASPECT: f64 = 1080.0 / 2400.0;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[derive(Clone)]
    struct ActiveFrameEntry {
        frame_hwnd: isize,
        child_hwnd: isize,
        serial: String,
        toolbar_w: Arc<AtomicI32>,
        tx: mpsc::Sender<String>,
        overlay: TouchOverlayHandle,
    }

    struct SlaveDragTarget {
        tx: mpsc::Sender<String>,
        overlay: Option<TouchOverlayHandle>,
        ox: i32,
        oy: i32,
        seed: u32,
    }

    struct DragState {
        frame_hwnd: isize,
        toolbar_w: Arc<AtomicI32>,
        tx: mpsc::Sender<String>,
        overlay: TouchOverlayHandle,
        slaves: Vec<SlaveDragTarget>,
        humanize_slaves: bool,
        pinch_mode: bool,
        start_x: i32,
        start_y: i32,
        moved_dist: i32,
        last_x: i32,
        last_y: i32,
        last_press: i32,
        last_maj: i32,
        last_min: i32,
        last_sent: Instant,
        samples: [(i32, i32, Instant); 5],
        sample_count: usize,
        seed: u32,
    }

    impl DragState {
        fn push_sample(&mut self, x: i32, y: i32, now: Instant) {
            if self.sample_count < self.samples.len() {
                self.samples[self.sample_count] = (x, y, now);
                self.sample_count += 1;
            } else {
                self.samples.copy_within(1.., 0);
                self.samples[4] = (x, y, now);
            }
        }

        /// Computes release velocity `(vx, vy)` in 4095-units/ms over the trailing 10..60ms window.
        fn release_velocity(&self, now: Instant) -> (f64, f64) {
            if self.sample_count < 2 {
                return (0.0, 0.0);
            }
            let latest = self.samples[self.sample_count - 1];
            let mut anchor = self.samples[0];
            for idx in (0..self.sample_count - 1).rev() {
                let s = self.samples[idx];
                let age_ms = now.saturating_duration_since(s.2).as_secs_f64() * 1000.0;
                anchor = s;
                if age_ms >= 14.0 {
                    break;
                }
            }
            let dt_ms = latest.2.saturating_duration_since(anchor.2).as_secs_f64() * 1000.0;
            let staleness_ms = now.saturating_duration_since(latest.2).as_secs_f64() * 1000.0;
            if dt_ms < 2.0 || staleness_ms > 55.0 {
                return (0.0, 0.0);
            }
            ((latest.0 - anchor.0) as f64 / dt_ms, (latest.1 - anchor.1) as f64 / dt_ms)
        }
    }

    struct HookRegistry {
        frames: Vec<ActiveFrameEntry>,
        drag: Option<DragState>,
        last_wheel_at: Instant,
        wheel_burst: u8,
        rng: u32,
    }

    fn hook_registry() -> &'static Mutex<HookRegistry> {
        static REG: OnceLock<Mutex<HookRegistry>> = OnceLock::new();
        REG.get_or_init(|| {
            Mutex::new(HookRegistry {
                frames: Vec::new(),
                drag: None,
                last_wheel_at: Instant::now() - Duration::from_secs(1),
                wheel_burst: 0,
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

    fn map_screen_point_to_4095(
        frame_hwnd: HWND,
        pt: POINT,
        toolbar_w: i32,
    ) -> Option<(i32, i32, bool)> {
        unsafe {
            if !IsWindow(Some(frame_hwnd)).as_bool() || IsIconic(frame_hwnd).as_bool() {
                return None;
            }
            let mut rc = RECT::default();
            if GetClientRect(frame_hwnd, &mut rc).is_err() {
                return None;
            }
            let total_cw = rc.right - rc.left;
            let cw = (total_cw - toolbar_w.max(0)).max(1);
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
            // Compute exact aspect-fitted video rect inside the left phone pane (excluding right toolbar rail!)
            let (vx, vy, vw, vh) = if (cw_f / ch_f) > PHONE_ASPECT {
                let fit_w = ch_f * PHONE_ASPECT;
                ((cw_f - fit_w) * 0.5, 0.0, fit_w, ch_f)
            } else {
                let fit_h = cw_f / PHONE_ASPECT;
                (0.0, (ch_f - fit_h) * 0.5, cw_f, fit_h)
            };
            let inside = rx >= vx && rx < (vx + vw) && ry >= vy && ry < (vy + vh) && rx < cw_f;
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
                    let tw = drag.toolbar_w.load(Ordering::Relaxed);
                    if let Some((nx, ny, _)) = map_screen_point_to_4095(fhwnd, pt, tw) {
                        let now = Instant::now();
                        let elapsed_ms = drag.last_sent.elapsed().as_millis();
                        let dx = (nx - drag.last_x).abs();
                        let dy = (ny - drag.last_y).abs();
                        // High-resolution 125Hz streaming (every >=6ms, >=1 unit) for buttery real-phone swipes
                        if elapsed_ms >= 6 && (dx >= 1 || dy >= 1) {
                            let speed = ((dx * dx + dy * dy) as f64).sqrt()
                                / (elapsed_ms.max(1) as f64);
                            let speed_drop = (speed * 1.9).clamp(0.0, 24.0) as i32;
                            let press =
                                (rand_i32(&mut drag.seed, 92, 114) - speed_drop).clamp(50, 145);
                            let maj =
                                (rand_i32(&mut drag.seed, 31, 39) - speed_drop / 3).clamp(20, 48);
                            let minv = (maj - rand_i32(&mut drag.seed, 5, 9)).clamp(14, maj);
                            let _ = drag
                                .tx
                                .send(format!("M 0 {nx} {ny} {press} {maj} {minv}"));
                            drag.overlay.on_move(nx, ny, drag.pinch_mode);
                            if drag.pinch_mode {
                                let mx = (4095 - nx).clamp(0, 4095);
                                let my = (4095 - ny).clamp(0, 4095);
                                let _ = drag
                                    .tx
                                    .send(format!("M 1 {mx} {my} {} {} {}", press - 3, maj - 1, minv));
                            }
                            // Real-time mirror to active Slave devices with independent organic physics
                            for sl in drag.slaves.iter_mut() {
                                let (jx, jy) = if drag.humanize_slaves {
                                    (rand_i32(&mut sl.seed, -1, 1), rand_i32(&mut sl.seed, -1, 1))
                                } else {
                                    (0, 0)
                                };
                                let sx = (nx + sl.ox + jx).clamp(0, 4095);
                                let sy = (ny + sl.oy + jy).clamp(0, 4095);
                                let sp = (rand_i32(&mut sl.seed, 90, 115) - speed_drop).clamp(50, 145);
                                let sm = (rand_i32(&mut sl.seed, 30, 39) - speed_drop / 3).clamp(20, 48);
                                let sn = (sm - rand_i32(&mut sl.seed, 5, 9)).clamp(14, sm);
                                let _ = sl.tx.send(format!("M 0 {sx} {sy} {sp} {sm} {sn}"));
                                if let Some(ref ov) = sl.overlay {
                                    ov.on_move(sx, sy, drag.pinch_mode);
                                }
                                if drag.pinch_mode {
                                    let smx = (4095 - sx).clamp(0, 4095);
                                    let smy = (4095 - sy).clamp(0, 4095);
                                    let _ = sl
                                        .tx
                                        .send(format!("M 1 {smx} {smy} {} {} {}", sp - 3, sm - 1, sn));
                                }
                            }
                            drag.moved_dist = drag.moved_dist.saturating_add(dx + dy);
                            drag.last_x = nx;
                            drag.last_y = ny;
                            drag.last_press = press;
                            drag.last_maj = maj;
                            drag.last_min = minv;
                            drag.last_sent = now;
                            drag.push_sample(nx, ny, now);
                        }
                    }
                }
                // Let Windows cursor move freely without eating WM_MOUSEMOVE
                return CallNextHookEx(None, code, wparam, lparam);
            }
            WM_LBUTTONUP => {
                if let Some(mut drag) = reg.drag.take() {
                    let now = Instant::now();
                    let fhwnd = HWND(drag.frame_hwnd as *mut core::ffi::c_void);
                    let tw = drag.toolbar_w.load(Ordering::Relaxed);
                    if let Some((nx, ny, _)) = map_screen_point_to_4095(fhwnd, pt, tw) {
                        let step_d = (nx - drag.last_x).abs() + (ny - drag.last_y).abs();
                        if step_d > 0 {
                            drag.moved_dist = drag.moved_dist.saturating_add(step_d);
                            drag.last_x = nx;
                            drag.last_y = ny;
                            drag.push_sample(nx, ny, now);
                        }
                    }
                    let total_span = (drag.last_x - drag.start_x).abs()
                        + (drag.last_y - drag.start_y).abs();
                    if drag.moved_dist < 56 && total_span < 48 {
                        // Crisp human tap: organic 1-frame finger pad micro-roll & bloom, then clean lift
                        let rx = (drag.last_x + rand_i32(&mut drag.seed, -2, 2)).clamp(0, 4095);
                        let ry = (drag.last_y + rand_i32(&mut drag.seed, -2, 2)).clamp(0, 4095);
                        let bp = (drag.last_press + rand_i32(&mut drag.seed, 10, 18)).clamp(65, 165);
                        let bm = (drag.last_maj + rand_i32(&mut drag.seed, 2, 4)).clamp(24, 52);
                        let bn = (drag.last_min + rand_i32(&mut drag.seed, 1, 3)).clamp(16, bm);
                        let _ = drag.tx.send(format!("M 0 {rx} {ry} {bp} {bm} {bn}"));
                        let _ = drag.tx.send("U 0 1".to_string());
                        for sl in drag.slaves.iter_mut() {
                            let srx = (drag.last_x + sl.ox + rand_i32(&mut sl.seed, -2, 2)).clamp(0, 4095);
                            let sry = (drag.last_y + sl.oy + rand_i32(&mut sl.seed, -2, 2)).clamp(0, 4095);
                            let sbp = (bp + rand_i32(&mut sl.seed, -6, 6)).clamp(65, 165);
                            let _ = sl.tx.send(format!("M 0 {srx} {sry} {sbp} {bm} {bn}"));
                            let _ = sl.tx.send("U 0 1".to_string());
                        }
                    } else {
                        // Real swipe/fling: flush exact final point + velocity lift-off projection, ZERO brake!
                        let (vx, vy) = drag.release_velocity(now);
                        let speed = (vx * vx + vy * vy).sqrt();
                        if speed > 0.35 {
                            let fx = (drag.last_x as f64 + vx * 4.5).round().clamp(0.0, 4095.0) as i32;
                            let fy = (drag.last_y as f64 + vy * 4.5).round().clamp(0.0, 4095.0) as i32;
                            let fp = ((drag.last_press * 68) / 100).clamp(28, 130);
                            let fm = ((drag.last_maj * 86) / 100).clamp(18, 46);
                            let fn_ = ((drag.last_min * 86) / 100).clamp(14, fm);
                            let _ = drag.tx.send(format!("M 0 {fx} {fy} {fp} {fm} {fn_}"));
                            for sl in drag.slaves.iter_mut() {
                                let sfx = (fx + sl.ox).clamp(0, 4095);
                                let sfy = (fy + sl.oy).clamp(0, 4095);
                                let _ = sl.tx.send(format!("M 0 {sfx} {sfy} {fp} {fm} {fn_}"));
                            }
                        } else {
                            let _ = drag.tx.send(format!(
                                "M 0 {} {} {} {} {}",
                                drag.last_x, drag.last_y, drag.last_press, drag.last_maj, drag.last_min
                            ));
                            for sl in drag.slaves.iter_mut() {
                                let sx = (drag.last_x + sl.ox).clamp(0, 4095);
                                let sy = (drag.last_y + sl.oy).clamp(0, 4095);
                                let _ = sl.tx.send(format!(
                                    "M 0 {sx} {sy} {} {} {}",
                                    drag.last_press, drag.last_maj, drag.last_min
                                ));
                            }
                        }
                        let _ = drag.tx.send("U 0 0".to_string());
                        for sl in drag.slaves.iter() {
                            let _ = sl.tx.send("U 0 0".to_string());
                        }
                    }
                    if drag.pinch_mode {
                        let _ = drag.tx.send("U 1 0".to_string());
                        for sl in drag.slaves.iter() {
                            let _ = sl.tx.send("U 1 0".to_string());
                        }
                    }
                    drag.overlay.on_up(drag.last_x, drag.last_y);
                    for sl in drag.slaves.iter() {
                        if let Some(ref ov) = sl.overlay {
                            ov.on_up((drag.last_x + sl.ox).clamp(0, 4095), (drag.last_y + sl.oy).clamp(0, 4095));
                        }
                    }
                    let _ = PostMessageW(Some(fhwnd), WM_APP_TOUCH_STATE, WPARAM(0), LPARAM(0));
                    return LRESULT(1);
                }
                return CallNextHookEx(None, code, wparam, lparam);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL => {
                let matched = reg.frames.iter().find(|entry| {
                    let fhwnd = HWND(entry.frame_hwnd as *mut core::ffi::c_void);
                    let tw = entry.toolbar_w.load(Ordering::Relaxed);
                    if let Some((_, _, inside)) = map_screen_point_to_4095(fhwnd, pt, tw) {
                        inside && hit_belongs_to_frame(pt, entry)
                    } else {
                        false
                    }
                });
                let Some(entry) = matched.cloned() else {
                    return CallNextHookEx(None, code, wparam, lparam);
                };
                let fhwnd = HWND(entry.frame_hwnd as *mut core::ffi::c_void);
                let tw = entry.toolbar_w.load(Ordering::Relaxed);
                let Some((nx, ny, _)) = map_screen_point_to_4095(fhwnd, pt, tw) else {
                    return CallNextHookEx(None, code, wparam, lparam);
                };

                match msg {
                    WM_LBUTTONDOWN => {
                        let _ = PostMessageW(Some(fhwnd), WM_APP_FOCUS_CHILD, WPARAM(0), LPARAM(0));
                        let _ = PostMessageW(Some(fhwnd), WM_APP_TOUCH_STATE, WPARAM(1), LPARAM(0));
                        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                        let press = rand_i32(&mut reg.rng, 74, 102);
                        let maj = rand_i32(&mut reg.rng, 29, 39);
                        let minv = (maj - rand_i32(&mut reg.rng, 5, 9)).clamp(16, maj);
                        let _ = entry
                            .tx
                            .send(format!("D 0 {nx} {ny} {press} {maj} {minv}"));
                        entry.overlay.on_down(nx, ny, ctrl_down);
                        if ctrl_down {
                            let mx = (4095 - nx).clamp(0, 4095);
                            let my = (4095 - ny).clamp(0, 4095);
                            let _ = entry
                                .tx
                                .send(format!("D 1 {mx} {my} {} {} {}", press - 4, maj - 2, minv));
                        }
                        let now = Instant::now();
                        let seed = next_rand(&mut reg.rng);
                        let (humanize_slaves, raw_slaves) = resolve_live_sync_slaves(&entry.serial);
                        let mut slaves = Vec::with_capacity(raw_slaves.len());
                        for (s_ser, stx) in raw_slaves {
                            let mut s_seed = next_rand(&mut reg.rng);
                            let (ox, oy) = if humanize_slaves {
                                (rand_i32(&mut s_seed, -10, 10), rand_i32(&mut s_seed, -10, 10))
                            } else {
                                (0, 0)
                            };
                            let sx = (nx + ox).clamp(0, 4095);
                            let sy = (ny + oy).clamp(0, 4095);
                            let sp = rand_i32(&mut s_seed, 74, 104);
                            let sm = rand_i32(&mut s_seed, 29, 39);
                            let sn = (sm - rand_i32(&mut s_seed, 5, 9)).clamp(16, sm);
                            let _ = stx.send(format!("D 0 {sx} {sy} {sp} {sm} {sn}"));
                            if ctrl_down {
                                let smx = (4095 - sx).clamp(0, 4095);
                                let smy = (4095 - sy).clamp(0, 4095);
                                let _ = stx.send(format!("D 1 {smx} {smy} {} {} {}", sp - 4, sm - 2, sn));
                            }
                            let slave_ov = reg
                                .frames
                                .iter()
                                .find(|f| f.serial == s_ser)
                                .map(|f| f.overlay.clone());
                            if let Some(ref ov) = slave_ov {
                                ov.on_down(sx, sy, ctrl_down);
                            }
                            slaves.push(SlaveDragTarget {
                                tx: stx,
                                overlay: slave_ov,
                                ox,
                                oy,
                                seed: s_seed,
                            });
                        }
                        reg.drag = Some(DragState {
                            frame_hwnd: entry.frame_hwnd,
                            toolbar_w: entry.toolbar_w.clone(),
                            tx: entry.tx.clone(),
                            overlay: entry.overlay.clone(),
                            slaves,
                            humanize_slaves,
                            pinch_mode: ctrl_down,
                            start_x: nx,
                            start_y: ny,
                            moved_dist: 0,
                            last_x: nx,
                            last_y: ny,
                            last_press: press,
                            last_maj: maj,
                            last_min: minv,
                            last_sent: now,
                            samples: [(nx, ny, now); 5],
                            sample_count: 1,
                            seed,
                        });
                        return LRESULT(1);
                    }
                    WM_RBUTTONDOWN => {
                        // Right-click = instant hardware Android Back (KEY_BACK = 158)
                        let _ = entry.tx.send("K 158".to_string());
                        broadcast_line_to_slaves(Some(&entry.serial), "K 158");
                        return LRESULT(1);
                    }
                    WM_MBUTTONDOWN => {
                        // Middle-click = instant hardware Android Home (KEY_HOME = 172)
                        let _ = entry.tx.send("K 172".to_string());
                        broadcast_line_to_slaves(Some(&entry.serial), "K 172");
                        return LRESULT(1);
                    }
                    WM_MOUSEWHEEL => {
                        // Proportional, interruptible human thumb scroll (smooth 18% single notch, accelerates to 28% on rapid wheel)
                        let gap_ms = reg.last_wheel_at.elapsed().as_millis();
                        if gap_ms >= 65 {
                            if gap_ms < 230 {
                                reg.wheel_burst = reg.wheel_burst.saturating_add(1).min(4);
                            } else {
                                reg.wheel_burst = 0;
                            }
                            reg.last_wheel_at = Instant::now();
                            let delta = ((info.mouseData >> 16) & 0xFFFF) as i16;
                            let cx = nx.clamp(750, 3350);
                            let cy = ny.clamp(1200, 2900);
                            let base_dist = if reg.wheel_burst >= 2 { 1140 } else { 760 };
                            let jitter = rand_i32(&mut reg.rng, -65, 65);
                            let dur = if reg.wheel_burst >= 2 {
                                rand_i32(&mut reg.rng, 120, 155)
                            } else {
                                rand_i32(&mut reg.rng, 145, 185)
                            };
                            if delta != 0 {
                                let sign = if delta < 0 { -1 } else { 1 };
                                let dy = sign * (base_dist + jitter);
                                let _ = entry.tx.send(format!("W {cx} {cy} {dy} {dur}"));
                                entry.overlay.on_wheel_flick(cx, cy, dy, dur);
                                let (humanize, slaves) = resolve_live_sync_slaves(&entry.serial);
                                for (s_ser, stx) in slaves {
                                    let (scx, scy, sdy, sdur) = if humanize {
                                        (
                                            (cx + rand_i32(&mut reg.rng, -45, 45)).clamp(750, 3350),
                                            (cy + rand_i32(&mut reg.rng, -45, 45)).clamp(1200, 2900),
                                            sign * (base_dist + rand_i32(&mut reg.rng, -75, 75)),
                                            (dur + rand_i32(&mut reg.rng, -15, 18)).clamp(100, 220),
                                        )
                                    } else {
                                        (cx, cy, dy, dur)
                                    };
                                    let _ = stx.send(format!("W {scx} {scy} {sdy} {sdur}"));
                                    if let Some(sf) = reg.frames.iter().find(|f| f.serial == s_ser) {
                                        sf.overlay.on_wheel_flick(scx, scy, sdy, sdur);
                                    }
                                }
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
        ready_title: String,
        started: Instant,
        percent: Arc<AtomicU8>,
        stage: Arc<Mutex<String>>,
        anchor_out: Arc<Mutex<Option<(i32, i32)>>>,
        embedded_child: Option<HWND>,
        embedded_pid: Option<u32>,
        serial: Option<String>,
        touch_port: Option<u16>,
        touch_tx: Option<mpsc::Sender<String>>,
        last_title_pct: i32,
        last_title_text: String,
        status_flash: Arc<Mutex<Option<(String, Instant)>>>,
        hovered_btn: Option<ToolbarAction>,
        pressed_btn: Option<ToolbarAction>,
        pinned: bool,
        muted: bool,
        ime_visible: bool,
        rotated_landscape: bool,
        collapsed: bool,
        tracking_leave: bool,
        touch_pressing: bool,
        touch_cursor: Option<HCURSOR>,
        touch_cursor_pressed: Option<HCURSOR>,
        toolbar_w_shared: Arc<AtomicI32>,
    }

    /// Creates a 4x4 supersampled translucent circular fingertip touch cursor matching QTV Hub's
    /// exact 6-ring concentric geometry (`26px @ 96 DPI`, centered hotspot).
    unsafe fn create_qtv_touch_cursor(pressed: bool) -> Option<HCURSOR> {
        let screen_dc = GetDC(None);
        let dpi = if !screen_dc.is_invalid() {
            let d = GetDeviceCaps(Some(screen_dc), LOGPIXELSX);
            let _ = ReleaseDC(None, screen_dc);
            if d > 0 { d } else { 96 }
        } else {
            96
        };
        let sz = (((dpi as f32) * 26.0 / 96.0) + 0.5) as i32;
        let sz = sz.clamp(20, 96);
        let pixels = super::render_qtv_touch_cursor_bgra(sz, pressed);

        let mut bi = BITMAPV5HEADER::default();
        bi.bV5Size = std::mem::size_of::<BITMAPV5HEADER>() as u32;
        bi.bV5Width = sz;
        bi.bV5Height = -sz;
        bi.bV5Planes = 1;
        bi.bV5BitCount = 32;
        bi.bV5Compression = windows::Win32::Graphics::Gdi::BI_COMPRESSION(3); // BI_BITFIELDS
        bi.bV5RedMask = 0x00FF0000;
        bi.bV5GreenMask = 0x0000FF00;
        bi.bV5BlueMask = 0x000000FF;
        bi.bV5AlphaMask = 0xFF000000;

        let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let dc = GetDC(None);
        let hbm_color = CreateDIBSection(
            Some(dc),
            &bi as *const BITMAPV5HEADER as *const BITMAPINFO,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        );
        let _ = ReleaseDC(None, dc);
        let Ok(hbm_color) = hbm_color else {
            return None;
        };
        if bits_ptr.is_null() {
            let _ = DeleteObject(HGDIOBJ(hbm_color.0));
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits_ptr as *mut u32, pixels.len());

        let hbm_mask = CreateBitmap(sz, sz, 1, 1, None);
        if hbm_mask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(hbm_color.0));
            return None;
        }
        let ii = ICONINFO {
            fIcon: BOOL(0),
            xHotspot: (sz / 2) as u32,
            yHotspot: (sz / 2) as u32,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        icon.map(|ic| HCURSOR(ic.0))
    }

    unsafe fn apply_frame_cursor(hwnd: HWND, st: &mut FrameWndState) -> bool {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() || !ScreenToClient(hwnd, &mut pt).as_bool() {
            return false;
        }
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc).is_err() {
            return false;
        }
        let cw = (rc.right - rc.left).max(1);
        let ch = (rc.bottom - rc.top).max(1);
        let bar_x = (cw - st.sidebar_w()).max(0);

        if st.embedded_child.is_some()
            && st.touch_port.is_some()
            && pt.x >= 0
            && pt.x < bar_x
            && pt.y >= 0
            && pt.y < ch
        {
            if st.touch_cursor.is_none() {
                st.touch_cursor = create_qtv_touch_cursor(false);
            }
            if st.touch_cursor_pressed.is_none() {
                st.touch_cursor_pressed = create_qtv_touch_cursor(true);
            }
            let cur = if st.touch_pressing {
                st.touch_cursor_pressed.or(st.touch_cursor)
            } else {
                st.touch_cursor
            };
            if let Some(c) = cur {
                SetCursor(Some(c));
                return true;
            }
        }
        if st.hovered_btn.is_some() {
            if let Ok(hand) = LoadCursorW(None, IDC_HAND) {
                SetCursor(Some(hand));
                return true;
            }
        }
        if let Ok(arrow) = LoadCursorW(None, IDC_ARROW) {
            SetCursor(Some(arrow));
            return true;
        }
        false
    }

    impl FrameWndState {
        fn sidebar_w(&self) -> i32 {
            if self.collapsed {
                TOOLBAR_COLLAPSED_WIDTH
            } else {
                TOOLBAR_WIDTH
            }
        }
    }

    fn set_flash_status(flash: &Arc<Mutex<Option<(String, Instant)>>>, msg: impl Into<String>) {
        if let Ok(mut g) = flash.lock() {
            *g = Some((msg.into(), Instant::now() + Duration::from_millis(2400)));
        }
    }

    unsafe fn sync_frame_title(hwnd: HWND, st: &mut FrameWndState) {
        if st.embedded_child.is_none() {
            let pct = st.percent.load(Ordering::SeqCst).min(100) as i32;
            if pct != st.last_title_pct {
                st.last_title_pct = pct;
                let txt = format!("{} • {}%", st.name, pct);
                if txt != st.last_title_text {
                    st.last_title_text = txt.clone();
                    let t = to_wide(&txt);
                    let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
                }
            }
            return;
        }
        let flash_text = st.status_flash.lock().ok().and_then(|mut g| {
            if let Some((ref msg, exp)) = *g {
                if Instant::now() < exp {
                    return Some(msg.clone());
                }
                *g = None;
            }
            None
        });
        let base_title = match live_sync_role(st.serial.as_deref()) {
            Some(true) => format!("⚡ [CHÍNH] {}", st.ready_title),
            Some(false) => format!("⇄ [ĐỒNG BỘ] {}", st.ready_title),
            None => st.ready_title.clone(),
        };
        let desired = if let Some(msg) = flash_text {
            format!("{} • {}", st.name, msg)
        } else if let Some(btn) = st.hovered_btn {
            format!(
                "{} • {}",
                st.name,
                btn.tooltip(st.pinned, st.muted, st.collapsed)
            )
        } else {
            base_title
        };
        if desired != st.last_title_text {
            st.last_title_text = desired.clone();
            let t = to_wide(&desired);
            let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
        }
    }

    unsafe fn invalidate_toolbar_rect(hwnd: HWND, st: &FrameWndState) {
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc).is_ok() {
            let cw = (rc.right - rc.left).max(1);
            let sw = st.sidebar_w();
            let bar_rc = RECT {
                left: (cw - sw).max(0),
                top: 0,
                right: cw,
                bottom: rc.bottom,
            };
            let _ = InvalidateRect(Some(hwnd), Some(&bar_rc), false);
        }
    }

    unsafe fn resize_embedded_child(hwnd: HWND, st: &FrameWndState) {
        if let Some(child) = st.embedded_child {
            let mut rc = RECT::default();
            if GetClientRect(hwnd, &mut rc).is_ok() {
                let cw = (rc.right - rc.left).max(1);
                let ch = (rc.bottom - rc.top).max(1);
                let screen_w = (cw - st.sidebar_w()).max(1);
                let _ = SetWindowPos(
                    child,
                    None,
                    0,
                    0,
                    screen_w,
                    ch,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    unsafe fn toggle_toolbar_collapse(hwnd: HWND, st: &mut FrameWndState) {
        let old_sw = st.sidebar_w();
        st.collapsed = !st.collapsed;
        let new_sw = st.sidebar_w();
        st.toolbar_w_shared.store(new_sw, Ordering::Relaxed);
        st.hovered_btn = None;
        st.pressed_btn = None;

        let delta_w = new_sw - old_sw;
        let mut wrc = RECT::default();
        if GetWindowRect(hwnd, &mut wrc).is_ok() {
            let new_w = (wrc.right - wrc.left + delta_w).max(240);
            let cur_h = (wrc.bottom - wrc.top).max(320);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                new_w,
                cur_h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        resize_embedded_child(hwnd, st);
        set_flash_status(
            &st.status_flash,
            if st.collapsed {
                "Đã ẩn thanh công cụ (Ctrl+B để mở lại)"
            } else {
                "Đã hiện thanh công cụ"
            },
        );
        sync_frame_title(hwnd, st);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    fn paste_clipboard_via_kbd(tx: &mpsc::Sender<String>, extra_slaves: Vec<mpsc::Sender<String>>) -> bool {
        let clip = unsafe { read_windows_clipboard_text() };
        let Some(clip) = clip else {
            return false;
        };
        let mut all_tx = Vec::with_capacity(1 + extra_slaves.len());
        all_tx.push(tx.clone());
        all_tx.extend(extra_slaves);
        std::thread::spawn(move || {
            for t in &all_tx {
                let _ = t.send("KU 29".to_string());
                let _ = t.send("KU 97".to_string());
            }
            for ch in clip.chars().take(512) {
                if let Some((code, shift)) = ascii_char_to_linux_key(ch) {
                    if shift {
                        for t in &all_tx {
                            let _ = t.send("KD 42".to_string());
                        }
                    }
                    for t in &all_tx {
                        let _ = t.send(format!("KD {code}"));
                    }
                    std::thread::sleep(Duration::from_millis(6));
                    for t in &all_tx {
                        let _ = t.send(format!("KU {code}"));
                    }
                    if shift {
                        for t in &all_tx {
                            let _ = t.send("KU 42".to_string());
                        }
                    }
                    std::thread::sleep(Duration::from_millis(6));
                }
            }
        });
        true
    }

    unsafe fn execute_toolbar_action(hwnd: HWND, st: &mut FrameWndState, action: ToolbarAction) {
        let serial_opt = st.serial.clone();
        let flash = st.status_flash.clone();
        let phone_name = st.name.clone();

        match action {
            ToolbarAction::ToggleCollapse => {
                toggle_toolbar_collapse(hwnd, st);
            }
            ToolbarAction::Pin => {
                st.pinned = !st.pinned;
                let z = if st.pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
                let _ = SetWindowPos(
                    hwnd,
                    Some(z),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                set_flash_status(
                    &flash,
                    if st.pinned { "Đã ghim luôn nổi ✓" } else { "Đã bỏ ghim cửa sổ" },
                );
                sync_frame_title(hwnd, st);
                invalidate_toolbar_rect(hwnd, st);
            }
            ToolbarAction::Keyboard => {
                st.ime_visible = !st.ime_visible;
                let v = if st.ime_visible { "1" } else { "0" };
                let _ = SetFocus(Some(hwnd));
                if let Some(ser) = serial_opt {
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(
                            &ser,
                            &["settings", "put", "secure", "show_ime_with_hard_keyboard", v],
                            5,
                        );
                    });
                }
                set_flash_status(
                    &flash,
                    if st.ime_visible {
                        "Bàn phím ảo: Bật (hỗ trợ Ctrl+V)"
                    } else {
                        "Bàn phím ảo: Tắt (gõ trực tiếp phím PC)"
                    },
                );
                sync_frame_title(hwnd, st);
            }
            ToolbarAction::InstallApk => {
                let Some(ser) = serial_opt else {
                    set_flash_status(&flash, "Chờ máy khởi động xong...");
                    sync_frame_title(hwnd, st);
                    return;
                };
                let owner_raw = hwnd.0 as isize;
                std::thread::spawn(move || {
                    let owner = HWND(owner_raw as *mut core::ffi::c_void);
                    let files = phone_toolbar::win_bar::pick_files_native(
                        owner,
                        "Chọn file APK cần cài",
                        &[("Android Package (*.apk)", "*.apk")],
                        false,
                    );
                    let Some(apk) = files.first() else {
                        return;
                    };
                    set_flash_status(&flash, "Đang cài APK...");
                    match adb::adb_install_apk(&ser, &apk.to_string_lossy()) {
                        Ok(_) => set_flash_status(&flash, "Đã cài APK ✓"),
                        Err(_) => set_flash_status(&flash, "Lỗi cài APK"),
                    }
                });
            }
            ToolbarAction::AddMedia => {
                let Some(ser) = serial_opt else {
                    set_flash_status(&flash, "Chờ máy khởi động xong...");
                    sync_frame_title(hwnd, st);
                    return;
                };
                let owner_raw = hwnd.0 as isize;
                std::thread::spawn(move || {
                    let owner = HWND(owner_raw as *mut core::ffi::c_void);
                    let files = phone_toolbar::win_bar::pick_files_native(
                        owner,
                        "Chọn ảnh hoặc video thêm vào máy",
                        &[(
                            "Ảnh & Video",
                            "*.jpg;*.jpeg;*.png;*.webp;*.gif;*.mp4;*.mov;*.mkv",
                        )],
                        true,
                    );
                    if files.is_empty() {
                        return;
                    }
                    set_flash_status(&flash, "Đang chép ảnh/video vào máy...");
                    match phone_toolbar::win_bar::push_media_files_to_phone(&ser, &files) {
                        Ok(n) => set_flash_status(&flash, format!("Đã thêm {n} tệp vào Thư viện ✓")),
                        Err(_) => set_flash_status(&flash, "Lỗi thêm tệp media"),
                    }
                });
            }
            ToolbarAction::Camera => {
                if let Some(ser) = serial_opt {
                    set_flash_status(&flash, "Đang mở Camera...");
                    sync_frame_title(hwnd, st);
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(
                            &ser,
                            &["am", "start", "-a", "android.media.action.STILL_IMAGE_CAMERA"],
                            6,
                        );
                    });
                }
            }
            ToolbarAction::Screenshot => {
                let Some(ser) = serial_opt else {
                    set_flash_status(&flash, "Chờ máy khởi động xong...");
                    sync_frame_title(hwnd, st);
                    return;
                };
                set_flash_status(&flash, "Đang chụp màn hình...");
                sync_frame_title(hwnd, st);
                std::thread::spawn(move || {
                    match phone_toolbar::win_bar::capture_screenshot_to_pictures(&ser, &phone_name) {
                        Ok(_) => set_flash_status(&flash, "Đã lưu ảnh chụp ✓"),
                        Err(_) => set_flash_status(&flash, "Lỗi chụp màn hình"),
                    }
                });
            }
            ToolbarAction::MuteToggle => {
                st.muted = !st.muted;
                let vol = if st.muted { "0" } else { "10" };
                if let Some(ser) = serial_opt {
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(
                            &ser,
                            &["cmd", "media_session", "volume", "--stream", "3", "--set", vol],
                            6,
                        );
                    });
                }
                set_flash_status(
                    &flash,
                    if st.muted { "Đã tắt tiếng" } else { "Đã bật tiếng ✓" },
                );
                sync_frame_title(hwnd, st);
                invalidate_toolbar_rect(hwnd, st);
            }
            ToolbarAction::VolumeUp => {
                if let Some(ref tx) = st.touch_tx {
                    let _ = tx.send("K 115".to_string());
                    broadcast_line_to_slaves(st.serial.as_deref(), "K 115");
                } else if let Some(ser) = serial_opt {
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(&ser, &["input", "keyevent", "24"], 5);
                    });
                }
                set_flash_status(&flash, "Tăng âm lượng +");
                sync_frame_title(hwnd, st);
            }
            ToolbarAction::VolumeDown => {
                if let Some(ref tx) = st.touch_tx {
                    let _ = tx.send("K 114".to_string());
                    broadcast_line_to_slaves(st.serial.as_deref(), "K 114");
                } else if let Some(ser) = serial_opt {
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(&ser, &["input", "keyevent", "25"], 5);
                    });
                }
                set_flash_status(&flash, "Giảm âm lượng -");
                sync_frame_title(hwnd, st);
            }
            ToolbarAction::Settings => {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let cw = (rc.right - rc.left).max(1);
                let ch = (rc.bottom - rc.top).max(1);
                let layout = phone_toolbar::compute_button_layout(ch, false);
                let anchor_y = layout
                    .iter()
                    .find(|b| b.action == ToolbarAction::Settings)
                    .map(|b| b.y)
                    .unwrap_or(ch / 2);
                let mut pt = POINT {
                    x: (cw - st.sidebar_w()).max(0),
                    y: anchor_y,
                };
                let _ = ClientToScreen(hwnd, &mut pt);
                let cmd = phone_toolbar::win_bar::show_settings_popup(hwnd, pt);
                match cmd {
                    phone_toolbar::win_bar::MENU_ANDROID_SETTINGS => {
                        if let Some(ser) = serial_opt {
                            set_flash_status(&flash, "Mở Cài đặt Android...");
                            std::thread::spawn(move || {
                                let _ = adb::adb_shell_timeout(
                                    &ser,
                                    &["am", "start", "-a", "android.settings.SETTINGS"],
                                    6,
                                );
                            });
                        }
                    }
                    phone_toolbar::win_bar::MENU_ROTATE_TOGGLE => {
                        st.rotated_landscape = !st.rotated_landscape;
                        let rot = if st.rotated_landscape { "1" } else { "0" };
                        if let Some(ser) = serial_opt {
                            set_flash_status(
                                &flash,
                                if st.rotated_landscape {
                                    "Xoay ngang"
                                } else {
                                    "Xoay dọc"
                                },
                            );
                            std::thread::spawn(move || {
                                let _ = adb::adb_shell_timeout(
                                    &ser,
                                    &["settings", "put", "system", "accelerometer_rotation", "0"],
                                    5,
                                );
                                let _ = adb::adb_shell_timeout(
                                    &ser,
                                    &["settings", "put", "system", "user_rotation", rot],
                                    5,
                                );
                            });
                        }
                    }
                    phone_toolbar::win_bar::MENU_PASTE_CLIPBOARD => {
                        if let Some(ref tx) = st.touch_tx {
                            let extra: Vec<mpsc::Sender<String>> = st
                                .serial
                                .as_deref()
                                .map(|ms| resolve_live_sync_slaves(ms).1.into_iter().map(|(_, t)| t).collect())
                                .unwrap_or_default();
                            if paste_clipboard_via_kbd(tx, extra) {
                                set_flash_status(&flash, "Đã dán từ Clipboard ✓");
                            } else {
                                set_flash_status(&flash, "Clipboard đang trống");
                            }
                        }
                    }
                    phone_toolbar::win_bar::MENU_OPEN_SCREENSHOTS => {
                        let out_dir = phone_toolbar::screenshot_output_dir();
                        let _ = std::fs::create_dir_all(&out_dir);
                        let _ = std::process::Command::new("explorer.exe").arg(out_dir).spawn();
                    }
                    phone_toolbar::win_bar::MENU_TOGGLE_TOOLBAR => {
                        toggle_toolbar_collapse(hwnd, st);
                    }
                    _ => {}
                }
                sync_frame_title(hwnd, st);
            }
            ToolbarAction::Back => {
                if let Some(ref tx) = st.touch_tx {
                    let _ = tx.send("K 158".to_string());
                    broadcast_line_to_slaves(st.serial.as_deref(), "K 158");
                } else if let Some(ser) = serial_opt {
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(&ser, &["input", "keyevent", "4"], 5);
                    });
                }
            }
            ToolbarAction::Home => {
                if let Some(ref tx) = st.touch_tx {
                    let _ = tx.send("K 172".to_string());
                    broadcast_line_to_slaves(st.serial.as_deref(), "K 172");
                } else if let Some(ser) = serial_opt {
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(&ser, &["input", "keyevent", "3"], 5);
                    });
                }
            }
            ToolbarAction::Recents => {
                if let Some(ser) = serial_opt {
                    let slave_serials: Vec<String> = resolve_live_sync_slaves(&ser)
                        .1
                        .into_iter()
                        .map(|(s, _)| s)
                        .collect();
                    std::thread::spawn(move || {
                        let _ = adb::adb_shell_timeout(&ser, &["input", "keyevent", "187"], 5);
                    });
                    for ss in slave_serials {
                        std::thread::spawn(move || {
                            let _ = adb::adb_shell_timeout(&ss, &["input", "keyevent", "187"], 5);
                        });
                    }
                }
            }
        }
    }

    unsafe fn paint_loading_canvas(hwnd: HWND, st: &FrameWndState) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);
        let sw = st.sidebar_w();
        let screen_w = (w - sw).max(120);

        // Double-buffered offscreen bitmap for zero-flicker smooth progress animation + right toolbar
        let mem_dc = CreateCompatibleDC(Some(hdc));
        let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, HGDIOBJ(mem_bmp.0));

        // Background #111316 (COLORREF is 0x00BBGGRR)
        let bg = CreateSolidBrush(COLORREF(0x00161311));
        let _ = FillRect(mem_dc, &rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));

        // Centered elevated dark status card inside the left phone screen pane (#181C22 + border #2A313D)
        let card_x = 20;
        let card_w = (screen_w - 40).max(160);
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

        // Paint QTV-style right sidebar rail on the right edge
        let bar_params = phone_toolbar::win_bar::ToolbarRenderParams {
            x_offset: (w - sw).max(0),
            height: h,
            hovered: st.hovered_btn,
            pressed: st.pressed_btn,
            pinned: st.pinned,
            muted: st.muted,
            collapsed: st.collapsed,
        };
        phone_toolbar::win_bar::paint_toolbar(mem_dc, &bar_params);

        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem_dc), 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(mem_bmp.0));
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &ps);
    }

    unsafe fn paint_live_toolbar(hwnd: HWND, st: &FrameWndState) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let cw = (rc.right - rc.left).max(1);
        let ch = (rc.bottom - rc.top).max(1);
        let sw = st.sidebar_w();
        let bar_x = (cw - sw).max(0);

        // Fill any exposed left margin darkly
        if ps.rcPaint.left < bar_x {
            let left_rc = RECT {
                left: ps.rcPaint.left,
                top: ps.rcPaint.top,
                right: bar_x.min(ps.rcPaint.right),
                bottom: ps.rcPaint.bottom,
            };
            let bg = CreateSolidBrush(COLORREF(0x00161311));
            let _ = FillRect(hdc, &left_rc, bg);
            let _ = DeleteObject(HGDIOBJ(bg.0));
        }

        // Double-buffer paint the right QTV-style sidebar rail (zero flicker!)
        let mem_dc = CreateCompatibleDC(Some(hdc));
        let mem_bmp = CreateCompatibleBitmap(hdc, sw, ch);
        let old_bmp = SelectObject(mem_dc, HGDIOBJ(mem_bmp.0));
        let bar_params = phone_toolbar::win_bar::ToolbarRenderParams {
            x_offset: 0,
            height: ch,
            hovered: st.hovered_btn,
            pressed: st.pressed_btn,
            pinned: st.pinned,
            muted: st.muted,
            collapsed: st.collapsed,
        };
        phone_toolbar::win_bar::paint_toolbar(mem_dc, &bar_params);
        let _ = BitBlt(hdc, bar_x, 0, sw, ch, Some(mem_dc), 0, 0, SRCCOPY);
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
                    sync_frame_title(hwnd, st);
                    if st.embedded_child.is_none() {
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
                    resize_embedded_child(hwnd, st);
                    invalidate_toolbar_rect(hwnd, st);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_MOUSEMOVE => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    if !st.tracking_leave {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking_leave = true;
                    }
                    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
                    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let mut rc = RECT::default();
                    if GetClientRect(hwnd, &mut rc).is_ok() {
                        let cw = (rc.right - rc.left).max(1);
                        let ch = (rc.bottom - rc.top).max(1);
                        let sw = st.sidebar_w();
                        let bar_x = (cw - sw).max(0);
                        let hit = if mx >= bar_x {
                            phone_toolbar::hit_test_toolbar(mx - bar_x, my, ch, st.collapsed)
                        } else {
                            None
                        };
                        if hit != st.hovered_btn {
                            st.hovered_btn = hit;
                            sync_frame_title(hwnd, st);
                            invalidate_toolbar_rect(hwnd, st);
                        }
                    }
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE_MSG => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    st.tracking_leave = false;
                    if st.hovered_btn.is_some() || st.pressed_btn.is_some() {
                        st.hovered_btn = None;
                        st.pressed_btn = None;
                        sync_frame_title(hwnd, st);
                        invalidate_toolbar_rect(hwnd, st);
                    }
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if !ptr.is_null() && ((lparam.0 & 0xFFFF) as u32) == 1 {
                    let st = &mut *ptr;
                    if apply_frame_cursor(hwnd, st) {
                        return LRESULT(1);
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_APP_TOUCH_STATE => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    st.touch_pressing = wparam.0 != 0;
                    let _ = apply_frame_cursor(hwnd, st);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
                    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let mut rc = RECT::default();
                    if GetClientRect(hwnd, &mut rc).is_ok() {
                        let cw = (rc.right - rc.left).max(1);
                        let ch = (rc.bottom - rc.top).max(1);
                        let sw = st.sidebar_w();
                        let bar_x = (cw - sw).max(0);
                        if mx >= bar_x {
                            let hit = phone_toolbar::hit_test_toolbar(mx - bar_x, my, ch, st.collapsed);
                            st.pressed_btn = hit;
                            st.hovered_btn = hit;
                            invalidate_toolbar_rect(hwnd, st);
                            return LRESULT(0);
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_LBUTTONUP => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
                    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let prev_pressed = st.pressed_btn.take();
                    let mut rc = RECT::default();
                    if GetClientRect(hwnd, &mut rc).is_ok() {
                        let cw = (rc.right - rc.left).max(1);
                        let ch = (rc.bottom - rc.top).max(1);
                        let sw = st.sidebar_w();
                        let bar_x = (cw - sw).max(0);
                        if mx >= bar_x {
                            let hit = phone_toolbar::hit_test_toolbar(mx - bar_x, my, ch, st.collapsed);
                            invalidate_toolbar_rect(hwnd, st);
                            if let Some(action) = hit {
                                if prev_pressed.is_none() || prev_pressed == Some(action) {
                                    execute_toolbar_action(hwnd, st, action);
                                }
                            }
                            return LRESULT(0);
                        }
                    }
                    if prev_pressed.is_some() {
                        invalidate_toolbar_rect(hwnd, st);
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
                    let st = &mut *ptr;
                    st.touch_pressing = false;
                    if let Some(ref tx) = st.touch_tx {
                        let _ = tx.send("KR".to_string());
                        broadcast_line_to_slaves(st.serial.as_deref(), "KR");
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    let vk = wparam.0 as u32;
                    let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    // Ctrl+B -> Collapse/Expand QTV-style phone sidebar toolbar
                    if vk == 0x42 && ctrl_down && msg == WM_KEYDOWN {
                        toggle_toolbar_collapse(hwnd, st);
                        return LRESULT(0);
                    }
                    if let Some(ref tx) = st.touch_tx {
                        // Ctrl+V -> paste Windows clipboard text cleanly via Keyboard K380 (+ mirror to Slaves!)
                        if vk == 0x56 && ctrl_down && msg == WM_KEYDOWN {
                            let extra: Vec<mpsc::Sender<String>> = st
                                .serial
                                .as_deref()
                                .map(|ms| resolve_live_sync_slaves(ms).1.into_iter().map(|(_, t)| t).collect())
                                .unwrap_or_default();
                            if paste_clipboard_via_kbd(tx, extra) {
                                return LRESULT(0);
                            }
                        }
                        if let Some(linux_code) = win_vk_to_linux_key(vk, lparam.0) {
                            let line = format!("KD {linux_code}");
                            let _ = tx.send(line.clone());
                            broadcast_line_to_slaves(st.serial.as_deref(), &line);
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
                            let line = format!("KU {linux_code}");
                            let _ = tx.send(line.clone());
                            broadcast_line_to_slaves(st.serial.as_deref(), &line);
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
                    } else {
                        paint_live_toolbar(hwnd, st);
                    }
                    return LRESULT(0);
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
                    let st = &mut *ptr;
                    if let Some(c) = st.touch_cursor.take() {
                        let _ = DestroyIcon(HICON(c.0));
                    }
                    if let Some(c) = st.touch_cursor_pressed.take() {
                        let _ = DestroyIcon(HICON(c.0));
                    }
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
            let w = (win_rc.right - win_rc.left).max(345);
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
                    work.right - w - 36,
                    work.top + ((work.bottom - work.top - h).max(20)) / 2,
                )
            } else {
                (120, 80)
            };

            let init_title = format!("{phone_name} • 2%");
            let title_w = to_wide(&init_title);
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

            let toolbar_w_shared = Arc::new(AtomicI32::new(TOOLBAR_WIDTH));
            let state = Box::new(FrameWndState {
                ready_title: format!("{phone_name} ✓"),
                name: phone_name,
                model_label,
                started: Instant::now(),
                percent: h_thread.percent.clone(),
                stage: h_thread.stage.clone(),
                anchor_out: h_thread.anchor_pos.clone(),
                embedded_child: None,
                embedded_pid: None,
                serial: None,
                touch_port: None,
                touch_tx: None,
                last_title_pct: 2,
                last_title_text: init_title,
                status_flash: Arc::new(Mutex::new(None)),
                hovered_btn: None,
                pressed_btn: None,
                pinned: false,
                muted: false,
                ime_visible: true,
                rotated_landscape: false,
                collapsed: false,
                tracking_leave: false,
                touch_pressing: false,
                touch_cursor: None,
                touch_cursor_pressed: None,
                toolbar_w_shared: toolbar_w_shared.clone(),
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

            let overlay_handle = TouchOverlayHandle::new();
            let mut overlay_win = crate::touch_overlay::win_overlay::TouchOverlayWindow::create(
                hwnd,
                overlay_handle.clone(),
            );

            let mut msg = MSG::default();
            let mut attached = false;
            let mut last_alive_check = Instant::now();
            let boot_deadline = Instant::now() + Duration::from_secs(180);

            loop {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                        overlay_win.destroy();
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
                    if let Some((scrcpy_pid, touch_port, serial_opt, title_ready)) = pending {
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
                            if touch_port.is_some() {
                                // Match QTV Hub phone-frame.exe: disable embedded SDL child window so
                                // WM_SETCURSOR & hover stay on AndroidHubPhoneFrame (shows the circular
                                // QTV fingertip touch cursor instead of SDL's default arrow!).
                                let _ = EnableWindow(child_hwnd, false);
                            }

                            let st = &mut *state_ptr;
                            let sw = st.sidebar_w();
                            let mut crc = RECT::default();
                            let _ = GetClientRect(hwnd, &mut crc);
                            let cw = (crc.right - crc.left).max(1);
                            let ch = (crc.bottom - crc.top).max(1);
                            let screen_w = (cw - sw).max(1);
                            let _ = SetWindowPos(
                                child_hwnd,
                                None,
                                0,
                                0,
                                screen_w,
                                ch,
                                SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                            );

                            st.ready_title = title_ready.clone();
                            st.last_title_text = title_ready.clone();
                            let ready_w = to_wide(&title_ready);
                            let _ = SetWindowTextW(hwnd, PCWSTR(ready_w.as_ptr()));

                            st.embedded_child = Some(child_hwnd);
                            st.embedded_pid = Some(scrcpy_pid);
                            let ser_str = serial_opt.clone().unwrap_or_default();
                            st.serial = serial_opt;
                            st.touch_port = touch_port;

                            if let Some(tp) = touch_port {
                                ensure_global_mouse_hook();
                                let tx = get_or_spawn_touch_writer(tp);
                                st.touch_tx = Some(tx.clone());
                                if let Ok(mut reg) = hook_registry().lock() {
                                    let raw = hwnd.0 as isize;
                                    reg.frames.retain(|e| e.frame_hwnd != raw);
                                    reg.frames.push(ActiveFrameEntry {
                                        frame_hwnd: raw,
                                        child_hwnd: child_hwnd.0 as isize,
                                        serial: ser_str,
                                        toolbar_w: toolbar_w_shared.clone(),
                                        tx,
                                        overlay: overlay_handle.clone(),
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

                let mut animating = false;
                if attached {
                    let st = &*state_ptr;
                    animating = overlay_win.tick_and_render(hwnd, st.sidebar_w());
                }

                std::thread::sleep(Duration::from_millis(if animating { 14 } else { 25 }));
            }
        });

        handle
    }
    pub fn list_active_frame_serials_win() -> Vec<String> {
        hook_registry()
            .lock()
            .map(|reg| {
                reg.frames
                    .iter()
                    .filter(|e| !e.serial.is_empty())
                    .map(|e| e.serial.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(windows)]
pub fn list_active_frame_serials() -> Vec<String> {
    win_frame::list_active_frame_serials_win()
}

#[cfg(not(windows))]
pub fn list_active_frame_serials() -> Vec<String> {
    Vec::new()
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

/// Renders a 4x4 supersampled premultiplied BGRA bitmap matching QTV Hub `phone-frame.exe`'s
/// exact 6-ring concentric fingertip touch cursor (`26px @ 96 DPI`, centered hotspot).
pub fn render_qtv_touch_cursor_bgra(sz: i32, pressed: bool) -> Vec<u32> {
    let sz = sz.clamp(20, 96) as usize;
    let scale = (sz as f32) / 26.0;
    let s = scale * if pressed { 0.88 } else { 1.0 };
    let half = (sz as f32) * 0.5;
    let layers: [(f32, f32, f32, f32); 6] = [
        (8.4 * s, 10.6 * s, 0.70, 0.0),
        (6.8 * s, 9.2 * s, 0.95, 255.0),
        (6.0 * s, 6.9 * s, 0.45, 0.0),
        (0.0, 6.0 * s, if pressed { 0.30 } else { 0.14 }, 255.0),
        (0.0, 2.5 * s, 0.65, 0.0),
        (0.0, 1.6 * s, 1.00, 255.0),
    ];

    let mut out = vec![0u32; sz * sz];
    for y in 0..sz {
        for x in 0..sz {
            let mut out_gray = 0.0f32;
            let mut out_alpha = 0.0f32;
            for &(r_in, r_out, la, lgray) in &layers {
                let r_in2 = r_in * r_in;
                let r_out2 = r_out * r_out;
                let mut hits = 0u32;
                for sy in 0..4 {
                    let dy = (y as f32) + ((sy as f32) + 0.5) * 0.25 - half;
                    let dy2 = dy * dy;
                    for sx in 0..4 {
                        let dx = (x as f32) + ((sx as f32) + 0.5) * 0.25 - half;
                        let d2 = dx * dx + dy2;
                        if d2 >= r_in2 && d2 < r_out2 {
                            hits += 1;
                        }
                    }
                }
                let sa = (hits as f32) * 0.0625 * la;
                if sa > 0.0 {
                    let inv = 1.0 - sa;
                    let new_a = sa + out_alpha * inv;
                    if new_a > 0.0 {
                        out_gray = (lgray * sa + out_gray * out_alpha * inv) / new_a;
                    }
                    out_alpha = new_a;
                }
            }
            let c = (out_gray * out_alpha + 0.5).clamp(0.0, 255.0) as u32;
            let a = (out_alpha * 255.0 + 0.5).clamp(0.0, 255.0) as u32;
            out[y * sz + x] = (a << 24) | (c << 16) | (c << 8) | c;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qtv_touch_cursor_has_crisp_white_center_ring_and_transparent_corners() {
        let sz = 26usize;
        let idle = render_qtv_touch_cursor_bgra(sz as i32, false);
        assert_eq!(idle.len(), sz * sz);
        // Corner pixel must be fully transparent
        assert_eq!(idle[0], 0);
        // Center pixel (13, 13) must be opaque crisp white pinpoint dot
        let center = idle[13 * sz + 13];
        assert_eq!(center >> 24, 255);
        assert!((center & 0xFF) >= 250);
        // Outer white ring at radius ~8px -> (21, 13) must be bright white & high alpha
        let ring = idle[13 * sz + 21];
        assert!((ring >> 24) >= 220 && (ring & 0xFF) >= 180);
        // Frosted inner fill at radius ~4px -> (17, 13) must be subtle translucent white (brighter when pressed)
        let pressed = render_qtv_touch_cursor_bgra(sz as i32, true);
        let fill_idle_a = idle[13 * sz + 17] >> 24;
        let fill_press_a = pressed[13 * sz + 17] >> 24;
        assert!(fill_idle_a > 20 && fill_idle_a < 70);
        assert!(fill_press_a > fill_idle_a);
    }
}
