use crate::{adb, phone_runtime};
use base64::Engine;
use rand::Rng;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserProfile {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub proxy: String,
    pub browser_version: String,
    pub state: String,
    pub window_hidden: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileAutomationInfo {
    pub ok: bool,
    pub profile_id: String,
    pub cdp_port: u16,
    pub http_endpoint: String,
    pub ws_endpoint: String,
    pub page_ws_endpoint: String,
    pub human_ws_endpoint: String,
    pub browser: String,
    pub window_hidden: bool,
}

pub fn list_profiles(conn: &Connection) -> Result<Vec<BrowserProfile>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, folder, proxy, browser_version, state, window_hidden, created_at, updated_at
             FROM profiles WHERE deleted = 0 ORDER BY updated_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(BrowserProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                folder: row.get(2)?,
                proxy: row.get(3)?,
                browser_version: row.get(4)?,
                state: row.get(5)?,
                window_hidden: row.get::<_, i32>(6)? != 0,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn create_profile(
    conn: &Connection,
    name: &str,
    folder: &str,
    proxy: &str,
) -> Result<BrowserProfile, String> {
    let id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO profiles (id, name, folder, proxy, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, name, folder, proxy, now, now],
    )
    .map_err(|e| e.to_string())?;

    Ok(BrowserProfile {
        id,
        name: name.to_string(),
        folder: folder.to_string(),
        proxy: proxy.to_string(),
        browser_version: "Chromium".to_string(),
        state: "stopped".to_string(),
        window_hidden: false,
        created_at: now.clone(),
        updated_at: now,
    })
}

pub fn set_profile_state(conn: &Connection, id: &str, state: &str) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE profiles SET state = ?1, updated_at = ?2 WHERE id = ?3",
        params![state, now, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_profile_hidden(conn: &Connection, id: &str, hidden: bool) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    let flag: i32 = if hidden { 1 } else { 0 };
    conn.execute(
        "UPDATE profiles SET window_hidden = ?1, updated_at = ?2 WHERE id = ?3",
        params![flag, now, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_profile(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("UPDATE profiles SET deleted = 1 WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn find_browser_exe() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserFingerprint {
    pub seed: u32,
    pub user_agent: String,
    pub platform: String,
    pub hardware_concurrency: u32,
    pub device_memory: u32,
    pub webgl_vendor: String,
    pub webgl_renderer: String,
    pub screen_w: u32,
    pub screen_h: u32,
    pub canvas_delta: [i32; 3],
    pub audio_noise: f64,
    pub fonts: Vec<String>,
}

/// Generates or loads a deterministic per-profile anti-detect fingerprint persisted in `profiles/<id>/fingerprint.json`.
pub fn load_or_create_fingerprint(data_root: &Path, profile_id: &str) -> BrowserFingerprint {
    let dir = data_root.join("profiles").join(profile_id);
    let fp_path = dir.join("fingerprint.json");
    if let Ok(raw) = std::fs::read_to_string(&fp_path) {
        if let Ok(fp) = serde_json::from_str::<BrowserFingerprint>(&raw) {
            return fp;
        }
    }
    let mut rng = rand::rng();
    let seed: u32 = rng.random_range(10_000..=9_999_999);
    let chrome_majors = [131, 132, 133, 134, 135];
    let major = chrome_majors[rng.random_range(0..chrome_majors.len())];
    let user_agent = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36"
    );
    let gpu_pool = [
        (
            "Google Inc. (NVIDIA)",
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
        ),
        (
            "Google Inc. (NVIDIA)",
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
        ),
        (
            "Google Inc. (AMD)",
            "ANGLE (AMD, AMD Radeon RX 6700 XT Direct3D11 vs_5_0 ps_5_0, D3D11)",
        ),
        (
            "Google Inc. (Intel)",
            "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)",
        ),
    ];
    let (vendor, renderer) = gpu_pool[rng.random_range(0..gpu_pool.len())];
    let cores_pool = [4u32, 8, 12, 16];
    let mem_pool = [8u32, 16];
    let res_pool = [(1920u32, 1080u32), (2560, 1440), (1440, 900), (1600, 900)];
    let (sw, sh) = res_pool[rng.random_range(0..res_pool.len())];
    let delta = [
        if rng.random_bool(0.5) { 1 } else { -1 },
        if rng.random_bool(0.5) { 1 } else { -1 },
        rng.random_range(-2..=2),
    ];
    let audio_noise = 1.0e-7 * ((seed % 97) as f64 + 1.0);
    let fp = BrowserFingerprint {
        seed,
        user_agent,
        platform: "Win32".into(),
        hardware_concurrency: cores_pool[rng.random_range(0..cores_pool.len())],
        device_memory: mem_pool[rng.random_range(0..mem_pool.len())],
        webgl_vendor: vendor.into(),
        webgl_renderer: renderer.into(),
        screen_w: sw,
        screen_h: sh,
        canvas_delta: delta,
        audio_noise,
        fonts: vec![
            "Arial".into(),
            "Segoe UI".into(),
            "Calibri".into(),
            "Consolas".into(),
            "Verdana".into(),
            "Georgia".into(),
            "Tahoma".into(),
            "Times New Roman".into(),
        ],
    };
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(&fp_path, serde_json::to_string_pretty(&fp).unwrap_or_default());
    fp
}

/// Scans `data_root/extensions/*` and `profiles/<id>/extensions/*` for unpacked Chromium extensions (`manifest.json`).
pub fn collect_extension_dirs(data_root: &Path, profile_id: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for root in [
        data_root.join("extensions"),
        data_root.join("profiles").join(profile_id).join("extensions"),
    ] {
        if let Ok(entries) = std::fs::read_dir(root) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && p.join("manifest.json").exists() {
                    dirs.push(p);
                }
            }
        }
    }
    dirs
}

/// Collects installed custom font family names from `data_root/fonts` (`.ttf`, `.otf`, `.woff2`).
pub fn collect_custom_fonts(data_root: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let fonts_dir = data_root.join("fonts");
    if let Ok(entries) = std::fs::read_dir(fonts_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                if matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "woff2") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        names.push(stem.to_string());
                    }
                }
            }
        }
    }
    names
}

