pub mod adb;
pub mod api;
pub mod credentials;
pub mod db;
pub mod mcp;
pub mod phone_apps;
pub mod phone_runtime;
pub mod phones;
pub mod profiles;
pub mod proxies;
pub mod qemu_runner;
pub mod window_sync;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct AppState {
    pub data_root: PathBuf,
    pub db: Arc<Mutex<rusqlite::Connection>>,
    pub operations: Arc<RwLock<HashMap<String, OperationStatus>>>,
    pub running_phones: Arc<Mutex<HashMap<String, u32>>>,
    pub running_profiles: Arc<Mutex<HashMap<String, u32>>>,
    pub running_proxies: Arc<Mutex<HashMap<String, u32>>>,
    pub running_viewers: Arc<Mutex<HashMap<String, u32>>>,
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
        let _ = conn.execute("UPDATE phones SET state = 'stopped' WHERE state IN ('running', 'booting')", []);

        Ok(Self {
            data_root: root,
            db: Arc::new(Mutex::new(conn)),
            operations: Arc::new(RwLock::new(HashMap::new())),
            running_phones: Arc::new(Mutex::new(HashMap::new())),
            running_profiles: Arc::new(Mutex::new(HashMap::new())),
            running_proxies: Arc::new(Mutex::new(HashMap::new())),
            running_viewers: Arc::new(Mutex::new(HashMap::new())),
        })
    }
}

pub fn default_data_root() -> PathBuf {
    if let Ok(env_root) = std::env::var("ANDROIDHUB_DATA_ROOT") {
        if !env_root.trim().is_empty() {
            return PathBuf::from(env_root);
        }
    }
    if let Some(base) = directories::BaseDirs::new() {
        return base.data_local_dir().join("AndroidHub");
    }
    PathBuf::from("./AndroidHub")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_db_and_crud_lifecycle() {
        let tmp = std::env::temp_dir().join(format!("android_hub_test_{}", uuid::Uuid::new_v4()));
        let state = AppState::init(Some(tmp.clone())).expect("init state");
        let conn = state.db.lock().unwrap();

        let tok1 = db::get_api_token(&conn).expect("get token");
        assert!(tok1.starts_with("ah_"));
        let tok2 = db::regenerate_api_token(&conn).expect("regen token");
        assert_ne!(tok1, tok2);

        let phone = phones::create_phone(&conn, "Test POCO", "poco-f6", "avd", "ah_test1", "JP", "")
            .expect("create phone");
        assert!((10..=30).contains(&phone.uptime_days));
        assert_eq!(phone.arm_mode, "ndk-arm64");
        let id_info = phones::generate_phone_identity(&conn, &tmp, &phone).expect("gen identity");
        assert!(id_info.get("imei").is_some());

        let updated = phones::update_phone_meta(
            &conn,
            &phone.id,
            phones::PhoneUpdateMeta {
                name: Some("POCO Updated".into()),
                preset: None,
                platform: None,
                country: Some("VN".into()),
                locale: None,
                timezone: None,
                carrier: Some("Viettel".into()),
                proxy: None,
                folder: Some("tiktok-vn".into()),
                tags: Some("[\"vip\"]".into()),
                notes: Some("test note".into()),
                gps_lat: Some(21.0278),
                gps_lon: Some(105.8342),
                arm_mode: Some("ndk-arm64".into()),
                uptime_days: Some(24),
            },
        )
        .expect("update meta");
        assert_eq!(updated.name, "POCO Updated");
        assert_eq!(updated.folder, "tiktok-vn");
        assert_eq!(updated.uptime_days, 24);

        assert_eq!(phones::list_phones(&conn).unwrap().len(), 1);
        phones::delete_phone(&conn, &phone.id).unwrap();
        assert_eq!(phones::list_phones(&conn).unwrap().len(), 0);

        let prof = profiles::create_profile(&conn, "Work Chrome", "work", "").expect("create profile");
        let prof_dir = tmp.join("profiles").join(&prof.id);
        std::fs::create_dir_all(&prof_dir).unwrap();
        std::fs::write(prof_dir.join("prefs.json"), r#"{"ok":true}"#).unwrap();
        let zip_path = profiles::backup_profile_zip(&conn, &tmp, &prof.id).expect("backup zip");
        assert!(PathBuf::from(zip_path).exists());
        profiles::delete_profile(&conn, &prof.id).unwrap();
        assert_eq!(profiles::list_profiles(&conn).unwrap().len(), 0);

        let px = proxies::add_proxy(&conn, "Local Socks", "socks5", "127.0.0.1", 28000, "", "")
            .expect("add proxy");
        let sb_path = tmp.join("proxy.json");
        proxies::build_singbox_config(&sb_path, 28000, "socks5", "127.0.0.1", 1080, "", "").unwrap();
        assert!(sb_path.exists());
        assert_eq!(proxies::list_proxies(&conn).unwrap().len(), 1);
        proxies::delete_proxy(&conn, &px.id).unwrap();
        assert_eq!(proxies::list_proxies(&conn).unwrap().len(), 0);

        let qemu_args = qemu_runner::build_qemu_launch_args(
            &tmp,
            &tmp.join("p1"),
            6300,
            30100,
            "poco-f6",
            "SER123",
            "a6:e8:d2:7e:b0:f4",
        );
        assert!(qemu_args.contains(&"whpx".to_string()));

        drop(conn);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
