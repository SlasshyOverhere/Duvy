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
const REFRESH_WAIT_TICKS: u32 = 300;

pub(crate) const NOT_CONNECTED: &str = "Connect Google Drive first.";
pub(crate) const RECONNECT: &str =
    "Google Drive access expired. Reconnect Drive in Cloud settings.";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DriveToken {
    pub access_token: String,
    pub refresh_token: String,
    /// Epoch seconds.
    pub expires_at: i64,
    pub email: Option<String>,
    #[serde(default)]
    pub via_server: bool,
    #[serde(default)]
    pub server_url: String,
    /// OAuth client pair the token was issued to. Settings edits after
    /// connecting must not silently change what a refresh presents.
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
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

/// Whether this token refreshes through the hosted broker instead of Google.
pub(crate) fn refresh_via_server(token: &DriveToken) -> bool {
    token.via_server && !token.server_url.trim().is_empty()
}

static TOKEN_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Epoch-checked token write under the session lock: the check and the write
/// are one atomic step against disconnect/connect, so a session change
/// landing between them cannot resurrect the old token or clobber the new
/// account's session.
fn write_token_if_epoch(state: &AppState, token: &DriveToken, epoch: u64) -> Result<(), String> {
    let _guard = super::lock(&TOKEN_WRITE_LOCK);
    if state.cloud.session_epoch.load(Ordering::SeqCst) != epoch {
        return Err("The Drive session changed while refreshing. Try again.".into());
    }
    let conn = state.db.conn();
    write_token(&conn, token)
}

/// Keeps the old refresh token and email when Google does not resend them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn store_session(
    state: &AppState,
    tokens: &oauth::TokenResponse,
    email: Option<String>,
    via_server: bool,
    server_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    expected_epoch: Option<u64>,
) -> Result<CloudDriveStatus, String> {
    // Epoch check and token write under one lock (see write_token_if_epoch);
    // expected_epoch is the epoch captured when the flow started.
    let _guard = super::lock(&TOKEN_WRITE_LOCK);
    if let Some(epoch) = expected_epoch
        && state.cloud.session_epoch.load(Ordering::SeqCst) != epoch
    {
        return Err("This sign-in was superseded. Start it again.".into());
    }
    let conn = state.db.conn();
    let previous = read_token(&conn)?;
    // Inherit the previous refresh token/email only for the SAME account:
    // pairing a new access token with the old account's refresh token would
    // silently impersonate the previous user under the new email.
    let same_account = match (&email, &previous) {
        (Some(new), Some(prev)) => prev
            .email
            .as_deref()
            .is_some_and(|old| old.eq_ignore_ascii_case(new)),
        _ => previous.is_none(),
    };
    let refresh_token = tokens
        .refresh_token
        .clone()
        .filter(|refresh| !refresh.is_empty())
        .or_else(|| {
            if same_account {
                previous
                    .as_ref()
                    .map(|token| token.refresh_token.clone())
                    .filter(|refresh| !refresh.is_empty())
            } else {
                None
            }
        })
        .unwrap_or_default();
    let cleaned_url = server_url.trim().trim_end_matches('/');
    let via_server = via_server && !cleaned_url.is_empty();
    let settings = settings::read(&conn).unwrap_or_default();
    let token = DriveToken {
        access_token: tokens.access_token.clone(),
        refresh_token,
        expires_at: expiry_from(now_secs(), tokens.expires_in),
        email: if same_account {
            email.or_else(|| previous.and_then(|token| token.email))
        } else {
            email
        },
        via_server,
        server_url: if via_server {
            cleaned_url.to_string()
        } else {
            String::new()
        },
        client_id: client_id.trim().to_string(),
        // The pair the flow actually used, captured at flow start: a settings
        // edit during sign-in must not store a mismatched secret.
        client_secret: client_secret
            .map(|secret| secret.trim().to_string())
            .unwrap_or_else(|| settings.drive_client_secret.trim().to_string()),
    };
    write_token(&conn, &token)?;
    Ok(status_of(Some(&token)))
}

// ---------------------------------------------------------------------------
// Refresh
// ---------------------------------------------------------------------------