/// Builds deterministic anti-detect stealth JS covering webdriver, hardwareConcurrency, deviceMemory,
/// WebGL/WebGL2 vendor/renderer, Canvas noise, AudioContext noise, Font metric jitter, and persistent TZ/locale.
pub fn build_browser_stealth_js(fp: &BrowserFingerprint) -> String {
    build_browser_stealth_js_with_tz(fp, None, None)
}

pub fn build_browser_stealth_js_with_tz(
    fp: &BrowserFingerprint,
    timezone: Option<&str>,
    locale: Option<&str>,
) -> String {
    let vendor_js = serde_json::to_string(&fp.webgl_vendor).unwrap_or_else(|_| "\"Google Inc.\"".into());
    let renderer_js = serde_json::to_string(&fp.webgl_renderer).unwrap_or_else(|_| "\"ANGLE\"".into());
    let plat_js = serde_json::to_string(&fp.platform).unwrap_or_else(|_| "\"Win32\"".into());
    let fonts_js = serde_json::to_string(&fp.fonts).unwrap_or_else(|_| "[]".into());
    let tz_js = match timezone.filter(|s| !s.trim().is_empty()) {
        Some(t) => serde_json::to_string(t).unwrap_or_else(|_| "null".into()),
        None => "null".into(),
    };
    let loc_js = match locale.filter(|s| !s.trim().is_empty()) {
        Some(l) => serde_json::to_string(l).unwrap_or_else(|_| "null".into()),
        None => "null".into(),
    };
    let dr = fp.canvas_delta[0];
    let dg = fp.canvas_delta[1];
    let db = fp.canvas_delta[2];
    let seed = fp.seed;
    let hc = fp.hardware_concurrency;
    let dm = fp.device_memory;
    let anoise = fp.audio_noise;

    format!(
        r#"(() => {{
  try {{
    const SEED = {seed};
    const VENDOR = {vendor_js};
    const RENDERER = {renderer_js};
    const ALLOW_FONTS = new Set({fonts_js}.map(f => f.toLowerCase()));
    const TZ_OVERRIDE = {tz_js};
    const LOC_OVERRIDE = {loc_js};

    // 1. Core navigator & automation masks (configurable: true so /stealth can hot-update live tabs)
    Object.defineProperty(navigator, 'webdriver', {{ get: () => undefined, configurable: true }});
    Object.defineProperty(navigator, 'hardwareConcurrency', {{ get: () => {hc}, configurable: true }});
    Object.defineProperty(navigator, 'deviceMemory', {{ get: () => {dm}, configurable: true }});
    Object.defineProperty(navigator, 'platform', {{ get: () => {plat_js}, configurable: true }});
    if (LOC_OVERRIDE) {{
      Object.defineProperty(navigator, 'language', {{ get: () => LOC_OVERRIDE, configurable: true }});
      Object.defineProperty(navigator, 'languages', {{ get: () => [LOC_OVERRIDE, LOC_OVERRIDE.split('-')[0]], configurable: true }});
    }}
    if (TZ_OVERRIDE && window.Intl && Intl.DateTimeFormat) {{
      const origResolved = Intl.DateTimeFormat.prototype.resolvedOptions;
      Intl.DateTimeFormat.prototype.resolvedOptions = function() {{
        const opt = origResolved.apply(this, arguments);
        opt.timeZone = TZ_OVERRIDE;
        if (LOC_OVERRIDE) opt.locale = LOC_OVERRIDE;
        return opt;
      }};
    }}
    if (!window.chrome) {{ window.chrome = {{ runtime: {{}} }}; }}

    // 2. WebGL & WebGL2 GPU vendor/renderer mask
    const patchWebGL = (Ctor) => {{
      if (!Ctor || !Ctor.prototype) return;
      const orig = Ctor.prototype.getParameter;
      Ctor.prototype.getParameter = function(p) {{
        if (p === 37445) return VENDOR;
        if (p === 37446) return RENDERER;
        return orig.apply(this, arguments);
      }};
    }};
    patchWebGL(window.WebGLRenderingContext);
    patchWebGL(window.WebGL2RenderingContext);

    // 3. Deterministic Canvas 2D fingerprint noise
    const origGetImageData = CanvasRenderingContext2D.prototype.getImageData;
    CanvasRenderingContext2D.prototype.getImageData = function() {{
      const img = origGetImageData.apply(this, arguments);
      const d = img.data;
      const step = Math.max(4, Math.floor(d.length / 64));
      for (let i = 0; i + 3 < d.length; i += step) {{
        d[i] = Math.max(0, Math.min(255, d[i] + ({dr})));
        d[i + 1] = Math.max(0, Math.min(255, d[i + 1] + ({dg})));
        d[i + 2] = Math.max(0, Math.min(255, d[i + 2] + ({db})));
      }}
      return img;
    }};
    const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
    HTMLCanvasElement.prototype.toDataURL = function() {{
      try {{
        const ctx = this.getContext('2d');
        if (ctx && this.width > 0 && this.height > 0) {{
          const px = origGetImageData.call(ctx, 0, 0, 1, 1);
          px.data[0] = Math.max(0, Math.min(255, px.data[0] + ({dr})));
          ctx.putImageData(px, 0, 0);
        }}
      }} catch (_) {{}}
      return origToDataURL.apply(this, arguments);
    }};

    // 4. Deterministic AudioContext / AudioBuffer micro-noise
    if (window.AudioBuffer && AudioBuffer.prototype.getChannelData) {{
      const origGetChannel = AudioBuffer.prototype.getChannelData;
      AudioBuffer.prototype.getChannelData = function() {{
        const buf = origGetChannel.apply(this, arguments);
        if (buf && !buf.__ahNoised) {{
          for (let i = 0; i < buf.length; i += 100) {{
            buf[i] = buf[i] + ({anoise} * (((SEED + i) % 7) - 3));
          }}
          try {{ Object.defineProperty(buf, '__ahNoised', {{ value: true }}); }} catch (_) {{}}
        }}
        return buf;
      }};
    }}

    // 5. Font measurement micro-jitter & font allowlist consistency
    const origMeasure = CanvasRenderingContext2D.prototype.measureText;
    CanvasRenderingContext2D.prototype.measureText = function(txt) {{
      const m = origMeasure.apply(this, arguments);
      const jitter = ((SEED % 19) - 9) * 0.0001;
      try {{
        return new Proxy(m, {{
          get(target, prop) {{
            if (prop === 'width') return target.width + jitter;
            const v = target[prop];
            return typeof v === 'function' ? v.bind(target) : v;
          }}
        }});
      }} catch (_) {{
        return m;
      }}
    }};
    if (document.fonts && document.fonts.check) {{
      const origCheck = document.fonts.check.bind(document.fonts);
      document.fonts.check = function(fontSpec, text) {{
        const low = String(fontSpec || '').toLowerCase();
        for (const f of ALLOW_FONTS) {{
          if (low.includes(f)) return true;
        }}
        return origCheck(fontSpec, text);
      }};
    }}
  }} catch (_) {{}}
}})();"#
    )
}

