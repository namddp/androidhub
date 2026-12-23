use crate::{
    adb, db, mcp, phone_apps, phone_runtime, phones, profiles, proxies, qemu_runner, window_sync,
    AppState, OperationStatus,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub async fn serve_local_api(state: AppState, port: u16) {
    let app = Router::new()
        .route("/mcp", post(mcp_jsonrpc_api))
        .route("/v1/status", get(get_status))
        .route("/v1/logs", get(list_logs_api))
        .route("/v1/messages", post(local_messages_api))
        .route("/v1/adb/devices", get(list_adb_devices_api))
        .route("/v1/profiles", get(list_profiles_api))
        .route("/v1/profiles/{id}/start", post(start_profile_api))
        .route("/v1/profiles/{id}/stop", post(stop_profile_api))
        .route("/v1/profiles/{id}/automation", get(profile_automation_api))
        .route("/v1/profiles/{id}/backup", post(backup_profile_api))
        .route("/v1/profiles/{id}/copy-cookies", post(copy_profile_cookies_api))
        .route("/v1/operations/{id}", get(get_operation_api))
        .route("/v1/proxies", get(list_proxies_api))
        .route("/v1/proxies/check", post(check_proxy_api))
        .route("/v1/phone-presets", get(list_phone_presets_api))
        .route("/v1/phones", get(list_phones_api))
        .route("/v1/phones/{id}/start", post(start_phone_api))
        .route("/v1/phones/{id}/stop", post(stop_phone_api))
        .route("/v1/phones/{id}/new-identity", post(new_identity_api))
        .route("/v1/phones/{id}/apply-identity", post(apply_identity_api))
        .route("/v1/phones/{id}/region/follow-network", post(follow_network_api))
        .route(
            "/v1/phones/{id}/proxy-rotation",
            get(get_proxy_rotation_api).post(set_proxy_rotation_api),
        )
        .route("/v1/phones/{id}/proxy-rotation/select", post(select_proxy_rotation_api))
        .route("/v1/phones/{id}/screenshot", get(screenshot_phone_api))
        .route("/v1/phones/{id}/adb/tap", post(adb_tap_api))
        .route("/v1/phones/{id}/adb/swipe", post(adb_swipe_api))
        .route("/v1/phones/{id}/adb/text", post(adb_text_api))
        .route("/v1/phones/{id}/adb/key", post(adb_key_api))
        .route("/v1/phones/{id}/adb/open-url", post(adb_open_url_api))
        .route("/v1/phones/{id}/gps", post(set_gps_api))
        .route("/v1/sync/arrange", post(sync_arrange_api))
        .route("/v1/phone-apps", get(list_phone_apps_api))
        .route("/v1/vm/status", get(vm_status_api))
        .route("/v1/vm/luks", get(vm_luks_status_api))
        .route("/v1/vm/luks/create", post(vm_luks_create_api))
        .layer(middleware::from_fn_with_state(state.clone(), auth_guard))
        .with_state(state);

    let addr = format!("127.0.0.1:{port}");
    if let Ok(listener) = tokio::net::TcpListener::bind(&addr).await {
        let _ = axum::serve(listener, app).await;
    }
}

pub fn is_allowed_host(host: &str) -> bool {
    host.starts_with("127.0.0.1:")
        || host.starts_with("localhost:")
        || host == "127.0.0.1"
        || host == "localhost"
}

pub fn is_allowed_origin(origin: &str) -> bool {
    let o = origin.trim().to_ascii_lowercase();
    o.starts_with("http://127.0.0.1")
        || o.starts_with("http://localhost")
        || o.starts_with("https://127.0.0.1")
        || o.starts_with("https://localhost")
        || o == "tauri://localhost"
        || o == "http://tauri.localhost"
        || o == "https://tauri.localhost"
}

async fn auth_guard(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        if !is_allowed_host(host) {
            let mut resp = (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "forbidden_host" })),
            )
                .into_response();
            attach_security_headers(resp.headers_mut());
            return resp;
        }
    }

    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !is_allowed_origin(origin) {
            let mut resp = (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "forbidden_origin" })),
            )
                .into_response();
            attach_security_headers(resp.headers_mut());
            return resp;
        }
    }

    let provided = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .or_else(|| headers.get("x-api-key").and_then(|v| v.to_str().ok()))
        .unwrap_or("");

    let expected = {
        let conn = state.db.lock().unwrap();
        db::get_api_token(&conn).unwrap_or_default()
    };

    let valid = !provided.is_empty()
        && provided.len() == expected.len()
        && bool::from(provided.as_bytes().ct_eq(expected.as_bytes()));

    if !valid {
        let mut resp = (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response();
        attach_security_headers(resp.headers_mut());
        return resp;
    }

    let mut resp = next.run(request).await;
    attach_security_headers(resp.headers_mut());
    resp
}

