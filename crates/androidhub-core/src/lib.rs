pub mod adb;
pub mod api;
pub mod credentials;
pub mod db;
pub mod mcp;
pub mod phones;
pub mod profiles;
pub mod proxies;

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
        // Reset stale states on fresh startup; real online status is synced on demand
        let _ = conn.execute("UPDATE profiles SET state = 'stopped' WHERE state = 'running'", []);
        let _ = conn.execute("UPDATE phones SET state = 'stopped' WHERE state = 'running'", []);

        Ok(Self {
            data_root: root,
            db: Arc::new(Mutex::new(conn)),
            operations: Arc::new(RwLock::new(HashMap::new())),
            running_phones: Arc::new(Mutex::new(HashMap::new())),
            running_profiles: Arc::new(Mutex::new(HashMap::new())),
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

        // API token created & regeneratable
        let tok1 = db::get_api_token(&conn).expect("get token");
        assert!(tok1.starts_with("ah_"));
        let tok2 = db::regenerate_api_token(&conn).expect("regen token");
        assert_ne!(tok1, tok2);

        // Phone CRUD & identity
        let phone = phones::create_phone(&conn, "Test POCO", "poco-f6", "avd", "ah_test1", "JP", "")
            .expect("create phone");
        let id_info = phones::generate_phone_identity(&tmp, &phone).expect("gen identity");
        assert!(id_info.get("imei").is_some());
        assert_eq!(phones::list_phones(&conn).unwrap().len(), 1);
        phones::delete_phone(&conn, &phone.id).unwrap();
        assert_eq!(phones::list_phones(&conn).unwrap().len(), 0);

        // Profile CRUD & ZIP backup
        let prof = profiles::create_profile(&conn, "Work Chrome", "work", "").expect("create profile");
        let prof_dir = tmp.join("profiles").join(&prof.id);
        std::fs::create_dir_all(&prof_dir).unwrap();
        std::fs::write(prof_dir.join("prefs.json"), r#"{"ok":true}"#).unwrap();
        let zip_path = profiles::backup_profile_zip(&conn, &tmp, &prof.id).expect("backup zip");
        assert!(PathBuf::from(zip_path).exists());
        profiles::delete_profile(&conn, &prof.id).unwrap();
        assert_eq!(profiles::list_profiles(&conn).unwrap().len(), 0);

        // Proxy CRUD
        let px = proxies::add_proxy(&conn, "Local Socks", "socks5", "127.0.0.1", 28000, "", "")
            .expect("add proxy");
        assert_eq!(proxies::list_proxies(&conn).unwrap().len(), 1);
        proxies::delete_proxy(&conn, &px.id).unwrap();
        assert_eq!(proxies::list_proxies(&conn).unwrap().len(), 0);

        drop(conn);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
