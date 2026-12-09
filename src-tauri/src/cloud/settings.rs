//! Cloud-owned settings, stored as one keyring value (`cloud.app`).

use super::SETTINGS_KEY;
use crate::AppState;
use crate::db;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::State;

/// Built-in Google "Desktop app" OAuth client id. A client id is a public
/// identifier (not a secret); users can override it in Cloud settings.
pub(crate) const DEFAULT_DRIVE_CLIENT_ID: &str =
    "857685953420-m7r1thueekha6vhm0ff85k82n8stuv5k.apps.googleusercontent.com";
/// Built-in client secret for that Desktop client. Google requires it on the
/// token endpoint even for installed apps, where it is not confidential.
pub(crate) const DEFAULT_DRIVE_CLIENT_SECRET: &str = "";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudSettings {
    /// Google "Desktop app" OAuth client id; built-in default, overridable.
    pub drive_client_id: String,
    pub drive_client_secret: String,
    pub scan_interval_seconds: i64,
    pub archive_cache_dir: String,
    pub archive_cache_max_gb: i64,
    pub archive_cache_expiry_days: i64,
    pub resume_prompt: bool,
    pub preferred_audio_language: String,
    pub preferred_subtitle_language: String,
    /// Cloud-scoped TMDB key; Duvy's own key stays in Duvy's settings.
    pub tmdb_api_key: String,
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self {
            drive_client_id: DEFAULT_DRIVE_CLIENT_ID.to_string(),
            drive_client_secret: DEFAULT_DRIVE_CLIENT_SECRET.to_string(),
            scan_interval_seconds: 60,
            archive_cache_dir: String::new(),
            archive_cache_max_gb: 20,
            archive_cache_expiry_days: 7,
            resume_prompt: true,
            preferred_audio_language: String::new(),
            preferred_subtitle_language: String::new(),
            tmdb_api_key: String::new(),
        }
    }
}

impl CloudSettings {
    /// Stored values come from older builds or a hand-edited row; clamp here.
    fn sanitize(&mut self) {
        self.drive_client_id = self.drive_client_id.trim().to_string();
        if self.drive_client_id.is_empty() {
            self.drive_client_id = DEFAULT_DRIVE_CLIENT_ID.to_string();
        }
        self.drive_client_secret = self.drive_client_secret.trim().to_string();
        if self.drive_client_secret.is_empty() && !DEFAULT_DRIVE_CLIENT_SECRET.is_empty() {
            self.drive_client_secret = DEFAULT_DRIVE_CLIENT_SECRET.to_string();
        }
        self.scan_interval_seconds = self.scan_interval_seconds.clamp(10, 3600);
        self.archive_cache_max_gb = self.archive_cache_max_gb.clamp(1, 1024);
        self.archive_cache_expiry_days = self.archive_cache_expiry_days.clamp(1, 365);
    }
}

pub(crate) fn read(conn: &Connection) -> Result<CloudSettings, String> {
    let Some(value) = db::read_secret_kv(conn, SETTINGS_KEY).map_err(|error| error.to_string())?
    else {
        return Ok(CloudSettings::default());
    };
    let mut settings: CloudSettings = serde_json::from_value(value)
        .map_err(|error| format!("the stored Cloud settings could not be read: {error}"))?;
    settings.sanitize();
    Ok(settings)
}

pub(crate) fn write(
    conn: &Connection,
    mut settings: CloudSettings,
) -> Result<CloudSettings, String> {
    settings.sanitize();
    let value = serde_json::to_value(&settings).map_err(|error| error.to_string())?;
    db::write_secret_kv(conn, SETTINGS_KEY, &value).map_err(|error| error.to_string())?;
    Ok(settings)
}

pub(crate) fn load(state: &AppState) -> Result<CloudSettings, String> {
    let conn = state.db.conn();
    read(&conn)
}

#[tauri::command]
pub async fn cloud_settings_get(state: State<'_, AppState>) -> Result<CloudSettings, String> {
    load(&state)
}

