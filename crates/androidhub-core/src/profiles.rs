use crate::{adb, phone_runtime};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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

pub fn start_profile_process(
    profile: &BrowserProfile,
    data_root: &Path,
    conn: &Connection,
    running_map: &mut HashMap<String, u32>,
    running_cdp: &mut HashMap<String, u16>,
) -> Result<u16, String> {
    let browser = find_browser_exe()
        .ok_or_else(|| "Không tìm thấy Chrome hoặc Edge trên máy.".to_string())?;
    let user_data = data_root.join("profiles").join(&profile.id);
    std::fs::create_dir_all(&user_data).map_err(|e| e.to_string())?;

    let cdp_port = phone_runtime::pick_free_port(9222);
    let mut cmd = std::process::Command::new(browser);
    cmd.arg(format!("--user-data-dir={}", user_data.display()))
        .arg(format!("--remote-debugging-port={cdp_port}"))
        .arg("--remote-allow-origins=*")
        .arg("--no-first-run")
        .arg("--no-default-browser-check");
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

pub fn get_profile_automation(
    profile_id: &str,
    cdp_port: u16,
    window_hidden: bool,
) -> Result<ProfileAutomationInfo, String> {
    let addr = format!("127.0.0.1:{cdp_port}");
    let mut ws_endpoint = String::new();
    let mut browser = String::new();

    for _ in 0..5 {
        if let Ok(mut stream) = TcpStream::connect_timeout(
            &addr.parse().map_err(|_| "Port CDP không hợp lệ".to_string())?,
            Duration::from_millis(800),
        ) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let req = format!(
                "GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{cdp_port}\r\nConnection: close\r\n\r\n"
            );
            if stream.write_all(req.as_bytes()).is_ok() {
                let mut buf = String::new();
                let _ = stream.read_to_string(&mut buf);
                if let Some((_, body)) = buf.split_once("\r\n\r\n") {
                    if let Ok(v) = serde_json::from_str::<Value>(body.trim()) {
                        ws_endpoint = v["webSocketDebuggerUrl"]
                            .as_str()
                            .unwrap_or("")
                            .to_string();
                        browser = v["Browser"].as_str().unwrap_or("Chromium").to_string();
                        if !ws_endpoint.is_empty() {
                            break;
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(350));
    }

    Ok(ProfileAutomationInfo {
        ok: !ws_endpoint.is_empty(),
        profile_id: profile_id.to_string(),
        cdp_port,
        http_endpoint: format!("http://127.0.0.1:{cdp_port}"),
        ws_endpoint,
        browser,
        window_hidden,
    })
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
