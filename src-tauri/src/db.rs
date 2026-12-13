//! Local SQLite store: addons, library, watch progress and settings.
//!
//! The store is deliberately small and synchronous. Every query here touches a
//! few hundred rows at most, so a single WAL-mode connection behind a mutex is
//! both simpler and faster than a pool.

use crate::playback_log;
use crate::secret::{self, SecretError};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Db(pub Mutex<Connection>);

impl Db {
    /// A lock a panic cannot brick, the same call `settings::load_cached` makes:
    /// the payload is a connection handle, so a poisoned guard still works.
    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        match self.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                playback_log::mark("database lock was poisoned; continuing");
                poisoned.into_inner()
            }
        }
    }
}

/// Share of a title's duration after which it counts as finished.
pub const FINISHED_AT: f64 = 0.9;

// A second instance holding the file must wait for the lock, not fail.
const PRAGMAS: &str = r#"
PRAGMA busy_timeout = 5000;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA cache_size = -16000;
PRAGMA secure_delete = ON;
PRAGMA mmap_size = 134217728;
PRAGMA temp_store = MEMORY;
"#;

// IF NOT EXISTS throughout: databases written before versioning existed already
// hold these tables and must only be stamped as version 1, not rebuilt.
const V1: &str = r#"
CREATE TABLE IF NOT EXISTS addons (
  url          TEXT PRIMARY KEY,
  addon_id     TEXT NOT NULL,
  name         TEXT NOT NULL,
  manifest     TEXT NOT NULL,
  enabled      INTEGER NOT NULL DEFAULT 1,
  position     INTEGER NOT NULL DEFAULT 0,
  installed_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS library (
  id         TEXT PRIMARY KEY,
  media_type TEXT NOT NULL,
  name       TEXT NOT NULL,
  poster     TEXT,
  background TEXT,
  added_at   INTEGER NOT NULL,
  meta       TEXT
);

CREATE TABLE IF NOT EXISTS progress (
  key           TEXT PRIMARY KEY,
  meta_id       TEXT NOT NULL,
  media_type    TEXT NOT NULL,
  name          TEXT NOT NULL,
  poster        TEXT,
  background    TEXT,
  season        INTEGER,
  episode       INTEGER,
  episode_title TEXT,
  position      REAL NOT NULL DEFAULT 0,
  duration      REAL NOT NULL DEFAULT 0,
  updated_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS watched (
  key        TEXT PRIMARY KEY,
  meta_id    TEXT NOT NULL,
  watched    INTEGER NOT NULL DEFAULT 1,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS people (
  key        TEXT PRIMARY KEY,
  photo      TEXT NOT NULL,
  checked_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_progress_meta ON progress(meta_id);
CREATE INDEX IF NOT EXISTS idx_progress_updated ON progress(updated_at);
CREATE INDEX IF NOT EXISTS idx_watched_meta ON watched(meta_id);
CREATE INDEX IF NOT EXISTS idx_library_added ON library(added_at);
"#;

const V2: &str = r#"
CREATE INDEX IF NOT EXISTS idx_progress_meta_updated ON progress(meta_id, updated_at DESC);
"#;

// Cloud keeps its own tables: Duvy's library, progress and watched rows are
// never mixed with Drive media. Mirrors SlasshyVault's media tree.
const V3: &str = r#"
CREATE TABLE IF NOT EXISTS cloud_folders (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  folder_id TEXT NOT NULL UNIQUE,
  folder_name TEXT NOT NULL,
  auto_scan INTEGER NOT NULL DEFAULT 1,
  last_scanned INTEGER,
  created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS cloud_kv (key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS cloud_index_failures (
  cloud_file_id TEXT PRIMARY KEY,
  file_name TEXT,
  last_error TEXT,
  last_attempt INTEGER
);
CREATE TABLE IF NOT EXISTS cloud_media (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  parent_id INTEGER REFERENCES cloud_media(id) ON DELETE CASCADE,
  file_path TEXT,
  media_type TEXT NOT NULL,
  title TEXT NOT NULL,
  year INTEGER,
  overview TEXT,
  cast_names TEXT,
  director TEXT,
  poster_path TEXT,
  season_number INTEGER,
  episode_number INTEGER,
  episode_title TEXT,
  still_path TEXT,
  duration_seconds REAL,
  resume_position_seconds REAL NOT NULL DEFAULT 0,
  last_watched TEXT,
  tmdb_id INTEGER,
  imdb_id TEXT,
  is_cloud INTEGER NOT NULL DEFAULT 1,
  cloud_file_id TEXT,
  cloud_folder_id TEXT,
  archive_format TEXT,
  parent_zip_id TEXT,
  zip_entry_path TEXT,
  zip_local_header_offset INTEGER,
  zip_data_start_offset INTEGER,
  zip_compressed_size INTEGER,
  zip_uncompressed_size INTEGER,
  zip_crc32 INTEGER,
  zip_compression_method INTEGER,
  file_size_bytes INTEGER,
  ddl_source_id TEXT,
  is_remote_library INTEGER NOT NULL DEFAULT 0,
  indexed_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_cloud_media_identity
  ON cloud_media(cloud_file_id, COALESCE(zip_entry_path, ''));
CREATE INDEX IF NOT EXISTS idx_cloud_media_parent ON cloud_media(parent_id);
CREATE INDEX IF NOT EXISTS idx_cloud_media_title ON cloud_media(title);
CREATE INDEX IF NOT EXISTS idx_cloud_media_watched ON cloud_media(last_watched);
CREATE TABLE IF NOT EXISTS cloud_episode_metadata (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  series_tmdb_id INTEGER NOT NULL,
  season_number INTEGER NOT NULL,
  episode_number INTEGER NOT NULL,
  episode_title TEXT,
  overview TEXT,
  still_path TEXT,
  air_date TEXT,
  vote_average REAL,
  UNIQUE(series_tmdb_id, season_number, episode_number)
);
"#;

// P2: one row per analyzed archive, keyed by its Drive file id.
const V4: &str = r#"
CREATE TABLE IF NOT EXISTS cloud_zip_archives (
  zip_file_id TEXT PRIMARY KEY,
  filename TEXT NOT NULL,
  archive_format TEXT NOT NULL DEFAULT 'zip',
  file_size_bytes INTEGER,
  compression_type TEXT,
  central_dir_offset INTEGER,
  central_dir_size INTEGER,
  total_entries INTEGER NOT NULL DEFAULT 0,
  video_entries INTEGER NOT NULL DEFAULT 0,
  skipped_entries INTEGER NOT NULL DEFAULT 0,
  last_error TEXT,
  last_analyzed INTEGER NOT NULL
);
"#;

// P4: direct-link sources and the download queue.
const V5: &str = r#"
CREATE TABLE IF NOT EXISTS cloud_ddl_sources (
  id TEXT PRIMARY KEY,
  url TEXT NOT NULL,
  filename TEXT,
  file_size INTEGER,
  archive_format TEXT,
  entry_count INTEGER NOT NULL DEFAULT 0,
  video_count INTEGER NOT NULL DEFAULT 0,
  cd_offset INTEGER,
  cd_size INTEGER,
  addon_origin TEXT,
  created_at INTEGER NOT NULL,
  last_verified_at INTEGER,
  is_expired INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS cloud_download_jobs (
  id TEXT PRIMARY KEY,
  media_id INTEGER,
  title TEXT NOT NULL,
  file_name TEXT NOT NULL,
  target_path TEXT NOT NULL,
  status TEXT NOT NULL,
  received_bytes INTEGER NOT NULL DEFAULT 0,
  total_bytes INTEGER NOT NULL DEFAULT 0,
  speed_bytes INTEGER NOT NULL DEFAULT 0,
  error TEXT,
  source_kind TEXT NOT NULL DEFAULT 'drive',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
"#;

const V6: &str = r#"
CREATE TABLE IF NOT EXISTS cloud_notifications (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  is_read INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
"#;

// Both branches shipped a different V7 (scrapers here; main's cloud_local_
// folders, same cloud_media rows sourced from disk, archives remembering
// their path), so databases in the wild sit at version 7 with either schema.
// V7 is the union and V8 repeats it idempotently: a version-7 database of
// either flavour gains whichever tables it is missing, fresh ones no-op.
// Local scrapers: Nuvio-format plugin repositories. The manifest entry JSON
// rides along whole (descriptions, logos, formats); the script body is cached
// beside it so a title lookup never waits on the repository host twice.
const V7: &str = r#"
CREATE TABLE IF NOT EXISTS scraper_repos (
  url          TEXT PRIMARY KEY,
  name         TEXT NOT NULL,
  manifest     TEXT NOT NULL,
  position     INTEGER NOT NULL DEFAULT 0,
  installed_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS scrapers (
  repo_url   TEXT NOT NULL REFERENCES scraper_repos(url) ON DELETE CASCADE,
  id         TEXT NOT NULL,
  entry      TEXT NOT NULL,
  script_url TEXT NOT NULL,
  enabled    INTEGER NOT NULL DEFAULT 1,
  script     TEXT,
  fetched_at INTEGER,
  position   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (repo_url, id)
);
CREATE INDEX IF NOT EXISTS idx_scrapers_repo ON scrapers(repo_url, position);
CREATE TABLE IF NOT EXISTS cloud_local_folders (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  path TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  last_scanned INTEGER,
  created_at INTEGER NOT NULL
);
"#;

const V8: &str = V7;

const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7, V8];

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    crate::owner_only(path);
    let conn = Connection::open(path)?;
    conn.execute_batch(PRAGMAS)?;
    migrate(&conn)?;
    dedupe_addons(&conn)?;
    prune_progress(&conn)?;
    // WAL sidecars carry the same data as the main file; cover them too.
    for suffix in ["-wal", "-shm"] {
        let mut sibling = path.as_os_str().to_os_string();
        sibling.push(suffix);
        let sibling = PathBuf::from(sibling);
        if sibling.exists() {
            crate::owner_only(&sibling);
        }
    }
    Ok(conn)
}

/// Playheads older than a year are noise; watched history is the user's, kept.
/// A finished row stays because the Watched list reads its name and artwork
/// from it, and losing that would leave a bare id on screen.
fn prune_progress(conn: &Connection) -> rusqlite::Result<()> {
    const YEAR_MS: i64 = 365 * 24 * 60 * 60 * 1000;
    conn.execute(
        "DELETE FROM progress
          WHERE updated_at < ?1
            AND NOT (duration > 0 AND position >= duration * ?2)
            AND NOT EXISTS (
              SELECT 1 FROM watched w WHERE w.key = progress.key AND w.watched = 1
            )",
        params![now() - YEAR_MS, FINISHED_AT],
    )?;
    Ok(())
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > MIGRATIONS.len() as i64 {
        // A newer schema opened by an older build: refuse instead of running
        // queries against a shape this build does not know.
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(1),
            Some(format!(
                "database schema version {version} is newer than this build supports ({})",
                MIGRATIONS.len()
            )),
        ));
    }
    if version >= 0
        && (version as usize) < MIGRATIONS.len()
        && let Some(db_path) = conn.path()
    {
        let mut backup = PathBuf::from(db_path);
        backup.set_extension("pre-migration.bak");
        match std::fs::remove_file(&backup) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(1),
                    Some(format!("could not clear the old migration backup: {error}")),
                ));
            }
        }
        conn.execute("VACUUM INTO ?1", params![backup.to_string_lossy()])?;
        crate::owner_only(&backup);
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        if index == MIGRATIONS.len() - 1 {
            // V7 adds a column to the V4 table; a rewound or dev database may
            // already carry it, and ADD COLUMN is not idempotent.
            let has_column = {
                let mut stmt = tx.prepare("PRAGMA table_info(cloud_zip_archives)")?;
                let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
                cols.collect::<rusqlite::Result<Vec<_>>>()?
                    .iter()
                    .any(|col| col == "local_path")
            };
            if !has_column {
                tx.execute(
                    "ALTER TABLE cloud_zip_archives ADD COLUMN local_path TEXT",
                    [],
                )?;
            }
        }
        tx.pragma_update(None, "user_version", index as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Addons
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StoredAddon {
    pub url: String,
    pub addon_id: String,
    pub name: String,
    pub manifest: Value,
    pub enabled: bool,
    pub position: i64,
}

impl StoredAddon {
    fn from_row(row: &rusqlite::Row) -> rusqlite::Result<Self> {
        let url: String = row.get(0)?;
        let manifest: String = row.get(3)?;
        let manifest = match serde_json::from_str(&manifest) {
            Ok(value) => value,
            Err(_) => {
                eprintln!("[addons] corrupt manifest for {}", crate::redact::url(&url));
                Value::Null
            }
        };
        Ok(Self {
            url,
            addon_id: row.get(1)?,
            name: row.get(2)?,
            manifest,
            enabled: row.get::<_, i64>(4)? != 0,
            position: row.get(5)?,
        })
    }
}

pub fn list_addons(conn: &Connection) -> rusqlite::Result<Vec<StoredAddon>> {
    let mut stmt = conn.prepare(
        "SELECT url, addon_id, name, manifest, enabled, position FROM addons ORDER BY position, name",
    )?;
    let rows = stmt.query_map([], StoredAddon::from_row)?;
    rows.collect()
}

/// Just the URLs: dedupe and lookup work has no use for the parsed manifest.
pub fn list_addon_urls(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT url FROM addons ORDER BY position, name")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    rows.collect()
}

/// Same addon, other spelling: host (www stripped) + manifest id + version.
/// Catches copies whose URLs differ beyond scheme/port/www, e.g. a reinstall
/// under a fresh config path on the same host.
fn addon_identity_key(url: &str, addon_id: &str, manifest: &Value) -> Option<String> {
    let addon_id = addon_id.trim().to_lowercase();
    if addon_id.is_empty() {
        return None;
    }
    let host = url::Url::parse(url).ok()?.host_str()?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let version = manifest.get("version").and_then(Value::as_str).unwrap_or("");
    Some(format!("{host}|{addon_id}|{version}"))
}

/// The stored URL for this addon's identity, when a variant spelling of it
/// (http/https, www, default port) is already installed.
fn existing_addon_url(
    conn: &Connection,
    normalized: &str,
    addon_id: &str,
    manifest: &Value,
) -> Option<String> {
    let key = crate::addons::addon_dedupe_key(normalized);
    let existing = list_addons(conn).ok()?;
    if let Some(found) = existing
        .iter()
        .find(|a| crate::addons::addon_dedupe_key(&a.url) == key)
    {
        return Some(found.url.clone());
    }
    let identity = addon_identity_key(normalized, addon_id, manifest)?;
    existing
        .iter()
        .find(|a| addon_identity_key(&a.url, &a.addon_id, &a.manifest).as_deref() == Some(&identity))
        .map(|a| a.url.clone())
}

/// Merge rows a variant spelling slipped in before dedupe existed: the
/// earliest position wins, later copies are deleted.
pub fn dedupe_addons(conn: &Connection) -> rusqlite::Result<()> {
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut seen_identities: HashSet<String> = HashSet::new();
    for addon in list_addons(conn)? {
        let url_fresh = seen_urls.insert(crate::addons::addon_dedupe_key(&addon.url));
        let identity_fresh = addon_identity_key(&addon.url, &addon.addon_id, &addon.manifest)
            .map_or(true, |key| seen_identities.insert(key));
        if !url_fresh || !identity_fresh {
            conn.execute(
                "DELETE FROM addons WHERE url = ?1",
                params![addon.url],
            )?;
        }
    }
    Ok(())
}

pub fn upsert_addon(
    conn: &Connection,
    url: &str,
    addon_id: &str,
    name: &str,
    manifest: &Value,
) -> rusqlite::Result<()> {
    // One entry per addon: a variant spelling updates the row already
    // stored (keeping its position and toggle) instead of adding another.
    let stored_url =
        existing_addon_url(conn, url, addon_id, manifest).unwrap_or_else(|| url.to_string());
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM addons",
        [],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO addons (url, addon_id, name, manifest, enabled, position, installed_at)
         VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)
         ON CONFLICT(url) DO UPDATE SET addon_id = ?2, name = ?3, manifest = ?4",
        params![
            stored_url,
            addon_id,
            name,
            serde_json::to_string(manifest).unwrap_or_default(),
            position,
            now()
        ],
    )?;
    Ok(())
}

/// The row an install landed on: a variant spelling merges onto the stored
/// URL, so an exact-URL lookup for the new spelling misses it.
pub fn find_addon_matching(
    conn: &Connection,
    url: &str,
    addon_id: &str,
    manifest: &Value,
) -> Option<StoredAddon> {
    let stored = existing_addon_url(conn, url, addon_id, manifest)?;
    list_addons(conn).ok()?.into_iter().find(|a| a.url == stored)
}

pub fn remove_addon(conn: &Connection, url: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM addons WHERE url = ?1", params![url])?;
    Ok(())
}

pub fn set_addon_enabled(conn: &Connection, url: &str, enabled: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE addons SET enabled = ?2 WHERE url = ?1",
        params![url, enabled as i64],
    )?;
    Ok(())
}

/// Swap an addon with its neighbour. Positions are flattened to row order first
/// so rows that share a value still move exactly one step.
pub fn move_addon(conn: &Connection, url: &str, delta: i32) -> rusqlite::Result<()> {
    // Only the urls are needed here: parsing every manifest would be wasted work.
    let urls = list_addon_urls(conn)?;
    let Some(index) = urls.iter().position(|u| u == url) else {
        return Ok(());
    };
    let target = index as i64 + delta as i64;
    if delta == 0 || target < 0 || target as usize >= urls.len() {
        return Ok(());
    }
    let target = target as usize;
    let tx = conn.unchecked_transaction()?;
    for (slot, addon_url) in urls.iter().enumerate() {
        tx.execute(
            "UPDATE addons SET position = ?2 WHERE url = ?1",
            params![addon_url, slot as i64],
        )?;
    }
    tx.execute(
        "UPDATE addons SET position = ?2 WHERE url = ?1",
        params![urls[index], target as i64],
    )?;
    tx.execute(
        "UPDATE addons SET position = ?2 WHERE url = ?1",
        params![urls[target], index as i64],
    )?;
    tx.commit()
}

// ---------------------------------------------------------------------------
// Local scrapers
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StoredScraperRepo {
    pub url: String,
    pub name: String,
    pub manifest: Value,
    pub position: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StoredScraper {
    pub repo_url: String,
    pub id: String,
    pub entry: Value,
    pub script_url: String,
    pub enabled: bool,
    pub script: Option<String>,
    pub fetched_at: Option<i64>,
    pub position: i64,
}

fn stored_scraper_from_row(row: &rusqlite::Row) -> rusqlite::Result<StoredScraper> {
    let repo_url: String = row.get(0)?;
    let entry: String = row.get(2)?;
    let entry = serde_json::from_str(&entry).unwrap_or_else(|_| {
        eprintln!("[scrapers] corrupt entry for {}", crate::redact::url(&repo_url));
        Value::Null
    });
    Ok(StoredScraper {
        repo_url,
        id: row.get(1)?,
        entry,
        script_url: row.get(3)?,
        enabled: row.get::<_, i64>(4)? != 0,
        script: row.get(5)?,
        fetched_at: row.get(6)?,
        position: row.get(7)?,
    })
}

const SCRAPER_SELECT: &str =
    "SELECT repo_url, id, entry, script_url, enabled, script, fetched_at, position FROM scrapers";

/// Repositories in install order, each with its scrapers in manifest order.
pub fn list_scraper_repos(
    conn: &Connection,
) -> rusqlite::Result<Vec<(StoredScraperRepo, Vec<StoredScraper>)>> {
    let mut repo_rows = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT url, name, manifest, position FROM scraper_repos ORDER BY position, name",
        )?;
        let rows = stmt.query_map([], |row| {
            let url: String = row.get(0)?;
            let manifest: String = row.get(2)?;
            let manifest = serde_json::from_str(&manifest).unwrap_or_else(|_| {
                eprintln!("[scrapers] corrupt manifest for {}", crate::redact::url(&url));
                Value::Null
            });
            Ok(StoredScraperRepo {
                url,
                name: row.get(1)?,
                manifest,
                position: row.get(3)?,
            })
        })?;
        for row in rows {
            repo_rows.push(row?);
        }
    }
    let mut repos = Vec::new();
    for repo in repo_rows {
        let mut stmt =
            conn.prepare(&format!("{SCRAPER_SELECT} WHERE repo_url = ?1 ORDER BY position, id"))?;
        let rows = stmt.query_map(params![repo.url], stored_scraper_from_row)?;
        let mut found = Vec::new();
        for row in rows {
            found.push(row?);
        }
        repos.push((repo, found));
    }
    Ok(repos)
}

pub fn get_scraper(
    conn: &Connection,
    repo_url: &str,
    id: &str,
) -> rusqlite::Result<Option<StoredScraper>> {
    conn.query_row(
        &format!("{SCRAPER_SELECT} WHERE repo_url = ?1 AND id = ?2"),
        params![repo_url, id],
        stored_scraper_from_row,
    )
    .optional()
}

/// Install or refresh one repository. An existing scraper keeps its on/off
/// choice, and its cached script survives while the script URL is unchanged.
pub fn upsert_scraper_repo(
    conn: &Connection,
    url: &str,
    name: &str,
    manifest: &Value,
    entries: &[(Value, String, bool)],
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let position: i64 = tx.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM scraper_repos",
        [],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO scraper_repos (url, name, manifest, position, installed_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(url) DO UPDATE SET name = ?2, manifest = ?3",
        params![url, name, serde_json::to_string(manifest).unwrap_or_default(), position, now()],
    )?;
    let mut kept: Vec<String> = Vec::new();
    for (slot, (entry, script_url, manifest_enabled)) in entries.iter().enumerate() {
        let id = entry.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            continue;
        }
        kept.push(id.clone());
        // The manifest entry replaces the stored one wholesale, so carry the
        // user's picker-section assignment over: it is ours, not the repo's.
        let mut owned = entry.clone();
        if let Ok(Some(existing)) = tx
            .query_row(
                "SELECT entry FROM scrapers WHERE repo_url = ?1 AND id = ?2",
                params![url, id],
                |row| row.get::<_, String>(0),
            )
            .optional()
        {
            if let Ok(old) = serde_json::from_str::<Value>(&existing) {
                if let Some(group) = old.get("pickerGroup").and_then(Value::as_str) {
                    if owned.is_object() {
                        owned["pickerGroup"] = Value::String(group.to_string());
                    }
                }
            }
        }
        tx.execute(
            "INSERT INTO scrapers (repo_url, id, entry, script_url, enabled, script, fetched_at, position)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6)
             ON CONFLICT(repo_url, id) DO UPDATE SET
               entry = ?3,
               script_url = ?4,
               position = ?6,
               script = CASE WHEN scrapers.script_url = ?4 THEN scrapers.script ELSE NULL END,
               fetched_at = CASE WHEN scrapers.script_url = ?4 THEN scrapers.fetched_at ELSE NULL END",
            params![
                url,
                id,
                serde_json::to_string(&owned).unwrap_or_default(),
                script_url,
                *manifest_enabled as i64,
                slot as i64,
            ],
        )?;
    }
    // Entries the refreshed manifest no longer carries leave with it.
    tx.execute(
        "DELETE FROM scrapers WHERE repo_url = ?1 AND id NOT IN (SELECT value FROM json_each(?2))",
        params![url, serde_json::to_string(&kept).unwrap_or_else(|_| "[]".into())],
    )?;
    tx.commit()
}

pub fn remove_scraper_repo(conn: &Connection, url: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM scrapers WHERE repo_url = ?1", params![url])?;
    conn.execute("DELETE FROM scraper_repos WHERE url = ?1", params![url])?;
    Ok(())
}

pub fn set_scraper_enabled(conn: &Connection, repo_url: &str, id: &str, enabled: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE scrapers SET enabled = ?3 WHERE repo_url = ?1 AND id = ?2",
        params![repo_url, id, enabled as i64],
    )?;
    Ok(())
}

