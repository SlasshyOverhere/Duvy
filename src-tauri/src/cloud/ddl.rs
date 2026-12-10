//! Direct links (DDL): validate a plain URL, index the remote archive by byte
//! ranges, and keep the source healthy.
//!
//! A DDL source is stored in `cloud_ddl_sources` and its entries are ordinary
//! `cloud_media` rows whose `parent_zip_id` and `ddl_source_id` are the source
//! id. Playback then serves those entries through the same proxy, with the URL
//! as the upstream instead of a Drive file id.

use super::{archive, library};
use crate::AppState;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use tauri::State;

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const RANGE_TIMEOUT: Duration = Duration::from_secs(300);

/// A validated link: https, a host, and no private or local address.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DdlValidation {
    pub url: String,
    pub status: u16,
    pub size: u64,
    pub accepts_ranges: bool,
}

/// One indexed direct link.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DdlSource {
    pub id: String,
    pub url: String,
    pub filename: Option<String>,
    pub file_size: Option<u64>,
    pub archive_format: Option<String>,
    pub entry_count: i64,
    pub video_count: i64,
    pub created_at: i64,
    pub last_verified_at: Option<i64>,
    pub is_expired: bool,
}

impl DdlSource {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        let file_size: Option<i64> = row.get(3)?;
        Ok(Self {
            id: row.get(0)?,
            url: row.get(1)?,
            filename: row.get(2)?,
            file_size: file_size.and_then(|size| u64::try_from(size).ok()),
            archive_format: row.get(4)?,
            entry_count: row.get(5)?,
            video_count: row.get(6)?,
            created_at: row.get(7)?,
            last_verified_at: row.get(8)?,
            is_expired: row.get::<_, i64>(9)? != 0,
        })
    }
}

const SOURCE_COLUMNS: &str =
    "id, url, filename, file_size, archive_format, entry_count, video_count,
     created_at, last_verified_at, is_expired";

// ---------------------------------------------------------------------------
// URL validation
// ---------------------------------------------------------------------------

/// Parse and vet a direct link without touching the network. Only https is
/// accepted, and the host may not be a private, loopback, link-local or
/// metadata address.
pub(crate) fn parse_https_url(raw: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(raw.trim()).map_err(|error| format!("That is not a URL: {error}"))?;
    if url.scheme() != "https" {
        return Err("Direct links must use https.".into());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "That link has no host.".to_string())?;
    if crate::addons::is_blocked_host(host) || crate::addons::is_local_host(host) {
        return Err("That link points at a private or local address.".into());
    }
    Ok(url)
}

fn header_u64(response: &reqwest::Response, name: &str) -> Option<u64> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
}

fn accepts_byte_ranges(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get("accept-ranges")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().contains("bytes"))
}

fn total_from_content_range(value: &str) -> Option<u64> {
    value.rsplit_once('/')?.1.trim().parse().ok()
}

fn range_total(response: &reqwest::Response) -> Option<u64> {
    response
        .headers()
        .get("content-range")
        .and_then(|value| value.to_str().ok())
        .and_then(total_from_content_range)
}

fn client() -> reqwest::Client {
    crate::addon_client()
}

/// HEAD for the size and range support, then one ranged byte when the HEAD was
/// not conclusive. Returns `(status, size, accepts_ranges)`.
async fn probe(url: &str) -> Result<(u16, u64, bool), String> {
    let http = client();
    let head = http
        .head(url)
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()
        .filter(|response| response.status().is_success());
    if let Some(response) = &head {
        let size = header_u64(response, "content-length").unwrap_or(0);
        if size > 0 && accepts_byte_ranges(response) {
            return Ok((response.status().as_u16(), size, true));
        }
    }

    let response = http
        .get(url)
        .header("range", "bytes=0-0")
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|error| {
            format!(
                "The link could not be reached: {}",
                crate::redact::text(&error.without_url().to_string())
            )
        })?;
    let status = response.status().as_u16();
    if status == 206 {
        let size = range_total(&response)
            .or_else(|| header_u64(&response, "content-length"))
            .unwrap_or(0);
        return Ok((status, size, true));
    }
    if response.status().is_success() {
        let size = header_u64(&response, "content-length")
            .or_else(|| head.as_ref().and_then(|head| header_u64(head, "content-length")))
            .unwrap_or(0);
        return Ok((status, size, false));
    }
    Err(format!("The link answered {status}."))
}

