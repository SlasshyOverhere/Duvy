//! Cloud playback: the `duvy-cloud://<media-id>` handle, the stream resolver
//! and the Cloud-owned progress sink.
//!
//! Cloud sessions write only `cloud_media`'s resume/watch fields. Duvy's
//! `progress` and `watched` tables are never touched from here.

use super::{archive, cache, ddl, drive, library, parse, proxy, settings};
use crate::{player, AppState};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, State};

pub(crate) const HANDLE: &str = "duvy-cloud://";

/// The event the Cloud UI listens to while an entry is prepared.
const PREPARE_EVENT: &str = "cloud:prepare";
/// Coalesce progress: at most one event per this many bytes.
const PROGRESS_STEP: u64 = 1024 * 1024;

/// Progress while a compressed entry is downloaded and inflated.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudPrepareEvent {
    pub id: i64,
    pub phase: String,
    pub received: u64,
    pub total: u64,
}

/// What the Cloud UI needs to start playback: the resolved source, where to
/// resume, and the title to show.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudStream {
    pub url: String,
    pub start_at: f64,
    pub title: String,
}

/// One Cloud copy of a title (Drive, direct link, or local folder), offered
/// in the main Duvy source picker.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudDriveSource {
    pub cloud_id: i64,
    pub label: String,
    pub size_bytes: Option<i64>,
    /// "drive" or "local": where this copy lives.
    pub kind: String,
}

/// Splits a main-app meta id into the ids Cloud rows are matched by:
/// `tt…` is IMDb, `tmdb:movie:123` / `tmdb:series:123` is TMDB.
fn meta_id_keys(meta_id: &str, imdb_id: Option<&str>) -> (Option<String>, Option<i64>) {
    let meta_id = meta_id.trim();
    let imdb = imdb_id
        .map(str::trim)
        .filter(|value| value.starts_with("tt"))
        .map(str::to_string)
        .or_else(|| meta_id.starts_with("tt").then(|| meta_id.to_string()));
    let tmdb = meta_id
        .strip_prefix("tmdb:")
        .and_then(|rest| rest.rsplit(':').next())
        .and_then(|digits| digits.parse::<i64>().ok())
        .or_else(|| {
            meta_id
                .parse::<i64>()
                .ok()
                .filter(|value| *value > 0)
        });
    (imdb, tmdb)
}

