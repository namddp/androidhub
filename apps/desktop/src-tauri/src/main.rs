#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use androidhub_core::{
    adb, api, credentials, db, human_touch, mcp, phone_apps, phone_frame, phone_runtime, phones,
    profiles, proxies, qemu_runner, window_sync, AppState,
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
    let prof = profiles::create_profile(
        &conn,
        &name,
        folder.as_deref().unwrap_or(""),
        proxy.as_deref().unwrap_or(""),
    )?;
    db::log_event(&conn, "INFO", "profile", &format!("Created profile '{}'", prof.name));
    Ok(prof)
}

#[tauri::command]
async fn profile_start(state: State<'_, AppState>, id: String) -> Result<u16, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let mut running = st.running_profiles.lock().unwrap();
        let mut cdp = st.running_profile_cdp.lock().unwrap();
        let prof = profiles::list_profiles(&conn)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Không tìm thấy hồ sơ".to_string())?;
        let port = profiles::start_profile_process(&prof, &st.data_root, &conn, &mut running, &mut cdp)?;
        db::log_event(&conn, "INFO", "profile", &format!("Started profile '{}' on CDP :{port}", prof.name));
        Ok(port)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn profile_stop(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let mut running = st.running_profiles.lock().unwrap();
        let mut cdp = st.running_profile_cdp.lock().unwrap();
        profiles::stop_profile_process(&id, &conn, &mut running, &mut cdp)?;
        db::log_event(&conn, "INFO", "profile", &format!("Stopped profile {id}"));
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn profile_toggle_hidden(state: State<AppState>, id: String, hidden: bool) -> Result<(), String> {
    {
        let conn = state.db.lock().unwrap();
        profiles::set_profile_hidden(&conn, &id, hidden)?;
        db::log_event(
            &conn,
            "INFO",
            "profile",
            &format!("Set profile {id} headless/hidden = {hidden}"),
        );
    }
    if let Some(pid) = state.running_profiles.lock().unwrap().get(&id).copied() {
        let _ = profiles::control_profile_window(pid, if hidden { "hide" } else { "show" });
    }
    Ok(())
}

#[tauri::command]
async fn profile_automation(
    state: State<'_, AppState>,
    id: String,
) -> Result<profiles::ProfileAutomationInfo, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let port = st
            .running_profile_cdp
            .lock()
            .unwrap()
            .get(&id)
            .copied()
            .ok_or_else(|| "Hồ sơ trình duyệt chưa mở. Hãy bấm Mở trước.".to_string())?;
        let hidden = {
            let conn = st.db.lock().unwrap();
            profiles::list_profiles(&conn)
                .ok()
                .and_then(|l| l.into_iter().find(|p| p.id == id))
                .map(|p| p.window_hidden)
                .unwrap_or(false)
        };
        profiles::get_profile_automation(&id, port, hidden)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn profile_copy_cookies(
    state: State<'_, AppState>,
    src_id: String,
    dst_id: String,
) -> Result<Value, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let src_cdp = st.running_profile_cdp.lock().unwrap().get(&src_id).copied();
        let dst_cdp = st.running_profile_cdp.lock().unwrap().get(&dst_id).copied();
        let (mode, count) =
            profiles::copy_profile_cookies_smart(&st.data_root, &src_id, &dst_id, src_cdp, dst_cdp)?;
        let conn = st.db.lock().unwrap();
        db::log_event(
            &conn,
            "INFO",
            "profile",
            &format!("Copied {count} cookies ({mode}) from {src_id} to {dst_id}"),
        );
        Ok(json!({ "mode": mode, "count": count }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn profile_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let mut running = st.running_profiles.lock().unwrap();
        let mut cdp = st.running_profile_cdp.lock().unwrap();
        let _ = profiles::stop_profile_process(&id, &conn, &mut running, &mut cdp);
        profiles::delete_profile(&conn, &id)?;
        db::log_event(&conn, "INFO", "profile", &format!("Deleted profile {id}"));
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn profile_backup(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let path = profiles::backup_profile_zip(&conn, &st.data_root, &id)?;
        db::log_event(&conn, "INFO", "profile", &format!("Backed up profile {id} -> {path}"));
        Ok(path)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn phones_list(state: State<AppState>) -> Result<Vec<phones::PhoneProfile>, String> {
    let mut list = {
        let conn = state.db.lock().unwrap();
        phones::list_phones(&conn)?
    };
    let prog = state.snapshot_boot_progress();
    phones::enrich_phones_with_boot_progress(&mut list, &prog);
    Ok(list)
}

#[tauri::command]
fn phone_presets() -> Vec<phones::PhonePreset> {
    phones::list_presets()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn phone_create(
    state: State<AppState>,
    name: String,
    preset: Option<String>,
    platform: Option<String>,
    runtime: Option<String>,
    adb_serial: Option<String>,
    country: Option<String>,
    proxy: Option<String>,
    proxy_rotation: Option<String>,
    folder: Option<String>,
    tags: Option<String>,
    notes: Option<String>,
    arm_mode: Option<String>,
    uptime_days: Option<i64>,
) -> Result<phones::PhoneProfile, String> {
    let preset_val = preset.as_deref().unwrap_or("poco-f6");
    let runtime_val = runtime.as_deref().unwrap_or("avd");
    let platform_val = if runtime_val == "avd" {
        phones::normalize_avd_platform(platform.as_deref().unwrap_or("android-35"))
    } else {
        platform.as_deref().unwrap_or("android14-qemu")
    };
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
                platform: Some(platform_val.to_string()),
                proxy_rotation,
                folder,
                tags,
                notes,
                arm_mode,
                uptime_days,
                ..Default::default()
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
    db::log_event(
        &conn,
        "INFO",
        "phone",
        &format!("Created phone '{}' ({preset_val}, {runtime_val})", created.name),
    );
    Ok(created)
}

#[tauri::command]
fn phone_update(
    state: State<AppState>,
    id: String,
    meta: phones::PhoneUpdateMeta,
) -> Result<phones::PhoneProfile, String> {
    let conn = state.db.lock().unwrap();
    let updated = phones::update_phone_meta(&conn, &id, meta)?;
    db::log_event(&conn, "INFO", "phone", &format!("Updated config for '{}'", updated.name));
    Ok(updated)
}

#[tauri::command]
async fn phone_start(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let st = state.inner().clone();
    let scrcpy_ready = qemu_runner::inspect_vm_environment().scrcpy_ready;

    let (p_clone, lp, outcome) = tauri::async_runtime::spawn_blocking(move || {
        let mut phone = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?
        };
        let local_port = phone_runtime::start_singbox_for_phone(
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
            local_port,
            scrcpy_ready,
        )?;
        {
            let conn = st.db.lock().unwrap();
            db::log_event(
                &conn,
                "INFO",
                "phone",
                &format!("Starting phone '{}' ({}, {})", phone.name, phone.runtime, phone.country),
            );
        }
        Ok::<(phones::PhoneProfile, Option<u16>, phones::StartPhoneOutcome), String>((
            phone,
            local_port,
            outcome,
        ))
    })
    .await
    .map_err(|e| e.to_string())??;

    if outcome == phones::StartPhoneOutcome::Booting
        && (p_clone.runtime == "avd" || p_clone.runtime == "qemu-redroid")
    {
        let cancel = state.new_provisioner_cancel(&p_clone.id);
        phone_runtime::spawn_boot_provisioner(
            state.data_root.clone(),
            state.db.clone(),
            state.running_viewers.clone(),
            state.boot_progress.clone(),
            p_clone,
            lp,
            scrcpy_ready,
            cancel,
        );
    } else if outcome == phones::StartPhoneOutcome::AlreadyRunning && scrcpy_ready {
        let rv = state.running_viewers.clone();
        let pid_c = p_clone.id.clone();
        let rt = p_clone.runtime.clone();
        let ser = p_clone.adb_serial.clone();
        let title = format!("{} ✓", p_clone.name);
        let muted = p_clone.muted;
        let _ = tauri::async_runtime::spawn_blocking(move || {
            if let Ok(serial) = adb::resolve_online_serial(&rt, &ser) {
                let _ = phone_runtime::launch_scrcpy_for_phone_opts(&rv, &pid_c, &serial, &title, muted);
            }
        })
        .await;
    }
    Ok(())
}

#[tauri::command]
async fn phone_open_screen(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let phone = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?
        };
        let serial = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial)?;
        phone_runtime::launch_scrcpy_for_phone_opts(
            &st.running_viewers,
            &phone.id,
            &serial,
            &format!("{} ✓", phone.name),
            phone.muted,
        )?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn phone_stop(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.cancel_provisioner(&id);
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(pid) = st.running_proxies.lock().unwrap().remove(&id) {
            adb::kill_pid(pid);
        }
        if let Some(pid) = st.running_viewers.lock().unwrap().remove(&id) {
            adb::kill_pid(pid);
        }
        if let Some(pid) = st.running_modems.lock().unwrap().remove(&id) {
            adb::kill_pid(pid);
        }
        let phone = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?
        };
        {
            let conn = st.db.lock().unwrap();
            db::log_event(&conn, "INFO", "phone", &format!("Stopped phone '{}'", phone.name));
        }
        if let Some(tp) = phone_frame::touch_port_from_serial(&phone.adb_serial) {
            phone_frame::disconnect_touch_port(tp);
        }
        phones::stop_phone_process(&phone, &st.db, &st.running_phones)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn phone_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.cancel_provisioner(&id);
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(pid) = st.running_modems.lock().unwrap().remove(&id) {
            adb::kill_pid(pid);
        }
        if let Some(pid) = st.running_proxies.lock().unwrap().remove(&id) {
            adb::kill_pid(pid);
        }
        if let Some(pid) = st.running_viewers.lock().unwrap().remove(&id) {
            adb::kill_pid(pid);
        }
        let phone = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)?.into_iter().find(|p| p.id == id)
        };
        if let Some(phone) = phone {
            let _ = phones::stop_phone_process(&phone, &st.db, &st.running_phones);
            phones::remove_isolated_avd(&phone.adb_serial);
            let conn = st.db.lock().unwrap();
            db::log_event(&conn, "INFO", "phone", &format!("Deleted phone '{}'", phone.name));
        }
        let conn = st.db.lock().unwrap();
        phones::delete_phone(&conn, &id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn phones_batch_action(
    state: State<'_, AppState>,
    ids: Vec<String>,
    action: String,
) -> Result<usize, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let all = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)?
        };
        let scrcpy_ready = qemu_runner::inspect_vm_environment().scrcpy_ready;
        let mut count = 0usize;
        for id in ids {
            if let Some(mut p) = all.iter().find(|x| x.id == id).cloned() {
                match action.as_str() {
                    "start" => {
                        let lp = phone_runtime::start_singbox_for_phone(
                            &st.data_root,
                            &st.db,
                            &p,
                            &st.running_proxies,
                        )
                        .ok()
                        .flatten();
                        if let Ok(outcome) = phones::start_phone_process_with_proxy(
                            &mut p,
                            &st.data_root,
                            &st.db,
                            &st.running_phones,
                            &st.running_modems,
                            lp,
                            scrcpy_ready,
                        ) {
                            if outcome == phones::StartPhoneOutcome::Booting
                                && (p.runtime == "avd" || p.runtime == "qemu-redroid")
                            {
                                let cancel = st.new_provisioner_cancel(&p.id);
                                phone_runtime::spawn_boot_provisioner(
                                    st.data_root.clone(),
                                    st.db.clone(),
                                    st.running_viewers.clone(),
                                    st.boot_progress.clone(),
                                    p,
                                    lp,
                                    scrcpy_ready,
                                    cancel,
                                );
                            }
                            count += 1;
                        }
                    }
                    "stop" => {
                        st.cancel_provisioner(&p.id);
                        if let Some(pid) = st.running_modems.lock().unwrap().remove(&p.id) {
                            adb::kill_pid(pid);
                        }
                        if let Some(pid) = st.running_proxies.lock().unwrap().remove(&p.id) {
                            adb::kill_pid(pid);
                        }
                        if let Some(pid) = st.running_viewers.lock().unwrap().remove(&p.id) {
                            adb::kill_pid(pid);
                        }
                        if phones::stop_phone_process(&p, &st.db, &st.running_phones).is_ok() {
                            count += 1;
                        }
                    }
                    "delete" => {
                        st.cancel_provisioner(&p.id);
                        if let Some(pid) = st.running_modems.lock().unwrap().remove(&p.id) {
                            adb::kill_pid(pid);
                        }
                        let _ = phones::stop_phone_process(&p, &st.db, &st.running_phones);
                        phones::remove_isolated_avd(&p.adb_serial);
                        let conn = st.db.lock().unwrap();
                        if phones::delete_phone(&conn, &p.id).is_ok() {
                            count += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        let conn = st.db.lock().unwrap();
        db::log_event(&conn, "INFO", "phone", &format!("Batch '{action}' on {count} phones"));
        Ok(count)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn phone_new_identity(state: State<AppState>, id: String) -> Result<Value, String> {
    let conn = state.db.lock().unwrap();
    let phone = phones::list_phones(&conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
    let val = phones::generate_phone_identity(&conn, &state.data_root, &phone)?;
    db::log_event(&conn, "INFO", "identity", &format!("Generated new identity for '{}'", phone.name));
    Ok(val)
}

#[tauri::command]
async fn phone_apply_identity(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let phone = {
            let conn = st.db.lock().unwrap();
            let mut p = phones::list_phones(&conn)?
                .into_iter()
                .find(|x| x.id == id)
                .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
            phones::ensure_phone_sim_json(&conn, &st.data_root, &mut p);
            p
        };
        let serial = phone_runtime::apply_identity_live(&st.data_root, &phone)?;
        let conn = st.db.lock().unwrap();
        db::log_event(
            &conn,
            "INFO",
            "identity",
            &format!("Live-applied Android 15 identity to '{}' ({serial})", phone.name),
        );
        Ok(serial)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn phone_rotate_proxy(
    state: State<'_, AppState>,
    id: String,
    index: Option<usize>,
) -> Result<phones::PhoneProfile, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let updated = {
            let conn = st.db.lock().unwrap();
            phones::rotate_phone_proxy(&conn, &id, index)?
        };
        let _ = phone_runtime::apply_proxy_live(&st.data_root, &st.db, &st.running_proxies, &updated);
        let conn = st.db.lock().unwrap();
        db::log_event(
            &conn,
            "INFO",
            "proxy",
            &format!("Live-rotated proxy for '{}' -> {}", updated.name, updated.proxy),
        );
        Ok(updated)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn phone_set_gps(
    state: State<'_, AppState>,
    id: String,
    lat: f64,
    lon: f64,
) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (rt, ser) = {
            let conn = st.db.lock().unwrap();
            let phone = phones::update_phone_meta(
                &conn,
                &id,
                phones::PhoneUpdateMeta {
                    gps_lat: Some(lat),
                    gps_lon: Some(lon),
                    ..Default::default()
                },
            )?;
            db::log_event(&conn, "INFO", "gps", &format!("Set GPS for '{}' -> ({lat}, {lon})", phone.name));
            (phone.runtime, phone.adb_serial)
        };
        if let Ok(s) = adb::resolve_online_serial(&rt, &ser) {
            let _ = adb::adb_set_gps(&s, lat, lon);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn phone_follow_network(
    state: State<'_, AppState>,
    id: String,
) -> Result<phones::PhoneProfile, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (phone, px, pw) = {
            let conn = st.db.lock().unwrap();
            let phone = phones::list_phones(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
            let px = proxies::list_proxies(&conn)?
                .into_iter()
                .find(|px| phone.proxy.contains(&format!("{}:{}", px.host, px.port)))
                .ok_or_else(|| "Hãy gắn Proxy (HTTP/SOCKS5) và Kiểm tra Proxy trước để khớp vùng tự động.".to_string())?;
            let pw = credentials::read_proxy_secret_resolved(&conn, &px.id);
            (phone, px, pw)
        };

        let check = if px.country.is_empty() {
            proxies::check_proxy_adhoc(&px.id, &px.protocol, &px.host, px.port, &px.username, &pw).ok()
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

        let updated = {
            let conn = st.db.lock().unwrap();
            let u = phones::update_phone_meta(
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
            )?;
            db::log_event(
                &conn,
                "INFO",
                "phone",
                &format!("Follow-network matched '{}' -> {} ({})", u.name, u.country, u.timezone),
            );
            u
        };

        if let Ok(serial) = adb::resolve_online_serial(&phone.runtime, &phone.adb_serial) {
            let _ = adb::adb_set_gps(&serial, updated.gps_lat, updated.gps_lon);
            let _ = adb::adb_set_timezone(&serial, &updated.timezone);
        }
        Ok(updated)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_devices() -> Result<Vec<adb::AdbDevice>, String> {
    tauri::async_runtime::spawn_blocking(adb::list_adb_devices)
        .await
        .map_err(|e| e.to_string())?
}

fn resolve_phone_serial_lockfree(st: &AppState, id: &str) -> Result<String, String> {
    let (rt, ser) = {
        let conn = st.db.lock().unwrap();
        let phone = phones::list_phones(&conn)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Không tìm thấy điện thoại".to_string())?;
        (phone.runtime, phone.adb_serial)
    };
    adb::resolve_online_serial(&rt, &ser)
}

#[tauri::command]
async fn adb_screenshot(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        adb::adb_screenshot_base64(&serial)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_info(state: State<'_, AppState>, id: String) -> Result<adb::DeviceInfo, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        adb::adb_device_info(&serial)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_tap(state: State<'_, AppState>, id: String, x: i32, y: i32) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        adb::adb_tap(&serial, x, y)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_human_tap(state: State<'_, AppState>, id: String, x: i32, y: i32) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        human_touch::human_tap(&serial, &st.data_root, x, y)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_human_swipe(
    state: State<'_, AppState>,
    id: String,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: Option<u32>,
) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        human_touch::human_swipe(&serial, &st.data_root, x1, y1, x2, y2, duration_ms.unwrap_or(340))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_human_long_press(
    state: State<'_, AppState>,
    id: String,
    x: i32,
    y: i32,
    hold_ms: Option<u32>,
) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        human_touch::human_long_press(&serial, &st.data_root, x, y, hold_ms.unwrap_or(750))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_human_pinch(
    state: State<'_, AppState>,
    id: String,
    cx: i32,
    cy: i32,
    start_dist: i32,
    end_dist: i32,
    duration_ms: Option<u32>,
) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        human_touch::human_pinch(&serial, &st.data_root, cx, cy, start_dist, end_dist, duration_ms.unwrap_or(420))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_human_text(state: State<'_, AppState>, id: String, text: String) -> Result<usize, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        human_touch::human_text(&serial, &text)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_touch_caps(state: State<'_, AppState>, id: String) -> Result<human_touch::TouchDeviceCaps, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        human_touch::detect_touch_device(&serial)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_key(state: State<'_, AppState>, id: String, key: String) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        adb::adb_key(&serial, &key)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_text(state: State<'_, AppState>, id: String, text: String) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        adb::adb_text(&serial, &text)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_open_url(state: State<'_, AppState>, id: String, url: String) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        adb::adb_open_url(&serial, &url)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn adb_install_apk(
    state: State<'_, AppState>,
    id: String,
    apk_path: String,
) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let serial = resolve_phone_serial_lockfree(&st, &id)?;
        adb::adb_install_apk(&serial, &apk_path)
    })
    .await
    .map_err(|e| e.to_string())?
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
    let app = phone_apps::add_apk(&conn, &state.data_root, &apk_path, name.as_deref())?;
    db::log_event(&conn, "INFO", "apk", &format!("Added APK '{}'", app.name));
    Ok(app)
}

#[tauri::command]
fn phone_app_delete(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    phone_apps::delete_app(&conn, &id)
}

#[tauri::command]
async fn phone_app_install_many(
    state: State<'_, AppState>,
    app_id: String,
    phone_ids: Vec<String>,
) -> Result<usize, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (apk_path, targets) = {
            let conn = st.db.lock().unwrap();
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
    })
    .await
    .map_err(|e| e.to_string())?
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
async fn sync_action(
    state: State<'_, AppState>,
    phone_ids: Vec<String>,
    action: String,
    value: String,
) -> Result<usize, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let all_phones = {
            let conn = st.db.lock().unwrap();
            phones::list_phones(&conn)?
        };
        let mut ok = 0usize;
        for (idx, p) in all_phones.into_iter().filter(|x| phone_ids.contains(&x.id)).enumerate() {
            if idx > 0 {
                // Organic per-device timing jitter (35..135ms) to avoid robotic simultaneous sync patterns
                let jitter_ms = 35 + ((p.id.bytes().next().unwrap_or(7) as u64 * 17) % 100);
                std::thread::sleep(std::time::Duration::from_millis(jitter_ms));
            }
            if let Ok(serial) = adb::resolve_online_serial(&p.runtime, &p.adb_serial) {
                let res = match action.as_str() {
                    "key" => adb::adb_key(&serial, &value),
                    "text" => adb::adb_text(&serial, &value),
                    "human-text" => human_touch::human_text(&serial, &value).map(|_| ()),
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
                    "human-tap" => {
                        let parts: Vec<i32> = value
                            .split(',')
                            .filter_map(|v| v.trim().parse().ok())
                            .collect();
                        if parts.len() == 2 {
                            human_touch::human_tap(&serial, &st.data_root, parts[0], parts[1]).map(|_| ())
                        } else {
                            Err("Tọa độ human-tap không hợp lệ".into())
                        }
                    }
                    "human-swipe" => {
                        let parts: Vec<i32> = value
                            .split(',')
                            .filter_map(|v| v.trim().parse().ok())
                            .collect();
                        if parts.len() >= 4 {
                            let dur = parts.get(4).copied().unwrap_or(340) as u32;
                            human_touch::human_swipe(&serial, &st.data_root, parts[0], parts[1], parts[2], parts[3], dur)
                                .map(|_| ())
                        } else {
                            Err("Tọa độ human-swipe cần x1,y1,x2,y2".into())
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
    })
    .await
    .map_err(|e| e.to_string())?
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
    let px = proxies::add_proxy(
        &conn,
        &name,
        &protocol,
        &host,
        port,
        username.as_deref().unwrap_or(""),
        password.as_deref().unwrap_or(""),
    )?;
    db::log_event(&conn, "INFO", "proxy", &format!("Added proxy '{}' ({protocol}://{host}:{port})", px.name));
    Ok(px)
}

#[tauri::command]
fn proxy_delete(state: State<AppState>, id: String) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    proxies::delete_proxy(&conn, &id)
}

#[tauri::command]
async fn proxy_check(
    state: State<'_, AppState>,
    id: String,
) -> Result<proxies::ProxyCheckResult, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (px, pw) = {
            let conn = st.db.lock().unwrap();
            let px = proxies::list_proxies(&conn)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "Không tìm thấy proxy".to_string())?;
            let pw = credentials::read_proxy_secret_resolved(&conn, &id);
            (px, pw)
        };
        let res = proxies::check_proxy_adhoc(&id, &px.protocol, &px.host, px.port, &px.username, &pw)?;
        let conn = st.db.lock().unwrap();
        if res.ok {
            proxies::update_proxy_check_result(&conn, &id, &res);
        }
        db::log_event(&conn, if res.ok { "INFO" } else { "WARN" }, "proxy", &format!("Proxy {id}: {}", res.detail));
        Ok(res)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn vm_environment_status() -> qemu_runner::VmEnvironmentStatus {
    qemu_runner::inspect_vm_environment()
}

#[tauri::command]
async fn vm_luks_status() -> Result<qemu_runner::LuksOverlayInfo, String> {
    tauri::async_runtime::spawn_blocking(qemu_runner::inspect_luks_overlay)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn vm_luks_create(
    state: State<'_, AppState>,
    size_mb: Option<u32>,
) -> Result<qemu_runner::LuksOverlayInfo, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let path = qemu_runner::default_luks_overlay_path();
        qemu_runner::create_luks_overlay_image(&conn, &path, size_mb.unwrap_or(64))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn vm_luks_verify_pipe(state: State<'_, AppState>) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = st.db.lock().unwrap();
        let out = qemu_runner::verify_luks_named_pipe_unlock(&conn)?;
        db::log_event(&conn, "INFO", "luks", "Verified QEMU LUKS unlock over Windows Named Pipe");
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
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
fn logs_list(state: State<AppState>, limit: Option<usize>) -> Result<Vec<db::LogEntry>, String> {
    let conn = state.db.lock().unwrap();
    db::list_logs(&conn, limit.unwrap_or(150))
}

#[tauri::command]
fn logs_clear(state: State<AppState>) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    db::clear_logs(&conn)
}

#[tauri::command]
fn ai_config_get(state: State<AppState>) -> Value {
    let conn = state.db.lock().unwrap();
    let base_url = db::get_setting(&conn, "ai_base_url").unwrap_or_default();
    let model = db::get_setting(&conn, "ai_model").unwrap_or_default();
    let has_key = credentials::read_ai_secret()
        .ok()
        .flatten()
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    json!({
        "configured": !base_url.trim().is_empty(),
        "base_url": base_url,
        "model": model,
        "has_api_key": has_key,
    })
}

#[tauri::command]
fn ai_config_set(
    state: State<AppState>,
    base_url: String,
    model: String,
    api_key: Option<String>,
) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    db::set_setting(&conn, "ai_base_url", base_url.trim()).map_err(|e| e.to_string())?;
    db::set_setting(&conn, "ai_model", model.trim()).map_err(|e| e.to_string())?;
    if let Some(k) = api_key {
        if !k.trim().is_empty() {
            let _ = credentials::save_ai_secret(k.trim());
        }
    }
    db::log_event(&conn, "INFO", "ai", &format!("Saved AI provider URL: {}", base_url.trim()));
    Ok(())
}

#[tauri::command]
fn api_settings(state: State<AppState>) -> Result<Value, String> {
    let conn = state.db.lock().unwrap();
    let token = db::get_api_token(&conn).map_err(|e| e.to_string())?;
    let port = state.current_api_port();
    Ok(json!({
        "port": port,
        "token": token,
        "dataRoot": state.data_root.to_string_lossy(),
        "mcpConfig": mcp::build_mcp_config(port, &token)
    }))
}

#[tauri::command]
fn regenerate_token(state: State<AppState>) -> Result<String, String> {
    let conn = state.db.lock().unwrap();
    let tok = db::regenerate_api_token(&conn).map_err(|e| e.to_string())?;
    db::log_event(&conn, "WARN", "security", "Regenerated Local API & MCP token");
    Ok(tok)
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
    if !androidhub_core::try_acquire_single_instance() {
        return;
    }

    let state = AppState::init(None).expect("Failed to initialize AndroidHub AppState");
    let api_state = state.clone();
    let reconcile_state = state.clone();

    std::thread::spawn(move || {
        let _ = phones::reconcile_orphan_vms(
            &reconcile_state.db,
            &reconcile_state.running_phones,
            &reconcile_state.running_qmp,
            &reconcile_state.running_modems,
        );
    });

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
            profile_toggle_hidden,
            profile_automation,
            profile_copy_cookies,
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
            phone_apply_identity,
            phone_rotate_proxy,
            phone_set_gps,
            phone_follow_network,
            adb_devices,
            adb_screenshot,
            adb_info,
            adb_tap,
            adb_human_tap,
            adb_human_swipe,
            adb_human_long_press,
            adb_human_pinch,
            adb_human_text,
            adb_touch_caps,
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
            vm_luks_status,
            vm_luks_create,
            vm_luks_verify_pipe,
            vm_import_iso,
            logs_list,
            logs_clear,
            ai_config_get,
            ai_config_set,
            api_settings,
            regenerate_token,
            open_data_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Android Hub");
}