/// The user's picker-section assignment for one scraper, kept in its entry
/// JSON alongside the manifest fields. `None` removes it (repository group).
pub fn set_scraper_group(
    conn: &Connection,
    repo_url: &str,
    id: &str,
    group: Option<&str>,
) -> rusqlite::Result<()> {
    let mut entry = get_scraper(conn, repo_url, id)?
        .map(|stored| stored.entry)
        .unwrap_or(Value::Null);
    match group {
        Some(group) => {
            if !entry.is_object() {
                entry = serde_json::json!({});
            }
            entry["pickerGroup"] = Value::String(group.to_string());
        }
        None => {
            if let Some(object) = entry.as_object_mut() {
                object.remove("pickerGroup");
            }
        }
    }
    conn.execute(
        "UPDATE scrapers SET entry = ?3 WHERE repo_url = ?1 AND id = ?2",
        params![repo_url, id, serde_json::to_string(&entry).unwrap_or_default()],
    )?;
    Ok(())
}

pub fn set_scraper_script(
    conn: &Connection,
    repo_url: &str,
    id: &str,
    script: &str,
    fetched_at: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE scrapers SET script = ?3, fetched_at = ?4 WHERE repo_url = ?1 AND id = ?2",
        params![repo_url, id, script, fetched_at],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Library
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub id: String,
    #[serde(rename = "type")]
    pub media_type: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub added_at: i64,
    pub meta: Option<Value>,
}

