//! Stremio account sync.
//!
//! Talks to the same `api.strem.io` endpoints the official apps use: `login`,
//! `addonCollectionGet`/`addonCollectionPut` and `datastoreGet`/`datastorePut`
//! for the `libraryItem` collection. Pull merges the account's addons and
//! library into the local store; push sends the merged union back, so addons
//! installed here reach the phone and Stremio's addons reach Nuvio on the next
//! pass.
//!
//! Dedupe is by normalised manifest URL everywhere: the same addon on Stremio,
//! Nuvio and this machine is stored once, never three times.
//!
//! ponytail: only the latest watched episode is imported. Stremio's per-episode
//! history is a positional bitfield keyed by Cinemeta's episode order; decode it
//! when every watched badge must cross devices.

use crate::AppState;
use crate::db;
use crate::json::{as_rows, int, text};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const BASE: &str = "https://api.strem.io";
const SESSION_KEY: &str = "stremio";
const LIBRARY_COLLECTION: &str = "libraryItem";
const UA: &str = "Duvy/0.1";

/// One pull/merge/push at a time: two overlapping passes would push the same
/// rows twice and merge each other's half-written state.
static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// ---------------------------------------------------------------------------
// Session + status
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Session {
    pub auth_key: String,
    pub email: String,
    pub user_id: String,
    pub last_sync: i64,
}

