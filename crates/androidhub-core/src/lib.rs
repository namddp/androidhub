pub mod adb;
pub mod ai_client;
pub mod api;
pub mod credentials;
pub mod db;
pub mod human_touch;
pub mod mcp;
pub mod phone_apps;
pub mod phone_frame;
pub mod phone_runtime;
pub mod phone_toolbar;
pub mod phones;
pub mod profiles;
pub mod proxies;
pub mod qemu_runner;
pub mod touch_overlay;
pub mod window_sync;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BootProgressInfo {
    pub percent: u8,
    pub stage: String,
    pub elapsed_secs: u64,
}

#[derive(Clone)]
pub struct AppState {
    pub data_root: PathBuf,
    pub db: Arc<Mutex<rusqlite::Connection>>,
    pub api_port: Arc<Mutex<u16>>,
    pub operations: Arc<RwLock<HashMap<String, OperationStatus>>>,
    pub running_phones: Arc<Mutex<HashMap<String, u32>>>,
    pub running_qmp: Arc<Mutex<HashMap<String, u16>>>,
    pub running_profiles: Arc<Mutex<HashMap<String, u32>>>,
    pub running_profile_cdp: Arc<Mutex<HashMap<String, u16>>>,
    pub running_proxies: Arc<Mutex<HashMap<String, u32>>>,
    pub running_viewers: Arc<Mutex<HashMap<String, u32>>>,
    pub running_modems: Arc<Mutex<HashMap<String, u32>>>,
    pub provisioner_cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub boot_progress: Arc<Mutex<HashMap<String, BootProgressInfo>>>,
}

impl AppState {
    pub fn cancel_provisioner(&self, phone_id: &str) {
        if let Ok(mut map) = self.provisioner_cancels.lock() {
            if let Some(flag) = map.remove(phone_id) {
                flag.store(true, Ordering::SeqCst);
            }
        }
        self.clear_boot_progress(phone_id);
    }

    pub fn set_boot_progress(&self, phone_id: &str, percent: u8, stage: &str, elapsed_secs: u64) {
        if let Ok(mut map) = self.boot_progress.lock() {
            map.insert(
                phone_id.to_string(),
                BootProgressInfo {
                    percent: percent.min(100),
                    stage: stage.to_string(),
                    elapsed_secs,
                },
            );
        }
    }

    pub fn clear_boot_progress(&self, phone_id: &str) {
        if let Ok(mut map) = self.boot_progress.lock() {
            map.remove(phone_id);
        }
    }

    pub fn snapshot_boot_progress(&self) -> HashMap<String, BootProgressInfo> {
        self.boot_progress
            .lock()
            .map(|m| m.clone())
            .unwrap_or_default()
    }

    pub fn new_provisioner_cancel(&self, phone_id: &str) -> Arc<AtomicBool> {
        let mut map = self.provisioner_cancels.lock().unwrap();
        if let Some(old) = map.insert(phone_id.to_string(), Arc::new(AtomicBool::new(false))) {
            old.store(true, Ordering::SeqCst);
        }
        map.get(phone_id).unwrap().clone()
    }