pub fn list_library(conn: &Connection) -> rusqlite::Result<Vec<LibraryItem>> {
    // `meta` is write-only: nothing reads it back, so the blob stays in the row.
    let mut stmt = conn.prepare(
        "SELECT id, media_type, name, poster, background, added_at
         FROM library ORDER BY added_at DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(LibraryItem {
            id: row.get(0)?,
            media_type: row.get(1)?,
            name: row.get(2)?,
            poster: row.get(3)?,
            background: row.get(4)?,
            added_at: row.get(5)?,
            meta: None,
        })
    })?;
    rows.collect()
}

pub fn add_to_library(conn: &Connection, item: &LibraryItem) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO library (id, media_type, name, poster, background, added_at, meta)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
           name = ?3, media_type = ?2, added_at = ?6,
           poster = COALESCE(excluded.poster, poster),
           background = COALESCE(excluded.background, background),
           meta = COALESCE(excluded.meta, meta)",
        params![
            item.id,
            item.media_type,
            item.name,
            item.poster,
            item.background,
            now(),
            item.meta.as_ref().map(|m| m.to_string())
        ],
    )?;
    Ok(())
}

pub fn remove_from_library(conn: &Connection, id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM library WHERE id = ?1", params![id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProgressItem {
    pub key: String,
    pub meta_id: String,
    #[serde(rename = "type")]
    pub media_type: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub episode_title: Option<String>,
    pub position: f64,
    pub duration: f64,
    pub updated_at: i64,
}

