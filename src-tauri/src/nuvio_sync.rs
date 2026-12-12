//! Nuvio Cloud sync.
//!
//! Talks to the same Supabase project the official Nuvio apps use: GoTrue for
//! email/password auth, PostgREST `sync_*` RPCs for profiles, watch progress,
//! watched items and the library, and the `addons` table for installed addons.
//! The publishable ("anon") key below is the one shipped in Nuvio's own desktop
//! binary; it is public by design and only grants what row-level security allows
//! for the signed-in user. Both the endpoint and the key can be overridden in
//! settings.
//!
//! Strategy: full pull, merge by timestamp, then upsert everything local. That
//! is a couple of requests per sync for a normal account, needs no cursor
//! bookkeeping and converges no matter which app wrote last.
//!
//! ponytail: addons are pull-only, so this can never wipe the account's list;
//! add `sync_push_addons` when editing addons here should reach the phone.
//! Deletions are not pushed to the server, so another device keeps its row. A
//! local clear leaves a timestamped tombstone, which stops the pull from
//! bringing it back here. Add sync_delete_* pushes to clear the server too.

use crate::AppState;
use crate::db;
use crate::json::{as_rows, int, text};
use crate::settings::Settings;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use url::Url;

pub const DEFAULT_BASE: &str = "https://api.nuvio.tv";
pub const DEFAULT_FALLBACK: &str = "https://api-two.nuvioapp.space";
pub const DEFAULT_KEY: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoiYW5vbiIsImlzcyI6InN1cGFiYXNlIiwiaWF0IjoxNzgxNTIxMzQ2LCJleHAiOjE5MzkyMDEzNDZ9.tmQaj682pwzehpqlgCDMnySOqiUvpgRbrE43T4VJpDI";

const SESSION_KEY: &str = "nuvio";
const UA: &str = "Duvy/0.1";
// A sync installs at most this many addons; one fetch each, never unbounded.
const MAX_ADDONS_PER_SYNC: usize = 50;

/// One pull/merge/push at a time: two overlapping passes would push the same
/// rows twice and merge each other's half-written state.
static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// ---------------------------------------------------------------------------
// Session + status
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    pub user_id: String,
    pub email: String,
    /// Epoch seconds at which `access_token` expires.
    pub expires_at: i64,
    /// Nuvio profile index (1-based).
    pub profile: i64,
    pub last_sync: i64,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            access_token: String::new(),
            refresh_token: String::new(),
            user_id: String::new(),
            email: String::new(),
            expires_at: 0,
            profile: 1,
            last_sync: 0,
        }
    }
}

impl Session {
    fn signed_in(&self) -> bool {
        !self.access_token.is_empty() || !self.refresh_token.is_empty()
    }
}

/// Stable account identity: the GoTrue user id when present, else the email.
fn account_identity(user_id: &str, email: &str) -> Option<String> {
    if !user_id.is_empty() {
        return Some(format!("id:{user_id}"));
    }
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        None
    } else {
        Some(format!("email:{email}"))
    }
}

/// Everything the Settings screen needs, without leaking the tokens.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub signed_in: bool,
    pub email: String,
    pub profile: i64,
    pub last_sync: i64,
    pub base_url: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub progress: i64,
    pub watched: i64,
    pub library: i64,
    pub addons: i64,
    pub pushed: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct NuvioProfile {
    pub id: String,
    pub name: String,
    pub profile_index: i64,
}

// ---------------------------------------------------------------------------
// Persistence
// ---------------------------------------------------------------------------

fn stored_session(conn: &Connection) -> Result<Option<Session>, String> {
    let Some(value) = db::read_secret_kv(conn, SESSION_KEY).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    serde_json::from_value(value)
        .map(Some)
        .map_err(|e| format!("the stored Nuvio session could not be read: {e}"))
}

pub fn load_session(conn: &Connection) -> Session {
    match stored_session(conn) {
        Ok(session) => session.unwrap_or_default(),
        Err(error) => {
            eprintln!("nuvio: {error}");
            Session::default()
        }
    }
}

fn save_session(conn: &Connection, session: &Session) -> Result<(), String> {
    // Refuse to write over a session row we could not read.
    stored_session(conn)?;
    let value = serde_json::to_value(session).map_err(|e| e.to_string())?;
    db::write_secret_kv(conn, SESSION_KEY, &value).map_err(|e| e.to_string())
}

/// Records that a sync finished without writing back the tokens this call
/// started with: another command may have rotated them while the sync ran.
fn mark_synced(state: &AppState) -> Result<(), String> {
    let conn = state.db.conn();
    let mut session = load_session(&conn);
    session.last_sync = db::now();
    save_session(&conn, &session)
}

pub fn status(conn: &Connection, settings: &Settings) -> Status {
    let s = load_session(conn);
    Status {
        signed_in: s.signed_in(),
        email: s.email,
        profile: s.profile,
        last_sync: s.last_sync,
        base_url: base_url(settings).unwrap_or_else(|_| settings.nuvio_base_url.trim().to_string()),
    }
}

