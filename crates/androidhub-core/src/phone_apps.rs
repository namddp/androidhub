use crate::adb;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneApp {
    pub id: String,
    pub name: String,
    pub package_name: String,
    pub apk_path: String,
    pub size_bytes: i64,
    pub created_at: String,
}

pub fn list_apps(conn: &Connection) -> Result<Vec<PhoneApp>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, package_name, apk_path, size_bytes, created_at
             FROM phone_apps ORDER BY created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(PhoneApp {
                id: row.get(0)?,
                name: row.get(1)?,
                package_name: row.get(2)?,
                apk_path: row.get(3)?,
                size_bytes: row.get(4)?,
                created_at: row.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn add_apk(
    conn: &Connection,
    data_root: &Path,
    src_apk_path: &str,
    custom_name: Option<&str>,
) -> Result<PhoneApp, String> {
    let src = Path::new(src_apk_path);
    if !src.exists() {
        return Err("Không tìm thấy file APK được chọn.".to_string());
    }
    let id = Uuid::new_v4().to_string();
    let file_name = src
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("app.apk");
    let display_name = custom_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| file_name.trim_end_matches(".apk").to_string());

    let apps_dir = data_root.join("phone-apps");
    std::fs::create_dir_all(&apps_dir).map_err(|e| e.to_string())?;
    let dest = apps_dir.join(format!("{}_{}", &id[..8], file_name));
    std::fs::copy(src, &dest).map_err(|e| format!("Không chép được file APK: {e}"))?;

    let size_bytes = std::fs::metadata(&dest).map(|m| m.len() as i64).unwrap_or(0);
    let now = chrono::Utc::now().to_rfc3339();
    let dest_str = dest.to_string_lossy().to_string();

    conn.execute(
        "INSERT INTO phone_apps (id, name, package_name, apk_path, size_bytes, created_at)
         VALUES (?1, ?2, '', ?3, ?4, ?5)",
        params![id, display_name, dest_str, size_bytes, now],
    )
    .map_err(|e| e.to_string())?;

    Ok(PhoneApp {
        id,
        name: display_name,
        package_name: String::new(),
        apk_path: dest_str,
        size_bytes,
        created_at: now,
    })
}

pub fn delete_app(conn: &Connection, id: &str) -> Result<(), String> {
    let apk_path: Option<String> = conn
        .query_row("SELECT apk_path FROM phone_apps WHERE id = ?1", params![id], |r| r.get(0))
        .ok();
    conn.execute("DELETE FROM phone_apps WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    if let Some(p) = apk_path {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

pub fn install_app_on_serial(serial: &str, apk_path: &str) -> Result<String, String> {
    adb::adb_install_apk(serial, apk_path)
}