fn attach_security_headers(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
}

async fn mcp_jsonrpc_api(State(state): State<AppState>, Json(body): Json<Value>) -> Json<Value> {
    Json(mcp::handle_mcp_request(&state, body))
}

async fn get_status(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let profiles_list = profiles::list_profiles(&conn).unwrap_or_default();
    let phones_list = phones::list_phones(&conn).unwrap_or_default();
    let vm = qemu_runner::inspect_vm_environment();
    Json(json!({
        "app": "Android Hub",
        "version": "0.4.11",
        "browser_profiles": profiles_list.len(),
        "running_profiles": profiles_list.iter().filter(|p| p.state == "running").count(),
        "phone_profiles": phones_list.len(),
        "running_phones": phones_list.iter().filter(|p| p.state == "running").count(),
        "mcp_ready": true,
        "luks_overlay_ready": vm.luks_overlay_ready,
    }))
}

#[derive(Deserialize)]
struct LogQuery {
    limit: Option<usize>,
}

async fn list_logs_api(
    State(state): State<AppState>,
    Query(q): Query<LogQuery>,
) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let logs = db::list_logs(&conn, q.limit.unwrap_or(100)).unwrap_or_default();
    Json(json!({ "logs": logs }))
}

#[derive(Deserialize)]
struct MessageReq {
    prompt: Option<String>,
    messages: Option<Vec<Value>>,
}

