//! Drive session: token storage, single-flight refresh and the Drive API reads.

use super::{
    CloudDriveAccount, CloudDriveStatus, DRIVE_API, REVOKE_URL, TOKEN_KEY, TOKEN_URL, USERINFO_URL,
    oauth, settings,
};
use crate::AppState;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::State;

/// Refresh ten minutes before Google's one-hour access token dies.
const REFRESH_EARLY_SECS: i64 = 600;
const REFRESH_WAIT: Duration = Duration::from_millis(100);
/// 100 ticks is ten seconds of waiting on the one in-flight refresh.
const REFRESH_WAIT_TICKS: u32 = 100;

const NOT_CONNECTED: &str = "Connect Google Drive first.";
const RECONNECT: &str = "Google Drive access expired. Reconnect Drive in Cloud settings.";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DriveToken {
    pub access_token: String,
    pub refresh_token: String,
    /// Epoch seconds.
    pub expires_at: i64,
    pub email: Option<String>,
}

pub(crate) fn now_secs() -> i64 {
    crate::db::now() / 1000
}

pub(crate) fn needs_refresh(expires_at: i64, now: i64) -> bool {
    expires_at - now <= REFRESH_EARLY_SECS
}

pub(crate) fn expiry_from(now: i64, expires_in: i64) -> i64 {
    now + expires_in.max(60)
}

pub(crate) fn status_of(token: Option<&DriveToken>) -> CloudDriveStatus {
    match token {
        Some(token) if !token.access_token.is_empty() || !token.refresh_token.is_empty() => {
            CloudDriveStatus {
                connected: true,
                email: token.email.clone().filter(|email| !email.is_empty()),
            }
        }
        _ => CloudDriveStatus {
            connected: false,
            email: None,
        },
    }
}

// ---------------------------------------------------------------------------
// Persistence
// ---------------------------------------------------------------------------

pub(crate) fn read_token(conn: &Connection) -> Result<Option<DriveToken>, String> {
    let Some(value) =
        crate::db::read_secret_kv(conn, TOKEN_KEY).map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    serde_json::from_value(value)
        .map(Some)
        .map_err(|error| format!("the stored Drive session could not be read: {error}"))
}

pub(crate) fn write_token(conn: &Connection, token: &DriveToken) -> Result<(), String> {
    let value = serde_json::to_value(token).map_err(|error| error.to_string())?;
    crate::db::write_secret_kv(conn, TOKEN_KEY, &value).map_err(|error| error.to_string())
}

pub(crate) fn remove_token(conn: &Connection) -> Result<(), String> {
    crate::db::delete_secret_kv(conn, TOKEN_KEY).map_err(|error| error.to_string())
}

pub(crate) fn load_token(state: &AppState) -> Result<Option<DriveToken>, String> {
    let conn = state.db.conn();
    read_token(&conn)
}

/// Keeps the old refresh token and email when Google does not resend them.
pub(crate) fn store_session(
    state: &AppState,
    tokens: &oauth::TokenResponse,
    email: Option<String>,
) -> Result<CloudDriveStatus, String> {
    let conn = state.db.conn();
    let previous = read_token(&conn)?;
    let refresh_token = tokens
        .refresh_token
        .clone()
        .filter(|refresh| !refresh.is_empty())
        .or_else(|| {
            previous
                .as_ref()
                .map(|token| token.refresh_token.clone())
                .filter(|refresh| !refresh.is_empty())
        })
        .unwrap_or_default();
    let token = DriveToken {
        access_token: tokens.access_token.clone(),
        refresh_token,
        expires_at: expiry_from(now_secs(), tokens.expires_in),
        email: email.or_else(|| previous.and_then(|token| token.email)),
    };
    write_token(&conn, &token)?;
    Ok(status_of(Some(&token)))
}

// ---------------------------------------------------------------------------
// Refresh
// ---------------------------------------------------------------------------

/// Clears the session on `invalid_grant`; a transient error keeps it.
pub(crate) fn handle_refresh_failure(conn: &Connection, status: u16, body: &str) -> String {
    if body.contains("invalid_grant") {
        let _ = remove_token(conn);
        return RECONNECT.to_string();
    }
    format!(
        "Google Drive token refresh failed ({status}): {}",
        oauth::google_detail(body)
    )
}

struct Flight<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for Flight<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(crate) async fn ensure_access_token(state: &AppState) -> Result<String, String> {
    let Some(token) = load_token(state)? else {
        return Err(NOT_CONNECTED.into());
    };
    if !token.access_token.is_empty() && !needs_refresh(token.expires_at, now_secs()) {
        return Ok(token.access_token);
    }