// ---------------------------------------------------------------------------
// URL range reads
// ---------------------------------------------------------------------------

/// One ranged GET against a direct link. The guarded client is the one addon
/// traffic uses: its resolver refuses names that point back at this machine.
pub(crate) async fn url_range_response(
    _state: &AppState,
    url: &str,
    start: u64,
    end: u64,
) -> Result<reqwest::Response, String> {
    if end < start {
        return Err("The byte range ends before it starts.".into());
    }
    parse_https_url(url)?;
    let response = client()
        .get(url)
        .header("range", format!("bytes={start}-{end}"))
        .timeout(RANGE_TIMEOUT)
        .send()
        .await
        .map_err(|error| {
            format!(
                "The direct link request failed: {}",
                crate::redact::text(&error.without_url().to_string())
            )
        })?;
    let status = response.status().as_u16();
    if status == 206 {
        return Ok(response);
    }
    // A server that ignores the range is only safe to read from the start.
    if status == 200 && start == 0 {
        return Ok(response);
    }
    Err(format!("The direct link answered {status} for that byte range."))
}

/// Validates a ranged reply before it is sliced into place: a 206 must be
/// for the range that was asked for, and the body must cover it exactly.
pub(crate) fn validate_range(
    status: u16,
    content_range: Option<&str>,
    start: u64,
    end: u64,
    body_len: usize,
) -> Result<(), String> {
    let wanted = (end - start + 1) as usize;
    if status == 206 {
        if let Some(range) = content_range {
            let range_start = range
                .strip_prefix("bytes ")
                .and_then(|rest| rest.split('-').next())
                .and_then(|first| first.trim().parse::<u64>().ok());
            if range_start != Some(start) {
                return Err(format!(
                    "The direct link answered a different range (starts at {range_start:?}, wanted {start})."
                ));
            }
        }
        if body_len != wanted {
            return Err(format!(
                "The direct link sent {body_len} of {wanted} bytes."
            ));
        }
        return Ok(());
    }
    if status == 200 {
        // Only reachable from byte 0 (url_range_response enforces it): the
        // body may be longer, but must cover the whole wanted window.
        if start != 0 {
            return Err("The direct link ignored the requested range.".into());
        }
        if body_len < wanted {
            return Err(format!(
                "The direct link sent {body_len} of {wanted} bytes."
            ));
        }
        return Ok(());
    }
    Err(format!("The direct link answered {status} for that byte range."))
}

/// Reads a byte range of a direct link into memory, streaming with a hard
/// stop at the wanted length so a hostile server cannot OOM the app.
pub(crate) async fn url_range_bytes(
    state: &AppState,
    url: &str,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, String> {
    let response = url_range_response(state, url, start, end).await?;
    let status = response.status().as_u16();
    let content_range = response
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let wanted = (end - start + 1) as usize;
    // A 200 reply carries the whole file: take only the wanted window and
    // stop instead of rejecting (or reading) the rest.
    let bytes = if status == 200 {
        let mut response = response;
        let mut buf = Vec::with_capacity(wanted.min(1 << 20));
        while buf.len() < wanted {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    let take = (wanted - buf.len()).min(chunk.len());
                    buf.extend_from_slice(&chunk[..take]);
                }
                Ok(None) => break,
                Err(error) => {
                    return Err(format!(
                        "The direct link sent an unreadable byte range: {}",
                        crate::redact::text(&error.without_url().to_string())
                    ));
                }
            }
        }
        buf
    } else {
        crate::read_capped(response, wanted).await.map_err(|error| {
            format!("The direct link sent an unreadable byte range: {error}")
        })?
    };
    validate_range(status, content_range.as_deref(), start, end, bytes.len())?;
    Ok(bytes[..wanted].to_vec())
}

#[cfg(test)]
mod tests {
    use super::validate_range;