/// Clears the session on `invalid_grant`; a transient error keeps it.
pub(crate) fn handle_refresh_failure(conn: &Connection, status: u16, body: &str) -> String {
    // Only a real invalid_grant verdict (parsed error field on a 4xx) kills
    // the session; a 5xx body merely mentioning the string must not.
    let invalid_grant = (400..500).contains(&status)
        && serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|value| {
                value.get("error").and_then(serde_json::Value::as_str).map(str::to_string)
            })
            .as_deref()
            == Some("invalid_grant");
    if invalid_grant {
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
    // A refresh that just failed is shared for a short cooldown: every
    // waiter retrying the token endpoint in turn is a self-inflicted storm.
    {
        let slot = super::lock(&state.cloud.refresh_error);
        if let Some((at, message)) = slot.as_ref()
            && at.elapsed() < std::time::Duration::from_secs(10)
        {
            return Err(message.clone());
        }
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
    // Re-check the shared failure under the flight: waiters queued behind a
    // failed leader must share its cooldown instead of each becoming the
    // next leader and re-hitting the token endpoint in turn.
    {
        let slot = super::lock(&state.cloud.refresh_error);
        if let Some((at, message)) = slot.as_ref()
            && at.elapsed() < std::time::Duration::from_secs(10)
        {
            return Err(message.clone());
        }
    }
    let epoch = state.cloud.session_epoch.load(Ordering::SeqCst);
    let result = refresh(state, epoch).await;
    let mut slot = super::lock(&state.cloud.refresh_error);
    match &result {
        Err(message) => *slot = Some((std::time::Instant::now(), message.clone())),
        Ok(_) => *slot = None,
    }
    result
}

async fn refresh_via_broker(
    state: &AppState,
    token: DriveToken,
    now: i64,
    epoch: u64,
) -> Result<String, String> {
    if token.refresh_token.is_empty() {
        return Err(RECONNECT.into());
    }
    let url = oauth::broker_refresh_url(&token.server_url);
    let response = state
        .http
        .post(&url)
        .json(&serde_json::json!({ "refresh_token": token.refresh_token }))
        .send()
        .await
        .map_err(|error| {
            format!(
                "Google Drive token refresh failed: {}",
                crate::redact::text(&error.to_string())
            )
        })?;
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
    write_token_if_epoch(state, &updated, epoch)?;
    Ok(access)
}

async fn refresh(state: &AppState, epoch: u64) -> Result<String, String> {
    let now = now_secs();
    let (client_id, client_secret, token) = {
        let conn = state.db.conn();
        let Some(token) = read_token(&conn)? else {
            return Err(NOT_CONNECTED.into());
        };
        if !token.access_token.is_empty() && !needs_refresh(token.expires_at, now) {
            return Ok(token.access_token);
        }
        // Refresh with the client pair the token was issued to; settings
        // edits afterwards must not change what a refresh presents.
        if !token.client_id.is_empty() {
            (
                token.client_id.clone(),
                token.client_secret.clone(),
                token,
            )
        } else {
            let loaded = settings::read(&conn)?;
            (
                loaded.drive_client_id.trim().to_string(),
                loaded.drive_client_secret.trim().to_string(),
                token,
            )
        }
    };
    if token.refresh_token.is_empty() {
        return Err(RECONNECT.into());
    }
    if refresh_via_server(&token) {
        return refresh_via_broker(state, token, now, epoch).await;
    }
    if client_id.is_empty() {
        return Err("Google Drive needs its OAuth client id in Cloud settings.".into());
    }

    let mut form: Vec<(&str, &str)> = vec![
        ("client_id", client_id.as_str()),
        ("refresh_token", token.refresh_token.as_str()),
        ("grant_type", "refresh_token"),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret.as_str()));
    }
    let response = crate::credential_client().post(TOKEN_URL).form(&form).send().await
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
    write_token_if_epoch(state, &updated, epoch)?;
    Ok(access)
}

// ---------------------------------------------------------------------------
// Drive API
// ---------------------------------------------------------------------------

async fn get_json(http: &reqwest::Client, url: &str, token: &str) -> Result<Value, String> {
    get_json_status(http, url, token)
        .await
        .map_err(|(_, message)| message)
}

