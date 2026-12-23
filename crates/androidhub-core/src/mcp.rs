use crate::{adb, db, phone_runtime, phones, profiles, proxies, qemu_runner, AppState};
use serde_json::{json, Value};

pub fn build_mcp_config(port: u16, token: &str) -> Value {
    json!({
        "mcpServers": {
            "androidhub": {
                "url": format!("http://127.0.0.1:{port}/mcp"),
                "headers": {
                    "Authorization": format!("Bearer {token}")
                }
            }
        }
    })
}

pub fn mcp_tool_definitions() -> Value {
    json!([
        {
            "name": "list_phones",
            "description": "List all Android phone profiles managed by AndroidHub",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "start_phone",
            "description": "Start an Android phone VM/AVD by phone id",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "stop_phone",
            "description": "Stop a running Android phone by phone id",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "screenshot_phone",
            "description": "Capture a PNG screenshot (base64) of a running Android phone",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "adb_tap",
            "description": "Tap coordinates (x, y) on a running Android phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "x": { "type": "integer" },
                    "y": { "type": "integer" }
                },
                "required": ["id", "x", "y"]
            }
        },
        {
            "name": "adb_swipe",
            "description": "Swipe from (x1, y1) to (x2, y2) on a running Android phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "x1": { "type": "integer" },
                    "y1": { "type": "integer" },
                    "x2": { "type": "integer" },
                    "y2": { "type": "integer" },
                    "duration_ms": { "type": "integer" }
                },
                "required": ["id", "x1", "y1", "x2", "y2"]
            }
        },
        {
            "name": "adb_key",
            "description": "Send keyevent (home, back, recents, enter, power, etc.) to a phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "key": { "type": "string" }
                },
                "required": ["id", "key"]
            }
        },
        {
            "name": "adb_text",
            "description": "Type ASCII text into a running Android phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["id", "text"]
            }
        },
        {
            "name": "adb_open_url",
            "description": "Open a URL on a running Android phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "url": { "type": "string" }
                },
                "required": ["id", "url"]
            }
        },
        {
            "name": "set_phone_gps",
            "description": "Set GPS latitude and longitude on a phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "lat": { "type": "number" },
                    "lon": { "type": "number" }
                },
                "required": ["id", "lat", "lon"]
            }
        },
        {
            "name": "new_phone_identity",
            "description": "Generate a brand new random IMEI/IMSI/ICCID/MAC/Serial identity for a phone",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "apply_phone_identity",
            "description": "Apply current hardware/SIM/uptime identity immediately to a running phone",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "list_profiles",
            "description": "List all isolated Browser Profiles",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "start_profile",
            "description": "Launch an isolated Browser Profile with Chrome DevTools Protocol (CDP)",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "stop_profile",
            "description": "Stop a running Browser Profile",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "get_profile_automation",
            "description": "Get CDP ws_endpoint for Playwright/Puppeteer connectOverCDP",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "list_proxies",
            "description": "List configured HTTP/SOCKS5 proxies",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "check_proxy",
            "description": "Test a proxy connection (HTTP or SOCKS5 with auth) and resolve exit IP/country",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "list_logs",
            "description": "Read recent AndroidHub audit logs",
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer" } }
            }
        }
    ])
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn rpc_err(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn resolve_phone_serial_sync(state: &AppState, id: &str) -> Result<String, String> {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "phone_not_found".to_string())?;
    adb::resolve_online_serial(&phone.runtime, &phone.adb_serial)
}

