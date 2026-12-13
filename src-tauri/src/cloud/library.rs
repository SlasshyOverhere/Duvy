//! Cloud library: the `cloud_*` tables' shared queries and the library
//! commands. The scan pipeline in `scan.rs` writes through these helpers.

use super::{archive, cache, drive, enrich, parse, settings};
use crate::AppState;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tauri::State;

/// SlasshyVault parity: playback past this share of the duration is finished.
pub(crate) const COMPLETE_AT: f64 = 0.93;

// ---------------------------------------------------------------------------
// IPC types
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudFolder {
    pub id: i64,
    pub folder_id: String,
    pub folder_name: String,
    pub auto_scan: bool,
    pub last_scanned: Option<i64>,
}

/// One background event worth remembering (scan finished, failures).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudNotification {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub is_read: bool,
    pub created_at: i64,
}

const NOTIFICATION_LIMIT: i64 = 100;

/// Records a background event and prunes the list to the newest 100.
pub(crate) fn add_notification(
    conn: &Connection,
    kind: &str,
    title: &str,
    body: &str,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO cloud_notifications (kind, title, body, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![kind, title, body, crate::db::now()],
    )
    .map_err(|error| error.to_string())?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "DELETE FROM cloud_notifications WHERE id NOT IN
           (SELECT id FROM cloud_notifications ORDER BY id DESC LIMIT ?1)",
        params![NOTIFICATION_LIMIT],
    )
    .map_err(|error| error.to_string())?;
    Ok(id)
}