    pub fn current_api_port(&self) -> u16 {
        *self.api_port.lock().unwrap()
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct OperationStatus {
    pub id: String,
    pub status: String, // pending | succeeded | failed
    pub target: String,
    pub detail: Option<String>,
}

impl AppState {
    pub fn init(data_root: Option<PathBuf>) -> Result<Self, String> {
        let root = data_root.unwrap_or_else(default_data_root);
        for sub in [
            "profiles",
            "phones",
            "browsers",
            "sessions",
            "backups",
            "extensions",
            "fonts",
            "logs",
            "phone-host",
            "phone-apps",
            "cloud-sync",
            "locks",
        ] {
            std::fs::create_dir_all(root.join(sub)).map_err(|e| e.to_string())?;
        }

        let db_path = root.join("androidhub.sqlite3");
        let conn = db::open_and_migrate(&db_path).map_err(|e| e.to_string())?;
        let _ = conn.execute("UPDATE profiles SET state = 'stopped' WHERE state = 'running'", []);
        let _ = conn.execute(
            "UPDATE phones SET state = 'stopped' WHERE state IN ('running', 'booting')",
            [],
        );
        db::log_event(&conn, "INFO", "app", "AndroidHub core initialized");

        Ok(Self {
            data_root: root,
            db: Arc::new(Mutex::new(conn)),
            api_port: Arc::new(Mutex::new(51790)),
            operations: Arc::new(RwLock::new(HashMap::new())),
            running_phones: Arc::new(Mutex::new(HashMap::new())),
            running_qmp: Arc::new(Mutex::new(HashMap::new())),
            running_profiles: Arc::new(Mutex::new(HashMap::new())),
            running_profile_cdp: Arc::new(Mutex::new(HashMap::new())),
            running_proxies: Arc::new(Mutex::new(HashMap::new())),
            running_viewers: Arc::new(Mutex::new(HashMap::new())),
            running_modems: Arc::new(Mutex::new(HashMap::new())),
            provisioner_cancels: Arc::new(Mutex::new(HashMap::new())),
            boot_progress: Arc::new(Mutex::new(HashMap::new())),
        })
    }
}

/// Returns true if this is the single primary desktop instance, false if another copy is already running
/// (in which case it restores and brings the existing Android Hub window to the foreground).
#[cfg(windows)]
pub fn try_acquire_single_instance() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let name: Vec<u16> = "Local\\AndroidHub_SingleInstance_Mutex"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
        if handle.is_err() {
            return true;
        }
        // Intentionally leak mutex handle for the lifetime of the process
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title: Vec<u16> = "Android Hub".encode_utf16().chain(Some(0)).collect();
            if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return false;
        }
        true
    }
}

#[cfg(not(windows))]
pub fn try_acquire_single_instance() -> bool {
    true
}

