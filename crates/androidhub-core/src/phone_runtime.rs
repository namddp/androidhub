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

pub fn sync_avd_modem_operator(phone: &phones::PhoneProfile) {
    if phone.runtime != "avd" || phone.adb_serial.trim().is_empty() {
        return;
    }
    let Ok(user_profile) = std::env::var("USERPROFILE") else {
        return;
    };
    let modem_root = PathBuf::from(user_profile)
        .join(".android")
        .join("avd")
        .join(format!("{}.avd", phone.adb_serial))
        .join("modem_simulator");

    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let op_name = sim.get("operator_name").and_then(|v| v.as_str()).unwrap_or(&phone.carrier);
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

    let num_xml = modem_root
        .join("etc")
        .join("modem_simulator")
        .join("files")
        .join("numeric_operator.xml");
    if num_xml.exists() {
        let short_tag: String = op_name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<resources xmlns:xliff=\"urn:oasis:names:tc:xliff:document:1.2\">\n\
    <add-resource name=\"numeric_to_operator\" type=\"array\"/>\n\
    <string-array name=\"numeric_to_operator\">\n\
        <item numeric=\"310260\">{op_name}={short_tag}</item>\n\
        <item numeric=\"{mcc}{mnc}\">{op_name}={short_tag}</item>\n\
    </string-array>\n\
</resources>\n"
        );
        let _ = std::fs::write(num_xml, content);
    }

    let icc_xml = modem_root.join("iccprofile_for_sim0.xml");
    if let Ok(raw) = std::fs::read_to_string(&icc_xml) {
        let patched = patch_icc_profile_xml(&raw, &imsi, &iccid, mnc.len());
        let _ = std::fs::write(&icc_xml, patched);
    }
}

