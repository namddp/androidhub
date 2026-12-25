use crate::{adb, db, phones, proxies, qemu_runner};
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
    let mut args = vec![
        "-s".to_string(),
        serial.to_string(),
        "--max-size=1024".to_string(),
        "--max-fps=30".to_string(),
        "--video-bit-rate=4M".to_string(),
        "--window-title".to_string(),
        title.to_string(),
        "--window-width".to_string(),
        "380".to_string(),
        "--stay-awake".to_string(),
    ];
    if no_audio {
        args.push("--no-audio".to_string());
    } else {
        // Redroid Android 14 ships AAC/FLAC encoders (not Opus); scrcpy 5.x defaults to Opus and crashes without this.
        args.push("--audio-codec=aac".to_string());
    }
    args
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
    let vm_env = qemu_runner::inspect_vm_environment();
    let scrcpy = if vm_env.scrcpy_ready {
        PathBuf::from(vm_env.scrcpy_path)
    } else {
        return Err("Chưa tìm thấy scrcpy.exe trong L:\\AndroidHubData\\bin".to_string());
    };

    let primary_args = build_scrcpy_args(serial, title, no_audio);
    let (pid, early_err) = spawn_scrcpy_once(&scrcpy, &primary_args)?;
    if early_err.is_none() && pid > 0 {
        return Ok(pid);
    }
    if !no_audio {
        // Automatic fallback to --no-audio (e.g. Android < 11 or audio HAL error)
        let fallback_args = build_scrcpy_args(serial, title, true);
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
    if let Some(old_pid) = running_viewers.lock().unwrap().remove(phone_id) {
        adb::kill_pid(old_pid);
    }
    let pid = launch_scrcpy_window_opts(serial, title, no_audio)?;
    running_viewers.lock().unwrap().insert(phone_id.to_string(), pid);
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
    display_id: &'static str,
    flavor: &'static str,
    incremental: &'static str,
    sec_patch: &'static str,
    baseband: &'static str,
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
            soc_mfg: "Qualcomm",
            soc_model: "SM8635",
            fingerprint: "POCO/peridot_global/peridot:15/AQ3A.240912.001/OS2.0.102.0.VNPMIXM:user/release-keys",
            description: "peridot_global-user 15 AQ3A.240912.001 OS2.0.102.0.VNPMIXM release-keys",
            display_id: "AQ3A.240912.001",
            flavor: "peridot_global-user",
            incremental: "OS2.0.102.0.VNPMIXM",
            sec_patch: "2025-04-01",
            baseband: ".1-00137-PINEAPPLE_GEN_PACK-1.58652.8.62031.3",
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
            soc_mfg: "Qualcomm",
            soc_model: "SM8550",
            fingerprint: "samsung/dm3qxxx/dm3q:15/AP3A.240905.015.A2/S918BXXU8DYD9:user/release-keys",
            description: "dm3qxxx-user 15 AP3A.240905.015.A2 S918BXXU8DYD9 release-keys",
            display_id: "AP3A.240905.015.A2",
            flavor: "dm3qxxx-user",
            incremental: "S918BXXU8DYD9",
            sec_patch: "2025-04-01",
            baseband: "S918BXXU8DYD9",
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
            soc_mfg: "Qualcomm",
            soc_model: "SM7225",
            fingerprint: "samsung/a52xqxx/a52xq:15/AP3A.240905.015.A2/A526BXXS9GYC1:user/release-keys",
            description: "a52xqxx-user 15 AP3A.240905.015.A2 A526BXXS9GYC1 release-keys",
            display_id: "AP3A.240905.015.A2",
            flavor: "a52xqxx-user",
            incremental: "A526BXXS9GYC1",
            sec_patch: "2025-03-01",
            baseband: "A526BXXS9GYC1",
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

fn apply_identity_with_resetprop(
    data_root: &Path,
    serial: &str,
    phone: &phones::PhoneProfile,
) -> Result<bool, String> {
    let adb_bin = adb::find_adb()?;
    let mut root_cmd = adb::hidden_command(&adb_bin);
    root_cmd.args(["-s", serial, "root"]);
    let _ = adb::run_command_with_timeout(&mut root_cmd, 10);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    if serial.contains(':') {
        let mut reconn = adb::hidden_command(&adb_bin);
        reconn.args(["connect", serial]);
        let _ = adb::run_command_with_timeout(&mut reconn, 5);
        std::thread::sleep(std::time::Duration::from_millis(600));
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

    let mut push_rp = adb::hidden_command(&adb_bin);
    push_rp.args([
        "-s",
        serial,
        "push",
        &resetprop_local.to_string_lossy(),
        "/data/local/tmp/resetprop",
    ]);
    let rp_out = adb::run_command_with_timeout(&mut push_rp, 15)?;
    if !rp_out.status.success() {
        return Err(format!(
            "Không đẩy được resetprop vào máy: {}",
            String::from_utf8_lossy(&rp_out.stderr).trim()
        ));
    }

    let p = get_preset_props(&phone.preset);
    let mut lines = Vec::new();
    lines.push("#!/system/bin/sh".to_string());
    lines.push("RP=/data/local/tmp/resetprop".to_string());
    lines.push("chmod 755 $RP".to_string());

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

    let is_redroid = phone.runtime == "qemu-redroid";
    let mut static_kv: Vec<(&str, &str)> = vec![
        ("ro.product.board", p.board),
        ("ro.board.platform", p.platform),
        ("ro.soc.manufacturer", p.soc_mfg),
        ("ro.soc.model", p.soc_model),
        ("ro.build.characteristics", "default"),
        ("ro.build.description", p.description),
        ("ro.build.display.id", p.display_id),
        ("ro.build.id", p.display_id),
        ("ro.build.flavor", p.flavor),
        ("ro.build.product", p.device),
        ("ro.build.type", "user"),
        ("ro.build.tags", "release-keys"),
        ("ro.build.version.incremental", p.incremental),
        ("ro.build.version.security_patch", p.sec_patch),
        ("ro.debuggable", "0"),
        ("ro.secure", "1"),
        ("gsm.version.baseband", p.baseband),
        ("gsm.version.ril-impl", "Qualcomm RIL 1.0"),
    ];
    if !is_redroid {
        // Keep ro.hardware.egl=emulation & gralloc/vulkan=ranchu so RenderThread stays 100% stable on AVD
        static_kv.extend([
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
    lines.push("$RP gsm.sim.state 'READY'".to_string());
    lines.push(format!("$RP gsm.sim.operator.alpha '{sim_op}'"));
    lines.push(format!("$RP gsm.operator.alpha '{sim_op}'"));
    lines.push(format!("$RP gsm.sim.operator.numeric '{mcc}{mnc}'"));
    lines.push(format!("$RP gsm.operator.numeric '{mcc}{mnc}'"));
    lines.push(format!("$RP gsm.sim.operator.iso-country '{iso}'"));
    lines.push(format!("$RP gsm.operator.iso-country '{iso}'"));
    if is_redroid {
        let _ = sync_gralloc_gbm_patch_if_needed(&adb_bin, serial);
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
    lines.push(format!("settings put global boot_count '{}'", up.boot_count));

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
        // Restore /dev/input/event* nodes wiped by redroid.common.rc early-init so virtio-multitouch works with ah-touch!
        lines.push("mkdir -p /dev/input".to_string());
        lines.push("for d in /sys/class/input/event*; do n=$(basename \"$d\"); dev=$(cat \"$d/dev\" 2>/dev/null); maj=${dev%:*}; min=${dev#*:}; [ -n \"$maj\" ] && [ ! -e \"/dev/input/$n\" ] && mknod \"/dev/input/$n\" c \"$maj\" \"$min\" && chmod 660 \"/dev/input/$n\"; done".to_string());
    }
    lines.push(format!("settings put global device_name '{}'", p.display_name));

    let local_script = data_root
        .join("phones")
        .join(&phone.id)
        .join("apply_identity.sh");
    if let Some(parent) = local_script.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let content = lines.join("\n") + "\n";
    std::fs::write(&local_script, content).map_err(|e| e.to_string())?;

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

    if !digits_only.is_empty() && serial.starts_with("emulator-") {
        let mut phone_cmd = adb::hidden_command(&adb_bin);
        phone_cmd.args(["-s", serial, "emu", "phonenumber", &digits_only]);
        let _ = adb::run_command_with_timeout(&mut phone_cmd, 8);
    }

    // Soft-restart zygote once so Build.MODEL / Build.BRAND / Build.MANUFACTURER propagate to Java apps
    adb::adb_shell_timeout(serial, &["setprop", "ctl.restart", "zygote"], 10)?;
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
         RP=/data/local/tmp/resetprop\n\
         $RP -n gsm.sim.state 'READY'\n\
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
         $RP ro.kernel.qemu '0'\n\
         $RP ro.boot.qemu '0'\n\
         $RP ro.kernel.android.qemud '0'\n\
         $RP --delete ro.boot.qemu.avd_name 2>/dev/null || true\n\
         $RP --delete ro.boot.qemu.gltransport.name 2>/dev/null || true\n\
         $RP --delete init.svc.goldfish-logcat 2>/dev/null || true\n\
         {avd_stabilizer}",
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
/// - Discharges naturally until <= 15%, then plugs in AC charger (`ac=1`, `status=2`).
/// - Charges naturally until >= 95%, then unplugs (`ac=0`, `status=3`) and repeats forever.
pub fn build_battery_daemon_script(initial_level: u8) -> String {
    let lvl = initial_level.clamp(15, 95);
    let init_charging = if lvl <= 15 { 1 } else { 0 };
    format!(
        "#!/system/bin/sh\n\
         PIDFILE=/data/local/tmp/ah_battery_sim.pid\n\
         if [ -f \"$PIDFILE\" ]; then\n\
           OLD=$(cat \"$PIDFILE\" 2>/dev/null)\n\
           [ -n \"$OLD\" ] && kill \"$OLD\" 2>/dev/null || true\n\
         fi\n\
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
           apply_batt {lvl} {init_charging}\n\
           dumpsys battery 2>/dev/null | grep -q \"level: {lvl}\" && break\n\
           sleep 1\n\
         done\n\
         nohup sh -c '\n\
           echo $$ > /data/local/tmp/ah_battery_sim.pid\n\
           LVL={lvl}\n\
           CHG={init_charging}\n\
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
         ' >/dev/null 2>&1 &\n"
    )
}

/// Generates a real virtual Wi-Fi AP (`hostapd` on `wlan1` + `dnsmasq` DHCP + `iptables` NAT to `eth0`)
/// and connects Android's real `WifiManager` on `wlan0` (`mac80211_hwsim`).
pub fn build_redroid_wifi_script(phone: &phones::PhoneProfile) -> String {
    let tag: String = phone
        .id
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(4)
        .collect::<String>()
        .to_uppercase();
    let tag = if tag.len() == 4 { tag } else { "A4F2".to_string() };
    let prefix = match phone.country.to_uppercase().as_str() {
        "JP" => "NTT-FLETS-5G",
        "VN" => "VNPT-5G",
        "US" => "Xfinity-5G",
        "KR" => "KT_GiGA_5G",
        "GB" | "UK" => "BT-Hub6",
        "DE" => "FRITZBox-5G",
        "SG" => "Singtel-5G",
        _ => "TP-Link_5G",
    };
    let ssid = format!("{prefix}-{tag}");
    let pass = format!("AhWiFi{tag}2026");
    let b1 = 0x20u8 | (phone.id.bytes().nth(0).unwrap_or(0x4a) & 0x0e);
    let b2 = phone.id.bytes().nth(1).unwrap_or(0x88);
    let b3 = phone.id.bytes().nth(2).unwrap_or(0x3c);
    let b4 = phone.id.bytes().nth(3).unwrap_or(0x91);
    let bssid = format!("02:{b1:02x}:{b2:02x}:{b3:02x}:{b4:02x}:01");

    format!(
        "#!/system/bin/sh\n\
         [ -x /vendor/bin/hw/hostapd ] || exit 0\n\
         ip link show wlan1 >/dev/null 2>&1 || exit 0\n\
         killall hostapd 2>/dev/null || true\n\
         if [ -f /data/local/tmp/ah_dnsmasq.pid ]; then kill $(cat /data/local/tmp/ah_dnsmasq.pid) 2>/dev/null || true; fi\n\
         cat > /data/local/tmp/ah_hostapd.conf << 'EOF_HAPD'\n\
interface=wlan1\n\
driver=nl80211\n\
bssid={bssid}\n\
ssid={ssid}\n\
hw_mode=g\n\
channel=6\n\
ieee80211n=1\n\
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
         ip addr replace 192.168.43.1/24 dev wlan1 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv4/ip_forward 2>/dev/null || true\n\
         echo 1 > /proc/sys/net/ipv4/conf/all/arp_ignore 2>/dev/null || true\n\
         echo 2 > /proc/sys/net/ipv4/conf/all/arp_announce 2>/dev/null || true\n\
         echo 0 > /proc/sys/net/ipv4/conf/all/rp_filter 2>/dev/null || true\n\
         echo 0 > /proc/sys/net/ipv4/conf/wlan0/rp_filter 2>/dev/null || true\n\
         echo 0 > /proc/sys/net/ipv4/conf/wlan1/rp_filter 2>/dev/null || true\n\
         /vendor/bin/hw/hostapd -B /data/local/tmp/ah_hostapd.conf >/data/local/tmp/ah_hostapd.log 2>&1 || true\n\
         sleep 1\n\
         ip addr replace 192.168.43.1/24 dev wlan1 2>/dev/null || true\n\
         /system/bin/dnsmasq --interface=wlan1 --bind-interfaces --listen-address=192.168.43.1 --dhcp-range=192.168.43.10,192.168.43.50,255.255.255.0,12h --dhcp-option=3,192.168.43.1 --dhcp-option=6,8.8.8.8,1.1.1.1 --dhcp-leasefile=/data/local/tmp/ah_dhcp.leases --pid-file=/data/local/tmp/ah_dnsmasq.pid 2>/dev/null || true\n\
         iptables -t nat -C POSTROUTING -s 192.168.43.0/24 -o eth0 -j MASQUERADE 2>/dev/null || iptables -t nat -A POSTROUTING -s 192.168.43.0/24 -o eth0 -j MASQUERADE 2>/dev/null || true\n\
         iptables -C FORWARD -i wlan1 -o eth0 -j ACCEPT 2>/dev/null || iptables -A FORWARD -i wlan1 -o eth0 -j ACCEPT 2>/dev/null || true\n\
         iptables -C FORWARD -i eth0 -o wlan1 -m state --state RELATED,ESTABLISHED -j ACCEPT 2>/dev/null || iptables -A FORWARD -i eth0 -o wlan1 -m state --state RELATED,ESTABLISHED -j ACCEPT 2>/dev/null || true\n\
         ip rule add pref 500 to 10.0.2.0/24 lookup main 2>/dev/null || true\n\
         ip rule add pref 600 to 192.168.43.0/24 lookup main 2>/dev/null || true\n\
         ip rule add pref 25000 lookup main 2>/dev/null || true\n\
         cmd wifi set-wifi-enabled enabled >/dev/null 2>&1 || true\n\
         sleep 2\n\
         cmd wifi connect-network '{ssid}' wpa2 '{pass}' >/dev/null 2>&1 || true\n"
    )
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
            "chmod 0644 /vendor/lib64/hw/gralloc.gbm.so && chown root:root /vendor/lib64/hw/gralloc.gbm.so && sync && setprop ctl.restart vendor.gralloc-2-0",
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
/// 2. Online-grows `/dev/vda` ext4 via a temporary mount point (needed because initrd hides `/mnt/upper` on `switch_root`).
/// 3. Binds the virtual Cuttlefish AIDL RIL modem and restarts `vendor.ril-daemon`.
pub fn build_redroid_post_boot_cmd() -> &'static str {
    "chmod 0666 /dev/dma_heap/system 2>/dev/null || true; \
     if [ -x /system/bin/resize2fs ]; then \
       for dev in /dev/vda /dev/block/vda; do \
         if [ -b \"$dev\" ]; then \
           mkdir -p /mnt/ah_grow 2>/dev/null || true; \
           if mount -t ext4 \"$dev\" /mnt/ah_grow 2>/dev/null; then \
             /system/bin/resize2fs \"$dev\" >/dev/null 2>&1 || true; \
             umount /mnt/ah_grow 2>/dev/null || true; \
           else \
             /system/bin/resize2fs \"$dev\" >/dev/null 2>&1 || true; \
           fi; \
           rmdir /mnt/ah_grow 2>/dev/null || true; \
           break; \
         fi; \
       done; \
     fi; \
     [ -x /vendor/bin/ah_setup_modem.sh ] && /vendor/bin/ah_setup_modem.sh; \
     setprop vendor.qemu.vport.modem /dev/ah_modem; \
     setprop ctl.restart vendor.ril-daemon"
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
    let restarted = apply_identity_with_resetprop(data_root, &serial, phone)?;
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

#[allow(clippy::too_many_arguments)]
pub fn spawn_boot_provisioner(
    data_root: PathBuf,
    db_arc: Arc<Mutex<Connection>>,
    running_viewers: Arc<Mutex<HashMap<String, u32>>>,
    phone: phones::PhoneProfile,
    local_proxy_port: Option<u16>,
    open_scrcpy: bool,
    cancel: Arc<AtomicBool>,
) {
    tokio::spawn(async move {
        let mut online_serial = None;
        for _ in 0..90 {
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let rt = phone.runtime.clone();
            let stored = phone.adb_serial.clone();
            let poll = tokio::task::spawn_blocking(move || {
                let s = adb::resolve_online_serial(&rt, &stored).ok()?;
                let booted = adb::adb_shell_timeout(&s, &["getprop", "sys.boot_completed"], 6).ok()?;
                if booted.trim() == "1" {
                    Some(s)
                } else {
                    None
                }
            })
            .await
            .ok()
            .flatten();

            if let Some(s) = poll {
                online_serial = Some(s);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }

        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let Some(serial) = online_serial else {
            return;
        };

        let dr = data_root.clone();
        let s_clone = serial.clone();
        let p_clone = phone.clone();
        let apply_res = tokio::task::spawn_blocking(move || {
            apply_identity_with_resetprop(&dr, &s_clone, &p_clone)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        if cancel.load(Ordering::SeqCst) {
            return;
        }

        match apply_res {
            Ok(true) => {
                // Wait briefly for zygote teardown, then poll launcher/systemui/phone until UI is back
                for _ in 0..4 {
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                for _ in 0..25 {
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    let s2 = serial.clone();
                    let ready = tokio::task::spawn_blocking(move || {
                        let ui = adb::adb_shell_timeout(
                            &s2,
                            &["pidof", "com.android.launcher3", "com.android.systemui", "com.android.phone"],
                            5,
                        )
                        .unwrap_or_default();
                        !ui.trim().is_empty()
                    })
                    .await
                    .unwrap_or(false);
                    if ready {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Ok(false) => {}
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
            return;
        }

        let dr2 = data_root.clone();
        let s3 = serial.clone();
        let p2 = phone.clone();
        let _ = tokio::task::spawn_blocking(move || {
            use rand::Rng;
            reapply_post_zygote_sim_props(&dr2, &s3, &p2);
            let _ = adb::adb_set_gps(&s3, p2.gps_lat, p2.gps_lon);
            let _ = adb::adb_set_timezone(&s3, &p2.timezone);

            // Ensure SetupWizard never blocks homescreen / CH Play
            let _ = adb::adb_shell_timeout(&s3, &["settings", "put", "global", "device_provisioned", "1"], 6);
            let _ = adb::adb_shell_timeout(&s3, &["settings", "put", "secure", "user_setup_complete", "1"], 6);

            // Launch realistic dynamic battery simulation (random 15%-95%, auto-charge <=15% -> unplug >=95%)
            let init_batt: u8 = rand::rng().random_range(15..=95);
            let batt_script = build_battery_daemon_script(init_batt);
            push_and_run_script(&dr2, &p2.id, &s3, "ah_battery_sim.sh", &batt_script, 12);

            // On qemu-redroid, grow ext4 online if qcow2 was expanded to 16G, ensure /dev/dma_heap/system
            // permissions for 64-bit Codec2, bind Cuttlefish AIDL RIL modem, and start virtual Wi-Fi AP.
            if p2.runtime == "qemu-redroid" {
                let _ = adb::adb_shell_timeout(&s3, &[build_redroid_post_boot_cmd()], 20);
                let wifi_script = build_redroid_wifi_script(&p2);
                push_and_run_script(&dr2, &p2.id, &s3, "ah_wifi_setup.sh", &wifi_script, 15);
            } else if s3.starts_with("emulator-") {
                if let Ok(adb_bin) = adb::find_adb() {
                    let bars: u8 = rand::rng().random_range(1..=4);
                    let mut cmd = adb::hidden_command(&adb_bin);
                    cmd.args(["-s", &s3, "emu", "gsm", "signal-profile", &bars.to_string()]);
                    let _ = adb::run_command_with_timeout(&mut cmd, 6);
                }
            }

            let _ = adb::adb_shell_timeout(
                &s3,
                &["settings", "put", "global", "window_animation_scale", "0.5"],
                6,
            );
            let _ = adb::adb_shell_timeout(
                &s3,
                &["settings", "put", "global", "transition_animation_scale", "0.5"],
                6,
            );
            let _ = adb::adb_shell_timeout(
                &s3,
                &["settings", "put", "global", "animator_duration_scale", "0.5"],
                6,
            );
            let _ = adb::adb_shell_timeout(
                &s3,
                &["settings", "put", "global", "stay_on_while_plugged_in", "3"],
                6,
            );
            if let Some(port) = local_proxy_port {
                let _ = adb::adb_shell_timeout(
                    &s3,
                    &["settings", "put", "global", "http_proxy", &format!("127.0.0.1:{port}")],
                    6,
                );
                let _ = adb::adb_shell_timeout(
                    &s3,
                    &["settings", "put", "global", "private_dns_mode", "off"],
                    6,
                );
            }
        })
        .await;

        if cancel.load(Ordering::SeqCst) {
            return;
        }

        if open_scrcpy {
            let title = format!("{} [{}]", phone.name, phone.preset);
            let rv = running_viewers.clone();
            let pid_s = phone.id.clone();
            let ser_s = serial.clone();
            let muted = phone.muted;
            let scrcpy_res = tokio::task::spawn_blocking(move || {
                launch_scrcpy_for_phone_opts(&rv, &pid_s, &ser_s, &title, muted)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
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
        }

        if !cancel.load(Ordering::SeqCst) {
            if let Ok(conn) = db_arc.lock() {
                let _ = phones::set_phone_state(&conn, &phone.id, "running");
                db::log_event(
                    &conn,
                    "INFO",
                    "phone",
                    &format!("Phone '{}' ({}) provisioned & running on {serial}", phone.name, phone.preset),
                );
            }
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
    fn scrcpy_args_use_aac_and_safe_max_size() {
        let args = build_scrcpy_args("127.0.0.1:6300", "POCO-F6-2 [poco-f6]", false);
        assert!(args.contains(&"--audio-codec=aac".to_string()));
        assert!(!args.contains(&"--no-audio".to_string()));
        assert!(args.contains(&"--max-size=1024".to_string()));
        assert!(args.contains(&"--max-fps=30".to_string()));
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
        assert!(s.contains("LVL=52"));
        assert!(s.contains("CHG=0"));
        assert!(s.contains("-le 15"));
        assert!(s.contains("-ge 95"));
        assert!(s.contains("dumpsys battery set present 1"));
        assert!(s.contains("dumpsys battery set health 2"));
        assert!(s.contains("grep -q \"level: 52\""));

        let s_low = build_battery_daemon_script(10);
        assert!(s_low.contains("LVL=15"));
        assert!(s_low.contains("CHG=1"));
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
        };
        let w = build_redroid_wifi_script(&phone);
        assert!(w.contains("ssid=NTT-FLETS-5G-1688"));
        assert!(w.contains("interface=wlan1"));
        assert!(w.contains("/vendor/bin/hw/hostapd"));
        assert!(w.contains("/system/bin/dnsmasq"));
        assert!(w.contains("MASQUERADE"));
        assert!(w.contains("cmd wifi connect-network 'NTT-FLETS-5G-1688' wpa2"));
    }
}
