use crate::{adb, db, phone_frame, phones, proxies, qemu_runner, BootProgressInfo};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub fn pick_free_port(start: u16) -> u16 {
    for p in start..(start + 200) {
        if TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return p;
        }
    }
    start
}

#[derive(Debug, Clone)]
pub struct ParsedProxyUrl {
    pub protocol: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub sni: Option<String>,
}

pub fn parse_proxy_url_full(raw: &str) -> Option<ParsedProxyUrl> {
    use base64::Engine;
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (proto, rest_full) = if let Some(r) = s.strip_prefix("socks5://") {
        ("socks5".to_string(), r)
    } else if let Some(r) = s.strip_prefix("ss://") {
        ("ss".to_string(), r)
    } else if let Some(r) = s.strip_prefix("vless://") {
        ("vless".to_string(), r)
    } else if let Some(r) = s.strip_prefix("trojan://") {
        ("trojan".to_string(), r)
    } else if let Some(r) = s.strip_prefix("https://") {
        ("http".to_string(), r)
    } else if let Some(r) = s.strip_prefix("http://") {
        ("http".to_string(), r)
    } else {
        ("http".to_string(), s)
    };

    // Strip #fragment and parse ?query (for sni=...)
    let without_frag = rest_full.split('#').next().unwrap_or(rest_full);
    let (main_part, query_part) = match without_frag.split_once('?') {
        Some((m, q)) => (m, Some(q)),
        None => (without_frag, None),
    };
    let sni = query_part.and_then(|q| {
        q.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            if k.eq_ignore_ascii_case("sni") && !v.is_empty() {
                Some(v.to_string())
            } else {
                None
            }
        })
    });

    let (auth_part, host_part) = match main_part.rsplit_once('@') {
        Some((a, h)) => (Some(a), h),
        None => (None, main_part),
    };
    let host_clean = host_part.split('/').next().unwrap_or(host_part);
    let (host, port_str) = host_clean.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;

    let (mut username, mut password) = (String::new(), String::new());
    if let Some(auth) = auth_part {
        if proto == "ss" && !auth.contains(':') {
            // SIP002 base64-encoded "method:password"
            let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(auth)
                .or_else(|_| base64::engine::general_purpose::STANDARD.decode(auth))
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .unwrap_or_default();
            if let Some((m, p)) = decoded.split_once(':') {
                username = m.to_string();
                password = p.to_string();
            }
        } else if let Some((u, p)) = auth.split_once(':') {
            username = u.to_string();
            password = p.to_string();
        } else {
            username = auth.to_string();
        }
    }

    Some(ParsedProxyUrl {
        protocol: proto,
        host: host.to_string(),
        port,
        username,
        password,
        sni,
    })
}

pub fn parse_proxy_url(raw: &str) -> Option<(String, String, u16)> {
    let p = parse_proxy_url_full(raw)?;
    Some((p.protocol, p.host, p.port))
}

/// Resolves credentials from DB first, then spawns sing-box WITHOUT holding the DB lock.
pub fn start_singbox_for_phone(
    data_root: &Path,
    db: &Arc<Mutex<Connection>>,
    phone: &phones::PhoneProfile,
    running_proxies: &Arc<Mutex<HashMap<String, u32>>>,
) -> Result<Option<u16>, String> {
    if phone.proxy.trim().is_empty() {
        if let Some(old_pid) = running_proxies.lock().unwrap().remove(&phone.id) {
            adb::kill_pid(old_pid);
        }
        return Ok(None);
    }
    let vm_env = qemu_runner::inspect_vm_environment();
    if !vm_env.singbox_ready {
        return Ok(None);
    }
    let Some(parsed) = parse_proxy_url_full(&phone.proxy) else {
        return Ok(None);
    };

    let (db_user, db_pass) = {
        let conn = db.lock().unwrap();
        proxies::list_proxies(&conn)
            .unwrap_or_default()
            .into_iter()
            .find(|px| px.host == parsed.host && px.port == parsed.port)
            .map(|px| {
                let pw = crate::credentials::read_proxy_secret_resolved(&conn, &px.id);
                (px.username, pw)
            })
            .unwrap_or_default()
    };

    let username = if !parsed.username.is_empty() { parsed.username } else { db_user };
    let password = if !parsed.password.is_empty() { parsed.password } else { db_pass };

    let local_port = pick_free_port(28100);
    let cfg_path = data_root
        .join("phones")
        .join(&phone.id)
        .join("sing-box.json");
    let cfg_val = proxies::build_singbox_config_json(
        local_port,
        &parsed.protocol,
        &parsed.host,
        parsed.port,
        &username,
        &password,
        parsed.sni.as_deref(),
    );
    if let Some(parent) = cfg_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg_val).unwrap())
        .map_err(|e| e.to_string())?;

    if let Some(old_pid) = running_proxies.lock().unwrap().remove(&phone.id) {
        adb::kill_pid(old_pid);
    }
    let sb_exe = PathBuf::from(vm_env.singbox_path);
    let child = adb::hidden_command(&sb_exe)
        .args(["run", "-c", &cfg_path.to_string_lossy()])
        .spawn()
        .map_err(|e| format!("Không chạy được sing-box: {e}"))?;
    running_proxies.lock().unwrap().insert(phone.id.clone(), child.id());
    Ok(Some(local_port))
}

/// Restarts sing-box for a phone and updates global http_proxy on the running Android device.
pub fn apply_proxy_live(
    data_root: &Path,
    db: &Arc<Mutex<Connection>>,
    running_proxies: &Arc<Mutex<HashMap<String, u32>>>,
    phone: &phones::PhoneProfile,
) -> Result<Option<u16>, String> {
    let local_port = start_singbox_for_phone(data_root, db, phone, running_proxies)?;
    if let Ok(serial) = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial) {
        if let Some(p) = local_port {
            let _ = adb::adb_shell(
                &serial,
                &["settings", "put", "global", "http_proxy", &format!("127.0.0.1:{p}")],
            );
            let _ = adb::adb_shell(&serial, &["settings", "put", "global", "private_dns_mode", "off"]);
        } else if !phone.proxy.trim().is_empty() {
            let clean = phone
                .proxy
                .trim()
                .trim_start_matches("http://")
                .trim_start_matches("socks5://");
            let _ = adb::adb_shell(&serial, &["settings", "put", "global", "http_proxy", clean]);
            let _ = adb::adb_shell(&serial, &["settings", "put", "global", "private_dns_mode", "off"]);
        } else {
            let _ = adb::adb_shell(&serial, &["settings", "put", "global", "http_proxy", ":0"]);
        }
    }
    Ok(local_port)
}

pub fn build_scrcpy_args(serial: &str, title: &str, no_audio: bool) -> Vec<String> {
    build_scrcpy_args_ex(serial, title, no_audio, false)
}

/// Builds `scrcpy` launch arguments.
/// - Always uses smooth 60 FPS, 1080p max-size, and 8M bitrate (matching QTV Hub clarity & fluidity).
/// - When `embedded_real_touch` is true, runs borderless off-screen with `--mouse=disabled` so
///   `AndroidHubPhoneFrame` embeds it seamlessly and drives real kernel `/dev/uinput` `sec_touchscreen` touch.
pub fn build_scrcpy_args_ex(
    serial: &str,
    title: &str,
    no_audio: bool,
    embedded_real_touch: bool,
) -> Vec<String> {
    let mut args = vec![
        "-s".to_string(),
        serial.to_string(),
        "--max-size=1080".to_string(),
        "--max-fps=60".to_string(),
        "--video-bit-rate=8M".to_string(),
        "--window-title".to_string(),
        title.to_string(),
        "--window-height".to_string(),
        "660".to_string(),
    ];
    if embedded_real_touch {
        args.push("--mouse=disabled".to_string());
        args.push("--keyboard=disabled".to_string());
        args.push("--window-borderless".to_string());
        args.push("--window-x=-32000".to_string());
        args.push("--window-y=-32000".to_string());
    }
    if no_audio {
        args.push("--no-audio".to_string());
    } else {
        // Redroid Android 14 ships AAC/FLAC encoders (not Opus); scrcpy 5.x defaults to Opus and crashes without this.
        args.push("--audio-codec=aac".to_string());
    }
    args
}

/// Applies QTV Hub-style sleek dark title bar (`#202020`) to a spawned `scrcpy` window,
/// optionally positioning it directly over the boot loading splash before dismissing the splash.
#[cfg(windows)]
fn style_phone_window_dark_async(
    pid: u32,
    anchor_pos: Option<(i32, i32)>,
    close_splash: Option<Arc<AtomicBool>>,
) {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, SetWindowPos, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };

    struct FindCtx {
        target_pid: u32,
        hwnd: Option<HWND>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FindCtx);
        let mut wpid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut wpid));
        if wpid == ctx.target_pid && IsWindowVisible(hwnd).as_bool() {
            ctx.hwnd = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    std::thread::spawn(move || {
        for _ in 0..80 {
            let mut ctx = FindCtx {
                target_pid: pid,
                hwnd: None,
            };
            unsafe {
                let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut FindCtx as isize));
            }
            if let Some(hwnd) = ctx.hwnd {
                unsafe {
                    let dark: i32 = 1;
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWINDOWATTRIBUTE(20), // DWMWA_USE_IMMERSIVE_DARK_MODE
                        &dark as *const i32 as *const _,
                        std::mem::size_of::<i32>() as u32,
                    );
                    let caption_bg: u32 = 0x00202020; // #202020 matching QTV Hub phone-frame
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWINDOWATTRIBUTE(35), // DWMWA_CAPTION_COLOR
                        &caption_bg as *const u32 as *const _,
                        std::mem::size_of::<u32>() as u32,
                    );
                    let caption_fg: u32 = 0x00E4E4E7;
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWINDOWATTRIBUTE(36), // DWMWA_TEXT_COLOR
                        &caption_fg as *const u32 as *const _,
                        std::mem::size_of::<u32>() as u32,
                    );
                    if let Some((x, y)) = anchor_pos {
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            x,
                            y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                        );
                    } else {
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                        );
                    }
                }
                if let Some(flag) = close_splash {
                    flag.store(true, Ordering::SeqCst);
                }
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if let Some(flag) = close_splash {
            flag.store(true, Ordering::SeqCst);
        }
    });
}

#[cfg(not(windows))]
fn style_phone_window_dark_async(
    _pid: u32,
    _anchor_pos: Option<(i32, i32)>,
    close_splash: Option<Arc<AtomicBool>>,
) {
    if let Some(flag) = close_splash {
        flag.store(true, Ordering::SeqCst);
    }
}

fn spawn_scrcpy_once(scrcpy: &Path, args: &[String]) -> Result<(u32, Option<String>), String> {
    use std::fs::File;
    use std::process::Stdio;

    let log_path = std::env::temp_dir().join(format!(
        "ah_scrcpy_{}.log",
        uuid::Uuid::new_v4().simple()
    ));
    let mut cmd = std::process::Command::new(scrcpy);
    cmd.args(args);
    if let Some(dir) = scrcpy.parent() {
        cmd.current_dir(dir);
    }
    if let Ok(adb_bin) = adb::find_adb() {
        cmd.env("ADB", adb_bin);
    }
    if let Ok(err_file) = File::create(&log_path) {
        if let Ok(out_file) = err_file.try_clone() {
            cmd.stdout(Stdio::from(out_file));
        }
        cmd.stderr(Stdio::from(err_file));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Không mở được cửa sổ scrcpy: {e}"))?;
    let pid = child.id();

    // Detect immediate startup crash (e.g. missing audio codec or disconnected ADB) within 1.8s
    for _ in 0..18 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Ok(Some(status)) = child.try_wait() {
            let log_text = std::fs::read_to_string(&log_path).unwrap_or_default();
            let _ = std::fs::remove_file(&log_path);
            let tail: String = log_text
                .lines()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ");
            return Ok((
                0,
                Some(format!("scrcpy thoát sớm ({status}): {tail}")),
            ));
        }
    }
    Ok((pid, None))
}

pub fn launch_scrcpy_window(serial: &str, title: &str) -> Result<u32, String> {
    launch_scrcpy_window_opts(serial, title, false)
}

pub fn launch_scrcpy_window_opts(serial: &str, title: &str, no_audio: bool) -> Result<u32, String> {
    launch_scrcpy_window_ex(serial, title, no_audio, false)
}

pub fn launch_scrcpy_window_ex(
    serial: &str,
    title: &str,
    no_audio: bool,
    embedded_real_touch: bool,
) -> Result<u32, String> {
    let vm_env = qemu_runner::inspect_vm_environment();
    let scrcpy = if vm_env.scrcpy_ready {
        PathBuf::from(vm_env.scrcpy_path)
    } else {
        return Err("Chưa tìm thấy scrcpy.exe trong L:\\AndroidHubData\\bin".to_string());
    };

    let primary_args = build_scrcpy_args_ex(serial, title, no_audio, embedded_real_touch);
    let (pid, early_err) = spawn_scrcpy_once(&scrcpy, &primary_args)?;
    if early_err.is_none() && pid > 0 {
        return Ok(pid);
    }
    if !no_audio {
        // Automatic fallback to --no-audio (e.g. Android < 11 or audio HAL error)
        let fallback_args = build_scrcpy_args_ex(serial, title, true, embedded_real_touch);
        let (fb_pid, fb_err) = spawn_scrcpy_once(&scrcpy, &fallback_args)?;
        if fb_err.is_none() && fb_pid > 0 {
            return Ok(fb_pid);
        }
        return Err(fb_err.unwrap_or_else(|| early_err.unwrap_or_else(|| "scrcpy thoát bất ngờ".into())));
    }
    Err(early_err.unwrap_or_else(|| "scrcpy thoát bất ngờ".into()))
}

/// Replaces any existing scrcpy viewer for `phone_id` to prevent orphaned duplicate windows.
pub fn launch_scrcpy_for_phone(
    running_viewers: &Arc<Mutex<HashMap<String, u32>>>,
    phone_id: &str,
    serial: &str,
    title: &str,
) -> Result<u32, String> {
    launch_scrcpy_for_phone_opts(running_viewers, phone_id, serial, title, false)
}

pub fn launch_scrcpy_for_phone_opts(
    running_viewers: &Arc<Mutex<HashMap<String, u32>>>,
    phone_id: &str,
    serial: &str,
    title: &str,
    no_audio: bool,
) -> Result<u32, String> {
    if let Some(tp) = phone_frame::touch_port_from_serial(serial) {
        if phone_frame::probe_touch_port(tp) {
            if let Some(old_pid) = running_viewers.lock().unwrap().remove(phone_id) {
                adb::kill_pid(old_pid);
            }
            let display_name = title.trim_end_matches(" ✓").to_string();
            let ready_title = if title.contains('✓') {
                title.to_string()
            } else {
                format!("{display_name} ✓")
            };
            let frame = phone_frame::spawn_phone_frame(
                display_name,
                "Cảm ứng thật 60 FPS".to_string(),
                Arc::new(AtomicBool::new(false)),
            );
            frame.update_progress(92, "Đang kết nối màn hình 60 FPS...");
            let pid = match launch_scrcpy_window_ex(serial, &ready_title, no_audio, true) {
                Ok(p) => p,
                Err(e) => {
                    frame.close();
                    return Err(e);
                }
            };
            running_viewers.lock().unwrap().insert(phone_id.to_string(), pid);
            frame.attach_scrcpy(pid, Some(tp), Some(serial.to_string()), &ready_title);
            return Ok(pid);
        }
    }
    launch_scrcpy_for_phone_styled(running_viewers, phone_id, serial, title, no_audio, None, None)
}

fn launch_scrcpy_for_phone_styled(
    running_viewers: &Arc<Mutex<HashMap<String, u32>>>,
    phone_id: &str,
    serial: &str,
    title: &str,
    no_audio: bool,
    anchor_pos: Option<(i32, i32)>,
    close_splash: Option<Arc<AtomicBool>>,
) -> Result<u32, String> {
    if let Some(old_pid) = running_viewers.lock().unwrap().remove(phone_id) {
        adb::kill_pid(old_pid);
    }
    let pid = launch_scrcpy_window_opts(serial, title, no_audio)?;
    running_viewers.lock().unwrap().insert(phone_id.to_string(), pid);
    style_phone_window_dark_async(pid, anchor_pos, close_splash);
    Ok(pid)
}

struct PresetProps {
    display_name: &'static str,
    mfg: &'static str,
    brand: &'static str,
    model: &'static str,
    device: &'static str,
    name: &'static str,
    board: &'static str,
    platform: &'static str,
    soc_mfg: &'static str,
    soc_model: &'static str,
    fingerprint: &'static str,
    description: &'static str,
    build_id: &'static str,
    display_id: &'static str,
    flavor: &'static str,
    incremental: &'static str,
    sec_patch: &'static str,
    baseband: &'static str,
    ril_impl: &'static str,
}

pub fn preset_modem_meta(preset: &str) -> (&'static str, &'static str) {
    let p = get_preset_props(preset);
    (p.baseband, p.soc_model)
}