    let mut waited = 0u32;
    while state
        .cloud
        .refreshing
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        if waited >= REFRESH_WAIT_TICKS {
            return Err("Google Drive is still refreshing its token. Try again.".into());
        }
        tokio::time::sleep(REFRESH_WAIT).await;
        waited += 1;
        if let Some(token) = load_token(state)?
            && !token.access_token.is_empty()
            && !needs_refresh(token.expires_at, now_secs())
        {
            return Ok(token.access_token);
        }
    }
    let _flight = Flight(&state.cloud.refreshing);
    refresh(state).await
}

async fn refresh(state: &AppState) -> Result<String, String> {
    let now = now_secs();
    let (client_id, token) = {
        let conn = state.db.conn();
        let Some(token) = read_token(&conn)? else {
            return Err(NOT_CONNECTED.into());
        };
        if !token.access_token.is_empty() && !needs_refresh(token.expires_at, now) {
            return Ok(token.access_token);
        }
        (
            settings::read(&conn)?.drive_client_id.trim().to_string(),
            token,
        )
    };
    if token.refresh_token.is_empty() {
        return Err(RECONNECT.into());
    }
    if client_id.is_empty() {
        return Err("Google Drive needs its OAuth client id in Cloud settings.".into());
    }

    let response = state
        .http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id.as_str()),
            ("refresh_token", token.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|error| format!("Google Drive token refresh failed: {error}"))?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        let conn = state.db.conn();
        return Err(handle_refresh_failure(&conn, status, &body));
    }
    let tokens: oauth::TokenResponse = serde_json::from_str(&body)
        .map_err(|_| "Google returned an unreadable token response.".to_string())?;
    if tokens.access_token.is_empty() {
        return Err("Google returned no access token. Try again.".into());
    }

    let mut updated = token;
    if let Some(rotated) = tokens.refresh_token.filter(|refresh| !refresh.is_empty()) {
        updated.refresh_token = rotated;
    }
    updated.access_token = tokens.access_token;
    updated.expires_at = expiry_from(now, tokens.expires_in);
    let access = updated.access_token.clone();
    let conn = state.db.conn();
    write_token(&conn, &updated)?;
    Ok(access)
}

// ---------------------------------------------------------------------------
// Drive API
// ---------------------------------------------------------------------------

async fn get_json(http: &reqwest::Client, url: &str, token: &str) -> Result<Value, String> {
    crate::note_request(url);
    let response = http
        .get(url)
        .header("authorization", format!("Bearer {token}"))
        .header("accept", "application/json")
        .send()
        .await
        .map_err(|error| format!("Google Drive request failed: {error}"))?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(format!(
            "Google Drive answered {status}: {}",
            oauth::google_detail(&body)
        ));
    }
    serde_json::from_str(&body)
        .map_err(|_| "Google Drive returned an unreadable response.".to_string())
}

pub(crate) fn email_from_userinfo(value: &Value) -> Option<String> {
    value
        .get("email")
        .and_then(Value::as_str)
        .filter(|email| !email.is_empty())
        .map(str::to_string)
}

pub(crate) async fn fetch_email(http: &reqwest::Client, token: &str) -> Result<String, String> {
    let value = get_json(http, USERINFO_URL, token).await?;
    email_from_userinfo(&value)
        .ok_or_else(|| "Google did not report an email for this account.".to_string())
}

fn quota_number(value: &Value, pointer: &str) -> u64 {
    value
        .pointer(pointer)
        .and_then(|number| {
            number
                .as_str()
                .and_then(|text| text.parse().ok())
                .or_else(|| number.as_u64())
        })
        .unwrap_or(0)
}

pub(crate) fn account_from_json(value: &Value) -> CloudDriveAccount {
    CloudDriveAccount {
        email: value
            .pointer("/user/emailAddress")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        storage_used: quota_number(value, "/storageQuota/usage"),
        storage_total: quota_number(value, "/storageQuota/limit"),
    }
}

