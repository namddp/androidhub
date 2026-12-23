use crate::{adb, phone_runtime, qemu_runner};
use rand::Rng;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneProfile {
    pub id: String,
    pub name: String,
    pub preset: String,
    pub platform: String,
    pub runtime: String,
    pub adb_serial: String,
    pub country: String,
    pub locale: String,
    pub timezone: String,
    pub carrier: String,
    pub proxy: String,
    pub state: String,
    pub muted: bool,
    pub rest_mode: bool,
    pub folder: String,
    pub tags: String,
    pub notes: String,
    pub gps_lat: f64,
    pub gps_lon: f64,
    pub sim_json: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhonePreset {
    pub id: String,
    pub label: String,
    pub model: String,
    pub resolution: String,
    pub dpi: u32,
    pub soc: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PhoneUpdateMeta {
    pub name: Option<String>,
    pub preset: Option<String>,
    pub country: Option<String>,
    pub locale: Option<String>,
    pub timezone: Option<String>,
    pub carrier: Option<String>,
    pub proxy: Option<String>,
    pub folder: Option<String>,
    pub tags: Option<String>,
    pub notes: Option<String>,
    pub gps_lat: Option<f64>,
    pub gps_lon: Option<f64>,
}

pub fn list_presets() -> Vec<PhonePreset> {
    vec![
        PhonePreset {
            id: "poco-f6".into(),
            label: "POCO F6 (24069PC21G / peridot)".into(),
            model: "24069PC21G".into(),
            resolution: "1220x2712".into(),
            dpi: 480,
            soc: "Qualcomm SM8635 (Snapdragon 8s Gen 3)".into(),
        },
        PhonePreset {
            id: "lab-c".into(),
            label: "Samsung Galaxy A52 5G (SM-A526B)".into(),
            model: "SM-A526B".into(),
            resolution: "1080x2400".into(),
            dpi: 420,
            soc: "Qualcomm SM7225".into(),
        },
        PhonePreset {
            id: "lab-d".into(),
            label: "Samsung Galaxy S23 Ultra (SM-S918B)".into(),
            model: "SM-S918B".into(),
            resolution: "1080x2400".into(),
            dpi: 420,
            soc: "Qualcomm SM8550".into(),
        },
    ]
}

pub fn country_defaults(country: &str) -> (&'static str, &'static str, &'static str, f64, f64) {
    match country {
        "US" => ("en-US", "America/New_York", "T-Mobile", 40.7128, -74.0060),
        "VN" => ("vi-VN", "Asia/Ho_Chi_Minh", "Viettel", 21.0278, 105.8342),
        _ => ("ja-JP", "Asia/Tokyo", "NTT DOCOMO", 35.6762, 139.6503),
    }
}

pub fn list_phones(conn: &Connection) -> Result<Vec<PhoneProfile>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, preset, platform, runtime, adb_serial, country, locale, timezone, carrier, proxy, state, muted, rest_mode, folder, tags, notes, gps_lat, gps_lon, sim_json, created_at, updated_at
             FROM phones WHERE deleted = 0 ORDER BY updated_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(PhoneProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                preset: row.get(2)?,
                platform: row.get(3)?,
                runtime: row.get(4)?,
                adb_serial: row.get(5)?,
                country: row.get(6)?,
                locale: row.get(7)?,
                timezone: row.get(8)?,
                carrier: row.get(9)?,
                proxy: row.get(10)?,
                state: row.get(11)?,
                muted: row.get::<_, i32>(12)? != 0,
                rest_mode: row.get::<_, i32>(13)? != 0,
                folder: row.get::<_, String>(14).unwrap_or_default(),
                tags: row.get::<_, String>(15).unwrap_or_else(|_| "[]".into()),
                notes: row.get::<_, String>(16).unwrap_or_default(),
                gps_lat: row.get::<_, f64>(17).unwrap_or(35.6762),
                gps_lon: row.get::<_, f64>(18).unwrap_or(139.6503),
                sim_json: row.get::<_, String>(19).unwrap_or_else(|_| "{}".into()),
                created_at: row.get(20)?,
                updated_at: row.get(21)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn create_phone(
    conn: &Connection,
    name: &str,
    preset: &str,
    runtime: &str,
    adb_serial: &str,
    country: &str,
    proxy: &str,
) -> Result<PhoneProfile, String> {
    let id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let (locale, timezone, carrier, lat, lon) = country_defaults(country);

    conn.execute(
        "INSERT INTO phones (id, name, preset, runtime, adb_serial, country, locale, timezone, carrier, proxy, gps_lat, gps_lon, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![id, name, preset, runtime, adb_serial, country, locale, timezone, carrier, proxy, lat, lon, now, now],
    )
    .map_err(|e| e.to_string())?;

    Ok(PhoneProfile {
        id,
        name: name.to_string(),
        preset: preset.to_string(),
        platform: if runtime == "qemu-redroid" { "android14-vm".into() } else { "android15".into() },
        runtime: runtime.to_string(),
        adb_serial: adb_serial.to_string(),
        country: country.to_string(),
        locale: locale.to_string(),
        timezone: timezone.to_string(),
        carrier: carrier.to_string(),
        proxy: proxy.to_string(),
        state: "stopped".to_string(),
        muted: false,
        rest_mode: false,
        folder: String::new(),
        tags: "[]".to_string(),
        notes: String::new(),
        gps_lat: lat,
        gps_lon: lon,
        sim_json: "{}".to_string(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub fn update_phone_meta(conn: &Connection, id: &str, meta: PhoneUpdateMeta) -> Result<PhoneProfile, String> {
    let current = list_phones(conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;

    let name = meta.name.unwrap_or(current.name);
    let preset = meta.preset.unwrap_or(current.preset);
    let country = meta.country.unwrap_or(current.country);
    let locale = meta.locale.unwrap_or(current.locale);
    let timezone = meta.timezone.unwrap_or(current.timezone);
    let carrier = meta.carrier.unwrap_or(current.carrier);
    let proxy = meta.proxy.unwrap_or(current.proxy);
    let folder = meta.folder.unwrap_or(current.folder);
    let tags = meta.tags.unwrap_or(current.tags);
    let notes = meta.notes.unwrap_or(current.notes);
    let gps_lat = meta.gps_lat.unwrap_or(current.gps_lat);
    let gps_lon = meta.gps_lon.unwrap_or(current.gps_lon);
    let now = chrono::Utc::now().to_rfc3339();

    conn.execute(
        "UPDATE phones SET name=?1, preset=?2, country=?3, locale=?4, timezone=?5, carrier=?6, proxy=?7, folder=?8, tags=?9, notes=?10, gps_lat=?11, gps_lon=?12, updated_at=?13 WHERE id=?14",
        params![name, preset, country, locale, timezone, carrier, proxy, folder, tags, notes, gps_lat, gps_lon, now, id],
    )
    .map_err(|e| e.to_string())?;

    list_phones(conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Lỗi đọc lại điện thoại sau khi cập nhật".to_string())
}

pub fn set_phone_state(conn: &Connection, id: &str, state: &str) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE phones SET state = ?1, updated_at = ?2 WHERE id = ?3",
        params![state, now, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_phone_serial(conn: &Connection, id: &str, serial: &str) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE phones SET adb_serial = ?1, updated_at = ?2 WHERE id = ?3",
        params![serial, now, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_phone(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("UPDATE phones SET deleted = 1 WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn generate_phone_identity(conn: &Connection, data_root: &Path, phone: &PhoneProfile) -> Result<Value, String> {
    let mut rng = rand::rng();
    let serial: String = (0..12)
        .map(|_| {
            let chars = b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";
            chars[rng.random_range(0..chars.len())] as char
        })
        .collect();
    let mac = format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        (rng.random::<u8>() & 0xfe) | 0x02,
        rng.random::<u8>(),
        rng.random::<u8>(),
        rng.random::<u8>(),
        rng.random::<u8>(),
        rng.random::<u8>()
    );
    let imei = format!("35{:013}", rng.random_range(100_000_000_000_0u64..999_999_999_999_9u64));
    let (mcc, mnc, prefix) = match phone.country.as_str() {
        "US" => ("310", "260", "+1"),
        "VN" => ("452", "04", "+84"),
        _ => ("440", "10", "+81"),
    };
    let imsi = format!("{mcc}{mnc}{:010}", rng.random_range(1_000_000_000u64..9_999_999_999u64));
    let iccid = format!("89{mcc}{mnc}{:012}", rng.random_range(100_000_000_000u64..999_999_999_999u64));
    let msisdn = format!("{prefix}{:09}", rng.random_range(100_000_000u64..999_999_999u64));

    let dir = data_root.join("phones").join(&phone.id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let device_json = json!({
        "version": 1,
        "source": "seed",
        "serial": serial,
        "mac": mac,
        "preset": phone.preset,
    });
    let modem_json = json!({
        "imei": imei,
        "imsi": imsi,
        "iccid": iccid,
        "mcc": mcc,
        "mnc": mnc,
        "operator_name": phone.carrier,
        "spn": phone.carrier,
        "msisdn": msisdn,
        "serial": serial,
        "mac": mac,
    });
    let modem_str = serde_json::to_string_pretty(&modem_json).unwrap();
    std::fs::write(
        dir.join("device.json"),
        serde_json::to_string_pretty(&device_json).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("modem.json"), &modem_str).map_err(|e| e.to_string())?;

    let _ = conn.execute(
        "UPDATE phones SET sim_json = ?1 WHERE id = ?2",
        params![modem_str, phone.id],
    );

    Ok(modem_json)
}

pub fn create_isolated_avd(phone_id: &str, preset: &str) -> Result<String, String> {
    let user_profile = std::env::var("USERPROFILE").map_err(|e| e.to_string())?;
    let avd_base = PathBuf::from(user_profile).join(".android").join("avd");
    std::fs::create_dir_all(&avd_base).map_err(|e| e.to_string())?;

    let short_id: String = phone_id.chars().filter(|c| *c != '-').take(8).collect();
    let avd_name = format!("ah_{short_id}");
    let avd_dir = avd_base.join(format!("{avd_name}.avd"));
    std::fs::create_dir_all(&avd_dir).map_err(|e| e.to_string())?;

    let resolved_dir = std::fs::canonicalize(&avd_dir).unwrap_or_else(|_| avd_dir.clone());
    let dir_str = resolved_dir
        .to_string_lossy()
        .trim_start_matches("\\\\?\\")
        .to_string();

    let ini_path = avd_base.join(format!("{avd_name}.ini"));
    let ini_content = format!("avd.ini.encoding=UTF-8\npath={dir_str}\ntarget=android-35\n");
    std::fs::write(&ini_path, ini_content).map_err(|e| e.to_string())?;

    let (width, height, density, mfg, model) = match preset {
        "poco-f6" => (1220, 2712, 480, "Xiaomi", "24069PC21G"),
        "lab-d" => (1080, 2400, 420, "samsung", "SM-S918B"),
        _ => (1080, 2400, 420, "samsung", "SM-A526B"),
    };

    let config_ini = format!(
        "PlayStore.enabled = no\n\
abi.type = x86_64\n\
avd.id = {avd_name}\n\
avd.ini.encoding = UTF-8\n\
avd.name = {avd_name}\n\
disk.cachePartition = yes\n\
disk.cachePartition.size = 66MB\n\
disk.dataPartition.size = 4096M\n\
fastboot.forceFastBoot = yes\n\
hw.accelerometer = yes\n\
hw.audioInput = yes\n\
hw.audioOutput = yes\n\
hw.battery = yes\n\
hw.camera.back = emulated\n\
hw.cpu.arch = x86_64\n\
hw.cpu.ncore = 4\n\
hw.dPad = yes\n\
hw.gps = yes\n\
hw.gpu.enabled = yes\n\
hw.gpu.mode = host\n\
hw.gsmModem = yes\n\
hw.initialOrientation = portrait\n\
hw.keyboard = no\n\
hw.lcd.backlight = yes\n\
hw.lcd.density = {density}\n\
hw.lcd.depth = 32\n\
hw.lcd.height = {height}\n\
hw.lcd.width = {width}\n\
hw.mainKeys = yes\n\
hw.ramSize = 4096\n\
hw.screen = multi-touch\n\
hw.sdCard = yes\n\
hw.useext4 = yes\n\
image.sysdir.1 = system-images\\android-35\\google_apis\\x86_64\\\n\
sdcard.size = 512 MB\n\
showDeviceFrame = no\n\
tag.display = Google APIs\n\
tag.id = google_apis\n\
vm.heapSize = 256M\n\
hw.device.manufacturer = {mfg}\n\
hw.device.name = {model}\n"
    );
    std::fs::write(avd_dir.join("config.ini"), config_ini).map_err(|e| e.to_string())?;
    Ok(avd_name)
}

pub fn remove_isolated_avd(avd_name: &str) {
    if !avd_name.starts_with("ah_") {
        return;
    }
    if let Ok(user_profile) = std::env::var("USERPROFILE") {
        let avd_base = PathBuf::from(user_profile).join(".android").join("avd");
        let _ = std::fs::remove_file(avd_base.join(format!("{avd_name}.ini")));
        let _ = std::fs::remove_dir_all(avd_base.join(format!("{avd_name}.avd")));
    }
}

pub fn start_phone_process(
    phone: &mut PhoneProfile,
    conn: &Connection,
    running_map: &mut HashMap<String, u32>,
) -> Result<(), String> {
    start_phone_process_with_proxy(phone, conn, running_map, None, false)
}

pub fn start_phone_process_with_proxy(
    phone: &mut PhoneProfile,
    conn: &Connection,
    running_map: &mut HashMap<String, u32>,
    local_proxy_port: Option<u16>,
    headless_scrcpy: bool,
) -> Result<(), String> {
    if phone.runtime == "qemu-redroid" {
        let status = qemu_runner::inspect_vm_environment();
        if !status.qemu_ready || !status.kernel_ready || !status.initrd_ready || !status.rootfs_ready {
            return Err(format!(
                "Chưa có gói QEMU/Redroid tại '{}'. Hãy đặt bzImage, initrd.img, rootfs.img & qemu-system-x86_64.exe vào đó hoặc chọn runtime AVD/ADB.",
                status.vm_pack_dir
            ));
        }
        let pack_dir = PathBuf::from(&status.vm_pack_dir);
        let phone_dir = pack_dir.join("phones").join(&phone.id);
        let base_data = pack_dir.join("data-template.img");
        let overlay = phone_dir.join("data.qcow2");
        if base_data.exists() && !status.qemu_img_path.is_empty() {
            qemu_runner::create_qcow2_overlay(Path::new(&status.qemu_img_path), &base_data, &overlay)?;
        }
        let args = qemu_runner::build_qemu_launch_args(
            &pack_dir,
            &phone_dir,
            6300,
            30100,
            &phone.preset,
            "AH8812009911",
            "a6:e8:d2:7e:b0:f4",
        );
        let child = adb::hidden_command(&PathBuf::from(&status.qemu_path))
            .args(&args)
            .spawn()
            .map_err(|e| format!("Không chạy được QEMU: {e}"))?;
        running_map.insert(phone.id.clone(), child.id());
        if phone.adb_serial.is_empty() {
            set_phone_serial(conn, &phone.id, "127.0.0.1:6300")?;
        }
        set_phone_state(conn, &phone.id, "booting")?;
        return Ok(());
    } else if phone.runtime == "avd" {
        if phone.adb_serial.trim().is_empty() || !phone.adb_serial.starts_with("ah_") {
            let avd_name = create_isolated_avd(&phone.id, &phone.preset)?;
            set_phone_serial(conn, &phone.id, &avd_name)?;
            phone.adb_serial = avd_name;
        }
        if adb::find_serial_for_avd(&phone.adb_serial).is_some() {
            set_phone_state(conn, &phone.id, "running")?;
            return Ok(());
        }
        phone_runtime::sync_avd_modem_operator(phone);
        let (emu, sdk_root) = adb::find_emulator()?;
        let mut cmd = adb::hidden_command(&emu);
        cmd.env("ANDROID_SDK_ROOT", &sdk_root)
            .env("ANDROID_HOME", &sdk_root)
            .args(["-avd", &phone.adb_serial, "-no-snapshot-load", "-gpu", "host"]);
        if headless_scrcpy {
            cmd.arg("-no-window");
        }
        if let Some(port) = local_proxy_port {
            cmd.args(["-http-proxy", &format!("http://127.0.0.1:{port}")]);
        } else if !phone.proxy.trim().is_empty() {
            cmd.args(["-http-proxy", phone.proxy.trim()]);
        }
        let child = cmd
            .spawn()
            .map_err(|e| format!("Không mở được emulator: {e}"))?;
        running_map.insert(phone.id.clone(), child.id());
        set_phone_state(conn, &phone.id, "booting")?;
        return Ok(());
    }
    set_phone_state(conn, &phone.id, "running")
}

pub fn stop_phone_process(
    phone: &PhoneProfile,
    conn: &Connection,
    running_map: &mut HashMap<String, u32>,
) -> Result<(), String> {
    if phone.runtime == "avd" {
        if let Some(serial) = adb::find_serial_for_avd(&phone.adb_serial) {
            let _ = adb::adb_emu_kill(&serial);
        }
    }
    if let Some(pid) = running_map.remove(&phone.id) {
        adb::kill_pid(pid);
    }
    set_phone_state(conn, &phone.id, "stopped")
}