pub fn start_profile_process(
    profile: &BrowserProfile,
    data_root: &Path,
    conn: &Connection,
    running_map: &mut HashMap<String, u32>,
    running_cdp: &mut HashMap<String, u16>,
) -> Result<u16, String> {
    if let Some(existing_port) = running_cdp.get(&profile.id).copied() {
        return Ok(existing_port);
    }
    let browser = find_browser_exe()
        .ok_or_else(|| "Không tìm thấy Chrome hoặc Edge trên máy.".to_string())?;
    let user_data = data_root.join("profiles").join(&profile.id);
    std::fs::create_dir_all(&user_data).map_err(|e| e.to_string())?;

    let mut fp = load_or_create_fingerprint(data_root, &profile.id);
    for custom_font in collect_custom_fonts(data_root) {
        if !fp.fonts.iter().any(|f| f.eq_ignore_ascii_case(&custom_font)) {
            fp.fonts.push(custom_font);
        }
    }
    let ext_dirs = collect_extension_dirs(data_root, &profile.id);

    let cdp_port = phone_runtime::pick_free_port(9222);
    let mut cmd = std::process::Command::new(browser);
    cmd.arg(format!("--user-data-dir={}", user_data.display()))
        .arg(format!("--remote-debugging-port={cdp_port}"))
        .arg("--remote-allow-origins=*")
        .arg("--disable-blink-features=AutomationControlled")
        .arg("--disable-infobars")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg(format!("--window-size={},{}", fp.screen_w, fp.screen_h))
        .arg(format!("--user-agent={}", fp.user_agent));
    if !ext_dirs.is_empty() {
        let joined: Vec<String> = ext_dirs.iter().map(|p| p.to_string_lossy().to_string()).collect();
        cmd.arg(format!("--load-extension={}", joined.join(",")));
    }
    if profile.window_hidden {
        cmd.arg("--headless=new");
    }
    if !profile.proxy.trim().is_empty() {
        cmd.arg(format!("--proxy-server={}", profile.proxy.trim()));
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("Không mở được trình duyệt: {e}"))?;
    running_map.insert(profile.id.clone(), child.id());
    running_cdp.insert(profile.id.clone(), cdp_port);
    set_profile_state(conn, &profile.id, "running")?;

    // Best-effort live full-fingerprint stealth injection right after CDP comes online
    let stealth_port = cdp_port;
    let fp_clone = fp;
    std::thread::spawn(move || {
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(350));
            if apply_cdp_stealth_with_fp(stealth_port, &fp_clone, None, None).is_ok() {
                break;
            }
        }
    });
    Ok(cdp_port)
}