impl ProgressItem {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            key: row.get(0)?,
            meta_id: row.get(1)?,
            media_type: row.get(2)?,
            name: row.get(3)?,
            poster: row.get(4)?,
            background: row.get(5)?,
            season: row.get(6)?,
            episode: row.get(7)?,
            episode_title: row.get(8)?,
            position: row.get(9)?,
            duration: row.get(10)?,
            updated_at: row.get(11)?,
        })
    }
}

pub fn list_progress(conn: &Connection) -> rusqlite::Result<Vec<ProgressItem>> {
    let mut stmt = conn.prepare(
        "SELECT key, meta_id, media_type, name, poster, background, season, episode,
                episode_title, position, duration, updated_at
         FROM progress
         WHERE duration > 0 AND position > 5
         ORDER BY updated_at DESC LIMIT 60",
    )?;
    let rows = stmt.query_map([], ProgressItem::from_row)?;
    rows.collect()
}

/// Every progress row, newest first. Sync needs the full set, not the 60 the
/// Continue Watching row shows.
pub fn all_progress(conn: &Connection) -> rusqlite::Result<Vec<ProgressItem>> {
    let mut stmt = conn.prepare(
        "SELECT key, meta_id, media_type, name, poster, background, season, episode,
                episode_title, position, duration, updated_at
         FROM progress ORDER BY updated_at DESC",
    )?;
    let rows = stmt.query_map([], ProgressItem::from_row)?;
    rows.collect()
}