/// The status is kept for callers that must tell an expired change token from
/// an ordinary outage.
async fn get_json_status(
    http: &reqwest::Client,
    url: &str,
    token: &str,
) -> Result<Value, (u16, String)> {
    // Bounded retries on rate limiting, honoring Retry-After within a cap.
    let mut attempt = 0u32;
    loop {
        let response = http
            .get(url)
            .header("authorization", format!("Bearer {token}"))
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|error| (0, format!("Google Drive request failed: {error}")))?;
        let status = response.status().as_u16();
        if status == 429 && attempt < 2 {
            let wait = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|text| text.trim().parse::<u64>().ok())
                .unwrap_or(1u64 << attempt)
                .min(30);
            attempt += 1;
            tokio::time::sleep(std::time::Duration::from_secs(wait.max(1))).await;
            continue;
        }
        let body = crate::read_capped_text(response, 16 * 1024 * 1024)
            .await
            .unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err((
                status,
                format!(
                    "Google Drive answered {status}: {}",
                    oauth::google_detail(&body)
                ),
            ));
        }
        return serde_json::from_str(&body)
            .map_err(|_| (status, "Google Drive returned an unreadable response.".to_string()));
    }
}

/// Authenticated Drive GET with one forced refresh on 401: a revoked token
/// or a skewed clock must not fail every call until local expiry passes.
async fn get_json_authed(
    state: &AppState,
    url: &str,
) -> Result<Value, (u16, String)> {
    let token = ensure_access_token(state)
        .await
        .map_err(|message| (0, message))?;
    match get_json_status(&state.http, url, &token).await {
        Err((401, _)) => {
            {
                // Only zero the expiry of the very token that just 401'd; a
                // concurrent refresh may already have stored a fresh one.
                let _guard = super::lock(&TOKEN_WRITE_LOCK);
                let conn = state.db.conn();
                if let Ok(Some(mut stored)) = read_token(&conn)
                    && stored.access_token == token
                {
                    stored.expires_at = 0;
                    let _ = write_token(&conn, &stored);
                }
            }
            let token = ensure_access_token(state)
                .await
                .map_err(|message| (401, message))?;
            get_json_status(&state.http, url, &token).await
        }
        other => other,
    }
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
// Drive files, listings and the change feed
// ---------------------------------------------------------------------------

pub(crate) const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// The file fields every listing asks for: nothing else is ever needed.
const FILE_FIELDS: &str = "id,name,mimeType,size,md5Checksum,modifiedTime,parents,trashed";
const MAX_PAGES: usize = 200;
const MAX_CHANGE_PAGES: usize = 50;
/// The change token is opaque; only its length can be checked.
const MAX_TOKEN_LEN: usize = 4096;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size: Option<u64>,
    pub md5: Option<String>,
    pub modified_time: Option<String>,
    pub parents: Vec<String>,
    pub trashed: bool,
}

impl DriveFile {
    /// Drive sends numbers as strings and omits empty fields, so this reads the
    /// JSON by hand instead of deriving Deserialize.
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())?
            .to_string();
        Some(Self {
            id,
            name: value
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Untitled")
                .to_string(),
            mime_type: value
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            size: drive_size(value.get("size")),
            md5: value
                .get("md5Checksum")
                .and_then(Value::as_str)
                .filter(|md5| !md5.is_empty())
                .map(str::to_string),
            modified_time: value
                .get("modifiedTime")
                .and_then(Value::as_str)
                .map(str::to_string),
            parents: value
                .get("parents")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            trashed: value
                .get("trashed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    pub(crate) fn is_folder(&self) -> bool {
        self.mime_type == FOLDER_MIME
    }
}

fn drive_size(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::String(text) => text.parse().ok(),
        Value::Number(number) => number.as_u64(),
        _ => None,
    }
}

/// One `files.list` page: the files and the token for the next one.
pub(crate) fn files_from_json(value: &Value) -> (Vec<DriveFile>, Option<String>) {
    let files = value
        .get("files")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(DriveFile::from_json).collect())
        .unwrap_or_default();
    let next = value
        .get("nextPageToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    (files, next)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DriveChange {
    pub file_id: String,
    pub removed: bool,
    pub file: Option<DriveFile>,
}

