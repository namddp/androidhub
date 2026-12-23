use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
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
    pub lat: f64,
    pub lon: f64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyCheckResult {
    pub id: String,
    pub ok: bool,
    pub latency_ms: u128,
    pub exit_ip: String,
    pub country: String,
    pub timezone: String,
    pub lat: f64,
    pub lon: f64,
    pub detail: String,
}

pub fn list_proxies(conn: &Connection) -> Result<Vec<ProxyEntry>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, protocol, host, port, username, exit_ip, country, timezone, lat, lon, created_at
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
                lat: row.get::<_, f64>(9).unwrap_or(0.0),
                lon: row.get::<_, f64>(10).unwrap_or(0.0),
                created_at: row.get(11)?,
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
        lat: 0.0,
        lon: 0.0,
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
        Ok(mut stream) => {
            let latency_ms = start.elapsed().as_millis();
            let mut exit_ip = addr.ip().to_string();
            let mut country = String::new();
            let mut timezone = String::new();
            let mut lat = 0.0_f64;
            let mut lon = 0.0_f64;

            // Try querying ip-api.com via HTTP proxy if protocol is http
            if proxy.protocol == "http" {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
                let req = "GET http://ip-api.com/json/?fields=status,countryCode,timezone,lat,lon,query HTTP/1.1\r\nHost: ip-api.com\r\nConnection: close\r\n\r\n";
                if stream.write_all(req.as_bytes()).is_ok() {
                    let mut buf = String::new();
                    let _ = stream.read_to_string(&mut buf);
                    if let Some((_, body)) = buf.split_once("\r\n\r\n") {
                        if let Ok(v) = serde_json::from_str::<Value>(body.trim()) {
                            if v.get("status").and_then(|s| s.as_str()) == Some("success") {
                                exit_ip = v["query"].as_str().unwrap_or(&exit_ip).to_string();
                                country = v["countryCode"].as_str().unwrap_or("").to_string();
                                timezone = v["timezone"].as_str().unwrap_or("").to_string();
                                lat = v["lat"].as_f64().unwrap_or(0.0);
                                lon = v["lon"].as_f64().unwrap_or(0.0);
                            }
                        }
                    }
                }
            }

            let _ = conn.execute(
                "UPDATE proxies SET exit_ip = ?1, country = ?2, timezone = ?3, lat = ?4, lon = ?5 WHERE id = ?6",
                params![exit_ip, country, timezone, lat, lon, id],
            );

            let region_info = if country.is_empty() {
                format!("{exit_ip}, {latency_ms} ms")
            } else {
                format!("{exit_ip} • {country} ({timezone}), {latency_ms} ms")
            };

            Ok(ProxyCheckResult {
                id: id.to_string(),
                ok: true,
                latency_ms,
                exit_ip,
                country,
                timezone,
                lat,
                lon,
                detail: format!("Kết nối OK ({region_info})"),
            })
        }
        Err(e) => Ok(ProxyCheckResult {
            id: id.to_string(),
            ok: false,
            latency_ms: start.elapsed().as_millis(),
            exit_ip: String::new(),
            country: String::new(),
            timezone: String::new(),
            lat: 0.0,
            lon: 0.0,
            detail: format!("Không kết nối được: {e}"),
        }),
    }
}

pub fn build_singbox_config(
    out_path: &Path,
    inbound_port: u16,
    protocol: &str,
    server: &str,
    server_port: u16,
    username: &str,
    password: &str,
) -> Result<(), String> {
    let outbound = if server.trim().is_empty() {
        json!({ "type": "direct", "tag": "proxy" })
    } else {
        let mut obj = json!({
            "type": if protocol == "socks5" { "socks" } else { "http" },
            "tag": "proxy",
            "server": server,
            "server_port": server_port,
        });
        if !username.is_empty() {
            obj["username"] = json!(username);
            obj["password"] = json!(password);
        }
        obj
    };

    let cfg = json!({
        "log": { "level": "warn" },
        "inbounds": [
            {
                "type": "mixed",
                "tag": "mixed-in",
                "listen": "127.0.0.1",
                "listen_port": inbound_port
            }
        ],
        "outbounds": [
            outbound,
            { "type": "direct", "tag": "direct" }
        ]
    });

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_path, serde_json::to_string_pretty(&cfg).unwrap())
        .map_err(|e| e.to_string())
}