/// One card per title for the home screen: the newest episode for the title,
/// unless that one is finished. Anything marked watched, or played past 90%,
/// belongs in the Watched list.
pub fn list_continue_watching(conn: &Connection) -> rusqlite::Result<Vec<ProgressItem>> {
    let mut stmt = conn.prepare(
        "SELECT key, meta_id, media_type, name, poster, background, season, episode,
                episode_title, position, duration, updated_at
         FROM (
           SELECT progress.*,
                  ROW_NUMBER() OVER (
             PARTITION BY meta_id ORDER BY updated_at DESC, season DESC, episode DESC, key DESC
           ) AS rn
           FROM progress
           WHERE duration > 0
         )
         -- The newest row is picked first: excluding finished rows before the
         -- ranking would promote an older episode and move the card backwards.
         WHERE rn = 1
           AND position > 5
           AND position < duration * ?1
           -- Only a finished mark newer than the position hides the title.
           -- One left over from an earlier run must not outrank playback
           -- that happened after it.
           AND key NOT IN (
             SELECT w.key FROM watched w
             JOIN progress p ON p.key = w.key
             WHERE w.watched = 1 AND w.updated_at > p.updated_at
           )
         ORDER BY updated_at DESC, season DESC, episode DESC, key DESC
         LIMIT 30",
    )?;
    let rows = stmt.query_map(params![FINISHED_AT], ProgressItem::from_row)?;
    rows.collect()
}

#[allow(dead_code)] // no command reads one row back any more; tests/sync do
pub fn get_progress(conn: &Connection, key: &str) -> rusqlite::Result<Option<ProgressItem>> {
    conn.query_row(
        "SELECT key, meta_id, media_type, name, poster, background, season, episode,
                episode_title, position, duration, updated_at
         FROM progress WHERE key = ?1",
        params![key],
        ProgressItem::from_row,
    )
    .optional()
}

#[cfg(test)]
pub fn save_progress(conn: &Connection, p: &ProgressItem) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    write_progress(&tx, p)?;
    tx.commit()
}

/// One transaction for the ticker: the watched mark and the playhead together.
pub fn save_playback(conn: &Connection, p: &ProgressItem, watched: bool) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    if watched {
        mark_watched(&tx, &p.key, &p.meta_id)?;
    } else {
        // A whole-show mark from the card menu has to go too: it carries the
        // meta id as its key, so the per-episode delete in write_progress
        // never reaches it.
        unwatch(&tx, &p.meta_id, &p.meta_id)?;
    }
    write_progress(&tx, p)?;
    tx.commit()
}

fn write_progress(conn: &Connection, p: &ProgressItem) -> rusqlite::Result<()> {
    // NaN would bind as NULL against NOT NULL columns; negative values are
    // meaningless. Normalize before anything reads these numbers.
    let duration = if p.duration.is_finite() && p.duration > 0.0 {
        p.duration
    } else {
        0.0
    };
    let position = if !p.position.is_finite() || p.position <= 0.0 {
        0.0
    } else if duration > 0.0 {
        // Container metadata can report a duration shorter than the playhead.
        p.position.min(duration)
    } else {
        p.position
    };
    // A caller that stamped the row keeps its stamp; the ticker passes its own.
    let updated_at = if p.updated_at > 0 { p.updated_at } else { now() };
    conn.execute(
        "INSERT INTO progress (key, meta_id, media_type, name, poster, background, season,
                               episode, episode_title, position, duration, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(key) DO UPDATE SET
           meta_id = ?2, media_type = ?3, name = ?4, poster = ?5, background = ?6,
           season = ?7, episode = ?8, episode_title = ?9, position = ?10,
           duration = ?11, updated_at = ?12",
        params![
            p.key,
            p.meta_id,
            p.media_type,
            p.name,
            p.poster,
            p.background,
            p.season,
            p.episode,
            p.episode_title,
            position,
            duration,
            updated_at
        ],
    )?;
    // A position short of the end means the title is being watched again, so a
    // finished mark from an earlier run no longer applies. A tombstone keeps
    // that decision through a later sync.
    if duration > 0.0 && position < duration * FINISHED_AT {
        unwatch(conn, &p.key, &p.meta_id)?;
    }
    Ok(())
}