pub fn stop_profile_process(
    id: &str,
    conn: &Connection,
    running_map: &mut HashMap<String, u32>,
    running_cdp: &mut HashMap<String, u16>,
) -> Result<(), String> {
    if let Some(pid) = running_map.remove(id) {
        adb::kill_pid(pid);
    }
    running_cdp.remove(id);
    set_profile_state(conn, id, "stopped")
}

fn cdp_http_get_json(cdp_port: u16, path: &str) -> Option<Value> {
    let addr = format!("127.0.0.1:{cdp_port}").parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(800)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{cdp_port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = String::new();
    let _ = stream.read_to_string(&mut buf);
    let (_, body) = buf.split_once("\r\n\r\n")?;
    serde_json::from_str::<Value>(body.trim()).ok()
}

pub fn get_profile_automation(
    profile_id: &str,
    cdp_port: u16,
    window_hidden: bool,
) -> Result<ProfileAutomationInfo, String> {
    let mut ws_endpoint = String::new();
    let mut page_ws_endpoint = String::new();
    let mut browser = String::new();

    for _ in 0..6 {
        if let Some(v) = cdp_http_get_json(cdp_port, "/json/version") {
            ws_endpoint = v["webSocketDebuggerUrl"].as_str().unwrap_or("").to_string();
            browser = v["Browser"].as_str().unwrap_or("Chromium").to_string();
        }
        if let Some(Value::Array(targets)) = cdp_http_get_json(cdp_port, "/json/list") {
            if let Some(page) = targets
                .iter()
                .find(|t| t["type"].as_str() == Some("page") && t["webSocketDebuggerUrl"].is_string())
            {
                page_ws_endpoint = page["webSocketDebuggerUrl"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
            }
        }
        if !ws_endpoint.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(350));
    }

    Ok(ProfileAutomationInfo {
        ok: !ws_endpoint.is_empty(),
        profile_id: profile_id.to_string(),
        cdp_port,
        http_endpoint: format!("http://127.0.0.1:{cdp_port}"),
        ws_endpoint,
        page_ws_endpoint,
        human_ws_endpoint: format!("ws://127.0.0.1:51790/v1/profiles/{profile_id}/human-ws"),
        browser,
        window_hidden,
    })
}

fn ws_send_text_frame(stream: &mut TcpStream, payload: &[u8]) -> Result<(), String> {
    let mut rng = rand::rng();
    let mask: [u8; 4] = rng.random();
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x81); // FIN + text opcode
    let len = payload.len();
    if len < 126 {
        frame.push(0x80 | (len as u8));
    } else if len <= 65535 {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream
        .write_all(&frame)
        .map_err(|e| format!("Lỗi gửi WebSocket CDP: {e}"))
}

fn ws_read_frame(stream: &mut TcpStream) -> Result<(u8, Vec<u8>), String> {
    let mut head = [0u8; 2];
    stream
        .read_exact(&mut head)
        .map_err(|e| format!("Lỗi đọc WebSocket header: {e}"))?;
    let opcode = head[0] & 0x0F;
    let masked = (head[1] & 0x80) != 0;
    let mut len = (head[1] & 0x7F) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).map_err(|e| e.to_string())?;
        len = u16::from_be_bytes(ext) as usize;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        stream.read_exact(&mut ext).map_err(|e| e.to_string())?;
        len = u64::from_be_bytes(ext) as usize;
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask).map_err(|e| e.to_string())?;
    }
    let mut data = vec![0u8; len];
    stream.read_exact(&mut data).map_err(|e| e.to_string())?;
    if masked {
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok((opcode, data))
}