impl Session {
    fn signed_in(&self) -> bool {
        !self.auth_key.is_empty()
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub signed_in: bool,
    pub email: String,
    pub last_sync: i64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub addons: i64,
    pub progress: i64,
    pub watched: i64,
    pub library: i64,
    pub pushed: i64,
}

fn stored_session(conn: &Connection) -> Result<Option<Session>, String> {
    let Some(value) = db::read_secret_kv(conn, SESSION_KEY).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    serde_json::from_value(value)
        .map(Some)
        .map_err(|e| format!("the stored Stremio session could not be read: {e}"))
}

pub fn load_session(conn: &Connection) -> Session {
    match stored_session(conn) {
        Ok(session) => session.unwrap_or_default(),
        Err(error) => {
            eprintln!("stremio: {error}");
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

pub fn status(conn: &Connection) -> Status {
    let s = load_session(conn);
    Status {
        signed_in: s.signed_in(),
        email: s.email,
        last_sync: s.last_sync,
    }
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

async fn api(_http: &reqwest::Client, method: &str, body: &Value) -> Result<Value, String> {
    let http = crate::credential_client();
    let response = http
        .post(format!("{BASE}/api/{method}"))
        .header("content-type", "application/json")
        .header("user-agent", UA)
        .json(body)
        .send()
        .await
        .map_err(|e| format!("Stremio: {e}"))?;
    let status = response.status();
    let text = crate::read_capped_text(response, 8 * 1024 * 1024)
        .await
        .unwrap_or_default();
    let parsed: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Stremio: bad response ({status}): {e}"))?;
    if let Some(error) = parsed.get("error").filter(|e| !e.is_null()) {
        let detail = error
            .get("message")
            .or_else(|| error.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("request failed");
        return Err(format!("Stremio: {detail}"));
    }
    if !status.is_success() {
        return Err(format!("Stremio request failed ({status})"));
    }
    Ok(parsed.get("result").cloned().unwrap_or(Value::Null))
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

pub async fn sign_in(state: &AppState, email: &str, password: &str) -> Result<Status, String> {
    // Serialized with syncs: an account switch must not race a push.
    let _sync = SYNC.lock().await;
    let email = email.trim();
    if email.is_empty() || password.is_empty() {
        return Err("Email and password are required.".into());
    }
    let result = api(
        &state.http,
        "login",
        &json!({
            "type": "Login",
            "email": email,
            "password": password,
            "facebook": false,
        }),
    )
    .await?;
    let auth_key = result
        .get("authKey")
        .and_then(Value::as_str)
        .filter(|key| !key.is_empty())
        .ok_or("Stremio login returned no auth key")?;
    let user = result.get("user");
    let session = Session {
        auth_key: auth_key.to_string(),
        email: user
            .and_then(|u| u.get("email"))
            .and_then(Value::as_str)
            .unwrap_or(email)
            .to_string(),
        user_id: user
            .and_then(|u| u.get("_id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        last_sync: 0,
    };
    let conn = state.db.conn();
    // A different account must not inherit (and re-push) the last one's rows.
    let previous = load_session(&conn);
    if previous.signed_in() {
        let same = if !previous.user_id.is_empty() && !session.user_id.is_empty() {
            previous.user_id == session.user_id
        } else {
            previous.email.eq_ignore_ascii_case(&session.email)
        };
        if !same {
            db::clear_history(&conn).map_err(|e| e.to_string())?;
        }
    }
    save_session(&conn, &session)?;
    Ok(status(&conn))
}

pub async fn sign_out(state: &AppState) -> Result<(), String> {
    let _sync = SYNC.lock().await;
    let conn = state.db.conn();
    db::delete_secret_kv(&conn, SESSION_KEY).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Sync
// ---------------------------------------------------------------------------

struct Pulled {
    addons: Vec<Value>,
    library: Vec<Value>,
}

/// The descriptor URL Stremio stores, normalised the way an install is.
fn descriptor_url(row: &Value) -> Option<String> {
    let raw = row
        .get("transportUrl")
        .or_else(|| row.get("transport_url"))
        .and_then(Value::as_str)?;
    let url = crate::addons::normalize_addon_url(raw);
    (!url.is_empty()).then_some(url)
}

/// `metaId:s:e` for an episode, the bare id for a movie.
fn episode_key(meta_id: &str, video_id: &str) -> (String, Option<i64>, Option<i64>) {
    if video_id.is_empty() || video_id == meta_id {
        return (meta_id.to_string(), None, None);
    }
    let parts: Vec<&str> = video_id.split(':').collect();
    if parts.len() >= 3
        && let (Ok(season), Ok(episode)) = (
            parts[parts.len() - 2].parse::<i64>(),
            parts[parts.len() - 1].parse::<i64>(),
        )
        && season >= 0
        && episode > 0
    {
        return (
            format!("{meta_id}:{season}:{episode}"),
            Some(season),
            Some(episode),
        );
    }
    (meta_id.to_string(), None, None)
}

async fn pull(http: &reqwest::Client, key: &str) -> Result<Pulled, String> {
    let collection = api(
        http,
        "addonCollectionGet",
        &json!({ "type": "AddonCollectionGet", "authKey": key, "update": true }),
    )
    .await?;
    // A success without the collection must not read as "no addons": the push
    // would then replace the account's list with this machine's.
    let addons = collection
        .get("addons")
        .and_then(Value::as_array)
        .cloned()
        .ok_or("Stremio returned no addon collection.")?;

    let library = api(
        http,
        "datastoreGet",
        &json!({
            "type": "DatastoreGet",
            "authKey": key,
            "collection": LIBRARY_COLLECTION,
            "ids": [],
            "all": true,
        }),
    )
    .await?;

    Ok(Pulled {
        addons,
        library: as_rows(library),
    })
}

/// Installs addons the account has and this machine does not. Dedupe is by
/// normalised manifest URL, so a second account holding the same addon adds
/// nothing.
fn merge_addons(conn: &Connection, rows: &[Value]) -> Result<i64, String> {
    let mut seen: HashSet<String> = db::list_addon_urls(conn)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|url| crate::addons::normalize_addon_url(&url))
        .collect();
    let mut added = 0;
    for row in rows {
        let Some(url) = descriptor_url(row) else {
            continue;
        };
        if !seen.insert(url.clone()) {
            continue;
        }
        let manifest = row.get("manifest").unwrap_or(&Value::Null);
        let Ok(parsed) = <crate::addons::Manifest as serde::Deserialize>::deserialize(manifest) else {
            continue;
        };
        if parsed.id.trim().is_empty() || parsed.name.trim().is_empty() {
            continue;
        }
        db::upsert_addon(conn, &url, &parsed.id, &parsed.name, manifest)
            .map_err(|e| e.to_string())?;
        let disabled = row
            .get("flags")
            .and_then(|f| f.get("disabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if disabled {
            let _ = db::set_addon_enabled(conn, &url, false);
        }
        added += 1;
    }
    Ok(added)
}

fn merge_library(conn: &Connection, rows: &[Value]) -> Result<(i64, i64, i64), String> {
    let mut library = 0;
    let mut progress = 0;
    let mut watched = 0;
    for row in rows {
        let id = text(row, "_id");
        if id.is_empty() || row.get("removed").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let media_type = match text(row, "type").as_str() {
            "movie" => "movie",
            "series" => "series",
            _ => continue,
        };
        let name = text(row, "name");
        let poster = row.get("poster").and_then(Value::as_str);
        let ctime = time_ms(row.get("_ctime").unwrap_or(&Value::Null));
        let mtime = time_ms(row.get("_mtime").unwrap_or(&Value::Null));

        if !row.get("temp").and_then(Value::as_bool).unwrap_or(false) {
            let inserted = conn
                .execute(
                    "INSERT INTO library (id, media_type, name, poster, background, added_at, meta)
                     VALUES (?1, ?2, ?3, ?4, NULL, ?5, NULL)
                     ON CONFLICT(id) DO NOTHING",
                    params![
                        id,
                        media_type,
                        name,
                        poster,
                        if ctime > 0 { ctime } else { mtime }
                    ],
                )
                .map_err(|e| e.to_string())?;
            library += inserted as i64;
        }

        let Some(state) = row.get("state") else {
            continue;
        };
        let offset = int(state, "timeOffset").max(0);
        let duration = int(state, "duration");
        // A stored playhead past the end would resume beyond the file.
        let offset = if duration > 0 {
            offset.min(duration)
        } else {
            offset
        };
        let video_id = text(state, "video_id");
        let (key, season, episode) = episode_key(&id, &video_id);
        let last_watched = time_ms(state.get("lastWatched").unwrap_or(&Value::Null));
        let updated = if last_watched > 0 {
            last_watched
        } else {
            mtime
        }
        .max(1);

        // A local clear is a tombstone: only a strictly newer playhead revives it.
        let cleared = db::cleared_at(conn, &key).map_err(|e| e.to_string())?;
        if cleared.is_some_and(|at| updated <= at) {
            continue;
        }

        let mut progress_current = false;
        if duration > 0 && offset > 0 {
            let changed = conn
                .execute(
                    "INSERT INTO progress (key, meta_id, media_type, name, poster, background,
                                           season, episode, episode_title, position, duration, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, NULL, ?8, ?9, ?10)
                     ON CONFLICT(key) DO UPDATE SET
                       position = excluded.position,
                       duration = excluded.duration,
                       updated_at = excluded.updated_at,
                       name = CASE WHEN excluded.name = '' THEN progress.name ELSE excluded.name END,
                       poster = COALESCE(excluded.poster, progress.poster),
                       season = COALESCE(excluded.season, progress.season),
                       episode = COALESCE(excluded.episode, progress.episode)
                     WHERE excluded.updated_at >= progress.updated_at",
                    params![
                        key,
                        id,
                        media_type,
                        name,
                        poster,
                        season,
                        episode,
                        offset as f64 / 1000.0,
                        duration as f64 / 1000.0,
                        updated
                    ],
                )
                .map_err(|e| e.to_string())?;
            progress_current = changed > 0;
            progress += 1;
        }

        let times = int(state, "timesWatched");
        let flagged = int(state, "flaggedWatched");
        let finished = duration > 0 && offset.saturating_mul(10) >= duration.saturating_mul(9);
        // A partial playhead is the current state even when the title was
        // finished before. `timesWatched` is per title, not per episode, so a
        // series only counts the current video's own flag.
        let in_progress = duration > 0 && offset > 0 && !finished;
        let marked = if in_progress {
            false
        } else if media_type == "movie" {
            times > 0 || flagged > 0 || finished
        } else {
            // A series without a `video_id` has no episode to blame, so it must
            // not mark the whole show watched.
            season.is_some() && (flagged > 0 || finished)
        };
        if marked {
            conn.execute(
                "INSERT INTO watched (key, meta_id, watched, updated_at) VALUES (?1, ?2, 1, ?3)
                 ON CONFLICT(key) DO UPDATE SET watched = 1, updated_at = excluded.updated_at
                 WHERE excluded.updated_at >= watched.updated_at",
                params![key, id, updated],
            )
            .map_err(|e| e.to_string())?;
            watched += 1;
        } else if progress_current {
            // A partial playhead retires an old mark for the same episode.
            // A newer mark is an explicit local watch; leave it alone.
            conn.execute(
                "DELETE FROM watched WHERE key = ?1 AND updated_at <= ?2",
                params![key, updated],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok((library, progress, watched))
}

fn merge_all(conn: &Connection, pulled: &Pulled) -> Result<SyncReport, String> {
    let (library, progress, watched) = merge_library(conn, &pulled.library)?;
    let report = SyncReport {
        addons: merge_addons(conn, &pulled.addons)?,
        library,
        progress,
        watched,
        ..SyncReport::default()
    };
    Ok(report)
}

pub async fn pull_and_merge(state: &AppState) -> Result<SyncReport, String> {
    let _sync = SYNC.lock().await;
    let session = {
        let conn = state.db.conn();
        load_session(&conn)
    };
    if !session.signed_in() {
        return Err("Sign in to Stremio to sync.".into());
    }
    let pulled = pull(&state.http, &session.auth_key).await?;
    let conn = state.db.conn();
    merge_all(&conn, &pulled)
}

pub async fn sync_now(state: &AppState) -> Result<SyncReport, String> {
    let _sync = SYNC.lock().await;
    let session = {
        let conn = state.db.conn();
        load_session(&conn)
    };
    if !session.signed_in() {
        return Err("Sign in to Stremio to sync.".into());
    }
    let pulled = pull(&state.http, &session.auth_key).await?;
    let mut report = {
        let conn = state.db.conn();
        merge_all(&conn, &pulled)?
    };

    let (addons, library, progress) = {
        let conn = state.db.conn();
        (
            db::list_addons(&conn).map_err(|e| e.to_string())?,
            db::list_library(&conn).map_err(|e| e.to_string())?,
            db::all_progress(&conn).map_err(|e| e.to_string())?,
        )
    };
    let mut pushed = push_addons(&state.http, &session.auth_key, &addons, &pulled.addons).await?;
    pushed += push_library(
        &state.http,
        &session.auth_key,
        &library,
        &progress,
        &pulled.library,
    )
    .await?;
    report.pushed = pushed;

    // Reload before writing back: a sign-out or account switch that landed
    // mid-sync must not be overwritten with this sync's stale session.
    let conn = state.db.conn();
    let current = load_session(&conn);
    if current.auth_key == session.auth_key {
        let mut current = current;
        current.last_sync = db::now();
        save_session(&conn, &current)?;
    }
    Ok(report)
}

/// Pushes the local union without pulling first. Used by `sync_all` after the
/// Nuvio pass so Nuvio's rows reach Stremio in the same sync.
pub async fn push(state: &AppState) -> Result<i64, String> {
    let _sync = SYNC.lock().await;
    let session = {
        let conn = state.db.conn();
        load_session(&conn)
    };
    if !session.signed_in() {
        return Ok(0);
    }
    let pulled = pull(&state.http, &session.auth_key).await?;
    let (addons, library, progress) = {
        let conn = state.db.conn();
        (
            db::list_addons(&conn).map_err(|e| e.to_string())?,
            db::list_library(&conn).map_err(|e| e.to_string())?,
            db::all_progress(&conn).map_err(|e| e.to_string())?,
        )
    };
    let mut pushed = push_addons(&state.http, &session.auth_key, &addons, &pulled.addons).await?;
    pushed += push_library(
        &state.http,
        &session.auth_key,
        &library,
        &progress,
        &pulled.library,
    )
    .await?;
    Ok(pushed)
}

/// Local addons become descriptors; a disabled one is flagged rather than
/// dropped. Remote entries this machine does not have are kept, so a push can
/// never delete them from the account.
fn addon_descriptors(addons: &[db::StoredAddon], remote: &[Value]) -> Vec<Value> {
    let mut by_url: HashMap<String, Value> = HashMap::new();
    for row in remote {
        if let Some(url) = descriptor_url(row) {
            by_url.entry(url).or_insert_with(|| row.clone());
        }
    }

    let mut seen = HashSet::new();
    let mut descriptors = Vec::new();
    for addon in addons {
        let url = crate::addons::normalize_addon_url(&addon.url);
        if url.is_empty() || !seen.insert(url.clone()) || !addon.manifest.is_object() {
            continue;
        }
        let mut descriptor = by_url.remove(&url).unwrap_or_else(|| {
            json!({
                "transportUrl": url,
                "transportName": "http",
                "manifest": addon.manifest.clone(),
                "flags": { "official": false, "protected": false },
            })
        });
        if let Some(object) = descriptor.as_object_mut() {
            object.insert("transportUrl".into(), Value::String(url.clone()));
            object
                .entry("transportName")
                .or_insert_with(|| Value::String("http".into()));
            object.insert("manifest".into(), addon.manifest.clone());
            let flags = object.entry("flags").or_insert_with(|| json!({}));
            if let Some(flags) = flags.as_object_mut() {
                flags.entry("official").or_insert(json!(false));
                flags.entry("protected").or_insert(json!(false));
                flags.insert("disabled".into(), json!(!addon.enabled));
            }
        }
        descriptors.push(descriptor);
    }
    descriptors.extend(by_url.into_values());
    descriptors
}

async fn push_addons(
    http: &reqwest::Client,
    key: &str,
    addons: &[db::StoredAddon],
    remote: &[Value],
) -> Result<i64, String> {
    let descriptors = addon_descriptors(addons, remote);
    if descriptors.is_empty() {
        return Ok(0);
    }
    api(
        http,
        "addonCollectionPut",
        &json!({
            "type": "AddonCollectionPut",
            "authKey": key,
            "addons": descriptors,
        }),
    )
    .await?;
    Ok(descriptors.len() as i64)
}

async fn push_library(
    http: &reqwest::Client,
    key: &str,
    library: &[db::LibraryItem],
    progress: &[db::ProgressItem],
    remote: &[Value],
) -> Result<i64, String> {
    let remote_by_id: HashMap<String, &Value> = remote
        .iter()
        .filter_map(|row| {
            let id = text(row, "_id");
            (!id.is_empty()).then_some((id, row))
        })
        .collect();

    let mut newest: HashMap<String, &db::ProgressItem> = HashMap::new();
    for item in progress {
        newest.entry(item.meta_id.clone()).or_insert(item);
    }

    let mut covered = HashSet::new();
    let mut changes = Vec::new();
    for item in library {
        covered.insert(item.id.clone());
        let remote_row = remote_by_id.get(&item.id).copied();
        let remote_updated = remote_row
            .map(|row| time_ms(row.get("_mtime").unwrap_or(&Value::Null)))
            .unwrap_or(0);
        let progress = newest.get(&item.id).copied();
        // A tombstoned remote row for a title kept here must be revived, even
        // when the remote timestamp is the newer one.
        let remote_tombstoned = remote_row.is_some_and(tombstoned);
        let push = match progress {
            Some(p) => remote_updated <= p.updated_at || remote_tombstoned,
            None => remote_row.is_none() || remote_tombstoned,
        };
        if !push {
            continue;
        }
        changes.push(library_record(
            remote_row,
            LibraryFields {
                in_library: true,
                id: &item.id,
                name: &item.name,
                media_type: &item.media_type,
                poster: item.poster.as_deref(),
                added_at: item.added_at,
            },
            progress,
        ));
    }

    for (id, progress) in newest {
        if covered.contains(&id) {
            continue;
        }
        let remote_row = remote_by_id.get(&id).copied();
        let remote_updated = remote_row
            .map(|row| time_ms(row.get("_mtime").unwrap_or(&Value::Null)))
            .unwrap_or(0);
        if remote_updated > progress.updated_at {
            continue;
        }
        changes.push(library_record(
            remote_row,
            LibraryFields {
                in_library: false,
                id: &id,
                name: &progress.name,
                media_type: &progress.media_type,
                poster: progress.poster.as_deref(),
                added_at: progress.updated_at,
            },
            Some(progress),
        ));
    }

    if changes.is_empty() {
        return Ok(0);
    }
    // A large library would otherwise be one oversized request.
    for chunk in changes.chunks(100) {
        api(
            http,
            "datastorePut",
            &json!({
                "type": "DatastorePut",
                "authKey": key,
                "collection": LIBRARY_COLLECTION,
                "changes": chunk,
            }),
        )
        .await?;
    }
    Ok(changes.len() as i64)
}

/// A remote row the account has removed, or one that was never confirmed.
fn tombstoned(row: &Value) -> bool {
    ["removed", "temp"]
        .iter()
        .any(|key| row.get(*key).and_then(Value::as_bool).unwrap_or(false))
}

struct LibraryFields<'a> {
    in_library: bool,
    id: &'a str,
    name: &'a str,
    media_type: &'a str,
    poster: Option<&'a str>,
    added_at: i64,
}

/// A complete Stremio `LibraryItem`. Remote rows are kept as-is so unknown
/// fields and the original timestamps survive; local-only rows get a full shape
/// the official clients can deserialize.
fn library_record(
    remote: Option<&Value>,
    fields: LibraryFields<'_>,
    progress: Option<&db::ProgressItem>,
) -> Value {
    let LibraryFields {
        in_library,
        id,
        name,
        media_type,
        poster,
        added_at,
    } = fields;
    let mut record = remote.cloned().unwrap_or_else(|| {
        json!({
            "_id": id,
            "name": name,
            "type": media_type,
            "poster": poster,
            "posterShape": "poster",
            "removed": !in_library,
            "temp": !in_library,
            "_ctime": iso8601(added_at),
            "_mtime": iso8601(added_at),
            "state": {
                "timeWatched": 0,
                "timeOffset": 0,
                "overallTimeWatched": 0,
                "timesWatched": 0,
                "flaggedWatched": 0,
                "duration": 0,
                "noNotif": false
            }
        })
    });
    if in_library
        && let Some(object) = record.as_object_mut()
    {
        // A locally kept title must not stay tombstoned on Stremio, even
        // when there is no progress row to revive it with.
        object.insert("removed".into(), Value::Bool(false));
        object.insert("temp".into(), Value::Bool(false));
    }
    let Some(progress) = progress else {
        return record;
    };
    let updated = iso8601(progress.updated_at);
    if let Some(object) = record.as_object_mut() {
        // _mtime is left to the server: rewriting it to the progress time
        // made every sync look "newer" and re-push (and re-count) forever.
        if !progress.name.is_empty() {
            object.insert("name".into(), Value::String(progress.name.clone()));
        }
        if let Some(poster) = &progress.poster {
            object.insert("poster".into(), Value::String(poster.clone()));
        }
        let state = object.entry("state").or_insert_with(|| json!({}));
        if let Some(state) = state.as_object_mut() {
            let offset = (progress.position * 1000.0) as i64;
            let duration = (progress.duration * 1000.0) as i64;
            let previous_last = state
                .get("lastWatched")
                .and_then(Value::as_str)
                .map(str::to_string);
            state.insert("timeOffset".into(), json!(offset));
            state.insert("duration".into(), json!(duration));
            state.insert("timeWatched".into(), json!(offset));
            state.insert("lastWatched".into(), Value::String(updated.clone()));
            if progress.key.starts_with(&format!("{}:", progress.meta_id)) {
                state.insert("video_id".into(), Value::String(progress.key.clone()));
            }
            if duration > 0
                && offset.saturating_mul(10) >= duration.saturating_mul(9)
                && previous_last.as_deref().is_none_or(|prev| !same_second(prev, &updated))
            {
                let times = state
                    .get("timesWatched")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                state.insert("timesWatched".into(), json!(times.saturating_add(1)));
                if progress.media_type == "movie" {
                    state.insert("flaggedWatched".into(), json!(1));
                }
            }
        }
    }
    record
}

// ---------------------------------------------------------------------------
// Timestamps
// ---------------------------------------------------------------------------

/// Stremio stores dates as RFC3339 strings; older payloads use epoch ms.
fn time_ms(value: &Value) -> i64 {
    match value {
        Value::Number(number) => number.as_i64().unwrap_or(0),
        Value::String(text) => parse_iso(text).unwrap_or(0),
        _ => 0,
    }
}

fn parse_iso(text: &str) -> Option<i64> {
    let (date, rest) = text.trim().split_once('T')?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: u32 = date.next()?.parse().ok()?;
    let day: u32 = date.next()?.parse().ok()?;
    let rest = rest.trim_end_matches('Z');
    let mut clock = rest.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let seconds = clock.next()?;
    let (seconds, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    let seconds: i64 = seconds.parse().ok()?;
    let millis: i64 = if fraction.is_empty() {
        0
    } else {
        let digits: String = fraction.chars().take(3).collect();
        format!("{digits:0<3}").parse().ok()?
    };
    // A field out of range is a different instant, not a lenient parse.
    if date.next().is_some()
        || clock.next().is_some()
        || !(1900..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || seconds > 60
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400_000 + (hour * 3600 + minute * 60 + seconds) * 1000 + millis)
}

/// Second-precision compare: remote stamps may carry fractional seconds ours
/// never emits, and a plain string compare would call every one "changed".
fn same_second(a: &str, b: &str) -> bool {
    fn head(s: &str) -> &str {
        let s = s.trim().trim_end_matches('Z');
        match s.split_once('.') {
            Some((head, _)) => head,
            None => s,
        }
    }
    head(a) == head(b)
}

fn iso8601(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let clock = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        clock / 3600,
        (clock % 3600) / 60,
        clock % 60
    )
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = (year - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + day as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cleared_playhead_survives_a_library_pull() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE library (
               id TEXT PRIMARY KEY, media_type TEXT NOT NULL, name TEXT NOT NULL,
               poster TEXT, background TEXT, added_at INTEGER NOT NULL, meta TEXT);
             CREATE TABLE progress (
               key TEXT PRIMARY KEY, meta_id TEXT NOT NULL, media_type TEXT NOT NULL,
               name TEXT NOT NULL, poster TEXT, background TEXT, season INTEGER,
               episode INTEGER, episode_title TEXT, position REAL NOT NULL DEFAULT 0,
               duration REAL NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL);
             CREATE TABLE watched (
               key TEXT PRIMARY KEY, meta_id TEXT NOT NULL,
               watched INTEGER NOT NULL DEFAULT 1, updated_at INTEGER NOT NULL);",
        )
        .unwrap();
        let row = |at: &str| {
            json!({
                "_id": "tt1", "name": "A Show", "type": "series",
                "_mtime": at,
                "state": {
                    "timeOffset": 600_000, "duration": 3_600_000,
                    "lastWatched": at, "video_id": "tt1:1:2"
                }
            })
        };
        let before = iso8601(1_700_000_000_000);
        merge_library(&conn, &[row(&before)]).unwrap();
        db::clear_progress(&conn, "tt1:1:2").unwrap();
        assert!(db::list_continue_watching(&conn).unwrap().is_empty());

        // The pull re-sends the playhead from before the clear.
        merge_library(&conn, &[row(&before)]).unwrap();
        assert!(
            db::list_continue_watching(&conn).unwrap().is_empty(),
            "a cleared card must not come back"
        );

        // Playback after the clear is real progress again.
        merge_library(&conn, &[row(&iso8601(db::now() + 60_000))]).unwrap();
        assert_eq!(db::list_continue_watching(&conn).unwrap().len(), 1);
    }

    #[test]
    fn the_same_addon_on_every_source_stays_one_row() {
        let rows = [
            json!({ "transportUrl": "https://example.com/addon/", "manifest": { "id": "a", "name": "A" } }),
            json!({ "transportUrl": "https://example.com/addon/manifest.json", "manifest": { "id": "a", "name": "A" } }),
            json!({ "transportUrl": "stremio://example.com/addon", "manifest": { "id": "a", "name": "A" } }),
        ];
        let urls: HashSet<String> = rows.iter().filter_map(descriptor_url).collect();
        assert_eq!(urls.len(), 1);
    }

    #[test]
    fn disabled_addons_are_pushed_flagged_and_remote_ones_survive() {
        let addons = vec![db::StoredAddon {
            url: "https://example.com/off".into(),
            addon_id: "off".into(),
            name: "Off".into(),
            manifest: json!({ "id": "off", "name": "Off" }),
            enabled: false,
            position: 0,
        }];
        let remote = vec![json!({
            "transportUrl": "https://remote.example/addon",
            "manifest": { "id": "remote", "name": "Remote" },
        })];
        let descriptors = addon_descriptors(&addons, &remote);
        assert_eq!(descriptors.len(), 2, "the remote-only addon is kept");

        let off = descriptors
            .iter()
            .find(|row| row["transportUrl"] == "https://example.com/off")
            .expect("a disabled addon is still pushed");
        assert_eq!(off["flags"]["disabled"], json!(true));
        assert!(
            descriptors
                .iter()
                .any(|row| row["transportUrl"] == "https://remote.example/addon"),
            "a push must not delete the account's other addons"
        );
    }

    #[test]
    fn series_video_ids_become_episode_keys() {
        assert_eq!(episode_key("tt1", "tt1"), ("tt1".into(), None, None));
        assert_eq!(
            episode_key("tt1", "tt1:2:5"),
            ("tt1:2:5".into(), Some(2), Some(5))
        );
        assert_eq!(episode_key("tt1", ""), ("tt1".into(), None, None));
    }

    #[test]
    fn camel_case_state_imports_progress_and_watched() {
        const T: i64 = 1_793_000_000_000;
        let path = std::env::temp_dir().join(format!("duvy-stremio-{}.db", db::now()));
        let conn = db::open(&path).expect("test database opens");
        let rows = vec![
            json!({
                "_id": "tt1",
                "name": "Film",
                "type": "movie",
                "poster": "poster",
                "removed": false,
                "temp": false,
                "_ctime": "2026-10-01T00:00:00Z",
                "_mtime": "2026-10-02T00:00:00Z",
                "state": {
                    "lastWatched": "2026-10-02T00:00:00Z",
                    "timeWatched": 5_400_000,
                    "timeOffset": 5_400_000,
                    "overallTimeWatched": 5_400_000,
                    "timesWatched": 1,
                    "flaggedWatched": 1,
                    "duration": 5_400_000,
                    "video_id": "tt1",
                    "watched": null,
                    "noNotif": false
                }
            }),
            json!({
                "_id": "tt2",
                "name": "Show",
                "type": "series",
                "removed": false,
                "temp": false,
                "_mtime": "2026-10-03T00:00:00Z",
                "state": {
                    "lastWatched": "2026-10-03T00:00:00Z",
                    "timesWatched": 1,
                    "flaggedWatched": 1,
                    "video_id": "tt2:1:2"
                }
            }),
            json!({
                "_id": "tt3",
                "name": "Rewatch",
                "type": "series",
                "removed": false,
                "temp": false,
                "_mtime": iso8601(T),
                "state": {
                    "lastWatched": iso8601(T),
                    "timesWatched": 4,
                    "flaggedWatched": 0,
                    "timeOffset": 87_000,
                    "duration": 3_000_000,
                    "video_id": "tt3:1:2"
                }
            }),
            json!({
                "_id": "tt4",
                "name": "Film Rewatch",
                "type": "movie",
                "removed": false,
                "temp": false,
                "_mtime": iso8601(T + 1000),
                "state": {
                    "lastWatched": iso8601(T + 1000),
                    "timesWatched": 2,
                    "flaggedWatched": 1,
                    "timeOffset": 1_800_000,
                    "duration": 6_000_000,
                    "video_id": "tt4"
                }
            }),
        ];
        // A previous sync stored the mark at the same instant as the playhead,
        // which hid the title from Continue Watching.
        conn.execute(
            "INSERT INTO watched (key, meta_id, watched, updated_at) VALUES (?1, ?2, 1, ?3)",
            params!["tt3:1:2", "tt3", T],
        )
        .unwrap();
        let (_, progress, watched) = merge_library(&conn, &rows).expect("merge");
        assert_eq!(progress, 3, "a Stremio resume point must become progress");
        assert_eq!(
            watched, 2,
            "only finished or explicitly watched titles count"
        );
        let film = db::get_progress(&conn, "tt1")
            .unwrap()
            .expect("film progress");
        assert_eq!(film.position, 5400.0);
        assert_eq!(film.duration, 5400.0);
        let marks = db::list_watched(&conn).unwrap();
        assert!(marks.contains(&"tt1".to_string()));
        assert!(marks.contains(&"tt2:1:2".to_string()));
        let rewatch_marks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM watched WHERE key = 'tt3:1:2'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rewatch_marks, 0, "a partial rewatch retires the old mark");
        assert!(
            !marks.contains(&"tt4".to_string()),
            "a film rewatch is not watched"
        );
        let continuing: Vec<String> = db::list_continue_watching(&conn)
            .unwrap()
            .into_iter()
            .map(|item| item.key)
            .collect();
        assert!(continuing.contains(&"tt3:1:2".to_string()));
        assert!(continuing.contains(&"tt4".to_string()));
        let listed = db::list_watched_items(&conn).unwrap();
        assert!(
            listed
                .iter()
                .any(|item| item.meta_id == "tt1" && item.name == "Film"),
            "a watched movie must appear in the Watched list"
        );
        assert!(
            listed
                .iter()
                .any(|item| item.meta_id == "tt2" && item.name == "Show"),
            "a watched series must appear in the Watched list"
        );
        assert!(!listed.iter().any(|item| item.meta_id == "tt3"));
        assert!(!listed.iter().any(|item| item.meta_id == "tt4"));
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stremio_dates_round_trip() {
        let ms = 1_793_190_296_000;
        let text = iso8601(ms);
        assert_eq!(text, "2026-10-28T12:24:56Z");
        assert_eq!(parse_iso(&text), Some(ms));
        assert_eq!(parse_iso("2026-10-28T12:24:56.789Z"), Some(ms + 789));
    }

    #[test]
    fn an_out_of_range_stremio_date_is_rejected() {
        for bad in [
            "2026-13-28T12:24:56Z",
            "2026-10-32T12:24:56Z",
            "2026-10-28T24:24:56Z",
            "2026-10-28T12:61:56Z",
            "2026-10-28T12:24:61Z",
            "2026/10/28T12:24:56Z",
            "2026-10-28T12:24:56Z:30",
            "999999999999-10-28T12:24:56Z",
            "not a date",
        ] {
            assert_eq!(parse_iso(bad), None, "{bad} must be rejected");
        }
    }
}