/// One `changes.list` page: changes, the next page token and the token to keep
/// once the last page has been read.
pub(crate) fn changes_from_json(
    value: &Value,
) -> (Vec<DriveChange>, Option<String>, Option<String>) {
    let changes = value
        .get("changes")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|change| {
                    let removed = change
                        .get("removed")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let file = change.get("file").and_then(DriveFile::from_json);
                    let file_id = change
                        .get("fileId")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| file.as_ref().map(|file| file.id.clone()))?;
                    Some(DriveChange {
                        file_id,
                        removed,
                        file,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let next = value
        .get("nextPageToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    let new_start = value
        .get("newStartPageToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    (changes, next, new_start)
}

/// Drive ids are short URL-safe tokens; checking them keeps every id out of a
/// request path where `..` or `?` could move the request somewhere else.
pub(crate) fn valid_drive_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn drive_url(path: &str) -> Result<url::Url, String> {
    url::Url::parse(&format!("{DRIVE_API}{path}"))
        .map_err(|error| format!("the Drive URL could not be built: {error}"))
}

/// Accepts a Drive folder URL (`.../folders/<id>`, `...?id=<id>`) or a bare id.
pub(crate) fn folder_id_from_input(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Paste a Google Drive folder link or id.".into());
    }
    if !input.contains("://") {
        return if valid_drive_id(input) {
            Ok(input.to_string())
        } else {
            Err("That is not a Google Drive folder id.".into())
        };
    }
    let url = url::Url::parse(input)
        .map_err(|_| "That is not a Google Drive folder link.".to_string())?;
    if url.host_str() != Some("drive.google.com") {
        return Err("That link is not a Google Drive folder link.".into());
    }
    let segments: Vec<&str> = url
        .path_segments()
        .map(|segments| segments.filter(|part| !part.is_empty()).collect())
        .unwrap_or_default();
    if let Some(index) = segments.iter().position(|part| *part == "folders")
        && let Some(id) = segments.get(index + 1)
        && valid_drive_id(id)
    {
        return Ok((*id).to_string());
    }
    for (key, value) in url.query_pairs() {
        if key == "id" && valid_drive_id(&value) {
            return Ok(value.into_owned());
        }
    }
    Err("That link does not point at a Drive folder.".into())
}

/// Every file and folder under one Drive folder, one page at a time.
pub(crate) async fn list_folder(
    state: &AppState,
    folder_id: &str,
) -> Result<Vec<DriveFile>, String> {
    if !valid_drive_id(folder_id) {
        return Err("That is not a Google Drive folder id.".into());
    }
    let mut files = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut url = drive_url("/files")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", &format!("'{folder_id}' in parents and trashed = false"));
            pairs.append_pair("fields", &format!("nextPageToken,files({FILE_FIELDS})"));
            pairs.append_pair("pageSize", "1000");
            pairs.append_pair("supportsAllDrives", "true");
            pairs.append_pair("includeItemsFromAllDrives", "true");
            if let Some(page) = &page {
                pairs.append_pair("pageToken", page);
            }
        }
        let value = get_json_authed(state, url.as_str()).await.map_err(|(_, message)| message)?;
        let (mut page_files, next) = files_from_json(&value);
        files.append(&mut page_files);
        match next {
            Some(next) => page = Some(next),
            None => return Ok(files),
        }
    }
    Err("Google Drive returned too many pages for one folder.".into())
}

/// Every folder in the account, for the folder picker. One query across all
/// drives, paged and sorted by name; bounded by MAX_PAGES like list_folder.
pub(crate) async fn list_all_folders(state: &AppState) -> Result<Vec<DriveFile>, String> {
    let mut folders = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut url = drive_url("/files")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair(
                "q",
                &format!("mimeType = '{FOLDER_MIME}' and trashed = false"),
            );
            pairs.append_pair("fields", &format!("nextPageToken,files({FILE_FIELDS})"));
            pairs.append_pair("pageSize", "1000");
            pairs.append_pair("orderBy", "name");
            pairs.append_pair("supportsAllDrives", "true");
            pairs.append_pair("includeItemsFromAllDrives", "true");
            if let Some(page) = &page {
                pairs.append_pair("pageToken", page);
            }
        }
        let value = get_json_authed(state, url.as_str()).await.map_err(|(_, message)| message)?;
        let (mut page_files, next) = files_from_json(&value);
        folders.append(&mut page_files);
        match next {
            Some(next) => page = Some(next),
            None => return Ok(folders),
        }
    }
    Err("Google Drive returned too many folder pages.".into())
}

pub(crate) async fn file_meta(state: &AppState, file_id: &str) -> Result<DriveFile, String> {
    if !valid_drive_id(file_id) {
        return Err("That is not a Google Drive file id.".into());
    }
    let mut url = drive_url(&format!("/files/{file_id}"))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("fields", FILE_FIELDS);
        pairs.append_pair("supportsAllDrives", "true");
    }
    let value = get_json_authed(state, url.as_str()).await.map_err(|(_, message)| message)?;
    DriveFile::from_json(&value)
        .ok_or_else(|| "Google Drive returned an unreadable file.".to_string())
}