/// Reusable RFC 6455 CDP WebSocket session so Bezier mouse moves & human typing stream over one connection.
pub struct CdpSession {
    stream: TcpStream,
    next_id: u64,
}

impl CdpSession {
    pub fn connect(cdp_port: u16, ws_path: &str) -> Result<Self, String> {
        let addr = format!("127.0.0.1:{cdp_port}")
            .parse()
            .map_err(|_| "Port CDP không hợp lệ".to_string())?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
            .map_err(|e| format!("Không kết nối được CDP :{cdp_port}: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(6)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));

        let mut rng = rand::rng();
        let key_bytes: [u8; 16] = rng.random();
        let ws_key = base64::engine::general_purpose::STANDARD.encode(key_bytes);

        let handshake = format!(
            "GET {ws_path} HTTP/1.1\r\n\
             Host: 127.0.0.1:{cdp_port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(handshake.as_bytes())
            .map_err(|e| format!("CDP handshake lỗi: {e}"))?;

        let mut hdr = Vec::with_capacity(512);
        let mut byte = [0u8; 1];
        while hdr.len() < 4096 {
            stream
                .read_exact(&mut byte)
                .map_err(|e| format!("CDP upgrade đọc lỗi: {e}"))?;
            hdr.push(byte[0]);
            if hdr.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let hdr_str = String::from_utf8_lossy(&hdr);
        if !hdr_str.contains("101") {
            return Err(format!(
                "CDP WebSocket bị từ chối: {}",
                hdr_str.lines().next().unwrap_or("")
            ));
        }
        Ok(Self { stream, next_id: 100 })
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let req_id = self.next_id;
        let msg = json!({ "id": req_id, "method": method, "params": params }).to_string();
        ws_send_text_frame(&mut self.stream, msg.as_bytes())?;

        for _ in 0..48 {
            let (opcode, data) = ws_read_frame(&mut self.stream)?;
            if opcode == 0x08 {
                return Err("CDP WebSocket đã đóng kết nối".into());
            }
            if opcode == 0x09 {
                let _ = self.stream.write_all(&[0x8A, 0x80, 0, 0, 0, 0]);
                continue;
            }
            if opcode == 0x01 || opcode == 0x00 {
                if let Ok(v) = serde_json::from_slice::<Value>(&data) {
                    if v.get("id").and_then(|x| x.as_u64()) == Some(req_id) {
                        if let Some(err) = v.get("error") {
                            return Err(format!("CDP lỗi: {err}"));
                        }
                        return Ok(v.get("result").cloned().unwrap_or_else(|| json!({})));
                    }
                }
            }
        }
        Err("Không nhận được phản hồi CDP phù hợp".into())
    }
}

/// Real RFC 6455 CDP WebSocket RPC call against a running Chromium instance.
pub fn cdp_ws_command(cdp_port: u16, ws_path: &str, method: &str, params: Value) -> Result<Value, String> {
    let mut sess = CdpSession::connect(cdp_port, ws_path)?;
    sess.call(method, params)
}

fn ws_path_from_url(ws_url: &str) -> Result<String, String> {
    let rest = ws_url
        .strip_prefix("ws://")
        .or_else(|| ws_url.strip_prefix("wss://"))
        .ok_or_else(|| "URL WebSocket CDP không hợp lệ".to_string())?;
    let idx = rest.find('/').ok_or_else(|| "Thiếu path WebSocket CDP".to_string())?;
    Ok(rest[idx..].to_string())
}

fn active_page_ws_path(cdp_port: u16) -> Result<String, String> {
    let info = get_profile_automation("page", cdp_port, false)?;
    if !info.page_ws_endpoint.is_empty() {
        return ws_path_from_url(&info.page_ws_endpoint);
    }
    if !info.ws_endpoint.is_empty() {
        return ws_path_from_url(&info.ws_endpoint);
    }
    Err("Không tìm thấy tab trình duyệt đang mở trên CDP.".into())
}

fn browser_ws_path(cdp_port: u16) -> Result<String, String> {
    let info = get_profile_automation("browser", cdp_port, false)?;
    if !info.ws_endpoint.is_empty() {
        return ws_path_from_url(&info.ws_endpoint);
    }
    Err("Không tìm thấy browser WebSocket CDP.".into())
}

pub fn cdp_navigate(cdp_port: u16, url: &str) -> Result<Value, String> {
    let path = active_page_ws_path(cdp_port)?;
    cdp_ws_command(cdp_port, &path, "Page.navigate", json!({ "url": url }))
}

pub fn cdp_evaluate(cdp_port: u16, expression: &str) -> Result<Value, String> {
    let path = active_page_ws_path(cdp_port)?;
    cdp_ws_command(
        cdp_port,
        &path,
        "Runtime.evaluate",
        json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
    )
}

/// Moves the browser mouse cursor along an organic cubic Bezier curve with S-curve velocity.
pub fn cdp_human_move(cdp_port: u16, from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> Result<Value, String> {
    let path = active_page_ws_path(cdp_port)?;
    let mut sess = CdpSession::connect(cdp_port, &path)?;
    let pts = crate::human_touch::generate_human_swipe_points(
        from_x.round() as i32,
        from_y.round() as i32,
        to_x.round() as i32,
        to_y.round() as i32,
        240,
    );
    for pt in &pts {
        let _ = sess.call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": pt.x, "y": pt.y, "button": "none" }),
        )?;
        std::thread::sleep(Duration::from_millis((pt.delay_ms as u64).min(18)));
    }
    Ok(json!({ "moved": true, "x": to_x, "y": to_y, "points": pts.len() }))
}

/// Human-like click: approaches target along a curved Bezier path before mousePressed/mouseReleased.
pub fn cdp_click(cdp_port: u16, x: f64, y: f64) -> Result<Value, String> {
    let path = active_page_ws_path(cdp_port)?;
    let mut sess = CdpSession::connect(cdp_port, &path)?;
    let mut rng = rand::rng();
    let start_x = (x + rng.random_range(-160.0..160.0)).max(8.0);
    let start_y = (y + rng.random_range(-120.0..120.0)).max(8.0);
    let pts = crate::human_touch::generate_human_swipe_points(
        start_x.round() as i32,
        start_y.round() as i32,
        x.round() as i32,
        y.round() as i32,
        220,
    );
    for pt in &pts {
        let _ = sess.call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": pt.x, "y": pt.y, "button": "none" }),
        )?;
        std::thread::sleep(Duration::from_millis((pt.delay_ms as u64).min(15)));
    }
    std::thread::sleep(Duration::from_millis(rng.random_range(28..=70)));
    let _ = sess.call(
        "Input.dispatchMouseEvent",
        json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }),
    )?;
    std::thread::sleep(Duration::from_millis(rng.random_range(42..=95)));
    let res = sess.call(
        "Input.dispatchMouseEvent",
        json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }),
    )?;
    Ok(json!({ "clicked": true, "mode": "bezier-human", "points": pts.len(), "cdp": res }))
}

