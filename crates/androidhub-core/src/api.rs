use crate::{
    adb, ai_client, credentials, db, human_touch, mcp, phone_apps, phone_frame, phone_runtime,
    phones, profiles, proxies, qemu_runner, window_sync, AppState, OperationStatus,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/mcp", post(mcp_jsonrpc_api).get(mcp_sse_api).delete(mcp_delete_api))
        .route("/v1/status", get(get_status))
        .route("/v1/logs", get(list_logs_api))
        .route("/v1/ai/config", get(get_ai_config_api).post(set_ai_config_api))
        .route("/v1/messages", post(ai_messages_api))
        .route("/v1/adb/devices", get(list_adb_devices_api))
        .route("/v1/sim-carriers", get(list_sim_carriers_api))
        .route("/v1/profiles", get(list_profiles_api).post(create_profile_api))
        .route("/v1/profiles/{id}", delete(delete_profile_api))
        .route("/v1/profiles/{id}/start", post(start_profile_api))
        .route("/v1/profiles/{id}/stop", post(stop_profile_api))
        .route("/v1/profiles/{id}/automation", get(profile_automation_api))
        .route("/v1/profiles/{id}/human-ws", get(profile_human_ws_api))
        .route("/v1/profiles/{id}/cookies", get(profile_get_cookies_api))
        .route("/v1/profiles/{id}/browser/navigate", post(profile_browser_navigate_api))
        .route("/v1/profiles/{id}/browser/evaluate", post(profile_browser_evaluate_api))
        .route("/v1/profiles/{id}/browser/click", post(profile_browser_click_api))
        .route("/v1/profiles/{id}/browser/type", post(profile_browser_type_api))
        .route("/v1/profiles/{id}/browser/scroll", post(profile_browser_scroll_api))
        .route("/v1/profiles/{id}/backup", post(backup_profile_api))
        .route("/v1/profiles/{id}/restore", post(restore_profile_api))
        .route("/v1/profiles/{id}/window", post(window_profile_api))
        .route("/v1/profiles/{id}/stealth", post(stealth_profile_api))
        .route("/v1/profiles/{id}/copy-cookies", post(copy_profile_cookies_api))
        .route("/v1/operations/{id}", get(get_operation_api))
        .route("/v1/proxies", get(list_proxies_api))
        .route("/v1/proxies/check", post(check_proxy_api))
        .route("/v1/phone-presets", get(list_phone_presets_api))
        .route("/v1/phones", get(list_phones_api).post(create_phone_api))
        .route("/v1/phones/{id}", delete(delete_phone_api))
        .route("/v1/phones/{id}/start", post(start_phone_api))
        .route("/v1/phones/{id}/stop", post(stop_phone_api))
        .route("/v1/phones/{id}/proxy", post(set_phone_proxy_api))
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
        .route("/v1/phones/{id}/adb/open-app", post(adb_open_app_api))
        .route("/v1/phones/{id}/adb/force-stop", post(adb_force_stop_api))
        .route("/v1/phones/{id}/adb/clear-data", post(adb_clear_data_api))
        .route("/v1/phones/{id}/touch/caps", get(touch_caps_api))
        .route("/v1/phones/{id}/touch/human-tap", post(human_tap_api))
        .route("/v1/phones/{id}/touch/human-swipe", post(human_swipe_api))
        .route("/v1/phones/{id}/touch/long-press", post(human_long_press_api))
        .route("/v1/phones/{id}/touch/pinch", post(human_pinch_api))
        .route("/v1/phones/{id}/touch/human-text", post(human_text_api))
        .route("/v1/phones/{id}/gps", post(set_gps_api))
        .route("/v1/phones/{id}/recover", post(recover_phone_api))
        .route("/v1/phones/{id}/settings", get(get_phone_settings_api).post(set_phone_settings_api))
        .route("/v1/phones/{id}/sms", post(send_phone_sms_api))
        .route("/v1/phones/{id}/files", get(list_phone_files_api).post(manage_phone_files_api))
        .route("/v1/sync/windows", get(sync_windows_api))
        .route("/v1/sync/arrange", post(sync_arrange_api))
        .route("/v1/sync/live", get(sync_live_get_api).post(sync_live_set_api))
        .route("/v1/sync/action", post(sync_action_api))
        .route("/v1/phone-apps", get(list_phone_apps_api))
        .route("/v1/vm/status", get(vm_status_api))
        .route("/v1/vm/reconcile", post(vm_reconcile_api))
        .route("/v1/vm/luks", get(vm_luks_status_api))
        .route("/v1/vm/luks/create", post(vm_luks_create_api))
        .route("/v1/vm/luks/verify-pipe", post(vm_luks_verify_pipe_api))
        .layer(middleware::from_fn_with_state(state.clone(), auth_guard))
        .with_state(state)
}

pub async fn serve_local_api(state: AppState, preferred_port: u16) {
    let app = build_router(state.clone());

    for port in preferred_port..=(preferred_port + 15) {
        let addr = format!("127.0.0.1:{port}");
        if let Ok(listener) = tokio::net::TcpListener::bind(&addr).await {
            *state.api_port.lock().unwrap() = port;
            if let Ok(conn) = state.db.lock() {
                db::log_event(&conn, "INFO", "api", &format!("Local API & MCP listening on http://{addr}"));
            }
            let _ = axum::serve(listener, app).await;
            return;
        }
    }
    if let Ok(conn) = state.db.lock() {
        db::log_event(
            &conn,
            "ERROR",
            "api",
            &format!("Failed to bind Local API on ports {preferred_port}..{}", preferred_port + 15),
        );
    }
}

pub fn is_allowed_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    h.starts_with("127.0.0.1:")
        || h.starts_with("localhost:")
        || h == "127.0.0.1"
        || h == "localhost"
        || h.starts_with("[::1]:")
        || h == "[::1]"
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
    // Strictly require a valid loopback Host header (reject missing or external Host)
    let host_ok = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(is_allowed_host)
        .unwrap_or(false);
    if !host_ok {
        let mut resp = (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "forbidden_host" })),
        )
            .into_response();
        attach_security_headers(resp.headers_mut());
        return resp;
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

