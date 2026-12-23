use crate::adb;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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
) -> Result<(), String> {
    let browser = find_browser_exe()
        .ok_or_else(|| "Không tìm thấy Chrome hoặc Edge trên máy.".to_string())?;
    let user_data = data_root.join("profiles").join(&profile.id);
    std::fs::create_dir_all(&user_data).map_err(|e| e.to_string())?;

    let mut cmd = std::process::Command::new(browser);
    cmd.arg(format!("--user-data-dir={}", user_data.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check");
    if !profile.proxy.trim().is_empty() {
        cmd.arg(format!("--proxy-server={}", profile.proxy.trim()));
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("Không mở được trình duyệt: {e}"))?;
    running_map.insert(profile.id.clone(), child.id());
    set_profile_state(conn, &profile.id, "running")
}

pub fn stop_profile_process(
    id: &str,
    conn: &Connection,
    running_map: &mut HashMap<String, u32>,
) -> Result<(), String> {
    if let Some(pid) = running_map.remove(id) {
        adb::kill_pid(pid);
    }
    set_profile_state(conn, id, "stopped")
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