fn get_preset_props(preset: &str) -> PresetProps {
    match preset {
        "poco-f6" => PresetProps {
            display_name: "POCO F6",
            mfg: "Xiaomi",
            brand: "POCO",
            model: "24069PC21G",
            device: "peridot",
            name: "peridot_global",
            board: "peridot",
            platform: "pineapple",
            soc_mfg: "QTI",
            soc_model: "SM8635",
            fingerprint: "POCO/peridot_global/peridot:14/UKQ1.240116.001/V816.0.9.0.UNPMIXM:user/release-keys",
            description: "peridot_global-user 14 UKQ1.240116.001 V816.0.9.0.UNPMIXM release-keys",
            build_id: "UKQ1.240116.001",
            display_id: "UKQ1.240116.001",
            flavor: "peridot_global-user",
            incremental: "V816.0.9.0.UNPMIXM",
            sec_patch: "2024-09-01",
            baseband: ".1-00137-PINEAPPLE_GEN_PACK-1.58652.8.62031.3",
            ril_impl: "Qualcomm RIL 1.0",
        },
        "lab-d" => PresetProps {
            display_name: "Galaxy S23 Ultra",
            mfg: "samsung",
            brand: "samsung",
            model: "SM-S918B",
            device: "dm3q",
            name: "dm3qxxx",
            board: "kalama",
            platform: "kalama",
            soc_mfg: "QTI",
            soc_model: "SM8550",
            fingerprint: "samsung/dm3qxxx/dm3q:14/UP1A.231005.007/S918BXXS6CXJ1:user/release-keys",
            description: "dm3qxxx-user 14 UP1A.231005.007 S918BXXS6CXJ1 release-keys",
            build_id: "UP1A.231005.007",
            display_id: "UP1A.231005.007.S918BXXS6CXJ1",
            flavor: "dm3qxxx-user",
            incremental: "S918BXXS6CXJ1",
            sec_patch: "2024-10-01",
            baseband: "S918BXXS6CXJ1",
            ril_impl: "Samsung RIL v3.0",
        },
        _ => PresetProps {
            display_name: "Galaxy A52 5G",
            mfg: "samsung",
            brand: "samsung",
            model: "SM-A526B",
            device: "a52xq",
            name: "a52xqxx",
            board: "lito",
            platform: "lito",
            soc_mfg: "QTI",
            soc_model: "SM7225",
            fingerprint: "samsung/a52xqxx/a52xq:14/UP1A.231005.007/A526BXXS8GXE1:user/release-keys",
            description: "a52xqxx-user 14 UP1A.231005.007 A526BXXS8GXE1 release-keys",
            build_id: "UP1A.231005.007",
            display_id: "UP1A.231005.007.A526BXXS8GXE1",
            flavor: "a52xqxx-user",
            incremental: "A526BXXS8GXE1",
            sec_patch: "2024-05-01",
            baseband: "A526BXXS8GXE1",
            ril_impl: "Samsung RIL v3.0",
        },
    }
}

pub fn swap_bcd_digits(digits: &str) -> String {
    let clean: Vec<char> = digits.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut out = String::with_capacity(clean.len());
    let mut i = 0;
    while i < clean.len() {
        if i + 1 < clean.len() {
            out.push(clean[i + 1]);
            out.push(clean[i]);
        } else {
            out.push('F');
            out.push(clean[i]);
        }
        i += 2;
    }
    out
}

fn replace_xml_tag_value(xml: &str, open_tag: &str, close_tag: &str, new_val: &str) -> String {
    if let Some(start) = xml.find(open_tag) {
        let val_start = start + open_tag.len();
        if let Some(rel_end) = xml[val_start..].find(close_tag) {
            let mut out = String::with_capacity(xml.len() + 32);
            out.push_str(&xml[..val_start]);
            out.push_str(new_val);
            out.push_str(&xml[val_start + rel_end..]);
            return out;
        }
    }
    xml.to_string()
}

pub fn patch_icc_profile_xml(xml: &str, imsi: &str, iccid: &str, mnc_len: usize) -> String {
    let mut out = replace_xml_tag_value(xml, "<CIMI>", "</CIMI>", imsi);
    out = replace_xml_tag_value(&out, "<CCID>", "</CCID>", iccid);

    let bcd_iccid = swap_bcd_digits(iccid);
    if bcd_iccid.len() == 20 {
        let marker = "cmd=\"B0\" p1=\"0\" p2=\"0\" p3=\"A\" data=\"\">144,0,";
        if let Some(pos) = out.find(marker) {
            let val_start = pos + marker.len();
            if let Some(rel_end) = out[val_start..].find("</SIMIO>") {
                let mut tmp = String::with_capacity(out.len());
                tmp.push_str(&out[..val_start]);
                tmp.push_str(&bcd_iccid);
                tmp.push_str(&out[val_start + rel_end..]);
                out = tmp;
            }
        }
    }

    // Update EF_AD (6FAD) byte 4 to match MNC length (2 or 3 digits)
    let mnc_hex = if mnc_len == 3 { "00000003" } else { "00000002" };
    if let Some(ad_pos) = out.find("EF_AD") {
        let marker = "cmd=\"B0\" p1=\"0\" p2=\"0\" p3=\"4\" data=\"\">144,0,";
        if let Some(rel_pos) = out[ad_pos..].find(marker) {
            let val_start = ad_pos + rel_pos + marker.len();
            if let Some(rel_end) = out[val_start..].find("</SIMIO>") {
                let mut tmp = String::with_capacity(out.len());
                tmp.push_str(&out[..val_start]);
                tmp.push_str(mnc_hex);
                tmp.push_str(&out[val_start + rel_end..]);
                out = tmp;
            }
        }
    }
    out
}

/// Builds a per-phone patched `iccprofile.xml` (for `emulator.exe -icc-profile`) and updates AVD `numeric_operator.xml`.
pub fn prepare_avd_icc_profile(
    data_root: &Path,
    sdk_root: Option<&Path>,
    phone: &phones::PhoneProfile,
) -> Option<PathBuf> {
    if phone.runtime != "avd" {
        return None;
    }

    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let op_name = sim
        .get("operator_name")
        .and_then(|v| v.as_str())
        .unwrap_or(&phone.carrier);
    let imsi = sim
        .get("imsi")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{mcc}{mnc}0000000000")[..15].to_string());
    let iccid = sim
        .get("iccid")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("89{mcc}{mnc}000000000000000")[..20].to_string());

    // Update AVD numeric_operator.xml (create parent dirs if first boot)
    if let Ok(user_profile) = std::env::var("USERPROFILE") {
        if !phone.adb_serial.trim().is_empty() {
            let modem_files_dir = PathBuf::from(&user_profile)
                .join(".android")
                .join("avd")
                .join(format!("{}.avd", phone.adb_serial))
                .join("modem_simulator")
                .join("etc")
                .join("modem_simulator")
                .join("files");
            let _ = std::fs::create_dir_all(&modem_files_dir);
            let num_xml = modem_files_dir.join("numeric_operator.xml");
            let short_tag: String = op_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            let content = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<resources xmlns:xliff=\"urn:oasis:names:tc:xliff:document:1.2\">\n\
    <add-resource name=\"numeric_to_operator\" type=\"array\"/>\n\
    <string-array name=\"numeric_to_operator\">\n\
        <item numeric=\"310260\">{op_name}={short_tag}</item>\n\
        <item numeric=\"311740\">{op_name}={short_tag}</item>\n\
        <item numeric=\"{mcc}{mnc}\">{op_name}={short_tag}</item>\n\
    </string-array>\n\
</resources>\n"
            );
            let _ = std::fs::write(&num_xml, content);
        }
    }

    // Locate template iccprofile_for_sim0.xml from SDK system-image or AVD dir
    let mut template_candidates = Vec::new();
    if let Some(sdk) = sdk_root {
        let sys_sub = if phone.platform == "android-37.0" {
            r"system-images\android-37.0\google_apis_playstore\x86_64\data\misc\modem_simulator\iccprofile_for_sim0.xml"
        } else {
            r"system-images\android-35\google_apis\x86_64\data\misc\modem_simulator\iccprofile_for_sim0.xml"
        };
        template_candidates.push(sdk.join(sys_sub));
    }
    if let Ok(user_profile) = std::env::var("USERPROFILE") {
        if !phone.adb_serial.trim().is_empty() {
            template_candidates.push(
                PathBuf::from(user_profile)
                    .join(".android")
                    .join("avd")
                    .join(format!("{}.avd", phone.adb_serial))
                    .join("modem_simulator")
                    .join("iccprofile_for_sim0.xml"),
            );
        }
    }

    let raw_xml = template_candidates
        .into_iter()
        .find_map(|p| std::fs::read_to_string(p).ok())?;
    let patched = patch_icc_profile_xml(&raw_xml, &imsi, &iccid, mnc.len());

    let phone_dir = data_root.join("phones").join(&phone.id);
    let _ = std::fs::create_dir_all(&phone_dir);
    let out_icc = phone_dir.join("iccprofile.xml");
    std::fs::write(&out_icc, &patched).ok()?;

    // Also mirror to AVD modem_simulator/iccprofile_for_sim0.xml for consistency
    if let Ok(user_profile) = std::env::var("USERPROFILE") {
        if !phone.adb_serial.trim().is_empty() {
            let avd_icc = PathBuf::from(user_profile)
                .join(".android")
                .join("avd")
                .join(format!("{}.avd", phone.adb_serial))
                .join("modem_simulator")
                .join("iccprofile_for_sim0.xml");
            if avd_icc.exists() {
                let _ = std::fs::write(&avd_icc, &patched);
            }
        }
    }

    Some(out_icc)
}

pub fn sync_avd_modem_operator(data_root: &Path, phone: &phones::PhoneProfile) {
    let sdk = adb::find_android_sdk();
    let _ = prepare_avd_icc_profile(data_root, sdk.as_deref(), phone);
}

/// Deterministic 64-bit FNV-1a hex signature of a phone's early-boot identity & patches.
/// When `/vendor/etc/init/ah_early_boot.rc` has already applied this exact signature at `post-fs-data`
/// (before `zygote` ever started), `spawn_boot_provisioner` skips `adb root`, `resetprop` push,
/// and `ctl.restart zygote`, cutting ~18-22s off every boot.
pub fn compute_identity_signature(data_root: &Path, phone: &phones::PhoneProfile) -> String {
    let p = get_preset_props(&phone.preset);
    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let sim_op = sim.get("operator_name").and_then(|v| v.as_str()).unwrap_or(&phone.carrier);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let dev_serial = sim.get("serial").and_then(|v| v.as_str()).unwrap_or("AH7788991122");
    let up = phones::resolve_phone_uptime_profile(data_root, phone);
    let batt = phones::resolve_phone_battery_profile(data_root, phone);
    let (wifi_mac, bt_mac, _, _) = phones::resolve_phone_wifi_macs(phone);
    let storage_gib = crate::qemu_runner::preset_storage_gib(&phone.preset);

    let payload = format!(
        "ah-early-v16|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|berberis-0.2.3",
        phone.preset,
        p.model,
        p.fingerprint,
        p.display_id,
        p.baseband,
        dev_serial,
        phone.locale,
        phone.timezone,
        sim_op,
        mcc,
        mnc,
        phone.arm_mode,
        up.boot_epoch_sec,
        batt.cycle_count,
        wifi_mac,
        bt_mac,
        storage_gib,
        GRALLOC_GBM_PATCHED_MD5,
        GRALLOC_AH_64_MD5,
        GRALLOC_AH_32_MD5,
        AH_TOUCHD_MD5,
        BT_HAL_PATCHED_MD5,
    );
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in payload.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Generates `/vendor/etc/init/ah_early_boot.rc` so `qemu-redroid` applies device identity,
/// Berberis/gralloc props, `/dev/dma_heap/system` permissions, and input nodes at `post-fs-data`
/// (before `zygote` starts) — avoiding a second full `zygote` restart on every subsequent boot.
pub fn build_early_boot_rc() -> &'static str {
    r#"on post-fs-data
    exec - root root -- /system/bin/sh /vendor/bin/ah_early_boot.sh
    setprop service.adb.root 1
    setprop service.adb.tcp.port 5555
    start ah_touchd

on property:apexd.status=ready
    stop adbd
    start ah_dbg

on property:init.svc.adbd=running
    stop adbd
    start ah_dbg

on property:init.svc.console=running
    stop console

service ah_dbg /apex/com.android.adbd/bin/adbd --root_seclabel=u:r:su:s0
    class late_start
    disabled
    user root
    group root shell log readproc

service ah_touchd /vendor/bin/ah-touchd
    user root
    group root input
    disabled

service ah_post_boot /system/bin/sh /vendor/bin/ah_post_boot_root.sh
    user root
    group root system inet net_admin net_raw wifi
    disabled
    oneshot

on property:sys.boot_completed=1
    start ah_post_boot
"#
}

