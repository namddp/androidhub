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
    pub proxy_rotation: String,
    pub arm_mode: String,
    pub uptime_days: i64,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub boot_progress: u8,
    #[serde(default)]
    pub boot_stage: String,
}

pub fn enrich_phones_with_boot_progress(
    list: &mut [PhoneProfile],
    progress_map: &HashMap<String, crate::BootProgressInfo>,
) {
    for p in list.iter_mut() {
        if let Some(info) = progress_map.get(&p.id) {
            p.boot_progress = info.percent;
            p.boot_stage = info.stage.clone();
        } else if p.state == "running" {
            p.boot_progress = 100;
            p.boot_stage.clear();
        } else {
            p.boot_progress = 0;
            p.boot_stage.clear();
        }
    }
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

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PhoneUpdateMeta {
    pub name: Option<String>,
    pub preset: Option<String>,
    pub platform: Option<String>,
    pub country: Option<String>,
    pub locale: Option<String>,
    pub timezone: Option<String>,
    pub carrier: Option<String>,
    pub proxy: Option<String>,
    pub proxy_rotation: Option<String>,
    pub folder: Option<String>,
    pub tags: Option<String>,
    pub notes: Option<String>,
    pub gps_lat: Option<f64>,
    pub gps_lon: Option<f64>,
    pub arm_mode: Option<String>,
    pub uptime_days: Option<i64>,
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
    match country.to_uppercase().as_str() {
        "US" => ("en-US", "America/New_York", "T-Mobile", 40.7128, -74.0060),
        "VN" => ("vi-VN", "Asia/Ho_Chi_Minh", "Viettel", 21.0278, 105.8342),
        "KR" => ("ko-KR", "Asia/Seoul", "SKTelecom", 37.5665, 126.9780),
        "SG" => ("en-SG", "Asia/Singapore", "Singtel", 1.3521, 103.8198),
        "GB" | "UK" => ("en-GB", "Europe/London", "EE", 51.5074, -0.1278),
        "DE" => ("de-DE", "Europe/Berlin", "Telekom.de", 52.5200, 13.4050),
        "FR" => ("fr-FR", "Europe/Paris", "Orange F", 48.8566, 2.3522),
        "TH" => ("th-TH", "Asia/Bangkok", "AIS", 13.7563, 100.5018),
        "ID" => ("id-ID", "Asia/Jakarta", "Telkomsel", -6.2088, 106.8456),
        "AU" => ("en-AU", "Australia/Sydney", "Telstra", -33.8688, 151.2093),
        "CA" => ("en-CA", "America/Toronto", "Rogers", 43.6532, -79.3832),
        _ => ("ja-JP", "Asia/Tokyo", "NTT DOCOMO", 35.6762, 139.6503),
    }
}

pub fn country_sim_meta(country: &str) -> (&'static str, &'static str, &'static str) {
    match country.to_uppercase().as_str() {
        "US" => ("310", "260", "+1"),
        "VN" => ("452", "04", "+84"),
        "KR" => ("450", "05", "+82"),
        "SG" => ("525", "01", "+65"),
        "GB" | "UK" => ("234", "30", "+44"),
        "DE" => ("262", "01", "+49"),
        "FR" => ("208", "01", "+33"),
        "TH" => ("520", "03", "+66"),
        "ID" => ("510", "10", "+62"),
        "AU" => ("505", "01", "+61"),
        "CA" => ("302", "720", "+1"),
        _ => ("440", "10", "+81"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartPhoneOutcome {
    Booting,
    AlreadyRunning,
}

pub fn list_sim_carriers() -> Value {
    let codes = ["JP", "US", "VN", "KR", "SG", "GB", "DE", "FR", "TH", "ID", "AU", "CA"];
    let items: Vec<Value> = codes
        .into_iter()
        .map(|code| {
            let (locale, timezone, carrier, lat, lon) = country_defaults(code);
            let (mcc, mnc, prefix) = country_sim_meta(code);
            json!({
                "country": code,
                "carrier": carrier,
                "mcc": mcc,
                "mnc": mnc,
                "numeric": format!("{mcc}{mnc}"),
                "dial_prefix": prefix,
                "locale": locale,
                "timezone": timezone,
                "lat": lat,
                "lon": lon,
            })
        })
        .collect();
    json!(items)
}

pub fn normalize_avd_platform(platform: &str) -> &'static str {
    match platform.trim().to_ascii_lowercase().as_str() {
        "android-34" | "android14" | "34" => "android-34",
        "android-36" | "android16" | "36" => "android-36",
        "android-37.0" | "android-37" | "37" => "android-37.0",
        _ => "android-35",
    }
}

fn resolve_avd_system_image(platform: &str) -> (String, String, &'static str, &'static str, &'static str) {
    let norm = normalize_avd_platform(platform);
    let sdk = adb::find_android_sdk();
    let probe = |api: &str| -> Option<(String, String, &'static str, &'static str, &'static str)> {
        let root = sdk.as_ref()?.join("system-images").join(api);
        if root.join("google_apis").join("x86_64").exists() {
            return Some((
                api.to_string(),
                format!("system-images\\{api}\\google_apis\\x86_64\\"),
                "google_apis",
                "Google APIs",
                "no",
            ));
        }
        if root.join("google_apis_playstore").join("x86_64").exists() {
            return Some((
                api.to_string(),
                format!("system-images\\{api}\\google_apis_playstore\\x86_64\\"),
                "google_apis_playstore",
                "Google Play",
                "yes",
            ));
        }
        None
    };

    if let Some(found) = probe(norm) {
        return found;
    }
    if let Some(found) = probe("android-35") {
        return found;
    }
    if norm == "android-37.0" {
        (
            "android-37.0".into(),
            "system-images\\android-37.0\\google_apis_playstore\\x86_64\\".into(),
            "google_apis_playstore",
            "Google Play",
            "yes",
        )
    } else {
        (
            norm.into(),
            format!("system-images\\{norm}\\google_apis\\x86_64\\"),
            "google_apis",
            "Google APIs",
            "no",
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UptimeProfile {
    pub boot_offset_sec: u64,
    pub mono_offset_sec: u64,
    pub boot_epoch_sec: i64,
    pub boot_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryProfile {
    pub cycle_count: u32,
    pub design_uah: u32,
    pub full_uah: u32,
}

pub fn random_uptime_days() -> i64 {
    let mut rng = rand::rng();
    rng.random_range(10..=30)
}

pub fn random_battery_cycle_count() -> u32 {
    let mut rng = rand::rng();
    rng.random_range(100..=300)
}

pub fn preset_battery_design_uah(preset: &str) -> u32 {
    match preset {
        "poco-f6" | "lab-d" | "galaxy-s23-ultra" | "s23-ultra" => 5_000_000,
        _ => 4_500_000,
    }
}

fn aged_battery_full_uah(design_uah: u32, cycle_count: u32) -> u32 {
    // Realistic Li-ion wear: ~98.5% design capacity at 100 cycles down to ~94.0% at 300+ cycles
    let clamped = cycle_count.clamp(100, 400);
    let loss_permille = 15 + ((clamped - 100) * 45) / 200;
    let health_permille = 1000u64.saturating_sub(loss_permille as u64).clamp(880, 990);
    ((design_uah as u64 * health_permille) / 1000) as u32
}

/// Resolves a persistent random battery cycle count (100..=300) and authentic design/aged capacity
/// stored in `phones/<id>/device.json`, matching real retail hardware for Android `IHealth` HAL.
pub fn resolve_phone_battery_profile(data_root: &Path, phone: &PhoneProfile) -> BatteryProfile {
    let design_uah = preset_battery_design_uah(&phone.preset);
    let dir = data_root.join("phones").join(&phone.id);
    let dev_path = dir.join("device.json");

    let mut obj = std::fs::read_to_string(&dev_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok())
        .unwrap_or_default();

    let stored_cycle = obj
        .get("battery_cycle_count")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32)
        .filter(|&c| (100..=500).contains(&c));

    let cycle_count = match stored_cycle {
        Some(c) => c,
        None => {
            let c = random_battery_cycle_count();
            let full = aged_battery_full_uah(design_uah, c);
            obj.insert("battery_cycle_count".into(), json!(c));
            obj.insert("battery_design_uah".into(), json!(design_uah));
            obj.insert("battery_full_uah".into(), json!(full));
            if std::fs::create_dir_all(&dir).is_ok() {
                let _ = std::fs::write(
                    &dev_path,
                    serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default(),
                );
            }
            c
        }
    };

    let full_uah = aged_battery_full_uah(design_uah, cycle_count);
    BatteryProfile {
        cycle_count,
        design_uah,
        full_uah,
    }
}

/// Computes a realistic, persistent uptime profile stored in `phones/<id>/device.json`.
/// - Keeps `virtual_boot_epoch` persistent across restarts so uptime advances naturally like a real phone.
/// - Adds organic random hours/minutes/seconds (never exact 00:00:00 midnight) and a realistic 52%-72% awake ratio.
/// - Resets cleanly if `phone.uptime_days` was changed by the user or identity was regenerated.
pub fn resolve_phone_uptime_profile(data_root: &Path, phone: &PhoneProfile) -> UptimeProfile {
    let target_days = phone.uptime_days.clamp(10, 30);
    let now = chrono::Utc::now().timestamp();
    let dir = data_root.join("phones").join(&phone.id);
    let dev_path = dir.join("device.json");

    let mut obj = std::fs::read_to_string(&dev_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok())
        .unwrap_or_default();

    let stored_target = obj.get("uptime_days_target").and_then(|v| v.as_i64());
    let stored_boot_epoch = obj.get("virtual_boot_epoch").and_then(|v| v.as_i64());
    let stored_ratio = obj.get("awake_ratio_pct").and_then(|v| v.as_u64());
    let stored_boot_count = obj.get("boot_count").and_then(|v| v.as_u64());

    let reuse = match (stored_target, stored_boot_epoch) {
        (Some(t), Some(ep)) if t == target_days => {
            let elapsed = now.saturating_sub(ep);
            elapsed >= 10 * 86400 && elapsed <= 45 * 86400
        }
        _ => false,
    };

    let (boot_epoch_sec, awake_ratio_pct, boot_count) = if reuse {
        (
            stored_boot_epoch.unwrap(),
            stored_ratio.unwrap_or(62).clamp(52, 72),
            stored_boot_count.unwrap_or(14).clamp(6, 48) as u32,
        )
    } else {
        let mut rng = rand::rng();
        let extra_hms: i64 = rng.random_range(1847..=82753);
        let ep = now.saturating_sub(target_days * 86400 + extra_hms);
        let ratio: u64 = rng.random_range(52..=72);
        let bcount: u32 = rng.random_range(9..=36);
        obj.insert("uptime_days_target".into(), json!(target_days));
        obj.insert("virtual_boot_epoch".into(), json!(ep));
        obj.insert("awake_ratio_pct".into(), json!(ratio));
        obj.insert("boot_count".into(), json!(bcount));
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(
                &dev_path,
                serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default(),
            );
        }
        (ep, ratio, bcount)
    };

    let boot_offset_sec = now.saturating_sub(boot_epoch_sec).max(10 * 86400) as u64;
    let mono_offset_sec = ((boot_offset_sec * awake_ratio_pct) / 100).max(3600);
    UptimeProfile {
        boot_offset_sec,
        mono_offset_sec,
        boot_epoch_sec,
        boot_count,
    }
}

pub fn list_phones(conn: &Connection) -> Result<Vec<PhoneProfile>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, preset, platform, runtime, adb_serial, country, locale, timezone, carrier, proxy, state, muted, rest_mode, folder, tags, notes, gps_lat, gps_lon, sim_json, proxy_rotation, arm_mode, uptime_days, created_at, updated_at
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
                proxy_rotation: row.get::<_, String>(20).unwrap_or_else(|_| "[]".into()),
                arm_mode: row.get::<_, String>(21).unwrap_or_else(|_| "ndk-arm64".into()),
                uptime_days: row.get::<_, i64>(22).unwrap_or(18),
                created_at: row.get(23)?,
                updated_at: row.get(24)?,
                boot_progress: 0,
                boot_stage: String::new(),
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
    let uptime_days = random_uptime_days();
    let platform = if runtime == "qemu-redroid" {
        "android14-qemu".to_string()
    } else {
        "android-35".to_string()
    };

    conn.execute(
        "INSERT INTO phones (id, name, preset, platform, runtime, adb_serial, country, locale, timezone, carrier, proxy, gps_lat, gps_lon, arm_mode, uptime_days, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 'ndk-arm64', ?14, ?15, ?16)",
        params![id, name, preset, platform, runtime, adb_serial, country, locale, timezone, carrier, proxy, lat, lon, uptime_days, now, now],
    )
    .map_err(|e| e.to_string())?;

    Ok(PhoneProfile {
        id,
        name: name.to_string(),
        preset: preset.to_string(),
        platform,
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
        proxy_rotation: "[]".to_string(),
        arm_mode: "ndk-arm64".to_string(),
        uptime_days,
        created_at: now.clone(),
        updated_at: now,
        boot_progress: 0,
        boot_stage: String::new(),
    })
}

pub fn update_phone_meta(conn: &Connection, id: &str, meta: PhoneUpdateMeta) -> Result<PhoneProfile, String> {
    let current = list_phones(conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;

    let name = meta.name.unwrap_or(current.name);
    let preset = meta.preset.unwrap_or(current.preset);
    let platform = meta.platform.unwrap_or(current.platform);
    let country = meta.country.unwrap_or(current.country);
    let locale = meta.locale.unwrap_or(current.locale);
    let timezone = meta.timezone.unwrap_or(current.timezone);
    let carrier = meta.carrier.unwrap_or(current.carrier);
    let proxy = meta.proxy.unwrap_or(current.proxy);
    let proxy_rotation = meta.proxy_rotation.unwrap_or(current.proxy_rotation);
    let folder = meta.folder.unwrap_or(current.folder);
    let tags = meta.tags.unwrap_or(current.tags);
    let notes = meta.notes.unwrap_or(current.notes);
    let gps_lat = meta.gps_lat.unwrap_or(current.gps_lat);
    let gps_lon = meta.gps_lon.unwrap_or(current.gps_lon);
    let arm_mode = meta.arm_mode.unwrap_or(current.arm_mode);
    let uptime_days = meta.uptime_days.unwrap_or(current.uptime_days).clamp(1, 365);
    let now = chrono::Utc::now().to_rfc3339();

    conn.execute(
        "UPDATE phones SET name=?1, preset=?2, platform=?3, country=?4, locale=?5, timezone=?6, carrier=?7, proxy=?8, proxy_rotation=?9, folder=?10, tags=?11, notes=?12, gps_lat=?13, gps_lon=?14, arm_mode=?15, uptime_days=?16, updated_at=?17 WHERE id=?18",
        params![name, preset, platform, country, locale, timezone, carrier, proxy, proxy_rotation, folder, tags, notes, gps_lat, gps_lon, arm_mode, uptime_days, now, id],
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

/// Checks whether a colon-separated MAC string is a valid globally-administered unicast vendor MAC
/// (rejecting placeholder `02:00:00:00:00:00` and locally-administered bit-1 `x2/x6/xa/xe` MACs).
pub fn is_valid_vendor_mac(mac: &str) -> bool {
    let parts: Vec<&str> = mac.trim().split(':').collect();
    if parts.len() != 6 {
        return false;
    }
    let Ok(b0) = u8::from_str_radix(parts[0], 16) else {
        return false;
    };
    if (b0 & 0x03) != 0 {
        return false;
    }
    parts.iter().all(|p| p.len() == 2 && u8::from_str_radix(p, 16).is_ok())
        && !mac.eq_ignore_ascii_case("00:00:00:00:00:00")
}

fn vendor_ouis_for_preset(preset: &str) -> &'static [&'static str] {
    let low = preset.to_lowercase();
    if low.contains("poco") || low.contains("xiaomi") || low.contains("redmi") {
        &["7c:1d:d9", "64:cc:2e", "9c:99:a0", "f0:b4:29", "28:e3:1f", "50:8f:4c"]
    } else if low.contains("pixel") {
        &["3c:5a:b4", "f4:f5:d8", "54:60:09", "d8:6c:63", "a4:77:33"]
    } else if low.contains("oneplus") {
        &["94:65:2d", "c0:ee:fb", "ac:37:43"]
    } else {
        // Samsung Electronics registered IEEE OUIs (globally-administered, unicast) — covers lab-c (A52 5G) & lab-d (S23 Ultra)
        &["a0:21:95", "c0:bd:d1", "f4:42:8f", "88:32:9b", "5c:49:7d", "d0:22:be", "34:23:ba", "94:35:0a"]
    }
}

fn fnv1a_u64(input: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Derives authentic, deterministic vendor OUI `(wifi_mac, bt_mac_upper, ap_bssid, ssid)` for a phone.
/// - `wifi_mac`: real Samsung/Xiaomi/Pixel/OnePlus OUI (e.g. `a0:21:95:a3:49:0a`) — never `02:00:00:00:00:00`.
/// - `bt_mac_upper`: `wifi_mac + 1` in uppercase (e.g. `A0:21:95:A3:49:0B`), matching real phone hardware.
/// - `ap_bssid` & `ssid`: country-matched consumer Wi-Fi router OUI + SSID (e.g. JP `aterm-XXXXXX-g` with NEC `1c:b1:7f`).
pub fn resolve_phone_wifi_macs(phone: &PhoneProfile) -> (String, String, String, String) {
    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let dev_serial = sim.get("serial").and_then(|v| v.as_str()).unwrap_or("");
    let seed_str = format!("{}|{}|{}", phone.id, dev_serial, phone.preset);
    let h = fnv1a_u64(&seed_str);

    let wifi_mac = sim
        .get("wifi_mac")
        .and_then(|v| v.as_str())
        .filter(|m| is_valid_vendor_mac(m))
        .or_else(|| {
            sim.get("mac")
                .and_then(|v| v.as_str())
                .filter(|m| is_valid_vendor_mac(m))
        })
        .map(|s| s.to_lowercase())
        .unwrap_or_else(|| {
            let ouis = vendor_ouis_for_preset(&phone.preset);
            let oui = ouis[(h as usize) % ouis.len()];
            let b3 = ((h >> 8) & 0xff) as u8;
            let b4 = ((h >> 16) & 0xff) as u8;
            let b5 = (((h >> 24) & 0xfe) as u8).max(0x02);
            format!("{oui}:{b3:02x}:{b4:02x}:{b5:02x}")
        });

    let parts: Vec<u8> = wifi_mac
        .split(':')
        .filter_map(|p| u8::from_str_radix(p, 16).ok())
        .collect();
    let bt_mac = if parts.len() == 6 {
        format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            parts[0],
            parts[1],
            parts[2],
            parts[3],
            parts[4],
            parts[5].wrapping_add(1)
        )
    } else {
        "A0:21:95:A3:49:0B".to_string()
    };

    let h_ap = fnv1a_u64(&format!("ap|{}|{}", phone.id, phone.country));
    let tag6 = format!("{:06X}", (h_ap & 0xFFFFFF) as u32);
    let tag4 = &tag6[..4];
    let (router_oui, ssid) = match phone.country.to_uppercase().as_str() {
        "JP" => {
            if (h_ap & 1) == 0 {
                ("1c:b1:7f", format!("aterm-{tag6}-a"))
            } else {
                ("bc:30:d9", format!("Buffalo-A-{tag4}"))
            }
        }
        "VN" => {
            if (h_ap & 1) == 0 {
                ("50:c7:bf", format!("VNPT_5G_{tag4}"))
            } else {
                ("f4:f2:6d", format!("FPT_Telecom_5G_{tag4}"))
            }
        }
        "US" => {
            if (h_ap & 1) == 0 {
                ("a4:2b:8c", format!("NETGEAR-{tag4}-5G"))
            } else {
                ("04:d4:c4", format!("Xfinity-{tag4}-5G"))
            }
        }
        "KR" => ("88:36:6c", format!("KT_GiGA_5G_{tag4}")),
        "GB" | "UK" => ("a4:2b:8c", format!("BT-Hub6-{tag4}-5G")),
        "DE" => ("04:d4:c4", format!("FRITZBox-{tag4}-5G")),
        "SG" => ("50:c7:bf", format!("Singtel-5G-{tag4}")),
        _ => ("50:c7:bf", format!("TP-Link_{tag4}_5G")),
    };
    let rb3 = ((h_ap >> 24) & 0xff) as u8;
    let rb4 = ((h_ap >> 32) & 0xff) as u8;
    let rb5 = (((h_ap >> 40) & 0xfe) as u8).max(0x04);
    let ap_bssid = format!("{router_oui}:{rb3:02x}:{rb4:02x}:{rb5:02x}");

    (wifi_mac, bt_mac, ap_bssid, ssid)
}

pub fn generate_phone_identity(conn: &Connection, data_root: &Path, phone: &PhoneProfile) -> Result<Value, String> {
    let mut rng = rand::rng();
    let serial: String = (0..12)
        .map(|_| {
            let chars = b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";
            chars[rng.random_range(0..chars.len())] as char
        })
        .collect();
    let ouis = vendor_ouis_for_preset(&phone.preset);
    let oui = ouis[rng.random_range(0..ouis.len())];
    let mb3: u8 = rng.random();
    let mb4: u8 = rng.random();
    let mb5: u8 = (rng.random::<u8>() & 0xfe).max(0x02);
    let wifi_mac = format!("{oui}:{mb3:02x}:{mb4:02x}:{mb5:02x}");
    let bt_mac = format!(
        "{}:{:02X}:{:02X}:{:02X}",
        oui.to_uppercase(),
        mb3,
        mb4,
        mb5.wrapping_add(1)
    );
    let mac = wifi_mac.clone();
    let imei = format!("35{:013}", rng.random_range(100_000_000_000_0u64..999_999_999_999_9u64));
    let (mcc, mnc, prefix) = country_sim_meta(&phone.country);
    let imsi_tail_len = 15usize.saturating_sub(mcc.len() + mnc.len());
    let imsi_tail: String = (0..imsi_tail_len)
        .map(|_| (b'0' + rng.random_range(0..10u8)) as char)
        .collect();
    let imsi = format!("{mcc}{mnc}{imsi_tail}");
    let cc = prefix.trim_start_matches('+');
    let iccid_prefix = format!("89{cc}{mnc}");
    let iccid_tail_len = 20usize.saturating_sub(iccid_prefix.len());
    let iccid_tail: String = (0..iccid_tail_len)
        .map(|_| (b'0' + rng.random_range(0..10u8)) as char)
        .collect();
    let iccid = format!("{iccid_prefix}{iccid_tail}");
    let msisdn = format!("{prefix}{:09}", rng.random_range(100_000_000u64..999_999_999u64));
    let (baseband, soc_model) = phone_runtime::preset_modem_meta(&phone.preset);

    let dir = data_root.join("phones").join(&phone.id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let target_days = phone.uptime_days.clamp(10, 30);
    let extra_hms: i64 = rng.random_range(1847..=82753);
    let virtual_boot_epoch = chrono::Utc::now()
        .timestamp()
        .saturating_sub(target_days * 86400 + extra_hms);
    let awake_ratio_pct: u64 = rng.random_range(52..=72);
    let boot_count: u32 = rng.random_range(9..=36);
    let battery_cycle_count: u32 = random_battery_cycle_count();
    let battery_design_uah = preset_battery_design_uah(&phone.preset);
    let battery_full_uah = aged_battery_full_uah(battery_design_uah, battery_cycle_count);

    let device_json = json!({
        "version": 2,
        "source": "seed",
        "serial": serial,
        "mac": mac,
        "wifi_mac": wifi_mac,
        "bt_mac": bt_mac,
        "preset": phone.preset,
        "arm_mode": phone.arm_mode,
        "uptime_days": target_days,
        "uptime_days_target": target_days,
        "virtual_boot_epoch": virtual_boot_epoch,
        "awake_ratio_pct": awake_ratio_pct,
        "boot_count": boot_count,
        "battery_cycle_count": battery_cycle_count,
        "battery_design_uah": battery_design_uah,
        "battery_full_uah": battery_full_uah,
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
        "baseband": baseband,
        "soc_model": soc_model,
        "serial": serial,
        "mac": mac,
        "wifi_mac": wifi_mac,
        "bt_mac": bt_mac,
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

pub fn ensure_phone_sim_json(conn: &Connection, data_root: &Path, phone: &mut PhoneProfile) {
    let trimmed = phone.sim_json.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        if let Ok(v) = generate_phone_identity(conn, data_root, phone) {
            phone.sim_json = serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into());
        }
        return;
    }

    // Backfill baseband, soc_model, and authentic ITU country-code ICCID prefix on existing phones
    let dir = data_root.join("phones").join(&phone.id);
    let modem_path = dir.join("modem.json");
    let mut obj = std::fs::read_to_string(&modem_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok())
        .or_else(|| serde_json::from_str::<serde_json::Map<String, Value>>(trimmed).ok())
        .unwrap_or_default();

    let (baseband, soc_model) = phone_runtime::preset_modem_meta(&phone.preset);
    let (def_mcc, def_mnc, dial_prefix) = country_sim_meta(&phone.country);
    let cc = dial_prefix.trim_start_matches('+');
    let mut changed = false;

    if obj.get("baseband").and_then(|v| v.as_str()) != Some(baseband) {
        obj.insert("baseband".into(), json!(baseband));
        changed = true;
    }
    if obj.get("soc_model").and_then(|v| v.as_str()) != Some(soc_model) {
        obj.insert("soc_model".into(), json!(soc_model));
        changed = true;
    }
    let mnc = obj
        .get("mnc")
        .and_then(|v| v.as_str())
        .unwrap_or(def_mnc)
        .to_string();
    let expected_prefix = format!("89{cc}{mnc}");
    let legacy_mcc_prefix = format!("89{def_mcc}{mnc}");
    if let Some(cur_iccid) = obj.get("iccid").and_then(|v| v.as_str()).map(|s| s.to_string()) {
        if cur_iccid.starts_with(&legacy_mcc_prefix) && !cur_iccid.starts_with(&expected_prefix) {
            let tail = &cur_iccid[legacy_mcc_prefix.len()..];
            let mut fixed = format!("{expected_prefix}{tail}");
            while fixed.len() < 20 {
                fixed.push('0');
            }
            fixed.truncate(20);
            obj.insert("iccid".into(), json!(fixed));
            changed = true;
        }
    }
    if changed || !modem_path.exists() {
        let updated = serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default();
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(&modem_path, &updated);
        }
        let _ = conn.execute(
            "UPDATE phones SET sim_json = ?1 WHERE id = ?2",
            params![updated, phone.id],
        );
        phone.sim_json = updated;
    }
}

pub fn rotate_phone_proxy(conn: &Connection, id: &str, select_index: Option<usize>) -> Result<PhoneProfile, String> {
    let phone = list_phones(conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
    let pool: Vec<String> = serde_json::from_str(&phone.proxy_rotation).unwrap_or_default();
    if pool.is_empty() {
        return Err("Chưa có danh sách Proxy xoay cho máy này.".to_string());
    }
    let next_idx = match select_index {
        Some(idx) => idx % pool.len(),
        None => {
            let cur_idx = pool.iter().position(|x| x == &phone.proxy);
            match cur_idx {
                Some(i) => (i + 1) % pool.len(),
                None => 0,
            }
        }
    };
    let next_proxy = pool[next_idx].clone();
    update_phone_meta(
        conn,
        id,
        PhoneUpdateMeta {
            proxy: Some(next_proxy),
            ..Default::default()
        },
    )
}

pub fn create_isolated_avd(phone_id: &str, preset: &str, platform: &str) -> Result<String, String> {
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

    let (target, sysdir, tag_id, tag_display, playstore) = resolve_avd_system_image(platform);

    let ini_path = avd_base.join(format!("{avd_name}.ini"));
    let ini_content = format!("avd.ini.encoding=UTF-8\npath={dir_str}\ntarget={target}\n");
    std::fs::write(&ini_path, ini_content).map_err(|e| e.to_string())?;

    let (width, height, density, mfg, model) = match preset {
        "poco-f6" => (1220, 2712, 480, "Xiaomi", "24069PC21G"),
        "lab-d" => (1080, 2400, 420, "samsung", "SM-S918B"),
        _ => (1080, 2400, 420, "samsung", "SM-A526B"),
    };

    let config_ini = format!(
        "PlayStore.enabled = {playstore}\n\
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
image.sysdir.1 = {sysdir}\n\
sdcard.size = 512 MB\n\
showDeviceFrame = no\n\
tag.display = {tag_display}\n\
tag.id = {tag_id}\n\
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

/// Enumerates live VM/modem processes on Windows (`PID|NAME|CMDLINE`) for orphan adoption & cleanup.
#[cfg(windows)]
fn list_live_vm_processes() -> Vec<(u32, String, String)> {
    let ps_cmd = "Get-CimInstance Win32_Process -Filter \"Name='qemu-system-x86_64.exe' OR Name='emulator.exe' OR Name='qemu-system-x86_64-headless.exe' OR Name='python.exe'\" | ForEach-Object { \"$($_.ProcessId)|$($_.Name)|$($_.CommandLine)\" }";
    let mut cmd = adb::hidden_command(&PathBuf::from("powershell.exe"));
    cmd.args(["-NoProfile", "-Command", ps_cmd]);
    let Ok(out) = adb::run_command_with_timeout(&mut cmd, 8) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut parts = line.splitn(3, '|');
        if let (Some(pid_s), Some(name), Some(cmdline)) = (parts.next(), parts.next(), parts.next()) {
            if let Ok(pid) = pid_s.trim().parse::<u32>() {
                rows.push((pid, name.trim().to_ascii_lowercase(), cmdline.trim().to_string()));
            }
        }
    }
    rows
}

#[cfg(not(windows))]
fn list_live_vm_processes() -> Vec<(u32, String, String)> {
    Vec::new()
}

fn extract_u16_after(haystack: &str, needle: &str) -> Option<u16> {
    let pos = haystack.find(needle)?;
    let tail = &haystack[pos + needle.len()..];
    let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// Adopts live AndroidHub VMs matching active DB rows (restoring `running` state & PID/QMP tracking)
/// and kills stale/deleted orphan emulator/QEMU/modem processes so they never leak gigabytes of RAM.
pub fn reconcile_orphan_vms(
    db: &std::sync::Arc<std::sync::Mutex<Connection>>,
    running_phones: &std::sync::Arc<std::sync::Mutex<HashMap<String, u32>>>,
    running_qmp: &std::sync::Arc<std::sync::Mutex<HashMap<String, u16>>>,
    running_modems: &std::sync::Arc<std::sync::Mutex<HashMap<String, u32>>>,
) -> Value {
    let procs = list_live_vm_processes();
    let phones = {
        let conn = db.lock().unwrap();
        list_phones(&conn).unwrap_or_default()
    };

    let mut adopted_phones: Vec<String> = Vec::new();
    let mut killed_orphans: Vec<Value> = Vec::new();
    let mut adopted_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let tracked_pids: std::collections::HashSet<u32> = running_phones
        .lock()
        .unwrap()
        .values()
        .copied()
        .collect();

    for (pid, name, cmdline) in &procs {
        let lower_cmd = cmdline.to_ascii_lowercase();
        if name == "qemu-system-x86_64.exe" && lower_cmd.contains("androidhubdata") {
            let matched = phones.iter().find(|p| {
                p.runtime == "qemu-redroid"
                    && (lower_cmd.contains(&p.id.to_ascii_lowercase())
                        || (!p.adb_serial.is_empty()
                            && lower_cmd.contains(&format!("hostfwd=tcp:{}", p.adb_serial.to_ascii_lowercase()))))
            });
            if let Some(p) = matched {
                let adb_port = extract_u16_after(&lower_cmd, "hostfwd=tcp:127.0.0.1:")
                    .or_else(|| p.adb_serial.rsplit_once(':').and_then(|(_, prt)| prt.parse().ok()))
                    .unwrap_or(6300);
                let serial = format!("127.0.0.1:{adb_port}");
                let qmp_port = extract_u16_after(&lower_cmd, "-qmp tcp:127.0.0.1:");
                let qmp_alive = qmp_port
                    .and_then(|qp| {
                        let addr: std::net::SocketAddr = format!("127.0.0.1:{qp}").parse().ok()?;
                        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(250)).ok()
                    })
                    .is_some();
                let already_tracked = tracked_pids.contains(pid);
                if already_tracked || qmp_alive || adb::resolve_online_serial("qemu-redroid", &serial).is_ok() {
                    running_phones.lock().unwrap().insert(p.id.clone(), *pid);
                    if let Some(qp) = qmp_port {
                        running_qmp.lock().unwrap().insert(p.id.clone(), qp);
                    }
                    let conn = db.lock().unwrap();
                    let _ = set_phone_serial(&conn, &p.id, &serial);
                    if !already_tracked {
                        let _ = set_phone_state(&conn, &p.id, "running");
                    }
                    adopted_ids.insert(p.id.clone());
                    adopted_phones.push(format!("{} (qemu pid={pid}, {serial})", p.name));
                } else {
                    adb::kill_pid(*pid);
                    killed_orphans.push(json!({ "pid": pid, "name": name, "reason": "unresponsive_qemu" }));
                }
            } else {
                adb::kill_pid(*pid);
                killed_orphans.push(json!({ "pid": pid, "name": name, "reason": "deleted_or_unknown_qemu" }));
            }
        } else if (name == "emulator.exe" || name == "qemu-system-x86_64-headless.exe")
            && lower_cmd.contains("ah_")
        {
            let matched = phones.iter().find(|p| {
                p.runtime == "avd"
                    && p.adb_serial.starts_with("ah_")
                    && lower_cmd.contains(&p.adb_serial.to_ascii_lowercase())
            });
            if let Some(p) = matched {
                let already_tracked = tracked_pids.contains(pid) || p.state == "booting";
                if already_tracked || adb::find_serial_for_avd(&p.adb_serial).is_some() {
                    if adopted_ids.insert(p.id.clone()) {
                        running_phones.lock().unwrap().insert(p.id.clone(), *pid);
                        if !already_tracked {
                            let conn = db.lock().unwrap();
                            let _ = set_phone_state(&conn, &p.id, "running");
                        }
                        adopted_phones.push(format!("{} (avd={}, pid={pid})", p.name, p.adb_serial));
                    }
                } else {
                    adb::kill_pid(*pid);
                    killed_orphans.push(json!({ "pid": pid, "name": name, "reason": "unresponsive_avd" }));
                }
            } else {
                adb::kill_pid(*pid);
                killed_orphans.push(json!({ "pid": pid, "name": name, "reason": "deleted_or_unknown_avd" }));
            }
        }
    }

    // Reconcile modem_sim.py helpers: adopt if phone was adopted, otherwise clean up orphan
    for (pid, name, cmdline) in &procs {
        if name == "python.exe" && cmdline.to_ascii_lowercase().contains("modem_sim.py") {
            let owner = adopted_ids
                .iter()
                .find(|id| cmdline.to_ascii_lowercase().contains(&id.to_ascii_lowercase()))
                .cloned();
            if let Some(pid_owner) = owner {
                running_modems.lock().unwrap().insert(pid_owner, *pid);
            } else {
                adb::kill_pid(*pid);
                killed_orphans.push(json!({ "pid": pid, "name": "modem_sim.py", "reason": "orphan_modem" }));
            }
        }
    }

    if !adopted_phones.is_empty() || !killed_orphans.is_empty() {
        let conn = db.lock().unwrap();
        crate::db::log_event(
            &conn,
            "INFO",
            "vm",
            &format!(
                "Reconciled VMs on startup: adopted={}, killed_orphans={}",
                adopted_phones.len(),
                killed_orphans.len()
            ),
        );
    }

    json!({
        "adopted": adopted_phones,
        "killed_orphans": killed_orphans,
    })
}

/// Lock-free phone launcher: never holds SQLite Mutex across adb/emulator/qemu subprocess calls.
pub fn start_phone_process_with_proxy(
    phone: &mut PhoneProfile,
    data_root: &Path,
    db: &std::sync::Arc<std::sync::Mutex<Connection>>,
    running_map: &std::sync::Arc<std::sync::Mutex<HashMap<String, u32>>>,
    running_modems: &std::sync::Arc<std::sync::Mutex<HashMap<String, u32>>>,
    local_proxy_port: Option<u16>,
    headless_scrcpy: bool,
) -> Result<StartPhoneOutcome, String> {
    {
        let conn = db.lock().unwrap();
        ensure_phone_sim_json(&conn, data_root, phone);
        if phone.runtime == "avd" {
            let norm = normalize_avd_platform(&phone.platform);
            if phone.platform != norm {
                let _ = conn.execute(
                    "UPDATE phones SET platform = ?1 WHERE id = ?2",
                    params![norm, phone.id],
                );
                phone.platform = norm.to_string();
            }
        }
    }

    let sim: Value = serde_json::from_str(&phone.sim_json).unwrap_or(Value::Null);
    let dev_serial = sim
        .get("serial")
        .and_then(|v| v.as_str())
        .unwrap_or("AH8812009911");
    let (resolved_wifi_mac, _, _, _) = resolve_phone_wifi_macs(phone);
    // Derive a distinct real-vendor unicast MAC for QEMU virtio-net (eth0) from wifi_mac + 2
    let dev_mac = {
        let parts: Vec<u8> = resolved_wifi_mac
            .split(':')
            .filter_map(|p| u8::from_str_radix(p, 16).ok())
            .collect();
        if parts.len() == 6 {
            format!(
                "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                parts[0],
                parts[1],
                parts[2],
                parts[3],
                parts[4],
                parts[5].wrapping_add(2)
            )
        } else {
            "a0:21:95:42:18:0c".to_string()
        }
    };
    let dev_mac = dev_mac.as_str();

    if phone.runtime == "qemu-redroid" {
        let existing_pid = running_map.lock().unwrap().get(&phone.id).copied();
        if let Some(pid) = existing_pid {
            if adb::is_pid_alive(pid) {
                if !phone.adb_serial.trim().is_empty()
                    && adb::resolve_online_serial("qemu-redroid", &phone.adb_serial).is_ok()
                {
                    let conn = db.lock().unwrap();
                    let _ = set_phone_state(&conn, &phone.id, "running");
                    return Ok(StartPhoneOutcome::AlreadyRunning);
                }
                return Ok(StartPhoneOutcome::Booting);
            } else {
                running_map.lock().unwrap().remove(&phone.id);
            }
        }
        let status = qemu_runner::inspect_vm_environment();
        if !status.qemu_ready {
            return Err(format!(
                "Chưa có qemu-system-x86_64.exe trong '{}'.",
                status.vm_pack_dir
            ));
        }
        let pack_dir = PathBuf::from(&status.vm_pack_dir);
        let phone_dir = pack_dir.join("phones").join(&phone.id);
        let _ = std::fs::create_dir_all(&phone_dir);
        let overlay = phone_dir.join("data.qcow2");
        let adb_port = phone_runtime::pick_free_port(6300);
        let modem_port = phone_runtime::pick_free_port(30100);

        if let Some(old_mpid) = running_modems.lock().unwrap().remove(&phone.id) {
            adb::kill_pid(old_mpid);
        }
        if let Some(mpid) = qemu_runner::spawn_modem_sim(data_root, &phone.id, modem_port) {
            running_modems.lock().unwrap().insert(phone.id.clone(), mpid);
        }

        if status.kernel_ready && status.initrd_ready && status.rootfs_ready {
            let base_data = pack_dir.join("data-template.img");
            if !status.qemu_img_path.is_empty() {
                let base_opt = if base_data.exists() {
                    Some(base_data.as_path())
                } else {
                    None
                };
                let target_gib = qemu_runner::preset_storage_gib(&phone.preset);
                qemu_runner::create_qcow2_disk_sized(
                    Path::new(&status.qemu_img_path),
                    &overlay,
                    base_opt,
                    target_gib,
                )?;
            }
            let luks_path = qemu_runner::default_luks_overlay_path();
            let luks_pipe = if luks_path.exists() {
                let pass = {
                    let conn = db.lock().unwrap();
                    qemu_runner::get_or_create_luks_passphrase(&conn).ok()
                };
                pass.and_then(|p| qemu_runner::spawn_luks_secret_pipe_with_retries(&p, 3, 25).ok())
            } else {
                None
            };
            let up = resolve_phone_uptime_profile(data_root, phone);
            let spawn_qemu_with_gpu = |host_virgl_gpu: bool| -> Result<std::process::Child, String> {
                let args = qemu_runner::build_qemu_launch_args_with_gpu_mode(
                    &pack_dir,
                    &phone_dir,
                    adb_port,
                    modem_port,
                    &phone.preset,
                    dev_serial,
                    dev_mac,
                    up.boot_offset_sec,
                    up.mono_offset_sec,
                    if luks_pipe.is_some() { Some(luks_path.as_path()) } else { None },
                    luks_pipe.as_deref(),
                    host_virgl_gpu,
                );
                let qemu_bin = PathBuf::from(&status.qemu_path);
                let mut cmd = adb::hidden_command(&qemu_bin);
                if let Some(qdir) = qemu_bin.parent() {
                    cmd.current_dir(qdir);
                }
                if host_virgl_gpu {
                    cmd.env("SDL_VIDEO_WINDOW_POS", "-32000,-32000")
                        .env("SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS", "0");
                }
                cmd.args(&args)
                    .spawn()
                    .map_err(|e| format!("Không chạy được QEMU: {e}"))
            };

            let mut child = spawn_qemu_with_gpu(true)?;
            std::thread::sleep(std::time::Duration::from_millis(600));
            let mut used_virgl = true;
            if let Ok(Some(_)) = child.try_wait() {
                // Automatic safe fallback to guest GPU mode on hosts without OpenGL/VirGL drivers
                used_virgl = false;
                child = spawn_qemu_with_gpu(false)?;
                std::thread::sleep(std::time::Duration::from_millis(250));
                if let Ok(Some(exit_st)) = child.try_wait() {
                    return Err(format!(
                        "QEMU thoát ngay khi khởi động ({exit_st}). Kiểm tra xem ổ data.qcow2 có đang bị máy khác khóa không."
                    ));
                }
            }
            let qpid = child.id();
            if used_virgl {
                qemu_runner::hide_qemu_helper_window_async(qpid);
            }
            running_map.lock().unwrap().insert(phone.id.clone(), qpid);
        } else if status.iso_ready {
            if !status.qemu_img_path.is_empty() {
                qemu_runner::create_qcow2_disk(Path::new(&status.qemu_img_path), &overlay, None)?;
            }
            let args = qemu_runner::build_qemu_iso_launch_args(
                Path::new(&status.iso_path),
                &overlay,
                adb_port,
                &phone.preset,
                dev_mac,
                &format!("{} [QEMU]", phone.name),
            );
            let child = std::process::Command::new(&status.qemu_path)
                .args(&args)
                .spawn()
                .map_err(|e| format!("Không chạy được QEMU ISO: {e}"))?;
            running_map.lock().unwrap().insert(phone.id.clone(), child.id());
        } else {
            return Err(format!(
                "QEMU đã sẵn sàng nhưng chưa có ảnh boot Android (bzImage + initrd.img + rootfs.img hoặc file ISO) trong '{}'. Hãy chạy runtime/kernel/build_vm_pack.sh trên Linux/WSL2 hoặc nạp ISO, hoặc dùng động cơ QEMU-AVD.",
                status.vm_pack_dir
            ));
        }

        let serial = format!("127.0.0.1:{adb_port}");
        {
            let conn = db.lock().unwrap();
            set_phone_serial(&conn, &phone.id, &serial)?;
            set_phone_state(&conn, &phone.id, "booting")?;
        }
        phone.adb_serial = serial;
        return Ok(StartPhoneOutcome::Booting);
    } else if phone.runtime == "avd" {
        if phone.adb_serial.trim().is_empty() || !phone.adb_serial.starts_with("ah_") {
            let avd_name = create_isolated_avd(&phone.id, &phone.preset, &phone.platform)?;
            {
                let conn = db.lock().unwrap();
                set_phone_serial(&conn, &phone.id, &avd_name)?;
            }
            phone.adb_serial = avd_name;
        }
        if adb::find_serial_for_avd(&phone.adb_serial).is_some() {
            let conn = db.lock().unwrap();
            set_phone_state(&conn, &phone.id, "running")?;
            return Ok(StartPhoneOutcome::AlreadyRunning);
        }
        let (emu, sdk_root) = adb::find_emulator()?;
        let icc_xml = phone_runtime::prepare_avd_icc_profile(data_root, Some(&sdk_root), phone);

        let mut cmd = adb::hidden_command(&emu);
        cmd.env("ANDROID_SDK_ROOT", &sdk_root)
            .env("ANDROID_HOME", &sdk_root)
            .args(["-avd", &phone.adb_serial, "-no-snapshot-load", "-gpu", "host"]);
        if let Some(icc) = icc_xml {
            cmd.args(["-icc-profile", &icc.to_string_lossy()]);
        }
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
        running_map.lock().unwrap().insert(phone.id.clone(), child.id());
        {
            let conn = db.lock().unwrap();
            set_phone_state(&conn, &phone.id, "booting")?;
        }
        return Ok(StartPhoneOutcome::Booting);
    }
    {
        let conn = db.lock().unwrap();
        set_phone_state(&conn, &phone.id, "running")?;
    }
    Ok(StartPhoneOutcome::AlreadyRunning)
}

pub fn stop_phone_process(
    phone: &PhoneProfile,
    db: &std::sync::Arc<std::sync::Mutex<Connection>>,
    running_map: &std::sync::Arc<std::sync::Mutex<HashMap<String, u32>>>,
) -> Result<(), String> {
    if phone.runtime == "avd" {
        if let Some(serial) = adb::find_serial_for_avd(&phone.adb_serial) {
            let _ = adb::adb_emu_kill(&serial);
        }
    }
    if let Some(pid) = running_map.lock().unwrap().remove(&phone.id) {
        adb::kill_pid(pid);
    }
    if phone.adb_serial.contains(':') {
        if let Ok(adb_bin) = adb::find_adb() {
            let mut disc = adb::hidden_command(&adb_bin);
            disc.args(["disconnect", &phone.adb_serial]);
            let _ = adb::run_command_with_timeout(&mut disc, 3);
        }
    }
    let conn = db.lock().unwrap();
    set_phone_state(&conn, &phone.id, "stopped")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_uptime_profile_is_organic_and_stable_across_restarts() {
        let tmp = std::env::temp_dir().join(format!("ah_up_test_{}", Uuid::new_v4().simple()));
        let mut phone = PhoneProfile {
            id: "test-phone-uptime".into(),
            name: "Test".into(),
            preset: "poco-f6".into(),
            platform: "android14-qemu".into(),
            runtime: "qemu-redroid".into(),
            adb_serial: String::new(),
            country: "JP".into(),
            locale: "ja-JP".into(),
            timezone: "Asia/Tokyo".into(),
            carrier: "NTT DOCOMO".into(),
            proxy: String::new(),
            state: "stopped".into(),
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

        let p1 = resolve_phone_uptime_profile(&tmp, &phone);
        assert!(p1.boot_offset_sec > 18 * 86400);
        assert!(p1.boot_offset_sec % 86400 != 0);
        assert!(p1.mono_offset_sec < p1.boot_offset_sec);
        assert!(p1.mono_offset_sec * 100 / p1.boot_offset_sec >= 51);
        assert!(p1.mono_offset_sec * 100 / p1.boot_offset_sec <= 73);
        assert!(p1.boot_count >= 9 && p1.boot_count <= 36);

        // Second start preserves exact same virtual_boot_epoch
        let p2 = resolve_phone_uptime_profile(&tmp, &phone);
        assert_eq!(p1.boot_epoch_sec, p2.boot_epoch_sec);
        assert_eq!(p1.boot_count, p2.boot_count);

        // Changing uptime_days regenerates virtual_boot_epoch to match new target
        phone.uptime_days = 25;
        let p3 = resolve_phone_uptime_profile(&tmp, &phone);
        assert!(p3.boot_offset_sec >= 25 * 86400);
        assert_ne!(p3.boot_epoch_sec, p1.boot_epoch_sec);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn vendor_ouis_match_samsung_for_s23_ultra_and_xiaomi_for_poco_f6() {
        let s23_ouis = vendor_ouis_for_preset("lab-d");
        assert!(s23_ouis.contains(&"a0:21:95") && s23_ouis.contains(&"94:35:0a"));
        assert!(!s23_ouis.contains(&"3c:5a:b4"), "lab-d must use Samsung OUI, not Pixel OUI");

        let a52_ouis = vendor_ouis_for_preset("lab-c");
        assert!(a52_ouis.contains(&"a0:21:95"));

        let poco_ouis = vendor_ouis_for_preset("poco-f6");
        assert!(poco_ouis.contains(&"7c:1d:d9") && poco_ouis.contains(&"64:cc:2e"));
    }

    #[test]
    fn persistent_battery_profile_randomizes_cycle_count_100_to_300_and_persists() {
        let tmp = std::env::temp_dir().join(format!("ah_batt_test_{}", Uuid::new_v4().simple()));
        let phone = PhoneProfile {
            id: "test-phone-batt".into(),
            name: "A52".into(),
            preset: "lab-c".into(),
            platform: "android14-qemu".into(),
            runtime: "qemu-redroid".into(),
            adb_serial: String::new(),
            country: "JP".into(),
            locale: "ja-JP".into(),
            timezone: "Asia/Tokyo".into(),
            carrier: "NTT DOCOMO".into(),
            proxy: String::new(),
            state: "stopped".into(),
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

        let b1 = resolve_phone_battery_profile(&tmp, &phone);
        assert!(b1.cycle_count >= 100 && b1.cycle_count <= 300);
        assert_eq!(b1.design_uah, 4_500_000);
        assert!(b1.full_uah < b1.design_uah && b1.full_uah >= 4_100_000);

        // Must persist across restarts
        let b2 = resolve_phone_battery_profile(&tmp, &phone);
        assert_eq!(b1, b2);

        assert_eq!(preset_battery_design_uah("lab-d"), 5_000_000);
        assert_eq!(preset_battery_design_uah("poco-f6"), 5_000_000);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