#[tauri::command]
pub async fn cloud_settings_set(
    settings: CloudSettings,
    state: State<'_, AppState>,
) -> Result<CloudSettings, String> {
    let conn = state.db.conn();
    write(&conn, settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::lock;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        conn
    }

    #[test]
    fn defaults_are_the_documented_ones() {
        let settings = CloudSettings::default();
        assert_eq!(settings.drive_client_id, DEFAULT_DRIVE_CLIENT_ID);
        assert_eq!(settings.drive_client_secret, DEFAULT_DRIVE_CLIENT_SECRET);
        assert_eq!(settings.scan_interval_seconds, 60);
        assert_eq!(settings.archive_cache_dir, "");
        assert_eq!(settings.archive_cache_max_gb, 20);
        assert_eq!(settings.archive_cache_expiry_days, 7);
        assert!(settings.resume_prompt);
        assert_eq!(settings.preferred_audio_language, "");
        assert_eq!(settings.preferred_subtitle_language, "");
        assert_eq!(settings.tmdb_api_key, "");
    }

    #[test]
    fn an_empty_store_reads_as_defaults() {
        let conn = test_conn();
        assert_eq!(read(&conn).unwrap(), CloudSettings::default());
    }

    #[test]
    fn settings_round_trip_through_the_secret_store() {
        let conn = test_conn();
        let settings = CloudSettings {
            drive_client_id: "client.apps.googleusercontent.com".into(),
            scan_interval_seconds: 120,
            resume_prompt: false,
            tmdb_api_key: "tmdb-key".into(),
            ..CloudSettings::default()
        };
        assert_eq!(write(&conn, settings.clone()).unwrap(), settings);
        assert_eq!(read(&conn).unwrap(), settings);
    }

    #[test]
    fn stored_numbers_are_clamped() {
        let conn = test_conn();
        let stored = serde_json::json!({
            "scanIntervalSeconds": 0,
            "archiveCacheMaxGb": 0,
            "archiveCacheExpiryDays": 10_000,
        });
        db::write_secret_kv(&conn, SETTINGS_KEY, &stored).unwrap();
        let settings = read(&conn).unwrap();
        assert_eq!(settings.scan_interval_seconds, 10);
        assert_eq!(settings.archive_cache_max_gb, 1);
        assert_eq!(settings.archive_cache_expiry_days, 365);

        let stored = serde_json::json!({
            "scanIntervalSeconds": 99_999,
            "archiveCacheMaxGb": 99_999,
            "archiveCacheExpiryDays": 0,
        });
        db::write_secret_kv(&conn, SETTINGS_KEY, &stored).unwrap();
        let settings = read(&conn).unwrap();
        assert_eq!(settings.scan_interval_seconds, 3600);
        assert_eq!(settings.archive_cache_max_gb, 1024);
        assert_eq!(settings.archive_cache_expiry_days, 1);
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_defaulted() {
        let conn = test_conn();
        let stored = serde_json::json!({ "scanIntervalSeconds": 90, "fromTheFuture": true });
        db::write_secret_kv(&conn, SETTINGS_KEY, &stored).unwrap();
        let settings = read(&conn).unwrap();
        assert_eq!(settings.scan_interval_seconds, 90);
        assert_eq!(settings.archive_cache_max_gb, 20);
        assert!(settings.resume_prompt);
    }

    #[test]
    fn an_empty_stored_client_id_gets_the_built_in_default() {
        let conn = test_conn();
        let stored = serde_json::json!({ "driveClientId": "  " });
        db::write_secret_kv(&conn, SETTINGS_KEY, &stored).unwrap();
        let settings = read(&conn).unwrap();
        assert_eq!(settings.drive_client_id, DEFAULT_DRIVE_CLIENT_ID);
    }

    #[test]
    fn the_shared_lock_recovers_from_poisoning() {
        let mutex = std::sync::Mutex::new(1);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = mutex.lock().unwrap();
            panic!("poison it");
        }));
        assert_eq!(*lock(&mutex), 1);
    }
}