fn apply_identity_with_resetprop(data_root: &PathBuf, serial: &str, phone: &phones::PhoneProfile) -> bool {
    let Ok(adb_bin) = adb::find_adb() else {
        return false;
    };
    let _ = adb::hidden_command(&adb_bin).args(["-s", serial, "root"]).output();
    std::thread::sleep(std::time::Duration::from_millis(800));

    let resetprop_local = PathBuf::from(r"F:\AndroidHubData\bin\resetprop");
    if !resetprop_local.exists() {
        return false;
    }

    let _ = adb::hidden_command(&adb_bin)
        .args(["-s", serial, "push", &resetprop_local.to_string_lossy(), "/data/local/tmp/resetprop"])
        .output();

    let p = get_preset_props(&phone.preset);
    let mut lines = Vec::new();
    lines.push("#!/system/bin/sh".to_string());
    lines.push("RP=/data/local/tmp/resetprop".to_string());
    lines.push("chmod 755 $RP".to_string());

    let partitions = ["", ".system", ".vendor", ".odm", ".product", ".system_ext", ".bootimage", ".system_dlkm", ".vendor_dlkm"];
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

    // Keep ro.hardware.egl=emulation & gralloc/vulkan=ranchu so RenderThread stays 100% stable
    let static_kv = [
        ("ro.product.board", p.board),
        ("ro.board.platform", p.platform),
        ("ro.soc.manufacturer", p.soc_mfg),
        ("ro.soc.model", p.soc_model),
        ("ro.hardware", "qcom"),
        ("ro.hardware.egl", "emulation"),
        ("persist.graphics.egl", "emulation"),
        ("ro.hardware.gralloc", "ranchu"),
        ("ro.hardware.vulkan", "ranchu"),
        ("ro.boot.hardware.vulkan", "ranchu"),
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
    for (k, v) in static_kv {
        lines.push(format!("$RP {k} '{v}'"));
    }

    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let sim_op = sim.get("operator_name").and_then(|v| v.as_str()).unwrap_or(&phone.carrier);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let iso = phone.country.to_lowercase();
    let dev_serial = sim.get("serial").and_then(|v| v.as_str()).unwrap_or("AH7788991122");
    let msisdn = sim.get("msisdn").and_then(|v| v.as_str()).unwrap_or("819080566607");
    let digits_only: String = msisdn.chars().filter(|c| c.is_ascii_digit()).collect();

    // Remove remaining emulator / AVD identification traces (safe for GPU/RenderThread)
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
    if phone.arm_mode == "x86-only" {
        lines.push("$RP ro.enable.native.bridge.exec '0'".to_string());
    } else {
        lines.push("$RP ro.enable.native.bridge.exec '1'".to_string());
    }

    // Fake 8-core ARMv8 /proc/cpuinfo matching Snapdragon preset
    let cpu_part = match phone.preset.as_str() {
        "poco-f6" => "0xd80",
        "lab-d" => "0xd4e",
        _ => "0xd05",
    };
    lines.push("cat << 'EOF_CPU' > /data/local/tmp/fake_cpuinfo".to_string());
    for core in 0..8 {
        lines.push(format!("processor\t: {core}"));
        lines.push("BogoMIPS\t: 38.40".to_string());
        lines.push("Features\t: fp asimd evtstrm aes pmull sha1 sha2 crc32 atomics fphp asimdhp cpuid asimdrdm jscvt fcma lrcpc dcpop sha3 sm3 sm4 asimddp sha512 asimdfhm dit uscat ilrcpc flagm ssbs sb paca pacg dcpodp flagm2 frint i8mm bf16 dgh bti ecv afp".to_string());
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

    // Fake /proc/uptime random 10..30 days (with realistic hour/min offset + live ticker)
    let days = phone.uptime_days.clamp(10, 30) as u64;
    let extra_secs = ((phone.id.bytes().next().unwrap_or(5) as u64) * 1931) % 86400;
    let base_uptime_secs = days * 86400 + extra_secs;
    let boot_epoch = chrono::Utc::now().timestamp().saturating_sub(base_uptime_secs as i64);
    lines.push(format!("$RP persist.sys.boot.reason.history 'reboot,ota,{boot_epoch}'"));
    lines.push("if [ -f /data/local/tmp/uptime_ticker.pid ]; then kill $(cat /data/local/tmp/uptime_ticker.pid) 2>/dev/null || true; fi".to_string());
    lines.push(format!("echo '{base_uptime_secs}.42 {}.68' > /data/local/tmp/fake_uptime", base_uptime_secs * 4));
    lines.push("chmod 644 /data/local/tmp/fake_uptime".to_string());
    lines.push("umount /proc/uptime 2>/dev/null || true".to_string());
    lines.push("mount -o bind /data/local/tmp/fake_uptime /proc/uptime 2>/dev/null || true".to_string());
    lines.push(format!(
        "nohup sh -c 'echo $$ > /data/local/tmp/uptime_ticker.pid; u={base_uptime_secs}; while true; do sleep 10; u=$((u+10)); echo \"$u.42 $((u*4)).68\" > /data/local/tmp/fake_uptime; done' >/dev/null 2>&1 &"
    ));

    lines.push(format!("settings put global device_name '{}'", p.display_name));

    let local_script = data_root.join("phones").join(&phone.id).join("apply_identity.sh");
    if let Some(parent) = local_script.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let content = lines.join("\n") + "\n";
    if std::fs::write(&local_script, content).is_ok() {
        let _ = adb::hidden_command(&adb_bin)
            .args([
                "-s",
                serial,
                "push",
                &local_script.to_string_lossy(),
                "/data/local/tmp/apply_identity.sh",
            ])
            .output();
        let _ = adb::adb_shell(serial, &["sh", "/data/local/tmp/apply_identity.sh"]);
        if !digits_only.is_empty() {
            let _ = adb::hidden_command(&adb_bin)
                .args(["-s", serial, "emu", "phonenumber", &digits_only])
                .output();
        }
        // Soft-restart zygote once so Build.MODEL / Build.BRAND / Build.MANUFACTURER propagate to all Java apps
        let _ = adb::adb_shell(serial, &["setprop", "ctl.restart", "zygote"]);
        return true;
    }
    false
}

fn reapply_post_zygote_sim_props(data_root: &PathBuf, serial: &str, phone: &phones::PhoneProfile) {
    let Ok(adb_bin) = adb::find_adb() else {
        return;
    };
    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let (def_mcc, def_mnc, _) = phones::country_sim_meta(&phone.country);
    let sim_op = sim.get("operator_name").and_then(|v| v.as_str()).unwrap_or(&phone.carrier);
    let mcc = sim.get("mcc").and_then(|v| v.as_str()).unwrap_or(def_mcc);
    let mnc = sim.get("mnc").and_then(|v| v.as_str()).unwrap_or(def_mnc);
    let iso = phone.country.to_lowercase();
    let script = format!(
        "#!/system/bin/sh\n\
         RP=/data/local/tmp/resetprop\n\
         $RP gsm.sim.state 'READY'\n\
         $RP gsm.sim.operator.alpha '{sim_op}'\n\
         $RP gsm.operator.alpha '{sim_op}'\n\
         $RP gsm.sim.operator.numeric '{mcc}{mnc}'\n\
         $RP gsm.operator.numeric '{mcc}{mnc}'\n\
         $RP gsm.sim.operator.iso-country '{iso}'\n\
         $RP gsm.operator.iso-country '{iso}'\n\
         $RP --delete ro.boot.qemu.avd_name 2>/dev/null || true\n"
    );
    let local_sim = data_root.join("phones").join(&phone.id).join("apply_sim.sh");
    if let Some(parent) = local_sim.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&local_sim, script).is_ok() {
        let _ = adb::hidden_command(&adb_bin)
            .args(["-s", serial, "push", &local_sim.to_string_lossy(), "/data/local/tmp/apply_sim.sh"])
            .output();
        let _ = adb::adb_shell(serial, &["sh", "/data/local/tmp/apply_sim.sh"]);
    }
}

pub fn apply_identity_live(data_root: &PathBuf, phone: &phones::PhoneProfile) -> Result<String, String> {
    let serial = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial)?;
    let restarted = apply_identity_with_resetprop(data_root, &serial, phone);
    if restarted {
        std::thread::sleep(std::time::Duration::from_secs(12));
        for _ in 0..15 {
            if let Ok(pid) = adb::adb_shell(&serial, &["pidof", "com.android.phone"]) {
                if !pid.trim().is_empty() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        std::thread::sleep(std::time::Duration::from_secs(4));
    }
    sync_avd_modem_operator(phone);
    reapply_post_zygote_sim_props(data_root, &serial, phone);
    let _ = adb::adb_set_gps(&serial, phone.gps_lat, phone.gps_lon);
    let _ = adb::adb_set_timezone(&serial, &phone.timezone);
    Ok(serial)
}

pub fn spawn_boot_provisioner(
    data_root: PathBuf,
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

        let zygote_restarted = apply_identity_with_resetprop(&data_root, &serial, &phone);
        if zygote_restarted {
            tokio::time::sleep(std::time::Duration::from_secs(12)).await;
            for _ in 0..20 {
                if let Ok(pid) = adb::adb_shell(&serial, &["pidof", "com.android.phone"]) {
                    if !pid.trim().is_empty() {
                        break;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }

        // Re-apply SIM props, timezone, GPS, battery, animation & proxy after zygote + phone service reload
        sync_avd_modem_operator(&phone);
        reapply_post_zygote_sim_props(&data_root, &serial, &phone);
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
            crate::db::log_event(
                &conn,
                "INFO",
                "phone",
                &format!("Phone '{}' ({}) provisioned & running on {serial}", phone.name, phone.preset),
            );
        }
    });
}
