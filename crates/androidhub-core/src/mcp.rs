use crate::{adb, db, human_touch, phone_runtime, phones, profiles, proxies, qemu_runner, AppState};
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
            "name": "human_tap",
            "description": "Natural human finger tap via kernel evdev Multi-Touch Protocol B (pressure + contact ellipse + micro-jitter)",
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
            "name": "human_swipe",
            "description": "Natural curved Bezier thumb swipe with S-curve velocity & finger pressure via kernel evdev MT",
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
            "name": "human_long_press",
            "description": "Natural human long-press with subtle finger tremor via kernel evdev MT",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "x": { "type": "integer" },
                    "y": { "type": "integer" },
                    "hold_ms": { "type": "integer" }
                },
                "required": ["id", "x", "y"]
            }
        },
        {
            "name": "human_pinch",
            "description": "True 2-finger pinch-to-zoom using simultaneous evdev ABS_MT_SLOT 0 and 1",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "cx": { "type": "integer" },
                    "cy": { "type": "integer" },
                    "start_dist": { "type": "integer" },
                    "end_dist": { "type": "integer" },
                    "duration_ms": { "type": "integer" }
                },
                "required": ["id", "cx", "cy", "start_dist", "end_dist"]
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
            "name": "human_text",
            "description": "Type text on a running Android phone with organic human per-character typing cadence",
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
            "name": "adb_open_app",
            "description": "Launch an Android app package on a running phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "package": { "type": "string" }
                },
                "required": ["id", "package"]
            }
        },
        {
            "name": "adb_force_stop",
            "description": "Force-stop an Android app package on a running phone",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "package": { "type": "string" }
                },
                "required": ["id", "package"]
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
            "description": "Apply current hardware/SIM/uptime identity immediately to a running phone (requires root)",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "rotate_phone_proxy",
            "description": "Rotate a phone to its next pooled proxy and live-restart sing-box",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "index": { "type": "integer" }
                },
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
            "name": "browser_navigate",
            "description": "Navigate a running Browser Profile tab to a URL via live CDP WebSocket",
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
            "name": "browser_evaluate",
            "description": "Evaluate JavaScript inside a running Browser Profile via live CDP WebSocket",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "expression": { "type": "string" }
                },
                "required": ["id", "expression"]
            }
        },
        {
            "name": "browser_click",
            "description": "Click at (x, y) inside a running Browser Profile via live CDP WebSocket",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" }
                },
                "required": ["id", "x", "y"]
            }
        },
        {
            "name": "browser_type",
            "description": "Insert text into the active input of a running Browser Profile via live CDP WebSocket",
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
            "name": "browser_scroll",
            "description": "Scroll a running Browser Profile smoothly in human wheel chunks via live CDP WebSocket",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "delta_y": { "type": "number" }
                },
                "required": ["id", "delta_y"]
            }
        },
        {
            "name": "browser_get_cookies",
            "description": "Read live decrypted cookies from a running Browser Profile via CDP Storage.getCookies",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }
        },
        {
            "name": "browser_set_window",
            "description": "Show, hide, minimize, restore, or focus a running Browser Profile window via Win32",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "action": { "type": "string", "enum": ["show", "hide", "minimize", "restore", "focus"] }
                },
                "required": ["id", "action"]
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

