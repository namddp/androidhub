#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use androidhub_core::{
    adb, api, db, mcp, phone_apps, phone_runtime, phones, profiles, proxies, qemu_runner,
    window_sync, AppState,
};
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
    platform: Option<String>,
    runtime: Option<String>,
    adb_serial: Option<String>,
    country: Option<String>,
    proxy: Option<String>,
    folder: Option<String>,
    tags: Option<String>,
    notes: Option<String>,
    arm_mode: Option<String>,
    uptime_days: Option<i64>,
) -> Result<phones::PhoneProfile, String> {
    let preset_val = preset.as_deref().unwrap_or("poco-f6");
    let runtime_val = runtime.as_deref().unwrap_or("avd");
    let platform_val = platform.as_deref().unwrap_or("android-35");
    let mut created = {
        let conn = state.db.lock().unwrap();
        let p = phones::create_phone(
            &conn,
            &name,
            preset_val,
            runtime_val,
            adb_serial.as_deref().unwrap_or(""),
            country.as_deref().unwrap_or("JP"),
            proxy.as_deref().unwrap_or(""),
        )?;
        phones::update_phone_meta(
            &conn,
            &p.id,
            phones::PhoneUpdateMeta {
                name: None,
                preset: None,
                platform: Some(platform_val.to_string()),
                country: None,
                locale: None,
                timezone: None,
                carrier: None,
                proxy: None,
                folder,
                tags,
                notes,
                gps_lat: None,
                gps_lon: None,
                arm_mode,
                uptime_days,
            },
        )?
    };

    if runtime_val == "avd" && created.adb_serial.trim().is_empty() {
        let avd_name = phones::create_isolated_avd(&created.id, preset_val, &created.platform)?;
        let conn = state.db.lock().unwrap();
        phones::set_phone_serial(&conn, &created.id, &avd_name)?;
        created.adb_serial = avd_name;
    }
    let conn = state.db.lock().unwrap();
    let _ = phones::generate_phone_identity(&conn, &state.data_root, &created);
    Ok(created)
}

#[tauri::command]
fn phone_update(
    state: State<AppState>,
    id: String,
    meta: phones::PhoneUpdateMeta,
) -> Result<phones::PhoneProfile, String> {
    let conn = state.db.lock().unwrap();
    phones::update_phone_meta(&conn, &id, meta)
}

#[tauri::command]
fn phone_start(state: State<AppState>, id: String) -> Result<(), String> {
    let scrcpy_ready = qemu_runner::inspect_vm_environment().scrcpy_ready;
    let phone = {
        let conn = state.db.lock().unwrap();
        let mut running = state.running_phones.lock().unwrap();
        let mut running_px = state.running_proxies.lock().unwrap();
        let mut phone = phones::list_phones(&conn)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
        let local_port = phone_runtime::start_singbox_for_phone(
            &state.data_root,
            &conn,
            &phone,
            &mut running_px,
        )?;
        phones::start_phone_process_with_proxy(
            &mut phone,
            &conn,
            &mut running,
            local_port,
            scrcpy_ready,
        )?;
        (phone, local_port)
    };
    let (p_clone, lp) = phone;
    if p_clone.runtime == "avd" || p_clone.runtime == "qemu-redroid" {
        phone_runtime::spawn_boot_provisioner(
            state.data_root.clone(),
            state.db.clone(),
            state.running_viewers.clone(),
            p_clone,
            lp,
            scrcpy_ready,
        );
    } else if scrcpy_ready {
        if let Ok(serial) = adb::resolve_online_serial(&p_clone.runtime, &p_clone.adb_serial) {
            let pid = phone_runtime::launch_scrcpy_window(
                &serial,
                &format!("{} [{}]", p_clone.name, p_clone.preset),
            )?;
            state.running_viewers.lock().unwrap().insert(p_clone.id, pid);
        }
    }
    Ok(())
}

#[tauri::command]
fn phone_open_screen(state: State<AppState>, id: String) -> Result<(), String> {
    let phone = {
        let conn = state.db.lock().unwrap();
        phones::list_phones(&conn)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?
    };
    let serial = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial)?;
    let pid = phone_runtime::launch_scrcpy_window(
        &serial,
        &format!("{} [{}]", phone.name, phone.preset),
    )?;
    state.running_viewers.lock().unwrap().insert(phone.id, pid);
    Ok(())
}