    #[test]
    fn range_validation_rejects_wrong_offsets_and_short_bodies() {
        assert!(validate_range(206, Some("bytes 100-199/1000"), 100, 199, 100).is_ok());
        assert!(validate_range(206, Some("bytes 0-99/1000"), 100, 199, 100).is_err());
        assert!(validate_range(206, None, 100, 199, 50).is_err());
        assert!(validate_range(200, None, 0, 99, 300).is_ok());
        assert!(validate_range(200, None, 100, 199, 300).is_err());
        assert!(validate_range(500, None, 0, 99, 100).is_err());
    }
}

/// A [`archive::RangeReader`] over a plain URL.
pub(crate) struct UrlReader<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) url: &'a str,
}

impl archive::RangeReader for UrlReader<'_> {
    fn read_range<'a>(
        &'a self,
        start: u64,
        end: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
        Box::pin(async move { url_range_bytes(self.state, self.url, start, end).await })
    }
}

// ---------------------------------------------------------------------------
// Source rows
// ---------------------------------------------------------------------------

pub(crate) fn new_id() -> String {
    use rand::RngExt as _;
    let mut bytes = [0u8; 16];
    rand::rng().fill(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A link without range support cannot be indexed without downloading it.
pub(crate) fn require_range_support(accepts_ranges: bool) -> Result<(), String> {
    if accepts_ranges {
        Ok(())
    } else {
        Err(
            "That link does not support byte ranges, so its archive cannot be indexed without downloading it."
                .into(),
        )
    }
}

/// Whether a fresh analysis is the same archive as the stored one: same size
/// and the same central-directory offset and length.
pub(crate) fn same_archive(
    size: Option<u64>,
    cd_offset: Option<i64>,
    cd_size: Option<i64>,
    record: &archive::ZipArchiveRecord,
) -> bool {
    let size = size.map(|size| size.min(i64::MAX as u64) as i64);
    size == record.file_size_bytes
        && cd_offset == record.central_dir_offset
        && cd_size == record.central_dir_size
}

fn source_by_id(conn: &Connection, id: &str) -> Result<Option<DdlSource>, String> {
    conn.query_row(
        &format!("SELECT {SOURCE_COLUMNS} FROM cloud_ddl_sources WHERE id = ?1"),
        params![id],
        DdlSource::from_row,
    )
    .optional()
    .map_err(|error| error.to_string())
}

/// The URL behind an indexed archive id, when it is a DDL source.
pub(crate) fn source_url(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT url FROM cloud_ddl_sources WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(crate) fn list_sources(conn: &Connection) -> Result<Vec<DdlSource>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {SOURCE_COLUMNS} FROM cloud_ddl_sources ORDER BY created_at DESC, id"
        ))
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], DdlSource::from_row)
        .map_err(|error| error.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())
}

fn filename_from_url(url: &url::Url) -> Result<String, String> {
    url.path_segments()
        .and_then(|mut segments| segments.rfind(|part| !part.is_empty()))
        .map(str::to_string)
        .ok_or_else(|| "That link has no file name to index.".to_string())
}

fn format_of(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    if name.ends_with(".zip") {
        Some("zip")
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Some("tar.gz")
    } else if name.ends_with(".tar") {
        Some("tar")
    } else if name.ends_with(".rar") {
        Some("rar")
    } else if name.ends_with(".7z") {
        Some("7z")
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Indexing
// ---------------------------------------------------------------------------

/// Validate, analyze by ranges and store one source with its entries.
pub(crate) async fn index_source(state: &AppState, raw_url: &str) -> Result<DdlSource, String> {
    let url = parse_https_url(raw_url)?;
    let url_text = url.to_string();
    let (_status, size, ranges) = probe(&url_text).await?;
    require_range_support(ranges)?;
    let filename = filename_from_url(&url)?;
    let format = format_of(&filename)
        .ok_or_else(|| "That link is not an archive Duvy can read.".to_string())?;
    if format != "zip" {
        return Err(format!(
            "{format} archives cannot be indexed from a direct link yet; only ZIP is supported."
        ));
    }

    let id = new_id();
    let reader = UrlReader {
        state,
        url: &url_text,
    };
    let archive::ArchiveAnalysis {
        record,
        entries,
        skipped: _,
    } = archive::analyze_with(&id, &filename, size, &reader).await?;

    let conn = state.db.conn();
    conn.execute(
        "INSERT INTO cloud_ddl_sources (
           id, url, filename, file_size, archive_format, entry_count, video_count,
           cd_offset, cd_size, addon_origin, created_at, last_verified_at, is_expired)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10, ?10, 0)",
        params![
            id,
            url_text,
            filename,
            record.file_size_bytes,
            record.archive_format,
            record.total_entries,
            record.video_entries,
            record.central_dir_offset,
            record.central_dir_size,
            crate::db::now(),
        ],
    )
    .map_err(|error| error.to_string())?;

    let rows = entry_rows(&conn, &id, &entries)?;
    library::index_archive_entries(&conn, &id, &rows)?;
    conn.execute(
        "UPDATE cloud_media SET ddl_source_id = ?1 WHERE cloud_file_id = ?1",
        params![id],
    )
    .map_err(|error| error.to_string())?;

    source_by_id(&conn, &id)?.ok_or_else(|| "The direct link could not be stored.".to_string())
}

