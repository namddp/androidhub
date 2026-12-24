use base64::Engine;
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

/// RFC 1928 + RFC 1929 SOCKS5 handshake & CONNECT to target domain:port
pub fn socks5_connect_domain(
    stream: &mut TcpStream,
    username: &str,
    password: &str,
    target_host: &str,
    target_port: u16,
) -> Result<(), String> {
    let methods: Vec<u8> = if !username.is_empty() {
        vec![0x05, 0x02, 0x00, 0x02]
    } else {
        vec![0x05, 0x01, 0x00]
    };
    stream
        .write_all(&methods)
        .map_err(|e| format!("SOCKS5 greeting lỗi: {e}"))?;

    let mut greeting_resp = [0u8; 2];
    stream
        .read_exact(&mut greeting_resp)
        .map_err(|e| format!("SOCKS5 không phản hồi: {e}"))?;
    if greeting_resp[0] != 0x05 {
        return Err("Server không phải SOCKS5".into());
    }
    match greeting_resp[1] {
        0x00 => {}
        0x02 => {
            let u = username.as_bytes();
            let p = password.as_bytes();
            if u.len() > 255 || p.len() > 255 {
                return Err("SOCKS5 user/pass quá dài".into());
            }
            let mut auth = Vec::with_capacity(3 + u.len() + p.len());
            auth.push(0x01);
            auth.push(u.len() as u8);
            auth.extend_from_slice(u);
            auth.push(p.len() as u8);
            auth.extend_from_slice(p);
            stream
                .write_all(&auth)
                .map_err(|e| format!("SOCKS5 auth gửi lỗi: {e}"))?;
            let mut auth_resp = [0u8; 2];
            stream
                .read_exact(&mut auth_resp)
                .map_err(|e| format!("SOCKS5 auth đọc lỗi: {e}"))?;
            if auth_resp[1] != 0x00 {
                return Err("SOCKS5 sai tài khoản/mật khẩu".into());
            }
        }
        0xFF => return Err("SOCKS5 từ chối phương thức xác thực".into()),
        other => return Err(format!("SOCKS5 method không hỗ trợ: {other}")),
    }

    let h = target_host.as_bytes();
    let mut req = Vec::with_capacity(7 + h.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, h.len() as u8]);
    req.extend_from_slice(h);
    req.extend_from_slice(&target_port.to_be_bytes());
    stream
        .write_all(&req)
        .map_err(|e| format!("SOCKS5 CONNECT lỗi: {e}"))?;

    let mut head = [0u8; 4];
    stream
        .read_exact(&mut head)
        .map_err(|e| format!("SOCKS5 CONNECT phản hồi lỗi: {e}"))?;
    if head[1] != 0x00 {
        return Err(format!("SOCKS5 CONNECT thất bại (code {})", head[1]));
    }
    match head[3] {
        0x01 => {
            let mut skip = [0u8; 6];
            let _ = stream.read_exact(&mut skip);
        }
        0x03 => {
            let mut len = [0u8; 1];
            let _ = stream.read_exact(&mut len);
            let mut skip = vec![0u8; len[0] as usize + 2];
            let _ = stream.read_exact(&mut skip);
        }
        0x04 => {
            let mut skip = [0u8; 18];
            let _ = stream.read_exact(&mut skip);
        }
        _ => {}
    }
    Ok(())
}

pub fn parse_http_json_body(raw: &str) -> Option<Value> {
    let (_, body) = raw.split_once("\r\n\r\n")?;
    let trimmed = body.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    // Handle chunked or prefixed body by extracting outermost JSON object
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    serde_json::from_str::<Value>(&trimmed[start..=end]).ok()
}