pub(crate) fn drive_sources_for(
    conn: &Connection,
    meta_id: &str,
    imdb_id: Option<&str>,
    season: Option<i64>,
    episode: Option<i64>,
    title: Option<&str>,
    year: Option<i64>,
) -> Result<Vec<CloudDriveSource>, String> {
    let (imdb, tmdb) = meta_id_keys(meta_id, imdb_id);
    let episode_query = season.is_some() && episode.is_some();
    let kind_expr = "CASE WHEN m.cloud_folder_id LIKE 'local:%' THEN 'local' ELSE 'drive' END";
    let sql = if episode_query {
        format!(
            "SELECT m.id, COALESCE(NULLIF(m.episode_title, ''), m.title), m.file_size_bytes, {kind_expr}
             FROM cloud_media m LEFT JOIN cloud_media p ON p.id = m.parent_id
             WHERE m.media_type = 'tvepisode' AND m.season_number = ?3 AND m.episode_number = ?4
               AND ((?1 IS NOT NULL AND (m.tmdb_id = ?1 OR p.tmdb_id = ?1))
                    OR (?2 IS NOT NULL AND (m.imdb_id = ?2 OR p.imdb_id = ?2)))
             ORDER BY m.id"
        )
    } else {
        format!(
            "SELECT m.id, m.title, m.file_size_bytes, {kind_expr}
             FROM cloud_media m
             WHERE m.media_type = 'movie'
               AND ((?1 IS NOT NULL AND m.tmdb_id = ?1)
                    OR (?2 IS NOT NULL AND m.imdb_id = ?2))
             ORDER BY m.id"
        )
    };
    let mut stmt = conn.prepare(&sql).map_err(|error| error.to_string())?;
    let values: Vec<rusqlite::types::Value> = if episode_query {
        vec![
            tmdb.map(rusqlite::types::Value::from).unwrap_or(rusqlite::types::Value::Null),
            imdb.clone().map(rusqlite::types::Value::from).unwrap_or(rusqlite::types::Value::Null),
            season.map(rusqlite::types::Value::from).unwrap_or(rusqlite::types::Value::Null),
            episode.map(rusqlite::types::Value::from).unwrap_or(rusqlite::types::Value::Null),
        ]
    } else {
        vec![
            tmdb.map(rusqlite::types::Value::from).unwrap_or(rusqlite::types::Value::Null),
            imdb.clone().map(rusqlite::types::Value::from).unwrap_or(rusqlite::types::Value::Null),
        ]
    };
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values), |row| {
            Ok(CloudDriveSource {
                cloud_id: row.get(0)?,
                label: row.get(1)?,
                size_bytes: row.get(2)?,
                kind: row.get(3)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    if !rows.is_empty() {
        return Ok(rows);
    }
    // No id match: the title being opened may carry neither a TMDB nor an
    // IMDb id (an anime addon's `kitsu:` id), or the Cloud row may have
    // been indexed before enrichment could name it. Fall back to the
    // show/movie title the caller is looking at, still pinned to the same
    // season/episode and, when both sides know it, the same year.
    let wanted = title.map(parse::normalize_title).filter(|t| !t.is_empty());
    let Some(wanted) = wanted else {
        return Ok(rows);
    };
    let year_ok = |got: Option<i64>| match (year, got) {
        (Some(want), Some(got)) => want == got,
        _ => true,
    };
    if episode_query {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT m.id, COALESCE(NULLIF(m.episode_title, ''), m.title),
                        m.file_size_bytes, {kind_expr}, p.title, p.year
                 FROM cloud_media m LEFT JOIN cloud_media p ON p.id = m.parent_id
                 WHERE m.media_type = 'tvepisode'
                   AND m.season_number = ?1 AND m.episode_number = ?2
                 ORDER BY m.id"
            ))
            .map_err(|error| error.to_string())?;
        let found = stmt
            .query_map(params![season, episode], |row| {
                Ok((
                    CloudDriveSource {
                        cloud_id: row.get(0)?,
                        label: row.get(1)?,
                        size_bytes: row.get(2)?,
                        kind: row.get(3)?,
                    },
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                ))
            })
            .map_err(|error| error.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| error.to_string())?;
        return Ok(found
            .into_iter()
            .filter(|(_, parent, parent_year)| {
                parent.as_deref().is_some_and(|parent| {
                    parse::normalize_title(parent) == wanted && year_ok(*parent_year)
                })
            })
            .map(|(source, _, _)| source)
            .collect());
    }
    let mut stmt = conn
        .prepare(&format!(
            "SELECT m.id, m.title, m.file_size_bytes, {kind_expr}, m.year
             FROM cloud_media m
             WHERE m.media_type = 'movie'
             ORDER BY m.id"
        ))
        .map_err(|error| error.to_string())?;
    let found = stmt
        .query_map([], |row| {
            Ok((
                CloudDriveSource {
                    cloud_id: row.get(0)?,
                    label: row.get(1)?,
                    size_bytes: row.get(2)?,
                    kind: row.get(3)?,
                },
                row.get::<_, Option<i64>>(4)?,
            ))
        })
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(found
        .into_iter()
        .filter(|(source, got_year)| {
            parse::normalize_title(&source.label) == wanted && year_ok(*got_year)
        })
        .map(|(source, _)| source)
        .collect())
}

// ---------------------------------------------------------------------------
// Handles
// ---------------------------------------------------------------------------

pub(crate) fn is_cloud_handle(value: &str) -> bool {
    value
        .trim()
        .get(..HANDLE.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(HANDLE))
}

/// `duvy-cloud://12` -> `12`. Anything else, including zero and negatives, is
/// refused.
pub(crate) fn parse_handle(value: &str) -> Result<i64, String> {
    let value = value.trim();
    let rest = value
        .get(HANDLE.len()..)
        .filter(|_| is_cloud_handle(value))
        .ok_or_else(|| "That is not a Cloud media handle.".to_string())?;
    let id: i64 = rest
        .parse()
        .map_err(|_| "That is not a Cloud media handle.".to_string())?;
    if id <= 0 {
        return Err("That is not a Cloud media handle.".into());
    }
    Ok(id)
}

pub(crate) fn handle_id(value: &str) -> Option<i64> {
    is_cloud_handle(value)
        .then(|| parse_handle(value).ok())
        .flatten()
}

// ---------------------------------------------------------------------------
// Resolving a source
// ---------------------------------------------------------------------------

/// Drive rows store `gdrive:<id>` in `file_path`; only an imported file has a
/// real local path.
fn local_file_path(conn: &Connection, id: i64) -> Result<Option<String>, String> {
    let path: Option<String> = conn
        .query_row(
            "SELECT file_path FROM cloud_media WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .flatten();
    Ok(path.filter(|path| {
        let path = path.trim();
        // Archive entries are `zip://` or `ddl://`: remote, not an imported file.
        !path.is_empty()
            && !path.starts_with("gdrive:")
            && !path.starts_with("zip://")
            && !path.starts_with("ddl://")
    }))
}

/// One indexed archive entry, read straight from the `cloud_media` row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ArchiveEntryRow {
    archive_id: String,
    archive_format: String,
    entry_path: String,
    data_start: u64,
    compressed_size: u64,
    uncompressed_size: u64,
    crc32: u32,
    method: u16,
}

fn positive(value: Option<i64>, what: &str) -> Result<u64, String> {
    let value = value.ok_or_else(|| format!("That archive entry has no {what}."))?;
    u64::try_from(value).map_err(|_| format!("That archive entry has an invalid {what}."))
}