fn call_tool(state: &AppState, name: &str, args: &Value) -> Result<Value, String> {
    {
        let conn = state.db.lock().unwrap();
        db::log_event(&conn, "INFO", "mcp", &format!("MCP tools/call: {name}"));
    }
    let id_arg = |k: &str| -> Result<String, String> {
        args.get(k)
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("Thiếu tham số '{k}'"))
    };

    match name {
        "list_phones" => {
            let conn = state.db.lock().unwrap();
            Ok(json!({ "phones": phones::list_phones(&conn)? }))
        }
        "start_phone" => {
            let id = id_arg("id")?;
            let scrcpy_ready = qemu_runner::inspect_vm_environment().scrcpy_ready;
            let (p, lp) = {
                let conn = state.db.lock().unwrap();
                let mut running = state.running_phones.lock().unwrap();
                let mut modems = state.running_modems.lock().unwrap();
                let mut running_px = state.running_proxies.lock().unwrap();
                let mut phone = phones::list_phones(&conn)?
                    .into_iter()
                    .find(|x| x.id == id)
                    .ok_or_else(|| "phone_not_found".to_string())?;
                let lp = phone_runtime::start_singbox_for_phone(
                    &state.data_root,
                    &conn,
                    &phone,
                    &mut running_px,
                )?;
                phones::start_phone_process_with_proxy(
                    &mut phone,
                    &state.data_root,
                    &conn,
                    &mut running,
                    &mut modems,
                    lp,
                    scrcpy_ready,
                )?;
                (phone, lp)
            };
            if p.runtime == "avd" || p.runtime == "qemu-redroid" {
                phone_runtime::spawn_boot_provisioner(
                    state.data_root.clone(),
                    state.db.clone(),
                    state.running_viewers.clone(),
                    p,
                    lp,
                    scrcpy_ready,
                );
            }
            Ok(json!({ "ok": true, "id": id, "state": "booting" }))
        }
        "stop_phone" => {
            let id = id_arg("id")?;
            let conn = state.db.lock().unwrap();
            let mut running = state.running_phones.lock().unwrap();
            if let Some(pid) = state.running_proxies.lock().unwrap().remove(&id) {
                adb::kill_pid(pid);
            }
            if let Some(pid) = state.running_viewers.lock().unwrap().remove(&id) {
                adb::kill_pid(pid);
            }
            if let Some(pid) = state.running_modems.lock().unwrap().remove(&id) {
                adb::kill_pid(pid);
            }
            let phone = phones::list_phones(&conn)?
                .into_iter()
                .find(|x| x.id == id)
                .ok_or_else(|| "phone_not_found".to_string())?;
            phones::stop_phone_process(&phone, &conn, &mut running)?;
            Ok(json!({ "ok": true, "id": id, "state": "stopped" }))
        }
        "screenshot_phone" => {
            let id = id_arg("id")?;
            let serial = resolve_phone_serial_sync(state, &id)?;
            let b64 = adb::adb_screenshot_base64(&serial)?;
            Ok(json!({ "png_base64": b64 }))
        }
        "adb_tap" => {
            let id = id_arg("id")?;
            let x = args.get("x").and_then(|v| v.as_i64()).ok_or("Thiếu x")? as i32;
            let y = args.get("y").and_then(|v| v.as_i64()).ok_or("Thiếu y")? as i32;
            let serial = resolve_phone_serial_sync(state, &id)?;
            adb::adb_tap(&serial, x, y)?;
            Ok(json!({ "ok": true }))
        }
        "adb_swipe" => {
            let id = id_arg("id")?;
            let x1 = args.get("x1").and_then(|v| v.as_i64()).ok_or("Thiếu x1")? as i32;
            let y1 = args.get("y1").and_then(|v| v.as_i64()).ok_or("Thiếu y1")? as i32;
            let x2 = args.get("x2").and_then(|v| v.as_i64()).ok_or("Thiếu x2")? as i32;
            let y2 = args.get("y2").and_then(|v| v.as_i64()).ok_or("Thiếu y2")? as i32;
            let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(300) as u32;
            let serial = resolve_phone_serial_sync(state, &id)?;
            adb::adb_swipe(&serial, x1, y1, x2, y2, dur)?;
            Ok(json!({ "ok": true }))
        }
        "adb_key" => {
            let id = id_arg("id")?;
            let key = id_arg("key")?;
            let serial = resolve_phone_serial_sync(state, &id)?;
            adb::adb_key(&serial, &key)?;
            Ok(json!({ "ok": true }))
        }
        "adb_text" => {
            let id = id_arg("id")?;
            let text = id_arg("text")?;
            let serial = resolve_phone_serial_sync(state, &id)?;
            adb::adb_text(&serial, &text)?;
            Ok(json!({ "ok": true }))
        }
        "adb_open_url" => {
            let id = id_arg("id")?;
            let url = id_arg("url")?;
            let serial = resolve_phone_serial_sync(state, &id)?;
            adb::adb_open_url(&serial, &url)?;
            Ok(json!({ "ok": true }))
        }
        "set_phone_gps" => {
            let id = id_arg("id")?;
            let lat = args.get("lat").and_then(|v| v.as_f64()).ok_or("Thiếu lat")?;
            let lon = args.get("lon").and_then(|v| v.as_f64()).ok_or("Thiếu lon")?;
            let serial = {
                let conn = state.db.lock().unwrap();
                let phone = phones::update_phone_meta(
                    &conn,
                    &id,
                    phones::PhoneUpdateMeta {
                        gps_lat: Some(lat),
                        gps_lon: Some(lon),
                        ..Default::default()
                    },
                )?;
                adb::resolve_online_serial(&phone.runtime, &phone.adb_serial).ok()
            };
            if let Some(s) = serial {
                let _ = adb::adb_set_gps(&s, lat, lon);
            }
            Ok(json!({ "ok": true, "lat": lat, "lon": lon }))
        }
        "new_phone_identity" => {
            let id = id_arg("id")?;
            let conn = state.db.lock().unwrap();
            let phone = phones::list_phones(&conn)?
                .into_iter()
                .find(|x| x.id == id)
                .ok_or_else(|| "phone_not_found".to_string())?;
            phones::generate_phone_identity(&conn, &state.data_root, &phone)
        }
        "apply_phone_identity" => {
            let id = id_arg("id")?;
            let phone = {
                let conn = state.db.lock().unwrap();
                let mut p = phones::list_phones(&conn)?
                    .into_iter()
                    .find(|x| x.id == id)
                    .ok_or_else(|| "phone_not_found".to_string())?;
                phones::ensure_phone_sim_json(&conn, &state.data_root, &mut p);
                p
            };
            let serial = phone_runtime::apply_identity_live(&state.data_root, &phone)?;
            Ok(json!({ "ok": true, "serial": serial }))
        }
        "list_profiles" => {
            let conn = state.db.lock().unwrap();
            Ok(json!({ "profiles": profiles::list_profiles(&conn)? }))
        }
        "start_profile" => {
            let id = id_arg("id")?;
            let conn = state.db.lock().unwrap();
            let mut running = state.running_profiles.lock().unwrap();
            let mut cdp = state.running_profile_cdp.lock().unwrap();
            let prof = profiles::list_profiles(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "profile_not_found".to_string())?;
            let port = profiles::start_profile_process(&prof, &state.data_root, &conn, &mut running, &mut cdp)?;
            Ok(json!({ "ok": true, "id": id, "cdp_port": port }))
        }
        "stop_profile" => {
            let id = id_arg("id")?;
            let conn = state.db.lock().unwrap();
            let mut running = state.running_profiles.lock().unwrap();
            let mut cdp = state.running_profile_cdp.lock().unwrap();
            profiles::stop_profile_process(&id, &conn, &mut running, &mut cdp)?;
            Ok(json!({ "ok": true, "id": id }))
        }
        "get_profile_automation" => {
            let id = id_arg("id")?;
            let port = state
                .running_profile_cdp
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa khởi chạy.".to_string())?;
            let hidden = {
                let conn = state.db.lock().unwrap();
                profiles::list_profiles(&conn)
                    .ok()
                    .and_then(|l| l.into_iter().find(|p| p.id == id))
                    .map(|p| p.window_hidden)
                    .unwrap_or(false)
            };
            let info = profiles::get_profile_automation(&id, port, hidden)?;
            Ok(json!(info))
        }
        "list_proxies" => {
            let conn = state.db.lock().unwrap();
            Ok(json!({ "proxies": proxies::list_proxies(&conn)? }))
        }
        "check_proxy" => {
            let id = id_arg("id")?;
            let conn = state.db.lock().unwrap();
            let res = proxies::check_proxy_tcp(&conn, &id)?;
            Ok(json!(res))
        }
        "list_logs" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            let conn = state.db.lock().unwrap();
            Ok(json!({ "logs": db::list_logs(&conn, limit)? }))
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

pub fn handle_mcp_request(state: &AppState, body: Value) -> Value {
    let id = body.get("id").cloned().unwrap_or(Value::Null);
    let method = body
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let params = body.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => rpc_ok(
            id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": {
                    "name": "androidhub",
                    "version": "0.4.11"
                }
            }),
        ),
        "notifications/initialized" | "ping" => rpc_ok(id, json!({})),
        "tools/list" => rpc_ok(id, json!({ "tools": mcp_tool_definitions() })),
        "tools/call" => {
            let tool_name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let tool_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(state, tool_name, &tool_args) {
                Ok(val) => rpc_ok(
                    id,
                    json!({
                        "content": [
                            {
                                "type": "text",
                                "text": serde_json::to_string_pretty(&val).unwrap_or_default()
                            }
                        ],
                        "isError": false
                    }),
                ),
                Err(err) => rpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": err }],
                        "isError": true
                    }),
                ),
            }
        }
        _ => rpc_err(id, -32601, &format!("Method not found: {method}")),
    }
}
