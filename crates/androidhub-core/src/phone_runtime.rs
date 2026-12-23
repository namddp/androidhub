use crate::{adb, phones, proxies, qemu_runner};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashMap;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub fn pick_free_port(start: u16) -> u16 {
    for p in start..(start + 200) {
        if TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return p;
        }
    }
    start
}

pub fn parse_proxy_url(raw: &str) -> Option<(String, String, u16)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (proto, rest) = if let Some(r) = s.strip_prefix("socks5://") {
        ("socks5".to_string(), r)
    } else if let Some(r) = s.strip_prefix("http://") {
        ("http".to_string(), r)
    } else {
        ("http".to_string(), s)
    };
    let host_part = rest.rsplit('@').next().unwrap_or(rest);
    let (host, port_str) = host_part.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    Some((proto, host.to_string(), port))
}

pub fn start_singbox_for_phone(
    data_root: &PathBuf,
    conn: &Connection,
    phone: &phones::PhoneProfile,
    running_proxies: &mut HashMap<String, u32>,
) -> Result<Option<u16>, String> {
    if phone.proxy.trim().is_empty() {
        return Ok(None);
    }
    let vm_env = qemu_runner::inspect_vm_environment();
    if !vm_env.singbox_ready {
        return Ok(None);
    }
    let Some((proto, host, port)) = parse_proxy_url(&phone.proxy) else {
        return Ok(None);
    };

    let (username, password) = proxies::list_proxies(conn)
        .unwrap_or_default()
        .into_iter()
        .find(|px| px.host == host && px.port == port)
        .map(|px| {
            let pw: String = conn
                .query_row(
                    "SELECT value FROM proxy_secrets WHERE account = ?1",
                    [&px.id],
                    |r| r.get(0),
                )
                .unwrap_or_default();
            (px.username, pw)
        })
        .unwrap_or_default();

    let local_port = pick_free_port(28100);
    let cfg_path = data_root
        .join("phones")
        .join(&phone.id)
        .join("sing-box.json");
    proxies::build_singbox_config(&cfg_path, local_port, &proto, &host, port, &username, &password)?;

    if let Some(old_pid) = running_proxies.remove(&phone.id) {
        adb::kill_pid(old_pid);
    }
    let sb_exe = PathBuf::from(vm_env.singbox_path);
    let child = adb::hidden_command(&sb_exe)
        .args(["run", "-c", &cfg_path.to_string_lossy()])
        .spawn()
        .map_err(|e| format!("Không chạy được sing-box: {e}"))?;
    running_proxies.insert(phone.id.clone(), child.id());
    Ok(Some(local_port))
}