fn resolve_phone_serial_lockfree(state: &AppState, id: &str) -> Result<String, String> {
    let (runtime, stored_serial) = {
        let conn = state.db.lock().unwrap();
        let phone = phones::list_phones(&conn)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "phone_not_found".to_string())?;
        (phone.runtime, phone.adb_serial)
    };
    adb::resolve_online_serial(&runtime, &stored_serial)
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
            let mut phone = {
                let conn = state.db.lock().unwrap();
                phones::list_phones(&conn)?
                    .into_iter()
                    .find(|x| x.id == id)
                    .ok_or_else(|| "phone_not_found".to_string())?
            };
            let lp = phone_runtime::start_singbox_for_phone(
                &state.data_root,
                &state.db,
                &phone,
                &state.running_proxies,
            )?;
            let outcome = phones::start_phone_process_with_proxy(
                &mut phone,
                &state.data_root,
                &state.db,
                &state.running_phones,
                &state.running_modems,
                lp,
                scrcpy_ready,
            )?;
            if outcome == phones::StartPhoneOutcome::Booting
                && (phone.runtime == "avd" || phone.runtime == "qemu-redroid")
            {
                let cancel = state.new_provisioner_cancel(&phone.id);
                phone_runtime::spawn_boot_provisioner(
                    state.data_root.clone(),
                    state.db.clone(),
                    state.running_viewers.clone(),
                    state.boot_progress.clone(),
                    phone,
                    lp,
                    scrcpy_ready,
                    cancel,
                );
            }
            let st = if outcome == phones::StartPhoneOutcome::AlreadyRunning {
                "running"
            } else {
                "booting"
            };
            Ok(json!({ "ok": true, "id": id, "state": st }))
        }
        "stop_phone" => {
            let id = id_arg("id")?;
            state.cancel_provisioner(&id);
            if let Some(pid) = state.running_proxies.lock().unwrap().remove(&id) {
                adb::kill_pid(pid);
            }
            if let Some(pid) = state.running_viewers.lock().unwrap().remove(&id) {
                adb::kill_pid(pid);
            }
            if let Some(pid) = state.running_modems.lock().unwrap().remove(&id) {
                adb::kill_pid(pid);
            }
            let phone = {
                let conn = state.db.lock().unwrap();
                phones::list_phones(&conn)?
                    .into_iter()
                    .find(|x| x.id == id)
                    .ok_or_else(|| "phone_not_found".to_string())?
            };
            phones::stop_phone_process(&phone, &state.db, &state.running_phones)?;
            Ok(json!({ "ok": true, "id": id, "state": "stopped" }))
        }
        "screenshot_phone" => {
            let id = id_arg("id")?;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            let b64 = adb::adb_screenshot_base64(&serial)?;
            Ok(json!({ "png_base64": b64 }))
        }
        "adb_tap" => {
            let id = id_arg("id")?;
            let x = args.get("x").and_then(|v| v.as_i64()).ok_or("Thiếu x")? as i32;
            let y = args.get("y").and_then(|v| v.as_i64()).ok_or("Thiếu y")? as i32;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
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
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            adb::adb_swipe(&serial, x1, y1, x2, y2, dur)?;
            Ok(json!({ "ok": true }))
        }
        "human_tap" => {
            let id = id_arg("id")?;
            let x = args.get("x").and_then(|v| v.as_i64()).ok_or("Thiếu x")? as i32;
            let y = args.get("y").and_then(|v| v.as_i64()).ok_or("Thiếu y")? as i32;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            let mode = human_touch::human_tap(&serial, &state.data_root, x, y)?;
            Ok(json!({ "ok": true, "mode": mode }))
        }
        "human_swipe" => {
            let id = id_arg("id")?;
            let x1 = args.get("x1").and_then(|v| v.as_i64()).ok_or("Thiếu x1")? as i32;
            let y1 = args.get("y1").and_then(|v| v.as_i64()).ok_or("Thiếu y1")? as i32;
            let x2 = args.get("x2").and_then(|v| v.as_i64()).ok_or("Thiếu x2")? as i32;
            let y2 = args.get("y2").and_then(|v| v.as_i64()).ok_or("Thiếu y2")? as i32;
            let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(340) as u32;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            let mode = human_touch::human_swipe(&serial, &state.data_root, x1, y1, x2, y2, dur)?;
            Ok(json!({ "ok": true, "mode": mode }))
        }
        "human_long_press" => {
            let id = id_arg("id")?;
            let x = args.get("x").and_then(|v| v.as_i64()).ok_or("Thiếu x")? as i32;
            let y = args.get("y").and_then(|v| v.as_i64()).ok_or("Thiếu y")? as i32;
            let hold = args.get("hold_ms").and_then(|v| v.as_u64()).unwrap_or(750) as u32;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            let mode = human_touch::human_long_press(&serial, &state.data_root, x, y, hold)?;
            Ok(json!({ "ok": true, "mode": mode }))
        }
        "human_pinch" => {
            let id = id_arg("id")?;
            let cx = args.get("cx").and_then(|v| v.as_i64()).ok_or("Thiếu cx")? as i32;
            let cy = args.get("cy").and_then(|v| v.as_i64()).ok_or("Thiếu cy")? as i32;
            let start_dist = args.get("start_dist").and_then(|v| v.as_i64()).ok_or("Thiếu start_dist")? as i32;
            let end_dist = args.get("end_dist").and_then(|v| v.as_i64()).ok_or("Thiếu end_dist")? as i32;
            let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(420) as u32;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            let mode = human_touch::human_pinch(&serial, &state.data_root, cx, cy, start_dist, end_dist, dur)?;
            Ok(json!({ "ok": true, "mode": mode }))
        }
        "adb_key" => {
            let id = id_arg("id")?;
            let key = id_arg("key")?;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            adb::adb_key(&serial, &key)?;
            Ok(json!({ "ok": true }))
        }
        "adb_text" => {
            let id = id_arg("id")?;
            let text = id_arg("text")?;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            adb::adb_text(&serial, &text)?;
            Ok(json!({ "ok": true }))
        }
        "adb_open_url" => {
            let id = id_arg("id")?;
            let url = id_arg("url")?;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            adb::adb_open_url(&serial, &url)?;
            Ok(json!({ "ok": true }))
        }
        "human_text" => {
            let id = id_arg("id")?;
            let text = id_arg("text")?;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            let count = human_touch::human_text(&serial, &text)?;
            Ok(json!({ "ok": true, "typed_chars": count }))
        }
        "adb_open_app" => {
            let id = id_arg("id")?;
            let pkg = id_arg("package")?;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            let out = adb::adb_open_app(&serial, &pkg)?;
            Ok(json!({ "ok": true, "output": out }))
        }
        "adb_force_stop" => {
            let id = id_arg("id")?;
            let pkg = id_arg("package")?;
            let serial = resolve_phone_serial_lockfree(state, &id)?;
            adb::adb_force_stop(&serial, &pkg)?;
            Ok(json!({ "ok": true }))
        }
        "set_phone_gps" => {
            let id = id_arg("id")?;
            let lat = args.get("lat").and_then(|v| v.as_f64()).ok_or("Thiếu lat")?;
            let lon = args.get("lon").and_then(|v| v.as_f64()).ok_or("Thiếu lon")?;
            let (rt, ser) = {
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
                (phone.runtime, phone.adb_serial)
            };
            if let Ok(s) = adb::resolve_online_serial(&rt, &ser) {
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
        "rotate_phone_proxy" => {
            let id = id_arg("id")?;
            let idx = args.get("index").and_then(|v| v.as_u64()).map(|v| v as usize);
            let updated = {
                let conn = state.db.lock().unwrap();
                phones::rotate_phone_proxy(&conn, &id, idx)?
            };
            let lp = phone_runtime::apply_proxy_live(
                &state.data_root,
                &state.db,
                &state.running_proxies,
                &updated,
            )?;
            Ok(json!({ "ok": true, "active_proxy": updated.proxy, "local_singbox_port": lp }))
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
        "browser_navigate" => {
            let id = id_arg("id")?;
            let url = id_arg("url")?;
            let port = state
                .running_profile_cdp
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa mở.".to_string())?;
            let res = profiles::cdp_navigate(port, &url)?;
            Ok(json!({ "ok": true, "result": res }))
        }
        "browser_evaluate" => {
            let id = id_arg("id")?;
            let expr = id_arg("expression")?;
            let port = state
                .running_profile_cdp
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa mở.".to_string())?;
            let res = profiles::cdp_evaluate(port, &expr)?;
            Ok(json!({ "ok": true, "result": res }))
        }
        "browser_click" => {
            let id = id_arg("id")?;
            let x = args.get("x").and_then(|v| v.as_f64()).ok_or("Thiếu x")?;
            let y = args.get("y").and_then(|v| v.as_f64()).ok_or("Thiếu y")?;
            let port = state
                .running_profile_cdp
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa mở.".to_string())?;
            let res = profiles::cdp_click(port, x, y)?;
            Ok(json!({ "ok": true, "result": res }))
        }
        "browser_type" => {
            let id = id_arg("id")?;
            let text = id_arg("text")?;
            let port = state
                .running_profile_cdp
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa mở.".to_string())?;
            let res = profiles::cdp_type(port, &text)?;
            Ok(json!({ "ok": true, "result": res }))
        }
        "browser_scroll" => {
            let id = id_arg("id")?;
            let delta_y = args.get("delta_y").and_then(|v| v.as_f64()).unwrap_or(500.0);
            let port = state
                .running_profile_cdp
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa mở.".to_string())?;
            let res = profiles::cdp_human_scroll(port, delta_y)?;
            Ok(json!({ "ok": true, "result": res }))
        }
        "browser_get_cookies" => {
            let id = id_arg("id")?;
            let port = state
                .running_profile_cdp
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa mở.".to_string())?;
            let cookies = profiles::cdp_get_cookies(port)?;
            Ok(json!({ "ok": true, "count": cookies.len(), "cookies": cookies }))
        }
        "browser_set_window" => {
            let id = id_arg("id")?;
            let action = id_arg("action")?;
            let pid = state
                .running_profiles
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or_else(|| "Hồ sơ trình duyệt chưa chạy.".to_string())?;
            let count = profiles::control_profile_window(pid, &action)?;
            if action == "hide" || action == "show" {
                let conn = state.db.lock().unwrap();
                let _ = profiles::set_profile_hidden(&conn, &id, action == "hide");
            }
            Ok(json!({ "ok": true, "action": action, "windows_affected": count }))
        }
        "list_proxies" => {
            let conn = state.db.lock().unwrap();
            Ok(json!({ "proxies": proxies::list_proxies(&conn)? }))
        }
        "check_proxy" => {
            let id = id_arg("id")?;
            let (proxy, pw) = {
                let conn = state.db.lock().unwrap();
                let px = proxies::list_proxies(&conn)?
                    .into_iter()
                    .find(|p| p.id == id)
                    .ok_or_else(|| "Không tìm thấy proxy".to_string())?;
                let pw = crate::credentials::read_proxy_secret(&id)
                    .ok()
                    .flatten()
                    .or_else(|| {
                        conn.query_row(
                            "SELECT value FROM proxy_secrets WHERE account = ?1",
                            [&id],
                            |r| r.get(0),
                        )
                        .ok()
                    })
                    .unwrap_or_default();
                (px, pw)
            };
            let res = proxies::check_proxy_adhoc(
                &id,
                &proxy.protocol,
                &proxy.host,
                proxy.port,
                &proxy.username,
                &pw,
            )?;
            if res.ok {
                let conn = state.db.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE proxies SET exit_ip = ?1, country = ?2, timezone = ?3, lat = ?4, lon = ?5 WHERE id = ?6",
                    rusqlite::params![res.exit_ip, res.country, res.timezone, res.lat, res.lon, id],
                );
            }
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
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-03-26");
            let negotiated = match requested {
                "2025-06-18" | "2025-03-26" | "2024-11-05" => requested,
                _ => "2025-03-26",
            };
            rpc_ok(
                id,
                json!({
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "androidhub",
                        "version": "0.4.11"
                    }
                }),
            )
        }
        "notifications/initialized" | "ping" => rpc_ok(id, json!({})),
        "tools/list" => rpc_ok(id, json!({ "tools": mcp_tool_definitions() })),
        "resources/list" => rpc_ok(
            id,
            json!({
                "resources": [
                    { "uri": "androidhub://status", "name": "System Status", "mimeType": "application/json" },
                    { "uri": "androidhub://phones", "name": "Android Phones", "mimeType": "application/json" },
                    { "uri": "androidhub://profiles", "name": "Browser Profiles", "mimeType": "application/json" },
                    { "uri": "androidhub://proxies", "name": "Configured Proxies", "mimeType": "application/json" },
                    { "uri": "androidhub://vm-status", "name": "QEMU & LUKS VM Environment", "mimeType": "application/json" },
                    { "uri": "androidhub://logs", "name": "Audit Logs", "mimeType": "application/json" }
                ]
            }),
        ),
        "resources/read" => {
            let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
            let conn = state.db.lock().unwrap();
            let text = match uri {
                "androidhub://status" => json!({
                    "app": "Android Hub",
                    "port": state.current_api_port(),
                    "vm": qemu_runner::inspect_vm_environment()
                })
                .to_string(),
                "androidhub://phones" => {
                    json!(phones::list_phones(&conn).unwrap_or_default()).to_string()
                }
                "androidhub://profiles" => {
                    json!(profiles::list_profiles(&conn).unwrap_or_default()).to_string()
                }
                "androidhub://proxies" => {
                    json!(proxies::list_proxies(&conn).unwrap_or_default()).to_string()
                }
                "androidhub://vm-status" => {
                    json!(qemu_runner::inspect_vm_environment()).to_string()
                }
                "androidhub://logs" => {
                    json!(db::list_logs(&conn, 50).unwrap_or_default()).to_string()
                }
                _ => return rpc_err(id, -32602, &format!("Unknown resource URI: {uri}")),
            };
            rpc_ok(
                id,
                json!({
                    "contents": [{ "uri": uri, "mimeType": "application/json", "text": text }]
                }),
            )
        }
        "prompts/list" => rpc_ok(
            id,
            json!({
                "prompts": [
                    {
                        "name": "android_device_audit",
                        "description": "Audit a running Android phone identity, SIM carrier, uptime, and proxy status",
                        "arguments": [{ "name": "phone_id", "required": true }]
                    },
                    {
                        "name": "browser_automation_plan",
                        "description": "Plan a stealth CDP browser workflow using navigate, click, type, scroll, and cookies",
                        "arguments": [
                            { "name": "profile_id", "required": true },
                            { "name": "goal", "required": true }
                        ]
                    },
                    {
                        "name": "human_gesture_workflow",
                        "description": "Compose realistic Bezier human_tap/human_swipe/human_long_press/human_text interactions",
                        "arguments": [{ "name": "phone_id", "required": true }]
                    }
                ]
            }),
        ),
        "prompts/get" => {
            let pname = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let pargs = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let msg = match pname {
                "android_device_audit" => {
                    let pid = pargs.get("phone_id").and_then(|v| v.as_str()).unwrap_or("<phone_id>");
                    format!(
                        "Inspect Android phone '{pid}' using list_phones, screenshot_phone, and verify its SIM operator, uptime, GPS, and proxy exit IP."
                    )
                }
                "browser_automation_plan" => {
                    let pid = pargs.get("profile_id").and_then(|v| v.as_str()).unwrap_or("<profile_id>");
                    let goal = pargs.get("goal").and_then(|v| v.as_str()).unwrap_or("inspect page");
                    format!(
                        "For Browser Profile '{pid}', start_profile if stopped, then execute '{goal}' using browser_navigate, browser_click, browser_type, browser_scroll, and browser_get_cookies."
                    )
                }
                "human_gesture_workflow" => {
                    let pid = pargs.get("phone_id").and_then(|v| v.as_str()).unwrap_or("<phone_id>");
                    format!(
                        "Control Android phone '{pid}' using human_tap, human_swipe, human_long_press, human_pinch, and human_text with organic pauses between actions."
                    )
                }
                _ => return rpc_err(id, -32602, &format!("Unknown prompt: {pname}")),
            };
            rpc_ok(
                id,
                json!({
                    "description": pname,
                    "messages": [{ "role": "user", "content": { "type": "text", "text": msg } }]
                }),
            )
        }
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