/// Reads the ZIP fields when the row is an archive entry; `None` otherwise.
fn archive_entry(conn: &Connection, id: i64) -> Result<Option<ArchiveEntryRow>, String> {
    let row = conn
        .query_row(
            "SELECT COALESCE(parent_zip_id, cloud_file_id), COALESCE(archive_format, 'zip'),
                    zip_entry_path,
                    zip_data_start_offset, zip_compressed_size, zip_uncompressed_size,
                    zip_crc32, zip_compression_method
             FROM cloud_media WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some((archive_id, archive_format, entry_path, data_start, compressed, uncompressed, crc, method)) = row
    else {
        return Ok(None);
    };
    let Some(entry_path) = entry_path else {
        return Ok(None);
    };
    let archive_id =
        archive_id.ok_or("That archive entry is no longer attached to an archive.")?;
    Ok(Some(ArchiveEntryRow {
        archive_id,
        archive_format: archive_format.unwrap_or_else(|| "zip".to_string()),
        entry_path,
        data_start: positive(data_start, "data offset")?,
        compressed_size: positive(compressed, "compressed size")?,
        uncompressed_size: positive(uncompressed, "uncompressed size")?,
        crc32: u32::try_from(positive(crc, "CRC")?).map_err(|_| "That archive entry has an invalid CRC.".to_string())?,
        method: u16::try_from(positive(method, "compression method")?)
            .map_err(|_| "That archive entry has an invalid compression method.".to_string())?,
    }))
}

fn stream_title(media: &library::CloudMedia) -> String {
    media
        .episode_title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| media.title.clone())
}

pub(crate) async fn stream(
    app: &AppHandle,
    state: &AppState,
    id: i64,
) -> Result<CloudStream, String> {
    let (media, local, entry, ddl_url, local_archive) = {
        let conn = state.db.conn();
        let media = library::media_info(&conn, id)?;
        let local = local_file_path(&conn, id)?;
        let entry = archive_entry(&conn, id)?;
        // A direct-link entry needs no Drive account: its upstream is the URL.
        let ddl_url = match &entry {
            Some(entry) => ddl::source_url(&conn, &entry.archive_id)?,
            None => None,
        };
        // A local-folder entry needs no account either: its upstream is a file.
        let local_archive = match &entry {
            Some(entry) => library::local_archive_path(&conn, &entry.archive_id)?,
            None => None,
        };
        (media, local, entry, ddl_url, local_archive)
    };
    let url = if let Some(entry) = entry {
        // A Drive archive entry needs the same account as its archive.
        if ddl_url.is_none()
            && local_archive.is_none()
            && drive::load_token(state)?.is_none()
        {
            return Err(drive::NOT_CONNECTED.into());
        }
        resolve_archive(app, state, id, &entry, ddl_url.as_deref(), local_archive.as_deref())
            .await?
    } else if let Some(path) = local {
        path
    } else {
        let file_id = media
            .cloud_file_id
            .clone()
            .ok_or("That Cloud item has no Drive file.")?;
        // The proxy refreshes per request, but a disconnected account cannot
        // refresh at all: say so before the player starts.
        if drive::load_token(state)?.is_none() {
            return Err(drive::NOT_CONNECTED.into());
        }
        let size = media
            .file_size_bytes
            .and_then(|size| u64::try_from(size).ok());
        proxy::start(app, state, proxy::UpstreamSpec::whole(&file_id, size)).await?
    };
    Ok(CloudStream {
        url,
        start_at: media.resume_position_seconds.max(0.0),
        title: stream_title(&media),
    })
}

/// Stored entries stream from their byte range; deflated ones are prepared
/// into the cache and played as a local file. The upstream is Drive, a
/// direct link, or a local file depending on where the archive lives.
async fn resolve_archive(
    app: &AppHandle,
    state: &AppState,
    id: i64,
    entry: &ArchiveEntryRow,
    ddl_url: Option<&str>,
    local_archive: Option<&str>,
) -> Result<String, String> {
    match entry.method {
        archive::entry::METHOD_STORE => {
            let (start, end) = archive::entry_range(entry.data_start, entry.compressed_size)
                .ok_or("That archive entry is empty.")?;
            let content_type = archive::content_type_for(&entry.entry_path).to_string();
            let spec = if let Some(path) = local_archive {
                proxy::UpstreamSpec::local(path, start, Some(end - start + 1), content_type)
            } else if let Some(url) = ddl_url {
                proxy::UpstreamSpec::direct(url, start, Some(end - start + 1), content_type)
            } else {
                proxy::UpstreamSpec {
                    source: entry.archive_id.clone(),
                    url: None,
                    local: None,
                    start,
                    len: Some(end - start + 1),
                    content_type,
                }
            };
            proxy::start(app, state, spec).await
        }
        archive::entry::METHOD_DEFLATE => {
            let prepared = if let Some(path) = local_archive {
                prepare_local_deflate(app, state, id, entry, path).await?
            } else {
                prepare_deflate(app, state, id, entry, ddl_url).await?
            };
            let path = prepared.to_string_lossy().to_string();
            // The extension comes from the entry name, so mpv accepts it.
            if let Err(error) = player::validate_media_url(&path) {
                state.cloud.cache.unpin(&prepared);
                return Err(error);
            }
            Ok(path)
        }
        archive::METHOD_EXTRACT_ONLY => {
            if ddl_url.is_some() {
                return Err(
                    "Extracting this entry from a direct link is not supported yet.".into(),
                );
            }
            let prepared = prepare_extract_only(app, state, id, entry, local_archive).await?;
            let path = prepared.to_string_lossy().to_string();
            if let Err(error) = player::validate_media_url(&path) {
                state.cloud.cache.unpin(&prepared);
                return Err(error);
            }
            Ok(path)
        }
        other => Err(format!(
            "That archive entry uses an unsupported compression method ({other})."
        )),
    }
}