/// Human-cadence text typing over a single CDP WebSocket session.
pub fn cdp_type(cdp_port: u16, text: &str) -> Result<Value, String> {
    let path = active_page_ws_path(cdp_port)?;
    let mut sess = CdpSession::connect(cdp_port, &path)?;
    let mut rng = rand::rng();
    let mut count = 0usize;
    for ch in text.chars() {
        let _ = sess.call("Input.insertText", json!({ "text": ch.to_string() }))?;
        count += 1;
        std::thread::sleep(Duration::from_millis(rng.random_range(40..=115)));
    }
    Ok(json!({ "typed": count, "mode": "human-cadence" }))
}

pub fn cdp_human_scroll(cdp_port: u16, delta_y: f64) -> Result<Value, String> {
    let path = active_page_ws_path(cdp_port)?;
    let total = delta_y.clamp(-10000.0, 10000.0);
    let steps = 8;
    let chunk = total / (steps as f64);
    let mut rng = rand::rng();
    for _ in 0..steps {
        let _ = cdp_ws_command(
            cdp_port,
            &path,
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseWheel",
                "x": 640.0 + rng.random_range(-20.0..20.0),
                "y": 420.0 + rng.random_range(-20.0..20.0),
                "deltaX": 0.0,
                "deltaY": chunk
            }),
        )?;
        std::thread::sleep(Duration::from_millis(rng.random_range(25..=65)));
    }
    Ok(json!({ "scrolled_y": total, "steps": steps }))
}

pub fn cdp_get_cookies(cdp_port: u16) -> Result<Vec<Value>, String> {
    let path = browser_ws_path(cdp_port)?;
    let res = cdp_ws_command(cdp_port, &path, "Storage.getCookies", json!({}))?;
    Ok(res
        .get("cookies")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default())
}

pub fn cdp_set_cookies(cdp_port: u16, cookies: Vec<Value>) -> Result<usize, String> {
    let path = browser_ws_path(cdp_port)?;
    let count = cookies.len();
    let _ = cdp_ws_command(cdp_port, &path, "Storage.setCookies", json!({ "cookies": cookies }))?;
    Ok(count)
}

