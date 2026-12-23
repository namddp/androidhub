use rand::Rng;
use rusqlite::{params, Connection, Result};
use std::path::Path;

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
                browser_version TEXT DEFAULT '134',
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
                preset TEXT DEFAULT 'lab-c',
                platform TEXT DEFAULT 'android14',
                runtime TEXT DEFAULT 'adb',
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
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS proxies (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                protocol TEXT DEFAULT 'socks5',
                host TEXT NOT NULL,
                port INTEGER NOT NULL,
                username TEXT DEFAULT '',
                exit_ip TEXT DEFAULT '',
                country TEXT DEFAULT '',
                timezone TEXT DEFAULT '',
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
            PRAGMA user_version = 12;
            COMMIT;
            ",
    )?;

    ensure_default_settings(&conn)?;
    Ok(conn)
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