/// Returns a verified cached file for a deflated entry, extracting it once.
async fn prepare_deflate(
    app: &AppHandle,
    state: &AppState,
    id: i64,
    entry: &ArchiveEntryRow,
    ddl_url: Option<&str>,
) -> Result<PathBuf, String> {
    let config = cache::CacheConfig::from_settings(&settings::load(state)?);
    let key = cache::CacheKey::new(
        &entry.archive_id,
        &entry.entry_path,
        entry.crc32,
        entry.uncompressed_size,
        &archive::entry_extension(&entry.entry_path),
    );
    if let Some(path) = state.cloud.cache.inspect(&config, &key) {
        state.cloud.cache.pin(&path);
        return Ok(path);
    }
    let prepare = state.cloud.cache.begin(&config, &key).await?;
    let path = download_and_extract(app, state, id, entry, ddl_url, prepare).await?;
    // Bound the cache after the new entry is in place.
    if let Err(error) = state.cloud.cache.enforce(&config) {
        eprintln!("[cloud cache] could not enforce the cache policy: {error}");
    }
    Ok(path)
}

/// Returns a verified cached file for a deflated entry of a local archive,
/// inflating straight from the archive file (no download step).
async fn prepare_local_deflate(
    app: &AppHandle,
    state: &AppState,
    id: i64,
    entry: &ArchiveEntryRow,
    local_path: &str,
) -> Result<PathBuf, String> {
    use std::io::{Read, Seek, SeekFrom};
    let config = cache::CacheConfig::from_settings(&settings::load(state)?);
    let key = cache::CacheKey::new(
        &entry.archive_id,
        &entry.entry_path,
        entry.crc32,
        entry.uncompressed_size,
        &archive::entry_extension(&entry.entry_path),
    );
    if let Some(path) = state.cloud.cache.inspect(&config, &key) {
        state.cloud.cache.pin(&path);
        return Ok(path);
    }
    let prepare = state.cloud.cache.begin(&config, &key).await?;
    let total = entry.uncompressed_size;
    emit_prepare(app, id, "extracting", 0, total);
    {
        let mut input = std::fs::File::open(local_path)
            .map_err(|error| format!("Could not open the local archive: {error}"))?;
        input
            .seek(SeekFrom::Start(entry.data_start))
            .map_err(|error| format!("Could not seek into the local archive: {error}"))?;
        let output = std::fs::File::create(prepare.part_path())
            .map_err(|error| format!("Could not open the Cloud cache file: {error}"))?;
        let mut writer = archive::CancelWriter::new(std::io::BufWriter::new(output), || {
            prepare.is_cancelled()
        });
        archive::extract_entry(
            input.take(entry.compressed_size),
            &mut writer,
            entry.method,
            entry.uncompressed_size,
            entry.crc32,
        )?;
        writer
            .flush()
            .map_err(|error| format!("Could not write the extracted entry: {error}"))?;
    }
    if prepare.is_cancelled() {
        emit_prepare(app, id, "cancelled", total, total);
        return Err("Playback preparation was cancelled.".into());
    }
    emit_prepare(app, id, "ready", total, total);
    let path = prepare.finalize(entry.uncompressed_size)?;
    if let Err(error) = state.cloud.cache.enforce(&config) {
        eprintln!("[cloud cache] could not enforce the cache policy: {error}");
    }
    Ok(path)
}

