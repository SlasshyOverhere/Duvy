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

/// Trims and validates a broker base URL. Empty disables the broker (the
/// direct loopback PKCE flow runs instead); anything unusable also disables
/// it rather than silently pointing credentials at a default host. Only an
/// origin survives: no path, query, fragment or userinfo.
pub(crate) fn sanitize_auth_server_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return String::new();
    };
    let allowed = match parsed.scheme() {
        "https" => parsed.host_str().is_some(),
        "http" => matches!(
            parsed.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        ),
        _ => false,
    };
    let shape_ok = allowed
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.query().is_none()
        && parsed.fragment().is_none()
        && parsed.path().chars().all(|ch| ch == '/');
    if shape_ok {
        parsed.origin().ascii_serialization()
    } else {
        String::new()
    }
}

/// What a settings read returns in place of a stored secret; writing it back
/// keeps the stored value instead of replacing it with the mask.
pub(crate) const MASKED_SECRET: &str = "••••••••";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudSettings {
    /// Google "Desktop app" OAuth client id; built-in default, overridable.
    pub drive_client_id: String,
    pub drive_client_secret: String,
    /// Hosted auth-broker base URL; used when non-empty (the default).
    pub auth_server_url: String,
    pub archive_cache_dir: String,
    pub archive_cache_max_gb: i64,
    pub archive_cache_expiry_days: i64,
    pub resume_prompt: bool,
    /// Cloud-scoped TMDB key; Duvy's own key stays in Duvy's settings.
    pub tmdb_api_key: String,
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self {
            drive_client_id: DEFAULT_DRIVE_CLIENT_ID.to_string(),
            drive_client_secret: DEFAULT_DRIVE_CLIENT_SECRET.to_string(),
            auth_server_url: String::new(),
            archive_cache_dir: String::new(),
            archive_cache_max_gb: 20,
            archive_cache_expiry_days: 7,
            resume_prompt: true,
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
        self.auth_server_url = sanitize_auth_server_url(&self.auth_server_url);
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

/// The key enrichment should use: the user's own Cloud key when set, else
/// the built-in fallback baked into the app.
pub(crate) fn tmdb_key_for(state: &AppState) -> String {
    let user = load(state)
        .map(|settings| settings.tmdb_api_key.trim().to_string())
        .unwrap_or_default();
    if user.is_empty() {
        super::builtin_key::builtin_tmdb_key()
    } else {
        user
    }
}

#[tauri::command]
pub async fn cloud_settings_get(state: State<'_, AppState>) -> Result<CloudSettings, String> {
    let mut settings = load(&state)?;
    if !settings.drive_client_secret.is_empty() {
        settings.drive_client_secret = MASKED_SECRET.to_string();
    }
    if !settings.tmdb_api_key.is_empty() {
        settings.tmdb_api_key = MASKED_SECRET.to_string();
    }
    Ok(settings)
}

#[tauri::command]
pub async fn cloud_settings_set(
    settings: CloudSettings,
    state: State<'_, AppState>,
) -> Result<CloudSettings, String> {
    let conn = state.db.conn();
    // The mask is not a secret: writing it back keeps the stored value.
    let mut settings = settings;
    // Anything still wearing the mask (even edited) keeps the stored secret.
    if settings.drive_client_secret.trim().starts_with(MASKED_SECRET)
        || settings.tmdb_api_key.trim().starts_with(MASKED_SECRET)
    {
        let stored = read(&conn).unwrap_or_default();
        if settings.drive_client_secret.trim().starts_with(MASKED_SECRET) {
            settings.drive_client_secret = stored.drive_client_secret;
        }
        if settings.tmdb_api_key.trim().starts_with(MASKED_SECRET) {
            settings.tmdb_api_key = stored.tmdb_api_key;
        }
    }
    let mut saved = write(&conn, settings)?;
    // The response mirrors the get: secrets travel masked.
    if !saved.drive_client_secret.is_empty() {
        saved.drive_client_secret = MASKED_SECRET.to_string();
    }
    if !saved.tmdb_api_key.is_empty() {
        saved.tmdb_api_key = MASKED_SECRET.to_string();
    }
    Ok(saved)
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
        assert_eq!(settings.auth_server_url, "");
        assert_eq!(settings.archive_cache_dir, "");
        assert_eq!(settings.archive_cache_max_gb, 20);
        assert_eq!(settings.archive_cache_expiry_days, 7);
        assert!(settings.resume_prompt);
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
            "archiveCacheMaxGb": 0,
            "archiveCacheExpiryDays": 10_000,
        });
        db::write_secret_kv(&conn, SETTINGS_KEY, &stored).unwrap();
        let settings = read(&conn).unwrap();
        assert_eq!(settings.archive_cache_max_gb, 1);
        assert_eq!(settings.archive_cache_expiry_days, 365);

        let stored = serde_json::json!({
            "archiveCacheMaxGb": 99_999,
            "archiveCacheExpiryDays": 0,
        });
        db::write_secret_kv(&conn, SETTINGS_KEY, &stored).unwrap();
        let settings = read(&conn).unwrap();
        assert_eq!(settings.archive_cache_max_gb, 1024);
        assert_eq!(settings.archive_cache_expiry_days, 1);
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_defaulted() {
        let conn = test_conn();
        // A removed setting from an older build is just another unknown field.
        let stored = serde_json::json!({ "scanIntervalSeconds": 90, "fromTheFuture": true });
        db::write_secret_kv(&conn, SETTINGS_KEY, &stored).unwrap();
        let settings = read(&conn).unwrap();
        assert_eq!(settings.archive_cache_max_gb, 20);
        assert!(settings.resume_prompt);
    }

    #[test]
    fn auth_server_url_sanitizes_to_the_default_or_a_valid_base() {
        assert_eq!(sanitize_auth_server_url(""), "");
        assert_eq!(sanitize_auth_server_url("  "), "");
        assert_eq!(
            sanitize_auth_server_url(" https://broker.example.com/ "),
            "https://broker.example.com"
        );
        assert_eq!(
            sanitize_auth_server_url("https://broker.example.com///"),
            "https://broker.example.com"
        );
        assert_eq!(
            sanitize_auth_server_url("http://example.com"),
            ""
        );
        assert_eq!(
            sanitize_auth_server_url("http://192.168.1.10:3000"),
            ""
        );
        assert_eq!(
            sanitize_auth_server_url("ftp://broker.example.com"),
            ""
        );
        assert_eq!(
            sanitize_auth_server_url("not a url"),
            ""
        );
        assert_eq!(
            sanitize_auth_server_url("http://localhost:3000/"),
            "http://localhost:3000"
        );
        assert_eq!(
            sanitize_auth_server_url("http://127.0.0.1:8080"),
            "http://127.0.0.1:8080"
        );
    }

    #[test]
    fn stored_auth_server_url_is_sanitized_on_read() {
        let conn = test_conn();
        db::write_secret_kv(
            &conn,
            SETTINGS_KEY,
            &serde_json::json!({ "authServerUrl": "http://example.com/" }),
        )
        .unwrap();
        assert_eq!(
            read(&conn).unwrap().auth_server_url,
            ""
        );

        db::write_secret_kv(
            &conn,
            SETTINGS_KEY,
            &serde_json::json!({ "authServerUrl": "" }),
        )
        .unwrap();
        assert_eq!(
            read(&conn).unwrap().auth_server_url,
            ""
        );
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