fn file_delete_url(file_id: &str) -> Result<url::Url, String> {
    if !valid_drive_id(file_id) {
        return Err("That is not a Google Drive file id.".into());
    }
    let mut url = drive_url(&format!("/files/{file_id}"))?;
    url.query_pairs_mut()
        .append_pair("supportsAllDrives", "true");
    Ok(url)
}

fn delete_succeeded(status: u16) -> bool {
    matches!(status, 200 | 204)
}

fn delete_error(status: u16, body: &str) -> String {
    if status == 404 {
        format!(
            "Google Drive file not found (404): {}",
            oauth::google_detail(body)
        )
    } else {
        format!(
            "Google Drive answered {status}: {}",
            oauth::google_detail(body)
        )
    }
}

pub(crate) fn is_not_found_error(message: &str) -> bool {
    message.starts_with("Google Drive file not found")
}

/// Permanently deletes one Drive file by id.
pub(crate) async fn delete_file(state: &AppState, file_id: &str) -> Result<(), String> {
    let url = file_delete_url(file_id)?;
    let token = ensure_access_token(state).await?;
    let response = state
        .http
        .delete(url.as_str())
        .header("authorization", format!("Bearer {token}"))
        .send()
        .await
        .map_err(|error| {
            format!(
                "Google Drive request failed: {}",
                crate::redact::text(&error.without_url().to_string())
            )
        })?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    if delete_succeeded(status) {
        Ok(())
    } else {
        Err(delete_error(status, &body))
    }
}

/// A ranged read of a Drive file. P2's archive reader is the first caller; the
/// Drive host is fixed, so no redirect can leave it for a private address.
#[allow(dead_code)]
pub(crate) async fn get_range_response(
    state: &AppState,
    file_id: &str,
    start: u64,
    end: u64,
) -> Result<reqwest::Response, String> {
    if !valid_drive_id(file_id) {
        return Err("That is not a Google Drive file id.".into());
    }
    if end < start {
        return Err("The byte range ends before it starts.".into());
    }
    let token = ensure_access_token(state).await?;
    let mut url = drive_url(&format!("/files/{file_id}"))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("alt", "media");
        pairs.append_pair("supportsAllDrives", "true");
    }
    let response = state
        .http
        .get(url.as_str())
        .header("authorization", format!("Bearer {token}"))
        .header("range", format!("bytes={start}-{end}"))
        .send()
        .await
        .map_err(|error| {
            format!(
                "Google Drive request failed: {}",
                crate::redact::text(&error.without_url().to_string())
            )
        })?;
    let status = response.status().as_u16();
    if !matches!(status, 200 | 206) {
        return Err(format!(
            "Google Drive answered {status} for that byte range."
        ));
    }
    Ok(response)
}