async fn mcp_jsonrpc_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let session_id = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let result = tokio::task::spawn_blocking(move || mcp::handle_mcp_request(&state, body))
        .await
        .unwrap_or_else(|e| json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32603, "message": e.to_string() } }));

    let mut resp = (StatusCode::OK, Json(result)).into_response();
    if let Ok(hv) = HeaderValue::from_str(&session_id) {
        resp.headers_mut()
            .insert(HeaderName::from_static("mcp-session-id"), hv);
    }
    resp
}

async fn mcp_sse_api(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let session_id = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let port = state.current_api_port();
    let payload = format!(
        "event: endpoint\ndata: http://127.0.0.1:{port}/mcp\n\n\
         event: ready\ndata: {{\"server\":\"androidhub\",\"session\":\"{session_id}\"}}\n\n"
    );
    let mut resp = (StatusCode::OK, payload).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    if let Ok(hv) = HeaderValue::from_str(&session_id) {
        resp.headers_mut()
            .insert(HeaderName::from_static("mcp-session-id"), hv);
    }
    resp
}

async fn mcp_delete_api() -> Json<Value> {
    Json(json!({ "ok": true, "session_closed": true }))
}

async fn get_status(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let profiles_list = profiles::list_profiles(&conn).unwrap_or_default();
    let phones_list = phones::list_phones(&conn).unwrap_or_default();
    let vm = qemu_runner::inspect_vm_environment();
    let ai_configured = db::get_setting(&conn, "ai_base_url")
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    Json(json!({
        "app": "Android Hub",
        "version": "0.4.11",
        "port": state.current_api_port(),
        "browser_profiles": profiles_list.len(),
        "running_profiles": profiles_list.iter().filter(|p| p.state == "running").count(),
        "phone_profiles": phones_list.len(),
        "running_phones": phones_list.iter().filter(|p| p.state == "running").count(),
        "mcp_ready": true,
        "ai_provider_configured": ai_configured,
        "luks_overlay_ready": vm.luks_overlay_ready,
        "qemu_redroid_bootable": vm.qemu_redroid_bootable,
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

async fn get_ai_config_api(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let base_url = db::get_setting(&conn, "ai_base_url").unwrap_or_default();
    let model = db::get_setting(&conn, "ai_model").unwrap_or_default();
    let provider_raw = db::get_setting(&conn, "ai_provider").unwrap_or_default();
    let provider = ai_client::provider_name(ai_client::detect_provider(&provider_raw, &base_url));
    let has_key = credentials::read_ai_secret()
        .ok()
        .flatten()
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    Json(json!({
        "configured": !base_url.trim().is_empty(),
        "provider": provider,
        "base_url": base_url,
        "model": model,
        "has_api_key": has_key,
        "supports": ["openai", "anthropic", "gemini", "https", "sse_stream", "tool_calling"]
    }))
}

#[derive(Deserialize)]
struct AiConfigReq {
    base_url: String,
    provider: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
}

async fn set_ai_config_api(
    State(state): State<AppState>,
    Json(req): Json<AiConfigReq>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let _ = db::set_setting(&conn, "ai_base_url", req.base_url.trim());
    if let Some(p) = req.provider {
        let _ = db::set_setting(&conn, "ai_provider", p.trim());
    }
    if let Some(m) = req.model {
        let _ = db::set_setting(&conn, "ai_model", m.trim());
    }
    if let Some(k) = req.api_key {
        if !k.trim().is_empty() {
            let _ = credentials::save_ai_secret(k.trim());
        }
    }
    db::log_event(&conn, "INFO", "ai", &format!("Updated AI provider config: {}", req.base_url.trim()));
    (StatusCode::OK, Json(json!({ "ok": true })))
}

async fn ai_messages_api(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let (provider_hint, base_url, default_model, api_key) = {
        let conn = state.db.lock().unwrap();
        let p = db::get_setting(&conn, "ai_provider").unwrap_or_default();
        let u = db::get_setting(&conn, "ai_base_url").unwrap_or_default();
        let m = db::get_setting(&conn, "ai_model").unwrap_or_else(|| "gpt-4o-mini".into());
        let k = credentials::read_ai_secret().ok().flatten().unwrap_or_default();
        (p, u, m, k)
    };
    if base_url.trim().is_empty() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": "ai_provider_not_configured",
                "detail": "Chưa cấu hình AI provider (OpenAI / Anthropic / Gemini / Ollama). Hãy cấu hình qua POST /v1/ai/config."
            })),
        )
            .into_response();
    }
    ai_client::forward_ai_message(&provider_hint, &base_url, &default_model, &api_key, body).await
}

async fn list_adb_devices_api() -> Json<Value> {
    let devices = tokio::task::spawn_blocking(|| adb::list_adb_devices().unwrap_or_default())
        .await
        .unwrap_or_default();
    Json(json!({ "devices": devices }))
}