async fn download_and_extract(
    app: &AppHandle,
    state: &AppState,
    id: i64,
    entry: &ArchiveEntryRow,
    ddl_url: Option<&str>,
    prepare: cache::Prepare,
) -> Result<PathBuf, String> {
    let total = entry.uncompressed_size;
    let (start, end) = archive::entry_range(entry.data_start, entry.compressed_size)
        .ok_or("That archive entry is empty.")?;
    emit_prepare(app, id, "downloading", 0, total);
    let response = match ddl_url {
        Some(url) => ddl::url_range_response(state, url, start, end).await?,
        None => drive::get_range_response(state, &entry.archive_id, start, end).await?,
    };

    let download = prepare.download_path().to_path_buf();
    {
        let mut writer = std::io::BufWriter::new(
            std::fs::File::create(&download)
                .map_err(|error| format!("Could not open the Cloud cache file: {error}"))?,
        );
        let mut response = response;
        let mut received = 0u64;
        let mut emitted = 0u64;
        loop {
            if prepare.is_cancelled() {
                emit_prepare(app, id, "cancelled", received, total);
                return Err("Playback preparation was cancelled.".into());
            }
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    received += chunk.len() as u64;
                    if received > entry.compressed_size {
                        return Err("The archive sent more bytes than the entry holds.".into());
                    }
                    writer
                        .write_all(&chunk)
                        .map_err(|error| format!("Could not write the Cloud cache file: {error}"))?;
                    if received - emitted >= PROGRESS_STEP {
                        emitted = received;
                        emit_prepare(app, id, "downloading", received, total);
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    return Err(format!(
                        "The archive download failed: {}",
                        crate::redact::text(&error.without_url().to_string())
                    ));
                }
            }
        }
        writer
            .flush()
            .map_err(|error| format!("Could not write the Cloud cache file: {error}"))?;
        if received != entry.compressed_size {
            return Err(format!(
                "The archive sent {received} of {} bytes.",
                entry.compressed_size
            ));
        }
    }

    if prepare.is_cancelled() {
        emit_prepare(app, id, "cancelled", entry.compressed_size, total);
        return Err("Playback preparation was cancelled.".into());
    }
    emit_prepare(app, id, "extracting", 0, total);
    {
        let input = std::fs::File::open(&download)
            .map_err(|error| format!("Could not read the Cloud cache file: {error}"))?;
        let output = std::fs::File::create(prepare.part_path())
            .map_err(|error| format!("Could not open the Cloud cache file: {error}"))?;
        let mut writer = archive::CancelWriter::new(std::io::BufWriter::new(output), || {
            prepare.is_cancelled()
        });
        archive::extract_entry(
            std::io::BufReader::new(input),
            &mut writer,
            entry.method,
            entry.uncompressed_size,
            entry.crc32,
        )?;
        writer
            .flush()
            .map_err(|error| format!("Could not write the extracted entry: {error}"))?;
    }
    if prepare.is_cancelled() {
        emit_prepare(app, id, "cancelled", total, total);
        return Err("Playback preparation was cancelled.".into());
    }
    emit_prepare(app, id, "ready", total, total);
    prepare.finalize(entry.uncompressed_size)
}

/// Returns a verified cached file for an extract-only entry (solid RAR, 7z,
/// TAR.GZ), materialized by the format module that owns the archive.
async fn prepare_extract_only(
    app: &AppHandle,
    state: &AppState,
    id: i64,
    entry: &ArchiveEntryRow,
    local_archive: Option<&str>,
) -> Result<PathBuf, String> {
    let config = cache::CacheConfig::from_settings(&settings::load(state)?);
    let key = cache::CacheKey::new(
        &entry.archive_id,
        &entry.entry_path,
        entry.crc32,
        entry.uncompressed_size,
        &archive::entry_extension(&entry.entry_path),
    );
    if let Some(path) = state.cloud.cache.inspect(&config, &key) {
        state.cloud.cache.pin(&path);
        return Ok(path);
    }
    let prepare = state.cloud.cache.begin(&config, &key).await?;
    let total = entry.uncompressed_size;

    let parsed = parse::parse_entry_path(&entry.entry_path).unwrap_or_else(|| parse::ParsedMedia {
        kind: parse::MediaKind::Movie,
        title: entry.entry_path.clone(),
        year: None,
        season: None,
        episode: None,
        episode_end: None,
    });
    let indexed = archive::IndexedEntry {
        name: entry
            .entry_path
            .rsplit('/')
            .next()
            .unwrap_or(&entry.entry_path)
            .to_string(),
        path: entry.entry_path.clone(),
        parsed,
        compression_method: archive::METHOD_EXTRACT_ONLY,
        local_header_offset: 0,
        data_start_offset: 0,
        compressed_size: entry.compressed_size,
        uncompressed_size: entry.uncompressed_size,
        crc32: entry.crc32,
    };

    emit_prepare(app, id, "extracting", 0, total);
    {
        let output = std::fs::File::create(prepare.part_path())
            .map_err(|error| format!("Could not open the Cloud cache file: {error}"))?;
        let mut writer = std::io::BufWriter::new(output);
        if let Some(path) = local_archive {
            let reader = super::local::LocalReader::open(std::path::Path::new(path))?;
            let size = std::fs::metadata(path)
                .map_err(|error| format!("Could not stat the local archive: {error}"))?
                .len();
            let name = std::path::Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| entry.archive_id.clone());
            archive::extract_only_entry_from(
                &reader,
                &entry.archive_format,
                &indexed,
                size,
                &name,
                None,
                &mut writer,
                &|| prepare.is_cancelled(),
            )
            .await?;
        } else {
            archive::extract_only_entry(
                state,
                &entry.archive_id,
                &entry.archive_format,
                &indexed,
                None,
                &mut writer,
                &|| prepare.is_cancelled(),
            )
            .await?;
        }
        writer
            .flush()
            .map_err(|error| format!("Could not write the extracted entry: {error}"))?;
    }
    if prepare.is_cancelled() {
        emit_prepare(app, id, "cancelled", total, total);
        return Err("Playback preparation was cancelled.".into());
    }
    if let Err(error) = state.cloud.cache.enforce(&config) {
        eprintln!("[cloud cache] could not enforce the cache policy: {error}");
    }
    emit_prepare(app, id, "ready", total, total);
    prepare.finalize(entry.uncompressed_size)
}