fn apply_identity_with_resetprop(
    data_root: &Path,
    serial: &str,
    phone: &phones::PhoneProfile,
    force_reapply: bool,
) -> Result<bool, String> {
    let adb_bin = adb::find_adb()?;
    let is_redroid = phone.runtime == "qemu-redroid";
    let p = get_preset_props(&phone.preset);
    let id_sig = compute_identity_signature(data_root, phone);

    // Fast path for qemu-redroid: if ah_early_boot.rc already applied the exact identity & patches
    // before zygote started on this boot, skip adb root, resetprop push, and ctl.restart zygote!
    if is_redroid && !force_reapply {
        let fast_check = format!(
            "[ \"$(getprop ro.ah.identity_sig 2>/dev/null)\" = '{id_sig}' ] \
             && [ \"$(getprop ro.product.model 2>/dev/null)\" = '{}' ] \
             && [ -f /vendor/etc/init/ah_early_boot.rc ] \
             && [ -x /vendor/bin/ah_post_boot_root.sh ] \
             && echo FAST_OK",
            p.model
        );
        if let Ok(out) = adb::adb_shell_timeout(serial, &[&fast_check], 6) {
            if out.trim() == "FAST_OK" {
                return Ok(false);
            }
        }
    }

    if !adb::adb_is_root(serial) {
        let mut root_cmd = adb::hidden_command(&adb_bin);
        root_cmd.args(["-s", serial, "root"]);
        let _ = adb::run_command_with_timeout(&mut root_cmd, 10);
        std::thread::sleep(std::time::Duration::from_millis(900));
        if serial.contains(':') {
            let mut reconn = adb::hidden_command(&adb_bin);
            reconn.args(["connect", serial]);
            let _ = adb::run_command_with_timeout(&mut reconn, 5);
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
    }

    if !adb::adb_is_root(serial) {
        return Err(
            "Thiết bị không hỗ trợ adb root (image Google Play Store là user build không cho root), không thể áp dụng resetprop."
                .to_string(),
        );
    }

    let resetprop_candidates = [
        PathBuf::from(r"L:\AndroidHubData\bin\resetprop"),
        PathBuf::from(r"F:\AndroidHubData\bin\resetprop"),
    ];
    let Some(resetprop_local) = resetprop_candidates.into_iter().find(|p| p.exists()) else {
        return Err("Không tìm thấy binary resetprop tại L:\\AndroidHubData\\bin\\resetprop".into());
    };

    // Magisk's resetprop is a multi-call binary that dispatches by argv[0] basename ("resetprop").
    let rp_remote = if is_redroid {
        "/vendor/bin/resetprop"
    } else {
        "/data/local/tmp/resetprop"
    };
    let rp_exists = adb::adb_shell_timeout(
        serial,
        &[&format!(
            "[ -x '{rp_remote}' ] && [ \"$(stat -c %s '{rp_remote}' 2>/dev/null || echo 0)\" -gt 10000 ] && echo OK"
        )],
        5,
    )
    .map(|o| o.trim() == "OK")
    .unwrap_or(false);

    if !rp_exists {
        if is_redroid {
            let _ = adb::adb_shell_timeout(
                serial,
                &["mount -o rw,remount /vendor 2>/dev/null || mount -o rw,remount / 2>/dev/null || true; rm -f /vendor/bin/ah_resetprop /vendor/bin/resetprop"],
                6,
            );
        }
        let mut push_rp = adb::hidden_command(&adb_bin);
        push_rp.args([
            "-s",
            serial,
            "push",
            &resetprop_local.to_string_lossy(),
            rp_remote,
        ]);
        let rp_out = adb::run_command_with_timeout(&mut push_rp, 15)?;
        if !rp_out.status.success() {
            return Err(format!(
                "Không đẩy được resetprop vào máy: {}",
                String::from_utf8_lossy(&rp_out.stderr).trim()
            ));
        }
        let _ = adb::adb_shell_timeout(
            serial,
            &[&format!("chmod 755 '{rp_remote}' && chown root:root '{rp_remote}' 2>/dev/null || true")],
            5,
        );
    }

    let mut lines = Vec::new();
    lines.push("#!/system/bin/sh".to_string());
    lines.push(format!("RP={rp_remote}"));
    lines.push("[ -x \"$RP\" ] || RP=/data/local/tmp/resetprop".to_string());
    lines.push("chmod 755 \"$RP\" 2>/dev/null || true".to_string());

    let partitions = [
        "",
        ".system",
        ".vendor",
        ".odm",
        ".product",
        ".system_ext",
        ".bootimage",
        ".system_dlkm",
        ".vendor_dlkm",
    ];
    for part in partitions {
        lines.push(format!("$RP ro.product{part}.manufacturer '{}'", p.mfg));
        lines.push(format!("$RP ro.product{part}.brand '{}'", p.brand));
        lines.push(format!("$RP ro.product{part}.model '{}'", p.model));
        lines.push(format!("$RP ro.product{part}.device '{}'", p.device));
        lines.push(format!("$RP ro.product{part}.name '{}'", p.name));
    }
    let fp_parts = [
        "ro.build.fingerprint",
        "ro.product.build.fingerprint",
        "ro.system.build.fingerprint",
        "ro.vendor.build.fingerprint",
        "ro.odm.build.fingerprint",
        "ro.bootimage.build.fingerprint",
        "ro.system_dlkm.build.fingerprint",
        "ro.system_ext.build.fingerprint",
        "ro.vendor_dlkm.build.fingerprint",
    ];
    for fp in fp_parts {
        lines.push(format!("$RP {fp} '{}'", p.fingerprint));
    }
    // Overwrite all partition build metadata so zero AOSP/eng.frank build IDs leak in Settings or getprop
    let build_part_prefixes = [
        "ro.system",
        "ro.vendor",
        "ro.product",
        "ro.odm",
        "ro.system_ext",
        "ro.bootimage",
        "ro.system_dlkm",
        "ro.vendor_dlkm",
    ];
    for pref in build_part_prefixes {
        lines.push(format!("$RP {pref}.build.version.incremental '{}'", p.incremental));
        lines.push(format!("$RP {pref}.build.id '{}'", p.build_id));
        lines.push(format!("$RP {pref}.build.type 'user'"));
        lines.push(format!("$RP {pref}.build.tags 'release-keys'"));
    }

    let mut static_kv: Vec<(&str, &str)> = vec![
        ("ro.product.board", p.board),
        ("ro.board.platform", p.platform),
        ("ro.soc.manufacturer", p.soc_mfg),
        ("ro.soc.model", p.soc_model),
        ("ro.build.characteristics", "default"),
        ("ro.build.description", p.description),
        ("ro.build.display.id", p.display_id),
        ("ro.build.id", p.build_id),
        ("ro.build.flavor", p.flavor),
        ("ro.build.product", p.device),
        ("ro.build.type", "user"),
        ("ro.build.tags", "release-keys"),
        ("ro.build.version.incremental", p.incremental),
        ("ro.build.version.security_patch", p.sec_patch),
        ("ro.vendor.build.security_patch", p.sec_patch),
        ("ro.boot.verifiedbootstate", "green"),
        ("ro.boot.flash.locked", "1"),
        ("ro.boot.vbmeta.device_state", "locked"),
        ("ro.boot.veritymode", "enforcing"),
        ("bluetooth.device.default_name", p.display_name),
        ("gsm.version.baseband", p.baseband),
        ("gsm.version.ril-impl", p.ril_impl),
    ];
    if !is_redroid {
        // Keep ro.hardware.egl=emulation & gralloc/vulkan=ranchu so RenderThread stays 100% stable on AVD.
        // On qemu-redroid, ro.debuggable/ro.secure are applied post-boot so adbd always starts cleanly as root.
        static_kv.extend([
            ("ro.debuggable", "0"),
            ("ro.secure", "1"),
            ("ro.hardware", "qcom"),
            ("ro.hardware.egl", "emulation"),
            ("persist.graphics.egl", "emulation"),
            ("ro.hardware.gralloc", "ranchu"),
            ("ro.hardware.vulkan", "ranchu"),
            ("ro.boot.hardware.vulkan", "ranchu"),
        ]);
    }
    for (k, v) in static_kv {
        lines.push(format!("$RP {k} '{v}'"));
    }

    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let sim_op = sim
        .get("operator_name")
        .and_then(|v| v.as_str())
        .unwrap_or(&phone.carrier);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let iso = phone.country.to_lowercase();
    let dev_serial = sim
        .get("serial")
        .and_then(|v| v.as_str())
        .unwrap_or("AH7788991122");
    let msisdn = sim
        .get("msisdn")
        .and_then(|v| v.as_str())
        .unwrap_or("819080566607");
    let digits_only: String = msisdn.chars().filter(|c| c.is_ascii_digit()).collect();

    lines.push("$RP --delete ro.boot.qemu.avd_name 2>/dev/null || true".to_string());
    lines.push("$RP --delete ro.kernel.qemu.avd_name 2>/dev/null || true".to_string());
    lines.push("$RP --delete ro.boot.qemu.gltransport.name 2>/dev/null || true".to_string());
    lines.push(format!("$RP persist.adb.wifi.guid 'adb-{dev_serial}-ah'"));
    lines.push(format!("$RP ro.serialno '{dev_serial}'"));
    lines.push(format!("$RP ro.boot.serialno '{dev_serial}'"));
    lines.push(format!("$RP persist.sys.locale '{}'", phone.locale));
    lines.push(format!("$RP persist.sys.timezone '{}'", phone.timezone));
    lines.push("$RP gsm.sim.state 'LOADED'".to_string());
    lines.push(format!("$RP gsm.sim.operator.alpha '{sim_op}'"));
    lines.push(format!("$RP gsm.operator.alpha '{sim_op}'"));
    lines.push(format!("$RP gsm.sim.operator.numeric '{mcc}{mnc}'"));
    lines.push(format!("$RP gsm.operator.numeric '{mcc}{mnc}'"));
    lines.push(format!("$RP gsm.sim.operator.iso-country '{iso}'"));
    lines.push(format!("$RP gsm.operator.iso-country '{iso}'"));
    let mut ah_gralloc_ready = false;
    let mut ah_touchd_ready = false;
    let mut prev_gralloc = String::new();
    if is_redroid {
        prev_gralloc = adb::adb_shell_timeout(serial, &["getprop", "ro.hardware.gralloc"], 5)
            .unwrap_or_default()
            .trim()
            .to_string();
        ah_gralloc_ready = sync_gralloc_ah_shim_if_needed(&adb_bin, serial);
        let _ = sync_gralloc_gbm_patch_if_needed(&adb_bin, serial);
        ah_touchd_ready = sync_ah_touchd_if_needed(&adb_bin, serial);
        let _ = sync_bt_hal_patch_if_needed(&adb_bin, serial);
    }
    if phone.arm_mode == "x86-only" {
        lines.push("$RP ro.enable.native.bridge.exec '0'".to_string());
    } else {
        lines.push("$RP ro.enable.native.bridge.exec '1'".to_string());
        if is_redroid && sync_berberis_translator_if_needed(&adb_bin, serial) {
            lines.push("$RP ro.berberis.version '0.2.3'".to_string());
            lines.push("$RP ro.ndk_translation.version '0.2.3'".to_string());
            lines.push("$RP --delete ro.berberis.flags 2>/dev/null || true".to_string());
        }
    }

    // On qemu-redroid, our custom Linux 6.6.63 kernel natively shifts CLOCK_BOOTTIME, CLOCK_MONOTONIC,
    // vDSO, sysinfo(2), /proc/uptime, and /proc/stat btime at timekeeping_init().
    // Sync Android-level boot metadata (ro.runtime.firstboot, boot_count, boot.reason.history) to the exact same virtual boot epoch!
    let up = phones::resolve_phone_uptime_profile(data_root, phone);
    let base_uptime_secs = up.boot_offset_sec;
    let boot_epoch = up.boot_epoch_sec;
    let boot_epoch_ms = boot_epoch.saturating_mul(1000);
    lines.push(format!(
        "$RP persist.sys.boot.reason.history 'reboot,ota,{boot_epoch}'"
    ));
    lines.push(format!("$RP ro.runtime.firstboot '{boot_epoch_ms}'"));
    if !is_redroid {
        lines.push(format!("settings put global boot_count '{}'", up.boot_count));
    }

    if !is_redroid {
        let cpu_part = match phone.preset.as_str() {
            "poco-f6" => "0xd80",
            "lab-d" => "0xd4e",
            _ => "0xd05",
        };
        lines.push("cat << 'EOF_CPU' > /data/local/tmp/fake_cpuinfo".to_string());
        for core in 0..8 {
            lines.push(format!("processor\t: {core}"));
            lines.push("BogoMIPS\t: 38.40".to_string());
            lines.push(
                "Features\t: fp asimd evtstrm aes pmull sha1 sha2 crc32 atomics fphp asimdhp cpuid asimdrdm lrcpc dcpop asimddp"
                    .to_string(),
            );
            lines.push("CPU implementer\t: 0x41".to_string());
            lines.push("CPU architecture: 8".to_string());
            lines.push("CPU variant\t: 0x0".to_string());
            lines.push(format!("CPU part\t: {cpu_part}"));
            lines.push("CPU revision\t: 1".to_string());
            lines.push(String::new());
        }
        lines.push("EOF_CPU".to_string());
        lines.push("chmod 444 /data/local/tmp/fake_cpuinfo".to_string());
        lines.push("umount /proc/cpuinfo 2>/dev/null || true".to_string());
        lines.push("mount -o bind /data/local/tmp/fake_cpuinfo /proc/cpuinfo 2>/dev/null || true".to_string());

        lines.push(
            "if [ -f /data/local/tmp/uptime_ticker.pid ]; then kill $(cat /data/local/tmp/uptime_ticker.pid) 2>/dev/null || true; fi"
                .to_string(),
        );
        let idle_pct = 83u64 + (base_uptime_secs % 9);
        let base_idle_secs = (up.mono_offset_sec * 4 * idle_pct) / 100;
        let c1 = (base_uptime_secs * 37) % 100;
        let c2 = (base_idle_secs * 53) % 100;
        lines.push(format!(
            "echo '{base_uptime_secs}.{c1:02} {base_idle_secs}.{c2:02}' > /data/local/tmp/fake_uptime"
        ));
        lines.push("chmod 644 /data/local/tmp/fake_uptime".to_string());
        lines.push("umount /proc/uptime 2>/dev/null || true".to_string());
        lines.push("mount -o bind /data/local/tmp/fake_uptime /proc/uptime 2>/dev/null || true".to_string());
        lines.push(format!(
            "nohup sh -c 'echo $$ > /data/local/tmp/uptime_ticker.pid; u={base_uptime_secs}; idl={base_idle_secs}; while true; do sleep 5; u=$((u+5)); idl=$((idl+17)); c1=$(( (u*37)%100 )); c2=$(( (idl*53)%100 )); printf \"%s.%02d %s.%02d\\n\" \"$u\" \"$c1\" \"$idl\" \"$c2\" > /data/local/tmp/fake_uptime; done' >/dev/null 2>&1 &"
        ));
    } else {
        // Restore /dev/input/event* nodes (excluding synthetic QEMU Virtio nodes so Android sees ONLY
        // authentic sec_touchscreen / fts_ts, gpio_keys & Keyboard K380), set real vendor Wi-Fi & BT
        // factory MAC BEFORE vendor.wifi_hal_legacy starts, bind virtual modem vport BEFORE RIL starts,
        // and grant Codec2 dma_heap access.
        let (wifi_mac, bt_mac, _, _) = phones::resolve_phone_wifi_macs(phone);
        lines.push(format!(
            "if ip link show wlan0 >/dev/null 2>&1; then ip link set wlan0 down 2>/dev/null || true; ip link set wlan0 address '{wifi_mac}' 2>/dev/null || true; ip link set wlan0 up 2>/dev/null || true; fi"
        ));
        lines.push(format!(
            "if [ -f /data/misc/apexdata/com.android.wifi/WifiConfigStore.xml ]; then sed -i 's|<string name=\"wifi_sta_factory_mac_address\">[^<]*</string>|<string name=\"wifi_sta_factory_mac_address\">{wifi_mac}</string>|g' /data/misc/apexdata/com.android.wifi/WifiConfigStore.xml 2>/dev/null || true; fi"
        ));
        lines.push(format!("$RP ro.boot.wifimacaddr '{wifi_mac}'"));
        lines.push(format!("$RP persist.vendor.wifi.mac '{wifi_mac}'"));
        lines.push(format!("$RP ro.boot.btmacaddr '{bt_mac}'"));
        lines.push(format!("$RP vendor.bt.rootcanal_mac_address '{bt_mac}'"));
        // Seed native Linux /sys/class/power_supply tmpfs BEFORE vendor.health-default starts
        // so Android IHealth HAL & Settings natively report Li-ion health, design capacity, and cycle_count (100-300).
        // Use umask 022 + explicit 0755/0644 perms because init exec runs with umask 077 while healthd runs as uid=1000 (system).
        let batt = phones::resolve_phone_battery_profile(data_root, phone);
        let init_cc = (batt.full_uah as u64 * 62) / 100;
        lines.push("umask 022".to_string());
        lines.push(
            "if ! grep -q ' /sys/class/power_supply tmpfs ' /proc/mounts 2>/dev/null; then mount -t tmpfs -o size=2M,mode=0755 tmpfs /sys/class/power_supply 2>/dev/null || true; fi"
                .to_string(),
        );
        lines.push("mkdir -p /sys/class/power_supply/battery /sys/class/power_supply/ac /sys/class/power_supply/usb 2>/dev/null || true".to_string());
        lines.push(format!(
            "CYC={}; [ -f /data/local/tmp/ah_battery_cycle ] && CYC=$(cat /data/local/tmp/ah_battery_cycle 2>/dev/null || echo {}); \
             echo Battery > /sys/class/power_supply/battery/type; \
             echo 1 > /sys/class/power_supply/battery/present; \
             echo Good > /sys/class/power_supply/battery/health; \
             echo Li-ion > /sys/class/power_supply/battery/technology; \
             echo 62 > /sys/class/power_supply/battery/capacity; \
             echo Discharging > /sys/class/power_supply/battery/status; \
             echo 4084000 > /sys/class/power_supply/battery/voltage_now; \
             echo 302 > /sys/class/power_supply/battery/temp; \
             echo -345000 > /sys/class/power_supply/battery/current_now; \
             echo -360000 > /sys/class/power_supply/battery/current_avg; \
             echo {} > /sys/class/power_supply/battery/charge_full_design; \
             echo {} > /sys/class/power_supply/battery/charge_full; \
             echo {init_cc} > /sys/class/power_supply/battery/charge_counter; \
             echo \"$CYC\" > /sys/class/power_supply/battery/cycle_count; \
             echo Mains > /sys/class/power_supply/ac/type; \
             echo 0 > /sys/class/power_supply/ac/online; \
             echo USB > /sys/class/power_supply/usb/type; \
             echo 0 > /sys/class/power_supply/usb/online; \
             chmod 0755 /sys/class/power_supply /sys/class/power_supply/battery /sys/class/power_supply/ac /sys/class/power_supply/usb 2>/dev/null || true; \
             chmod 0644 /sys/class/power_supply/battery/* /sys/class/power_supply/ac/* /sys/class/power_supply/usb/* 2>/dev/null || true",
            batt.cycle_count, batt.cycle_count, batt.design_uah, batt.full_uah
        ));
        // Isolate /system statfs to a realistic 2.4 GB read-only overlay (zero RAM cost, 100% file pass-through)
        // so Android 14 StorageManagerService (`statfs(/system) + statfs(/data)`) never double-counts /data!
        lines.push("if [ -f /system/lib64/libndk_translation.so ] && ! grep -q ' /system overlay ' /proc/mounts 2>/dev/null; then mkdir -p /mnt/ah_sysstat 2>/dev/null || true; mount -t tmpfs -o size=2400M tmpfs /mnt/ah_sysstat 2>/dev/null || true; mount -t overlay overlay -o ro,lowerdir=/mnt/ah_sysstat:/system /system 2>/dev/null || true; fi".to_string());
        lines.push("[ -x /vendor/bin/ah_setup_modem.sh ] && /vendor/bin/ah_setup_modem.sh".to_string());
        lines.push("setprop vendor.qemu.vport.modem /dev/ah_modem".to_string());
        lines.push("chmod 0666 /dev/dma_heap/system 2>/dev/null || true".to_string());
        lines.push("mkdir -p /dev/input".to_string());
        lines.push("for d in /sys/class/input/event*; do n=$(basename \"$d\"); nm=$(cat \"$d/device/name\" 2>/dev/null); case \"$nm\" in *QEMU*|*Virtio*|*Power\\ Button*) rm -f \"/dev/input/$n\" 2>/dev/null || true; continue ;; esac; dev=$(cat \"$d/dev\" 2>/dev/null); maj=${dev%:*}; min=${dev#*:}; [ -n \"$maj\" ] && [ ! -e \"/dev/input/$n\" ] && mknod \"/dev/input/$n\" c \"$maj\" \"$min\" && chmod 660 \"/dev/input/$n\"; done".to_string());
        // Pre-authorize the host PC's ADB public key & disable RSA prompt so adbd never locks out when ro.debuggable=0
        lines.push("$RP ro.adb.secure '0'".to_string());
        if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
            let pubkey_path = PathBuf::from(home).join(".android").join("adbkey.pub");
            if let Ok(pubkey) = std::fs::read_to_string(&pubkey_path) {
                let trimmed = pubkey.trim();
                if !trimmed.is_empty() && !trimmed.contains('\'') {
                    lines.push("mkdir -p /data/misc/adb && chmod 2750 /data/misc/adb && chown system:shell /data/misc/adb 2>/dev/null || true".to_string());
                    lines.push(format!(
                        "grep -qF '{trimmed}' /data/misc/adb/adb_keys 2>/dev/null || printf '%s\\n' '{trimmed}' >> /data/misc/adb/adb_keys"
                    ));
                    lines.push("chmod 0640 /data/misc/adb/adb_keys && chown system:shell /data/misc/adb/adb_keys 2>/dev/null || true".to_string());
                }
            }
        }
        // Unlock 60 FPS refresh (prevent gpu_config.sh from capping host mode to 30 FPS),
        // activate AndroidHub's VirGL YUV->RGBA gralloc0 shim (fixes TikTok Feed & RewardAd YV12 playback),
        // and silence noisy legacy gralloc logs.
        if ah_gralloc_ready {
            lines.push("$RP ro.hardware.gralloc 'ah'".to_string());
        }
        lines.push("$RP ro.boot.redroid_fps '60'".to_string());
        lines.push("$RP persist.log.tag.GRALLOC-GBM 'S'".to_string());
        lines.push(format!("$RP ro.product.marketname '{}'", p.display_name));
        lines.push(format!("$RP ro.product.system.marketname '{}'", p.display_name));
        lines.push(format!("$RP ro.product.vendor.marketname '{}'", p.display_name));
        // Keep ro.boot.qemu=1 & ro.kernel.qemu=1 during early boot so libcuttlefish-ril-2.so opens
        // /dev/ah_modem serial vport cleanly instead of looping on AF_VSOCK; ah_post_boot_root.sh
        // deletes these props right after RIL completes SIM registration!
        lines.push("$RP ro.boot.qemu '1'".to_string());
        lines.push("$RP ro.kernel.qemu '1'".to_string());
        lines.push("$RP --delete ro.kernel.android.qemud 2>/dev/null || true".to_string());
        lines.push("$RP --delete init.svc.goldfish-logcat 2>/dev/null || true".to_string());
        lines.push(format!("$RP ro.ah.identity_sig '{id_sig}'"));
    }
    if !is_redroid {
        lines.push(format!("settings put global device_name '{}' 2>/dev/null || true", p.display_name));
    }

    let local_script = data_root
        .join("phones")
        .join(&phone.id)
        .join("apply_identity.sh");
    if let Some(parent) = local_script.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let content = lines.join("\n") + "\n";
    std::fs::write(&local_script, &content).map_err(|e| e.to_string())?;

    if is_redroid {
        // Persist early-boot script, root post-boot script, and init rc inside /vendor so future boots
        // apply identity BEFORE zygote starts AND run full-root Wi-Fi/battery/debug-cloak from init!
        let local_rc = data_root.join("phones").join(&phone.id).join("ah_early_boot.rc");
        let _ = std::fs::write(&local_rc, build_early_boot_rc());
        let local_post = data_root.join("phones").join(&phone.id).join("ah_post_boot_root.sh");
        let post_content = build_redroid_post_boot_batch_script(data_root, phone, None, 0);
        let _ = std::fs::write(&local_post, &post_content);
        let _ = adb::adb_shell_timeout(
            serial,
            &["mount -o rw,remount /vendor 2>/dev/null || mount -o rw,remount / 2>/dev/null || true"],
            6,
        );
        let mut push_early = adb::hidden_command(&adb_bin);
        push_early.args([
            "-s",
            serial,
            "push",
            &local_script.to_string_lossy(),
            "/vendor/bin/ah_early_boot.sh",
        ]);
        adb::run_command_with_timeout(&mut push_early, 15)?;

        let mut push_post = adb::hidden_command(&adb_bin);
        push_post.args([
            "-s",
            serial,
            "push",
            &local_post.to_string_lossy(),
            "/vendor/bin/ah_post_boot_root.sh",
        ]);
        let _ = adb::run_command_with_timeout(&mut push_post, 15);

        let mut push_rc = adb::hidden_command(&adb_bin);
        push_rc.args([
            "-s",
            serial,
            "push",
            &local_rc.to_string_lossy(),
            "/vendor/etc/init/ah_early_boot.rc",
        ]);
        let _ = adb::run_command_with_timeout(&mut push_rc, 10);

        adb::adb_shell_timeout(
            serial,
            &[
                "chmod 0755 /vendor/bin/ah_early_boot.sh /vendor/bin/ah_post_boot_root.sh && chmod 0644 /vendor/etc/init/ah_early_boot.rc && chown root:root /vendor/bin/ah_early_boot.sh /vendor/bin/ah_post_boot_root.sh /vendor/etc/init/ah_early_boot.rc && sh /vendor/bin/ah_early_boot.sh && sync",
            ],
            20,
        )?;
        if ah_touchd_ready {
            let _ = adb::adb_shell_timeout(
                serial,
                &[
                    "pidof ah-touchd >/dev/null 2>&1 || nohup /vendor/bin/ah-touchd </dev/null >/data/local/tmp/ah_touchd.log 2>&1 &",
                ],
                6,
            );
        }
    } else {
        let mut push_sh = adb::hidden_command(&adb_bin);
        push_sh.args([
            "-s",
            serial,
            "push",
            &local_script.to_string_lossy(),
            "/data/local/tmp/apply_identity.sh",
        ]);
        adb::run_command_with_timeout(&mut push_sh, 15)?;
        adb::adb_shell_timeout(serial, &["sh", "/data/local/tmp/apply_identity.sh"], 20)?;
    }

    if !digits_only.is_empty() && serial.starts_with("emulator-") {
        let mut phone_cmd = adb::hidden_command(&adb_bin);
        phone_cmd.args(["-s", serial, "emu", "phonenumber", &digits_only]);
        let _ = adb::run_command_with_timeout(&mut phone_cmd, 8);
    }

    // Critical first-boot fix: when ro.hardware.gralloc switches live from `gbm` -> `ah`,
    // vendor.gralloc-2-0, vendor.hwcomposer-2-1, surfaceflinger, and zygote MUST restart together
    // in dependency order so allocator & apps share identical gralloc0 handle ABI (zero black-screen hang!).
    if is_redroid && ah_gralloc_ready && prev_gralloc != "ah" {
        adb::adb_shell_timeout(
            serial,
            &[
                "stop zygote; stop zygote_secondary; stop surfaceflinger; stop vendor.hwcomposer-2-1; stop vendor.gralloc-2-0; sleep 0.6; start vendor.gralloc-2-0; sleep 0.6; start vendor.hwcomposer-2-1; sleep 0.6; start surfaceflinger; sleep 0.6; start zygote; start zygote_secondary",
            ],
            20,
        )?;
    } else {
        // Soft-restart zygote once so Build.MODEL / Build.BRAND / Build.MANUFACTURER propagate to Java apps
        adb::adb_shell_timeout(serial, &["setprop", "ctl.restart", "zygote"], 10)?;
    }
    Ok(true)
}

