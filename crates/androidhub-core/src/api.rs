use crate::{adb, db, phone_apps, phone_runtime, phones, profiles, proxies, qemu_runner, window_sync, AppState, OperationStatus};
use axum::{
    extract::{Path, State},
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
        .route("/v1/status", get(get_status))
        .route("/v1/adb/devices", get(list_adb_devices_api))
        .route("/v1/profiles", get(list_profiles_api))
        .route("/v1/profiles/{id}/start", post(start_profile_api))
        .route("/v1/profiles/{id}/stop", post(stop_profile_api))
        .route("/v1/operations/{id}", get(get_operation_api))
        .route("/v1/proxies", get(list_proxies_api))
        .route("/v1/phone-presets", get(list_phone_presets_api))
        .route("/v1/phones", get(list_phones_api))
        .route("/v1/phones/{id}/start", post(start_phone_api))
        .route("/v1/phones/{id}/stop", post(stop_phone_api))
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
        .layer(middleware::from_fn_with_state(state.clone(), auth_guard))
        .with_state(state);

    let addr = format!("127.0.0.1:{port}");
    if let Ok(listener) = tokio::net::TcpListener::bind(&addr).await {
        let _ = axum::serve(listener, app).await;
    }
}

async fn auth_guard(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        let ok = host.starts_with("127.0.0.1:")
            || host.starts_with("localhost:")
            || host == "127.0.0.1"
            || host == "localhost";
        if !ok {
            return (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden_host" }))).into_response();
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
        let mut resp = (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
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

async fn get_status(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let profiles_list = profiles::list_profiles(&conn).unwrap_or_default();
    let phones_list = phones::list_phones(&conn).unwrap_or_default();
    Json(json!({
        "app": "Android Hub",
        "version": "0.4.11",
        "browser_profiles": profiles_list.len(),
        "running_profiles": profiles_list.iter().filter(|p| p.state == "running").count(),
        "phone_profiles": phones_list.len(),
        "running_phones": phones_list.iter().filter(|p| p.state == "running").count(),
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
        let prof = profiles::list_profiles(&conn)
            .ok()
            .and_then(|l| l.into_iter().find(|p| p.id == id));
        match prof {
            Some(p) => profiles::start_profile_process(&p, &state.data_root, &conn, &mut running),
            None => Err("profile_not_found".into()),
        }
    };
    let op_id = Uuid::new_v4().to_string();
    let (status_str, detail) = match result {
        Ok(()) => ("succeeded".to_string(), Some("profile started".into())),
        Err(e) => ("failed".to_string(), Some(e)),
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
    (StatusCode::OK, Json(json!({ "operation_id": op_id, "status": status_str, "detail": detail })))
}

async fn stop_profile_api(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_profiles.lock().unwrap();
    let _ = profiles::stop_profile_process(&id, &conn, &mut running);
    Json(json!({ "ok": true }))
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
                    &conn,
                    &mut running,
                    lp,
                    scrcpy_ready,
                ) {
                    Ok(()) => Ok((p, lp)),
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
    let phone = phones::list_phones(&conn)
        .ok()
        .and_then(|l| l.into_iter().find(|p| p.id == id));
    match phone {
        Some(p) => {
            let _ = phones::stop_phone_process(&p, &conn, &mut running);
            (StatusCode::OK, Json(json!({ "ok": true, "id": id, "state": "stopped" })))
        }
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "phone_not_found" }))),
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