pub fn default_data_root() -> PathBuf {
    if let Ok(env_root) = std::env::var("ANDROIDHUB_DATA_ROOT") {
        if !env_root.trim().is_empty() {
            return PathBuf::from(env_root);
        }
    }
    let l_root = PathBuf::from(r"L:\AndroidHubData\app-data");
    if PathBuf::from(r"L:\").exists() {
        return l_root;
    }
    if let Some(base) = directories::BaseDirs::new() {
        return base.data_local_dir().join("AndroidHub");
    }
    PathBuf::from("./AndroidHub")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_db_and_crud_lifecycle() {
        let tmp = std::env::temp_dir().join(format!("android_hub_test_{}", uuid::Uuid::new_v4()));
        let state = AppState::init(Some(tmp.clone())).expect("init state");
        let conn = state.db.lock().unwrap();

        // Logs check
        db::log_event(&conn, "INFO", "test", "hello audit log");
        let logs = db::list_logs(&conn, 10).unwrap();
        assert!(logs.len() >= 2);
        assert_eq!(logs[0].message, "hello audit log");

        let tok1 = db::get_api_token(&conn).expect("get token");
        assert!(tok1.starts_with("ah_"));
        let tok2 = db::regenerate_api_token(&conn).expect("regen token");
        assert_ne!(tok1, tok2);

        // Phone + 12-country defaults + proxy rotation + sim_json backfill
        let mut phone = phones::create_phone(&conn, "Test POCO", "poco-f6", "avd", "ah_test1", "KR", "")
            .expect("create phone");
        assert_eq!(phone.timezone, "Asia/Seoul");
        assert_eq!(phone.carrier, "SKTelecom");
        assert!((10..=30).contains(&phone.uptime_days));
        assert_eq!(phone.arm_mode, "ndk-arm64");

        phones::ensure_phone_sim_json(&conn, &tmp, &mut phone);
        assert!(phone.sim_json.contains("\"imsi\""));
        let sim_val: serde_json::Value = serde_json::from_str(&phone.sim_json).unwrap();
        assert_eq!(sim_val["imsi"].as_str().unwrap().len(), 15);
        assert_eq!(sim_val["iccid"].as_str().unwrap().len(), 20);

        let updated = phones::update_phone_meta(
            &conn,
            &phone.id,
            phones::PhoneUpdateMeta {
                name: Some("POCO Updated".into()),
                country: Some("VN".into()),
                carrier: Some("Viettel".into()),
                folder: Some("tiktok-vn".into()),
                tags: Some("[\"vip\"]".into()),
                notes: Some("test note".into()),
                gps_lat: Some(21.0278),
                gps_lon: Some(105.8342),
                arm_mode: Some("ndk-arm64".into()),
                uptime_days: Some(24),
                proxy_rotation: Some(r#"["http://1.1.1.1:8080","socks5://2.2.2.2:1080"]"#.into()),
                ..Default::default()
            },
        )
        .expect("update meta");
        assert_eq!(updated.name, "POCO Updated");
        assert_eq!(updated.uptime_days, 24);

        let rot1 = phones::rotate_phone_proxy(&conn, &phone.id, None).expect("rotate 1");
        assert_eq!(rot1.proxy, "http://1.1.1.1:8080");
        let rot2 = phones::rotate_phone_proxy(&conn, &phone.id, None).expect("rotate 2");
        assert_eq!(rot2.proxy, "socks5://2.2.2.2:1080");

        assert_eq!(phones::list_phones(&conn).unwrap().len(), 1);
        phones::delete_phone(&conn, &phone.id).unwrap();
        assert_eq!(phones::list_phones(&conn).unwrap().len(), 0);

        // Profile backup + cookie copy
        let prof1 = profiles::create_profile(&conn, "Work Chrome", "work", "").expect("create p1");
        let prof2 = profiles::create_profile(&conn, "Backup Chrome", "work", "").expect("create p2");
        let p1_cookies = tmp.join("profiles").join(&prof1.id).join("Default").join("Network");
        std::fs::create_dir_all(&p1_cookies).unwrap();
        std::fs::write(p1_cookies.join("Cookies"), b"SQLite-cookie-stub").unwrap();
        let copied = profiles::copy_profile_cookies(&tmp, &prof1.id, &prof2.id).expect("copy cookies");
        assert_eq!(copied, 1);
        assert!(tmp.join("profiles").join(&prof2.id).join("Default/Network/Cookies").exists());

        let zip_path = profiles::backup_profile_zip(&conn, &tmp, &prof1.id).expect("backup zip");
        assert!(PathBuf::from(zip_path).exists());
        profiles::delete_profile(&conn, &prof1.id).unwrap();
        profiles::delete_profile(&conn, &prof2.id).unwrap();
        assert_eq!(profiles::list_profiles(&conn).unwrap().len(), 0);

        // Proxy CRUD + sing-box config
        let px = proxies::add_proxy(&conn, "Local Socks", "socks5", "127.0.0.1", 28000, "u", "p")
            .expect("add proxy");
        let sb_path = tmp.join("proxy.json");
        proxies::build_singbox_config(&sb_path, 28000, "socks5", "127.0.0.1", 1080, "u", "p").unwrap();
        assert!(sb_path.exists());
        proxies::delete_proxy(&conn, &px.id).unwrap();

        drop(conn);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_sim_xml_patch_and_bcd() {
        assert_eq!(phone_runtime::swap_bcd_digits("89860318640220133897"), "98683081462002318379");
        let sample = r#"
<IccProfile>
  <EF name="EF_ICCID" id="2FE2">
    <SIMIO cmd="B0" p1="0" p2="0" p3="A" data="">144,0,98683081462002318379</SIMIO>
    <CCID>89860318640220133897</CCID>
  </EF>
  <EF name="EF_IMSI" id="6F07"><CIMI>310260000000000</CIMI></EF>
  <EF name="EF_AD" id="6FAD">
    <SIMIO cmd="B0" p1="0" p2="0" p3="4" data="">144,0,00000003</SIMIO>
  </EF>
</IccProfile>"#;
        let patched = phone_runtime::patch_icc_profile_xml(
            sample,
            "440101234567890",
            "89440100123456789012",
            2,
        );
        assert!(patched.contains("<CIMI>440101234567890</CIMI>"));
        assert!(patched.contains("<CCID>89440100123456789012</CCID>"));
        assert!(patched.contains("144,0,00000002</SIMIO>"));
        assert!(patched.contains("144,0,98441000214365870921</SIMIO>"));
    }

    #[test]
    fn test_mcp_jsonrpc_and_origin_guard() {
        assert!(api::is_allowed_host("127.0.0.1:51790"));
        assert!(api::is_allowed_host("localhost:51790"));
        assert!(!api::is_allowed_host("evil.com"));
        assert!(!api::is_allowed_host(""));
        assert!(api::is_allowed_origin("http://127.0.0.1:1420"));
        assert!(api::is_allowed_origin("http://tauri.localhost"));
        assert!(!api::is_allowed_origin("https://evil.example.com"));
        assert_eq!(phones::normalize_avd_platform("android14"), "android-34");
        assert_eq!(phones::normalize_avd_platform("android-35"), "android-35");
        assert_eq!(phones::normalize_avd_platform("android-37.0"), "android-37.0");
        assert_eq!(phones::list_sim_carriers().as_array().unwrap().len(), 12);

        let tmp = std::env::temp_dir().join(format!("android_hub_mcp_{}", uuid::Uuid::new_v4()));
        let state = AppState::init(Some(tmp.clone())).expect("init state");

        let init_resp = mcp::handle_mcp_request(
            &state,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-06-18" }
            }),
        );
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "androidhub");
        assert_eq!(init_resp["result"]["protocolVersion"], "2025-06-18");

        let tools_resp = mcp::handle_mcp_request(
            &state,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        );
        let tools = tools_resp["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 24);

        let res_resp = mcp::handle_mcp_request(
            &state,
            json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/list" }),
        );
        assert!(res_resp["result"]["resources"].as_array().unwrap().len() >= 6);

        let call_resp = mcp::handle_mcp_request(
            &state,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "list_phones", "arguments": {} }
            }),
        );
        assert_eq!(call_resp["result"]["isError"], false);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_qemu_luks_args_builder() {
        let tmp = PathBuf::from(r"L:\AndroidHubData\vm-pack");
        let ovl = tmp.join("overlay-ah-mask.img");
        let args = qemu_runner::build_qemu_launch_args_with_luks(
            &tmp,
            &tmp.join("p1"),
            6301,
            30101,
            "poco-f6",
            "SER123",
            "a6:e8:d2:7e:b0:f4",
            1555200,
            Some(&ovl),
            Some(r"\\.\pipe\ah-ovl-test"),
        );
        assert!(args.contains(&"whpx".to_string()));
        assert!(args.iter().any(|a| a.contains("secret,id=ovlsec,file=\\\\.\\pipe\\ah-ovl-test")));
        assert!(args.iter().any(|a| a.contains("format=luks,key-secret=ovlsec,readonly=on")));
        assert!(args.iter().any(|a| a.contains("androidboot.hardware=redroid")));
        assert!(args.iter().any(|a| a.contains("androidboot.redroid_gpu_mode=host androidboot.redroid_gpu_node=/dev/dri/renderD128 androidboot.use_redroid_c2=1")));
        assert!(args.iter().any(|a| a == "virtio-gpu-gl-pci,xres=1220,yres=2712,max_hostmem=1073741824"));
        assert!(args.iter().any(|a| a == "Haswell-noTSX,-tsc-deadline"));
        assert!(args.iter().any(|a| a == "sdl,gl=on,window-close=off"));
        assert!(args.iter().any(|a| a.contains("vendor=SAMSUNG,product=KLUG8UHDB-B0E1")));
        assert!(args.iter().any(|a| a.contains("androidhub.boot_offset_sec=1555200")));
        assert!(args.iter().any(|a| a == "iothread,id=io0"));
        assert!(args.iter().any(|a| a == "virtio-scsi-pci,id=scsi0,iothread=io0"));
        assert!(args.iter().any(|a| a.contains("cache=writeback,aio=threads")));
        assert!(args.iter().any(|a| a == "-monitor") && args.iter().any(|a| a == "-parallel"));
        let vcpus = qemu_runner::recommended_vm_vcpus();
        assert!(vcpus == 4 || vcpus == 6);

        let fallback = qemu_runner::build_qemu_launch_args_with_gpu_mode(
            &tmp,
            &tmp.join("p1"),
            6301,
            30101,
            "poco-f6",
            "SER123",
            "a6:e8:d2:7e:b0:f4",
            1555200,
            900000,
            None,
            None,
            false,
        );
        assert!(fallback.iter().any(|a| a.contains("androidboot.redroid_gpu_mode=guest androidboot.use_redroid_c2=1")));
        assert!(fallback.iter().any(|a| a == "virtio-gpu-pci,xres=1220,yres=2712"));
        assert!(fallback.iter().any(|a| a == "none"));

        // Verify post-boot redroid script includes Codec2 dma_heap permissions + online ext4 grow mount trick
        let post_boot = phone_runtime::build_redroid_post_boot_cmd();
        assert!(post_boot.contains("chmod 0666 /dev/dma_heap/system"));
        assert!(post_boot.contains("mount -t ext4"));
        assert!(post_boot.contains("/mnt/ah_grow"));
        assert!(post_boot.contains("/system/bin/resize2fs"));
        assert!(post_boot.contains("umount /mnt/ah_grow"));

        // Verify Berberis 0.2.3 + isolated libb35.so pack detector
        let fake_pack = std::env::temp_dir().join(format!("ah_berberis_test_{}", uuid::Uuid::new_v4()));
        assert!(phone_runtime::berberis_pack_system_dir(&fake_pack).is_none());
        let lib64 = fake_pack.join("berberis").join("system").join("lib64");
        std::fs::create_dir_all(&lib64).unwrap();
        std::fs::write(lib64.join("libndk_translation.so"), b"elf").unwrap();
        assert!(phone_runtime::berberis_pack_system_dir(&fake_pack).is_none());
        std::fs::write(lib64.join("libb35.so"), b"elf").unwrap();
        assert!(phone_runtime::berberis_pack_system_dir(&fake_pack).is_none());
        std::fs::write(lib64.join("libberberis_exec_region.so"), b"elf").unwrap();
        assert!(phone_runtime::berberis_pack_system_dir(&fake_pack).is_some());
        let _ = std::fs::remove_dir_all(&fake_pack);
    }

    #[test]
    fn test_human_touch_bezier_and_curve() {
        let pts = human_touch::generate_human_swipe_points(540, 1900, 540, 600, 360);
        assert!(pts.len() >= 12);
        // Verify cubic Bezier arc deviates naturally from dead-straight x=540
        let max_x_dev = pts
            .iter()
            .map(|p| (p.x - 540.0).abs())
            .fold(0.0_f64, f64::max);
        assert!(max_x_dev >= 4.0, "Swipe must curve naturally like a human thumb");
        // Peak pressure in the middle should exceed touchdown edge pressure
        let mid_p = pts[pts.len() / 2].pressure;
        let start_p = pts[0].pressure;
        assert!(mid_p >= start_p);
        assert!(human_touch::smoothstep(0.0) == 0.0);
        assert!(human_touch::smoothstep(1.0) == 1.0);
    }

    #[test]
    fn test_singbox_multiprotocol_and_dns_guard() {
        let ss = phone_runtime::parse_proxy_url_full(
            "ss://YWVzLTI1Ni1nY206c2VjcmV0MTIz@1.2.3.4:8388#jp-node",
        )
        .expect("parse ss://");
        assert_eq!(ss.protocol, "ss");
        assert_eq!(ss.host, "1.2.3.4");
        assert_eq!(ss.port, 8388);
        assert_eq!(ss.username, "aes-256-gcm");
        assert_eq!(ss.password, "secret123");

        let vless = phone_runtime::parse_proxy_url_full(
            "vless://11111111-2222-3333-4444-555555555555@v.example.com:443?sni=cdn.example.com",
        )
        .expect("parse vless://");
        assert_eq!(vless.protocol, "vless");
        assert_eq!(vless.sni.as_deref(), Some("cdn.example.com"));

        let cfg = proxies::build_singbox_config_json(
            28199,
            &ss.protocol,
            &ss.host,
            ss.port,
            &ss.username,
            &ss.password,
            None,
        );
        assert_eq!(cfg["outbounds"][0]["type"], "shadowsocks");
        assert_eq!(cfg["outbounds"][0]["multiplex"]["enabled"], true);
        assert_eq!(cfg["dns"]["servers"][0]["detour"], "proxy");
        assert_eq!(cfg["route"]["rules"][1]["port"], 443);
        assert_eq!(cfg["route"]["rules"][1]["action"], "reject");

        let sb = PathBuf::from(r"L:\AndroidHubData\bin\sing-box.exe");
        if sb.exists() {
            let tmp_cfg = std::env::temp_dir().join(format!("ah_sb_test_{}.json", uuid::Uuid::new_v4()));
            std::fs::write(&tmp_cfg, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
            let out = adb::hidden_command(&sb)
                .args(["check", "-c", &tmp_cfg.to_string_lossy()])
                .output()
                .expect("run sing-box check");
            let _ = std::fs::remove_file(&tmp_cfg);
            assert!(
                out.status.success(),
                "sing-box check failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn test_ai_provider_routing_and_gemini_payload() {
        use ai_client::{build_gemini_payload, build_upstream_endpoint, detect_provider, AiProvider};

        assert_eq!(
            detect_provider("", "https://api.anthropic.com/v1/messages"),
            AiProvider::Anthropic
        );
        assert_eq!(
            detect_provider("", "https://generativelanguage.googleapis.com/v1beta"),
            AiProvider::Gemini
        );
        assert_eq!(
            detect_provider("openai", "http://127.0.0.1:11434/v1"),
            AiProvider::OpenAi
        );
        assert!(build_upstream_endpoint(
            AiProvider::Gemini,
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-2.5-flash",
            true
        )
        .contains(":streamGenerateContent?alt=sse"));

        let g = build_gemini_payload(
            &serde_json::json!({
                "system": "You are helpful",
                "messages": [{ "role": "user", "content": "hi" }]
            }),
            true,
        );
        assert_eq!(g["contents"][0]["role"], "user");
        assert!(g["tools"][0]["functionDeclarations"].as_array().unwrap().len() >= 34);
    }

    #[test]
    fn test_avd_platform_normalization() {
        assert_eq!(phones::normalize_avd_platform("android-34"), "android-34");
        assert_eq!(phones::normalize_avd_platform("android14"), "android-34");
        assert_eq!(phones::normalize_avd_platform("android-35"), "android-35");
        assert_eq!(phones::normalize_avd_platform("36"), "android-36");
        assert_eq!(phones::normalize_avd_platform("android-37.0"), "android-37.0");
    }

    #[test]
    fn test_mcp_34_tools_and_resources_prompts() {
        let tmp = std::env::temp_dir().join(format!("ah_mcp34_{}", uuid::Uuid::new_v4()));
        let state = AppState::init(Some(tmp.clone())).expect("init");
        let list = mcp::handle_mcp_request(
            &state,
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        );
        let tools = list["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 34, "expected >=34 MCP tools, got {}", tools.len());

        let res_list = mcp::handle_mcp_request(
            &state,
            serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" }),
        );
        assert_eq!(res_list["result"]["resources"].as_array().unwrap().len(), 6);

        let pr_get = mcp::handle_mcp_request(
            &state,
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "prompts/get",
                "params": { "name": "android_device_audit", "arguments": { "phone_id": "p1" } }
            }),
        );
        assert!(pr_get["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .contains("p1"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_dpapi_encrypt_decrypt_roundtrip() {
        let secret = "ah_super_secret_proxy_pass_2026!@#";
        let enc = credentials::dpapi_encrypt_string(secret).expect("dpapi encrypt");
        #[cfg(windows)]
        {
            assert!(enc.starts_with("dpapi:"));
            assert_ne!(enc, secret);
            assert!(!enc.contains(secret));
        }
        let dec = credentials::dpapi_decrypt_string(&enc).expect("dpapi decrypt");
        assert_eq!(dec, secret);
        // Legacy plaintext fallback still readable
        assert_eq!(credentials::dpapi_decrypt_string("legacy_plain").unwrap(), "legacy_plain");
    }

    #[test]
    fn test_qmp_host_touch_args_and_command_format() {
        let tmp = PathBuf::from(r"L:\AndroidHubData\vm-pack");
        let args = qemu_runner::build_qemu_launch_args(
            &tmp,
            &tmp.join("p_qmp"),
            6301,
            30101,
            "poco-f6",
            "SERQMP1",
            "a6:e8:d2:7e:b0:f5",
        );
        assert!(args.iter().any(|a| a == "virtio-tablet-pci,id=ah_tablet"));
        assert!(args.iter().any(|a| a == "tcp:127.0.0.1:44001,server=on,wait=off"));
        assert!(args.iter().any(|a| a == "socket,id=tch,host=127.0.0.1,port=34101,server=on,wait=off"));
        assert!(args.iter().any(|a| a == "virtserialport,chardev=tch,name=ah.touch"));
        assert_eq!(qemu_runner::default_qmp_port_for_adb(6300), 44000);
        assert_eq!(qemu_runner::default_qmp_port_for_adb(6305), 44005);
        assert_eq!(qemu_runner::default_touch_port_for_adb(6300), 34100);
        assert_eq!(qemu_runner::default_touch_port_for_adb(6305), 34105);
        assert_eq!(phone_frame::touch_port_from_serial("127.0.0.1:6300"), Some(34100));
        assert_eq!(phone_frame::touch_port_from_serial("emulator-5554"), None);
        assert_eq!(phone_frame::map_to_touch_4095(540.0, 1080), 2048);

        assert_eq!(human_touch::map_to_qmp_abs(610.0, 1220), 16384);
        let cmd = human_touch::build_qmp_input_command(None, 16384, 16384, Some(true));
        assert_eq!(cmd["execute"], "input-send-event");
        assert!(cmd["arguments"].get("device").is_none());
        assert_eq!(cmd["arguments"]["events"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn test_browser_fingerprint_stealth_and_extensions() {
        let tmp = std::env::temp_dir().join(format!("ah_fp_test_{}", uuid::Uuid::new_v4()));
        let fp1 = profiles::load_or_create_fingerprint(&tmp, "prof1");
        let fp2 = profiles::load_or_create_fingerprint(&tmp, "prof1");
        assert_eq!(fp1.seed, fp2.seed);
        assert_eq!(fp1.user_agent, fp2.user_agent);
        assert_eq!(fp1.hardware_concurrency, fp2.hardware_concurrency);

        let js = profiles::build_browser_stealth_js(&fp1);
        assert!(js.contains("hardwareConcurrency"));
        assert!(js.contains("deviceMemory"));
        assert!(js.contains("WebGL2RenderingContext"));
        assert!(js.contains("getImageData"));
        assert!(js.contains("getChannelData"));
        assert!(js.contains("measureText"));

        let ext_dir = tmp.join("extensions").join("sample_ext");
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(ext_dir.join("manifest.json"), "{}").unwrap();
        assert_eq!(profiles::collect_extension_dirs(&tmp, "prof1").len(), 1);

        let font_dir = tmp.join("fonts");
        std::fs::create_dir_all(&font_dir).unwrap();
        std::fs::write(font_dir.join("CustomNoto.ttf"), b"stub").unwrap();
        assert_eq!(profiles::collect_custom_fonts(&tmp), vec!["CustomNoto"]);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