fn reapply_post_zygote_sim_props(data_root: &Path, serial: &str, phone: &phones::PhoneProfile) {
    let Ok(adb_bin) = adb::find_adb() else {
        return;
    };
    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let sim_op = sim
        .get("operator_name")
        .and_then(|v| v.as_str())
        .unwrap_or(&phone.carrier);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let iso = phone.country.to_lowercase();
    let p = get_preset_props(&phone.preset);
    let up = phones::resolve_phone_uptime_profile(data_root, phone);
    let boot_epoch_ms = up.boot_epoch_sec.saturating_mul(1000);
    let avd_stabilizer = if phone.runtime == "avd" {
        format!(
            "nohup sh -c 'RP=/data/local/tmp/resetprop; for i in 1 2 3 4 5 6; do sleep 4; \
             $RP -n gsm.sim.state READY; \
             $RP -n gsm.sim.operator.alpha \"{sim_op}\"; $RP -n gsm.operator.alpha \"{sim_op}\"; \
             $RP -n gsm.sim.operator.numeric \"{mcc}{mnc}\"; $RP -n gsm.operator.numeric \"{mcc}{mnc}\"; \
             $RP -n gsm.sim.operator.iso-country \"{iso}\"; $RP -n gsm.operator.iso-country \"{iso}\"; \
             $RP -n persist.radio.nitz_lons_0 \"{sim_op}\"; $RP -n persist.radio.nitz_plmn_0 \"{mcc}{mnc}\"; \
             settings put global device_name \"{}\"; settings put secure bluetooth_name \"{}\"; \
             done' >/dev/null 2>&1 &\n",
            p.display_name, p.display_name
        )
    } else {
        String::new()
    };
    let script = format!(
        "#!/system/bin/sh\n\
         RP=/vendor/bin/resetprop; [ -x \"$RP\" ] || RP=/data/local/tmp/resetprop\n\
         $RP -n gsm.sim.state 'LOADED'\n\
         $RP -n gsm.version.baseband '{}'\n\
         $RP -n gsm.version.ril-impl '{}'\n\
         $RP -n gsm.sim.operator.alpha '{sim_op}'\n\
         $RP -n gsm.operator.alpha '{sim_op}'\n\
         $RP -n gsm.sim.operator.numeric '{mcc}{mnc}'\n\
         $RP -n gsm.operator.numeric '{mcc}{mnc}'\n\
         $RP -n gsm.sim.operator.iso-country '{iso}'\n\
         $RP -n gsm.operator.iso-country '{iso}'\n\
         $RP -n persist.radio.nitz_lons_0 '{sim_op}'\n\
         $RP -n persist.radio.nitz_plmn_0 '{mcc}{mnc}'\n\
         $RP ro.product.marketname '{}'\n\
         $RP ro.product.system.marketname '{}'\n\
         $RP ro.product.vendor.marketname '{}'\n\
         settings put global device_name '{}' 2>/dev/null || true\n\
         settings put secure bluetooth_name '{}' 2>/dev/null || true\n\
         $RP ro.runtime.firstboot '{boot_epoch_ms}'\n\
         $RP -n persist.sys.boot.reason.history 'reboot,ota,{}'\n\
         settings put global boot_count '{}' 2>/dev/null || true\n\
         $RP --delete ro.kernel.qemu 2>/dev/null || true\n\
         $RP --delete ro.boot.qemu 2>/dev/null || true\n\
         $RP --delete ro.kernel.android.qemud 2>/dev/null || true\n\
         $RP --delete ro.boot.qemu.avd_name 2>/dev/null || true\n\
         $RP --delete ro.boot.qemu.gltransport.name 2>/dev/null || true\n\
         $RP --delete init.svc.goldfish-logcat 2>/dev/null || true\n\
         {avd_stabilizer}",
        p.baseband,
        p.ril_impl,
        p.display_name,
        p.display_name,
        p.display_name,
        p.display_name,
        p.display_name,
        up.boot_epoch_sec,
        up.boot_count
    );
    let local_sim = data_root.join("phones").join(&phone.id).join("apply_sim.sh");
    if let Some(parent) = local_sim.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&local_sim, script).is_ok() {
        let mut push_sim = adb::hidden_command(&adb_bin);
        push_sim.args([
            "-s",
            serial,
            "push",
            &local_sim.to_string_lossy(),
            "/data/local/tmp/apply_sim.sh",
        ]);
        let _ = adb::run_command_with_timeout(&mut push_sim, 10);
        let _ = adb::adb_shell_timeout(serial, &["sh", "/data/local/tmp/apply_sim.sh"], 15);
    }
}

/// Generates an on-device battery simulation daemon:
/// - Starts at `initial_level` (random 15%-95%).
/// - Discharges naturally until <= 15%, then plugs in charger (`ac/online=1`, `Charging`).
/// - Charges naturally until >= 95%, then unplugs (`ac/online=0`, `Discharging`), increments `cycle_count`, and repeats.
/// - On `qemu-redroid` (`native_sysfs = true`), drives `/sys/class/power_supply/battery/*` directly so Android's
///   native `IHealth` HAL & `dumpsys battery` expose real `cycle_count` (100-300), `Li-ion`, `Good`, design/aged
///   capacity, and voltage/current WITHOUT the `dumpsys battery set` (`UPDATES STOPPED`) hack.
pub fn build_battery_daemon_script(initial_level: u8) -> String {
    let default_batt = phones::BatteryProfile {
        cycle_count: 185,
        design_uah: 4_500_000,
        full_uah: 4_347_000,
    };
    build_battery_daemon_script_ex(initial_level, default_batt, false)
}

pub fn build_battery_daemon_script_ex(
    initial_level: u8,
    battery: phones::BatteryProfile,
    native_sysfs: bool,
) -> String {
    let (init_block, lvl_expr, chg_expr) = if initial_level == 0 {
        (
            "R0=$(od -An -N2 -tu2 /dev/urandom 2>/dev/null | tr -d ' \\n')\n\
             INIT_LVL=$((15 + (${R0:-42} % 81)))\n\
             INIT_CHG=0; [ \"$INIT_LVL\" -le 15 ] && INIT_CHG=1\n",
            "$INIT_LVL".to_string(),
            "$INIT_CHG".to_string(),
        )
    } else {
        let lvl = initial_level.clamp(15, 95);
        let chg = if lvl <= 15 { 1 } else { 0 };
        ("", lvl.to_string(), chg.to_string())
    };
    let design_uah = battery.design_uah;
    let full_uah = battery.full_uah;
    let init_cycle = battery.cycle_count.clamp(100, 500);

    if native_sysfs {
        return format!(
            "#!/system/bin/sh\n\
             umask 022\n\
             PIDFILE=/data/local/tmp/ah_battery_sim.pid\n\
             CYCFILE=/data/local/tmp/ah_battery_cycle\n\
             if [ -f \"$PIDFILE\" ]; then\n\
               OLD=$(cat \"$PIDFILE\" 2>/dev/null)\n\
               [ -n \"$OLD\" ] && kill \"$OLD\" 2>/dev/null || true\n\
             fi\n\
             {init_block}\
             NEED_HEALTH_RESTART=0\n\
             if ! grep -q ' /sys/class/power_supply tmpfs ' /proc/mounts 2>/dev/null; then\n\
               mount -t tmpfs -o size=2M,mode=0755 tmpfs /sys/class/power_supply 2>/dev/null || true\n\
               NEED_HEALTH_RESTART=1\n\
             fi\n\
             mkdir -p /sys/class/power_supply/battery /sys/class/power_supply/ac /sys/class/power_supply/usb 2>/dev/null || true\n\
             CYC={init_cycle}\n\
             if [ -f \"$CYCFILE\" ]; then\n\
               SAVED=$(cat \"$CYCFILE\" 2>/dev/null)\n\
               [ -n \"$SAVED\" ] && [ \"$SAVED\" -ge 100 ] 2>/dev/null && CYC=$SAVED\n\
             else\n\
               echo \"$CYC\" > \"$CYCFILE\" 2>/dev/null || true\n\
             fi\n\
             write_sysfs_batt() {{\n\
               L=$1; CHG=$2; CC=$3\n\
               B=/sys/class/power_supply/battery\n\
               if [ \"$CHG\" -eq 1 ]; then\n\
                 ST_STR=Charging; AC_ON=1; MV=$((3760 + L * 7)); TMP=$((335 + (L % 35))); CUR=$((1580000 + (L * 2300))); CAVG=$((1640000 + (L * 1900)))\n\
               else\n\
                 ST_STR=Discharging; AC_ON=0; MV=$((3650 + L * 7)); TMP=$((285 + (L % 40))); CUR=$((-310000 - (L * 1200))); CAVG=$((-335000 - (L * 900)))\n\
               fi\n\
               UV=$((MV * 1000))\n\
               CH_CNT=$((({full_uah} / 100) * L))\n\
               echo Battery > \"$B/type\"\n\
               echo 1 > \"$B/present\"\n\
               echo Good > \"$B/health\"\n\
               echo Li-ion > \"$B/technology\"\n\
               echo \"$L\" > \"$B/capacity\"\n\
               echo \"$ST_STR\" > \"$B/status\"\n\
               echo \"$UV\" > \"$B/voltage_now\"\n\
               echo \"$TMP\" > \"$B/temp\"\n\
               echo \"$CUR\" > \"$B/current_now\"\n\
               echo \"$CAVG\" > \"$B/current_avg\"\n\
               echo {design_uah} > \"$B/charge_full_design\"\n\
               echo {full_uah} > \"$B/charge_full\"\n\
               echo \"$CH_CNT\" > \"$B/charge_counter\"\n\
               echo \"$CC\" > \"$B/cycle_count\"\n\
               echo Mains > /sys/class/power_supply/ac/type\n\
               echo \"$AC_ON\" > /sys/class/power_supply/ac/online\n\
               echo USB > /sys/class/power_supply/usb/type\n\
               echo 0 > /sys/class/power_supply/usb/online\n\
               chmod 0755 /sys/class/power_supply /sys/class/power_supply/battery /sys/class/power_supply/ac /sys/class/power_supply/usb 2>/dev/null || true\n\
               chmod 0644 /sys/class/power_supply/battery/* /sys/class/power_supply/ac/* /sys/class/power_supply/usb/* 2>/dev/null || true\n\
             }}\n\
             write_sysfs_batt \"{lvl_expr}\" \"{chg_expr}\" \"$CYC\"\n\
             dumpsys battery reset >/dev/null 2>&1 || true\n\
             if [ \"$NEED_HEALTH_RESTART\" -eq 1 ] || ! dumpsys battery 2>/dev/null | grep -q 'technology: Li-ion'; then\n\
               setprop ctl.restart vendor.health-default 2>/dev/null || true\n\
             fi\n\
             nohup sh -c '\n\
               umask 022\n\
               echo $$ > /data/local/tmp/ah_battery_sim.pid\n\
               LVL=$1; CHG=$2; CYC=$3\n\
               rand_num() {{ R=$(od -An -N2 -tu2 /dev/urandom 2>/dev/null | tr -d \" \\n\"); echo \"${{R:-50}}\"; }}\n\
               while true; do\n\
                 R=$(rand_num)\n\
                 if [ \"$CHG\" -eq 0 ]; then\n\
                   WAIT=$((140 + (R % 91)))\n\
                   sleep \"$WAIT\"\n\
                   LVL=$((LVL - 1))\n\
                   if [ \"$LVL\" -le 15 ]; then\n\
                     LVL=15\n\
                     CHG=1\n\
                   fi\n\
                 else\n\
                   WAIT=$((40 + (R % 26)))\n\
                   sleep \"$WAIT\"\n\
                   LVL=$((LVL + 1))\n\
                   if [ \"$LVL\" -ge 95 ]; then\n\
                     LVL=95\n\
                     CHG=0\n\
                     CYC=$((CYC + 1))\n\
                     echo \"$CYC\" > /data/local/tmp/ah_battery_cycle 2>/dev/null || true\n\
                   fi\n\
                 fi\n\
                 B=/sys/class/power_supply/battery\n\
                 if [ \"$CHG\" -eq 1 ]; then\n\
                   ST_STR=Charging; AC_ON=1; MV=$((3760 + LVL * 7)); TMP=$((335 + (LVL % 35))); CUR=$((1580000 + (LVL * 2300))); CAVG=$((1640000 + (LVL * 1900)))\n\
                 else\n\
                   ST_STR=Discharging; AC_ON=0; MV=$((3650 + LVL * 7)); TMP=$((285 + (LVL % 40))); CUR=$((-310000 - (LVL * 1200))); CAVG=$((-335000 - (LVL * 900)))\n\
                 fi\n\
                 UV=$((MV * 1000))\n\
                 CH_CNT=$((({full_uah} / 100) * LVL))\n\
                 echo \"$LVL\" > \"$B/capacity\"\n\
                 echo \"$ST_STR\" > \"$B/status\"\n\
                 echo \"$UV\" > \"$B/voltage_now\"\n\
                 echo \"$TMP\" > \"$B/temp\"\n\
                 echo \"$CUR\" > \"$B/current_now\"\n\
                 echo \"$CAVG\" > \"$B/current_avg\"\n\
                 echo \"$CH_CNT\" > \"$B/charge_counter\"\n\
                 echo \"$CYC\" > \"$B/cycle_count\"\n\
                 echo \"$AC_ON\" > /sys/class/power_supply/ac/online\n\
               done\n\
             ' ah_batt \"{lvl_expr}\" \"{chg_expr}\" \"$CYC\" </dev/null >/dev/null 2>&1 &\n"
        );
    }

    format!(
        "#!/system/bin/sh\n\
         PIDFILE=/data/local/tmp/ah_battery_sim.pid\n\
         if [ -f \"$PIDFILE\" ]; then\n\
           OLD=$(cat \"$PIDFILE\" 2>/dev/null)\n\
           [ -n \"$OLD\" ] && kill \"$OLD\" 2>/dev/null || true\n\
         fi\n\
         {init_block}\
         apply_batt() {{\n\
           L=$1; CHG=$2\n\
           if [ \"$CHG\" -eq 1 ]; then\n\
             ST=2; AC=1; MV=$((3760 + L * 7)); TMP=$((345 + (L % 40)))\n\
           else\n\
             ST=3; AC=0; MV=$((3650 + L * 7)); TMP=$((285 + (L % 45)))\n\
           fi\n\
           dumpsys battery set level \"$L\" >/dev/null 2>&1\n\
           dumpsys battery set voltage \"$MV\" >/dev/null 2>&1\n\
           dumpsys battery set temp \"$TMP\" >/dev/null 2>&1\n\
           dumpsys battery set health 2 >/dev/null 2>&1\n\
           dumpsys battery set status \"$ST\" >/dev/null 2>&1\n\
           dumpsys battery set usb 0 >/dev/null 2>&1\n\
           dumpsys battery set wireless 0 >/dev/null 2>&1\n\
           dumpsys battery set ac \"$AC\" >/dev/null 2>&1\n\
           dumpsys battery set present 1 >/dev/null 2>&1\n\
         }}\n\
         for _i in 1 2 3 4 5 6 7 8; do\n\
           apply_batt \"{lvl_expr}\" \"{chg_expr}\"\n\
           dumpsys battery 2>/dev/null | grep -q \"level: {lvl_expr}\" && break\n\
           sleep 1\n\
         done\n\
         nohup sh -c '\n\
           echo $$ > /data/local/tmp/ah_battery_sim.pid\n\
           LVL=$1\n\
           CHG=$2\n\
           rand_num() {{ R=$(od -An -N2 -tu2 /dev/urandom 2>/dev/null | tr -d \" \\n\"); echo \"${{R:-50}}\"; }}\n\
           while true; do\n\
             R=$(rand_num)\n\
             if [ \"$CHG\" -eq 0 ]; then\n\
               WAIT=$((140 + (R % 91)))\n\
               sleep \"$WAIT\"\n\
               LVL=$((LVL - 1))\n\
               if [ \"$LVL\" -le 15 ]; then\n\
                 LVL=15\n\
                 CHG=1\n\
               fi\n\
             else\n\
               WAIT=$((40 + (R % 26)))\n\
               sleep \"$WAIT\"\n\
               LVL=$((LVL + 1))\n\
               if [ \"$LVL\" -ge 95 ]; then\n\
                 LVL=95\n\
                 CHG=0\n\
               fi\n\
             fi\n\
             if [ \"$CHG\" -eq 1 ]; then\n\
               ST=2; AC=1; MV=$((3760 + LVL * 7)); TMP=$((345 + (LVL % 40)))\n\
             else\n\
               ST=3; AC=0; MV=$((3650 + LVL * 7)); TMP=$((285 + (LVL % 45)))\n\
             fi\n\
             dumpsys battery set present 1 >/dev/null 2>&1\n\
             dumpsys battery set health 2 >/dev/null 2>&1\n\
             dumpsys battery set ac \"$AC\" >/dev/null 2>&1\n\
             dumpsys battery set status \"$ST\" >/dev/null 2>&1\n\
             dumpsys battery set level \"$LVL\" >/dev/null 2>&1\n\
             dumpsys battery set voltage \"$MV\" >/dev/null 2>&1\n\
             dumpsys battery set temp \"$TMP\" >/dev/null 2>&1\n\
           done\n\
         ' ah_batt \"{lvl_expr}\" \"{chg_expr}\" </dev/null >/dev/null 2>&1 &\n"
    )
}