pub fn clear_progress(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    // The mark and the playhead both leave tombstones, not holes: the next
    // Stremio, Nuvio or Trakt pull would otherwise put the remote rows back.
    let meta_id: Option<String> = match tx
        .query_row("SELECT meta_id FROM progress WHERE key = ?1", params![key], |row| {
            row.get(0)
        })
        .optional()?
    {
        Some(meta_id) => Some(meta_id),
        None => tx
            .query_row("SELECT meta_id FROM watched WHERE key = ?1", params![key], |row| {
                row.get(0)
            })
            .optional()?,
    };
    if let Some(meta_id) = meta_id {
        // A watched row can arrive without a playhead, so the tombstone is
        // inserted rather than only updated.
        let (season, episode) = episode_of(key);
        tx.execute(
            "INSERT INTO progress (key, meta_id, media_type, name, season, episode,
                                   position, duration, updated_at)
             VALUES (?1, ?2, ?3, ?2, ?4, ?5, 0, 0, ?6)
             ON CONFLICT(key) DO UPDATE SET
               position = 0, duration = 0, episode_title = NULL, updated_at = ?6",
            params![
                key,
                meta_id,
                if season.is_some() { "series" } else { "movie" },
                season,
                episode,
                now()
            ],
        )?;
        unwatch(&tx, key, &meta_id)?;
    }
    tx.commit()
}

/// When a local clear tombstoned `key`, so a pull can tell how old a remote
/// row must be before it is allowed to bring the title back.
pub fn cleared_at(conn: &Connection, key: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT updated_at FROM progress WHERE key = ?1 AND duration <= 0",
        params![key],
        |row| row.get(0),
    )
    .optional()
}

/// Drops watching history only. Library, addons, settings and people stay, so
/// switching Nuvio profile or account starts from a clean slate.
pub fn clear_history(conn: &Connection) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM progress", [])?;
    tx.execute("DELETE FROM watched", [])?;
    tx.commit()
}

/// Progress rows that arrived from the account with nothing but an id, one
/// entry per title so a 40-episode show costs one lookup instead of forty.
pub fn progress_missing_meta(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT meta_id, media_type FROM progress
         WHERE meta_id LIKE 'tt%'
           AND (name IS NULL OR name = '' OR name LIKE 'tt%'
                OR poster IS NULL OR poster = '')
         GROUP BY meta_id
         ORDER BY MAX(updated_at) DESC LIMIT 40",
    )?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

/// Patch the identity of every row of a title without touching playheads.
pub fn set_progress_meta(
    conn: &Connection,
    meta_id: &str,
    name: &str,
    poster: Option<&str>,
    background: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE progress
         SET name = CASE WHEN name IS NULL OR name = '' OR name LIKE 'tt%' THEN ?2 ELSE name END,
             poster = COALESCE(NULLIF(poster, ''), ?3),
             background = COALESCE(NULLIF(background, ''), ?4)
         WHERE meta_id = ?1",
        params![meta_id, name, poster, background],
    )?;
    Ok(())
}

/// One title can arrive under two ids: the IMDb one addons stream and the TMDB
/// one a list row carried. Fold the stale id's rows onto the real one.
pub fn adopt_meta(conn: &Connection, stale: &str, real: &str) -> rusqlite::Result<()> {
    if stale == real || !stale.starts_with("tmdb:") || !real.starts_with("tt") {
        return Ok(());
    }
    // Nothing to fold in the common case, so skip the write transaction.
    let present: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM progress WHERE meta_id = ?1)
             OR EXISTS (SELECT 1 FROM watched WHERE meta_id = ?1)
             OR EXISTS (SELECT 1 FROM library WHERE id = ?1)",
        params![stale],
        |row| row.get(0),
    )?;
    if !present {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO progress (key, meta_id, media_type, name, poster, background, season,
                               episode, episode_title, position, duration, updated_at)
         SELECT ?2 || substr(key, length(?1) + 1), ?2, media_type, name, poster, background,
                season, episode, episode_title, position, duration, updated_at
         FROM progress WHERE meta_id = ?1
         ON CONFLICT(key) DO UPDATE SET
           meta_id = ?2, media_type = excluded.media_type, name = excluded.name,
           poster = excluded.poster, background = excluded.background, season = excluded.season,
           episode = excluded.episode, episode_title = excluded.episode_title,
           position = excluded.position, duration = excluded.duration,
           updated_at = excluded.updated_at
         -- A tie goes to the real playhead, not the zero-duration placeholder.
         WHERE excluded.updated_at > progress.updated_at
            OR (excluded.updated_at = progress.updated_at
                AND excluded.duration > progress.duration)",
        params![stale, real],
    )?;
    tx.execute("DELETE FROM progress WHERE meta_id = ?1", params![stale])?;
    tx.execute(
        "INSERT INTO watched (key, meta_id, watched, updated_at)
         SELECT ?2 || substr(key, length(?1) + 1), ?2, watched, updated_at
         FROM watched WHERE meta_id = ?1
         ON CONFLICT(key) DO UPDATE SET
           meta_id = ?2, watched = excluded.watched, updated_at = excluded.updated_at
         -- A tie goes to the mark; a tombstone only blocks an older remote one.
         WHERE excluded.updated_at > watched.updated_at
            OR (excluded.updated_at = watched.updated_at
                AND excluded.watched > watched.watched)",
        params![stale, real],
    )?;
    tx.execute("DELETE FROM watched WHERE meta_id = ?1", params![stale])?;
    tx.execute("UPDATE OR IGNORE library SET id = ?2 WHERE id = ?1", params![stale, real])?;
    tx.execute("DELETE FROM library WHERE id = ?1", params![stale])?;
    tx.commit()
}

/// Library rows that arrived from the account with nothing but an id.
pub fn library_missing_meta(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT id, media_type FROM library
         WHERE id LIKE 'tt%'
           AND (name IS NULL OR name = '' OR name LIKE 'tt%'
                OR poster IS NULL OR poster = '')
         ORDER BY added_at DESC LIMIT 40",
    )?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