pub fn check_proxy_adhoc(
    id: &str,
    protocol: &str,
    host: &str,
    port: u16,
    username: &str,
    password: &str,
) -> Result<ProxyCheckResult, String> {
    let addr_str = format!("{host}:{port}");
    let start = Instant::now();
    let addr = addr_str
        .to_socket_addrs()
        .map_err(|e| format!("Không phân giải được tên miền: {e}"))?
        .next()
        .ok_or_else(|| "Không tìm thấy địa chỉ IP".to_string())?;

    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_secs(4)) {
        Ok(s) => s,
        Err(e) => {
            return Ok(ProxyCheckResult {
                id: id.to_string(),
                ok: false,
                latency_ms: start.elapsed().as_millis(),
                exit_ip: String::new(),
                country: String::new(),
                timezone: String::new(),
                lat: 0.0,
                lon: 0.0,
                detail: format!("Không kết nối được: {e}"),
            })
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));

    let mut exit_ip = addr.ip().to_string();
    let mut country = String::new();
    let mut timezone = String::new();
    let mut lat = 0.0_f64;
    let mut lon = 0.0_f64;

    if protocol.eq_ignore_ascii_case("socks5") {
        if let Err(err) = socks5_connect_domain(&mut stream, username, password, "ip-api.com", 80) {
            return Ok(ProxyCheckResult {
                id: id.to_string(),
                ok: false,
                latency_ms: start.elapsed().as_millis(),
                exit_ip: String::new(),
                country: String::new(),
                timezone: String::new(),
                lat: 0.0,
                lon: 0.0,
                detail: err,
            });
        }
        let req = "GET /json/?fields=status,countryCode,timezone,lat,lon,query HTTP/1.1\r\nHost: ip-api.com\r\nConnection: close\r\n\r\n";
        if stream.write_all(req.as_bytes()).is_ok() {
            let mut buf = String::new();
            let _ = stream.read_to_string(&mut buf);
            if let Some(v) = parse_http_json_body(&buf) {
                if v.get("status").and_then(|s| s.as_str()) == Some("success") {
                    exit_ip = v["query"].as_str().unwrap_or(&exit_ip).to_string();
                    country = v["countryCode"].as_str().unwrap_or("").to_string();
                    timezone = v["timezone"].as_str().unwrap_or("").to_string();
                    lat = v["lat"].as_f64().unwrap_or(0.0);
                    lon = v["lon"].as_f64().unwrap_or(0.0);
                }
            }
        }
    } else {
        let auth_hdr = if !username.is_empty() {
            let cred = base64::engine::general_purpose::STANDARD
                .encode(format!("{username}:{password}"));
            format!("Proxy-Authorization: Basic {cred}\r\n")
        } else {
            String::new()
        };
        let req = format!(
            "GET http://ip-api.com/json/?fields=status,countryCode,timezone,lat,lon,query HTTP/1.1\r\nHost: ip-api.com\r\n{auth_hdr}Connection: close\r\n\r\n"
        );
        if stream.write_all(req.as_bytes()).is_ok() {
            let mut buf = String::new();
            let _ = stream.read_to_string(&mut buf);
            if buf.starts_with("HTTP/1.1 407") || buf.starts_with("HTTP/1.0 407") {
                return Ok(ProxyCheckResult {
                    id: id.to_string(),
                    ok: false,
                    latency_ms: start.elapsed().as_millis(),
                    exit_ip: String::new(),
                    country: String::new(),
                    timezone: String::new(),
                    lat: 0.0,
                    lon: 0.0,
                    detail: "HTTP Proxy yêu cầu xác thực (407 Proxy Authentication Required)".into(),
                });
            }
            if let Some(v) = parse_http_json_body(&buf) {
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

    let latency_ms = start.elapsed().as_millis();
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

pub fn check_proxy_tcp(conn: &Connection, id: &str) -> Result<ProxyCheckResult, String> {
    let list = list_proxies(conn)?;
    let proxy = list
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy proxy".to_string())?;

    let password: String = crate::credentials::read_proxy_secret(id)
        .ok()
        .flatten()
        .or_else(|| {
            conn.query_row(
                "SELECT value FROM proxy_secrets WHERE account = ?1",
                [id],
                |r| r.get(0),
            )
            .ok()
        })
        .unwrap_or_default();

    let res = check_proxy_adhoc(
        id,
        &proxy.protocol,
        &proxy.host,
        proxy.port,
        &proxy.username,
        &password,
    )?;

    if res.ok {
        update_proxy_check_result(conn, id, &res);
    }
    Ok(res)
}

pub fn update_proxy_check_result(conn: &Connection, id: &str, res: &ProxyCheckResult) {
    let _ = conn.execute(
        "UPDATE proxies SET exit_ip = ?1, country = ?2, timezone = ?3, lat = ?4, lon = ?5 WHERE id = ?6",
        params![res.exit_ip, res.country, res.timezone, res.lat, res.lon, id],
    );
}

/// Builds a multi-protocol sing-box 1.12+ config (`http`, `socks5`, `ss`/shadowsocks with multiplex,
/// `vless`, `trojan`) with remote DNS routed through proxy and UDP/QUIC port-443 leak blocking.
pub fn build_singbox_config(
    out_path: &Path,
    inbound_port: u16,
    protocol: &str,
    server: &str,
    server_port: u16,
    username: &str,
    password: &str,
) -> Result<(), String> {
    let cfg = build_singbox_config_json(
        inbound_port,
        protocol,
        server,
        server_port,
        username,
        password,
        None,
    );
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_path, serde_json::to_string_pretty(&cfg).unwrap())
        .map_err(|e| e.to_string())
}

pub fn build_singbox_config_json(
    inbound_port: u16,
    protocol: &str,
    server: &str,
    server_port: u16,
    username: &str,
    password: &str,
    extra_sni: Option<&str>,
) -> Value {
    let proto = protocol.trim().to_ascii_lowercase();
    let has_server = !server.trim().is_empty() && server_port > 0;
    let outbound = if !has_server {
        json!({ "type": "direct", "tag": "proxy" })
    } else {
        match proto.as_str() {
            "ss" | "shadowsocks" => {
                let method = if username.trim().is_empty() {
                    "aes-256-gcm"
                } else {
                    username.trim()
                };
                json!({
                    "type": "shadowsocks",
                    "tag": "proxy",
                    "server": server,
                    "server_port": server_port,
                    "method": method,
                    "password": password,
                    "multiplex": {
                        "enabled": true,
                        "protocol": "h2mux",
                        "max_connections": 4
                    }
                })
            }
            "vless" => {
                let sni = extra_sni.filter(|s| !s.is_empty()).unwrap_or(server);
                json!({
                    "type": "vless",
                    "tag": "proxy",
                    "server": server,
                    "server_port": server_port,
                    "uuid": if !username.is_empty() { username } else { password },
                    "tls": {
                        "enabled": true,
                        "server_name": sni,
                        "insecure": false
                    }
                })
            }
            "trojan" => {
                let sni = extra_sni.filter(|s| !s.is_empty()).unwrap_or(server);
                json!({
                    "type": "trojan",
                    "tag": "proxy",
                    "server": server,
                    "server_port": server_port,
                    "password": if !password.is_empty() { password } else { username },
                    "tls": {
                        "enabled": true,
                        "server_name": sni,
                        "insecure": false
                    }
                })
            }
            "socks5" | "socks" => {
                let mut obj = json!({
                    "type": "socks",
                    "tag": "proxy",
                    "server": server,
                    "server_port": server_port,
                    "version": "5",
                });
                if !username.is_empty() {
                    obj["username"] = json!(username);
                    obj["password"] = json!(password);
                }
                obj
            }
            _ => {
                let mut obj = json!({
                    "type": "http",
                    "tag": "proxy",
                    "server": server,
                    "server_port": server_port,
                });
                if !username.is_empty() {
                    obj["username"] = json!(username);
                    obj["password"] = json!(password);
                }
                obj
            }
        }
    };

    let mut cfg = json!({
        "log": { "level": "warn" },
        "dns": {
            "servers": [
                {
                    "type": "udp",
                    "tag": "remote-dns",
                    "server": "1.1.1.1",
                    "detour": "proxy"
                }
            ],
            "strategy": "ipv4_only"
        },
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
        ],
        "route": {
            "final": "proxy",
            "rules": [
                { "protocol": "dns", "action": "hijack-dns" },
                { "network": "udp", "port": 443, "action": "reject" }
            ]
        }
    });
    if !has_server {
        cfg["dns"]["servers"][0]["detour"] = json!("direct");
    }
    cfg
}