/// Generates a real 5 GHz Wi-Fi 5 (802.11ac VHT 80 MHz, Channel 36 / 5180 MHz) virtual AP
/// (`hostapd` on `wlan1` with real router OUI BSSID + `dnsmasq` DHCP + `iptables` NAT to `eth0`,
/// with automatic 2.4 GHz fallback if `regulatory.db` is unavailable) and connects Android's real
/// `WifiManager` on `wlan0` (`mac80211_hwsim`) using the phone's authentic vendor hardware MAC (`-r none`).
pub fn build_redroid_wifi_script(phone: &phones::PhoneProfile) -> String {
    let (wifi_mac, _bt_mac, bssid, ssid) = phones::resolve_phone_wifi_macs(phone);
    let reg_cc = match phone.country.trim().to_uppercase().as_str() {
        "UK" => "GB",
        "JP" => "JP",
        "VN" => "VN",
        "US" => "US",
        "KR" => "KR",
        "SG" => "SG",
        "GB" => "GB",
        "DE" => "DE",
        "FR" => "FR",
        "TH" => "TH",
        "ID" => "ID",
        "AU" => "AU",
        "CA" => "CA",
        _ => "US",
    };
    let tag: String = phone
        .id
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(4)
        .collect::<String>()
        .to_uppercase();
    let tag = if tag.len() == 4 { tag } else { "A4F2".to_string() };
    let pass = format!("AhWiFi{tag}2026");

    format!(
        "#!/system/bin/sh\n\
         [ -x /vendor/bin/hw/hostapd ] || exit 0\n\
         ip link show wlan1 >/dev/null 2>&1 || exit 0\n\
         # Set country regulatory domain so kernel mac80211_hwsim enables 5 GHz UNII-1 (5180 MHz / 80 MHz VHT)\n\
         iw reg set {reg_cc} 2>/dev/null || true\n\
         # Ensure wlan0 carries its real vendor OUI factory MAC (never placeholder 02:00:00:00:00:00)\n\
         CUR_MAC=$(cat /sys/class/net/wlan0/address 2>/dev/null | tr 'A-Z' 'a-z')\n\
         if [ \"$CUR_MAC\" != '{wifi_mac}' ]; then\n\
           cmd wifi set-wifi-enabled disabled >/dev/null 2>&1 || true\n\
           sleep 1\n\
           ip link set wlan0 down 2>/dev/null || true\n\
           ip link set wlan0 address {wifi_mac} 2>/dev/null || true\n\
           ip link set wlan0 up 2>/dev/null || true\n\
           setprop ctl.restart vendor.wifi_hal_legacy 2>/dev/null || true\n\
           sleep 1\n\
         fi\n\
         killall hostapd 2>/dev/null || true\n\
         if [ -f /data/local/tmp/ah_dnsmasq.pid ]; then kill $(cat /data/local/tmp/ah_dnsmasq.pid) 2>/dev/null || true; fi\n\
         killall dnsmasq 2>/dev/null || true\n\
         cat > /data/local/tmp/ah_hostapd.conf << 'EOF_HAPD'\n\
interface=wlan1\n\
driver=nl80211\n\
country_code={reg_cc}\n\
ieee80211d=1\n\
bssid={bssid}\n\
ssid={ssid}\n\
hw_mode=a\n\
channel=36\n\
ieee80211n=1\n\
ht_capab=[HT40+][SHORT-GI-20][SHORT-GI-40]\n\
ieee80211ac=1\n\
vht_oper_chwidth=1\n\
vht_oper_centr_freq_seg0_idx=42\n\
vht_capab=[SHORT-GI-80]\n\
wmm_enabled=1\n\
auth_algs=1\n\
wpa=2\n\
wpa_passphrase={pass}\n\
wpa_key_mgmt=WPA-PSK\n\
rsn_pairwise=CCMP\n\
EOF_HAPD\n\
         ip link set wlan1 down 2>/dev/null || true\n\
         ip link set wlan1 address {bssid} 2>/dev/null || true\n\
         ip link set wlan1 up 2>/dev/null || true\n\
         ip addr replace 192.168.1.1/24 dev wlan1 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv4/ip_forward 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv4/conf/all/arp_ignore 2>/dev/null || true\n\
         echo 2 > /proc/sys/net/ipv4/conf/all/arp_announce 2>/dev/null || true\n\
         echo 0 > /proc/sys/net/ipv4/conf/all/rp_filter 2>/dev/null || true\n\
         echo 0 > /proc/sys/net/ipv4/conf/wlan0/rp_filter 2>/dev/null || true\n\
         echo 0 > /proc/sys/net/ipv4/conf/wlan1/rp_filter 2>/dev/null || true\n\
         /vendor/bin/hw/hostapd -B /data/local/tmp/ah_hostapd.conf >/data/local/tmp/ah_hostapd.log 2>&1 || true\n\
         sleep 1\n\
         # Automatic 2.4 GHz fallback only if running an older initrd without regulatory.db\n\
         if ! iw dev wlan1 info 2>/dev/null | grep -q 'type AP'; then\n\
           killall hostapd 2>/dev/null || true\n\
           cat > /data/local/tmp/ah_hostapd.conf << 'EOF_HAPD_2G'\n\
interface=wlan1\n\
driver=nl80211\n\
bssid={bssid}\n\
ssid={ssid}\n\
hw_mode=g\n\
channel=4\n\
ieee80211n=1\n\
wmm_enabled=1\n\
auth_algs=1\n\
wpa=2\n\
wpa_passphrase={pass}\n\
wpa_key_mgmt=WPA-PSK\n\
rsn_pairwise=CCMP\n\
EOF_HAPD_2G\n\
           /vendor/bin/hw/hostapd -B /data/local/tmp/ah_hostapd.conf >/data/local/tmp/ah_hostapd.log 2>&1 || true\n\
           sleep 1\n\
         fi\n\
         ip addr replace 192.168.1.1/24 dev wlan1 2>/dev/null || true\n\
         # Feed an open sleeping stdin pipe + --port=0 so AOSP dnsmasq never busy-loops at 100% CPU on /dev/null EOF,\n\
         # and hand out QEMU SLIRP local host DNS (10.0.2.3, <1ms RTT) so TikTok videos & ads resolve instantaneously.\n\
         nohup sh -c '(while true; do sleep 3600; done) | /system/bin/dnsmasq --port=0 --no-daemon --interface=wlan1 --bind-interfaces --listen-address=192.168.1.1 --dhcp-range=192.168.1.15,192.168.1.60,255.255.255.0,12h --dhcp-option=3,192.168.1.1 --dhcp-option=6,10.0.2.3,1.1.1.1 --dhcp-leasefile=/data/local/tmp/ah_dhcp.leases --pid-file=/data/local/tmp/ah_dnsmasq.pid' </dev/null >/dev/null 2>&1 &\n\
         iptables -t nat -C POSTROUTING -s 192.168.1.0/24 -o eth0 -j MASQUERADE 2>/dev/null || iptables -t nat -A POSTROUTING -s 192.168.1.0/24 -o eth0 -j MASQUERADE 2>/dev/null || true\n\
         iptables -C FORWARD -i wlan1 -o eth0 -j ACCEPT 2>/dev/null || iptables -A FORWARD -i wlan1 -o eth0 -j ACCEPT 2>/dev/null || true\n\
         iptables -C FORWARD -i eth0 -o wlan1 -m state --state RELATED,ESTABLISHED -j ACCEPT 2>/dev/null || iptables -A FORWARD -i eth0 -o wlan1 -m state --state RELATED,ESTABLISHED -j ACCEPT 2>/dev/null || true\n\
         ip rule add pref 500 to 10.0.2.0/24 lookup main 2>/dev/null || true\n\
         ip rule add pref 600 to 192.168.1.0/24 lookup main 2>/dev/null || true\n\
         ip rule add pref 25000 lookup main 2>/dev/null || true\n\
         settings put global wifi_connected_mac_randomization_enabled 0 2>/dev/null || true\n\
         cmd wifi set-wifi-enabled enabled >/dev/null 2>&1 || true\n\
         cmd wifi force-country-code enabled {reg_cc} >/dev/null 2>&1 || true\n\
         sleep 1\n\
         # Clear stale saved networks that used old SSIDs or randomized MACs so WifiInfo exposes our real vendor MAC\n\
         for nid in $(cmd wifi list-networks 2>/dev/null | awk 'NR>1 && $1 ~ /^[0-9]+$/ {{print $1}}'); do\n\
           cmd wifi forget-network \"$nid\" >/dev/null 2>&1 || true\n\
         done\n\
         cmd wifi connect-network '{ssid}' wpa2 '{pass}' -r none >/dev/null 2>&1 || true\n\
         cmd wifi start-scan >/dev/null 2>&1 || true\n"
    )
}

/// Expected MD5 hashes of our open-source VirGL Gralloc0 shim (`runtime/gralloc-shim/gralloc_ah.c`),
/// which wraps stock `/vendor/lib{64,}/hw/gralloc.cros.so` to:
/// 1. Fix upstream Linux `virtio-gpu` ioctl 0x45 leaving `strides[0] = 1` in `GET_BUFFER_INFO`.
/// 2. Back `HAL_PIXEL_FORMAT_YV12` (`0x32315659`), `YCbCr_420_888` (`0x23`), and `NV21` (`0x11`)
///    with a shared `memfd` YUV planar buffer + SSE2 BT.601 conversion into a hardware VirGL
///    `RGBA_8888` BO on `unlock()`, avoiding Mesa 24.0.8 virgl multi-plane YUV context faults
///    and unlocking 60 FPS full-color TikTok Feed & RewardAd playback.
pub const GRALLOC_AH_64_MD5: &str = "2867daab3a26834e67977acdd2392b7f";
pub const GRALLOC_AH_32_MD5: &str = "3dc32f9b826de32604e61f6e0e052c07";

/// Expected MD5 hashes of Redroid 14's `/vendor/bin/hw/android.hardware.bluetooth@1.1-service.sim`
/// (stock vs 6-byte patched). Fixes two upstream Redroid 14 / AOSP 14 bugs in RootCanal HIDL 1.1:
/// 1. `Address` struct +0x10 ABI skew between `bluetooth_hci.cc` and `librootcanal` (caused
///    `Invalid address` SIGABRT even on the default MAC and wrote BD_ADDR at +0x20 instead of +0x10).
/// 2. Clang CFI abort in `__cfi_check_fail` when `LinkLayerController::Reset` calls Rust
///    `link_manager_destroy` across C++/Rust FFI.
/// With this 6-byte fix, native Android Bluetooth turns ON at 0% CPU and exposes the exact
/// `vendor.bt.rootcanal_mac_address` in `Settings -> About phone -> Bluetooth address`.
pub const BT_HAL_STOCK_MD5: &str = "9fd7f87ebfcf6c65b37551d2ec1cb4ee";
pub const BT_HAL_PATCHED_MD5: &str = "12896a95320dc5be5022754e72785494";

/// Applies the 6 verified byte fixes to stock Redroid 14 `android.hardware.bluetooth@1.1-service.sim`.
pub fn patch_redroid_bt_hal_bytes(buf: &mut [u8]) -> Result<(), String> {
    const P1: usize = 0xeaa4d - 0x1000;
    const P2: usize = 0xeaa9c - 0x1000;
    const P3: usize = 0xeaaa4 - 0x1000;
    const P4: usize = 0xeaaa8 - 0x1000;
    const P5: usize = 0xeaaaf - 0x1000;
    const P6: usize = 0xe8400 - 0x1000;
    if buf.len() < P5 + 3 {
        return Err("Bluetooth HAL binary too small".into());
    }
    if buf[P1..P1 + 8] != [0x80, 0xbc, 0x24, 0xc0, 0x00, 0x00, 0x00, 0x00]
        || buf[P2..P2 + 8] != [0x0f, 0xb7, 0x84, 0x24, 0xbc, 0x00, 0x00, 0x00]
        || buf[P3..P3 + 4] != [0x66, 0x89, 0x43, 0x24]
        || buf[P4..P4 + 7] != [0x8b, 0x84, 0x24, 0xb8, 0x00, 0x00, 0x00]
        || buf[P5..P5 + 3] != [0x89, 0x43, 0x20]
        || buf[P6..P6 + 4] != [0x50, 0x48, 0x85, 0xff]
    {
        return Err("Bluetooth HAL instruction signature mismatch".into());
    }
    buf[P1 + 3] = 0xb0;
    buf[P2 + 4] = 0xac;
    buf[P3 + 3] = 0x14;
    buf[P4 + 3] = 0xa8;
    buf[P5 + 2] = 0x10;
    buf[P6] = 0xc3;
    Ok(())
}

/// Locates staged patched `android.hardware.bluetooth@1.1-service.sim` under `<vm-pack>/berberis/vendor/bin/hw/`.
pub fn bt_hal_patch_path(vm_pack_dir: &Path) -> PathBuf {
    vm_pack_dir
        .join("berberis")
        .join("vendor")
        .join("bin")
        .join("hw")
        .join("android.hardware.bluetooth@1.1-service.sim")
}

/// Idempotently deploys the 6-byte patched `/vendor/bin/hw/android.hardware.bluetooth@1.1-service.sim`
/// via atomic rename (patching directly from the guest's stock binary on the fly if not yet cached).
#[allow(clippy::ptr_arg)]
fn sync_bt_hal_patch_if_needed(adb_bin: &PathBuf, serial: &str) -> bool {
    let remote = "/vendor/bin/hw/android.hardware.bluetooth@1.1-service.sim";
    let check_cmd = format!("md5sum {remote} 2>/dev/null | grep -q '{BT_HAL_PATCHED_MD5}' && echo OK");
    if adb::adb_shell_timeout(serial, &[&check_cmd], 8)
        .unwrap_or_default()
        .trim()
        == "OK"
    {
        return true;
    }

    let pack_dir = PathBuf::from(crate::qemu_runner::inspect_vm_environment().vm_pack_dir);
    let staged = bt_hal_patch_path(&pack_dir);
    let local_to_push = if staged.exists() {
        staged.clone()
    } else {
        // Pull stock binary from guest, verify signature & patch 6 bytes in memory, then cache
        let tmp_bin = std::env::temp_dir().join(format!("ah_bt_hal_{}.elf", uuid::Uuid::new_v4().simple()));
        let mut pull = adb::hidden_command(adb_bin);
        pull.args(["-s", serial, "pull", remote, &tmp_bin.to_string_lossy()]);
        if adb::run_command_with_timeout(&mut pull, 20).is_err() {
            let _ = std::fs::remove_file(&tmp_bin);
            return false;
        }
        let Ok(mut bytes) = std::fs::read(&tmp_bin) else {
            let _ = std::fs::remove_file(&tmp_bin);
            return false;
        };
        let _ = std::fs::remove_file(&tmp_bin);
        if patch_redroid_bt_hal_bytes(&mut bytes).is_err() {
            return false;
        }
        if let Some(parent) = staged.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&staged, &bytes).is_err() {
            return false;
        }
        staged.clone()
    };

    let _ = adb::adb_shell_timeout(
        serial,
        &["mount -o rw,remount /vendor 2>/dev/null || mount -o rw,remount / 2>/dev/null || true"],
        8,
    );
    let remote_new = format!("{remote}.new");
    let mut push = adb::hidden_command(adb_bin);
    push.args(["-s", serial, "push", &local_to_push.to_string_lossy(), &remote_new]);
    if adb::run_command_with_timeout(&mut push, 20).is_err() {
        return false;
    }
    let _ = adb::adb_shell_timeout(
        serial,
        &[&format!(
            "chmod 0755 {remote_new} && chown root:shell {remote_new} && stop vendor.bluetooth-1-1 2>/dev/null || true; mv {remote_new} {remote} && sync && start vendor.bluetooth-1-1 2>/dev/null || true"
        )],
        10,
    );
    true
}

