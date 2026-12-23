use rand::Rng;
use rusqlite::{params, Connection, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: i64,
    pub level: String,
    pub source: String,
    pub message: String,
    pub created_at: String,
}

pub fn open_and_migrate(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        PRAGMA synchronous = NORMAL;
        ",
    )?;

    conn.execute_batch(
        "
        BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS proxy_secrets (
            account TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS profiles (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            folder TEXT DEFAULT '',
            tags TEXT DEFAULT '[]',
            notes TEXT DEFAULT '',
            color TEXT DEFAULT '',
            muted INTEGER DEFAULT 0,
            cloud INTEGER DEFAULT 0,
            proxy TEXT DEFAULT '',
            proxy_password TEXT DEFAULT '',
            has_password INTEGER DEFAULT 0,
            saved_proxy TEXT DEFAULT '',
            proxy_rotation_count INTEGER DEFAULT 0,
            proxy_rotation_next INTEGER DEFAULT 0,
            proxy_rotation_label TEXT DEFAULT '',
            hardware TEXT DEFAULT '{}',
            draft INTEGER DEFAULT 0,
            revision INTEGER DEFAULT 1,
            deleted INTEGER DEFAULT 0,
            data_version INTEGER DEFAULT 1,
            browser_version TEXT DEFAULT 'Chromium',
            last_opened_at TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            state TEXT DEFAULT 'stopped',
            progress INTEGER DEFAULT 0,
            recovered INTEGER DEFAULT 0,
            window_hidden INTEGER DEFAULT 0,
            error TEXT DEFAULT '',
            plaintext_cookies TEXT DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS phones (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            preset TEXT DEFAULT 'poco-f6',
            platform TEXT DEFAULT 'android15',
            runtime TEXT DEFAULT 'avd',
            adb_serial TEXT DEFAULT '',
            country TEXT DEFAULT 'JP',
            locale TEXT DEFAULT 'ja-JP',
            timezone TEXT DEFAULT 'Asia/Tokyo',
            carrier TEXT DEFAULT 'NTT DOCOMO',
            proxy TEXT DEFAULT '',
            state TEXT DEFAULT 'stopped',
            deleted INTEGER DEFAULT 0,
            muted INTEGER DEFAULT 0,
            rest_mode INTEGER DEFAULT 0,
            folder TEXT DEFAULT '',
            tags TEXT DEFAULT '[]',
            notes TEXT DEFAULT '',
            gps_lat REAL DEFAULT 35.6762,
            gps_lon REAL DEFAULT 139.6503,
            sim_json TEXT DEFAULT '{}',
            proxy_rotation TEXT DEFAULT '[]',
            arm_mode TEXT DEFAULT 'ndk-arm64',
            uptime_days INTEGER DEFAULT 18,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS phone_apps (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            package_name TEXT DEFAULT '',
            apk_path TEXT NOT NULL,
            size_bytes INTEGER DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS proxies (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            protocol TEXT DEFAULT 'http',
            host TEXT NOT NULL,
            port INTEGER NOT NULL,
            username TEXT DEFAULT '',
            exit_ip TEXT DEFAULT '',
            country TEXT DEFAULT '',
            timezone TEXT DEFAULT '',
            lat REAL DEFAULT 0.0,
            lon REAL DEFAULT 0.0,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS backups (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL,
            file_path TEXT NOT NULL,
            size_bytes INTEGER DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            level TEXT NOT NULL,
            source TEXT NOT NULL,
            message TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        PRAGMA user_version = 13;
        COMMIT;
        ",
    )?;

    ensure_column(&conn, "phones", "folder", "TEXT DEFAULT ''")?;
    ensure_column(&conn, "phones", "tags", "TEXT DEFAULT '[]'")?;
    ensure_column(&conn, "phones", "notes", "TEXT DEFAULT ''")?;
    ensure_column(&conn, "phones", "gps_lat", "REAL DEFAULT 35.6762")?;
    ensure_column(&conn, "phones", "gps_lon", "REAL DEFAULT 139.6503")?;
    ensure_column(&conn, "phones", "sim_json", "TEXT DEFAULT '{}'")?;
    ensure_column(&conn, "phones", "proxy_rotation", "TEXT DEFAULT '[]'")?;
    ensure_column(&conn, "phones", "arm_mode", "TEXT DEFAULT 'ndk-arm64'")?;
    ensure_column(&conn, "phones", "uptime_days", "INTEGER DEFAULT 18")?;
    ensure_column(&conn, "proxies", "lat", "REAL DEFAULT 0.0")?;
    ensure_column(&conn, "proxies", "lon", "REAL DEFAULT 0.0")?;

    ensure_default_settings(&conn)?;
    Ok(conn)
}

fn ensure_column(conn: &Connection, table: &str, col: &str, typedef: &str) -> Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .collect();
    if !cols.iter().any(|c| c == col) {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {col} {typedef}"),
            [],
        )?;
    }
    Ok(())
}

fn ensure_default_settings(conn: &Connection) -> Result<()> {
    let has_api: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'api'", [], |r| r.get(0))
        .ok();
    if has_api.is_none() {
        let token = generate_api_token();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('api', ?1)",
            params![token],
        )?;
    }

    let has_app: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0))
        .ok();
    if has_app.is_none() {
        let app_cfg = serde_json::json!({
            "language": "vi",
            "ipChannel": "auto",
            "localApiPort": 51790
        })
        .to_string();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('app', ?1)",
            params![app_cfg],
        )?;
    }
    Ok(())
}

pub fn generate_api_token() -> String {
    let mut rng = rand::rng();
    let bytes: [u8; 24] = rng.random();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("ah_{hex}")
}

pub fn get_api_token(conn: &Connection) -> Result<String> {
    conn.query_row("SELECT value FROM settings WHERE key = 'api'", [], |r| r.get(0))
}

pub fn regenerate_api_token(conn: &Connection) -> Result<String> {
    let token = generate_api_token();
    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = 'api'",
        params![token],
    )?;
    Ok(token)
}

pub fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
        .ok()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn log_event(conn: &Connection, level: &str, source: &str, message: &str) {
    let now = chrono::Utc::now().to_rfc3339();
    let _ = conn.execute(
        "INSERT INTO logs (level, source, message, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![level, source, message, now],
    );
    let _ = conn.execute(
        "DELETE FROM logs WHERE id NOT IN (SELECT id FROM logs ORDER BY id DESC LIMIT 2000)",
        [],
    );
}

pub fn list_logs(conn: &Connection, limit: usize) -> std::result::Result<Vec<LogEntry>, String> {
    let lim = limit.clamp(1, 500) as i64;
    let mut stmt = conn
        .prepare("SELECT id, level, source, message, created_at FROM logs ORDER BY id DESC LIMIT ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![lim], |row| {
            Ok(LogEntry {
                id: row.get(0)?,
                level: row.get(1)?,
                source: row.get(2)?,
                message: row.get(3)?,
                created_at: row.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn clear_logs(conn: &Connection) -> std::result::Result<(), String> {
    conn.execute("DELETE FROM logs", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}