async fn list_sim_carriers_api() -> Json<Value> {
    Json(json!({ "carriers": phones::list_sim_carriers() }))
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
    let st = state.clone();
    let target_id = id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let mut running = st.running_profiles.lock().unwrap();
        let mut cdp = st.running_profile_cdp.lock().unwrap();
        let prof = profiles::list_profiles(&conn)
            .ok()
            .and_then(|l| l.into_iter().find(|p| p.id == target_id));
        match prof {
            Some(p) => {
                let r = profiles::start_profile_process(&p, &st.data_root, &conn, &mut running, &mut cdp);
                if let Ok(port) = r {
                    db::log_event(&conn, "INFO", "profile", &format!("Started profile '{}' on CDP :{port}", p.name));
                }
                r
            }
            None => Err("profile_not_found".into()),
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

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
    let st = state.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let mut running = st.running_profiles.lock().unwrap();
        let mut cdp = st.running_profile_cdp.lock().unwrap();
        let _ = profiles::stop_profile_process(&id, &conn, &mut running, &mut cdp);
        db::log_event(&conn, "INFO", "profile", &format!("Stopped profile {id}"));
    })
    .await;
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
    match tokio::task::spawn_blocking(move || profiles::get_profile_automation(&id, port, hidden))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(info) => (StatusCode::OK, Json(json!(info))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn profile_get_cookies_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let Some(port) = state.running_profile_cdp.lock().unwrap().get(&id).copied() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "profile_not_running" })));
    };
    match tokio::task::spawn_blocking(move || profiles::cdp_get_cookies(port))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(cookies) => (StatusCode::OK, Json(json!({ "ok": true, "count": cookies.len(), "cookies": cookies }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct NavReq {
    url: String,
}

async fn profile_browser_navigate_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<NavReq>,
) -> impl IntoResponse {
    let Some(port) = state.running_profile_cdp.lock().unwrap().get(&id).copied() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "profile_not_running" })));
    };
    match tokio::task::spawn_blocking(move || profiles::cdp_navigate(port, &req.url))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(r) => (StatusCode::OK, Json(json!({ "ok": true, "result": r }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct EvalReq {
    expression: String,
}

async fn profile_browser_evaluate_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<EvalReq>,
) -> impl IntoResponse {
    let Some(port) = state.running_profile_cdp.lock().unwrap().get(&id).copied() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "profile_not_running" })));
    };
    match tokio::task::spawn_blocking(move || profiles::cdp_evaluate(port, &req.expression))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(r) => (StatusCode::OK, Json(json!({ "ok": true, "result": r }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct ClickReq {
    x: f64,
    y: f64,
}

async fn profile_browser_click_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<ClickReq>,
) -> impl IntoResponse {
    let Some(port) = state.running_profile_cdp.lock().unwrap().get(&id).copied() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "profile_not_running" })));
    };
    match tokio::task::spawn_blocking(move || profiles::cdp_click(port, req.x, req.y))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(r) => (StatusCode::OK, Json(json!({ "ok": true, "result": r }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct TypeReq {
    text: String,
}

async fn profile_browser_type_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<TypeReq>,
) -> impl IntoResponse {
    let Some(port) = state.running_profile_cdp.lock().unwrap().get(&id).copied() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "profile_not_running" })));
    };
    match tokio::task::spawn_blocking(move || profiles::cdp_type(port, &req.text))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(r) => (StatusCode::OK, Json(json!({ "ok": true, "result": r }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct ScrollReq {
    delta_y: f64,
}

async fn profile_browser_scroll_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<ScrollReq>,
) -> impl IntoResponse {
    let Some(port) = state.running_profile_cdp.lock().unwrap().get(&id).copied() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "profile_not_running" })));
    };
    match tokio::task::spawn_blocking(move || profiles::cdp_human_scroll(port, req.delta_y))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(r) => (StatusCode::OK, Json(json!({ "ok": true, "result": r }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn backup_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let path = profiles::backup_profile_zip(&conn, &st.data_root, &id)?;
        db::log_event(&conn, "INFO", "profile", &format!("Backed up profile {id} -> {path}"));
        Ok::<String, String>(path)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(path) => (StatusCode::OK, Json(json!({ "ok": true, "file_path": path }))),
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
    let src_cdp = state.running_profile_cdp.lock().unwrap().get(&id).copied();
    let dst_cdp = state
        .running_profile_cdp
        .lock()
        .unwrap()
        .get(&req.target_id)
        .copied();
    let dr = state.data_root.clone();
    let target = req.target_id.clone();
    let src = id.clone();
    match tokio::task::spawn_blocking(move || {
        profiles::copy_profile_cookies_smart(&dr, &src, &target, src_cdp, dst_cdp)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok((mode, n)) => {
            let conn = state.db.lock().unwrap();
            db::log_event(
                &conn,
                "INFO",
                "profile",
                &format!("Copied {n} cookies ({mode}) from {id} to {}", req.target_id),
            );
            (StatusCode::OK, Json(json!({ "ok": true, "mode": mode, "count": n })))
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
        let (px, pw) = {
            let conn = state.db.lock().unwrap();
            let Some(px) = proxies::list_proxies(&conn)
                .ok()
                .and_then(|l| l.into_iter().find(|p| p.id == id))
            else {
                return (StatusCode::NOT_FOUND, Json(json!({ "error": "proxy_not_found" })));
            };
            let pw = credentials::read_proxy_secret_resolved(&conn, &id);
            (px, pw)
        };
        let id_c = id.clone();
        let res = tokio::task::spawn_blocking(move || {
            proxies::check_proxy_adhoc(&id_c, &px.protocol, &px.host, px.port, &px.username, &pw)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        match res {
            Ok(r) => {
                let conn = state.db.lock().unwrap();
                if r.ok {
                    let _ = conn.execute(
                        "UPDATE proxies SET exit_ip=?1, country=?2, timezone=?3, lat=?4, lon=?5 WHERE id=?6",
                        rusqlite::params![r.exit_ip, r.country, r.timezone, r.lat, r.lon, id],
                    );
                }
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
    let user = req.username.unwrap_or_default();
    let pass = req.password.unwrap_or_default();
    match tokio::task::spawn_blocking(move || {
        proxies::check_proxy_adhoc("adhoc", &proto, &host, port, &user, &pass)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(r) => (StatusCode::OK, Json(json!(r))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn list_phone_presets_api() -> Json<Value> {
    Json(json!({ "presets": phones::list_presets() }))
}

async fn list_phones_api(State(state): State<AppState>) -> Json<Value> {
    let mut list = {
        let conn = state.db.lock().unwrap();
        phones::list_phones(&conn).unwrap_or_default()
    };
    let prog = state.snapshot_boot_progress();
    phones::enrich_phones_with_boot_progress(&mut list, &prog);
    Json(json!({ "phones": list }))
}

async fn start_phone_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let scrcpy_ready = qemu_runner::inspect_vm_environment().scrcpy_ready;
    let st = state.clone();
    let target_id = id.clone();
    let res = tokio::task::spawn_blocking(move || {
        let mut phone = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)
                .ok()
                .and_then(|l| l.into_iter().find(|p| p.id == target_id))
                .ok_or_else(|| "phone_not_found".to_string())?
        };
        let lp = phone_runtime::start_singbox_for_phone(
            &st.data_root,
            &st.db,
            &phone,
            &st.running_proxies,
        )?;
        let outcome = phones::start_phone_process_with_proxy(
            &mut phone,
            &st.data_root,
            &st.db,
            &st.running_phones,
            &st.running_modems,
            lp,
            scrcpy_ready,
        )?;
        {
            let conn = st.db.lock().unwrap();
            db::log_event(&conn, "INFO", "api", &format!("Started phone '{}' ({})", phone.name, phone.runtime));
        }
        Ok::<(phones::PhoneProfile, Option<u16>, phones::StartPhoneOutcome), String>((phone, lp, outcome))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok((p, lp, outcome)) => {
            if outcome == phones::StartPhoneOutcome::Booting
                && (p.runtime == "avd" || p.runtime == "qemu-redroid")
            {
                let cancel = state.new_provisioner_cancel(&p.id);
                phone_runtime::spawn_boot_provisioner(
                    state.data_root.clone(),
                    state.db.clone(),
                    state.running_viewers.clone(),
                    state.boot_progress.clone(),
                    p,
                    lp,
                    scrcpy_ready,
                    cancel,
                );
            } else if outcome == phones::StartPhoneOutcome::AlreadyRunning && scrcpy_ready {
                let rv = state.running_viewers.clone();
                let pid_c = p.id.clone();
                let rt = p.runtime.clone();
                let ser = p.adb_serial.clone();
                let title = format!("{} ✓", p.name);
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(serial) = adb::resolve_online_serial(&rt, &ser) {
                        let _ = phone_runtime::launch_scrcpy_for_phone(&rv, &pid_c, &serial, &title);
                    }
                })
                .await;
            }
            let st_str = if outcome == phones::StartPhoneOutcome::AlreadyRunning {
                "running"
            } else {
                "booting"
            };
            (StatusCode::OK, Json(json!({ "ok": true, "id": id, "state": st_str })))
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
    state.cancel_provisioner(&id);
    let st = state.clone();
    let target_id = id.clone();
    let res = tokio::task::spawn_blocking(move || {
        if let Some(pid) = st.running_proxies.lock().unwrap().remove(&target_id) {
            adb::kill_pid(pid);
        }
        if let Some(pid) = st.running_viewers.lock().unwrap().remove(&target_id) {
            adb::kill_pid(pid);
        }
        if let Some(pid) = st.running_modems.lock().unwrap().remove(&target_id) {
            adb::kill_pid(pid);
        }
        let phone = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)
                .ok()
                .and_then(|l| l.into_iter().find(|p| p.id == target_id))
                .ok_or_else(|| "phone_not_found".to_string())?
        };
        let _ = phones::stop_phone_process(&phone, &st.db, &st.running_phones);
        if let Some(tp) = phone_frame::touch_port_from_serial(&phone.adb_serial) {
            phone_frame::disconnect_touch_port(tp);
        }
        let conn = st.db.lock().unwrap();
        db::log_event(&conn, "INFO", "api", &format!("Stopped phone '{}'", phone.name));
        Ok::<(), String>(())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true, "id": id, "state": "stopped" }))),
        Err(e) if e == "phone_not_found" => {
            (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" })))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct SetPhoneProxyReq {
    proxy: String,
}

async fn set_phone_proxy_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SetPhoneProxyReq>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let updated = {
            let conn = st.db.lock().unwrap();
            phones::update_phone_meta(
                &conn,
                &id,
                phones::PhoneUpdateMeta {
                    proxy: Some(req.proxy),
                    ..Default::default()
                },
            )?
        };
        let lp = phone_runtime::apply_proxy_live(&st.data_root, &st.db, &st.running_proxies, &updated)?;
        let conn = st.db.lock().unwrap();
        db::log_event(&conn, "INFO", "proxy", &format!("Live-updated proxy for '{}' -> {}", updated.name, updated.proxy));
        Ok::<(phones::PhoneProfile, Option<u16>), String>((updated, lp))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok((p, lp)) => (StatusCode::OK, Json(json!({ "ok": true, "proxy": p.proxy, "local_singbox_port": lp }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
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
    let dr = state.data_root.clone();
    let p_name = phone.name.clone();
    match tokio::task::spawn_blocking(move || phone_runtime::apply_identity_live(&dr, &phone))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(serial) => {
            let conn = state.db.lock().unwrap();
            db::log_event(&conn, "INFO", "identity", &format!("Applied live identity to '{p_name}' ({serial})"));
            (StatusCode::OK, Json(json!({ "ok": true, "serial": serial })))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn follow_network_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let (phone, matched_px, pw) = {
            let conn = st.db.lock().unwrap();
            let phone = phones::list_phones(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "phone_not_found".to_string())?;
            let px = proxies::list_proxies(&conn)?
                .into_iter()
                .find(|px| phone.proxy.contains(&format!("{}:{}", px.host, px.port)))
                .ok_or_else(|| "phone_has_no_matching_proxy".to_string())?;
            let pw = credentials::read_proxy_secret_resolved(&conn, &px.id);
            (phone, px, pw)
        };
        let check = if matched_px.country.is_empty() {
            proxies::check_proxy_adhoc(&matched_px.id, &matched_px.protocol, &matched_px.host, matched_px.port, &matched_px.username, &pw).ok()
        } else {
            None
        };
        let country = check
            .as_ref()
            .map(|c| c.country.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| if matched_px.country.is_empty() { None } else { Some(matched_px.country) })
            .unwrap_or_else(|| "JP".into());
        let (def_loc, def_tz, def_car, def_lat, def_lon) = phones::country_defaults(&country);
        let tz = check
            .as_ref()
            .map(|c| c.timezone.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| if matched_px.timezone.is_empty() { None } else { Some(matched_px.timezone) })
            .unwrap_or_else(|| def_tz.into());
        let lat = check.as_ref().map(|c| c.lat).filter(|v| *v != 0.0).unwrap_or(def_lat);
        let lon = check.as_ref().map(|c| c.lon).filter(|v| *v != 0.0).unwrap_or(def_lon);

        let updated = {
            let conn = st.db.lock().unwrap();
            phones::update_phone_meta(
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
            )?
        };
        if let Ok(serial) = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial) {
            let _ = adb::adb_set_gps(&serial, updated.gps_lat, updated.gps_lon);
            let _ = adb::adb_set_timezone(&serial, &updated.timezone);
        }
        Ok::<phones::PhoneProfile, String>(updated)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(updated) => (StatusCode::OK, Json(json!(updated))),
        Err(e) if e == "phone_not_found" => (StatusCode::NOT_FOUND, Json(json!({ "error": e }))),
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
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let updated = {
            let conn = st.db.lock().unwrap();
            phones::rotate_phone_proxy(&conn, &id, req.index)?
        };
        let lp = phone_runtime::apply_proxy_live(&st.data_root, &st.db, &st.running_proxies, &updated)?;
        let conn = st.db.lock().unwrap();
        db::log_event(&conn, "INFO", "proxy", &format!("Rotated proxy for '{}' -> {}", updated.name, updated.proxy));
        Ok::<(String, Option<u16>), String>((updated.proxy, lp))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok((px, lp)) => (StatusCode::OK, Json(json!({ "ok": true, "active_proxy": px, "local_singbox_port": lp }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

fn find_phone_serial_lockfree(state: &AppState, id: &str) -> Result<String, String> {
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

async fn screenshot_phone_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_screenshot_base64(&s))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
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
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_tap(&s, req.x, req.y))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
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
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id)
            .and_then(|s| adb::adb_swipe(&s, req.x1, req.y1, req.x2, req.y2, dur))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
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
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_text(&s, &req.text))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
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
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_key(&s, &req.key))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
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
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_open_url(&s, &req.url))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct PackageReq {
    package: String,
}

async fn adb_open_app_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PackageReq>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_open_app(&s, &req.package))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(out) => (StatusCode::OK, Json(json!({ "ok": true, "output": out }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn adb_force_stop_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PackageReq>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_force_stop(&s, &req.package))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn adb_clear_data_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PackageReq>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_clear_data(&s, &req.package))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(out) => (StatusCode::OK, Json(json!({ "ok": true, "output": out }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn touch_caps_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| human_touch::detect_touch_device(&s))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(caps) => (StatusCode::OK, Json(json!(caps))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

fn find_phone_touch_target_lockfree(state: &AppState, id: &str) -> Result<String, String> {
    let (runtime, stored_serial) = {
        let conn = state.db.lock().unwrap();
        let phone = phones::list_phones(&conn)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "phone_not_found".to_string())?;
        (phone.runtime, phone.adb_serial)
    };
    // For qemu-redroid, host-side QMP touch works directly from `127.0.0.1:63xx` with zero ADB dependency
    if runtime == "qemu-redroid" && stored_serial.contains(':') {
        return Ok(stored_serial);
    }
    adb::resolve_online_serial(&runtime, &stored_serial)
}

async fn human_tap_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<TapReq>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        let s = find_phone_touch_target_lockfree(&state, &id)?;
        human_touch::human_tap(&s, &state.data_root, req.x, req.y)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(mode) => (StatusCode::OK, Json(json!({ "ok": true, "mode": mode }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn human_swipe_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SwipeReq>,
) -> impl IntoResponse {
    let dur = req.duration_ms.unwrap_or(340);
    let res = tokio::task::spawn_blocking(move || {
        let s = find_phone_touch_target_lockfree(&state, &id)?;
        human_touch::human_swipe(&s, &state.data_root, req.x1, req.y1, req.x2, req.y2, dur)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(mode) => (StatusCode::OK, Json(json!({ "ok": true, "mode": mode }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct LongPressReq {
    x: i32,
    y: i32,
    hold_ms: Option<u32>,
}

async fn human_long_press_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<LongPressReq>,
) -> impl IntoResponse {
    let hold = req.hold_ms.unwrap_or(750);
    let res = tokio::task::spawn_blocking(move || {
        let s = find_phone_touch_target_lockfree(&state, &id)?;
        human_touch::human_long_press(&s, &state.data_root, req.x, req.y, hold)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(mode) => (StatusCode::OK, Json(json!({ "ok": true, "mode": mode }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct PinchReq {
    cx: i32,
    cy: i32,
    start_dist: i32,
    end_dist: i32,
    duration_ms: Option<u32>,
}

async fn human_pinch_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PinchReq>,
) -> impl IntoResponse {
    let dur = req.duration_ms.unwrap_or(420);
    let res = tokio::task::spawn_blocking(move || {
        let s = find_phone_serial_lockfree(&state, &id)?;
        human_touch::human_pinch(
            &s,
            &state.data_root,
            req.cx,
            req.cy,
            req.start_dist,
            req.end_dist,
            dur,
        )
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(mode) => (StatusCode::OK, Json(json!({ "ok": true, "mode": mode }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn human_text_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<TextReq>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        let s = find_phone_serial_lockfree(&state, &id)?;
        human_touch::human_text(&s, &req.text)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(chars) => (StatusCode::OK, Json(json!({ "ok": true, "chars_typed": chars }))),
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
    let res = tokio::task::spawn_blocking(move || {
        find_phone_serial_lockfree(&state, &id).and_then(|s| adb::adb_set_gps(&s, req.lat, req.lon))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct ArrangeReq {
    columns: Option<i32>,
}

async fn sync_windows_api() -> impl IntoResponse {
    let list = tokio::task::spawn_blocking(window_sync::list_phone_windows)
        .await
        .unwrap_or_default();
    (StatusCode::OK, Json(json!({ "windows": list })))
}

async fn sync_arrange_api(Json(req): Json<ArrangeReq>) -> impl IntoResponse {
    match tokio::task::spawn_blocking(move || {
        window_sync::arrange_phone_windows(req.columns.unwrap_or(3))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(n) => (StatusCode::OK, Json(json!({ "ok": true, "arranged": n }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn sync_live_get_api() -> impl IntoResponse {
    (StatusCode::OK, Json(json!(phone_frame::get_live_sync_status())))
}

async fn sync_live_set_api(Json(cfg): Json<phone_frame::LiveSyncConfig>) -> impl IntoResponse {
    let saved = phone_frame::set_live_sync_config(cfg);
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "config": saved,
            "status": phone_frame::get_live_sync_status(),
        })),
    )
}

#[derive(Deserialize)]
struct SyncActionReq {
    phone_ids: Vec<String>,
    action: String,
    value: String,
}

async fn sync_action_api(
    State(state): State<AppState>,
    Json(req): Json<SyncActionReq>,
) -> impl IntoResponse {
    let total = req.phone_ids.len();
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        window_sync::execute_sync_action(&st, &req.phone_ids, &req.action, &req.value)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(ok) => (StatusCode::OK, Json(json!({ "ok": true, "succeeded": ok, "total": total }))),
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
    let info = tokio::task::spawn_blocking(qemu_runner::inspect_luks_overlay)
        .await
        .unwrap_or_else(|_| qemu_runner::inspect_luks_overlay());
    Json(json!(info))
}

#[derive(Deserialize)]
struct LuksCreateReq {
    size_mb: Option<u32>,
    source_raw_path: Option<String>,
}

async fn vm_luks_create_api(
    State(state): State<AppState>,
    Json(req): Json<LuksCreateReq>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        let conn = state.db.lock().unwrap();
        let path = qemu_runner::default_luks_overlay_path();
        let raw_buf = req.source_raw_path.map(std::path::PathBuf::from);
        qemu_runner::create_luks_overlay_from_raw(
            &conn,
            &path,
            req.size_mb.unwrap_or(64),
            raw_buf.as_deref(),
        )
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(info) => (StatusCode::OK, Json(json!(info))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn vm_luks_verify_pipe_api(State(state): State<AppState>) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        let conn = state.db.lock().unwrap();
        let out = qemu_runner::verify_luks_named_pipe_unlock(&conn)?;
        db::log_event(&conn, "INFO", "luks", "Verified real QEMU LUKS unlock over Windows Named Pipe");
        Ok::<String, String>(out)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(out) => (StatusCode::OK, Json(json!({ "ok": true, "qemu_img_output": out }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize)]
struct ProfileWindowReq {
    action: String,
}

async fn window_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<ProfileWindowReq>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let pid = st
            .running_profiles
            .lock()
            .unwrap()
            .get(&id)
            .copied()
            .ok_or_else(|| "Hồ sơ trình duyệt chưa khởi chạy.".to_string())?;
        let count = profiles::control_profile_window(pid, &req.action)?;
        if req.action.eq_ignore_ascii_case("hide") || req.action.eq_ignore_ascii_case("show") {
            let conn = st.db.lock().unwrap();
            let _ = profiles::set_profile_hidden(&conn, &id, req.action.eq_ignore_ascii_case("hide"));
        }
        Ok::<(String, usize), String>((req.action, count))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok((act, n)) => (StatusCode::OK, Json(json!({ "ok": true, "action": act, "windows_affected": n }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize, Default)]
struct ProfileRestoreReq {
    backup_path: Option<String>,
}

async fn restore_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ProfileRestoreReq>>,
) -> impl IntoResponse {
    let req = body.map(|b| b.0).unwrap_or_default();
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let count = profiles::restore_profile_zip(&conn, &st.data_root, &id, req.backup_path.as_deref())?;
        db::log_event(&conn, "INFO", "profile", &format!("Restored {count} files for profile {id}"));
        Ok::<usize, String>(count)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(n) => (StatusCode::OK, Json(json!({ "ok": true, "restored_files": n }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize, Default)]
struct ProfileStealthReq {
    timezone: Option<String>,
    locale: Option<String>,
}

async fn stealth_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ProfileStealthReq>>,
) -> impl IntoResponse {
    let req = body.map(|b| b.0).unwrap_or_default();
    let port_opt = state.running_profile_cdp.lock().unwrap().get(&id).copied();
    let Some(port) = port_opt else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Hồ sơ trình duyệt chưa mở." })));
    };
    let dr = state.data_root.clone();
    let pid = id.clone();
    let res = tokio::task::spawn_blocking(move || {
        let fp = profiles::load_or_create_fingerprint(&dr, &pid);
        profiles::apply_cdp_stealth_with_fp(port, &fp, req.timezone.as_deref(), req.locale.as_deref())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (StatusCode::OK, Json(json!({ "ok": true, "result": v }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct CreateProfileReq {
    name: String,
    folder: Option<String>,
    proxy: Option<String>,
}

async fn create_profile_api(
    State(state): State<AppState>,
    Json(req): Json<CreateProfileReq>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    match profiles::create_profile(
        &conn,
        req.name.trim(),
        req.folder.as_deref().unwrap_or(""),
        req.proxy.as_deref().unwrap_or(""),
    ) {
        Ok(prof) => {
            db::log_event(&conn, "INFO", "profile", &format!("API created profile '{}'", prof.name));
            (StatusCode::CREATED, Json(json!(prof)))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn delete_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_profiles.lock().unwrap();
    let mut cdp = state.running_profile_cdp.lock().unwrap();
    let _ = profiles::stop_profile_process(&id, &conn, &mut running, &mut cdp);
    match profiles::delete_profile(&conn, &id) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true, "deleted": id }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct CreatePhoneReq {
    name: String,
    preset: Option<String>,
    runtime: Option<String>,
    country: Option<String>,
    proxy: Option<String>,
}

async fn create_phone_api(
    State(state): State<AppState>,
    Json(req): Json<CreatePhoneReq>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let preset = req.preset.as_deref().unwrap_or("poco-f6");
    let runtime = req.runtime.as_deref().unwrap_or("qemu-redroid");
    let country = req.country.as_deref().unwrap_or("JP");
    let proxy = req.proxy.as_deref().unwrap_or("");
    match phones::create_phone(&conn, req.name.trim(), preset, runtime, "", country, proxy) {
        Ok(p) => {
            let _ = phones::generate_phone_identity(&conn, &state.data_root, &p);
            db::log_event(&conn, "INFO", "phone", &format!("API created phone '{}'", p.name));
            (StatusCode::CREATED, Json(json!(p)))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn delete_phone_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    state.cancel_provisioner(&id);
    if let Some(pid) = state.running_modems.lock().unwrap().remove(&id) {
        adb::kill_pid(pid);
    }
    if let Some(pid) = state.running_proxies.lock().unwrap().remove(&id) {
        adb::kill_pid(pid);
    }
    if let Some(pid) = state.running_viewers.lock().unwrap().remove(&id) {
        adb::kill_pid(pid);
    }
    state.running_qmp.lock().unwrap().remove(&id);
    let conn = state.db.lock().unwrap();
    match phones::delete_phone(&conn, &id) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true, "deleted": id }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn vm_reconcile_api(State(state): State<AppState>) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        phones::reconcile_orphan_vms(
            &st.db,
            &st.running_phones,
            &st.running_qmp,
            &st.running_modems,
        )
    })
    .await
    .unwrap_or_else(|e| json!({ "error": e.to_string() }));
    (StatusCode::OK, Json(res))
}

/// Real WebSocket endpoint (`ws://127.0.0.1:{port}/v1/profiles/{id}/human-ws`) for Bezier mouse & human typing.
async fn profile_human_ws_api(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some(cdp_port) = state.running_profile_cdp.lock().unwrap().get(&id).copied() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "profile_not_running" })),
        )
            .into_response();
    };
    let dr = state.data_root.clone();
    ws.on_upgrade(move |socket| handle_human_ws(socket, cdp_port, dr, id))
}

async fn handle_human_ws(mut socket: WebSocket, cdp_port: u16, data_root: std::path::PathBuf, profile_id: String) {
    let hello = json!({
        "ok": true,
        "endpoint": "human-ws",
        "profile_id": profile_id,
        "cdp_port": cdp_port,
        "actions": ["move", "click", "type", "scroll", "navigate", "evaluate", "stealth"]
    });
    let _ = socket.send(Message::Text(hello.to_string().into())).await;

    while let Some(Ok(msg)) = socket.recv().await {
        let Message::Text(raw) = msg else { continue };
        let parsed: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => {
                let _ = socket
                    .send(Message::Text(json!({ "ok": false, "error": format!("invalid_json: {e}") }).to_string().into()))
                    .await;
                continue;
            }
        };
        let req_id = parsed.get("id").cloned();
        let action = parsed["action"].as_str().unwrap_or("").to_ascii_lowercase();
        let dr = data_root.clone();
        let pid = profile_id.clone();
        let res = tokio::task::spawn_blocking(move || match action.as_str() {
            "move" => {
                let fx = parsed["from_x"].as_f64().unwrap_or(100.0);
                let fy = parsed["from_y"].as_f64().unwrap_or(100.0);
                let tx = parsed["x"].as_f64().unwrap_or(300.0);
                let ty = parsed["y"].as_f64().unwrap_or(300.0);
                profiles::cdp_human_move(cdp_port, fx, fy, tx, ty)
            }
            "click" => {
                let x = parsed["x"].as_f64().unwrap_or(0.0);
                let y = parsed["y"].as_f64().unwrap_or(0.0);
                profiles::cdp_click(cdp_port, x, y)
            }
            "type" => {
                let text = parsed["text"].as_str().unwrap_or("");
                profiles::cdp_type(cdp_port, text)
            }
            "scroll" => {
                let dy = parsed["delta_y"].as_f64().unwrap_or(320.0);
                profiles::cdp_human_scroll(cdp_port, dy)
            }
            "navigate" => {
                let url = parsed["url"].as_str().unwrap_or("about:blank");
                profiles::cdp_navigate(cdp_port, url)
            }
            "evaluate" => {
                let expr = parsed["expression"].as_str().unwrap_or("null");
                profiles::cdp_evaluate(cdp_port, expr)
            }
            "stealth" => {
                let fp = profiles::load_or_create_fingerprint(&dr, &pid);
                profiles::apply_cdp_stealth_with_fp(
                    cdp_port,
                    &fp,
                    parsed["timezone"].as_str(),
                    parsed["locale"].as_str(),
                )
            }
            other => Err(format!("unsupported_action: {other}")),
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let mut reply = match res {
            Ok(data) => json!({ "ok": true, "result": data }),
            Err(err) => json!({ "ok": false, "error": err }),
        };
        if let Some(rid) = req_id {
            reply["id"] = rid;
        }
        if socket.send(Message::Text(reply.to_string().into())).await.is_err() {
            break;
        }
    }
}

async fn recover_phone_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let mut phone = {
            let conn = st.db.lock().unwrap();
            let mut p = phones::list_phones(&conn)?
                .into_iter()
                .find(|x| x.id == id)
                .ok_or_else(|| "phone_not_found".to_string())?;
            phones::ensure_phone_sim_json(&conn, &st.data_root, &mut p);
            p
        };
        if phone.runtime == "avd" && phone.adb_serial.trim().is_empty() {
            let avd_name = phones::create_isolated_avd(&phone.id, &phone.preset, &phone.platform)?;
            let conn = st.db.lock().unwrap();
            phones::set_phone_serial(&conn, &phone.id, &avd_name)?;
            phone.adb_serial = avd_name;
        }
        let mut actions = vec!["synced_sim_identity"];
        if let Ok(serial) = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial) {
            let _ = adb::adb_set_gps(&serial, phone.gps_lat, phone.gps_lon);
            let _ = adb::adb_set_timezone(&serial, &phone.timezone);
            let _ = phone_runtime::apply_proxy_live(&st.data_root, &st.db, &st.running_proxies, &phone);
            actions.push("reapplied_gps_tz_proxy");
            let conn = st.db.lock().unwrap();
            let _ = phones::set_phone_state(&conn, &phone.id, "running");
            db::log_event(&conn, "INFO", "phone", &format!("Recovered online phone '{}' ({serial})", phone.name));
            return Ok::<Value, String>(json!({ "ok": true, "online": true, "serial": serial, "actions": actions }));
        }
        let conn = st.db.lock().unwrap();
        let _ = phones::set_phone_state(&conn, &phone.id, "stopped");
        db::log_event(&conn, "INFO", "phone", &format!("Recovered offline phone '{}' config/state", phone.name));
        Ok(json!({ "ok": true, "online": false, "actions": actions }))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) if e == "phone_not_found" => (StatusCode::NOT_FOUND, Json(json!({ "error": e }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn get_phone_settings_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let phone = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "phone_not_found".to_string())?
        };
        let mut live = json!({});
        if let Ok(serial) = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial) {
            let http_proxy = adb::adb_shell_timeout(&serial, &["settings", "get", "global", "http_proxy"], 5).unwrap_or_default();
            let private_dns = adb::adb_shell_timeout(&serial, &["settings", "get", "global", "private_dns_mode"], 5).unwrap_or_default();
            let device_name = adb::adb_shell_timeout(&serial, &["settings", "get", "global", "device_name"], 5).unwrap_or_default();
            live = json!({
                "serial": serial,
                "http_proxy": http_proxy.trim(),
                "private_dns_mode": private_dns.trim(),
                "device_name": device_name.trim(),
            });
        }
        Ok::<Value, String>(json!({
            "phone": phone,
            "live_android_settings": live
        }))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) if e == "phone_not_found" => (StatusCode::NOT_FOUND, Json(json!({ "error": e }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct SetPhoneSettingsReq {
    namespace: Option<String>,
    key: Option<String>,
    value: Option<String>,
    meta: Option<phones::PhoneUpdateMeta>,
}

async fn set_phone_settings_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SetPhoneSettingsReq>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        if let Some(meta) = req.meta {
            let conn = st.db.lock().unwrap();
            phones::update_phone_meta(&conn, &id, meta)?;
        }
        let mut applied_live = false;
        if let (Some(k), Some(v)) = (req.key, req.value) {
            let ns = req.namespace.as_deref().unwrap_or("global");
            if !matches!(ns, "global" | "secure" | "system") {
                return Err("Namespace chỉ chấp nhận: global, secure, system".into());
            }
            let serial = find_phone_serial_lockfree(&st, &id)?;
            adb::adb_shell_timeout(&serial, &["settings", "put", ns, &k, &v], 6)?;
            applied_live = true;
        }
        Ok::<bool, String>(applied_live)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(live) => (StatusCode::OK, Json(json!({ "ok": true, "applied_live": live }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct SendSmsReq {
    from: String,
    message: String,
}

async fn send_phone_sms_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SendSmsReq>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let serial = find_phone_serial_lockfree(&st, &id)?;
        let adb_bin = adb::find_adb()?;
        let mut cmd = adb::hidden_command(&adb_bin);
        cmd.args(["-s", &serial, "emu", "sms", "send", &req.from, &req.message]);
        let out = adb::run_command_with_timeout(&mut cmd, 8)?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok::<String, String>(String::from_utf8_lossy(&out.stdout).trim().to_string())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(out) => (StatusCode::OK, Json(json!({ "ok": true, "output": out }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct PhoneFilesQuery {
    path: Option<String>,
}

async fn list_phone_files_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<PhoneFilesQuery>,
) -> impl IntoResponse {
    let dir = q.path.unwrap_or_else(|| "/sdcard".into());
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let serial = find_phone_serial_lockfree(&st, &id)?;
        let raw = adb::adb_shell_timeout(&serial, &["ls", "-la", &dir], 8)?;
        let entries: Vec<String> = raw
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !l.starts_with("total "))
            .collect();
        Ok::<Value, String>(json!({ "ok": true, "path": dir, "entries": entries }))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct PhoneFilesOpReq {
    action: String,
    local_path: Option<String>,
    remote_path: String,
}

async fn manage_phone_files_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PhoneFilesOpReq>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let serial = find_phone_serial_lockfree(&st, &id)?;
        let adb_bin = adb::find_adb()?;
        match req.action.trim().to_ascii_lowercase().as_str() {
            "push" => {
                let lp = req.local_path.ok_or("Thiếu local_path")?;
                let mut cmd = adb::hidden_command(&adb_bin);
                cmd.args(["-s", &serial, "push", &lp, &req.remote_path]);
                let out = adb::run_command_with_timeout(&mut cmd, 30)?;
                if !out.status.success() {
                    return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                }
                Ok(json!({ "ok": true, "action": "push", "output": String::from_utf8_lossy(&out.stdout).trim() }))
            }
            "pull" => {
                let lp = req.local_path.ok_or("Thiếu local_path")?;
                let mut cmd = adb::hidden_command(&adb_bin);
                cmd.args(["-s", &serial, "pull", &req.remote_path, &lp]);
                let out = adb::run_command_with_timeout(&mut cmd, 30)?;
                if !out.status.success() {
                    return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                }
                Ok(json!({ "ok": true, "action": "pull", "output": String::from_utf8_lossy(&out.stdout).trim() }))
            }
            "rm" | "delete" => {
                adb::adb_shell_timeout(&serial, &["rm", "-rf", &req.remote_path], 10)?;
                Ok(json!({ "ok": true, "action": "rm", "remote_path": req.remote_path }))
            }
            other => Err(format!("Hành động file không hỗ trợ: {other}")),
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}