async fn local_messages_api(
    State(state): State<AppState>,
    Json(req): Json<MessageReq>,
) -> Json<Value> {
    let user_text = req
        .prompt
        .or_else(|| {
            req.messages
                .as_ref()
                .and_then(|m| m.last())
                .and_then(|v| v.get("content"))
                .and_then(|c| c.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();
    let conn = state.db.lock().unwrap();
    let phone_cnt = phones::list_phones(&conn).map(|v| v.len()).unwrap_or(0);
    let prof_cnt = profiles::list_profiles(&conn).map(|v| v.len()).unwrap_or(0);
    let proxy_cnt = proxies::list_proxies(&conn).map(|v| v.len()).unwrap_or(0);
    db::log_event(&conn, "INFO", "api", &format!("POST /v1/messages: {}", user_text.chars().take(80).collect::<String>()));
    Json(json!({
        "role": "assistant",
        "mode": "local-router",
        "content": format!(
            "AndroidHub Local Assistant đang hoạt động ({phone_cnt} điện thoại, {prof_cnt} hồ sơ trình duyệt, {proxy_cnt} proxy). Hãy dùng POST /mcp (JSON-RPC 2.0) để gọi trực tiếp 19 công cụ điều khiển thiết bị."
        ),
        "mcp_endpoint": "http://127.0.0.1:51790/mcp"
    }))
}

async fn list_adb_devices_api() -> Json<Value> {
    let devices = adb::list_adb_devices().unwrap_or_default();
    Json(json!({ "devices": devices }))
}

async fn list_profiles_api(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let list = profiles::list_profiles(&conn).unwrap_or_default();
    Json(json!({ "profiles": list }))
}

async fn start_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let result = {
        let conn = state.db.lock().unwrap();
        let mut running = state.running_profiles.lock().unwrap();
        let mut cdp = state.running_profile_cdp.lock().unwrap();
        let prof = profiles::list_profiles(&conn)
            .ok()
            .and_then(|l| l.into_iter().find(|p| p.id == id));
        match prof {
            Some(p) => {
                let r = profiles::start_profile_process(&p, &state.data_root, &conn, &mut running, &mut cdp);
                if let Ok(port) = r {
                    db::log_event(&conn, "INFO", "profile", &format!("Started profile '{}' on CDP :{port}", p.name));
                }
                r
            }
            None => Err("profile_not_found".into()),
        }
    };
    let op_id = Uuid::new_v4().to_string();
    let (status_str, detail, cdp_port) = match result {
        Ok(port) => ("succeeded".to_string(), Some(format!("profile started (cdp:{port})")), Some(port)),
        Err(e) => ("failed".to_string(), Some(e), None),
    };
    state.operations.write().await.insert(
        op_id.clone(),
        OperationStatus {
            id: op_id.clone(),
            status: status_str.clone(),
            target: id,
            detail: detail.clone(),
        },
    );
    (
        StatusCode::OK,
        Json(json!({ "operation_id": op_id, "status": status_str, "detail": detail, "cdp_port": cdp_port })),
    )
}

async fn stop_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_profiles.lock().unwrap();
    let mut cdp = state.running_profile_cdp.lock().unwrap();
    let _ = profiles::stop_profile_process(&id, &conn, &mut running, &mut cdp);
    db::log_event(&conn, "INFO", "profile", &format!("Stopped profile {id}"));
    Json(json!({ "ok": true }))
}

async fn profile_automation_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let port_opt = state.running_profile_cdp.lock().unwrap().get(&id).copied();
    let Some(port) = port_opt else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "profile_not_running" })),
        );
    };
    let hidden = {
        let conn = state.db.lock().unwrap();
        profiles::list_profiles(&conn)
            .ok()
            .and_then(|l| l.into_iter().find(|p| p.id == id))
            .map(|p| p.window_hidden)
            .unwrap_or(false)
    };
    match profiles::get_profile_automation(&id, port, hidden) {
        Ok(info) => (StatusCode::OK, Json(json!(info))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn backup_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    match profiles::backup_profile_zip(&conn, &state.data_root, &id) {
        Ok(path) => {
            db::log_event(&conn, "INFO", "profile", &format!("Backed up profile {id} -> {path}"));
            (StatusCode::OK, Json(json!({ "ok": true, "file_path": path })))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct CopyCookiesReq {
    target_id: String,
}

async fn copy_profile_cookies_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<CopyCookiesReq>,
) -> impl IntoResponse {
    match profiles::copy_profile_cookies(&state.data_root, &id, &req.target_id) {
        Ok(n) => {
            let conn = state.db.lock().unwrap();
            db::log_event(&conn, "INFO", "profile", &format!("Copied {n} cookie files from {id} to {}", req.target_id));
            (StatusCode::OK, Json(json!({ "ok": true, "files_copied": n })))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn get_operation_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.operations.read().await.get(&id).cloned() {
        Some(op) => (StatusCode::OK, Json(json!(op))).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "not_found" }))).into_response(),
    }
}

async fn list_proxies_api(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let list = proxies::list_proxies(&conn).unwrap_or_default();
    Json(json!({ "proxies": list }))
}

#[derive(Deserialize)]
struct ProxyCheckReq {
    id: Option<String>,
    protocol: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    password: Option<String>,
}

async fn check_proxy_api(
    State(state): State<AppState>,
    Json(req): Json<ProxyCheckReq>,
) -> impl IntoResponse {
    if let Some(id) = req.id {
        let conn = state.db.lock().unwrap();
        match proxies::check_proxy_tcp(&conn, &id) {
            Ok(r) => {
                db::log_event(&conn, "INFO", "proxy", &format!("Checked proxy {id}: {}", r.detail));
                return (StatusCode::OK, Json(json!(r)));
            }
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
        }
    }
    let Some(host) = req.host else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "missing id or host" })));
    };
    let port = req.port.unwrap_or(8080);
    let proto = req.protocol.unwrap_or_else(|| "http".into());
    match proxies::check_proxy_adhoc(
        "adhoc",
        &proto,
        &host,
        port,
        req.username.as_deref().unwrap_or(""),
        req.password.as_deref().unwrap_or(""),
    ) {
        Ok(r) => (StatusCode::OK, Json(json!(r))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn list_phone_presets_api() -> Json<Value> {
    Json(json!({ "presets": phones::list_presets() }))
}

async fn list_phones_api(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let list = phones::list_phones(&conn).unwrap_or_default();
    Json(json!({ "phones": list }))
}

async fn start_phone_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let scrcpy_ready = qemu_runner::inspect_vm_environment().scrcpy_ready;
    let res = {
        let conn = state.db.lock().unwrap();
        let mut running = state.running_phones.lock().unwrap();
        let mut modems = state.running_modems.lock().unwrap();
        let mut running_px = state.running_proxies.lock().unwrap();
        let phone = phones::list_phones(&conn)
            .ok()
            .and_then(|l| l.into_iter().find(|p| p.id == id));
        match phone {
            Some(mut p) => match phone_runtime::start_singbox_for_phone(
                &state.data_root,
                &conn,
                &p,
                &mut running_px,
            ) {
                Ok(lp) => match phones::start_phone_process_with_proxy(
                    &mut p,
                    &state.data_root,
                    &conn,
                    &mut running,
                    &mut modems,
                    lp,
                    scrcpy_ready,
                ) {
                    Ok(()) => {
                        db::log_event(&conn, "INFO", "api", &format!("Started phone '{}' ({})", p.name, p.runtime));
                        Ok((p, lp))
                    }
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            },
            None => Err("phone_not_found".to_string()),
        }
    };
    match res {
        Ok((p, lp)) => {
            if p.runtime == "avd" || p.runtime == "qemu-redroid" {
                phone_runtime::spawn_boot_provisioner(
                    state.data_root.clone(),
                    state.db.clone(),
                    state.running_viewers.clone(),
                    p,
                    lp,
                    scrcpy_ready,
                );
            } else if scrcpy_ready {
                if let Ok(serial) = adb::resolve_online_serial(&p.runtime, &p.adb_serial) {
                    if let Ok(pid) = phone_runtime::launch_scrcpy_window(
                        &serial,
                        &format!("{} [{}]", p.name, p.preset),
                    ) {
                        state.running_viewers.lock().unwrap().insert(p.id, pid);
                    }
                }
            }
            (StatusCode::OK, Json(json!({ "ok": true, "id": id, "state": "booting" })))
        }
        Err(e) if e == "phone_not_found" => {
            (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" })))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))),
    }
}

async fn stop_phone_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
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
    let phone = phones::list_phones(&conn)
        .ok()
        .and_then(|l| l.into_iter().find(|p| p.id == id));
    match phone {
        Some(p) => {
            let _ = phones::stop_phone_process(&p, &conn, &mut running);
            db::log_event(&conn, "INFO", "api", &format!("Stopped phone '{}'", p.name));
            (StatusCode::OK, Json(json!({ "ok": true, "id": id, "state": "stopped" })))
        }
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" }))),
    }
}

async fn new_identity_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)
        .ok()
        .and_then(|l| l.into_iter().find(|p| p.id == id));
    match phone {
        Some(p) => match phones::generate_phone_identity(&conn, &state.data_root, &p) {
            Ok(v) => {
                db::log_event(&conn, "INFO", "identity", &format!("Regenerated identity for '{}'", p.name));
                (StatusCode::OK, Json(v))
            }
            Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
        },
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" }))),
    }
}

async fn apply_identity_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let phone = {
        let conn = state.db.lock().unwrap();
        let mut p = match phones::list_phones(&conn)
            .ok()
            .and_then(|l| l.into_iter().find(|p| p.id == id))
        {
            Some(x) => x,
            None => return (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" }))),
        };
        phones::ensure_phone_sim_json(&conn, &state.data_root, &mut p);
        p
    };
    match phone_runtime::apply_identity_live(&state.data_root, &phone) {
        Ok(serial) => {
            let conn = state.db.lock().unwrap();
            db::log_event(&conn, "INFO", "identity", &format!("Applied live identity to '{}' ({serial})", phone.name));
            (StatusCode::OK, Json(json!({ "ok": true, "serial": serial })))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn follow_network_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let Some(phone) = phones::list_phones(&conn)
        .ok()
        .and_then(|l| l.into_iter().find(|p| p.id == id))
    else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" })));
    };
    let proxies_list = proxies::list_proxies(&conn).unwrap_or_default();
    let Some(px) = proxies_list
        .into_iter()
        .find(|px| phone.proxy.contains(&format!("{}:{}", px.host, px.port)))
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "phone_has_no_matching_proxy" })),
        );
    };
    let check = if px.country.is_empty() {
        proxies::check_proxy_tcp(&conn, &px.id).ok()
    } else {
        None
    };
    let country = check
        .as_ref()
        .map(|c| c.country.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| if px.country.is_empty() { None } else { Some(px.country) })
        .unwrap_or_else(|| "JP".into());
    let (def_loc, def_tz, def_car, def_lat, def_lon) = phones::country_defaults(&country);
    let tz = check
        .as_ref()
        .map(|c| c.timezone.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| if px.timezone.is_empty() { None } else { Some(px.timezone) })
        .unwrap_or_else(|| def_tz.into());
    let lat = check.as_ref().map(|c| c.lat).filter(|v| *v != 0.0).unwrap_or(def_lat);
    let lon = check.as_ref().map(|c| c.lon).filter(|v| *v != 0.0).unwrap_or(def_lon);

    match phones::update_phone_meta(
        &conn,
        &id,
        phones::PhoneUpdateMeta {
            country: Some(country),
            locale: Some(def_loc.into()),
            timezone: Some(tz),
            carrier: Some(def_car.into()),
            gps_lat: Some(lat),
            gps_lon: Some(lon),
            ..Default::default()
        },
    ) {
        Ok(updated) => (StatusCode::OK, Json(json!(updated))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn get_proxy_rotation_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)
        .ok()
        .and_then(|l| l.into_iter().find(|p| p.id == id));
    match phone {
        Some(p) => {
            let pool: Vec<String> = serde_json::from_str(&p.proxy_rotation).unwrap_or_default();
            (StatusCode::OK, Json(json!({ "active_proxy": p.proxy, "pool": pool })))
        }
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" }))),
    }
}