fn emit_prepare(app: &AppHandle, id: i64, phase: &str, received: u64, total: u64) {
    let _ = app.emit(
        PREPARE_EVENT,
        CloudPrepareEvent {
            id,
            phase: phase.to_string(),
            received,
            total,
        },
    );
}

pub(crate) async fn resolve_handle(
    app: &AppHandle,
    state: &AppState,
    handle: &str,
) -> Result<String, String> {
    let id = parse_handle(handle)?;
    stream(app, state, id).await.map(|stream| stream.url)
}

// ---------------------------------------------------------------------------
// Progress sink
// ---------------------------------------------------------------------------

/// Writes a Cloud session's progress to its `cloud_media` row, with
/// [`library::update_progress`]'s semantics: at 93% the resume point clears and
/// `last_watched` is stamped. Duvy's own progress rows are not involved.
pub(crate) fn save_progress(
    conn: &Connection,
    id: i64,
    position: f64,
    duration: f64,
) -> Result<(), String> {
    library::update_progress(conn, id, position, duration)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_stream_url(
    id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CloudStream, String> {
    stream(&app, &state, id).await
}

/// Drive copies of a title for the main Duvy source picker, matched by the
/// TMDB/IMDb ids the metadata carries, with the title/year as a fallback
/// for metadata whose ids neither side shares (e.g. an addon's `kitsu:` id).
#[tauri::command]
pub async fn cloud_streams_for(
    meta_id: String,
    imdb_id: Option<String>,
    season: Option<i64>,
    episode: Option<i64>,
    title: Option<String>,
    year: Option<i64>,
    state: State<'_, AppState>,
) -> Result<Vec<CloudDriveSource>, String> {
    let conn = state.db.conn();
    drive_sources_for(
        &conn,
        &meta_id,
        imdb_id.as_deref(),
        season,
        episode,
        title.as_deref(),
        year,
    )
}

#[tauri::command]
pub async fn cloud_stop_stream(state: State<'_, AppState>) -> Result<(), String> {
    state.cloud.stream.stop();
    // Also cancels an in-flight extraction and unpins cached files.
    state.cloud.cache.cancel();
    state.cloud.cache.release_all();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDb {
        path: PathBuf,
    }

    impl TempDb {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Self {
                path: std::env::temp_dir().join(format!(
                    "duvy-cloud-playback-test-{}-{id}.db",
                    std::process::id()
                )),
            }
        }

        fn open(&self) -> Connection {
            db::open(&self.path).expect("test database opens")
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm"] {
                let mut file = self.path.clone().into_os_string();
                file.push(suffix);
                let _ = std::fs::remove_file(PathBuf::from(file));
            }
        }
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    }

    fn insert(conn: &Connection, file_id: &str, file_path: Option<&str>) -> i64 {
        library::upsert_media(
            conn,
            &library::MediaRow {
                media_type: "movie".into(),
                title: "A Film".into(),
                file_path: file_path.map(str::to_string),
                cloud_file_id: Some(file_id.into()),
                ..library::MediaRow::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn handles_parse_only_a_positive_media_id() {
        assert_eq!(parse_handle("duvy-cloud://12").unwrap(), 12);
        assert_eq!(parse_handle(" DUVY-CLOUD://7 ").unwrap(), 7);
        assert!(is_cloud_handle("duvy-cloud://12"));
        assert!(is_cloud_handle("Duvy-Cloud://12"));
        for junk in [
            "",
            "duvy-cloud://",
            "duvy-cloud://abc",
            "duvy-cloud://0",
            "duvy-cloud://-3",
            "duvy-cloud://12/extra",
            "duvy-cloud:// 12",
            "https://example.com/12",
            "duvy-srv://12",
        ] {
            assert!(handle_id(junk).is_none(), "{junk}");
            if is_cloud_handle(junk) {
                assert!(parse_handle(junk).is_err(), "{junk}");
            }
        }
    }

    #[test]
    fn drive_sources_match_by_tmdb_and_imdb_for_movies_and_episodes() {
        let temp = TempDb::new();
        let conn = temp.open();
        let movie = library::upsert_media(
            &conn,
            &library::MediaRow {
                media_type: "movie".into(),
                title: "Apocalypto".into(),
                tmdb_id: Some(1579),
                imdb_id: Some("tt0479043".into()),
                cloud_file_id: Some("file-apocalypto".into()),
                file_size_bytes: Some(36_164_698_287),
                ..library::MediaRow::default()
            },
        )
        .unwrap();
        let show = library::upsert_media(
            &conn,
            &library::MediaRow {
                media_type: "tvshow".into(),
                title: "The 8 Show".into(),
                tmdb_id: Some(156484),
                imdb_id: Some("tt29929539".into()),
                cloud_file_id: Some("file-show".into()),
                ..library::MediaRow::default()
            },
        )
        .unwrap();
        library::upsert_media(
            &conn,
            &library::MediaRow {
                parent_id: Some(show),
                media_type: "tvepisode".into(),
                title: "S01E01".into(),
                episode_title: Some("Money Game".into()),
                season_number: Some(1),
                episode_number: Some(1),
                tmdb_id: Some(156484),
                imdb_id: Some("tt29929539".into()),
                cloud_file_id: Some("file-e01".into()),
                ..library::MediaRow::default()
            },
        )
        .unwrap();

        let by_imdb =
            drive_sources_for(&conn, "tt0479043", None, None, None, None, None).unwrap();
        assert_eq!(by_imdb.len(), 1);
        assert_eq!(by_imdb[0].cloud_id, movie);

        let by_tmdb =
            drive_sources_for(&conn, "tmdb:movie:1579", None, None, None, None, None).unwrap();
        assert_eq!(by_tmdb.len(), 1);
        assert_eq!(by_tmdb[0].label, "Apocalypto");

        let episode =
            drive_sources_for(&conn, "tt29929539", None, Some(1), Some(1), None, None).unwrap();
        assert_eq!(episode.len(), 1);
        assert_eq!(episode[0].label, "Money Game");

        let wrong_episode =
            drive_sources_for(&conn, "tt29929539", None, Some(1), Some(2), None, None).unwrap();
        assert!(wrong_episode.is_empty());
        let unknown =
            drive_sources_for(&conn, "tt0000001", None, None, None, None, None).unwrap();
        assert!(unknown.is_empty());
    }

    #[test]
    fn drive_sources_fall_back_to_title_when_no_id_is_shared() {
        // An anime opened through an addon's `kitsu:` id carries no TMDB or
        // IMDb id, and a show indexed before enrichment carries none either.
        // The title the caller is looking at still names the Drive copy.
        let temp = TempDb::new();
        let conn = temp.open();
        let show = library::upsert_media(
            &conn,
            &library::MediaRow {
                media_type: "tvshow".into(),
                title: "Takopi's Original Sin".into(),
                year: Some(2025),
                cloud_file_id: Some("file-takopi-show".into()),
                ..library::MediaRow::default()
            },
        )
        .unwrap();
        let episode = library::upsert_media(
            &conn,
            &library::MediaRow {
                parent_id: Some(show),
                media_type: "tvepisode".into(),
                title: "S01E01".into(),
                season_number: Some(1),
                episode_number: Some(1),
                cloud_file_id: Some("file-takopi-e01".into()),
                ..library::MediaRow::default()
            },
        )
        .unwrap();

        let found = drive_sources_for(
            &conn,
            "kitsu:60489",
            None,
            Some(1),
            Some(1),
            Some("Takopi's Original Sin"),
            Some(2025),
        )
        .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].cloud_id, episode);

        // A different show, episode or year must not borrow the row.
        let other_title = drive_sources_for(
            &conn,
            "kitsu:60489",
            None,
            Some(1),
            Some(1),
            Some("Some Other Show"),
            Some(2025),
        )
        .unwrap();
        assert!(other_title.is_empty());
        let wrong_episode = drive_sources_for(
            &conn,
            "kitsu:60489",
            None,
            Some(1),
            Some(2),
            Some("Takopi's Original Sin"),
            Some(2025),
        )
        .unwrap();
        assert!(wrong_episode.is_empty());
        let wrong_year = drive_sources_for(
            &conn,
            "kitsu:60489",
            None,
            Some(1),
            Some(1),
            Some("Takopi's Original Sin"),
            Some(1999),
        )
        .unwrap();
        assert!(wrong_year.is_empty());
    }

    #[test]
    fn cloud_progress_uses_the_93_percent_rule_and_leaves_duvy_rows_alone() {
        let temp = TempDb::new();
        let conn = temp.open();
        let id = insert(&conn, "file-1", None);

        save_progress(&conn, id, 500.0, 1000.0).unwrap();
        let info = library::media_info(&conn, id).unwrap();
        assert_eq!(
            info.resume_position_seconds, 500.0,
            "50% keeps the playhead"
        );
        assert_eq!(info.duration_seconds, Some(1000.0));
        assert!(info.last_watched.is_some());

        save_progress(&conn, id, 930.0, 1000.0).unwrap();
        let info = library::media_info(&conn, id).unwrap();
        assert_eq!(
            info.resume_position_seconds, 0.0,
            "93% clears the resume point"
        );
        assert!(info.last_watched.is_some(), "and stamps the watch time");

        assert_eq!(
            count(&conn, "progress"),
            0,
            "Duvy's progress table stays empty"
        );
        assert_eq!(count(&conn, "watched"), 0, "and watched stays empty too");
    }

    #[test]
    fn progress_for_a_vanished_row_is_an_error() {
        let temp = TempDb::new();
        let conn = temp.open();
        assert!(save_progress(&conn, 999, 10.0, 100.0).is_err());
    }

    #[test]
    fn only_a_real_local_path_counts_as_imported() {
        let temp = TempDb::new();
        let conn = temp.open();
        let drive = insert(&conn, "file-1", Some("gdrive:file-1"));
        let local = insert(&conn, "file-2", Some(r"C:\Movies\a.mkv"));
        let empty = insert(&conn, "file-3", Some("   "));
        let none = insert(&conn, "file-4", None);

        assert_eq!(local_file_path(&conn, drive).unwrap(), None);
        assert_eq!(
            local_file_path(&conn, local).unwrap(),
            Some(r"C:\Movies\a.mkv".into())
        );
        assert_eq!(local_file_path(&conn, empty).unwrap(), None);
        assert_eq!(local_file_path(&conn, none).unwrap(), None);
        assert!(local_file_path(&conn, 999).unwrap().is_none());
    }

    fn archive_row(conn: &Connection, complete: bool) -> i64 {
        library::upsert_media(
            conn,
            &library::MediaRow {
                media_type: "episode".into(),
                title: "An Episode".into(),
                file_path: Some("zip://archive-1/Show/S01E01.mkv".into()),
                cloud_file_id: Some("archive-1".into()),
                parent_zip_id: Some("archive-1".into()),
                zip_entry_path: Some("Show/S01E01.mkv".into()),
                zip_data_start_offset: complete.then_some(5000),
                zip_compressed_size: complete.then_some(1200),
                zip_uncompressed_size: complete.then_some(4000),
                zip_crc32: complete.then_some(0xABCD_1234_u32 as i64),
                zip_compression_method: complete.then_some(8),
                ..library::MediaRow::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn archive_entries_read_their_zip_fields() {
        let temp = TempDb::new();
        let conn = temp.open();
        let id = archive_row(&conn, true);

        let entry = archive_entry(&conn, id).unwrap().unwrap();
        assert_eq!(entry.archive_id, "archive-1");
        assert_eq!(entry.entry_path, "Show/S01E01.mkv");
        assert_eq!(entry.data_start, 5000);
        assert_eq!(entry.compressed_size, 1200);
        assert_eq!(entry.uncompressed_size, 4000);
        assert_eq!(entry.crc32, 0xABCD_1234);
        assert_eq!(entry.method, 8);

        // A plain Drive row is not an archive entry.
        let plain = insert(&conn, "file-1", None);
        assert_eq!(archive_entry(&conn, plain).unwrap(), None);
        // A vanished row reads as absent; playback turns that into its error.
        assert_eq!(archive_entry(&conn, 999).unwrap(), None);
    }

    #[test]
    fn an_incomplete_archive_row_is_a_clear_error() {
        let temp = TempDb::new();
        let conn = temp.open();
        let id = archive_row(&conn, false);
        let error = archive_entry(&conn, id).unwrap_err();
        assert!(error.contains("archive entry"), "{error}");
    }

    #[test]
    fn archive_entries_are_not_mistaken_for_local_files() {
        let temp = TempDb::new();
        let conn = temp.open();
        let id = archive_row(&conn, true);
        assert_eq!(local_file_path(&conn, id).unwrap(), None);
    }

    #[test]
    fn the_stream_payload_is_camel_case() {
        let stream = CloudStream {
            url: "http://127.0.0.1:1234/t/stream".into(),
            start_at: 42.5,
            title: "Pilot".into(),
        };
        let json = serde_json::to_value(&stream).unwrap();
        assert_eq!(json["url"], "http://127.0.0.1:1234/t/stream");
        assert_eq!(json["startAt"], 42.5);
        assert_eq!(json["title"], "Pilot");

        let event = CloudPrepareEvent {
            id: 3,
            phase: "downloading".into(),
            received: 10,
            total: 20,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["id"], 3);
        assert_eq!(json["phase"], "downloading");
        assert_eq!(json["received"], 10);
        assert_eq!(json["total"], 20);
    }
}