/// Injects full anti-detect fingerprint stealth (Canvas/Audio/WebGL2/Fonts/UA/hardwareConcurrency) over live CDP.
pub fn apply_cdp_stealth_with_fp(
    cdp_port: u16,
    fp: &BrowserFingerprint,
    timezone: Option<&str>,
    locale: Option<&str>,
) -> Result<Value, String> {
    let path = active_page_ws_path(cdp_port)?;
    let mut sess = CdpSession::connect(cdp_port, &path)?;
    let stealth_js = build_browser_stealth_js_with_tz(fp, timezone, locale);

    let mut ua_params = json!({
        "userAgent": fp.user_agent,
        "platform": fp.platform,
    });
    if let Some(loc) = locale.filter(|s| !s.trim().is_empty()) {
        ua_params["acceptLanguage"] = json!(loc);
    }
    let _ = sess.call("Emulation.setUserAgentOverride", ua_params);
    let _ = sess.call(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": stealth_js }),
    )?;
    let _ = sess.call("Runtime.evaluate", json!({ "expression": stealth_js }));
    if let Some(tz) = timezone.filter(|s| !s.trim().is_empty()) {
        let _ = sess.call("Emulation.setTimezoneOverride", json!({ "timezoneId": tz }));
    }
    if let Some(loc) = locale.filter(|s| !s.trim().is_empty()) {
        let _ = sess.call("Emulation.setLocaleOverride", json!({ "locale": loc }));
    }
    Ok(json!({
        "stealth_applied": true,
        "timezone": timezone,
        "locale": locale,
        "fingerprint": {
            "seed": fp.seed,
            "user_agent": fp.user_agent,
            "hardware_concurrency": fp.hardware_concurrency,
            "device_memory": fp.device_memory,
            "webgl_vendor": fp.webgl_vendor,
            "webgl_renderer": fp.webgl_renderer,
            "canvas_protected": true,
            "audio_protected": true,
            "fonts_protected": true,
        }
    }))
}

/// Injects anti-detect fingerprint stealth script + optional timezone/locale override over live CDP.
pub fn apply_cdp_stealth(
    cdp_port: u16,
    timezone: Option<&str>,
    locale: Option<&str>,
) -> Result<Value, String> {
    let default_fp = BrowserFingerprint {
        seed: 424242,
        user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36".into(),
        platform: "Win32".into(),
        hardware_concurrency: 8,
        device_memory: 16,
        webgl_vendor: "Google Inc. (NVIDIA)".into(),
        webgl_renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)".into(),
        screen_w: 1920,
        screen_h: 1080,
        canvas_delta: [1, -1, 1],
        audio_noise: 1.7e-7,
        fonts: vec!["Arial".into(), "Segoe UI".into(), "Calibri".into(), "Verdana".into()],
    };
    apply_cdp_stealth_with_fp(cdp_port, &default_fp, timezone, locale)
}