#[tauri::command]
fn phone_stop(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_phones.lock().unwrap();
    if let Some(pid) = state.running_proxies.lock().unwrap().remove(&id) {
        adb::kill_pid(pid);
    }
    if let Some(pid) = state.running_viewers.lock().unwrap().remove(&id) {
        adb::kill_pid(pid);
    }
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
fn phones_batch_action(
    state: State<AppState>,
    ids: Vec<String>,
    action: String,
) -> Result<usize, String> {
    let conn = state.db.lock().unwrap();
    let mut running = state.running_phones.lock().unwrap();
    let all = phones::list_phones(&conn)?;
    let mut count = 0usize;
    for id in ids {
        if let Some(mut p) = all.iter().find(|x| x.id == id).cloned() {
            match action.as_str() {
                "start" => {
                    if phones::start_phone_process(&mut p, &conn, &mut running).is_ok() {
                        count += 1;
                    }
                }
                "stop" => {
                    if phones::stop_phone_process(&p, &conn, &mut running).is_ok() {
                        count += 1;
                    }
                }
                "delete" => {
                    let _ = phones::stop_phone_process(&p, &conn, &mut running);
                    phones::remove_isolated_avd(&p.adb_serial);
                    if phones::delete_phone(&conn, &p.id).is_ok() {
                        count += 1;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(count)
}

#[tauri::command]
fn phone_new_identity(state: State<AppState>, id: String) -> Result<Value, String> {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
    phones::generate_phone_identity(&conn, &state.data_root, &phone)
}

#[tauri::command]
fn phone_set_gps(state: State<AppState>, id: String, lat: f64, lon: f64) -> Result<(), String> {
    let serial = {
        let conn = state.db.lock().unwrap();
        let phone = phones::update_phone_meta(
            &conn,
            &id,
            phones::PhoneUpdateMeta {
                name: None,
                preset: None,
                platform: None,
                country: None,
                locale: None,
                timezone: None,
                carrier: None,
                proxy: None,
                folder: None,
                tags: None,
                notes: None,
                gps_lat: Some(lat),
                gps_lon: Some(lon),
                arm_mode: None,
                uptime_days: None,
            },
        )?;
        adb::resolve_online_serial(&phone.runtime, &phone.adb_serial).ok()
    };
    if let Some(s) = serial {
        let _ = adb::adb_set_gps(&s, lat, lon);
    }
    Ok(())
}

#[tauri::command]
fn phone_follow_network(state: State<AppState>, id: String) -> Result<phones::PhoneProfile, String> {
    let (proxy_url, phone_runtime, phone_serial) = {
        let conn = state.db.lock().unwrap();
        let phone = phones::list_phones(&conn)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
        (phone.proxy, phone.runtime, phone.adb_serial)
    };

    let conn = state.db.lock().unwrap();
    let proxies_list = proxies::list_proxies(&conn)?;
    let matched = proxies_list.into_iter().find(|px| {
        proxy_url.contains(&format!("{}:{}", px.host, px.port))
    });

    let updated = if let Some(px) = matched {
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

        phones::update_phone_meta(
            &conn,
            &id,
            phones::PhoneUpdateMeta {
                name: None,
                preset: None,
                platform: None,
                country: Some(country),
                locale: Some(def_loc.into()),
                timezone: Some(tz.clone()),
                carrier: Some(def_car.into()),
                proxy: None,
                folder: None,
                tags: None,
                notes: None,
                gps_lat: Some(lat),
                gps_lon: Some(lon),
                arm_mode: None,
                uptime_days: None,
            },
        )?
    } else {
        return Err("Hãy gắn Proxy HTTP và Kiểm tra Proxy trước để khớp vùng tự động.".to_string());
    };

    if let Ok(serial) = adb::resolve_online_serial(&phone_runtime, &phone_serial) {
        let _ = adb::adb_set_gps(&serial, updated.gps_lat, updated.gps_lon);
        let _ = adb::adb_set_timezone(&serial, &updated.timezone);
    }
    Ok(updated)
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
fn phone_apps_list(state: State<AppState>) -> Result<Vec<phone_apps::PhoneApp>, String> {
    let conn = state.db.lock().unwrap();
    phone_apps::list_apps(&conn)
}

#[tauri::command]
fn phone_app_add(
    state: State<AppState>,
    apk_path: String,
    name: Option<String>,
) -> Result<phone_apps::PhoneApp, String> {
    let conn = state.db.lock().unwrap();
    phone_apps::add_apk(&conn, &state.data_root, &apk_path, name.as_deref())
}

#[tauri::command]
fn phone_app_delete(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    phone_apps::delete_app(&conn, &id)
}

#[tauri::command]
fn phone_app_install_many(
    state: State<AppState>,
    app_id: String,
    phone_ids: Vec<String>,
) -> Result<usize, String> {
    let (apk_path, targets) = {
        let conn = state.db.lock().unwrap();
        let app = phone_apps::list_apps(&conn)?
            .into_iter()
            .find(|a| a.id == app_id)
            .ok_or_else(|| "Không tìm thấy APK trong kho".to_string())?;
        let all_phones = phones::list_phones(&conn)?;
        let matched: Vec<phones::PhoneProfile> = all_phones
            .into_iter()
            .filter(|p| phone_ids.contains(&p.id))
            .collect();
        (app.apk_path, matched)
    };
    let mut ok = 0usize;
    for p in targets {
        if let Ok(serial) = adb::resolve_online_serial(&p.runtime, &p.adb_serial) {
            if phone_apps::install_app_on_serial(&serial, &apk_path).is_ok() {
                ok += 1;
            }
        }
    }
    Ok(ok)
}

#[tauri::command]
fn sync_windows() -> Vec<window_sync::WindowItem> {
    window_sync::list_phone_windows()
}

#[tauri::command]
fn sync_arrange(columns: Option<i32>) -> Result<usize, String> {
    window_sync::arrange_phone_windows(columns.unwrap_or(3))
}

#[tauri::command]
fn sync_action(
    state: State<AppState>,
    phone_ids: Vec<String>,
    action: String,
    value: String,
) -> Result<usize, String> {
    let all_phones = {
        let conn = state.db.lock().unwrap();
        phones::list_phones(&conn)?
    };
    let mut ok = 0usize;
    for p in all_phones.into_iter().filter(|x| phone_ids.contains(&x.id)) {
        if let Ok(serial) = adb::resolve_online_serial(&p.runtime, &p.adb_serial) {
            let res = match action.as_str() {
                "key" => adb::adb_key(&serial, &value),
                "text" => adb::adb_text(&serial, &value),
                "open-url" => adb::adb_open_url(&serial, &value),
                "tap" => {
                    let parts: Vec<i32> = value
                        .split(',')
                        .filter_map(|v| v.trim().parse().ok())
                        .collect();
                    if parts.len() == 2 {
                        adb::adb_tap(&serial, parts[0], parts[1])
                    } else {
                        Err("Tọa độ tap không hợp lệ".into())
                    }
                }
                _ => Err("Lệnh không hỗ trợ".into()),
            };
            if res.is_ok() {
                ok += 1;
            }
        }
    }
    Ok(ok)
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
fn vm_environment_status() -> qemu_runner::VmEnvironmentStatus {
    qemu_runner::inspect_vm_environment()
}

#[tauri::command]
fn vm_import_iso(iso_path: String) -> Result<String, String> {
    let src = std::path::Path::new(&iso_path);
    if !src.exists() {
        return Err("Không tìm thấy file ISO.".into());
    }
    let pack_dir = qemu_runner::preferred_vm_pack_dir();
    std::fs::create_dir_all(&pack_dir).map_err(|e| e.to_string())?;
    let name = src.file_name().and_then(|s| s.to_str()).unwrap_or("android.iso");
    let dest = pack_dir.join(name);
    std::fs::copy(src, &dest).map_err(|e| format!("Không chép được file ISO: {e}"))?;
    Ok(dest.to_string_lossy().to_string())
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
            phone_update,
            phone_start,
            phone_open_screen,
            phone_stop,
            phone_delete,
            phones_batch_action,
            phone_new_identity,
            phone_set_gps,
            phone_follow_network,
            adb_devices,
            adb_screenshot,
            adb_info,
            adb_tap,
            adb_key,
            adb_text,
            adb_open_url,
            adb_install_apk,
            phone_apps_list,
            phone_app_add,
            phone_app_delete,
            phone_app_install_many,
            sync_windows,
            sync_arrange,
            sync_action,
            proxies_list,
            proxy_add,
            proxy_delete,
            proxy_check,
            vm_environment_status,
            vm_import_iso,
            api_settings,
            regenerate_token,
            open_data_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Android Hub");
}