pub fn launch_scrcpy_window(serial: &str, title: &str) -> Result<u32, String> {
    let vm_env = qemu_runner::inspect_vm_environment();
    let scrcpy = if vm_env.scrcpy_ready {
        PathBuf::from(vm_env.scrcpy_path)
    } else {
        return Err("Chưa tìm thấy scrcpy.exe trong F:\\AndroidHubData\\bin".to_string());
    };
    let mut cmd = std::process::Command::new(scrcpy);
    cmd.args([
        "-s",
        serial,
        "--window-title",
        title,
        "--window-width",
        "370",
        "--stay-awake",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("Không mở được cửa sổ scrcpy: {e}"))?;
    Ok(child.id())
}

fn preset_spoof_props(preset: &str) -> Vec<(&'static str, &'static str)> {
    match preset {
        "poco-f6" => vec![
            ("ro.product.manufacturer", "Xiaomi"),
            ("ro.product.system.manufacturer", "Xiaomi"),
            ("ro.product.vendor.manufacturer", "Xiaomi"),
            ("ro.product.odm.manufacturer", "Xiaomi"),
            ("ro.product.product.manufacturer", "Xiaomi"),
            ("ro.product.system_ext.manufacturer", "Xiaomi"),
            ("ro.product.brand", "POCO"),
            ("ro.product.system.brand", "POCO"),
            ("ro.product.vendor.brand", "POCO"),
            ("ro.product.odm.brand", "POCO"),
            ("ro.product.product.brand", "POCO"),
            ("ro.product.system_ext.brand", "POCO"),
            ("ro.product.model", "24069PC21G"),
            ("ro.product.system.model", "24069PC21G"),
            ("ro.product.vendor.model", "24069PC21G"),
            ("ro.product.odm.model", "24069PC21G"),
            ("ro.product.product.model", "24069PC21G"),
            ("ro.product.system_ext.model", "24069PC21G"),
            ("ro.product.device", "peridot"),
            ("ro.product.vendor.device", "peridot"),
            ("ro.product.name", "peridot_global"),
            ("ro.product.vendor.name", "peridot_global"),
            ("ro.product.board", "peridot"),
            ("ro.board.platform", "pineapple"),
            ("ro.hardware", "qcom"),
            ("ro.hardware.egl", "adreno"),
            ("ro.hardware.vulkan", "adreno"),
            ("ro.build.fingerprint", "POCO/peridot_global/peridot:14/UKQ1.240116.001/V816.0.12.0.UNPMIXM:user/release-keys"),
            ("ro.product.build.fingerprint", "POCO/peridot_global/peridot:14/UKQ1.240116.001/V816.0.12.0.UNPMIXM:user/release-keys"),
            ("ro.system.build.fingerprint", "POCO/peridot_global/peridot:14/UKQ1.240116.001/V816.0.12.0.UNPMIXM:user/release-keys"),
            ("ro.vendor.build.fingerprint", "POCO/peridot_global/peridot:14/UKQ1.240116.001/V816.0.12.0.UNPMIXM:user/release-keys"),
            ("ro.build.type", "user"),
            ("ro.build.tags", "release-keys"),
            ("ro.debuggable", "0"),
            ("gsm.version.baseband", ".1-00137-PINEAPPLE_GEN_PACK-1.58652.8.62031.3"),
            ("gsm.version.ril-impl", "Qualcomm RIL 1.0"),
        ],
        "lab-d" => vec![
            ("ro.product.manufacturer", "samsung"),
            ("ro.product.brand", "samsung"),
            ("ro.product.model", "SM-S918B"),
            ("ro.product.device", "dm3q"),
            ("ro.product.name", "dm3qxxx"),
            ("ro.board.platform", "kalama"),
            ("ro.hardware", "qcom"),
            ("ro.build.type", "user"),
            ("ro.build.tags", "release-keys"),
            ("ro.debuggable", "0"),
        ],
        _ => vec![
            ("ro.product.manufacturer", "samsung"),
            ("ro.product.brand", "samsung"),
            ("ro.product.model", "SM-A526B"),
            ("ro.product.device", "a52xq"),
            ("ro.product.name", "a52xqxx"),
            ("ro.board.platform", "lito"),
            ("ro.hardware", "qcom"),
            ("ro.build.fingerprint", "samsung/a52xqxx/a52xq:14/UP1A.231005.007/A526BXXS8GXE1:user/release-keys"),
            ("ro.build.type", "user"),
            ("ro.build.tags", "release-keys"),
            ("ro.debuggable", "0"),
        ],
    }
}

fn apply_identity_with_resetprop(serial: &str, phone: &phones::PhoneProfile) {
    let Ok(adb_bin) = adb::find_adb() else {
        return;
    };
    let _ = adb::hidden_command(&adb_bin).args(["-s", serial, "root"]).output();
    std::thread::sleep(std::time::Duration::from_millis(800));

    let resetprop_local = PathBuf::from(r"F:\AndroidHubData\bin\resetprop");
    if resetprop_local.exists() {
        let _ = adb::hidden_command(&adb_bin)
            .args(["-s", serial, "push", &resetprop_local.to_string_lossy(), "/data/local/tmp/resetprop"])
            .output();
        let _ = adb::adb_shell(serial, &["chmod", "755", "/data/local/tmp/resetprop"]);

        let mut cmds = Vec::new();
        for (k, v) in preset_spoof_props(&phone.preset) {
            cmds.push(format!("/data/local/tmp/resetprop -n {k} '{v}'"));
        }

        // Apply SIM & serial from phone profile
        let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
        let sim_op = sim.get("operator_name").and_then(|v| v.as_str()).unwrap_or(&phone.carrier);
        let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or("440");
        let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or("10");
        let iso = phone.country.to_lowercase();
        let dev_serial = sim.get("serial").and_then(|v| v.as_str()).unwrap_or("");
        if !dev_serial.is_empty() {
            cmds.push(format!("/data/local/tmp/resetprop -n ro.serialno '{dev_serial}'"));
            cmds.push(format!("/data/local/tmp/resetprop -n ro.boot.serialno '{dev_serial}'"));
        }
        cmds.push(format!("/data/local/tmp/resetprop -n persist.sys.locale '{}'", phone.locale));
        cmds.push(format!("/data/local/tmp/resetprop -n persist.sys.timezone '{}'", phone.timezone));
        cmds.push("/data/local/tmp/resetprop -n gsm.sim.state 'READY'".to_string());
        cmds.push(format!("/data/local/tmp/resetprop -n gsm.sim.operator.alpha '{sim_op}'"));
        cmds.push(format!("/data/local/tmp/resetprop -n gsm.operator.alpha '{sim_op}'"));
        cmds.push(format!("/data/local/tmp/resetprop -n gsm.sim.operator.numeric '{mcc}{mnc}'"));
        cmds.push(format!("/data/local/tmp/resetprop -n gsm.operator.numeric '{mcc}{mnc}'"));
        cmds.push(format!("/data/local/tmp/resetprop -n gsm.sim.operator.iso-country '{iso}'"));
        cmds.push(format!("/data/local/tmp/resetprop -n gsm.operator.iso-country '{iso}'"));

        let script = cmds.join("; ");
        let _ = adb::adb_shell(serial, &["sh", "-c", &script]);

        let device_display_name = match phone.preset.as_str() {
            "poco-f6" => "POCO F6",
            "lab-d" => "Galaxy S23 Ultra",
            _ => "Galaxy A52 5G",
        };
        let _ = adb::adb_shell(serial, &["settings", "put", "global", "device_name", device_display_name]);
        let _ = adb::adb_shell(serial, &["am", "force-stop", "com.android.settings"]);
    }
}

pub fn spawn_boot_provisioner(
    db: Arc<Mutex<Connection>>,
    running_viewers: Arc<Mutex<HashMap<String, u32>>>,
    phone: phones::PhoneProfile,
    local_proxy_port: Option<u16>,
    open_scrcpy: bool,
) {
    tokio::spawn(async move {
        let mut online_serial = None;
        for _ in 0..90 {
            if let Ok(s) = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial) {
                if let Ok(booted) = adb::adb_shell(&s, &["getprop", "sys.boot_completed"]) {
                    if booted.trim() == "1" {
                        online_serial = Some(s);
                        break;
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }

        let Some(serial) = online_serial else {
            return;
        };

        // 1. Apply hardware/fingerprint/SIM identity via resetprop
        apply_identity_with_resetprop(&serial, &phone);

        // 2. Apply GPS, timezone, realistic battery level, smoothness tweaks, and local sing-box proxy
        let _ = adb::adb_set_gps(&serial, phone.gps_lat, phone.gps_lon);
        let _ = adb::adb_set_timezone(&serial, &phone.timezone);
        let batt_level = 35 + (phone.id.bytes().next().unwrap_or(17) % 50) as u8;
        let _ = adb::adb_shell(&serial, &["dumpsys", "battery", "set", "ac", "0"]);
        let _ = adb::adb_shell(&serial, &["dumpsys", "battery", "set", "usb", "0"]);
        let _ = adb::adb_shell(&serial, &["dumpsys", "battery", "set", "level", &batt_level.to_string()]);
        let _ = adb::adb_shell(&serial, &["settings", "put", "global", "window_animation_scale", "0.5"]);
        let _ = adb::adb_shell(&serial, &["settings", "put", "global", "transition_animation_scale", "0.5"]);
        let _ = adb::adb_shell(&serial, &["settings", "put", "global", "animator_duration_scale", "0.5"]);
        let _ = adb::adb_shell(&serial, &["settings", "put", "global", "stay_on_while_plugged_in", "3"]);

        if let Some(p) = local_proxy_port {
            let _ = adb::adb_shell(
                &serial,
                &["settings", "put", "global", "http_proxy", &format!("127.0.0.1:{p}")],
            );
        }

        if open_scrcpy {
            let title = format!("{} [{}]", phone.name, phone.preset);
            if let Ok(pid) = launch_scrcpy_window(&serial, &title) {
                if let Ok(mut map) = running_viewers.lock() {
                    map.insert(phone.id.clone(), pid);
                }
            }
        }

        if let Ok(conn) = db.lock() {
            let _ = phones::set_phone_state(&conn, &phone.id, "running");
        }
    });
}