/// Reads one byte range into memory. The archive analyzer is the first caller;
/// ranges are always small (tail, central directory, local header).
pub(crate) async fn range_bytes(
    state: &AppState,
    file_id: &str,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, String> {
    let response = get_range_response(state, file_id, start, end).await?;
    let status = response.status().as_u16();
    let wanted = (end - start + 1) as usize;
    // A 200 answer carries the whole file from byte 0; cap the read at the
    // end of the wanted window and slice, instead of trusting offsets.
    let cap = if status == 206 {
        wanted
    } else {
        (end as usize).saturating_add(1)
    };
    let bytes = crate::read_capped(response, cap).await.map_err(|error| {
        format!("Google Drive sent an unreadable byte range: {error}")
    })?;
    if status == 206 {
        if bytes.len() != wanted {
            return Err("Google Drive sent a truncated byte range.".into());
        }
        Ok(bytes)
    } else {
        let start = start as usize;
        if bytes.len() < end as usize + 1 {
            return Err("Google Drive sent a truncated byte range.".into());
        }
        Ok(bytes[start..start + wanted].to_vec())
    }
}

pub(crate) async fn start_page_token(state: &AppState) -> Result<String, String> {
    let mut url = drive_url("/changes/startPageToken")?;
    url.query_pairs_mut().append_pair("supportsAllDrives", "true");
    let value = get_json_authed(state, url.as_str()).await.map_err(|(_, message)| message)?;
    value
        .get("startPageToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "Google Drive did not return a change token.".to_string())
}

/// The sentinel `changes` returns when Drive no longer knows the page token.
pub(crate) const CHANGES_TOKEN_EXPIRED: &str = "The Drive change token has expired.";

/// Applies nothing: the caller decides what each change means. Returns the
/// token to persist, which is the new start token once the feed is caught up.
pub(crate) async fn changes(
    state: &AppState,
    page_token: &str,
) -> Result<(Vec<DriveChange>, Option<String>), String> {
    if page_token.is_empty() || page_token.len() > MAX_TOKEN_LEN {
        return Err("That Drive change token is not valid.".into());
    }
    let mut all = Vec::new();
    let mut page = page_token.to_string();
    for _ in 0..MAX_CHANGE_PAGES {
        let mut url = drive_url("/changes")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("pageToken", &page);
            pairs.append_pair("pageSize", "1000");
            pairs.append_pair("includeRemoved", "true");
            pairs.append_pair("spaces", "drive");
            pairs.append_pair("supportsAllDrives", "true");
            pairs.append_pair("includeItemsFromAllDrives", "true");
            pairs.append_pair(
                "fields",
                &format!("nextPageToken,newStartPageToken,changes(fileId,removed,file({FILE_FIELDS}))"),
            );
        }
        let value = match get_json_authed(state, url.as_str()).await {
            Ok(value) => value,
            Err((status, message)) => {
                let expired = status == 410
                    || (status == 400 && message.to_ascii_lowercase().contains("page token"));
                return if expired {
                    Err(CHANGES_TOKEN_EXPIRED.to_string())
                } else {
                    Err(message)
                };
            }
        };
        let (mut changes, next, new_start) = changes_from_json(&value);
        all.append(&mut changes);
        if let Some(new_start) = new_start {
            return Ok((all, Some(new_start)));
        }
        match next {
            Some(next) => page = next,
            // No more pages and no start token: the last page token is the
            // resume point.
            None => return Ok((all, Some(page))),
        }
    }
    Ok((all, Some(page)))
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
    // Snapshot the token to revoke, then invalidate locally FIRST: a sign-in
    // completing during the revoke round-trip must not be cancelled by this
    // disconnect or have its fresh token deleted underneath it.
    let revoke = load_token(&state)?.map(|token| {
        if token.refresh_token.is_empty() {
            token.access_token
        } else {
            token.refresh_token
        }
    });
    state
        .cloud
        .session_epoch
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    oauth::cancel_pending(&state);
    {
        let _guard = super::lock(&TOKEN_WRITE_LOCK);
        let conn = state.db.conn();
        remove_token(&conn)?;
        let _ = super::library::kv_delete(&conn, super::scan::CHANGES_TOKEN_KEY);
        let _ = super::library::kv_delete_prefix(&conn, "repair:");
        let _ = super::library::kv_delete_prefix(&conn, "repair-archive:");
    }
    if let Some(revoke) = revoke.filter(|token| !token.is_empty()) {
        // Best effort: forgetting the token locally already disconnected.
        let _ = state
            .http
            .post(REVOKE_URL)
            .timeout(Duration::from_secs(5))
            .form(&[("token", revoke.as_str())])
            .send()
            .await;
    }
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
            via_server: false,
            server_url: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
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
    fn legacy_token_json_defaults_to_direct_refresh() {
        let token: DriveToken = serde_json::from_str(
            r#"{"access_token":"a","refresh_token":"r","expires_at":1000,"email":"me@example.com"}"#,
        )
        .unwrap();
        assert!(!token.via_server);
        assert_eq!(token.server_url, "");
        assert!(!refresh_via_server(&token));
    }

    #[test]
    fn broker_token_round_trips_via_server_fields() {
        let token = DriveToken {
            via_server: true,
            server_url: "https://broker.example.com".into(),
            ..sample_token()
        };
        let json = serde_json::to_string(&token).unwrap();
        let parsed: DriveToken = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, token);
        assert!(refresh_via_server(&parsed));

        let no_url = DriveToken {
            via_server: true,
            server_url: String::new(),
            ..sample_token()
        };
        assert!(!refresh_via_server(&no_url));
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

    #[test]
    fn a_files_page_reads_string_sizes_and_the_next_token() {
        let page = serde_json::json!({
            "nextPageToken": "next-1",
            "files": [
                {
                    "id": "file-1",
                    "name": "Movie.2020.mkv",
                    "mimeType": "video/x-matroska",
                    "size": "1234",
                    "md5Checksum": "abc",
                    "modifiedTime": "2026-01-02T03:04:05Z",
                    "parents": ["folder-1"],
                    "trashed": false
                },
                { "id": "folder-2", "name": "Season 1", "mimeType": FOLDER_MIME },
                { "name": "no id" }
            ]
        });
        let (files, next) = files_from_json(&page);
        assert_eq!(next.as_deref(), Some("next-1"));
        assert_eq!(files.len(), 2, "an entry without an id is dropped");
        assert_eq!(files[0].size, Some(1234));
        assert_eq!(files[0].md5.as_deref(), Some("abc"));
        assert_eq!(files[0].parents, vec!["folder-1".to_string()]);
        assert!(files[0].modified_time.is_some());
        assert!(!files[0].trashed);
        assert!(files[1].is_folder());
        assert_eq!(files[1].size, None);

        let (files, next) = files_from_json(&serde_json::json!({ "files": [] }));
        assert!(files.is_empty());
        assert_eq!(next, None);
    }

    #[test]
    fn a_changes_page_reads_removals_and_tokens() {
        let page = serde_json::json!({
            "newStartPageToken": "start-2",
            "changes": [
                {
                    "fileId": "c1",
                    "removed": false,
                    "file": { "id": "c1", "name": "Ep.mkv", "mimeType": "video/mp4", "parents": ["p"] }
                },
                { "fileId": "c2", "removed": true },
                {
                    "file": { "id": "c3", "name": "Trashed.mkv", "trashed": true }
                }
            ]
        });
        let (changes, next, new_start) = changes_from_json(&page);
        assert_eq!(next, None);
        assert_eq!(new_start.as_deref(), Some("start-2"));
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].file_id, "c1");
        assert!(!changes[0].removed);
        assert_eq!(changes[0].file.as_ref().unwrap().name, "Ep.mkv");
        assert_eq!(changes[1].file_id, "c2");
        assert!(changes[1].removed);
        assert!(changes[1].file.is_none());
        // fileId falls back to the embedded file id.
        assert_eq!(changes[2].file_id, "c3");
        assert!(changes[2].file.as_ref().unwrap().trashed);
    }

    #[test]
    fn folder_links_and_bare_ids_parse() {
        assert_eq!(folder_id_from_input("1AbCdEfGhIjK").unwrap(), "1AbCdEfGhIjK");
        assert_eq!(folder_id_from_input("root").unwrap(), "root");
        for link in [
            "https://drive.google.com/drive/folders/1AbCdEfGhIjK?usp=sharing",
            "https://drive.google.com/drive/u/0/folders/1AbCdEfGhIjK",
            "https://drive.google.com/open?id=1AbCdEfGhIjK",
        ] {
            assert_eq!(folder_id_from_input(link).unwrap(), "1AbCdEfGhIjK", "{link}");
        }
        for refused in [
            "",
            "https://example.com/drive/folders/1AbCd",
            "https://drive.google.com/drive/folders/../config",
            "not an id!",
        ] {
            assert!(folder_id_from_input(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn drive_ids_reject_path_characters() {
        assert!(valid_drive_id("1Ab-c_9"));
        for refused in ["", "../config", "a/b", "a?b", "a b", &"x".repeat(257)] {
            assert!(!valid_drive_id(refused), "{refused}");
        }
    }

    #[test]
    fn delete_url_targets_one_file_on_all_drives() {
        let url = file_delete_url("1Ab-c_9").unwrap();
        assert_eq!(
            url.as_str(),
            "https://www.googleapis.com/drive/v3/files/1Ab-c_9?supportsAllDrives=true"
        );
        for refused in ["", "../config", "a/b", "a?b"] {
            assert!(file_delete_url(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn delete_statuses_classify_success_and_not_found() {
        assert!(delete_succeeded(200));
        assert!(delete_succeeded(204));
        assert!(!delete_succeeded(404));
        assert!(!delete_succeeded(403));

        let missing = delete_error(404, r#"{"error":"notFound"}"#);
        assert!(missing.contains("not found"), "{missing}");
        assert!(is_not_found_error(&missing));

        let forbidden = delete_error(
            403,
            r#"{"error_description":"The user does not have sufficient permissions"}"#,
        );
        assert!(forbidden.contains("403"), "{forbidden}");
        assert!(forbidden.contains("sufficient permissions"), "{forbidden}");
        assert!(!is_not_found_error(&forbidden));
    }
}
