use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyEntry {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub exit_ip: String,
    pub country: String,
    pub timezone: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyCheckResult {
    pub id: String,
    pub ok: bool,
    pub latency_ms: u128,
    pub detail: String,
}

pub fn list_proxies(conn: &Connection) -> Result<Vec<ProxyEntry>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, protocol, host, port, username, exit_ip, country, timezone, created_at
             FROM proxies ORDER BY created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ProxyEntry {
                id: row.get(0)?,
                name: row.get(1)?,
                protocol: row.get(2)?,
                host: row.get(3)?,
                port: row.get::<_, i64>(4)? as u16,
                username: row.get(5)?,
                exit_ip: row.get(6)?,
                country: row.get(7)?,
                timezone: row.get(8)?,
                created_at: row.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn add_proxy(
    conn: &Connection,
    name: &str,
    protocol: &str,
    host: &str,
    port: u16,
    username: &str,
    password: &str,
) -> Result<ProxyEntry, String> {
    let id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO proxies (id, name, protocol, host, port, username, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, name, protocol, host, port as i64, username, now],
    )
    .map_err(|e| e.to_string())?;

    if !password.is_empty() {
        let _ = crate::credentials::save_proxy_secret(&id, password);
        let _ = conn.execute(
            "INSERT INTO proxy_secrets (account, value) VALUES (?1, ?2)
             ON CONFLICT(account) DO UPDATE SET value = excluded.value",
            params![id, password],
        );
    }

    Ok(ProxyEntry {
        id,
        name: name.to_string(),
        protocol: protocol.to_string(),
        host: host.to_string(),
        port,
        username: username.to_string(),
        exit_ip: String::new(),
        country: String::new(),
        timezone: String::new(),
        created_at: now,
    })
}

pub fn delete_proxy(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM proxies WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    let _ = conn.execute("DELETE FROM proxy_secrets WHERE account = ?1", params![id]);
    Ok(())
}

pub fn check_proxy_tcp(conn: &Connection, id: &str) -> Result<ProxyCheckResult, String> {
    let list = list_proxies(conn)?;
    let proxy = list
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy proxy".to_string())?;

    let addr_str = format!("{}:{}", proxy.host, proxy.port);
    let start = Instant::now();
    let addr = addr_str
        .to_socket_addrs()
        .map_err(|e| format!("Không phân giải được tên miền: {e}"))?
        .next()
        .ok_or_else(|| "Không tìm thấy địa chỉ IP".to_string())?;

    match TcpStream::connect_timeout(&addr, Duration::from_secs(4)) {
        Ok(_) => {
            let latency_ms = start.elapsed().as_millis();
            let ip_str = addr.ip().to_string();
            let _ = conn.execute(
                "UPDATE proxies SET exit_ip = ?1 WHERE id = ?2",
                params![ip_str, id],
            );
            Ok(ProxyCheckResult {
                id: id.to_string(),
                ok: true,
                latency_ms,
                detail: format!("Kết nối OK ({ip_str}, {latency_ms} ms)"),
            })
        }
        Err(e) => Ok(ProxyCheckResult {
            id: id.to_string(),
            ok: false,
            latency_ms: start.elapsed().as_millis(),
            detail: format!("Không kết nối được: {e}"),
        }),
    }
}