/// Real Win32 window visibility/state control for a running Chromium profile (walks full PID tree).
#[cfg(windows)]
pub fn control_profile_window(root_pid: u32, action: &str) -> Result<usize, String> {
    use std::collections::HashSet;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, SetForegroundWindow,
        ShowWindow, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    };

    // Collect root_pid + all descendant Chrome/Edge processes
    let mut pids = HashSet::new();
    pids.insert(root_pid);
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pairs = Vec::new();
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    pairs.push((entry.th32ProcessID, entry.th32ParentProcessID));
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(snap);
            for _ in 0..4 {
                let mut added = false;
                for (pid, ppid) in &pairs {
                    if pids.contains(ppid) && pids.insert(*pid) {
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }
        }
    }

    struct Ctx {
        pids: HashSet<u32>,
        handles: Vec<HWND>,
    }
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        let mut wpid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut wpid));
        if ctx.pids.contains(&wpid) && GetWindowTextLengthW(hwnd) > 0 {
            ctx.handles.push(hwnd);
        }
        BOOL(1)
    }

    let mut ctx = Ctx {
        pids,
        handles: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }

    let act = action.trim().to_ascii_lowercase();
    let mut affected = 0usize;
    for hwnd in ctx.handles {
        unsafe {
            match act.as_str() {
                "hide" => {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                "show" => {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                "minimize" => {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
                "restore" => {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                "focus" => {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
                _ => return Err(format!("Hành động cửa sổ không hỗ trợ: {action}")),
            }
        }
        affected += 1;
    }
    Ok(affected)
}

#[cfg(not(windows))]
pub fn control_profile_window(_root_pid: u32, _action: &str) -> Result<usize, String> {
    Err("Chỉ hỗ trợ điều khiển cửa sổ Win32 trên Windows".into())
}

/// Restores a Browser Profile directory from its latest (or specified) backup ZIP safely.
pub fn restore_profile_zip(
    conn: &Connection,
    data_root: &Path,
    id: &str,
    backup_path: Option<&str>,
) -> Result<usize, String> {
    let zip_path = match backup_path.filter(|s| !s.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let latest: String = conn
                .query_row(
                    "SELECT file_path FROM backups WHERE profile_id = ?1 ORDER BY created_at DESC LIMIT 1",
                    params![id],
                    |r| r.get(0),
                )
                .map_err(|_| "Chưa có bản sao lưu (backup) nào cho hồ sơ này.".to_string())?;
            PathBuf::from(latest)
        }
    };
    if !zip_path.exists() {
        return Err(format!("Không tìm thấy file backup: {}", zip_path.display()));
    }
    let dst_dir = data_root.join("profiles").join(id);
    std::fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;

    let file = std::fs::File::open(&zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut restored = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = dst_dir.join(enclosed);
        if entry.is_dir() {
            let _ = std::fs::create_dir_all(&out_path);
        } else {
            if let Some(parent) = out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(mut out_f) = std::fs::File::create(&out_path) {
                let _ = std::io::copy(&mut entry, &mut out_f);
                restored += 1;
            }
        }
    }
    Ok(restored)
}

/// Transfers cookies safely: uses live CDP `Storage.getCookies/setCookies` when both profiles are running
/// (bypassing App-Bound Encryption & SQLite locks), or copies offline files when both are stopped.
pub fn copy_profile_cookies_smart(
    data_root: &Path,
    src_id: &str,
    dst_id: &str,
    src_cdp: Option<u16>,
    dst_cdp: Option<u16>,
) -> Result<(String, usize), String> {
    if src_id == dst_id {
        return Err("Hồ sơ nguồn và đích không thể trùng nhau.".into());
    }
    if let (Some(sp), Some(dp)) = (src_cdp, dst_cdp) {
        let cookies = cdp_get_cookies(sp)?;
        let n = cdp_set_cookies(dp, cookies)?;
        return Ok(("cdp-live".into(), n));
    }
    if src_cdp.is_some() || dst_cdp.is_some() {
        return Err(
            "Hãy mở CẢ 2 hồ sơ (để chép Cookie sống qua CDP không bị mã hóa/khóa file) hoặc dừng cả 2 hồ sơ trước khi chép file offline."
                .into(),
        );
    }
    let n = copy_profile_cookies(data_root, src_id, dst_id)?;
    Ok(("offline-files".into(), n))
}

pub fn copy_profile_cookies(
    data_root: &Path,
    src_id: &str,
    dst_id: &str,
) -> Result<usize, String> {
    if src_id == dst_id {
        return Err("Hồ sơ nguồn và đích không thể trùng nhau.".into());
    }
    let src_root = data_root.join("profiles").join(src_id);
    let dst_root = data_root.join("profiles").join(dst_id);
    if !src_root.exists() {
        return Err("Thư mục hồ sơ nguồn chưa có dữ liệu.".into());
    }
    std::fs::create_dir_all(&dst_root).map_err(|e| e.to_string())?;

    let rel_candidates = [
        "Default/Network/Cookies",
        "Default/Network/Cookies-journal",
        "Default/Cookies",
        "Local State",
    ];
    let mut copied = 0usize;
    for rel in rel_candidates {
        let s = src_root.join(rel);
        if s.exists() {
            let d = dst_root.join(rel);
            if let Some(p) = d.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            if std::fs::copy(&s, &d).is_ok() {
                copied += 1;
            }
        }
    }
    if copied == 0 {
        return Err("Không tìm thấy file Cookies trong hồ sơ nguồn (hãy mở hồ sơ ít nhất 1 lần).".into());
    }
    Ok(copied)
}

pub fn backup_profile_zip(conn: &Connection, data_root: &Path, id: &str) -> Result<String, String> {
    let src_dir = data_root.join("profiles").join(id);
    std::fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    let backups_dir = data_root.join("backups");
    std::fs::create_dir_all(&backups_dir).map_err(|e| e.to_string())?;

    let ts = chrono::Utc::now().format("%Y%m%d_%H%M%S");
    let zip_path = backups_dir.join(format!("profile_{}_{ts}.zip", &id[..id.len().min(8)]));
    let file = std::fs::File::create(&zip_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    add_dir_to_zip(&src_dir, &src_dir, &mut zip, options)?;
    zip.finish().map_err(|e| e.to_string())?;

    let size_bytes = std::fs::metadata(&zip_path).map(|m| m.len() as i64).unwrap_or(0);
    let backup_id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let zip_str = zip_path.to_string_lossy().to_string();
    let _ = conn.execute(
        "INSERT INTO backups (id, profile_id, file_path, size_bytes, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![backup_id, id, zip_str, size_bytes, now],
    );
    Ok(zip_str)
}

fn add_dir_to_zip(
    root: &Path,
    current: &Path,
    zip: &mut zip::ZipWriter<std::fs::File>,
    options: zip::write::SimpleFileOptions,
) -> Result<(), String> {
    let entries = std::fs::read_dir(current).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(&path);
        let name = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            if name.contains("Cache") || name.contains("Code Cache") {
                continue;
            }
            let _ = zip.add_directory(format!("{name}/"), options);
            let _ = add_dir_to_zip(root, &path, zip, options);
        } else if let Ok(mut f) = std::fs::File::open(&path) {
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_ok() && zip.start_file(&name, options).is_ok() {
                let _ = zip.write_all(&buf);
            }
        }
    }
    Ok(())
}
