#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use androidhub_core::{adb, api, db, mcp, phones, profiles, proxies, AppState};
use serde_json::{json, Value};
use tauri::State;

#[tauri::command]
fn profiles_list(state: State<AppState>) -> Result<Vec<profiles::BrowserProfile>, String> {
    let conn = state.db.lock().unwrap();
    profiles::list_profiles(&conn)
}

#[tauri::command]
fn profile_create(
    state: State<AppState>,
    name: String,
    folder: Option<String>,
    proxy: Option<String>,
) -> Result<profiles::BrowserProfile, String> {
    let conn = state.db.lock().unwrap();
    profiles::create_profile(
        &conn,
        &name,
        folder.as_deref().unwrap_or(""),
        proxy.as_deref().unwrap_or(""),
    )
}

#[tauri::command]
fn profile_start(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_profiles.lock().unwrap();
    let prof = profiles::list_profiles(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy hồ sơ".to_string())?;
    profiles::start_profile_process(&prof, &state.data_root, &conn, &mut running)
}

#[tauri::command]
fn profile_stop(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_profiles.lock().unwrap();
    profiles::stop_profile_process(&id, &conn, &mut running)
}

#[tauri::command]
fn profile_delete(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_profiles.lock().unwrap();
    let _ = profiles::stop_profile_process(&id, &conn, &mut running);
    profiles::delete_profile(&conn, &id)
}

#[tauri::command]
fn profile_backup(state: State<AppState>, id: String) -> Result<String, String> {
    let conn = state.db.lock().unwrap();
    profiles::backup_profile_zip(&conn, &state.data_root, &id)
}

#[tauri::command]
fn phones_list(state: State<AppState>) -> Result<Vec<phones::PhoneProfile>, String> {
    let conn = state.db.lock().unwrap();
    phones::list_phones(&conn)
}

#[tauri::command]
fn phone_presets() -> Vec<phones::PhonePreset> {
    phones::list_presets()
}

#[tauri::command]
fn phone_create(
    state: State<AppState>,
    name: String,
    preset: Option<String>,
    runtime: Option<String>,
    adb_serial: Option<String>,
    country: Option<String>,
    proxy: Option<String>,
) -> Result<phones::PhoneProfile, String> {
    let preset_val = preset.as_deref().unwrap_or("poco-f6");
    let runtime_val = runtime.as_deref().unwrap_or("avd");
    let mut created = {
        let conn = state.db.lock().unwrap();
        phones::create_phone(
            &conn,
            &name,
            preset_val,
            runtime_val,
            adb_serial.as_deref().unwrap_or(""),
            country.as_deref().unwrap_or("JP"),
            proxy.as_deref().unwrap_or(""),
        )?
    };

    if runtime_val == "avd" && created.adb_serial.trim().is_empty() {
        let avd_name = phones::create_isolated_avd(&created.id, preset_val)?;
        let conn = state.db.lock().unwrap();
        phones::set_phone_serial(&conn, &created.id, &avd_name)?;
        created.adb_serial = avd_name;
    }
    let _ = phones::generate_phone_identity(&state.data_root, &created);
    Ok(created)
}

#[tauri::command]
fn phone_start(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_phones.lock().unwrap();
    let mut phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
    phones::start_phone_process(&mut phone, &conn, &mut running)
}

#[tauri::command]
fn phone_stop(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_phones.lock().unwrap();
    let phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
    phones::stop_phone_process(&phone, &conn, &mut running)
}

#[tauri::command]
fn phone_delete(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_phones.lock().unwrap();
    if let Some(phone) = phones::list_phones(&conn)?.into_iter().find(|p| p.id == id) {
        let _ = phones::stop_phone_process(&phone, &conn, &mut running);
        phones::remove_isolated_avd(&phone.adb_serial);
    }
    phones::delete_phone(&conn, &id)
}

#[tauri::command]
fn phone_new_identity(state: State<AppState>, id: String) -> Result<Value, String> {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
    phones::generate_phone_identity(&state.data_root, &phone)
}

#[tauri::command]
fn adb_devices() -> Result<Vec<adb::AdbDevice>, String> {
    adb::list_adb_devices()
}

fn resolve_phone_serial(state: &State<AppState>, id: &str) -> Result<String, String> {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
    adb::resolve_online_serial(&phone.runtime, &phone.adb_serial)
}

#[tauri::command]
fn adb_screenshot(state: State<AppState>, id: String) -> Result<String, String> {
    let serial = resolve_phone_serial(&state, &id)?;
    adb::adb_screenshot_base64(&serial)
}

#[tauri::command]
fn adb_info(state: State<AppState>, id: String) -> Result<adb::DeviceInfo, String> {
    let serial = resolve_phone_serial(&state, &id)?;
    adb::adb_device_info(&serial)
}

#[tauri::command]
fn adb_tap(state: State<AppState>, id: String, x: i32, y: i32) -> Result<(), String> {
    let serial = resolve_phone_serial(&state, &id)?;
    adb::adb_tap(&serial, x, y)
}

#[tauri::command]
fn adb_key(state: State<AppState>, id: String, key: String) -> Result<(), String> {
    let serial = resolve_phone_serial(&state, &id)?;
    adb::adb_key(&serial, &key)
}

#[tauri::command]
fn adb_text(state: State<AppState>, id: String, text: String) -> Result<(), String> {
    let serial = resolve_phone_serial(&state, &id)?;
    adb::adb_text(&serial, &text)
}

#[tauri::command]
fn adb_open_url(state: State<AppState>, id: String, url: String) -> Result<(), String> {
    let serial = resolve_phone_serial(&state, &id)?;
    adb::adb_open_url(&serial, &url)
}

#[tauri::command]
fn adb_install_apk(state: State<AppState>, id: String, apk_path: String) -> Result<String, String> {
    let serial = resolve_phone_serial(&state, &id)?;
    adb::adb_install_apk(&serial, &apk_path)
}

#[tauri::command]
fn proxies_list(state: State<AppState>) -> Result<Vec<proxies::ProxyEntry>, String> {
    let conn = state.db.lock().unwrap();
    proxies::list_proxies(&conn)
}

#[tauri::command]
fn proxy_add(
    state: State<AppState>,
    name: String,
    protocol: String,
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
) -> Result<proxies::ProxyEntry, String> {
    let conn = state.db.lock().unwrap();
    proxies::add_proxy(
        &conn,
        &name,
        &protocol,
        &host,
        port,
        username.as_deref().unwrap_or(""),
        password.as_deref().unwrap_or(""),
    )
}

#[tauri::command]
fn proxy_delete(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    proxies::delete_proxy(&conn, &id)
}

#[tauri::command]
fn proxy_check(state: State<AppState>, id: String) -> Result<proxies::ProxyCheckResult, String> {
    let conn = state.db.lock().unwrap();
    proxies::check_proxy_tcp(&conn, &id)
}

#[tauri::command]
fn api_settings(state: State<AppState>) -> Result<Value, String> {
    let conn = state.db.lock().unwrap();
    let token = db::get_api_token(&conn).map_err(|e| e.to_string())?;
    Ok(json!({
        "port": 51790,
        "token": token,
        "dataRoot": state.data_root.to_string_lossy(),
        "mcpConfig": mcp::build_mcp_config(51790, &token)
    }))
}

#[tauri::command]
fn regenerate_token(state: State<AppState>) -> Result<String, String> {
    let conn = state.db.lock().unwrap();
    db::regenerate_api_token(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_data_folder(state: State<AppState>) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&state.data_root)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    let state = AppState::init(None).expect("Failed to initialize AndroidHub AppState");
    let api_state = state.clone();

    tauri::async_runtime::spawn(async move {
        api::serve_local_api(api_state, 51790).await;
    });

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            profiles_list,
            profile_create,
            profile_start,
            profile_stop,
            profile_delete,
            profile_backup,
            phones_list,
            phone_presets,
            phone_create,
            phone_start,
            phone_stop,
            phone_delete,
            phone_new_identity,
            adb_devices,
            adb_screenshot,
            adb_info,
            adb_tap,
            adb_key,
            adb_text,
            adb_open_url,
            adb_install_apk,
            proxies_list,
            proxy_add,
            proxy_delete,
            proxy_check,
            api_settings,
            regenerate_token,
            open_data_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Android Hub");
}