/// Expected MD5 hash of AndroidHub's open-source kernel `/dev/uinput` touchscreen daemon (`runtime/touch/ah_touchd.c`),
/// which registers `sec_touchscreen` / `fts_ts` (`INPUT_PROP_DIRECT`, `ABS_MT_PRESSURE`, `ABS_MT_TOUCH_MAJOR/MINOR`)
/// and streams live finger gestures over QEMU virtio-serial port `ah.touch`.
pub const AH_TOUCHD_MD5: &str = "e0682ea4ab1d959f1048330f87480c64";

/// Locates staged `ah-touchd` binary under `<vm-pack>/berberis/vendor/bin/ah-touchd`.
pub fn ah_touchd_pack_path(vm_pack_dir: &Path) -> Option<PathBuf> {
    let p = vm_pack_dir
        .join("berberis")
        .join("vendor")
        .join("bin")
        .join("ah-touchd");
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

/// Idempotently deploys `/vendor/bin/ah-touchd` via atomic rename.
#[allow(clippy::ptr_arg)]
fn sync_ah_touchd_if_needed(adb_bin: &PathBuf, serial: &str) -> bool {
    let check_cmd = format!(
        "md5sum /vendor/bin/ah-touchd 2>/dev/null | grep -q '{AH_TOUCHD_MD5}' && [ -x /vendor/bin/ah-touchd ] && echo OK"
    );
    let check = adb::adb_shell_timeout(serial, &[&check_cmd], 8).unwrap_or_default();
    if check.trim() == "OK" {
        return true;
    }

    let pack_dir = PathBuf::from(crate::qemu_runner::inspect_vm_environment().vm_pack_dir);
    let Some(local_bin) = ah_touchd_pack_path(&pack_dir) else {
        return false;
    };

    let _ = adb::adb_shell_timeout(
        serial,
        &["mount -o rw,remount /vendor 2>/dev/null || mount -o rw,remount / 2>/dev/null || true"],
        8,
    );

    let mut push = adb::hidden_command(adb_bin);
    push.args([
        "-s",
        serial,
        "push",
        &local_bin.to_string_lossy(),
        "/vendor/bin/ah-touchd.new",
    ]);
    if adb::run_command_with_timeout(&mut push, 15).is_err() {
        return false;
    }

    let _ = adb::adb_shell_timeout(
        serial,
        &[
            "chmod 0755 /vendor/bin/ah-touchd.new && chown root:root /vendor/bin/ah-touchd.new && killall ah-touchd 2>/dev/null || true; mv /vendor/bin/ah-touchd.new /vendor/bin/ah-touchd && sync",
        ],
        10,
    );
    true
}

/// Locates both 64-bit and 32-bit staged `gralloc.ah.so` binaries under `<vm-pack>/berberis/vendor/`.
pub fn gralloc_ah_patch_paths(vm_pack_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let vendor = vm_pack_dir.join("berberis").join("vendor");
    let p64 = vendor.join("lib64").join("hw").join("gralloc.ah.so");
    let p32 = vendor.join("lib").join("hw").join("gralloc.ah.so");
    if p64.exists() && p32.exists() {
        Some((p64, p32))
    } else {
        None
    }
}

/// Idempotently deploys `/vendor/lib64/hw/gralloc.ah.so` and `/vendor/lib/hw/gralloc.ah.so`
/// via atomic rename so live processes never hit `SIGBUS`.
#[allow(clippy::ptr_arg)]
fn sync_gralloc_ah_shim_if_needed(adb_bin: &PathBuf, serial: &str) -> bool {
    let check_cmd = format!(
        "md5sum /vendor/lib64/hw/gralloc.ah.so 2>/dev/null | grep -q '{GRALLOC_AH_64_MD5}' \
         && md5sum /vendor/lib/hw/gralloc.ah.so 2>/dev/null | grep -q '{GRALLOC_AH_32_MD5}' \
         && echo OK"
    );
    let check = adb::adb_shell_timeout(serial, &[&check_cmd], 8).unwrap_or_default();
    if check.trim() == "OK" {
        return true;
    }

    let pack_dir = PathBuf::from(crate::qemu_runner::inspect_vm_environment().vm_pack_dir);
    let Some((local64, local32)) = gralloc_ah_patch_paths(&pack_dir) else {
        return false;
    };

    let _ = adb::adb_shell_timeout(
        serial,
        &["mount -o rw,remount /vendor 2>/dev/null || mount -o rw,remount / 2>/dev/null || true"],
        8,
    );

    let mut push64 = adb::hidden_command(adb_bin);
    push64.args([
        "-s",
        serial,
        "push",
        &local64.to_string_lossy(),
        "/vendor/lib64/hw/gralloc.ah.so.new",
    ]);
    if adb::run_command_with_timeout(&mut push64, 20).is_err() {
        return false;
    }

    let mut push32 = adb::hidden_command(adb_bin);
    push32.args([
        "-s",
        serial,
        "push",
        &local32.to_string_lossy(),
        "/vendor/lib/hw/gralloc.ah.so.new",
    ]);
    if adb::run_command_with_timeout(&mut push32, 20).is_err() {
        return false;
    }

    let _ = adb::adb_shell_timeout(
        serial,
        &[
            "chmod 0644 /vendor/lib64/hw/gralloc.ah.so.new /vendor/lib/hw/gralloc.ah.so.new \
             && chown root:root /vendor/lib64/hw/gralloc.ah.so.new /vendor/lib/hw/gralloc.ah.so.new \
             && mv /vendor/lib64/hw/gralloc.ah.so.new /vendor/lib64/hw/gralloc.ah.so \
             && mv /vendor/lib/hw/gralloc.ah.so.new /vendor/lib/hw/gralloc.ah.so \
             && sync",
        ],
        10,
    );
    true
}

/// Expected MD5 of the patched `/vendor/lib64/hw/gralloc.gbm.so` that:
/// 1. Maps `HAL_PIXEL_FORMAT_IMPLEMENTATION_DEFINED` (`0x22`) to `GBM_FORMAT_ABGR8888` (`bpp=4`).
/// 2. Rejects unsupported formats and `YV12` cleanly (`EINVAL`) instead of passing `0`
///    (`GBM_BO_FORMAT_XRGB8888`) and crashing `allocator@2.0-service` with `SIGFPE`, and guides
///    ARM64 video players like TikTok's `libttmplayer.so` onto their hardware OpenGL ES shader path
///    instead of the buggy CPU `YV12` `ANativeWindow_lock` blit path (`VOutle2` `SIGSEGV`).
pub const GRALLOC_GBM_PATCHED_MD5: &str = "af6e1afa35f1968b27ee3ddcaeb35fd7";

/// Locates the staged patched `gralloc.gbm.so` under `<vm-pack>/berberis/vendor/lib64/hw/gralloc.gbm.so`.
pub fn gralloc_gbm_patch_path(vm_pack_dir: &Path) -> Option<PathBuf> {
    let p = vm_pack_dir
        .join("berberis")
        .join("vendor")
        .join("lib64")
        .join("hw")
        .join("gralloc.gbm.so");
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

/// Idempotently deploys the patched `gralloc.gbm.so` to `/vendor/lib64/hw/gralloc.gbm.so`
/// on `qemu-redroid` guests and restarts `vendor.gralloc-2-0` when updated.
#[allow(clippy::ptr_arg)]
fn sync_gralloc_gbm_patch_if_needed(adb_bin: &PathBuf, serial: &str) -> bool {
    let check_cmd = format!(
        "md5sum /vendor/lib64/hw/gralloc.gbm.so 2>/dev/null | grep -q '{GRALLOC_GBM_PATCHED_MD5}' && echo OK"
    );
    let check = adb::adb_shell_timeout(serial, &[&check_cmd], 8).unwrap_or_default();
    if check.trim() == "OK" {
        return true;
    }

    let pack_dir = PathBuf::from(crate::qemu_runner::inspect_vm_environment().vm_pack_dir);
    let Some(local_so) = gralloc_gbm_patch_path(&pack_dir) else {
        return false;
    };

    let _ = adb::adb_shell_timeout(
        serial,
        &["mount -o rw,remount /vendor 2>/dev/null || mount -o rw,remount / 2>/dev/null || true"],
        8,
    );

    let mut push_so = adb::hidden_command(adb_bin);
    push_so.args([
        "-s",
        serial,
        "push",
        &local_so.to_string_lossy(),
        "/vendor/lib64/hw/gralloc.gbm.so",
    ]);
    if adb::run_command_with_timeout(&mut push_so, 20).is_err() {
        return false;
    }

    let _ = adb::adb_shell_timeout(
        serial,
        &[
            "chmod 0644 /vendor/lib64/hw/gralloc.gbm.so && chown root:root /vendor/lib64/hw/gralloc.gbm.so && sync",
        ],
        10,
    );
    true
}

/// Locates the staged Berberis 0.2.3 + isolated `libb35.so` runtime pack under `<vm-pack>/berberis/system`.
pub fn berberis_pack_system_dir(vm_pack_dir: &Path) -> Option<PathBuf> {
    let sys_dir = vm_pack_dir.join("berberis").join("system");
    let lib64 = sys_dir.join("lib64");
    if lib64.join("libndk_translation.so").exists()
        && lib64.join("libb35.so").exists()
        && lib64.join("libberberis_exec_region.so").exists()
    {
        Some(sys_dir)
    } else {
        None
    }
}

/// Idempotently upgrades Redroid's Jan-2023 `libndk_translation.so` (2.46 MB, prone to
/// `TranslationCache` SIGSEGV under heavy ARM64 apps like TikTok) to Berberis 0.2.3 (3.61 MB)
/// paired with its isolated `libb35.so` C++ runtime so Android 14's `/system/lib64/libc++.so`
/// remains completely untouched.
#[allow(clippy::ptr_arg)]
fn sync_berberis_translator_if_needed(adb_bin: &PathBuf, serial: &str) -> bool {
    let check = adb::adb_shell_timeout(
        serial,
        &[
            "[ -f /system/lib64/libb35.so ] && [ -f /system/lib64/libberberis_exec_region.so ] && [ \"$(stat -c %s /system/lib64/libndk_translation.so 2>/dev/null || echo 0)\" -ge 3500000 ] && echo OK",
        ],
        8,
    )
    .unwrap_or_default();
    if check.trim() == "OK" {
        return true;
    }

    let pack_dir = PathBuf::from(crate::qemu_runner::inspect_vm_environment().vm_pack_dir);
    let Some(sys_dir) = berberis_pack_system_dir(&pack_dir) else {
        return false;
    };

    let mut push_lib64 = adb::hidden_command(adb_bin);
    push_lib64.args([
        "-s",
        serial,
        "push",
        &sys_dir.join("lib64").join(".").to_string_lossy(),
        "/system/lib64/",
    ]);
    if adb::run_command_with_timeout(&mut push_lib64, 60).is_err() {
        return false;
    }

    let binfmt = sys_dir
        .join("bin")
        .join("ndk_translation_program_runner_binfmt_misc_arm64");
    if binfmt.exists() {
        let mut push_bin = adb::hidden_command(adb_bin);
        push_bin.args([
            "-s",
            serial,
            "push",
            &binfmt.to_string_lossy(),
            "/system/bin/ndk_translation_program_runner_binfmt_misc_arm64",
        ]);
        let _ = adb::run_command_with_timeout(&mut push_bin, 15);
    }

    let _ = adb::adb_shell_timeout(
        serial,
        &[
            "chmod 0644 /system/lib64/libb35.so /system/lib64/libndk_translation*.so /system/lib64/libberberis_exec_region.so /system/lib64/arm64/*.so 2>/dev/null || true; chmod 0755 /system/bin/ndk_translation_program_runner_binfmt_misc_arm64 2>/dev/null || true",
        ],
        10,
    );
    true
}

/// Builds the post-boot shell command for `qemu-redroid` guests:
/// 1. Grants world rw on `/dev/dma_heap/system` so 64-bit Codec2 video decoders work for all apps.
/// 2. Online-grows `/dev/vda` ext4 via a temporary mount point whenever `/data` is smaller than 90%
///    of the target size (110 GiB -> 128 GB retail, capped safely at 180 GiB -> 256 GB retail so online
///    resize NEVER crosses Linux 6.6's 48,758,784-block `ext4_flex_group_add` BUG_ON at `fs/ext4/resize.c:549`).
/// 3. Binds the virtual Cuttlefish AIDL RIL modem and restarts `vendor.ril-daemon` only if needed.
pub fn build_redroid_post_boot_cmd() -> &'static str {
    "chmod 0666 /dev/dma_heap/system 2>/dev/null || true; \
     DF_KB=$(df -k /data 2>/dev/null | awk 'NR==2{print $2}'); \
     BLK_SEC=$(cat /sys/block/vda/size 2>/dev/null || echo 0); \
     TGT_KB=$(awk -v s=\"${BLK_SEC:-0}\" 'BEGIN{kb=s/2; if(kb>188743680) kb=188743680; t=int(kb*0.90); if(t<14000000) t=14000000; printf \"%d\", t}'); \
     SZ_ARG=$(awk -v s=\"${BLK_SEC:-0}\" 'BEGIN{if(s>377487360) print \"180G\"}'); \
     if [ -x /system/bin/resize2fs ] && [ \"${DF_KB:-0}\" -lt \"$TGT_KB\" ]; then \
       for dev in /dev/vda /dev/block/vda; do \
         if [ -b \"$dev\" ]; then \
           mkdir -p /mnt/ah_grow 2>/dev/null || true; \
           if mount -t ext4 \"$dev\" /mnt/ah_grow 2>/dev/null; then \
             /system/bin/resize2fs \"$dev\" $SZ_ARG >/dev/null 2>&1 || true; \
             umount /mnt/ah_grow 2>/dev/null || true; \
           else \
             /system/bin/resize2fs \"$dev\" $SZ_ARG >/dev/null 2>&1 || true; \
           fi; \
           rmdir /mnt/ah_grow 2>/dev/null || true; \
           break; \
         fi; \
       done; \
     fi; \
     if [ ! -e /dev/ah_modem ] || [ \"$(getprop vendor.qemu.vport.modem 2>/dev/null)\" != '/dev/ah_modem' ] || [ \"$(getprop init.svc.vendor.ril-daemon 2>/dev/null)\" != 'running' ]; then \
       [ -x /vendor/bin/ah_setup_modem.sh ] && /vendor/bin/ah_setup_modem.sh; \
       [ -x /vendor/bin/resetprop ] && /vendor/bin/resetprop ro.boot.qemu '1' && /vendor/bin/resetprop ro.kernel.qemu '1'; \
       setprop vendor.qemu.vport.modem /dev/ah_modem; \
       setprop ctl.restart vendor.ril-daemon; \
     fi"
}

fn push_and_run_script(data_root: &Path, phone_id: &str, serial: &str, name: &str, content: &str, timeout_secs: u64) {
    let Ok(adb_bin) = adb::find_adb() else {
        return;
    };
    let local = data_root.join("phones").join(phone_id).join(name);
    if let Some(parent) = local.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&local, content).is_ok() {
        let remote = format!("/data/local/tmp/{name}");
        let mut push = adb::hidden_command(&adb_bin);
        push.args(["-s", serial, "push", &local.to_string_lossy(), &remote]);
        let _ = adb::run_command_with_timeout(&mut push, 10);
        let _ = adb::adb_shell_timeout(serial, &["chmod", "755", &remote], 5);
        let _ = adb::adb_shell_timeout(serial, &["sh", &remote], timeout_secs);
    }
}