async fn fetch_account(http: &reqwest::Client, token: &str) -> Result<CloudDriveAccount, String> {
    let value = get_json(
        http,
        &format!("{DRIVE_API}/about?fields=user,storageQuota"),
        token,
    )
    .await?;
    let mut account = account_from_json(&value);
    if account.email.is_empty() {
        account.email = fetch_email(http, token).await.unwrap_or_default();
    }
    Ok(account)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_drive_status(state: State<'_, AppState>) -> Result<CloudDriveStatus, String> {
    Ok(status_of(load_token(&state)?.as_ref()))
}

#[tauri::command]
pub async fn cloud_drive_account(state: State<'_, AppState>) -> Result<CloudDriveAccount, String> {
    let token = ensure_access_token(&state).await?;
    fetch_account(&state.http, &token).await
}

#[tauri::command]
pub async fn cloud_drive_disconnect(
    state: State<'_, AppState>,
) -> Result<CloudDriveStatus, String> {
    if let Some(token) = load_token(&state)? {
        let revoke = if token.refresh_token.is_empty() {
            token.access_token
        } else {
            token.refresh_token
        };
        if !revoke.is_empty() {
            // Best effort: forgetting the token locally still disconnects.
            let _ = state
                .http
                .post(REVOKE_URL)
                .timeout(Duration::from_secs(5))
                .form(&[("token", revoke.as_str())])
                .send()
                .await;
        }
    }
    oauth::cancel_pending(&state);
    let conn = state.db.conn();
    remove_token(&conn)?;
    Ok(CloudDriveStatus {
        connected: false,
        email: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        conn
    }

    fn sample_token() -> DriveToken {
        DriveToken {
            access_token: "access".into(),
            refresh_token: "refresh".into(),
            expires_at: 1_000,
            email: Some("me@example.com".into()),
        }
    }

    #[test]
    fn token_json_round_trips_through_the_secret_store() {
        let conn = test_conn();
        assert!(read_token(&conn).unwrap().is_none());
        write_token(&conn, &sample_token()).unwrap();
        let stored = read_token(&conn).unwrap().unwrap();
        assert_eq!(stored, sample_token());
        assert_eq!(stored.email.as_deref(), Some("me@example.com"));
        remove_token(&conn).unwrap();
        assert!(read_token(&conn).unwrap().is_none());
    }

    #[test]
    fn expiry_refreshes_ten_minutes_early() {
        let now = 1_000_000;
        assert!(!needs_refresh(now + REFRESH_EARLY_SECS + 1, now));
        assert!(needs_refresh(now + REFRESH_EARLY_SECS, now));
        assert!(needs_refresh(now - 1, now));
        assert!(needs_refresh(0, now));
        assert_eq!(expiry_from(now, 3600), now + 3600);
        // A nonsense lifetime still yields a usable token.
        assert_eq!(expiry_from(now, 0), now + 60);
    }

    #[test]
    fn status_reports_connection_and_email() {
        let connected = status_of(Some(&sample_token()));
        assert!(connected.connected);
        assert_eq!(connected.email.as_deref(), Some("me@example.com"));
        assert!(!status_of(None).connected);
        let empty = DriveToken {
            email: Some("".into()),
            ..DriveToken::default()
        };
        assert_eq!(status_of(Some(&empty)).email, None);
    }

    #[test]
    fn invalid_grant_clears_the_session_and_asks_for_a_reconnect() {
        let conn = test_conn();
        write_token(&conn, &sample_token()).unwrap();
        let message = handle_refresh_failure(
            &conn,
            400,
            r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#,
        );
        assert!(message.contains("Reconnect"), "{message}");
        assert!(read_token(&conn).unwrap().is_none());
    }

    #[test]
    fn a_transient_refresh_error_keeps_the_session() {
        let conn = test_conn();
        write_token(&conn, &sample_token()).unwrap();
        let message = handle_refresh_failure(&conn, 503, "backend unavailable");
        assert!(!message.contains("Reconnect"), "{message}");
        assert_eq!(read_token(&conn).unwrap().unwrap(), sample_token());
    }

    #[test]
    fn account_json_reads_email_and_storage() {
        let value = serde_json::json!({
            "user": { "emailAddress": "me@example.com" },
            "storageQuota": { "usage": "123", "limit": "456" }
        });
        let account = account_from_json(&value);
        assert_eq!(account.email, "me@example.com");
        assert_eq!(account.storage_used, 123);
        assert_eq!(account.storage_total, 456);

        // Unlimited storage omits the limit; numeric JSON is accepted too.
        let value = serde_json::json!({ "storageQuota": { "usage": 7 } });
        let account = account_from_json(&value);
        assert_eq!(account.email, "");
        assert_eq!(account.storage_used, 7);
        assert_eq!(account.storage_total, 0);
    }

    #[test]
    fn userinfo_email_is_read_when_present() {
        assert_eq!(
            email_from_userinfo(&serde_json::json!({ "email": "me@example.com" })).as_deref(),
            Some("me@example.com")
        );
        assert_eq!(
            email_from_userinfo(&serde_json::json!({ "email": "" })),
            None
        );
        assert_eq!(email_from_userinfo(&serde_json::json!({})), None);
    }
}
