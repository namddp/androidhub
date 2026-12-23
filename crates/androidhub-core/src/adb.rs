use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    pub model: String,
    pub product: String,
    pub device: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub serial: String,
    pub manufacturer: String,
    pub model: String,
    pub android_version: String,
    pub sdk: String,
    pub resolution: String,
    pub battery: String,
    pub uptime: String,
}

pub fn hidden_command(program: &PathBuf) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn find_android_sdk() -> Option<PathBuf> {
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local_app).join("Android").join("Sdk");
        if p.exists() {
            return Some(p);
        }
    }
    for key in ["ANDROID_SDK_ROOT", "ANDROID_HOME"] {
        if let Ok(val) = std::env::var(key) {
            let p = PathBuf::from(val);
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

pub fn find_adb() -> Result<PathBuf, String> {
    if let Some(sdk) = find_android_sdk() {
        let p = sdk.join("platform-tools").join("adb.exe");
        if p.exists() {
            return Ok(p);
        }
    }
    Ok(PathBuf::from("adb"))
}

pub fn find_emulator() -> Result<(PathBuf, PathBuf), String> {
    let sdk = find_android_sdk()
        .ok_or_else(|| "Không tìm thấy thư mục Android SDK trên máy.".to_string())?;
    let emu = sdk.join("emulator").join("emulator.exe");
    if !emu.exists() {
        return Err(format!("Không tìm thấy emulator.exe tại {}", emu.display()));
    }
    Ok((emu, sdk))
}

pub fn list_adb_devices() -> Result<Vec<AdbDevice>, String> {
    let adb = find_adb()?;
    let out = hidden_command(&adb)
        .args(["devices", "-l"])
        .output()
        .map_err(|e| format!("Không chạy được adb: {e}"))?;

    let text = String::from_utf8_lossy(&out.stdout);
    let mut list = Vec::new();
    for line in text.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let mut model = String::new();
        let mut product = String::new();
        let mut device = String::new();
        for tok in &parts[2..] {
            if let Some(v) = tok.strip_prefix("model:") {
                model = v.to_string();
            } else if let Some(v) = tok.strip_prefix("product:") {
                product = v.to_string();
            } else if let Some(v) = tok.strip_prefix("device:") {
                device = v.to_string();
            }
        }
        list.push(AdbDevice {
            serial: parts[0].to_string(),
            state: parts[1].to_string(),
            model,
            product,
            device,
        });
    }
    Ok(list)
}

pub fn find_serial_for_avd(avd_name: &str) -> Option<String> {
    let adb = find_adb().ok()?;
    let devices = list_adb_devices().ok()?;
    for dev in devices {
        if dev.state != "device" || !dev.serial.starts_with("emulator-") {
            continue;
        }
        let out = hidden_command(&adb)
            .args(["-s", &dev.serial, "emu", "avd", "name"])
            .output()
            .ok()?;
        let first_line = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if first_line == avd_name {
            return Some(dev.serial);
        }
    }
    None
}

pub fn resolve_online_serial(runtime: &str, stored_serial: &str) -> Result<String, String> {
    if runtime == "avd" {
        if let Some(emu_serial) = find_serial_for_avd(stored_serial) {
            return Ok(emu_serial);
        }
        return Err(format!(
            "Máy ảo '{stored_serial}' chưa khởi động xong hoặc đã tắt. Hãy đợi máy lên màn hình chính."
        ));
    }
    if stored_serial.trim().is_empty() {
        return Err("Chưa gắn ADB serial cho thiết bị này.".to_string());
    }
    Ok(stored_serial.to_string())
}

pub fn adb_shell(serial: &str, args: &[&str]) -> Result<String, String> {
    let adb = find_adb()?;
    let mut cmd = hidden_command(&adb);
    cmd.args(["-s", serial, "shell"]);
    cmd.args(args);
    let out = cmd.output().map_err(|e| format!("Lỗi adb shell: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ADB lỗi: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn adb_tap(serial: &str, x: i32, y: i32) -> Result<(), String> {
    adb_shell(serial, &["input", "tap", &x.to_string(), &y.to_string()])?;
    Ok(())
}

pub fn adb_swipe(serial: &str, x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u32) -> Result<(), String> {
    let dur = duration_ms.clamp(50, 5000).to_string();
    adb_shell(
        serial,
        &[
            "input",
            "swipe",
            &x1.to_string(),
            &y1.to_string(),
            &x2.to_string(),
            &y2.to_string(),
            &dur,
        ],
    )?;
    Ok(())
}

pub fn adb_text(serial: &str, text: &str) -> Result<(), String> {
    let clean: String = text
        .chars()
        .take(300)
        .filter(|c| c.is_ascii() && !c.is_control())
        .collect();
    let escaped = clean.replace(' ', "%s");
    adb_shell(serial, &["input", "text", &escaped])?;
    Ok(())
}

pub fn adb_key(serial: &str, key: &str) -> Result<(), String> {
    let keycode = match key {
        "home" => "KEYCODE_HOME",
        "back" => "KEYCODE_BACK",
        "recents" => "KEYCODE_APP_SWITCH",
        "enter" => "KEYCODE_ENTER",
        "delete" => "KEYCODE_DEL",
        "tab" => "KEYCODE_TAB",
        "escape" => "KEYCODE_ESCAPE",
        "up" => "KEYCODE_DPAD_UP",
        "down" => "KEYCODE_DPAD_DOWN",
        "left" => "KEYCODE_DPAD_LEFT",
        "right" => "KEYCODE_DPAD_RIGHT",
        "power" => "KEYCODE_POWER",
        "volume_up" => "KEYCODE_VOLUME_UP",
        "volume_down" => "KEYCODE_VOLUME_DOWN",
        other => other,
    };
    adb_shell(serial, &["input", "keyevent", keycode])?;
    Ok(())
}

pub fn adb_open_url(serial: &str, url: &str) -> Result<(), String> {
    adb_shell(
        serial,
        &["am", "start", "-a", "android.intent.action.VIEW", "-d", url],
    )?;
    Ok(())
}

pub fn adb_install_apk(serial: &str, apk_path: &str) -> Result<String, String> {
    let adb = find_adb()?;
    let out = hidden_command(&adb)
        .args(["-s", serial, "install", "-r", apk_path])
        .output()
        .map_err(|e| format!("Lỗi cài APK: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(if stderr.is_empty() { stdout } else { stderr });
    }
    Ok(stdout)
}

pub fn adb_screenshot_base64(serial: &str) -> Result<String, String> {
    let adb = find_adb()?;
    let out = hidden_command(&adb)
        .args(["-s", serial, "exec-out", "screencap", "-p"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Lỗi chụp màn hình: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(format!(
            "Không chụp được màn hình: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(&out.stdout))
}

pub fn adb_device_info(serial: &str) -> Result<DeviceInfo, String> {
    let raw = adb_shell(
        serial,
        &[
            "sh",
            "-c",
            "echo M=$(getprop ro.product.manufacturer); echo O=$(getprop ro.product.model); echo R=$(getprop ro.build.version.release); echo S=$(getprop ro.build.version.sdk); echo W=$(wm size | tail -n 1); echo B=$(dumpsys battery | grep level | head -n 1); echo U=$(uptime -p 2>/dev/null || uptime)",
        ],
    )?;
    let mut info = DeviceInfo {
        serial: serial.to_string(),
        manufacturer: String::new(),
        model: String::new(),
        android_version: String::new(),
        sdk: String::new(),
        resolution: String::new(),
        battery: String::new(),
        uptime: String::new(),
    };
    for line in raw.lines() {
        if let Some(v) = line.strip_prefix("M=") {
            info.manufacturer = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("O=") {
            info.model = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("R=") {
            info.android_version = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("S=") {
            info.sdk = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("W=") {
            info.resolution = v.replace("Physical size:", "").trim().to_string();
        } else if let Some(v) = line.strip_prefix("B=") {
            info.battery = v.replace("level:", "").trim().to_string();
        } else if let Some(v) = line.strip_prefix("U=") {
            info.uptime = v.trim().to_string();
        }
    }
    Ok(info)
}

pub fn adb_emu_kill(serial: &str) -> Result<(), String> {
    let adb = find_adb()?;
    let _ = hidden_command(&adb)
        .args(["-s", serial, "emu", "kill"])
        .output();
    Ok(())
}

pub fn adb_set_gps(serial: &str, lat: f64, lon: f64) -> Result<(), String> {
    if serial.starts_with("emulator-") {
        let adb = find_adb()?;
        let out = hidden_command(&adb)
            .args(["-s", serial, "emu", "geo", "fix", &lon.to_string(), &lat.to_string()])
            .output()
            .map_err(|e| format!("Lỗi đặt GPS: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        return Ok(());
    }
    adb_shell(
        serial,
        &[
            "settings",
            "put",
            "secure",
            "mock_location_coords",
            &format!("{lat},{lon}"),
        ],
    )?;
    Ok(())
}

pub fn adb_set_timezone(serial: &str, timezone: &str) -> Result<(), String> {
    let _ = adb_shell(serial, &["settings", "put", "global", "auto_time_zone", "0"]);
    let _ = adb_shell(serial, &["setprop", "persist.sys.timezone", timezone]);
    let _ = adb_shell(serial, &["service", "call", "alarm", "3", "s16", timezone]);
    Ok(())
}

pub fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).output();
    }
}