pub fn apply_identity_live(data_root: &Path, phone: &phones::PhoneProfile) -> Result<String, String> {
    let serial = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial)?;
    let restarted = apply_identity_with_resetprop(data_root, &serial, phone, true)?;
    if restarted {
        std::thread::sleep(std::time::Duration::from_secs(12));
        for _ in 0..15 {
            if let Ok(pid) = adb::adb_shell_timeout(&serial, &["pidof", "com.android.phone"], 5) {
                if !pid.trim().is_empty() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        std::thread::sleep(std::time::Duration::from_secs(4));
    }
    sync_avd_modem_operator(data_root, phone);
    reapply_post_zygote_sim_props(data_root, &serial, phone);
    let _ = adb::adb_set_gps(&serial, phone.gps_lat, phone.gps_lon);
    let _ = adb::adb_set_timezone(&serial, &phone.timezone);
    Ok(serial)
}

/// Builds a single consolidated post-boot shell script for `qemu-redroid` so all post-boot
/// setup (debug/SIM props, timezone, GPS, Android settings, dma_heap/ext4/RIL check, battery daemon,
/// and background virtual Wi-Fi AP) executes in ONE ADB roundtrip in parallel with `scrcpy`.
pub fn build_redroid_post_boot_batch_script(
    data_root: &Path,
    phone: &phones::PhoneProfile,
    local_proxy_port: Option<u16>,
    init_batt: u8,
) -> String {
    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let sim_op = sim
        .get("operator_name")
        .and_then(|v| v.as_str())
        .unwrap_or(&phone.carrier);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let iso = phone.country.to_lowercase();
    let p = get_preset_props(&phone.preset);
    let up = phones::resolve_phone_uptime_profile(data_root, phone);
    let batt = phones::resolve_phone_battery_profile(data_root, phone);
    let (_wifi_mac, bt_mac, _, _) = phones::resolve_phone_wifi_macs(phone);
    let boot_epoch_ms = up.boot_epoch_sec.saturating_mul(1000);
    let batt_script = build_battery_daemon_script_ex(init_batt, batt, true);
    let wifi_script = build_redroid_wifi_script(phone);
    let redroid_cmd = build_redroid_post_boot_cmd();
    let proxy_block = if let Some(port) = local_proxy_port {
        format!(
            "settings put global http_proxy '127.0.0.1:{port}' 2>/dev/null || true\n\
             settings put global private_dns_mode off 2>/dev/null || true\n"
        )
    } else {
        String::new()
    };

    format!(
        "#!/system/bin/sh\n\
         RP=/vendor/bin/resetprop; [ -x \"$RP\" ] || RP=/data/local/tmp/resetprop\n\
         if [ -x \"$RP\" ]; then\n\
           $RP ro.adb.secure '0'\n\
           $RP ro.debuggable '0'\n\
           $RP ro.secure '1'\n\
           $RP ro.hardware 'qcom'\n\
           $RP ro.boot.hardware 'qcom'\n\
           $RP ro.boot.verifiedbootstate 'green'\n\
           $RP ro.boot.flash.locked '1'\n\
           $RP ro.boot.vbmeta.device_state 'locked'\n\
           $RP ro.boot.veritymode 'enforcing'\n\
           $RP bluetooth.device.default_name '{}'\n\
           $RP ro.boot.btmacaddr '{bt_mac}'\n\
           $RP -n gsm.sim.state 'LOADED'\n\
           $RP -n gsm.version.baseband '{}'\n\
           $RP -n gsm.version.ril-impl '{}'\n\
           $RP -n gsm.sim.operator.alpha '{sim_op}'\n\
           $RP -n gsm.operator.alpha '{sim_op}'\n\
           $RP -n gsm.sim.operator.numeric '{mcc}{mnc}'\n\
           $RP -n gsm.operator.numeric '{mcc}{mnc}'\n\
           $RP -n gsm.sim.operator.iso-country '{iso}'\n\
           $RP -n gsm.operator.iso-country '{iso}'\n\
           $RP -n persist.radio.nitz_lons_0 '{sim_op}'\n\
           $RP -n persist.radio.nitz_plmn_0 '{mcc}{mnc}'\n\
           $RP ro.runtime.firstboot '{boot_epoch_ms}'\n\
           $RP -n persist.sys.boot.reason.history 'reboot,ota,{}'\n\
         fi\n\
         setprop persist.sys.timezone '{}' 2>/dev/null || true\n\
         service call alarm 3 s16 '{}' >/dev/null 2>&1 || true\n\
         settings put global auto_time_zone 0 2>/dev/null || true\n\
         settings put secure mock_location_coords '{},{}' 2>/dev/null || true\n\
         settings put global device_name '{}' 2>/dev/null || true\n\
         settings put secure bluetooth_name '{}' 2>/dev/null || true\n\
         settings put secure bluetooth_address '{bt_mac}' 2>/dev/null || true\n\
         settings put global boot_count '{}' 2>/dev/null || true\n\
         settings put global device_provisioned 1 2>/dev/null || true\n\
         settings put secure user_setup_complete 1 2>/dev/null || true\n\
         settings put global bluetooth_on 1 2>/dev/null || true\n\
         if [ \"$(getprop init.svc.vendor.bluetooth-1-1 2>/dev/null)\" != 'running' ]; then start vendor.bluetooth-1-1 2>/dev/null || true; sleep 0.6; fi\n\
         cmd bluetooth_manager enable >/dev/null 2>&1 || true\n\
         settings put global private_dns_mode off 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv6/conf/all/disable_ipv6 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv6/conf/default/disable_ipv6 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv6/conf/eth0/disable_ipv6 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv6/conf/wlan0/disable_ipv6 2>/dev/null || true\n\
         echo 3 > /proc/sys/net/ipv4/tcp_fastopen 2>/dev/null || true\n\
         echo 4194304 > /proc/sys/net/core/rmem_max 2>/dev/null || true\n\
         echo 4194304 > /proc/sys/net/core/wmem_max 2>/dev/null || true\n\
         echo '4096 131072 4194304' > /proc/sys/net/ipv4/tcp_rmem 2>/dev/null || true\n\
         echo '4096 65536 4194304' > /proc/sys/net/ipv4/tcp_wmem 2>/dev/null || true\n\
         settings put global window_animation_scale 0.5 2>/dev/null || true\n\
         settings put global transition_animation_scale 0.5 2>/dev/null || true\n\
         settings put global animator_duration_scale 0.5 2>/dev/null || true\n\
         settings put global stay_on_while_plugged_in 0 2>/dev/null || true\n\
         settings put system screen_off_timeout 1800000 2>/dev/null || true\n\
         settings put secure show_ime_with_hard_keyboard 1 2>/dev/null || true\n\
         {proxy_block}\
         {redroid_cmd}\n\
         # Wait briefly for Cuttlefish RIL to lock onto /dev/ah_modem before scrubbing QEMU props\n\
         for _r in 1 2 3 4 5 6; do\n\
           dumpsys isub 2>/dev/null | grep -q 'mSimState\\[0\\]=LOADED' && break\n\
           sleep 0.5\n\
         done\n\
         # Re-assert retail baseband/RIL, scrub QEMU props cleanly, and hide USB debugging once ah_dbg is active\n\
         if [ -x \"$RP\" ]; then\n\
           $RP -n gsm.version.baseband '{}'\n\
           $RP -n gsm.version.ril-impl '{}'\n\
           $RP -n gsm.sim.state 'LOADED'\n\
           $RP --delete ro.boot.qemu 2>/dev/null || true\n\
           $RP --delete ro.kernel.qemu 2>/dev/null || true\n\
           $RP --delete ro.kernel.android.qemud 2>/dev/null || true\n\
         fi\n\
         if [ \"$(getprop init.svc.ah_dbg 2>/dev/null)\" = 'running' ]; then\n\
           settings put global adb_enabled 0 2>/dev/null || true\n\
           if [ -x \"$RP\" ]; then\n\
             $RP -n sys.usb.config 'mtp'\n\
             $RP -n persist.sys.usb.config 'mtp'\n\
             $RP -n sys.usb.state 'mtp'\n\
             $RP --delete service.adb.root 2>/dev/null || true\n\
           fi\n\
         fi\n\
         cat > /data/local/tmp/ah_battery_sim.sh << 'EOF_AH_BATT_OUTER'\n\
{batt_script}\n\
EOF_AH_BATT_OUTER\n\
         chmod 755 /data/local/tmp/ah_battery_sim.sh\n\
         sh /data/local/tmp/ah_battery_sim.sh\n\
         cat > /data/local/tmp/ah_wifi_setup.sh << 'EOF_AH_WIFI_OUTER'\n\
{wifi_script}\n\
EOF_AH_WIFI_OUTER\n\
         chmod 755 /data/local/tmp/ah_wifi_setup.sh\n\
         nohup sh /data/local/tmp/ah_wifi_setup.sh </dev/null >/data/local/tmp/ah_wifi_setup.log 2>&1 &\n\
         while true; do sleep 3600; done\n",
        p.display_name,
        p.baseband,
        p.ril_impl,
        up.boot_epoch_sec,
        phone.timezone,
        phone.timezone,
        phone.gps_lat,
        phone.gps_lon,
        p.display_name,
        p.display_name,
        up.boot_count,
        p.baseband,
        p.ril_impl,
    )
}

/// Estimates real kernel/init boot progress (4%..46%) from QEMU `boot.log` milestones before ADB answers.
fn estimate_qemu_bootlog_progress(boot_log_path: &Path, elapsed_secs: u64) -> (u8, &'static str) {
    let text = std::fs::read_to_string(boot_log_path).unwrap_or_default();
    if text.contains("adbd") || text.contains("SELinux: Loaded service context") {
        let pct = (34 + (elapsed_secs / 2).min(12)) as u8;
        return (pct.min(46), "Đang khởi chạy dịch vụ Android...");
    }
    if text.contains("init second stage") || text.contains("init first stage") {
        let pct = (22 + (elapsed_secs / 2).min(10)) as u8;
        return (pct.min(32), "Đang nạp hệ điều hành Android...");
    }
    if text.contains("Unpacking initramfs") || text.len() > 2048 {
        let pct = (12 + (elapsed_secs / 2).min(8)) as u8;
        return (pct.min(20), "Đang khởi động nhân Linux...");
    }
    let pct = (4 + elapsed_secs.min(6)) as u8;
    (pct.min(10), "Đang khởi tạo máy ảo QEMU...")
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_boot_provisioner(
    data_root: PathBuf,
    db_arc: Arc<Mutex<Connection>>,
    running_viewers: Arc<Mutex<HashMap<String, u32>>>,
    boot_progress: Arc<Mutex<HashMap<String, BootProgressInfo>>>,
    phone: phones::PhoneProfile,
    local_proxy_port: Option<u16>,
    open_scrcpy: bool,
    cancel: Arc<AtomicBool>,
) {
    tokio::spawn(async move {
        let started = std::time::Instant::now();
        let preset_meta = get_preset_props(&phone.preset);
        let frame_handle = if open_scrcpy {
            Some(phone_frame::spawn_phone_frame(
                phone.name.clone(),
                preset_meta.display_name.to_string(),
                cancel.clone(),
            ))
        } else {
            None
        };

        let report_progress = {
            let bp = boot_progress.clone();
            let pid = phone.id.clone();
            let fh = frame_handle.clone();
            move |pct: u8, stage: &str| {
                let clamped = pct.min(100);
                let elapsed = started.elapsed().as_secs();
                if let Ok(mut map) = bp.lock() {
                    map.insert(
                        pid.clone(),
                        BootProgressInfo {
                            percent: clamped,
                            stage: stage.to_string(),
                            elapsed_secs: elapsed,
                        },
                    );
                }
                if let Some(ref f) = fh {
                    f.update_progress(clamped, stage);
                }
            }
        };

        let finish_cleanup = |bp: &Arc<Mutex<HashMap<String, BootProgressInfo>>>, id: &str| {
            if let Ok(mut map) = bp.lock() {
                map.remove(id);
            }
        };

        report_progress(4, "Đang khởi tạo máy ảo QEMU...");

        let boot_log_path = qemu_runner::preferred_vm_pack_dir()
            .join("phones")
            .join(&phone.id)
            .join("boot.log");

        let mut online_serial = None;
        let mut adb_seen_at: Option<std::time::Instant> = None;
        let mut last_pct: u8 = 4;

        for _tick in 0..360u32 {
            if cancel.load(Ordering::SeqCst) {
                if let Some(ref f) = frame_handle {
                    f.close();
                }
                finish_cleanup(&boot_progress, &phone.id);
                return;
            }
            let rt = phone.runtime.clone();
            let stored = phone.adb_serial.clone();
            let poll = tokio::task::spawn_blocking(move || {
                let s = adb::resolve_online_serial(&rt, &stored).ok()?;
                let booted = adb::adb_shell_timeout(&s, &["getprop", "sys.boot_completed"], 4)
                    .unwrap_or_default();
                Some((s, booted.trim() == "1"))
            })
            .await
            .ok()
            .flatten();

            match poll {
                Some((s, true)) => {
                    online_serial = Some(s);
                    report_progress(72, "Hệ điều hành đã sẵn sàng, đang kiểm tra cấu hình...");
                    break;
                }
                Some((_s, false)) => {
                    let first_seen = *adb_seen_at.get_or_insert_with(std::time::Instant::now);
                    let secs_in_android = first_seen.elapsed().as_secs();
                    // Smooth wall-clock progression from 50% -> 70% while Android services start
                    let target = (50u64 + ((secs_in_android * 20) / 24).min(20)) as u8;
                    if target > last_pct {
                        last_pct = target;
                    }
                    report_progress(last_pct, "Đang hoàn tất khởi động dịch vụ Android...");
                }
                None => {
                    if adb_seen_at.is_none() {
                        let (est_pct, est_stage) = if phone.runtime == "qemu-redroid" {
                            estimate_qemu_bootlog_progress(&boot_log_path, started.elapsed().as_secs())
                        } else {
                            let p = (8 + (started.elapsed().as_secs() * 2).min(38)) as u8;
                            (p.min(46), "Đang khởi động trình giả lập AVD...")
                        };
                        if est_pct > last_pct {
                            last_pct = est_pct;
                        }
                        report_progress(last_pct, est_stage);
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }

        if cancel.load(Ordering::SeqCst) {
            if let Some(ref f) = frame_handle {
                f.close();
            }
            finish_cleanup(&boot_progress, &phone.id);
            return;
        }
        let Some(serial) = online_serial else {
            if let Some(ref f) = frame_handle {
                f.close();
            }
            finish_cleanup(&boot_progress, &phone.id);
            return;
        };

        report_progress(74, "Đang cấu hình thiết bị, cảm ứng thật & tăng tốc đồ họa...");

        // Smoothly creep 74% -> 81% while first-boot binary sync runs (aborted immediately on fast path)
        let apply_done = Arc::new(AtomicBool::new(false));
        let apply_done_c = apply_done.clone();
        let bp_c = boot_progress.clone();
        let pid_c = phone.id.clone();
        let fh_c = frame_handle.clone();
        tokio::spawn(async move {
            for p in 75u8..=81u8 {
                tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
                if apply_done_c.load(Ordering::SeqCst) {
                    return;
                }
                let elapsed = started.elapsed().as_secs();
                let st = "Đang cấu hình thiết bị, cảm ứng thật & tăng tốc đồ họa...";
                if let Ok(mut map) = bp_c.lock() {
                    map.insert(
                        pid_c.clone(),
                        BootProgressInfo {
                            percent: p,
                            stage: st.to_string(),
                            elapsed_secs: elapsed,
                        },
                    );
                }
                if let Some(ref f) = fh_c {
                    f.update_progress(p, st);
                }
            }
        });

        let dr = data_root.clone();
        let s_clone = serial.clone();
        let p_clone = phone.clone();
        let apply_res = tokio::task::spawn_blocking(move || {
            apply_identity_with_resetprop(&dr, &s_clone, &p_clone, false)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        apply_done.store(true, Ordering::SeqCst);

        if cancel.load(Ordering::SeqCst) {
            if let Some(ref f) = frame_handle {
                f.close();
            }
            finish_cleanup(&boot_progress, &phone.id);
            return;
        }

        let did_zygote_restart = matches!(apply_res, Ok(true));
        match apply_res {
            Ok(true) => {
                // Only hit on first boot or identity change: wait for graphics stack + launcher3/systemui to stabilize!
                report_progress(82, "Lần đầu khởi tạo: đang khởi động lại giao diện & đồ họa...");
                for _ in 0..4 {
                    if cancel.load(Ordering::SeqCst) {
                        if let Some(ref f) = frame_handle {
                            f.close();
                        }
                        finish_cleanup(&boot_progress, &phone.id);
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                let mut stable_streak = 0u8;
                let mut last_pair = String::new();
                for step in 0..60u8 {
                    if cancel.load(Ordering::SeqCst) {
                        if let Some(ref f) = frame_handle {
                            f.close();
                        }
                        finish_cleanup(&boot_progress, &phone.id);
                        return;
                    }
                    let s2 = serial.clone();
                    let pair = tokio::task::spawn_blocking(move || {
                        let l = adb::adb_shell_timeout(&s2, &["pidof", "com.android.launcher3"], 4)
                            .unwrap_or_default()
                            .trim()
                            .to_string();
                        let u = adb::adb_shell_timeout(&s2, &["pidof", "com.android.systemui"], 4)
                            .unwrap_or_default()
                            .trim()
                            .to_string();
                        (l, u)
                    })
                    .await
                    .unwrap_or_default();
                    let pct = (82 + (step / 4).min(8)).min(90);
                    report_progress(pct, "Đang chờ màn hình chính ổn định...");
                    if !pair.0.is_empty() && !pair.1.is_empty() {
                        let cur = format!("{}:{}", pair.0, pair.1);
                        if cur == last_pair {
                            stable_streak += 1;
                            if stable_streak >= 2 {
                                break;
                            }
                        } else {
                            last_pair = cur;
                            stable_streak = 1;
                        }
                    } else {
                        stable_streak = 0;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
            }
            Ok(false) => {
                report_progress(88, "Cấu hình chuẩn — đang kích hoạt màn hình 60 FPS...");
            }
            Err(err) => {
                if let Ok(conn) = db_arc.lock() {
                    db::log_event(
                        &conn,
                        "WARN",
                        "identity",
                        &format!("Skipping resetprop for '{}': {err}", phone.name),
                    );
                }
            }
        }

        if cancel.load(Ordering::SeqCst) {
            if let Some(ref f) = frame_handle {
                f.close();
            }
            finish_cleanup(&boot_progress, &phone.id);
            return;
        }

        report_progress(93, "Đang bật cảm ứng thật & kết nối màn hình...");

        // Run post-boot provisioning and 60 FPS viewer launch in parallel so the phone screen
        // appears immediately after sys.boot_completed=1 (matching QTV Hub's sub-30s boot UX).
        let dr2 = data_root.clone();
        let s3 = serial.clone();
        let p2 = phone.clone();
        let post_boot_fut = tokio::task::spawn_blocking(move || {
            use rand::Rng;
            if p2.runtime == "qemu-redroid" {
                if did_zygote_restart {
                    // First boot / identity change: launch the newly installed root post-boot script in background
                    let _ = adb::adb_shell_timeout(
                        &s3,
                        &["nohup sh /vendor/bin/ah_post_boot_root.sh </dev/null >/data/local/tmp/ah_post_boot_root.log 2>&1 &"],
                        10,
                    );
                }
                // Ensure ah-touchd is running on fast-path boots as well
                let _ = adb::adb_shell_timeout(
                    &s3,
                    &[
                        "[ -x /vendor/bin/ah-touchd ] && (pidof ah-touchd >/dev/null 2>&1 || nohup /vendor/bin/ah-touchd </dev/null >/data/local/tmp/ah_touchd.log 2>&1 &)",
                    ],
                    6,
                );
                // On fast-path boots, Android init already launched /vendor/bin/ah_post_boot_root.sh as root
                // on property:sys.boot_completed=1! Only dynamic per-session proxy needs to be applied via ADB.
                if let Some(port) = local_proxy_port {
                    let _ = adb::adb_shell_timeout(
                        &s3,
                        &[&format!(
                            "settings put global http_proxy '127.0.0.1:{port}'; settings put global private_dns_mode off"
                        )],
                        8,
                    );
                }
            } else {
                let init_batt: u8 = rand::rng().random_range(15..=95);
                reapply_post_zygote_sim_props(&dr2, &s3, &p2);
                let _ = adb::adb_set_gps(&s3, p2.gps_lat, p2.gps_lon);
                let _ = adb::adb_set_timezone(&s3, &p2.timezone);

                let _ = adb::adb_shell_timeout(
                    &s3,
                    &[
                        "settings put global device_provisioned 1; \
                         settings put secure user_setup_complete 1; \
                         settings put global window_animation_scale 0.5; \
                         settings put global transition_animation_scale 0.5; \
                         settings put global animator_duration_scale 0.5; \
                         settings put global stay_on_while_plugged_in 3",
                    ],
                    10,
                );

                let batt_script = build_battery_daemon_script(init_batt);
                push_and_run_script(&dr2, &p2.id, &s3, "ah_battery_sim.sh", &batt_script, 12);

                if s3.starts_with("emulator-") {
                    if let Ok(adb_bin) = adb::find_adb() {
                        let bars: u8 = rand::rng().random_range(1..=4);
                        let mut cmd = adb::hidden_command(&adb_bin);
                        cmd.args(["-s", &s3, "emu", "gsm", "signal-profile", &bars.to_string()]);
                        let _ = adb::run_command_with_timeout(&mut cmd, 6);
                    }
                }
                if let Some(port) = local_proxy_port {
                    let _ = adb::adb_shell_timeout(
                        &s3,
                        &[&format!(
                            "settings put global http_proxy 127.0.0.1:{port}; settings put global private_dns_mode off"
                        )],
                        8,
                    );
                }
            }
        });

        let scrcpy_fut = async {
            if !open_scrcpy {
                return Ok::<(), String>(());
            }
            let title = format!("{} ✓", phone.name);
            let rv = running_viewers.clone();
            let pid_s = phone.id.clone();
            let ser_s = serial.clone();
            let muted = phone.muted;
            let is_redroid = phone.runtime == "qemu-redroid";
            let fh = frame_handle.clone();
            let scrcpy_res = tokio::task::spawn_blocking(move || {
                let touch_port = if is_redroid {
                    phone_frame::touch_port_from_serial(&ser_s)
                        .filter(|&tp| phone_frame::probe_touch_port(tp))
                } else {
                    None
                };
                if let Some(frame) = fh {
                    if let Some(tp) = touch_port {
                        // Seamless embedded 60 FPS scrcpy inside our unified PhoneFrame + real kernel sec_touchscreen!
                        if let Some(old_pid) = rv.lock().unwrap().remove(&pid_s) {
                            adb::kill_pid(old_pid);
                        }
                        let pid = match launch_scrcpy_window_ex(&ser_s, &title, muted, true) {
                            Ok(p) => p,
                            Err(e) => {
                                frame.close();
                                return Err(e);
                            }
                        };
                        rv.lock().unwrap().insert(pid_s, pid);
                        frame.attach_scrcpy(pid, Some(tp), Some(ser_s), &title);
                        return Ok(pid);
                    }
                    // Fallback (AVD / non-touchd): launch standalone 60 FPS scrcpy at frame's exact position and dismiss frame
                    let anchor = frame.anchor_position();
                    let close_fl = Arc::new(AtomicBool::new(false));
                    let res = launch_scrcpy_for_phone_styled(
                        &rv,
                        &pid_s,
                        &ser_s,
                        &title,
                        muted,
                        anchor,
                        Some(close_fl.clone()),
                    );
                    if res.is_ok() {
                        let f_close = frame.clone();
                        std::thread::spawn(move || {
                            for _ in 0..80 {
                                if close_fl.load(Ordering::SeqCst) {
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_millis(50));
                            }
                            f_close.close();
                        });
                    } else {
                        frame.close();
                    }
                    return res;
                }
                launch_scrcpy_for_phone_styled(&rv, &pid_s, &ser_s, &title, muted, None, None)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            scrcpy_res.map(|_| ())
        };

        let (_post_res, scrcpy_res) = tokio::join!(post_boot_fut, scrcpy_fut);
        if let Err(err) = scrcpy_res {
            if let Ok(conn) = db_arc.lock() {
                db::log_event(
                    &conn,
                    "WARN",
                    "scrcpy",
                    &format!("Auto-open scrcpy failed for '{}': {err}", phone.name),
                );
            }
        }

        if !cancel.load(Ordering::SeqCst) {
            report_progress(100, "Sẵn sàng!");
            if let Ok(conn) = db_arc.lock() {
                let _ = phones::set_phone_state(&conn, &phone.id, "running");
                db::log_event(
                    &conn,
                    "INFO",
                    "phone",
                    &format!("Phone '{}' ({}) provisioned & running on {serial}", phone.name, phone.preset),
                );
            }
            finish_cleanup(&boot_progress, &phone.id);
        }

        // For AVD emulators, keep SIM signal oscillating naturally across 1-4 bars until stopped
        if serial.starts_with("emulator-") {
            while !cancel.load(Ordering::SeqCst) {
                let wait_secs: u64 = {
                    use rand::Rng;
                    rand::rng().random_range(25..=50)
                };
                for _ in 0..wait_secs {
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                let s_sig = serial.clone();
                let bars: u8 = {
                    use rand::Rng;
                    rand::rng().random_range(1..=4)
                };
                let ok = tokio::task::spawn_blocking(move || {
                    if let Ok(adb_bin) = adb::find_adb() {
                        let mut cmd = adb::hidden_command(&adb_bin);
                        cmd.args(["-s", &s_sig, "emu", "gsm", "signal-profile", &bars.to_string()]);
                        adb::run_command_with_timeout(&mut cmd, 6)
                            .map(|o| o.status.success())
                            .unwrap_or(false)
                    } else {
                        false
                    }
                })
                .await
                .unwrap_or(false);
                if !ok {
                    break;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrcpy_args_use_aac_60fps_and_embedded_touch_flags() {
        let args = build_scrcpy_args("127.0.0.1:6300", "POCO-F6-2 [poco-f6]", false);
        assert!(args.contains(&"--audio-codec=aac".to_string()));
        assert!(!args.contains(&"--no-audio".to_string()));
        assert!(args.contains(&"--max-size=1080".to_string()));
        assert!(args.contains(&"--max-fps=60".to_string()));
        assert!(args.contains(&"--video-bit-rate=8M".to_string()));
        assert!(!args.contains(&"--mouse=disabled".to_string()));

        let emb = build_scrcpy_args_ex("127.0.0.1:6300", "test ✓", false, true);
        assert!(emb.contains(&"--mouse=disabled".to_string()));
        assert!(emb.contains(&"--keyboard=disabled".to_string()));
        assert!(emb.contains(&"--window-borderless".to_string()));
        assert!(emb.contains(&"--max-fps=60".to_string()));

        // Verify top-row digits & numpad digits both map directly to Linux KEY_0..KEY_9
        assert_eq!(phone_frame::win_vk_to_linux_key(0x30, 0), Some(11));
        assert_eq!(phone_frame::win_vk_to_linux_key(0x60, 0), Some(11));
        assert_eq!(phone_frame::win_vk_to_linux_key(0x35, 0), Some(6));
        assert_eq!(phone_frame::win_vk_to_linux_key(0x65, 0), Some(6));
        assert_eq!(phone_frame::win_vk_to_linux_key(0x39, 0), Some(10));
        assert_eq!(phone_frame::win_vk_to_linux_key(0x69, 0), Some(10));
        assert_eq!(phone_frame::ascii_char_to_linux_key('7'), Some((8, false)));
        assert_eq!(phone_frame::ascii_char_to_linux_key('@'), Some((3, true)));
    }

    #[test]
    fn scrcpy_args_respect_no_audio_fallback() {
        let args = build_scrcpy_args("127.0.0.1:6300", "POCO-F6-2", true);
        assert!(args.contains(&"--no-audio".to_string()));
        assert!(!args.contains(&"--audio-codec=aac".to_string()));
    }

    #[test]
    fn battery_daemon_enforces_15_to_95_cycle() {
        let s = build_battery_daemon_script(52);
        assert!(s.contains("\"52\""));
        assert!(s.contains("\"0\""));
        assert!(s.contains("-le 15"));
        assert!(s.contains("-ge 95"));
        assert!(s.contains("dumpsys battery set present 1"));
        assert!(s.contains("dumpsys battery set health 2"));
        assert!(s.contains("grep -q \"level: 52\""));

        let s_low = build_battery_daemon_script(10);
        assert!(s_low.contains("\"15\""));
        assert!(s_low.contains("\"1\""));

        let s_rand = build_battery_daemon_script(0);
        assert!(s_rand.contains("INIT_LVL=$((15 +"));

        let native_s = build_battery_daemon_script_ex(
            64,
            phones::BatteryProfile {
                cycle_count: 237,
                design_uah: 4_500_000,
                full_uah: 4_293_000,
            },
            true,
        );
        assert!(native_s.contains("/sys/class/power_supply/battery"));
        assert!(native_s.contains("CYC=237"));
        assert!(native_s.contains("echo 4500000 > \"$B/charge_full_design\""));
        assert!(native_s.contains("echo \"$CC\" > \"$B/cycle_count\""));
        assert!(native_s.contains("dumpsys battery reset"));
        assert!(!native_s.contains("dumpsys battery set"));
    }

    #[test]
    fn gralloc_ah_patch_paths_requires_both_64_and_32_bit_binaries() {
        let tmp = std::env::temp_dir().join(format!("ah_gralloc_ah_test_{}", uuid::Uuid::new_v4()));
        assert!(gralloc_ah_patch_paths(&tmp).is_none());
        let hw64 = tmp.join("berberis").join("vendor").join("lib64").join("hw");
        let hw32 = tmp.join("berberis").join("vendor").join("lib").join("hw");
        std::fs::create_dir_all(&hw64).unwrap();
        std::fs::write(hw64.join("gralloc.ah.so"), b"stub64").unwrap();
        // Missing 32-bit binary -> must still return None
        assert!(gralloc_ah_patch_paths(&tmp).is_none());
        std::fs::create_dir_all(&hw32).unwrap();
        std::fs::write(hw32.join("gralloc.ah.so"), b"stub32").unwrap();
        assert_eq!(
            gralloc_ah_patch_paths(&tmp),
            Some((hw64.join("gralloc.ah.so"), hw32.join("gralloc.ah.so")))
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gralloc_gbm_patch_path_requires_staged_binary() {
        let tmp = std::env::temp_dir().join(format!("ah_gralloc_test_{}", uuid::Uuid::new_v4()));
        assert!(gralloc_gbm_patch_path(&tmp).is_none());
        let hw = tmp.join("berberis").join("vendor").join("lib64").join("hw");
        std::fs::create_dir_all(&hw).unwrap();
        std::fs::write(hw.join("gralloc.gbm.so"), b"stub").unwrap();
        assert_eq!(gralloc_gbm_patch_path(&tmp), Some(hw.join("gralloc.gbm.so")));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn redroid_wifi_script_configures_hostapd_dnsmasq_nat_and_connect() {
        let phone = phones::PhoneProfile {
            id: "16884cf4-18ab-4e26-8571-3266ddc1af8d".into(),
            name: "POCO-F6-2".into(),
            preset: "poco-f6".into(),
            platform: "android14-qemu".into(),
            runtime: "qemu-redroid".into(),
            adb_serial: "127.0.0.1:6300".into(),
            country: "JP".into(),
            locale: "ja-JP".into(),
            timezone: "Asia/Tokyo".into(),
            carrier: "NTT DOCOMO".into(),
            proxy: String::new(),
            state: "running".into(),
            muted: false,
            rest_mode: false,
            folder: String::new(),
            tags: "[]".into(),
            notes: String::new(),
            gps_lat: 35.67,
            gps_lon: 139.65,
            sim_json: "{}".into(),
            proxy_rotation: "[]".into(),
            arm_mode: "ndk-arm64".into(),
            uptime_days: 18,
            created_at: String::new(),
            updated_at: String::new(),
            boot_progress: 0,
            boot_stage: String::new(),
        };
        let (wifi_mac, bt_mac, ap_bssid, ssid) = phones::resolve_phone_wifi_macs(&phone);
        assert!(phones::is_valid_vendor_mac(&wifi_mac));
        assert!(phones::is_valid_vendor_mac(&ap_bssid));
        assert_ne!(wifi_mac, "02:00:00:00:00:00");
        assert!(bt_mac.len() == 17);
        let w = build_redroid_wifi_script(&phone);
        assert!(w.contains(&format!("ssid={ssid}")));
        assert!(w.contains(&format!("bssid={ap_bssid}")));
        assert!(w.contains(&format!("ip link set wlan0 address {wifi_mac}")));
        assert!(w.contains("interface=wlan1"));
        assert!(w.contains("iw reg set JP"));
        assert!(w.contains("hw_mode=a"));
        assert!(w.contains("channel=36"));
        assert!(w.contains("ieee80211ac=1"));
        assert!(w.contains("vht_oper_chwidth=1"));
        assert!(w.contains("cmd wifi force-country-code enabled JP"));
        assert!(w.contains("/vendor/bin/hw/hostapd"));
        assert!(w.contains("/system/bin/dnsmasq"));
        assert!(w.contains("--port=0 --no-daemon"));
        assert!(w.contains("--dhcp-option=6,10.0.2.3,1.1.1.1"));
        assert!(w.contains("MASQUERADE"));
        assert!(w.contains(&format!("cmd wifi connect-network '{ssid}' wpa2")));
        assert!(w.contains("-r none"));
        assert_eq!(crate::qemu_runner::preset_storage_gib("lab-c"), 110);
        assert_eq!(crate::qemu_runner::preset_storage_gib("poco-f6"), 180);
        assert_eq!(crate::qemu_runner::preset_storage_gib("lab-d"), 180);
    }

    #[test]
    fn bt_hal_patcher_applies_6_byte_abi_and_cfi_fix_safely() {
        let mut fake = vec![0u8; 0xf0000];
        let p1 = 0xeaa4d - 0x1000;
        let p2 = 0xeaa9c - 0x1000;
        let p3 = 0xeaaa4 - 0x1000;
        let p4 = 0xeaaa8 - 0x1000;
        let p5 = 0xeaaaf - 0x1000;
        let p6 = 0xe8400 - 0x1000;
        assert!(patch_redroid_bt_hal_bytes(&mut fake).is_err());
        fake[p1..p1 + 8].copy_from_slice(&[0x80, 0xbc, 0x24, 0xc0, 0x00, 0x00, 0x00, 0x00]);
        fake[p2..p2 + 8].copy_from_slice(&[0x0f, 0xb7, 0x84, 0x24, 0xbc, 0x00, 0x00, 0x00]);
        fake[p3..p3 + 4].copy_from_slice(&[0x66, 0x89, 0x43, 0x24]);
        fake[p4..p4 + 7].copy_from_slice(&[0x8b, 0x84, 0x24, 0xb8, 0x00, 0x00, 0x00]);
        fake[p5..p5 + 3].copy_from_slice(&[0x89, 0x43, 0x20]);
        fake[p6..p6 + 4].copy_from_slice(&[0x50, 0x48, 0x85, 0xff]);
        assert!(patch_redroid_bt_hal_bytes(&mut fake).is_ok());
        assert_eq!(fake[p1 + 3], 0xb0);
        assert_eq!(fake[p2 + 4], 0xac);
        assert_eq!(fake[p3 + 3], 0x14);
        assert_eq!(fake[p4 + 3], 0xa8);
        assert_eq!(fake[p5 + 2], 0x10);
        assert_eq!(fake[p6], 0xc3);
        // Must refuse to double-patch already patched bytes
        assert!(patch_redroid_bt_hal_bytes(&mut fake).is_err());
    }

    #[test]
    fn early_boot_rc_and_fast_post_boot_batch_are_well_formed() {
        let rc = build_early_boot_rc();
        assert!(rc.contains("on post-fs-data\n    exec - root root -- /system/bin/sh /vendor/bin/ah_early_boot.sh"));
        assert!(rc.contains("on property:init.svc.console=running\n    stop console"));
        assert!(!rc.contains("stop vendor.bluetooth-1-1"));
        assert!(rc.contains("service ah_dbg /apex/com.android.adbd/bin/adbd --root_seclabel=u:r:su:s0"));
        assert!(rc.contains("on property:apexd.status=ready\n    stop adbd\n    start ah_dbg"));
        assert!(rc.contains("service ah_touchd /vendor/bin/ah-touchd"));
        assert!(rc.contains("start ah_touchd"));
        assert!(rc.contains("service ah_post_boot /system/bin/sh /vendor/bin/ah_post_boot_root.sh"));
        assert!(rc.contains("on property:sys.boot_completed=1\n    start ah_post_boot"));

        let tmp = std::env::temp_dir().join(format!("ah_fastboot_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let mut phone = phones::PhoneProfile {
            id: "8ce71d02-345d-4532-8f78-e553191e1eb0".into(),
            name: "test s23u".into(),
            preset: "lab-d".into(),
            platform: "android14-qemu".into(),
            runtime: "qemu-redroid".into(),
            adb_serial: "127.0.0.1:6300".into(),
            country: "VN".into(),
            locale: "vi-VN".into(),
            timezone: "Asia/Ho_Chi_Minh".into(),
            carrier: "Viettel".into(),
            proxy: String::new(),
            state: "booting".into(),
            muted: false,
            rest_mode: false,
            folder: String::new(),
            tags: "[]".into(),
            notes: String::new(),
            gps_lat: 21.0285,
            gps_lon: 105.8542,
            sim_json: "{}".into(),
            proxy_rotation: "[]".into(),
            arm_mode: "ndk-arm64".into(),
            uptime_days: 18,
            created_at: String::new(),
            updated_at: String::new(),
            boot_progress: 0,
            boot_stage: String::new(),
        };
        let sig1 = compute_identity_signature(&tmp, &phone);
        let sig2 = compute_identity_signature(&tmp, &phone);
        assert_eq!(sig1, sig2);
        assert_eq!(sig1.len(), 16);
        phone.preset = "poco-f6".into();
        assert_ne!(sig1, compute_identity_signature(&tmp, &phone));

        let batch = build_redroid_post_boot_batch_script(&tmp, &phone, Some(28100), 64);
        assert!(batch.contains("$RP ro.debuggable '0'"));
        assert!(batch.contains("$RP ro.secure '1'"));
        assert!(batch.contains("$RP ro.hardware 'qcom'"));
        assert!(batch.contains("$RP ro.boot.verifiedbootstate 'green'"));
        assert!(batch.contains("$RP -n gsm.sim.state 'LOADED'"));
        assert!(batch.contains("bluetooth_address"));
        assert!(batch.contains("stay_on_while_plugged_in 0"));
        assert!(batch.contains("adb_enabled 0"));
        assert!(batch.contains("bluetooth_on 1"));
        assert!(batch.contains("cmd bluetooth_manager enable"));
        assert!(batch.contains("private_dns_mode off"));
        assert!(batch.contains("disable_ipv6"));
        assert!(batch.contains("tcp_fastopen"));
        assert!(batch.contains("http_proxy '127.0.0.1:28100'"));
        assert!(batch.contains("nohup sh /data/local/tmp/ah_wifi_setup.sh </dev/null"));
        assert!(batch.contains("/sys/class/power_supply"));
        assert!(batch.contains("\"64\""));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