/// The `cloud_media` rows for one source's indexed entries, shaped exactly like
/// a Drive archive's children.
fn entry_rows(
    conn: &Connection,
    source_id: &str,
    entries: &[archive::IndexedEntry],
) -> Result<Vec<library::MediaRow>, String> {
    let mut rows = Vec::new();
    for entry in entries {
        let parent_id = if entry.parsed.kind == super::parse::MediaKind::Episode {
            Some(library::find_or_create_show(
                conn,
                None,
                &entry.parsed,
                None,
            )?)
        } else {
            None
        };
        let (media_type, title) = match entry.parsed.kind {
            super::parse::MediaKind::Episode => {
                ("tvepisode".to_string(), entry.parsed.episode_label())
            }
            super::parse::MediaKind::Movie => ("movie".to_string(), entry.parsed.title.clone()),
        };
        let season = entry.parsed.season.unwrap_or(1);
        let episode = entry.parsed.episode.unwrap_or(0);
        rows.push(library::MediaRow {
            parent_id,
            file_path: Some(format!("ddl://{source_id}/{}", entry.path)),
            media_type,
            title,
            year: entry.parsed.year,
            season_number: (entry.parsed.kind == super::parse::MediaKind::Episode)
                .then_some(season),
            episode_number: (entry.parsed.kind == super::parse::MediaKind::Episode)
                .then_some(episode),
            cloud_file_id: Some(source_id.to_string()),
            file_size_bytes: Some(entry.uncompressed_size.min(i64::MAX as u64) as i64),
            archive_format: Some("zip".into()),
            parent_zip_id: Some(source_id.to_string()),
            zip_entry_path: Some(entry.path.clone()),
            zip_local_header_offset: Some(entry.local_header_offset.min(i64::MAX as u64) as i64),
            zip_data_start_offset: Some(entry.data_start_offset.min(i64::MAX as u64) as i64),
            zip_compressed_size: Some(entry.compressed_size.min(i64::MAX as u64) as i64),
            zip_uncompressed_size: Some(entry.uncompressed_size.min(i64::MAX as u64) as i64),
            zip_crc32: Some(entry.crc32 as i64),
            zip_compression_method: Some(entry.compression_method as i64),
            ..library::MediaRow::default()
        });
    }
    Ok(rows)
}

/// HEAD the stored URL and flag the source expired when it moved or vanished.
pub(crate) async fn check_source(state: &AppState, id: &str) -> Result<DdlSource, String> {
    let source = {
        let conn = state.db.conn();
        source_by_id(&conn, id)?.ok_or_else(|| "That direct link no longer exists.".to_string())?
    };
    let probe = probe(&source.url).await;
    let now = crate::db::now();
    let healthy = match &probe {
        Ok((status, size, _)) => {
            (200..300).contains(status) && source.file_size.is_none_or(|stored| stored == *size)
        }
        Err(_) => false,
    };
    let conn = state.db.conn();
    conn.execute(
        "UPDATE cloud_ddl_sources SET last_verified_at = ?2, is_expired = ?3 WHERE id = ?1",
        params![id, now, if healthy { 0 } else { 1 }],
    )
    .map_err(|error| error.to_string())?;
    source_by_id(&conn, id)?.ok_or_else(|| "That direct link no longer exists.".to_string())
}