/// The sync base, or why it is refused. Every request carries the account's
/// apikey and often its bearer token, and sign-in carries the password, so a
/// base is only trusted over https (or plain http on this machine).
fn base_url(settings: &Settings) -> Result<String, String> {
    let custom = settings.nuvio_base_url.trim();
    if custom.is_empty() {
        return Ok(DEFAULT_BASE.to_string());
    }
    let url = Url::parse(custom)
        .map_err(|_| "The Nuvio server URL is not a valid URL.".to_string())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("The Nuvio server URL must not carry a username or password.".into());
    }
    let host = url
        .host_str()
        .ok_or("The Nuvio server URL has no host.")?;
    match url.scheme() {
        "https" => {}
        "http" if crate::addons::is_loopback_host(host) => {}
        _ => {
            return Err(
                "The Nuvio server URL must use https. Plain http is only accepted for localhost."
                    .into(),
            );
        }
    }
    if crate::addons::is_blocked_host(host) {
        return Err("The Nuvio server URL points at an internal address.".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("The Nuvio server URL must not carry a query or fragment.".into());
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

fn api_key(settings: &Settings) -> String {
    let custom = settings.nuvio_api_key.trim();
    if custom.is_empty() {
        DEFAULT_KEY.to_string()
    } else {
        custom.to_string()
    }
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn error_from(status: u16, body: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    // Known keys only: a raw body can echo the request, bearer token included.
    let detail = parsed
        .as_ref()
        .and_then(|v| {
            v.get("msg")
                .or_else(|| v.get("message"))
                .or_else(|| v.get("error_description"))
                .or_else(|| v.get("error"))
        })
        .and_then(|v| v.as_str())
        .map(|text| {
            crate::redact::text(text)
                .chars()
                .take(200)
                .collect::<String>()
        })
        .unwrap_or_else(|| "the server sent no message".to_string());
    match status {
        401 | 403 => format!("Nuvio rejected the credentials ({status}): {detail}"),
        404 => format!("Nuvio endpoint not found ({status}): {detail}"),
        _ => format!("Nuvio request failed ({status}): {detail}"),
    }
}

/// Generic request. A transient host failure is retried against the mirror, but
/// only for reads: writes are never replayed.
async fn request(
    _http: &reqwest::Client,
    settings: &Settings,
    method: reqwest::Method,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Result<Value, String> {
    let key = api_key(settings);
    let mut hosts = vec![base_url(settings)?];
    // Only the official endpoint has a mirror. A self-hosted base must not have
    // the account's bearer token handed to Nuvio's hosts.
    if settings.nuvio_base_url.trim().is_empty() {
        hosts.push(DEFAULT_FALLBACK.to_string());
    }
    // A write that already reached a server must not be replayed: a spent
    // refresh token cannot be presented again, and an RPC may have committed.
    let retry_safe = method == reqwest::Method::GET;
    let mut last_error = String::from("no endpoint tried");
    for host in hosts {
        let mut req = crate::credential_client()
            .request(method.clone(), format!("{host}{path}"))
            .header("apikey", &key)
            .header("content-type", "application/json")
            .header("user-agent", UA);
        if let Some(body) = body {
            req = req.json(body);
        }
        req = match token {
            Some(t) => req.header("authorization", format!("Bearer {t}")),
            None => req,
        };
        let response = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                last_error = format!("{host}: {e}");
                if !retry_safe {
                    break;
                }
                continue;
            }
        };
        let status = response.status();
        let text = crate::read_capped_text(response, 8 * 1024 * 1024)
            .await
            .unwrap_or_default();
        if status.is_success() {
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&text).map_err(|e| format!("{host}: bad JSON: {e}"));
        }
        // Only an unavailable backend is worth retrying elsewhere; auth and
        // validation errors are ours to fix.
        let transient = retry_safe
            && matches!(
                status.as_u16(),
                502 | 503 | 504 | 520 | 521 | 522 | 523 | 524
            );
        last_error = error_from(status.as_u16(), &text);
        if !transient {
            break;
        }
    }
    Err(last_error)
}

async fn post(
    http: &reqwest::Client,
    settings: &Settings,
    path: &str,
    token: Option<&str>,
    body: &Value,
) -> Result<Value, String> {
    request(
        http,
        settings,
        reqwest::Method::POST,
        path,
        token,
        Some(body),
    )
    .await
}

async fn get(
    http: &reqwest::Client,
    settings: &Settings,
    path: &str,
    token: &str,
) -> Result<Value, String> {
    request(
        http,
        settings,
        reqwest::Method::GET,
        path,
        Some(token),
        None,
    )
    .await
}

async fn rpc(
    http: &reqwest::Client,
    settings: &Settings,
    token: &str,
    name: &str,
    body: Value,
) -> Result<Value, String> {
    post(
        http,
        settings,
        &format!("/rest/v1/rpc/{name}"),
        Some(token),
        &body,
    )
    .await
}

/// One refresh at a time: GoTrue rotates the refresh token on use, so a second
/// concurrent attempt would present one that no longer exists.
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Returns a usable access token, refreshing it when it is close to expiring.
async fn ensure_token(
    state: &AppState,
    settings: &Settings,
    session: &mut Session,
) -> Result<String, String> {
    let usable = |session: &Session| {
        !session.access_token.is_empty() && session.expires_at > db::now() / 1000 + 60
    };
    if usable(session) {
        return Ok(session.access_token.clone());
    }
    let _guard = REFRESH.lock().await;
    // Whoever held the lock may have refreshed already.
    *session = {
        let conn = state.db.conn();
        load_session(&conn)
    };
    if usable(session) {
        return Ok(session.access_token.clone());
    }
    if session.refresh_token.is_empty() {
        return Err("Sign in to Nuvio to sync.".into());
    }
    let value = post(
        &state.http,
        settings,
        "/auth/v1/token?grant_type=refresh_token",
        None,
        &json!({ "refresh_token": session.refresh_token }),
    )
    .await?;
    apply_session(session, &value)?;
    // Persist at once: the token just spent is invalid server-side, so losing
    // this to a later failure would sign the user out.
    let conn = state.db.conn();
    save_session(&conn, session)?;
    Ok(session.access_token.clone())
}

fn apply_session(session: &mut Session, value: &Value) -> Result<(), String> {
    let access = value
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or("Nuvio auth response had no access token")?;
    session.access_token = access.to_string();
    if let Some(refresh) = value
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
    {
        session.refresh_token = refresh.to_string();
    }
    if let Some(user) = value.get("user") {
        if let Some(id) = user
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            session.user_id = id.to_string();
        }
        if let Some(email) = user
            .get("email")
            .and_then(Value::as_str)
            .filter(|email| !email.is_empty())
        {
            session.email = email.to_string();
        }
    }
    let issued = db::now() / 1000;
    let ttl = value
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    session.expires_at = issued + ttl;
    Ok(())
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

pub async fn sign_in(
    state: &AppState,
    email: &str,
    password: &str,
    sign_up: bool,
) -> Result<Status, String> {
    // Serialize against sync_now/sign_out: a sign-in landing mid-sync would
    // merge the old account's pull under the new session.
    let _guard = SYNC.lock().await;
    let email = email.trim();
    if email.is_empty() || password.is_empty() {
        return Err("Email and password are required.".into());
    }
    let settings = {
        let conn = state.db.conn();
        Settings::load(&conn)
    };
    let path = if sign_up {
        "/auth/v1/signup"
    } else {
        "/auth/v1/token?grant_type=password"
    };
    let value = post(
        &state.http,
        &settings,
        path,
        None,
        &json!({ "email": email, "password": password }),
    )
    .await?;
    if value.get("access_token").is_none() {
        // Supabase returns a bare user object when email confirmation is on.
        return Err("Check your inbox to confirm the Nuvio account, then sign in.".into());
    }
    let mut session = {
        let conn = state.db.conn();
        load_session(&conn)
    };
    let previous = account_identity(&session.user_id, &session.email);
    let user = value.get("user");
    let current_id = user
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let current_email = user
        .and_then(|u| u.get("email"))
        .and_then(Value::as_str)
        .unwrap_or(email);
    let current = account_identity(current_id, current_email);
    // Compare in ONE namespace: an email-only stored identity against an
    // id-bearing response (or vice versa) is the same account until proven
    // otherwise, not a reason to wipe local history.
    let same_account = if !session.user_id.is_empty() && !current_id.is_empty() {
        session.user_id == current_id
    } else {
        session.email.eq_ignore_ascii_case(current_email)
    };
    session.email = email.to_string();
    apply_session(&mut session, &value)?;

    let conn = state.db.conn();
    // One transaction: a failure must not leave the old account's rows cleared.
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    match (previous, current) {
        (Some(_), _) if !same_account => {
            // These rows belong to the account that was signed in before.
            db::clear_history(&tx).map_err(|e| e.to_string())?;
            session.last_sync = 0;
        }
        (None, _)
            if !db::touched_ids(&tx)
                .map_err(|e| e.to_string())?
                .is_empty() =>
        {
            eprintln!("nuvio: no stored account identity, keeping local history as-is");
        }
        _ => {}
    }
    save_session(&tx, &session)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(status(&conn, &settings))
}

pub fn sign_out(state: &AppState) -> Result<(), String> {
    // Runs on a blocking thread (db_blocking), so blocking_lock is safe here.
    let _guard = SYNC.blocking_lock();
    let conn = state.db.conn();
    let mut session = load_session(&conn);
    if session.signed_in() {
        // Keep the account identity so the next sign-in can tell accounts apart.
        session.access_token.clear();
        session.refresh_token.clear();
        session.expires_at = 0;
        session.last_sync = 0;
        save_session(&conn, &session)
    } else {
        db::delete_secret_kv(&conn, SESSION_KEY).map_err(|e| e.to_string())
    }
}

/// Switches the active profile. The current profile's history is pushed first,
/// so a failed push aborts the switch and leaves local rows alone.
pub async fn set_profile(state: &AppState, index: i64) -> Result<(), String> {
    let _sync = SYNC.lock().await;
    let target = index.max(1);
    let (settings, mut session) = {
        let conn = state.db.conn();
        (Settings::load(&conn), load_session(&conn))
    };
    if target == session.profile {
        return Ok(());
    }
    if !session.signed_in() {
        session.profile = target;
        let conn = state.db.conn();
        return save_session(&conn, &session);
    }

    let from = session.profile;
    let token = ensure_token(state, &settings, &mut session)
        .await
        .map_err(|e| format!("Could not reach Nuvio to save profile {from}: {e}"))?;
    push_watching(&state.http, &settings, &token, from, local_history(state)?)
        .await
        .map_err(|e| format!("Could not save profile {from} before switching: {e}"))?;

    // Load the target's history before dropping local rows: a failed pull must
    // leave the current profile's history where it is.
    let pulled = pull(&state.http, &settings, &token, target)
        .await
        .map_err(|e| format!("Could not load profile {target}: {e}"))?;

    session.profile = target;
    session.last_sync = db::now();
    {
        let conn = state.db.conn();
        // One transaction: a failed merge must not leave the history cleared.
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        db::clear_history(&tx).map_err(|e| e.to_string())?;
        merge_pulled(&tx, &pulled)?;
        save_session(&tx, &session)?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    merge_addons(state, &pulled.addons).await?;
    enrich(state).await
}

pub async fn profiles(state: &AppState) -> Result<Vec<NuvioProfile>, String> {
    let (settings, mut session) = {
        let conn = state.db.conn();
        (Settings::load(&conn), load_session(&conn))
    };
    let token = ensure_token(state, &settings, &mut session).await?;
    let value = rpc(
        &state.http,
        &settings,
        &token,
        "sync_pull_profiles",
        json!({}),
    )
    .await?;
    let mut list: Vec<NuvioProfile> = serde_json::from_value(value).unwrap_or_default();
    list.sort_by_key(|p| p.profile_index);
    Ok(list)
}

// ---------------------------------------------------------------------------
// Sync
// ---------------------------------------------------------------------------

/// Some Nuvio rows store their timestamps in seconds; the local clock is ms.
fn to_ms(at: i64) -> i64 {
    if at > 0 && at < 1_000_000_000_000 {
        at * 1000
    } else {
        at
    }
}

fn content_type(value: &Value) -> String {
    match text(value, "content_type").as_str() {
        "series" => "series".into(),
        "" => "movie".into(),
        other => other.into(),
    }
}

/// Local progress key for a remote entry: `metaId` for movies, `metaId:s:e`
/// for episodes, so Duvy can resolve its own resume lookups. Season 0 is a
/// real season (specials), so the episode number alone decides.
fn local_key(content_id: &str, season: i64, episode: i64) -> String {
    if episode > 0 {
        format!("{content_id}:{season}:{episode}")
    } else {
        content_id.to_string()
    }
}

pub async fn sync_now(state: &AppState) -> Result<SyncReport, String> {
    let _sync = SYNC.lock().await;
    let (settings, mut session) = {
        let conn = state.db.conn();
        (Settings::load(&conn), load_session(&conn))
    };
    if !session.signed_in() {
        return Err("Sign in to Nuvio to sync.".into());
    }
    let token = ensure_token(state, &settings, &mut session).await?;
    let pid = session.profile;

    let pulled = pull(&state.http, &settings, &token, pid).await?;
    let mut report = {
        let conn = state.db.conn();
        merge_pulled(&conn, &pulled)?
    };
    report.addons = merge_addons(state, &pulled.addons).await?;
    // Best-effort: a read-only addons table must not cost the history push.
    // A failed read means an empty seen-set: pushing would duplicate every addon.
    let addons_pushed = if pulled.addons_failed {
        eprintln!("nuvio: skipping addon push because the addon read failed");
        0
    } else {
        match push_addons(state, &settings, &token, pid, &pulled.addons).await {
        Ok(pushed) => pushed,
        Err(error) => {
            eprintln!(
                "nuvio: addons were not pushed: {}",
                crate::redact::text(&error)
            );
            0
        }
        }
    };

    // ---- push -------------------------------------------------------------
    let history = local_history(state)?;
    let mut pushed = push_watching(&state.http, &settings, &token, pid, history).await?;
    let library = {
        let conn = state.db.conn();
        local_library(&conn)?
    };
    if !library.is_empty() {
        rpc(
            &state.http,
            &settings,
            &token,
            "sync_push_library_items",
            json!({ "p_profile_id": pid, "p_items": library }),
        )
        .await?;
        pushed += library.len() as i64;
    }
    report.pushed = pushed + addons_pushed;

    enrich(state).await?;

    mark_synced(state)?;
    Ok(report)
}

struct Pulled {
    progress: Vec<Value>,
    watched: Vec<Value>,
    library: Vec<Value>,
    addons: Vec<Value>,
    /// The addon read failed: pushing would re-post every local addon.
    addons_failed: bool,
}

async fn pull(
    http: &reqwest::Client,
    settings: &Settings,
    token: &str,
    pid: i64,
) -> Result<Pulled, String> {
    let progress = async {
        const LIMIT: usize = 1000;
        let value = rpc(
            http,
            settings,
            token,
            "sync_pull_watch_progress",
            json!({ "p_profile_id": pid, "p_since_last_watched": 0, "p_limit": LIMIT }),
        )
        .await?;
        let rows = as_rows(value);
        // The RPC takes no offset, so a full page is the most that can be read:
        // say so instead of dropping the rest in silence.
        if rows.len() >= LIMIT {
            eprintln!("nuvio: watch progress filled the {LIMIT}-row page, older rows were not read");
        }
        Ok::<_, String>(rows)
    };

    let watched = async {
        let mut watched = Vec::new();
        for page in 1..=10 {
            let batch = as_rows(
                rpc(
                    http,
                    settings,
                    token,
                    "sync_pull_watched_items",
                    json!({ "p_profile_id": pid, "p_page": page, "p_page_size": 500 }),
                )
                .await?,
            );
            let done = batch.len() < 500;
            watched.extend(batch);
            if done {
                break;
            }
        }
        if watched.len() >= 5000 {
            eprintln!("nuvio: watched list filled the 10-page pull, older rows were not read");
        }
        Ok::<_, String>(watched)
    };

    let library = async {
        let mut library = Vec::new();
        for page in 0..20 {
            let batch = as_rows(
                rpc(
                    http,
                    settings,
                    token,
                    "sync_pull_library",
                    json!({ "p_profile_id": pid, "p_limit": 500, "p_offset": page * 500 }),
                )
                .await?,
            );
            let done = batch.len() < 500;
            library.extend(batch);
            if done {
                break;
            }
        }
        if library.len() >= 10000 {
            eprintln!("nuvio: library filled the 20-page pull, older rows were not read");
        }
        Ok::<_, String>(library)
    };

    // Addons live in a plain table rather than a `sync_*` RPC. A backend that
    // refuses the read must not cost the user their history sync.
    let addons = async {
        match get(http, settings, &addons_path(pid), token).await {
            Ok(value) => (as_rows(value), false),
            Err(error) => {
                eprintln!(
                    "nuvio: addon list unavailable: {}",
                    crate::redact::text(&error)
                );
                (Vec::new(), true)
            }
        }
    };

    // Independent pulls, so run them together; the merge order is unchanged.
    let (progress, watched, library, (addons, addons_failed)) =
        tokio::join!(progress, watched, library, addons);

    Ok(Pulled {
        progress: progress?,
        watched: watched?,
        library: library?,
        addons,
        addons_failed,
    })
}

/// PostgREST query for one profile's addons, newest ordering preserved.
fn addons_path(pid: i64) -> String {
    format!(
        "/rest/v1/addons?profile_id=eq.{pid}&select=url,name,enabled,sort_order&order=sort_order.asc"
    )
}

/// The manifest URL Nuvio stores for a row, normalised the way an install is.
fn remote_addon_url(row: &Value) -> Option<String> {
    let url = crate::addons::normalize_addon_url(&text(row, "url"));
    if url.is_empty() { None } else { Some(url) }
}

/// Installs addons the account has and this machine does not. Pull-only: local
/// addons are never removed, so a sync cannot wipe a source you added here.
async fn merge_addons(state: &AppState, rows: &[Value]) -> Result<i64, String> {
    if rows.is_empty() {
        return Ok(0);
    }
    let installed: Vec<String> = {
        let conn = state.db.conn();
        db::list_addon_urls(&conn).map_err(|e| e.to_string())?
    };
    let mut known: std::collections::HashSet<String> = installed.into_iter().collect();
    let mut added = 0;
    // One manifest fetch per new row, so the count is bounded: a hostile list
    // must not turn a sync into thousands of outbound requests. The cap
    // counts fetches, not rows scanned (already-installed rows are free).
    let mut fetched = 0usize;
    for row in rows.iter() {
        if fetched >= MAX_ADDONS_PER_SYNC {
            break;
        }
        let Some(url) = remote_addon_url(row) else {
            continue;
        };
        if !known.insert(url.clone()) {
            continue;
        }
        fetched += 1;
        // The same target check and body cap as a manual install.
        let Ok((value, manifest)) = crate::commands::fetch_manifest(&url).await else {
            eprintln!("nuvio: addon {url} could not be fetched, skipped");
            continue;
        };
        let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let conn = state.db.conn();
        if db::upsert_addon(&conn, &url, &manifest.id, &manifest.name, &value).is_err() {
            continue;
        }
        if !enabled {
            let _ = db::set_addon_enabled(&conn, &url, false);
        }
        added += 1;
    }
    Ok(added)
}

/// Adds local addons the account does not have. Remote URLs win, so the same
/// addon already on Nuvio and Stremio is never inserted twice.
async fn push_addons(
    state: &AppState,
    settings: &Settings,
    token: &str,
    pid: i64,
    remote: &[Value],
) -> Result<i64, String> {
    let mut seen: HashSet<String> = remote.iter().filter_map(remote_addon_url).collect();
    let local = {
        let conn = state.db.conn();
        db::list_addons(&conn).map_err(|e| e.to_string())?
    };
    let mut pushed = 0;
    for addon in local {
        let url = crate::addons::normalize_addon_url(&addon.url);
        if url.is_empty() || !seen.insert(url.clone()) {
            continue;
        }
        let body = json!({
            "profile_id": pid,
            "url": url,
            "name": addon.name,
            "enabled": addon.enabled,
            "sort_order": addon.position,
        });
        post(&state.http, settings, "/rest/v1/addons", Some(token), &body).await?;
        pushed += 1;
    }
    Ok(pushed)
}

fn merge_pulled(conn: &Connection, pulled: &Pulled) -> Result<SyncReport, String> {
    let report = SyncReport {
        progress: merge_progress(conn, &pulled.progress)?,
        watched: merge_watched(conn, &pulled.watched)?,
        library: merge_library(conn, &pulled.library)?,
        ..SyncReport::default()
    };
    // Watched on another device and never played here: no progress row exists
    // to carry a name. Park a zero-length one so the enrich pass can title it.
    // Zero duration keeps it out of every progress and push query.
    conn.execute(
        "INSERT OR IGNORE INTO progress (key, meta_id, media_type, name, poster, background,
                               season, episode, episode_title, position, duration, updated_at)
         SELECT w.key, w.meta_id, COALESCE(l.media_type, 'movie'), '',
                l.poster, l.background, NULL, NULL, NULL, 0, 0, w.updated_at
         FROM watched w
         LEFT JOIN library l ON l.id = w.meta_id
         WHERE w.watched = 1
           AND NOT EXISTS (SELECT 1 FROM progress p WHERE p.meta_id = w.meta_id)",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(report)
}

fn local_history(state: &AppState) -> Result<(Vec<Value>, Vec<Value>), String> {
    let conn = state.db.conn();
    Ok((local_progress(&conn)?, local_watched(&conn)?))
}

async fn push_watching(
    http: &reqwest::Client,
    settings: &Settings,
    token: &str,
    pid: i64,
    history: (Vec<Value>, Vec<Value>),
) -> Result<i64, String> {
    let (progress, watched) = history;
    let sent = (progress.len() + watched.len()) as i64;
    if !progress.is_empty() {
        rpc(
            http,
            settings,
            token,
            "sync_push_watch_progress",
            json!({ "p_profile_id": pid, "p_entries": progress }),
        )
        .await?;
    }
    if !watched.is_empty() {
        rpc(
            http,
            settings,
            token,
            "sync_push_watched_items",
            json!({ "p_profile_id": pid, "p_items": watched }),
        )
        .await?;
    }
    Ok(sent)
}

/// Pulled rows carry ids only, so resolve titles and artwork.
async fn enrich(state: &AppState) -> Result<(), String> {
    let mut missing = {
        let conn = state.db.conn();
        let mut rows = db::progress_missing_meta(&conn).unwrap_or_default();
        rows.append(&mut db::library_missing_meta(&conn).unwrap_or_default());
        rows
    };
    // The same title usually lands in both tables; resolve it once.
    missing.sort();
    missing.dedup();
    if missing.is_empty() {
        return Ok(());
    }
    let filled = crate::meta::fill_missing(&state.http, missing).await;
    if filled.is_empty() {
        return Ok(());
    }
    let conn = state.db.conn();
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for (meta_id, name, poster, background) in filled {
        let _ = db::set_progress_meta(
            &tx,
            &meta_id,
            &name,
            poster.as_deref(),
            background.as_deref(),
        );
        let _ = db::set_library_meta(
            &tx,
            &meta_id,
            &name,
            poster.as_deref(),
            background.as_deref(),
        );
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// Pulls remote progress into the local table, newest write wins. Returns the
/// number of rows accepted.
fn merge_progress(conn: &Connection, rows: &[Value]) -> Result<i64, String> {
    let mut applied = 0;
    for row in rows {
        let content_id = text(row, "content_id");
        if content_id.is_empty() {
            continue;
        }
        let season = int(row, "season");
        let episode = int(row, "episode");
        let key = local_key(&content_id, season, episode);
        let updated = to_ms(int(row, "last_watched"));
        let position = int(row, "position") as f64 / 1000.0;
        let duration = int(row, "duration") as f64 / 1000.0;
        if duration <= 0.0 || updated <= 0 {
            // No remote timestamp: stamping it "now" would let a stale row
            // win every future merge.
            continue;
        }
        // A remote position past the end would resume beyond the file.
        let position = position.clamp(0.0, duration);
        // A local clear is a tombstone: only a strictly newer playhead revives it.
        if db::cleared_at(conn, &key)
            .map_err(|e| e.to_string())?
            .is_some_and(|cleared| updated <= cleared)
        {
            continue;
        }
        // The upsert already skips a local row that is ahead, so one write
        // replaces the read-then-write round trip.
        let changed = conn
            .execute(
                "INSERT INTO progress (key, meta_id, media_type, name, poster, background, season,
                                       episode, episode_title, position, duration, updated_at)
                 VALUES (?1, ?2, ?3, ?2, NULL, NULL, ?4, ?5, NULL, ?6, ?7, ?8)
                 ON CONFLICT(key) DO UPDATE SET
                   position = excluded.position, duration = excluded.duration,
                   updated_at = excluded.updated_at,
                   season = COALESCE(progress.season, excluded.season),
                   episode = COALESCE(progress.episode, excluded.episode)
                 WHERE excluded.updated_at >= progress.updated_at",
                params![
                    key,
                    content_id,
                    content_type(row),
                    if season > 0 { Some(season) } else { None },
                    if episode > 0 { Some(episode) } else { None },
                    position,
                    duration,
                    updated,
                ],
            )
            .map_err(|e| e.to_string())?;
        applied += changed as i64;
    }
    Ok(applied)
}

fn merge_watched(conn: &Connection, rows: &[Value]) -> Result<i64, String> {
    let mut applied = 0;
    for row in rows {
        let content_id = text(row, "content_id");
        if content_id.is_empty() {
            continue;
        }
        let season = int(row, "season");
        let episode = int(row, "episode");
        let key = local_key(&content_id, season, episode);
        let watched_at = to_ms(int(row, "watched_at"));
        if watched_at <= 0 {
            continue;
        }
        let changed = conn
            .execute(
                "INSERT INTO watched (key, meta_id, watched, updated_at) VALUES (?1, ?2, 1, ?3)
                 ON CONFLICT(key) DO UPDATE SET watched = 1, updated_at = excluded.updated_at
                 WHERE excluded.updated_at >= watched.updated_at",
                params![key, content_id, watched_at],
            )
            .map_err(|e| e.to_string())?;
        applied += changed as i64;
    }
    Ok(applied)
}

fn merge_library(conn: &Connection, rows: &[Value]) -> Result<i64, String> {
    let mut applied = 0;
    for row in rows {
        let content_id = text(row, "content_id");
        if content_id.is_empty() {
            continue;
        }
        let added_at = to_ms(int(row, "added_at"));
        let name = {
            let title = text(row, "title");
            if title.is_empty() {
                content_id.clone()
            } else {
                title
            }
        };
        // ON CONFLICT DO NOTHING already keeps an existing row, so the read
        // that used to guard it is gone.
        let changed = conn
            .execute(
                "INSERT INTO library (id, media_type, name, poster, background, added_at, meta)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)
                 ON CONFLICT(id) DO NOTHING",
                params![
                    content_id,
                    content_type(row),
                    name,
                    row.get("poster").and_then(Value::as_str),
                    row.get("background").and_then(Value::as_str),
                    if added_at > 0 { added_at } else { db::now() },
                ],
            )
            .map_err(|e| e.to_string())?;
        applied += changed as i64;
    }
    Ok(applied)
}

// ---------------------------------------------------------------------------
// Local rows -> server payloads
// ---------------------------------------------------------------------------

fn local_progress(conn: &Connection) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT key, meta_id, media_type, season, episode, position, duration, updated_at
             FROM progress WHERE duration > 0",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            let media_type: String = row.get(2)?;
            let season: Option<i64> = row.get(3)?;
            let episode: Option<i64> = row.get(4)?;
            let position: f64 = row.get(5)?;
            let duration: f64 = row.get(6)?;
            let updated: i64 = row.get(7)?;
            Ok(json!({
                "content_id": row.get::<_, String>(1)?,
                "content_type": media_type,
                "video_id": row.get::<_, String>(0)?,
                "season": season,
                "episode": episode,
                "position": (position * 1000.0) as i64,
                "duration": (duration * 1000.0) as i64,
                "last_watched": updated,
                "progress_key": row.get::<_, String>(0)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

fn local_watched(conn: &Connection) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT w.key, w.meta_id, w.updated_at, p.season, p.episode, p.media_type,
                    COALESCE(p.name, l.name, w.meta_id)
             FROM watched w
             LEFT JOIN progress p ON p.key = w.key
             LEFT JOIN library l ON l.id = w.meta_id
             WHERE w.watched = 1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            let key: String = row.get(0)?;
            let meta_id: String = row.get(1)?;
            // Episode numbers live in the key even when no progress row
            // joined (the zero-duration placeholder case).
            let from_key = key
                .strip_prefix(&format!("{meta_id}:"))
                .and_then(|rest| {
                    let mut parts = rest.split(':');
                    let season = parts.next()?.parse::<i64>().ok()?;
                    let episode = parts.next()?.parse::<i64>().ok()?;
                    Some((season, episode))
                })
                .unwrap_or((0, 0));
            let season: Option<i64> = row.get(3)?;
            let episode: Option<i64> = row.get(4)?;
            let season = season.or(if from_key.1 > 0 { Some(from_key.0) } else { None });
            let episode = episode.or(if from_key.1 > 0 { Some(from_key.1) } else { None });
            let media_type: Option<String> = row.get(5)?;
            Ok(json!({
                "content_id": meta_id,
                "content_type": media_type.unwrap_or_else(|| {
                    if episode.is_some() { "series".into() } else { "movie".into() }
                }),
                "title": row.get::<_, String>(6)?,
                "season": season,
                "episode": episode,
                "watched_at": row.get::<_, i64>(2)?,
                "video_id": key,
            }))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

fn local_library(conn: &Connection) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare("SELECT id, media_type, name, poster, background, added_at, meta FROM library")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            let meta: Option<String> = row.get(6)?;
            let meta: Value = meta
                .and_then(|m| serde_json::from_str(&m).ok())
                .unwrap_or(Value::Null);
            Ok(json!({
                "content_id": row.get::<_, String>(0)?,
                "content_type": row.get::<_, String>(1)?,
                "title": row.get::<_, String>(2)?,
                "name": row.get::<_, String>(2)?,
                "poster": row.get::<_, Option<String>>(3)?,
                "background": row.get::<_, Option<String>>(4)?,
                "added_at": row.get::<_, i64>(5)?,
                "poster_shape": "POSTER",
                "release_info": meta.get("releaseInfo").and_then(Value::as_str),
                "imdb_rating": meta
                    .get("imdbRating")
                    .and_then(|v| v.as_str())
                    .and_then(|v| v.parse::<f64>().ok()),
            }))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cleared_playhead_survives_a_remote_pull() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE progress (
               key TEXT PRIMARY KEY, meta_id TEXT NOT NULL, media_type TEXT NOT NULL,
               name TEXT NOT NULL, poster TEXT, background TEXT, season INTEGER,
               episode INTEGER, episode_title TEXT, position REAL NOT NULL DEFAULT 0,
               duration REAL NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL);
             CREATE TABLE watched (
               key TEXT PRIMARY KEY, meta_id TEXT NOT NULL,
               watched INTEGER NOT NULL DEFAULT 1, updated_at INTEGER NOT NULL);",
        )
        .unwrap();
        let entry = |at: i64| {
            json!({
                "content_id": "tt1", "media_type": "series", "season": 1, "episode": 2,
                "position": 600_000, "duration": 3_600_000, "last_watched": at
            })
        };
        merge_progress(&conn, &[entry(1_700_000_000_000)]).unwrap();
        db::clear_progress(&conn, "tt1:1:2").unwrap();
        assert!(db::list_continue_watching(&conn).unwrap().is_empty());

        // The pull re-sends the playhead from before the clear.
        merge_progress(&conn, &[entry(1_700_000_000_000)]).unwrap();
        assert!(
            db::list_continue_watching(&conn).unwrap().is_empty(),
            "a cleared card must not come back"
        );

        // Playback after the clear is real progress again.
        merge_progress(&conn, &[entry(db::now() + 60_000)]).unwrap();
        assert_eq!(db::list_continue_watching(&conn).unwrap().len(), 1);
    }

    #[test]
    fn keys_round_trip_to_nuvio_shape() {
        assert_eq!(local_key("tt1", 0, 0), "tt1");
        assert_eq!(local_key("tt1", 2, 5), "tt1:2:5");
        // A season-0 special is an episode, not the whole title.
        assert_eq!(local_key("tt1", 0, 3), "tt1:0:3");
    }

    #[test]
    fn remote_timestamps_normalise_to_milliseconds() {
        assert_eq!(to_ms(1_763_000_000), 1_763_000_000_000);
        assert_eq!(to_ms(1_763_000_000_123), 1_763_000_000_123);
        assert_eq!(to_ms(0), 0);
    }

    #[test]
    fn addon_rows_normalise_to_manifest_urls() {
        let row = json!({ "url": "https://example.com/addon/", "enabled": true, "sort_order": 0 });
        assert_eq!(
            remote_addon_url(&row).as_deref(),
            Some("https://example.com/addon")
        );
        assert_eq!(
            remote_addon_url(&json!({ "url": "stremio://a/b/manifest.json" })).as_deref(),
            Some("https://a/b")
        );
        assert_eq!(remote_addon_url(&json!({ "url": "   " })), None);
        assert!(addons_path(2).contains("profile_id=eq.2"));
    }

    #[test]
    fn error_text_is_extracted() {
        let msg = error_from(401, r#"{"message":"Invalid login credentials"}"#);
        assert!(msg.contains("Invalid login credentials"));
    }

    #[test]
    fn sync_base_urls_are_https_or_local() {
        let mut settings = Settings::default();
        assert_eq!(base_url(&settings).unwrap(), DEFAULT_BASE);

        settings.nuvio_base_url = "https://sync.example.com/".into();
        assert_eq!(base_url(&settings).unwrap(), "https://sync.example.com");

        settings.nuvio_base_url = "http://localhost:54321".into();
        assert_eq!(base_url(&settings).unwrap(), "http://localhost:54321");

        settings.nuvio_base_url = "http://127.0.0.1:54321".into();
        assert!(base_url(&settings).is_ok());

        for refused in [
            "http://sync.example.com",
            "http://192.168.1.10:8000",
            "https://user:pass@sync.example.com",
            "https://169.254.169.254",
            "ftp://sync.example.com",
            "not a url",
        ] {
            settings.nuvio_base_url = refused.into();
            assert!(base_url(&settings).is_err(), "{refused} should be refused");
        }
    }
}
