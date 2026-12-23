use crate::adb;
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

pub fn list_phones(conn: &Connection) -> Result<Vec<PhoneProfile>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, preset, platform, runtime, adb_serial, country, locale, timezone, carrier, proxy, state, muted, rest_mode, created_at, updated_at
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
                created_at: row.get(14)?,
                updated_at: row.get(15)?,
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
    let (locale, timezone, carrier) = match country {
        "US" => ("en-US", "America/New_York", "T-Mobile"),
        "VN" => ("vi-VN", "Asia/Ho_Chi_Minh", "Viettel"),
        _ => ("ja-JP", "Asia/Tokyo", "NTT DOCOMO"),
    };

    conn.execute(
        "INSERT INTO phones (id, name, preset, runtime, adb_serial, country, locale, timezone, carrier, proxy, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![id, name, preset, runtime, adb_serial, country, locale, timezone, carrier, proxy, now, now],
    )
    .map_err(|e| e.to_string())?;

    Ok(PhoneProfile {
        id,
        name: name.to_string(),
        preset: preset.to_string(),
        platform: "android15".to_string(),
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
        created_at: now.clone(),
        updated_at: now,
    })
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

pub fn generate_phone_identity(data_root: &Path, phone: &PhoneProfile) -> Result<Value, String> {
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
    });
    std::fs::write(
        dir.join("device.json"),
        serde_json::to_string_pretty(&device_json).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join("modem.json"),
        serde_json::to_string_pretty(&modem_json).unwrap(),
    )
    .map_err(|e| e.to_string())?;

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
    if phone.runtime == "avd" {
        if phone.adb_serial.trim().is_empty() || !phone.adb_serial.starts_with("ah_") {
            let avd_name = create_isolated_avd(&phone.id, &phone.preset)?;
            set_phone_serial(conn, &phone.id, &avd_name)?;
            phone.adb_serial = avd_name;
        }
        // If already running online via ADB, just update state
        if adb::find_serial_for_avd(&phone.adb_serial).is_some() {
            set_phone_state(conn, &phone.id, "running")?;
            return Ok(());
        }
        let (emu, sdk_root) = adb::find_emulator()?;
        let mut cmd = adb::hidden_command(&emu);
        cmd.env("ANDROID_SDK_ROOT", &sdk_root)
            .env("ANDROID_HOME", &sdk_root)
            .args(["-avd", &phone.adb_serial, "-no-snapshot-load"]);
        if !phone.proxy.trim().is_empty() {
            cmd.args(["-http-proxy", phone.proxy.trim()]);
        }
        let child = cmd
            .spawn()
            .map_err(|e| format!("Không mở được emulator: {e}"))?;
        running_map.insert(phone.id.clone(), child.id());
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