/// Replace an expired URL only after proving it is the same archive: same size
/// and the same central-directory offset and length.
pub(crate) async fn refresh_source(
    state: &AppState,
    id: &str,
    raw_url: &str,
) -> Result<DdlSource, String> {
    let (source, stored_cd) = {
        let conn = state.db.conn();
        let source =
            source_by_id(&conn, id)?.ok_or_else(|| "That direct link no longer exists.".to_string())?;
        let stored: Option<(Option<i64>, Option<i64>)> = conn
            .query_row(
                "SELECT cd_offset, cd_size FROM cloud_ddl_sources WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        (source, stored.unwrap_or((None, None)))
    };

    let url = parse_https_url(raw_url)?;
    let url_text = url.to_string();
    let (_status, size, ranges) = probe(&url_text).await?;
    require_range_support(ranges)?;
    if source.file_size.is_some_and(|stored| stored != size) {
        return Err("That link is not the same archive: the size changed.".into());
    }
    let filename = source
        .filename
        .clone()
        .or_else(|| filename_from_url(&url).ok())
        .unwrap_or_else(|| "archive.zip".to_string());
    let reader = UrlReader {
        state,
        url: &url_text,
    };
    let fresh = archive::analyze_with(id, &filename, size, &reader).await?;
    if !same_archive(source.file_size, stored_cd.0, stored_cd.1, &fresh.record) {
        return Err("That link is not the same archive: its size or central directory changed.".into());
    }

    let conn = state.db.conn();
    conn.execute(
        "UPDATE cloud_ddl_sources
           SET url = ?2, last_verified_at = ?3, is_expired = 0
         WHERE id = ?1",
        params![id, url_text, crate::db::now()],
    )
    .map_err(|error| error.to_string())?;
    source_by_id(&conn, id)?.ok_or_else(|| "That direct link no longer exists.".to_string())
}

/// Remove one source and every entry row it owns.
pub(crate) fn delete_source(conn: &Connection, id: &str) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|error| error.to_string())?;
    tx.execute(
        "DELETE FROM cloud_media WHERE ddl_source_id = ?1 OR cloud_file_id = ?1",
        params![id],
    )
    .map_err(|error| error.to_string())?;
    tx.execute("DELETE FROM cloud_ddl_sources WHERE id = ?1", params![id])
        .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_ddl_validate(
    url: String,
    state: State<'_, AppState>,
) -> Result<DdlValidation, String> {
    let parsed = parse_https_url(&url)?;
    let url_text = parsed.to_string();
    let (status, size, accepts_ranges) = probe(&url_text).await?;
    let _ = &state;
    Ok(DdlValidation {
        url: url_text,
        status,
        size,
        accepts_ranges,
    })
}

#[tauri::command]
pub async fn cloud_ddl_index(
    url: String,
    state: State<'_, AppState>,
) -> Result<DdlSource, String> {
    index_source(&state, &url).await
}

#[tauri::command]
pub async fn cloud_ddl_sources(state: State<'_, AppState>) -> Result<Vec<DdlSource>, String> {
    let conn = state.db.conn();
    list_sources(&conn)
}

#[tauri::command]
pub async fn cloud_ddl_media(
    source_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<library::CloudMedia>, String> {
    let conn = state.db.conn();
    library::media_for_ddl_source(&conn, &source_id)
}

#[tauri::command]
pub async fn cloud_ddl_check(
    id: String,
    state: State<'_, AppState>,
) -> Result<DdlSource, String> {
    check_source(&state, &id).await
}

#[tauri::command]
pub async fn cloud_ddl_refresh(
    id: String,
    url: String,
    state: State<'_, AppState>,
) -> Result<DdlSource, String> {
    refresh_source(&state, &id, &url).await
}

#[tauri::command]
pub async fn cloud_ddl_delete(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let conn = state.db.conn();
    delete_source(&conn, &id)
}