#[derive(Deserialize)]
struct SetRotationReq {
    pool: Vec<String>,
}

async fn set_proxy_rotation_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SetRotationReq>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let json_pool = serde_json::to_string(&req.pool).unwrap_or_else(|_| "[]".into());
    match phones::update_phone_meta(
        &conn,
        &id,
        phones::PhoneUpdateMeta {
            proxy_rotation: Some(json_pool),
            ..Default::default()
        },
    ) {
        Ok(p) => (StatusCode::OK, Json(json!({ "ok": true, "phone": p }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct SelectRotationReq {
    index: Option<usize>,
}

async fn select_proxy_rotation_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SelectRotationReq>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    match phones::rotate_phone_proxy(&conn, &id, req.index) {
        Ok(p) => {
            db::log_event(&conn, "INFO", "proxy", &format!("Rotated proxy for '{}' -> {}", p.name, p.proxy));
            (StatusCode::OK, Json(json!({ "ok": true, "active_proxy": p.proxy })))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

fn find_phone_serial(state: &AppState, id: &str) -> Result<String, String> {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "phone_not_found".to_string())?;
    adb::resolve_online_serial(&phone.runtime, &phone.adb_serial)
}

async fn screenshot_phone_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match find_phone_serial(&state, &id).and_then(|s| adb::adb_screenshot_base64(&s)) {
        Ok(b64) => (StatusCode::OK, Json(json!({ "png_base64": b64 }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct TapReq {
    x: i32,
    y: i32,
}

async fn adb_tap_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<TapReq>,
) -> impl IntoResponse {
    match find_phone_serial(&state, &id).and_then(|s| adb::adb_tap(&s, req.x, req.y)) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct SwipeReq {
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: Option<u32>,
}

async fn adb_swipe_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SwipeReq>,
) -> impl IntoResponse {
    let dur = req.duration_ms.unwrap_or(300);
    match find_phone_serial(&state, &id)
        .and_then(|s| adb::adb_swipe(&s, req.x1, req.y1, req.x2, req.y2, dur))
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct TextReq {
    text: String,
}

async fn adb_text_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<TextReq>,
) -> impl IntoResponse {
    match find_phone_serial(&state, &id).and_then(|s| adb::adb_text(&s, &req.text)) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct KeyReq {
    key: String,
}

async fn adb_key_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<KeyReq>,
) -> impl IntoResponse {
    match find_phone_serial(&state, &id).and_then(|s| adb::adb_key(&s, &req.key)) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct UrlReq {
    url: String,
}

async fn adb_open_url_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<UrlReq>,
) -> impl IntoResponse {
    match find_phone_serial(&state, &id).and_then(|s| adb::adb_open_url(&s, &req.url)) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct GpsReq {
    lat: f64,
    lon: f64,
}

async fn set_gps_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<GpsReq>,
) -> impl IntoResponse {
    match find_phone_serial(&state, &id).and_then(|s| adb::adb_set_gps(&s, req.lat, req.lon)) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct ArrangeReq {
    columns: Option<i32>,
}

async fn sync_arrange_api(Json(req): Json<ArrangeReq>) -> impl IntoResponse {
    match window_sync::arrange_phone_windows(req.columns.unwrap_or(3)) {
        Ok(n) => (StatusCode::OK, Json(json!({ "ok": true, "arranged": n }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn list_phone_apps_api(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let apps = phone_apps::list_apps(&conn).unwrap_or_default();
    Json(json!({ "apps": apps }))
}

async fn vm_status_api() -> Json<Value> {
    Json(json!(qemu_runner::inspect_vm_environment()))
}

async fn vm_luks_status_api() -> Json<Value> {
    Json(json!(qemu_runner::inspect_luks_overlay()))
}

#[derive(Deserialize)]
struct LuksCreateReq {
    size_mb: Option<u32>,
}

async fn vm_luks_create_api(
    State(state): State<AppState>,
    Json(req): Json<LuksCreateReq>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let path = qemu_runner::default_luks_overlay_path();
    match qemu_runner::create_luks_overlay_image(&conn, &path, req.size_mb.unwrap_or(64)) {
        Ok(info) => (StatusCode::OK, Json(json!(info))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}