pub(crate) fn list_notifications(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<CloudNotification>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, kind, title, body, is_read, created_at FROM cloud_notifications
             ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![limit.clamp(1, 200)], |row| {
            Ok(CloudNotification {
                id: row.get(0)?,
                kind: row.get(1)?,
                title: row.get(2)?,
                body: row.get(3)?,
                is_read: row.get::<_, i64>(4)? != 0,
                created_at: row.get(5)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

pub(crate) fn mark_notifications_read(conn: &Connection) -> Result<usize, String> {
    conn.execute("UPDATE cloud_notifications SET is_read = 1 WHERE is_read = 0", [])
        .map_err(|error| error.to_string())
}

/// One folder that exists in Drive, for the folder picker.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudDriveFolder {
    pub id: String,
    pub name: String,
    pub modified_time: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudMedia {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub media_type: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub episode_title: Option<String>,
    pub still_path: Option<String>,
    pub duration_seconds: Option<f64>,
    pub resume_position_seconds: f64,
    pub last_watched: Option<String>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub is_cloud: bool,
    pub cloud_file_id: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub indexed_at: i64,
    pub archive_format: Option<String>,
    pub parent_zip_id: Option<String>,
    pub zip_entry_path: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudStats {
    pub movies: i64,
    pub shows: i64,
    pub episodes: i64,
    pub bytes: i64,
}


#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudLibraryFilter {
    pub media_type: Option<String>,
    pub query: Option<String>,
    pub parent_id: Option<i64>,
    pub limit: Option<i64>,
}

// ---------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------

/// Milliseconds to `YYYY-MM-DDTHH:MM:SSZ`. `last_watched` is ISO text for
/// SlasshyVault parity, and ISO sorts like the clock it describes.
pub(crate) fn iso_timestamp(millis: i64) -> String {
    let secs = millis.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let time = secs.rem_euclid(86_400);
    let (hour, minute, second) = (time / 3600, (time % 3600) / 60, time % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn iso_now() -> String {
    iso_timestamp(crate::db::now())
}

// ---------------------------------------------------------------------------
// cloud_kv
// ---------------------------------------------------------------------------

pub(crate) fn kv_delete_prefix(conn: &Connection, prefix: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM cloud_kv WHERE key LIKE ?1",
        params![format!("{prefix}%")],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn kv_get(conn: &Connection, key: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT value FROM cloud_kv WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(crate) fn kv_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_kv (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        params![key, value],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn kv_delete(conn: &Connection, key: &str) -> Result<(), String> {
    conn.execute("DELETE FROM cloud_kv WHERE key = ?1", params![key])
        .map(|_| ())
        .map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------
// Tracked folders
// ---------------------------------------------------------------------------

fn folder_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CloudFolder> {
    Ok(CloudFolder {
        id: row.get(0)?,
        folder_id: row.get(1)?,
        folder_name: row.get(2)?,
        auto_scan: row.get::<_, i64>(3)? != 0,
        last_scanned: row.get(4)?,
    })
}

const FOLDER_COLUMNS: &str = "id, folder_id, folder_name, auto_scan, last_scanned";

pub(crate) fn list_folders(conn: &Connection) -> rusqlite::Result<Vec<CloudFolder>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {FOLDER_COLUMNS} FROM cloud_folders ORDER BY folder_name COLLATE NOCASE, id"
    ))?;
    let rows = stmt.query_map([], folder_from_row)?;
    rows.collect()
}

pub(crate) fn folder_by_id(conn: &Connection, id: i64) -> rusqlite::Result<Option<CloudFolder>> {
    conn.query_row(
        &format!("SELECT {FOLDER_COLUMNS} FROM cloud_folders WHERE id = ?1"),
        params![id],
        folder_from_row,
    )
    .optional()
}

fn folder_by_drive_id(conn: &Connection, folder_id: &str) -> rusqlite::Result<Option<CloudFolder>> {
    conn.query_row(
        &format!("SELECT {FOLDER_COLUMNS} FROM cloud_folders WHERE folder_id = ?1"),
        params![folder_id],
        folder_from_row,
    )
    .optional()
}

pub(crate) fn add_folder(
    conn: &Connection,
    folder_id: &str,
    folder_name: &str,
) -> rusqlite::Result<CloudFolder> {
    conn.execute(
        "INSERT INTO cloud_folders (folder_id, folder_name, auto_scan, created_at)
         VALUES (?1, ?2, 1, ?3)
         ON CONFLICT(folder_id) DO UPDATE SET folder_name = excluded.folder_name",
        params![folder_id, folder_name, crate::db::now()],
    )?;
    folder_by_drive_id(conn, folder_id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

pub(crate) fn remove_folder(conn: &Connection, id: i64) -> rusqlite::Result<Vec<CloudFolder>> {
    conn.execute("DELETE FROM cloud_folders WHERE id = ?1", params![id])?;
    list_folders(conn)
}

pub(crate) fn mark_folder_scanned(
    conn: &Connection,
    id: i64,
    at: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE cloud_folders SET last_scanned = ?2 WHERE id = ?1",
        params![id, at],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Local folders (disk-backed mirrors of the Drive folders above)
// ---------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalFolder {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub last_scanned: Option<i64>,
}

fn local_folder_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalFolder> {
    Ok(LocalFolder {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        last_scanned: row.get(3)?,
    })
}

pub(crate) fn list_local_folders(conn: &Connection) -> rusqlite::Result<Vec<LocalFolder>> {
    let mut stmt = conn.prepare(
        "SELECT id, path, name, last_scanned FROM cloud_local_folders
         ORDER BY name COLLATE NOCASE, id",
    )?;
    let rows = stmt.query_map([], local_folder_from_row)?;
    rows.collect()
}

pub(crate) fn local_folder_by_id(
    conn: &Connection,
    id: i64,
) -> rusqlite::Result<Option<LocalFolder>> {
    conn.query_row(
        "SELECT id, path, name, last_scanned FROM cloud_local_folders WHERE id = ?1",
        params![id],
        local_folder_from_row,
    )
    .optional()
}

pub(crate) fn add_local_folder(
    conn: &Connection,
    path: &str,
    name: &str,
) -> rusqlite::Result<LocalFolder> {
    conn.execute(
        "INSERT INTO cloud_local_folders (path, name, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(path) DO NOTHING",
        params![path, name, crate::db::now()],
    )?;
    conn.query_row(
        "SELECT id, path, name, last_scanned FROM cloud_local_folders WHERE path = ?1",
        params![path],
        local_folder_from_row,
    )
}

pub(crate) fn remove_local_folder(conn: &Connection, id: i64) -> rusqlite::Result<Vec<LocalFolder>> {
    conn.execute("DELETE FROM cloud_local_folders WHERE id = ?1", params![id])?;
    list_local_folders(conn)
}

pub(crate) fn mark_local_folder_scanned(
    conn: &Connection,
    id: i64,
    at: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE cloud_local_folders SET last_scanned = ?2 WHERE id = ?1",
        params![id, at],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Index failures
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloudFailure {
    pub cloud_file_id: String,
    pub file_name: Option<String>,
    pub last_error: Option<String>,
}

pub(crate) fn record_failure(
    conn: &Connection,
    file_id: &str,
    file_name: &str,
    error: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_index_failures (cloud_file_id, file_name, last_error, last_attempt)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(cloud_file_id) DO UPDATE SET
           file_name = excluded.file_name,
           last_error = excluded.last_error,
           last_attempt = excluded.last_attempt",
        params![file_id, file_name, error, crate::db::now()],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn clear_failure(conn: &Connection, file_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM cloud_index_failures WHERE cloud_file_id = ?1",
        params![file_id],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn pending_failures(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<CloudFailure>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT cloud_file_id, file_name, last_error FROM cloud_index_failures
             ORDER BY last_attempt ASC, cloud_file_id LIMIT ?1",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![limit], |row| {
            Ok(CloudFailure {
                cloud_file_id: row.get(0)?,
                file_name: row.get(1)?,
                last_error: row.get(2)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

// ---------------------------------------------------------------------------
// Media rows
// ---------------------------------------------------------------------------

/// The columns `CloudMedia` reads, always with the table aliased as `m`.
const MEDIA_COLUMNS: &str = "m.id, m.parent_id, m.media_type, m.title, m.year, m.overview,
    m.poster_path, m.season_number, m.episode_number, m.episode_title, m.still_path,
    m.duration_seconds, m.resume_position_seconds, m.last_watched, m.tmdb_id, m.imdb_id,
    m.is_cloud, m.cloud_file_id, m.file_size_bytes, m.indexed_at,
    m.archive_format, m.parent_zip_id, m.zip_entry_path";

fn media_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CloudMedia> {
    Ok(CloudMedia {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        media_type: row.get(2)?,
        title: row.get(3)?,
        year: row.get(4)?,
        overview: row.get(5)?,
        poster_path: row.get(6)?,
        season_number: row.get(7)?,
        episode_number: row.get(8)?,
        episode_title: row.get(9)?,
        still_path: row.get(10)?,
        duration_seconds: row.get(11)?,
        resume_position_seconds: row.get::<_, Option<f64>>(12)?.unwrap_or(0.0),
        last_watched: row.get(13)?,
        tmdb_id: row.get(14)?,
        imdb_id: row.get(15)?,
        is_cloud: row.get::<_, i64>(16)? != 0,
        cloud_file_id: row.get(17)?,
        file_size_bytes: row.get(18)?,
        indexed_at: row.get(19)?,
        archive_format: row.get(20)?,
        parent_zip_id: row.get(21)?,
        zip_entry_path: row.get(22)?,
    })
}

/// One media row to upsert. Direct Drive videos fill the cloud fields; archive
/// entries will add the zip fields in P2.
#[derive(Clone, Debug, Default)]
pub(crate) struct MediaRow {
    pub parent_id: Option<i64>,
    pub file_path: Option<String>,
    pub media_type: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub cast_names: Option<String>,
    pub director: Option<String>,
    pub poster_path: Option<String>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub episode_title: Option<String>,
    pub still_path: Option<String>,
    pub duration_seconds: Option<f64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub cloud_file_id: Option<String>,
    pub cloud_folder_id: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub archive_format: Option<String>,
    pub parent_zip_id: Option<String>,
    pub zip_entry_path: Option<String>,
    pub zip_local_header_offset: Option<i64>,
    pub zip_data_start_offset: Option<i64>,
    pub zip_compressed_size: Option<i64>,
    pub zip_uncompressed_size: Option<i64>,
    pub zip_crc32: Option<i64>,
    pub zip_compression_method: Option<i64>,
}

/// Inserts or updates one Drive-backed row. Identity is the Drive file id, so a
/// rescan lands on the same row; playback progress is never overwritten.
pub(crate) fn upsert_media(conn: &Connection, row: &MediaRow) -> Result<i64, String> {
    let file_id = row
        .cloud_file_id
        .as_deref()
        .ok_or("a Cloud media row needs a Drive file id")?;
    conn.query_row(
        "INSERT INTO cloud_media (
           parent_id, file_path, media_type, title, year, overview, cast_names, director,
           poster_path, season_number, episode_number, episode_title, still_path,
           duration_seconds, tmdb_id, imdb_id, is_cloud, cloud_file_id, cloud_folder_id,
           file_size_bytes, archive_format, parent_zip_id, zip_entry_path,
           zip_local_header_offset, zip_data_start_offset, zip_compressed_size,
           zip_uncompressed_size, zip_crc32, zip_compression_method, indexed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                  1, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29)
         ON CONFLICT(cloud_file_id, COALESCE(zip_entry_path, '')) DO UPDATE SET
           parent_id = excluded.parent_id,
           file_path = excluded.file_path,
           media_type = excluded.media_type,
           title = excluded.title,
           year = COALESCE(excluded.year, cloud_media.year),
           overview = COALESCE(excluded.overview, cloud_media.overview),
           cast_names = COALESCE(excluded.cast_names, cloud_media.cast_names),
           director = COALESCE(excluded.director, cloud_media.director),
           poster_path = COALESCE(excluded.poster_path, cloud_media.poster_path),
           season_number = CASE WHEN excluded.media_type = 'movie' THEN NULL ELSE COALESCE(excluded.season_number, cloud_media.season_number) END,
           episode_number = CASE WHEN excluded.media_type = 'movie' THEN NULL ELSE COALESCE(excluded.episode_number, cloud_media.episode_number) END,
           episode_title = CASE WHEN excluded.media_type = 'movie' THEN NULL ELSE COALESCE(excluded.episode_title, cloud_media.episode_title) END,
           still_path = CASE WHEN excluded.media_type = 'movie' THEN excluded.still_path ELSE COALESCE(excluded.still_path, cloud_media.still_path) END,
           duration_seconds = COALESCE(cloud_media.duration_seconds, excluded.duration_seconds),
           tmdb_id = COALESCE(excluded.tmdb_id, cloud_media.tmdb_id),
           imdb_id = COALESCE(excluded.imdb_id, cloud_media.imdb_id),
           cloud_folder_id = COALESCE(excluded.cloud_folder_id, cloud_media.cloud_folder_id),
           file_size_bytes = COALESCE(excluded.file_size_bytes, cloud_media.file_size_bytes),
           archive_format = COALESCE(excluded.archive_format, cloud_media.archive_format),
           parent_zip_id = COALESCE(excluded.parent_zip_id, cloud_media.parent_zip_id),
           zip_entry_path = COALESCE(excluded.zip_entry_path, cloud_media.zip_entry_path),
           zip_local_header_offset = COALESCE(excluded.zip_local_header_offset, cloud_media.zip_local_header_offset),
           zip_data_start_offset = COALESCE(excluded.zip_data_start_offset, cloud_media.zip_data_start_offset),
           zip_compressed_size = COALESCE(excluded.zip_compressed_size, cloud_media.zip_compressed_size),
           zip_uncompressed_size = COALESCE(excluded.zip_uncompressed_size, cloud_media.zip_uncompressed_size),
           zip_crc32 = COALESCE(excluded.zip_crc32, cloud_media.zip_crc32),
           zip_compression_method = COALESCE(excluded.zip_compression_method, cloud_media.zip_compression_method),
           indexed_at = excluded.indexed_at
         RETURNING id",
        params![
            row.parent_id,
            row.file_path,
            row.media_type,
            row.title,
            row.year,
            row.overview,
            row.cast_names,
            row.director,
            row.poster_path,
            row.season_number,
            row.episode_number,
            row.episode_title,
            row.still_path,
            row.duration_seconds,
            row.tmdb_id,
            row.imdb_id,
            file_id,
            row.cloud_folder_id,
            row.file_size_bytes,
            row.archive_format,
            row.parent_zip_id,
            row.zip_entry_path,
            row.zip_local_header_offset,
            row.zip_data_start_offset,
            row.zip_compressed_size,
            row.zip_uncompressed_size,
            row.zip_crc32,
            row.zip_compression_method,
            crate::db::now(),
        ],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

/// Finds the show by TMDB id first, then by title, and fills in what it is
/// missing. One show row per show, however many episodes point at it.
pub(crate) fn find_or_create_show(
    conn: &Connection,
    folder_id: Option<&str>,
    parsed: &parse::ParsedMedia,
    metadata: Option<&enrich::MediaMetadata>,
) -> Result<i64, String> {
    let title = metadata
        .map(|meta| meta.title.trim().to_string())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| parsed.title.clone());
    let year = metadata.and_then(|meta| meta.year).or(parsed.year);
    let tmdb_id = metadata.and_then(|meta| meta.tmdb_id);

    // Title alone is not an identity (remakes share titles): a title match
    // also needs a compatible year unless either side has none.
    let existing: Option<i64> = conn
        .query_row(
            "SELECT m.id FROM cloud_media m
             WHERE m.media_type = 'tvshow'
               AND ((?1 IS NOT NULL AND m.tmdb_id = ?1)
                    OR ((lower(m.title) = lower(?2) OR lower(m.title) = lower(?3))
                        AND (?4 IS NULL OR m.year IS NULL OR m.year = ?4)))
             ORDER BY CASE WHEN ?1 IS NOT NULL AND m.tmdb_id = ?1 THEN 0 ELSE 1 END,
                      CASE WHEN m.year = ?4 THEN 0 ELSE 1 END, m.id
             LIMIT 1",
            params![tmdb_id, title, parsed.title, year],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;

    if let Some(id) = existing {
        // New non-null values win: a wrong first match must be correctable by
        // later, better enrichment instead of sticking forever.
        conn.execute(
            "UPDATE cloud_media SET
               title = ?2,
               year = COALESCE(?3, year),
               overview = COALESCE(?4, overview),
               poster_path = COALESCE(?7, poster_path),
               cast_names = COALESCE(?5, cast_names),
               director = COALESCE(?6, director),
               tmdb_id = COALESCE(?8, tmdb_id),
               imdb_id = COALESCE(?9, imdb_id),
               cloud_folder_id = COALESCE(cloud_folder_id, ?10),
               indexed_at = ?11
             WHERE id = ?1",
            params![
                id,
                title,
                year,
                metadata.and_then(|meta| meta.overview.clone()),
                metadata.and_then(|meta| meta.cast_names.clone()),
                metadata.and_then(|meta| meta.director.clone()),
                metadata.and_then(|meta| meta.poster.clone()),
                tmdb_id,
                metadata.and_then(|meta| meta.imdb_id.clone()),
                folder_id,
                crate::db::now(),
            ],
        )
        .map_err(|error| error.to_string())?;
        return Ok(id);
    }

    conn.query_row(
        "INSERT INTO cloud_media (
           media_type, title, year, overview, cast_names, director, poster_path, tmdb_id,
           imdb_id, is_cloud, cloud_folder_id, indexed_at)
         VALUES ('tvshow', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10)
         RETURNING id",
        params![
            title,
            year,
            metadata.and_then(|meta| meta.overview.clone()),
            metadata.and_then(|meta| meta.cast_names.clone()),
            metadata.and_then(|meta| meta.director.clone()),
            metadata.and_then(|meta| meta.poster.clone()),
            tmdb_id,
            metadata.and_then(|meta| meta.imdb_id.clone()),
            folder_id,
            crate::db::now(),
        ],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn media_by_cloud_file(
    conn: &Connection,
    file_id: &str,
) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT id FROM cloud_media WHERE cloud_file_id = ?1 LIMIT 1",
        params![file_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(crate) fn folder_of_cloud_file(
    conn: &Connection,
    file_id: &str,
) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT cloud_folder_id FROM cloud_media
         WHERE cloud_file_id = ?1 AND cloud_folder_id IS NOT NULL LIMIT 1",
        params![file_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| error.to_string())
}

/// Removes every row a Drive file owns, archive children included (they share
/// the archive's Drive id). Show rows cascade through `parent_id`, and the
/// archive's analysis row goes too.
pub(crate) fn delete_by_cloud_file(conn: &Connection, file_id: &str) -> Result<usize, String> {
    let removed = conn
        .execute(
            "DELETE FROM cloud_media WHERE cloud_file_id = ?1",
            params![file_id],
        )
        .map_err(|error| error.to_string())?;
    conn.execute(
        "DELETE FROM cloud_zip_archives WHERE zip_file_id = ?1",
        params![file_id],
    )
    .map_err(|error| error.to_string())?;
    Ok(removed)
}

/// The Drive file behind one media row, for the permanent-delete command.
pub(crate) struct DriveDeleteTarget {
    pub cloud_file_id: Option<String>,
    pub parent_zip_id: Option<String>,
    pub zip_entry_path: Option<String>,
    pub archive_format: Option<String>,
}

impl DriveDeleteTarget {
    pub(crate) fn was_archive(&self) -> bool {
        [&self.parent_zip_id, &self.zip_entry_path, &self.archive_format]
            .iter()
            .any(|value| value.as_deref().is_some_and(|text| !text.trim().is_empty()))
    }
}

pub(crate) fn drive_delete_target(
    conn: &Connection,
    media_id: i64,
) -> Result<Option<DriveDeleteTarget>, String> {
    conn.query_row(
        "SELECT cloud_file_id, parent_zip_id, zip_entry_path, archive_format
         FROM cloud_media WHERE id = ?1",
        params![media_id],
        |row| {
            Ok(DriveDeleteTarget {
                cloud_file_id: row.get(0)?,
                parent_zip_id: row.get(1)?,
                zip_entry_path: row.get(2)?,
                archive_format: row.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------
// ZIP archives
// ---------------------------------------------------------------------------

/// Inserts or refreshes one archive's analysis facts.
pub(crate) fn upsert_zip_archive(
    conn: &Connection,
    record: &archive::ZipArchiveRecord,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_zip_archives (
           zip_file_id, local_path, filename, archive_format, file_size_bytes, compression_type,
           central_dir_offset, central_dir_size, total_entries, video_entries,
           skipped_entries, last_error, last_analyzed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(zip_file_id) DO UPDATE SET
           local_path = excluded.local_path,
           filename = excluded.filename,
           archive_format = excluded.archive_format,
           file_size_bytes = excluded.file_size_bytes,
           compression_type = excluded.compression_type,
           central_dir_offset = excluded.central_dir_offset,
           central_dir_size = excluded.central_dir_size,
           total_entries = excluded.total_entries,
           video_entries = excluded.video_entries,
           skipped_entries = excluded.skipped_entries,
           last_error = excluded.last_error,
           last_analyzed = excluded.last_analyzed",
        params![
            record.zip_file_id,
            record.local_path,
            record.filename,
            record.archive_format,
            record.file_size_bytes,
            record.compression_type,
            record.central_dir_offset,
            record.central_dir_size,
            record.total_entries,
            record.video_entries,
            record.skipped_entries,
            record.last_error,
            record.last_analyzed,
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

#[allow(dead_code)]
pub(crate) fn zip_archive(
    conn: &Connection,
    zip_file_id: &str,
) -> Result<Option<archive::ZipArchiveRecord>, String> {
    conn.query_row(
        "SELECT zip_file_id, filename, archive_format, file_size_bytes, compression_type,
                central_dir_offset, central_dir_size, total_entries, video_entries,
                skipped_entries, last_error, last_analyzed, local_path
         FROM cloud_zip_archives WHERE zip_file_id = ?1",
        params![zip_file_id],
        |row| {
            Ok(archive::ZipArchiveRecord {
                zip_file_id: row.get(0)?,
                filename: row.get(1)?,
                archive_format: row.get(2)?,
                file_size_bytes: row.get(3)?,
                compression_type: row.get(4)?,
                central_dir_offset: row.get(5)?,
                central_dir_size: row.get(6)?,
                total_entries: row.get(7)?,
                video_entries: row.get(8)?,
                skipped_entries: row.get(9)?,
                last_error: row.get(10)?,
                last_analyzed: row.get(11)?,
                local_path: row.get(12)?,
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

/// Resolves the archive behind one indexed entry row. `media_id` is a
/// `cloud_media.id`: any movie or episode that belongs to the archive.
/// Writes every entry row for one archive and removes the rows whose entry is
/// no longer in the archive. The unique identity index makes a re-index land on
/// the same rows, so progress is kept.
/// Whether an archive was already analyzed successfully at this size, so a
/// rescan can skip re-reading its whole directory and re-enriching entries.
/// Parser version stamped into `cloud_kv` after every successful archive
/// indexing. Bump when title parsing changes so old archives re-index once
/// instead of keeping titles parsed by the old rules forever.
pub(crate) const PARSE_VERSION: &str = "8";

fn parse_version_key(archive_id: &str) -> String {
    format!("parse_version:{archive_id}")
}

/// The on-disk path behind one archive, when it came from a local folder.
pub(crate) fn local_archive_path(
    conn: &Connection,
    archive_id: &str,
) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT local_path FROM cloud_zip_archives WHERE zip_file_id = ?1",
        params![archive_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| error.to_string())
}

/// Stamps the parse version for ONE archive. A single global stamp let the
/// first archive after an upgrade flip the flag for every other archive.
pub(crate) fn stamp_parse_version(conn: &Connection, archive_id: &str) -> Result<(), String> {
    kv_set(conn, &parse_version_key(archive_id), PARSE_VERSION)
}

pub(crate) fn archive_indexed_current(
    conn: &Connection,
    archive_id: &str,
    size: Option<u64>,
) -> Result<bool, String> {
    if kv_get(conn, &parse_version_key(archive_id))?.as_deref() != Some(PARSE_VERSION) {
        return Ok(false);
    }
    let row = conn
        .query_row(
            "SELECT file_size_bytes, video_entries FROM cloud_zip_archives
             WHERE zip_file_id = ?1 AND last_error IS NULL",
            params![archive_id],
            |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some((stored_size, video_entries)) = row else {
        return Ok(false);
    };
    let size_matches = match (stored_size, size) {
        (Some(stored), Some(now)) => stored == now.min(i64::MAX as u64) as i64,
        _ => true,
    };
    if !size_matches {
        return Ok(false);
    }
    // An archive that had video entries but whose rows are gone (an earlier
    // empty re-analysis) must be indexed again, not skipped forever.
    if video_entries > 0 {
        let children: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM cloud_media WHERE cloud_file_id = ?1",
                params![archive_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if children == 0 {
            return Ok(false);
        }
        // A movie entry that never matched metadata (no poster, no TMDB id)
        // gets another chance on the next scan instead of being skipped, as
        // does an episode whose show never matched (bare parent row).
        let incomplete: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM cloud_media m
                 LEFT JOIN cloud_media p ON p.id = m.parent_id
                 WHERE m.cloud_file_id = ?1
                   AND (
                     (m.media_type = 'movie'
                      AND m.poster_path IS NULL AND m.tmdb_id IS NULL)
                     OR (m.media_type = 'tvepisode'
                      AND (p.id IS NULL
                           OR (p.poster_path IS NULL AND p.tmdb_id IS NULL)))
                   )",
                params![archive_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        return Ok(incomplete == 0);
    }
    Ok(true)
}

/// What is stored for one Drive file, for unchanged-file detection.
pub(crate) struct StoredIdentity {
    pub parent_title: Option<String>,
    pub parent_poster_path: Option<String>,
    pub parent_tmdb_id: Option<i64>,
    pub title: String,
    pub poster_path: Option<String>,
    pub tmdb_id: Option<i64>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub file_size_bytes: Option<i64>,
}

/// One top-level row a scan should repair: missing metadata or a title that
/// still carries release tags, plus a Drive file to re-check it against.
pub(crate) struct RepairRow {
    pub file_id: Option<String>,
    pub folder_id: Option<String>,
}

/// Top-level rows whose stored title/metadata looks wrong: no poster and no
/// TMDB id, a title still containing release-quality tags, or a movie row
/// still carrying season/episode numbers from an old misparse (a codec
/// `265` once filed a film as S01E265; re-parsing on repair clears it).
pub(crate) fn suspicious_top_level(
    conn: &Connection,
    exclude_spent: bool,
) -> Result<Vec<RepairRow>, String> {
    // Background polls skip rows whose repair budget is spent; excluding them
    // in SQL (not just in the loop) keeps the LIMIT window from starving
    // every later row behind one unfixable title. Forced repairs keep them.
    let spent_filter = if exclude_spent {
        "AND NOT EXISTS (SELECT 1 FROM cloud_kv kv WHERE (kv.key = 'repair:' || COALESCE(m.cloud_file_id, (SELECT c.cloud_file_id FROM cloud_media c WHERE c.parent_id = m.id AND c.cloud_file_id IS NOT NULL ORDER BY c.id LIMIT 1)) OR kv.key = 'repair-archive:' || COALESCE(m.cloud_file_id, (SELECT c.cloud_file_id FROM cloud_media c WHERE c.parent_id = m.id AND c.cloud_file_id IS NOT NULL ORDER BY c.id LIMIT 1))) AND CAST(kv.value AS INTEGER) >= 3) "
    } else {
        ""
    };
    let query = format!(
        "SELECT COALESCE(m.cloud_file_id,
                        (SELECT c.cloud_file_id FROM cloud_media c
                         WHERE c.parent_id = m.id AND c.cloud_file_id IS NOT NULL
                         ORDER BY c.id LIMIT 1)),
                    COALESCE(m.cloud_folder_id,
                        (SELECT c.cloud_folder_id FROM cloud_media c
                         WHERE c.parent_id = m.id AND c.cloud_folder_id IS NOT NULL
                         ORDER BY c.id LIMIT 1))
             FROM cloud_media m
             WHERE m.media_type IN ('movie', 'tvshow')
               AND (
                    (m.poster_path IS NULL AND m.tmdb_id IS NULL)
                    OR (m.media_type = 'movie'
                        AND (m.season_number IS NOT NULL OR m.episode_number IS NOT NULL))
                    OR lower(m.title) LIKE '%2160p%'
                    OR lower(m.title) LIKE '%1080p%'
                    OR lower(m.title) LIKE '%720p%'
                    OR lower(m.title) LIKE '%web-dl%'
                    OR lower(m.title) LIKE '%x265%'
                    OR lower(m.title) LIKE '%x264%'
                    OR lower(m.title) LIKE '%hdhub%'
                    OR lower(m.title) LIKE '%bluray%'
                    OR lower(m.title) LIKE '%dts%'
                    OR lower(m.title) LIKE '%ddp%'
                    OR lower(m.title) LIKE '%atmos%'
                    OR lower(m.title) LIKE '%remux%'
               )
             {spent_filter}ORDER BY m.id
             LIMIT 50"
    );
    let mut stmt = conn.prepare(&query).map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(RepairRow {
                file_id: row.get(0)?,
                folder_id: row.get(1)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

/// Removes show rows with no episodes left (repair passes can orphan the old
/// garbage-titled row when episodes move to a correctly named show).
pub(crate) fn delete_empty_shows(conn: &Connection) -> Result<usize, String> {
    conn.execute(
        "DELETE FROM cloud_media WHERE media_type = 'tvshow'
           AND NOT EXISTS (SELECT 1 FROM cloud_media c WHERE c.parent_id = cloud_media.id)",
        [],
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn media_identity_by_cloud_file(
    conn: &Connection,
    file_id: &str,
) -> Result<Option<StoredIdentity>, String> {
    conn.query_row(
        "SELECT m.title, m.season_number, m.episode_number, m.file_size_bytes, p.title,
                m.poster_path, m.tmdb_id, p.poster_path, p.tmdb_id
         FROM cloud_media m LEFT JOIN cloud_media p ON p.id = m.parent_id
         WHERE m.cloud_file_id = ?1 LIMIT 1",
        params![file_id],
        |row| {
            Ok(StoredIdentity {
                title: row.get(0)?,
                season: row.get(1)?,
                episode: row.get(2)?,
                file_size_bytes: row.get(3)?,
                parent_title: row.get(4)?,
                poster_path: row.get(5)?,
                tmdb_id: row.get(6)?,
                parent_poster_path: row.get(7)?,
                parent_tmdb_id: row.get(8)?,
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(crate) fn index_archive_entries(
    conn: &Connection,
    archive_id: &str,
    rows: &[MediaRow],
) -> Result<usize, String> {
    // An empty analysis (rate limit, unreadable tail) must never wipe the
    // episodes a previous good scan indexed.
    if rows.is_empty() {
        return Ok(0);
    }
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    let mut keep = HashSet::new();
    for row in rows {
        if let Some(path) = &row.zip_entry_path
            && !keep.insert(path.clone())
        {
            // A malformed archive can repeat a path; the first entry wins.
            continue;
        }
        upsert_media(&tx, row)?;
    }

    let existing: Vec<(i64, String)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, zip_entry_path FROM cloud_media
                 WHERE cloud_file_id = ?1 AND zip_entry_path IS NOT NULL",
            )
            .map_err(|error| error.to_string())?;
        stmt.query_map(params![archive_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|error| error.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| error.to_string())?
    };
    for (id, path) in existing {
        if !keep.contains(&path) {
            tx.execute("DELETE FROM cloud_media WHERE id = ?1", params![id])
                .map_err(|error| error.to_string())?;
        }
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(keep.len())
}

// ---------------------------------------------------------------------------
// Episode metadata cache
// ---------------------------------------------------------------------------

pub(crate) fn save_episode_metadata(
    conn: &Connection,
    series_tmdb_id: i64,
    season: i64,
    episode: i64,
    metadata: &enrich::MediaMetadata,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_episode_metadata
           (series_tmdb_id, season_number, episode_number, episode_title, overview,
            still_path, air_date, vote_average)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(series_tmdb_id, season_number, episode_number) DO UPDATE SET
           episode_title = COALESCE(excluded.episode_title, cloud_episode_metadata.episode_title),
           overview = COALESCE(excluded.overview, cloud_episode_metadata.overview),
           still_path = COALESCE(excluded.still_path, cloud_episode_metadata.still_path),
           air_date = COALESCE(excluded.air_date, cloud_episode_metadata.air_date),
           vote_average = COALESCE(excluded.vote_average, cloud_episode_metadata.vote_average)",
        params![
            series_tmdb_id,
            season,
            episode,
            metadata.episode_title,
            metadata.overview,
            metadata.still,
            metadata.air_date,
            metadata.rating,
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn cached_episode_metadata(
    conn: &Connection,
    series_tmdb_id: i64,
    season: i64,
    episode: i64,
) -> Result<Option<enrich::MediaMetadata>, String> {
    conn.query_row(
        "SELECT episode_title, overview, still_path, air_date, vote_average
         FROM cloud_episode_metadata
         WHERE series_tmdb_id = ?1 AND season_number = ?2 AND episode_number = ?3",
        params![series_tmdb_id, season, episode],
        |row| {
            Ok(enrich::MediaMetadata {
                episode_title: row.get(0)?,
                overview: row.get(1)?,
                still: row.get(2)?,
                air_date: row.get(3)?,
                rating: row.get(4)?,
                ..enrich::MediaMetadata::default()
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------
// Library queries
// ---------------------------------------------------------------------------

pub(crate) fn media_info(conn: &Connection, id: i64) -> Result<CloudMedia, String> {
    conn.query_row(
        &format!("SELECT {MEDIA_COLUMNS} FROM cloud_media m WHERE m.id = ?1"),
        params![id],
        media_from_row,
    )
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| "That Cloud item no longer exists.".to_string())
}

pub(crate) fn episodes(conn: &Connection, show_id: i64) -> Result<Vec<CloudMedia>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {MEDIA_COLUMNS} FROM cloud_media m
             WHERE m.parent_id = ?1
             ORDER BY m.season_number, m.episode_number, m.id"
        ))
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![show_id], media_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

/// The entries indexed from one direct-link source.
pub(crate) fn media_for_ddl_source(
    conn: &Connection,
    source_id: &str,
) -> Result<Vec<CloudMedia>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {MEDIA_COLUMNS} FROM cloud_media m
             WHERE m.ddl_source_id = ?1
             ORDER BY m.season_number, m.episode_number, m.title, m.id"
        ))
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![source_id], media_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

fn escape_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn kind_filter(media_type: Option<&str>, parent: Option<i64>) -> Vec<&'static str> {
    match media_type.map(str::to_ascii_lowercase).as_deref() {
        Some("movie") | Some("movies") => vec!["movie"],
        Some("tv") | Some("series") | Some("show") | Some("shows") | Some("tvshow") => {
            vec!["tvshow"]
        }
        Some("episode") | Some("episodes") | Some("tvepisode") => vec!["tvepisode"],
        Some(_) => Vec::new(),
        None if parent.is_some() => vec!["tvepisode"],
        None => vec!["movie", "tvshow"],
    }
}

pub(crate) fn query_library(
    conn: &Connection,
    filter: &CloudLibraryFilter,
) -> Result<Vec<CloudMedia>, String> {
    let limit = filter.limit.unwrap_or(200).clamp(1, 500);
    let kinds = kind_filter(filter.media_type.as_deref(), filter.parent_id);
    if kinds.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = format!("SELECT {MEDIA_COLUMNS} FROM cloud_media m WHERE 1 = 1");
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    let placeholders = vec!["?"; kinds.len()].join(", ");
    sql.push_str(&format!(" AND m.media_type IN ({placeholders})"));
    for kind in kinds {
        values.push(rusqlite::types::Value::Text(kind.to_string()));
    }
    if let Some(parent) = filter.parent_id {
        sql.push_str(" AND m.parent_id = ?");
        values.push(parent.into());
    }
    if let Some(query) = filter
        .query
        .as_deref()
        .map(str::trim)
        .filter(|query| !query.is_empty())
    {
        let pattern = format!("%{}%", escape_like(query));
        sql.push_str(
            " AND (m.title LIKE ? ESCAPE '\\'
                  OR COALESCE(m.episode_title, '') LIKE ? ESCAPE '\\'
                  OR COALESCE(m.cast_names, '') LIKE ? ESCAPE '\\')",
        );
        for _ in 0..3 {
            values.push(pattern.clone().into());
        }
    }
    sql.push_str(
        " ORDER BY m.title COLLATE NOCASE, m.season_number, m.episode_number, m.id LIMIT ?",
    );
    values.push(limit.into());

    let mut stmt = conn.prepare(&sql).map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values), media_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

pub(crate) fn search(conn: &Connection, query: &str) -> Result<Vec<CloudMedia>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = format!("%{}%", escape_like(query));
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {MEDIA_COLUMNS} FROM cloud_media m
             WHERE m.title LIKE ?1 ESCAPE '\\'
                OR COALESCE(m.episode_title, '') LIKE ?1 ESCAPE '\\'
                OR COALESCE(m.cast_names, '') LIKE ?1 ESCAPE '\\'
             ORDER BY m.indexed_at DESC, m.id DESC LIMIT 100"
        ))
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![pattern], media_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

pub(crate) fn recently_added(conn: &Connection, limit: i64) -> Result<Vec<CloudMedia>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {MEDIA_COLUMNS} FROM cloud_media m
             WHERE m.media_type IN ('movie', 'tvshow')
             ORDER BY COALESCE((SELECT MAX(c.indexed_at) FROM cloud_media c WHERE c.parent_id = m.id), m.indexed_at) DESC, m.id DESC LIMIT ?1"
        ))
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![limit.clamp(1, 200)], media_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

pub(crate) fn continue_watching(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<CloudMedia>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {MEDIA_COLUMNS} FROM cloud_media m
             WHERE m.media_type IN ('movie', 'tvepisode')
               AND m.resume_position_seconds > 0
               AND m.last_watched IS NOT NULL
               AND (m.duration_seconds IS NULL
                    OR m.duration_seconds <= 0
                    OR m.resume_position_seconds / m.duration_seconds < ?2)
             ORDER BY m.last_watched DESC, m.id DESC LIMIT ?1"
        ))
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![limit.clamp(1, 200), COMPLETE_AT], media_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

pub(crate) fn stats(conn: &Connection) -> Result<CloudStats, String> {
    conn.query_row(
        "SELECT
           (SELECT COUNT(*) FROM cloud_media WHERE media_type = 'movie'),
           (SELECT COUNT(*) FROM cloud_media WHERE media_type = 'tvshow'),
           (SELECT COUNT(*) FROM cloud_media WHERE media_type = 'tvepisode'),
           (SELECT COALESCE(SUM(file_size_bytes), 0) FROM cloud_media)",
        [],
        |row| {
            Ok(CloudStats {
                movies: row.get(0)?,
                shows: row.get(1)?,
                episodes: row.get(2)?,
                bytes: row.get(3)?,
            })
        },
    )
    .map_err(|error| error.to_string())
}


/// SV parity: at 93% the resume point clears and the title counts as watched.
pub(crate) fn update_progress(
    conn: &Connection,
    id: i64,
    position: f64,
    duration: f64,
) -> Result<(), String> {
    let position = position.max(0.0);
    let duration = duration.max(0.0);
    let complete = duration > 0.0 && position >= duration * COMPLETE_AT;
    let resume = if complete {
        0.0
    } else if duration > 0.0 {
        position.min(duration)
    } else {
        position
    };
    let changed = conn
        .execute(
            "UPDATE cloud_media SET
               duration_seconds = CASE WHEN ?2 > 0 THEN ?2 ELSE duration_seconds END,
               resume_position_seconds = ?3,
               last_watched = ?4
             WHERE id = ?1",
            params![id, duration, resume, iso_now()],
        )
        .map_err(|error| error.to_string())?;
    if changed == 0 {
        return Err("That Cloud item no longer exists.".into());
    }
    Ok(())
}

pub(crate) fn clear_progress(conn: &Connection, id: i64) -> Result<(), String> {
    let changed = conn
        .execute(
            "UPDATE cloud_media SET resume_position_seconds = 0, last_watched = NULL
             WHERE id = ?1",
            params![id],
        )
        .map_err(|error| error.to_string())?;
    if changed == 0 {
        return Err("That Cloud item no longer exists.".into());
    }
    Ok(())
}

pub(crate) fn mark_complete(conn: &Connection, id: i64, watched: bool) -> Result<(), String> {
    let changed = if watched {
        conn.execute(
            "UPDATE cloud_media SET resume_position_seconds = 0, last_watched = ?2
             WHERE id = ?1",
            params![id, iso_now()],
        )
    } else {
        conn.execute(
            "UPDATE cloud_media SET resume_position_seconds = 0, last_watched = NULL
             WHERE id = ?1",
            params![id],
        )
    }
    .map_err(|error| error.to_string())?;
    if changed == 0 {
        return Err("That Cloud item no longer exists.".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Fix Match / series refresh
// ---------------------------------------------------------------------------

fn apply_show_metadata(
    conn: &Connection,
    id: i64,
    metadata: &enrich::MediaMetadata,
) -> Result<(), String> {
    conn.execute(
        "UPDATE cloud_media SET
           title = CASE WHEN trim(?2) <> '' THEN ?2 ELSE title END,
           year = COALESCE(?3, year),
           overview = COALESCE(?4, overview),
           poster_path = COALESCE(?5, poster_path),
           cast_names = COALESCE(?6, cast_names),
           director = COALESCE(?7, director),
           tmdb_id = COALESCE(?8, tmdb_id),
           imdb_id = COALESCE(?9, imdb_id),
           indexed_at = ?10
         WHERE id = ?1",
        params![
            id,
            metadata.title,
            metadata.year,
            metadata.overview,
            metadata.poster,
            metadata.cast_names,
            metadata.director,
            metadata.tmdb_id,
            metadata.imdb_id,
            crate::db::now(),
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn apply_playable_metadata(
    conn: &Connection,
    id: i64,
    metadata: &enrich::MediaMetadata,
) -> Result<(), String> {
    conn.execute(
        "UPDATE cloud_media SET
           title = CASE WHEN trim(?2) <> '' THEN ?2 ELSE title END,
           year = COALESCE(?3, year),
           overview = COALESCE(?4, overview),
           poster_path = COALESCE(?5, poster_path),
           cast_names = COALESCE(?6, cast_names),
           director = COALESCE(?7, director),
           tmdb_id = COALESCE(?8, tmdb_id),
           imdb_id = COALESCE(?9, imdb_id),
           duration_seconds = COALESCE(NULLIF(duration_seconds, 0), ?10),
           indexed_at = ?11
         WHERE id = ?1",
        params![
            id,
            metadata.title,
            metadata.year,
            metadata.overview,
            metadata.poster,
            metadata.cast_names,
            metadata.director,
            metadata.tmdb_id,
            metadata.imdb_id,
            metadata.runtime_seconds,
            crate::db::now(),
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn apply_episode_list(
    conn: &Connection,
    show_id: i64,
    series_tmdb_id: Option<i64>,
    episodes: &[enrich::EpisodeEntry],
) -> Result<(), String> {
    for entry in episodes {
        conn.execute(
            "UPDATE cloud_media SET
               episode_title = COALESCE(?2, episode_title),
               still_path = COALESCE(?3, still_path),
               overview = COALESCE(?4, overview)
             WHERE parent_id = ?1 AND season_number = ?5 AND episode_number = ?6",
            params![
                show_id,
                entry.metadata.episode_title,
                entry.metadata.still,
                entry.metadata.overview,
                entry.season,
                entry.episode,
            ],
        )
        .map_err(|error| error.to_string())?;
        if let Some(tmdb_id) = series_tmdb_id {
            save_episode_metadata(conn, tmdb_id, entry.season, entry.episode, &entry.metadata)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_folders(state: State<'_, AppState>) -> Result<Vec<CloudFolder>, String> {
    let conn = state.db.conn();
    list_folders(&conn).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cloud_add_folder(
    input: String,
    state: State<'_, AppState>,
) -> Result<CloudFolder, String> {
    let folder_id = drive::folder_id_from_input(&input)?;
    let file = drive::file_meta(&state, &folder_id).await?;
    if !file.is_folder() {
        return Err("That Drive item is not a folder.".into());
    }
    if file.trashed {
        return Err("That Drive folder is in the trash.".into());
    }
    let conn = state.db.conn();
    add_folder(&conn, &folder_id, &file.name).map_err(|error| error.to_string())
}

/// Every folder in the connected Drive account, for picking one to track.
#[tauri::command]
pub async fn cloud_notifications(
    state: State<'_, AppState>,
) -> Result<Vec<CloudNotification>, String> {
    let conn = state.db.conn();
    list_notifications(&conn, 50)
}

#[tauri::command]
pub async fn cloud_notifications_mark_read(state: State<'_, AppState>) -> Result<u32, String> {
    let conn = state.db.conn();
    let marked = mark_notifications_read(&conn)?;
    Ok(u32::try_from(marked).unwrap_or(u32::MAX))
}

#[tauri::command]
pub async fn cloud_drive_folders(
    state: State<'_, AppState>,
) -> Result<Vec<CloudDriveFolder>, String> {
    let files = drive::list_all_folders(&state).await?;
    Ok(files
        .into_iter()
        .filter(|file| file.is_folder() && !file.trashed)
        .map(|file| CloudDriveFolder {
            id: file.id,
            name: file.name,
            modified_time: file.modified_time,
        })
        .collect())
}

#[tauri::command]
pub async fn cloud_remove_folder(
    id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<CloudFolder>, String> {
    let conn = state.db.conn();
    remove_folder(&conn, id).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cloud_library(
    filter: CloudLibraryFilter,
    state: State<'_, AppState>,
) -> Result<Vec<CloudMedia>, String> {
    let conn = state.db.conn();
    query_library(&conn, &filter)
}

#[tauri::command]
pub async fn cloud_episodes(
    show_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<CloudMedia>, String> {
    let conn = state.db.conn();
    episodes(&conn, show_id)
}

#[tauri::command]
pub async fn cloud_media_info(
    id: i64,
    state: State<'_, AppState>,
) -> Result<CloudMedia, String> {
    let conn = state.db.conn();
    media_info(&conn, id)
}

#[tauri::command]
pub async fn cloud_recently_added(
    limit: i64,
    state: State<'_, AppState>,
) -> Result<Vec<CloudMedia>, String> {
    let conn = state.db.conn();
    recently_added(&conn, limit)
}

#[tauri::command]
pub async fn cloud_continue_watching(
    limit: i64,
    state: State<'_, AppState>,
) -> Result<Vec<CloudMedia>, String> {
    let conn = state.db.conn();
    continue_watching(&conn, limit)
}

#[tauri::command]
pub async fn cloud_stats(state: State<'_, AppState>) -> Result<CloudStats, String> {
    let conn = state.db.conn();
    stats(&conn)
}

#[tauri::command]
pub async fn cloud_search(
    query: String,
    state: State<'_, AppState>,
) -> Result<Vec<CloudMedia>, String> {
    let conn = state.db.conn();
    search(&conn, &query)
}


#[tauri::command]
pub async fn cloud_update_progress(
    id: i64,
    position: f64,
    duration: f64,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = state.db.conn();
    update_progress(&conn, id, position, duration)
}

#[tauri::command]
pub async fn cloud_clear_progress(
    id: i64,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = state.db.conn();
    clear_progress(&conn, id)
}

#[tauri::command]
pub async fn cloud_mark_complete(
    id: i64,
    watched: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = state.db.conn();
    mark_complete(&conn, id, watched)
}

#[tauri::command]
pub async fn cloud_fix_match(
    id: i64,
    tmdb_id: i64,
    media_type: String,
    state: State<'_, AppState>,
) -> Result<CloudMedia, String> {
    let item = {
        let conn = state.db.conn();
        media_info(&conn, id)?
    };
    let series = media_type.eq_ignore_ascii_case("tv")
        || media_type.eq_ignore_ascii_case("series")
        || media_type.eq_ignore_ascii_case("tvshow")
        || media_type.eq_ignore_ascii_case("show");
    if !series && !media_type.eq_ignore_ascii_case("movie") {
        return Err("media_type must be movie or tv".into());
    }
    if series && item.media_type != "tvshow" {
        return Err("That Cloud item is not a show.".into());
    }
    if !series && item.media_type != "movie" {
        return Err("That Cloud item is not a movie.".into());
    }

    let key = settings::tmdb_key_for(&state);
    let metadata = enrich::title_by_tmdb(&state.http, &key, tmdb_id, series)
        .await
        .ok_or_else(|| "TMDB has no record for that id.".to_string())?;
    let episode_list = if series {
        enrich::show_episodes(&state.http, &metadata).await
    } else {
        Vec::new()
    };

    {
        let conn = state.db.conn();
        if series {
            apply_show_metadata(&conn, id, &metadata)?;
            apply_episode_list(&conn, id, metadata.tmdb_id, &episode_list)?;
        } else {
            apply_playable_metadata(&conn, id, &metadata)?;
        }
    }
    let conn = state.db.conn();
    media_info(&conn, id)
}

#[tauri::command]
pub async fn cloud_refresh_series(
    show_id: i64,
    state: State<'_, AppState>,
) -> Result<CloudMedia, String> {
    let show = {
        let conn = state.db.conn();
        media_info(&conn, show_id)?
    };
    if show.media_type != "tvshow" {
        return Err("That Cloud item is not a show.".into());
    }
    if show.tmdb_id.is_none() && show.imdb_id.is_none() {
        return Err("This show has no metadata match yet. Use Fix Match first.".into());
    }

    let key = settings::tmdb_key_for(&state);
    let mut metadata = enrich::MediaMetadata {
        title: show.title.clone(),
        year: show.year,
        overview: show.overview.clone(),
        poster: show.poster_path.clone(),
        tmdb_id: show.tmdb_id,
        imdb_id: show.imdb_id.clone(),
        ..enrich::MediaMetadata::default()
    };
    if let Some(tmdb_id) = show.tmdb_id
        && let Some(fresh) = enrich::title_by_tmdb(&state.http, &key, tmdb_id, true).await
    {
        metadata = merge_metadata(&metadata, fresh);
    }
    let episode_list = enrich::show_episodes(&state.http, &metadata).await;

    {
        let conn = state.db.conn();
        apply_show_metadata(&conn, show_id, &metadata)?;
        apply_episode_list(&conn, show_id, metadata.tmdb_id, &episode_list)?;
    }
    let conn = state.db.conn();
    media_info(&conn, show_id)
}

/// Keeps the old value wherever the fresh record has nothing.
fn merge_metadata(old: &enrich::MediaMetadata, fresh: enrich::MediaMetadata) -> enrich::MediaMetadata {
    enrich::MediaMetadata {
        title: if fresh.title.trim().is_empty() {
            old.title.clone()
        } else {
            fresh.title
        },
        year: fresh.year.or(old.year),
        overview: fresh.overview.or_else(|| old.overview.clone()),
        poster: fresh.poster.or_else(|| old.poster.clone()),
        cast_names: fresh.cast_names.or_else(|| old.cast_names.clone()),
        director: fresh.director.or_else(|| old.director.clone()),
        tmdb_id: fresh.tmdb_id.or(old.tmdb_id),
        imdb_id: fresh.imdb_id.or_else(|| old.imdb_id.clone()),
        runtime_seconds: fresh.runtime_seconds.or(old.runtime_seconds),
        episode_title: fresh.episode_title.or_else(|| old.episode_title.clone()),
        still: fresh.still.or_else(|| old.still.clone()),
        air_date: fresh.air_date.or_else(|| old.air_date.clone()),
        rating: fresh.rating.or(old.rating),
    }
}

/// Whether a scan may run: Cloud has a Drive session (scan.rs checks the lock).
pub(crate) async fn require_drive(state: &AppState) -> Result<(), String> {
    match drive::load_token(state)? {
        Some(_) => Ok(()),
        None => Err(drive::NOT_CONNECTED.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Archive cache commands
// ---------------------------------------------------------------------------

fn cache_config(state: &AppState) -> Result<cache::CacheConfig, String> {
    Ok(cache::CacheConfig::from_settings(&settings::load(state)?))
}

#[tauri::command]
pub async fn cloud_cache_info(
    state: State<'_, AppState>,
) -> Result<cache::CloudCacheInfo, String> {
    let config = cache_config(&state)?;
    state.cloud.cache.info(&config)
}

#[tauri::command]
pub async fn cloud_cache_clear(
    state: State<'_, AppState>,
) -> Result<cache::CloudCacheInfo, String> {
    let config = cache_config(&state)?;
    state.cloud.cache.clear(&config)
}

#[tauri::command]
pub async fn cloud_cache_cleanup(
    state: State<'_, AppState>,
) -> Result<cache::CloudCacheInfo, String> {
    let config = cache_config(&state)?;
    state.cloud.cache.cleanup(&config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_timestamps_round_through_the_clock() {
        assert_eq!(iso_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_timestamp(86_400_000), "1970-01-02T00:00:00Z");
        assert_eq!(iso_timestamp(1_700_000_000_000), "2023-11-14T22:13:20Z");
        // ISO text sorts like the clock it describes.
        assert!(iso_timestamp(1_000) < iso_timestamp(2_000));
    }

    #[test]
    fn like_patterns_escape_their_wildcards() {
        assert_eq!(escape_like("100%"), "100\\%");
        assert_eq!(escape_like("a_b"), "a\\_b");
        assert_eq!(escape_like("back\\slash"), "back\\\\slash");
        assert_eq!(escape_like("plain"), "plain");
    }

    #[test]
    fn kind_filters_follow_the_frontend_names() {
        assert_eq!(kind_filter(Some("movie"), None), vec!["movie"]);
        assert_eq!(kind_filter(Some("tv"), None), vec!["tvshow"]);
        assert_eq!(kind_filter(Some("series"), None), vec!["tvshow"]);
        assert_eq!(kind_filter(None, Some(7)), vec!["tvepisode"]);
        assert_eq!(kind_filter(None, None), vec!["movie", "tvshow"]);
        assert!(kind_filter(Some("nonsense"), None).is_empty());
    }
}