pub fn set_library_meta(
    conn: &Connection,
    id: &str,
    name: &str,
    poster: Option<&str>,
    background: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE library
         SET name = CASE WHEN name IS NULL OR name = '' OR name LIKE 'tt%' THEN ?2 ELSE name END,
             poster = COALESCE(NULLIF(poster, ''), ?3),
             background = COALESCE(NULLIF(background, ''), ?4)
         WHERE id = ?1",
        params![id, name, poster, background],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Watched
// ---------------------------------------------------------------------------

pub fn set_watched(
    conn: &Connection,
    key: &str,
    meta_id: &str,
    watched: bool,
) -> rusqlite::Result<()> {
    if watched {
        let tx = conn.unchecked_transaction()?;
        mark_watched(&tx, key, meta_id)?;
        tx.commit()?;
    } else {
        // The mark goes either way; the playhead only when it is what made the
        // title count as watched, so unmarking keeps the resume point.
        let tx = conn.unchecked_transaction()?;
        unwatch(&tx, key, meta_id)?;
        tx.execute(
            "DELETE FROM progress WHERE key = ?1
               AND duration > 0 AND position >= duration * ?2",
            params![key, FINISHED_AT],
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// Clearing a mark leaves a tombstone rather than a hole, so an older remote
/// mark cannot resurrect the title on the next sync.
fn unwatch(conn: &Connection, key: &str, meta_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO watched (key, meta_id, watched, updated_at) VALUES (?1, ?2, 0, ?3)
         ON CONFLICT(key) DO UPDATE SET watched = 0, updated_at = ?3",
        params![key, meta_id, now()],
    )?;
    Ok(())
}

/// Every explicit mark for one title, keyed per episode. `list_watched_items`
/// collapses to one row per title for history; episode ticks need them all.
pub fn list_watched_marks(
    conn: &Connection,
    meta_id: &str,
) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut stmt =
        conn.prepare("SELECT key, updated_at FROM watched WHERE watched = 1 AND meta_id = ?1")?;
    let rows = stmt.query_map(params![meta_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

/// Every explicit mark, per episode. `list_watched_items` collapses to one row
/// per title, which hides the earlier finished episodes of a show.
pub fn all_watched_keys(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT key FROM watched WHERE watched = 1")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// `metaId`, or `metaId:season:episode` for an episode. Ids may contain colons.
fn episode_of(key: &str) -> (Option<i64>, Option<i64>) {
    let parts: Vec<&str> = key.rsplitn(3, ':').collect();
    if parts.len() == 3
        && let (Ok(episode), Ok(season)) = (parts[0].parse(), parts[1].parse())
    {
        return (Some(season), Some(episode));
    }
    (None, None)
}

fn mark_watched(conn: &Connection, key: &str, meta_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO watched (key, meta_id, watched, updated_at) VALUES (?1, ?2, 1, ?3)
         ON CONFLICT(key) DO UPDATE SET meta_id = ?2, watched = 1, updated_at = ?3",
        params![key, meta_id, now()],
    )?;
    // A mark with no playhead still needs a row to borrow a name and art from,
    // and to be repaired later. Zero duration keeps it out of every list.
    let (season, episode) = episode_of(key);
    // A whole-show key has no episode suffix to infer the type from; borrow
    // it from the library (or any existing progress row) instead.
    let media_type: String = conn
        .query_row(
            "SELECT media_type FROM library WHERE id = ?1 AND media_type <> ''",
            params![meta_id],
            |r| r.get(0),
        )
        .optional()?
        .or_else(|| {
            conn.query_row(
                "SELECT media_type FROM progress WHERE meta_id = ?1 AND media_type <> '' \
                 ORDER BY updated_at DESC LIMIT 1",
                params![meta_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
        })
        .unwrap_or_else(|| if season.is_some() { "series" } else { "movie" }.into());
    conn.execute(
        "INSERT INTO progress (key, meta_id, media_type, name, season, episode,
                               position, duration, updated_at)
         VALUES (?1, ?2, ?3, ?2, ?4, ?5, 0, 0, ?6)
         ON CONFLICT(key) DO NOTHING",
        params![key, meta_id, media_type, season, episode, now()],
    )?;
    Ok(())
}

#[cfg(test)]
pub fn list_watched(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT key FROM watched WHERE watched = 1")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WatchedItem {
    /// The exact episode or movie key the mark belongs to.
    pub key: String,
    pub meta_id: String,
    #[serde(rename = "type")]
    pub media_type: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub watched_at: i64,
}

/// Everything already finished, one row per title: the account's explicit
/// watched marks plus anything played past 90%. Titles that only ever existed
/// as an id in the account borrow their name and artwork from the library.
pub fn list_watched_items(conn: &Connection) -> rusqlite::Result<Vec<WatchedItem>> {
    let mut stmt = conn.prepare(
        "WITH marks AS (
           SELECT w.key, w.meta_id, w.updated_at AS at, p.season, p.episode FROM watched w
           LEFT JOIN progress p ON p.key = w.key
           WHERE w.watched = 1
             -- Playback after a mark means the title is being watched again,
             -- so the completed entry has to go.
             AND NOT EXISTS (
               SELECT 1 FROM progress p
               WHERE p.key = w.key
                 AND p.duration > 0
                 AND p.position < p.duration * ?1
                 AND p.updated_at > w.updated_at
             )
           UNION ALL
           SELECT key, meta_id, updated_at, season, episode FROM progress
           WHERE duration > 0 AND position >= duration * ?1
         ),
         newest AS (
           SELECT key, meta_id, at FROM (
             SELECT key, meta_id, at,
                    ROW_NUMBER() OVER (
                      PARTITION BY meta_id
                      ORDER BY at DESC, season DESC, episode DESC, key DESC
                    ) AS rn
             FROM marks
           ) WHERE rn = 1
         )
         SELECT n.meta_id, n.key, n.at,
                COALESCE(p.media_type, b.media_type, 'movie'),
                COALESCE(NULLIF(p.name, ''), NULLIF(b.name, ''), n.meta_id),
                COALESCE(p.poster, b.poster),
                COALESCE(p.background, b.background),
                p.season, p.episode
         FROM newest n
         LEFT JOIN progress p ON p.key = n.key
         LEFT JOIN library b ON b.id = n.meta_id
         ORDER BY n.at DESC
         LIMIT 300",
    )?;
    let rows = stmt.query_map(params![FINISHED_AT], |row| {
        Ok(WatchedItem {
            meta_id: row.get(0)?,
            key: row.get(1)?,
            watched_at: row.get(2)?,
            media_type: row.get(3)?,
            name: row.get(4)?,
            poster: row.get(5)?,
            background: row.get(6)?,
            season: row.get(7)?,
            episode: row.get(8)?,
        })
    })?;
    rows.collect()
}

/// Every title the viewer has touched in any way: finished, marked watched, or
/// only started. Used to keep recommendations clear of anything already seen.
pub fn touched_ids(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT meta_id FROM progress UNION SELECT meta_id FROM watched")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    rows.collect()
}

// ---------------------------------------------------------------------------
// People (headshots)
// ---------------------------------------------------------------------------

/// Headshots are keyed by title and name, because a lookup that missed is worth
/// remembering too: an empty string means "asked, nothing found".
pub fn people_photo(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT photo FROM people WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
}

pub fn set_people_photo(conn: &Connection, key: &str, photo: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO people (key, photo, checked_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET photo = ?2, checked_at = ?3",
        params![key, photo, now()],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

pub fn read_kv(conn: &Connection, key: &str) -> Result<Option<Value>, SecretError> {
    let Some(raw) = read_row(conn, key)? else {
        return Ok(None);
    };
    let json = if secret::is_protected(&raw) {
        secret::load_sealed(key, &raw)?
    } else if secret::is_legacy(&raw) {
        secret::decode_legacy(&raw)?
    } else {
        raw
    };
    parse(key, json)
}

/// Credentials: the row holds a marker and the value lives in the protected
/// store. Legacy rows are moved over on first read.
pub fn read_secret_kv(conn: &Connection, key: &str) -> Result<Option<Value>, SecretError> {
    let Some(raw) = read_row(conn, key)? else {
        return Ok(None);
    };
    if secret::is_protected(&raw) {
        return parse(key, secret::load_sealed(key, &raw)?);
    }
    let plain = if secret::is_legacy(&raw) {
        secret::decode_legacy(&raw)?
    } else {
        raw
    };
    // Parse before sealing: a corrupt row stays inspectable instead of being
    // cemented into the protected store and failing every future read.
    let parsed = parse(key, plain.clone())?;
    let marker = secret::store_sealed(key, &plain)?;
    // The old plaintext cell must not linger in WAL frames or the freelist.
    // Checkpoint before the marker moves: if it fails the row stays plaintext
    // (and retryable) instead of silently leaving frames behind.
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?;
    conn.execute(
        "UPDATE settings SET value = ?2 WHERE key = ?1",
        params![key, marker],
    )?;
    Ok(parsed)
}

fn read_row(conn: &Connection, key: &str) -> Result<Option<String>, SecretError> {
    Ok(conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

fn parse(key: &str, json: String) -> Result<Option<Value>, SecretError> {
    serde_json::from_str(&json)
        .map(Some)
        .map_err(|error| SecretError::Decode(format!("{key}: {error}")))
}

pub fn write_kv(conn: &Connection, key: &str, value: &Value) -> Result<(), SecretError> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        params![key, value.to_string()],
    )?;
    Ok(())
}

pub fn write_secret_kv(conn: &Connection, key: &str, value: &Value) -> Result<(), SecretError> {
    let old = read_row(conn, key)?;
    let marker = secret::store_sealed(key, &value.to_string())?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        params![key, marker.clone()],
    )?;
    if let Some(old) = old.as_deref().filter(|old| secret::is_protected(old)) {
        secret::remove_surplus(key, old, &marker)?;
    }
    Ok(())
}

pub fn delete_kv(conn: &Connection, key: &str) -> Result<(), SecretError> {
    conn.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
    Ok(())
}

pub fn delete_secret_kv(conn: &Connection, key: &str) -> Result<(), SecretError> {
    let old = read_row(conn, key)?;
    // Credentials first: if removal fails the row (and its marker) survives,
    // so a retry can still find and remove every chunk.
    match old.as_deref() {
        Some(marker) if secret::is_protected(marker) => secret::remove_sealed(key, marker)?,
        _ => secret::remove(key)?,
    }
    delete_kv(conn, key)
}

/// `Ok(None)` is a fresh install; an error means the row exists but its value
/// could not be recovered, which the caller must not overwrite.
pub fn read_settings(conn: &Connection) -> Result<Option<Value>, SecretError> {
    read_secret_kv(conn, "app")
}

pub fn write_settings(conn: &Connection, value: &Value) -> Result<(), SecretError> {
    write_secret_kv(conn, "app", value)
}

#[cfg(test)]
mod reorder_tests {
    use super::*;

    fn urls(conn: &Connection) -> Vec<String> {
        list_addons(conn)
            .unwrap()
            .into_iter()
            .map(|a| a.url)
            .collect()
    }

    #[test]
    fn moving_swaps_one_neighbour() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(V1).unwrap();
        for url in ["https://a", "https://b", "https://c"] {
            upsert_addon(&conn, url, url, url, &Value::Null).unwrap();
        }

        move_addon(&conn, "https://b", -1).unwrap();
        assert_eq!(urls(&conn), ["https://b", "https://a", "https://c"]);
        move_addon(&conn, "https://b", -1).unwrap();
        assert_eq!(
            urls(&conn),
            ["https://b", "https://a", "https://c"],
            "top stays put"
        );
        move_addon(&conn, "https://a", 1).unwrap();
        assert_eq!(urls(&conn), ["https://b", "https://c", "https://a"]);

        // Rows left sharing a position still move a single step.
        conn.execute("UPDATE addons SET position = 0", []).unwrap();
        move_addon(&conn, "https://c", -1).unwrap();
        assert_eq!(urls(&conn), ["https://a", "https://c", "https://b"]);
    }

    #[test]
    fn a_movie_upsert_clears_stale_episode_fields() {
        use crate::cloud::library::{upsert_media, MediaRow};
        let conn = Connection::open_in_memory().unwrap();
        for sql in MIGRATIONS {
            conn.execute_batch(sql).unwrap();
        }
        let episode = MediaRow {
            file_path: Some("gdrive:f1".into()),
            media_type: "tvepisode".into(),
            title: "S01E265".into(),
            season_number: Some(1),
            episode_number: Some(265),
            episode_title: Some("Wrong".into()),
            still_path: Some("https://img/x.jpg".into()),
            cloud_file_id: Some("f1".into()),
            ..MediaRow::default()
        };
        upsert_media(&conn, &episode).unwrap();
        let movie = MediaRow {
            file_path: Some("gdrive:f1".into()),
            media_type: "movie".into(),
            title: "A Call to Spy".into(),
            cloud_file_id: Some("f1".into()),
            ..MediaRow::default()
        };
        upsert_media(&conn, &movie).unwrap();
        let (kind, season, episode_no, ep_title, still): (
            String,
            Option<i64>,
            Option<i64>,
            Option<String>,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT media_type, season_number, episode_number, episode_title, still_path
                 FROM cloud_media WHERE cloud_file_id = 'f1'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(kind, "movie");
        assert_eq!(season, None);
        assert_eq!(episode_no, None);
        assert_eq!(ep_title, None);
        assert_eq!(still, None);
    }
}
