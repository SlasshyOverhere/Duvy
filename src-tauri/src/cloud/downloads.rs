//! Cloud downloads: a persistent job queue with parallel ranged fetches.
//!
//! Jobs live in `cloud_download_jobs`; the bytes come from a Drive file, a
//! stored archive entry or a direct link. Eight MiB chunks are fetched four at
//! a time into a `.part` file, and only a complete file is renamed into place.

use super::{archive, ddl, drive, library, parse};
use crate::AppState;
use crate::db;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::task::JoinSet;

pub(crate) const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
pub(crate) const CONCURRENCY: usize = 4;
pub(crate) const RETRIES: usize = 2;
const HISTORY_DAYS_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const PROGRESS_EVENT: &str = "cloud:download";
const PART_SUFFIX: &str = ".part";
const DOWNLOAD_SUFFIX: &str = ".download";
const EVENT_STEP: Duration = Duration::from_millis(200);

const STATUS_QUEUED: &str = "queued";
const STATUS_DOWNLOADING: &str = "downloading";
const STATUS_COMPLETED: &str = "completed";
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_FAILED: &str = "failed";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadJob {
    pub id: String,
    pub media_id: Option<i64>,
    pub title: String,
    pub file_name: String,
    pub target_path: String,
    pub status: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes: u64,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub id: String,
    pub status: String,
    pub received: u64,
    pub total: u64,
    pub speed: u64,
}

/// The running jobs and the token that cancels each one.
#[derive(Default)]
pub struct DownloadManager {
    cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl DownloadManager {
    fn begin(&self, id: &str) -> Arc<AtomicBool> {
        let token = Arc::new(AtomicBool::new(false));
        super::lock(&self.cancels).insert(id.to_string(), Arc::clone(&token));
        token
    }

    fn cancel(&self, id: &str) -> bool {
        match super::lock(&self.cancels).get(id) {
            Some(token) => {
                token.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    fn finish(&self, id: &str) {
        super::lock(&self.cancels).remove(id);
    }
}

// ---------------------------------------------------------------------------
// Job rows
// ---------------------------------------------------------------------------

const JOB_COLUMNS: &str = "id, media_id, title, file_name, target_path, status,
    received_bytes, total_bytes, speed_bytes, error, created_at, updated_at";

fn job_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadJob> {
    let received: i64 = row.get(6)?;
    let total: i64 = row.get(7)?;
    let speed: i64 = row.get(8)?;
    Ok(DownloadJob {
        id: row.get(0)?,
        media_id: row.get(1)?,
        title: row.get(2)?,
        file_name: row.get(3)?,
        target_path: row.get(4)?,
        status: row.get(5)?,
        received_bytes: received.max(0) as u64,
        total_bytes: total.max(0) as u64,
        speed_bytes: speed.max(0) as u64,
        error: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

pub(crate) fn job_by_id(conn: &Connection, id: &str) -> Result<Option<DownloadJob>, String> {
    conn.query_row(
        &format!("SELECT {JOB_COLUMNS} FROM cloud_download_jobs WHERE id = ?1"),
        params![id],
        job_from_row,
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(crate) fn list_jobs(conn: &Connection) -> Result<Vec<DownloadJob>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {JOB_COLUMNS} FROM cloud_download_jobs ORDER BY created_at DESC, id"
        ))
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], job_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

pub(crate) fn insert_job(conn: &Connection, job: &DownloadJob) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_download_jobs (
           id, media_id, title, file_name, target_path, status, received_bytes,
           total_bytes, speed_bytes, error, source_kind, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'drive', ?11, ?12)",
        params![
            job.id,
            job.media_id,
            job.title,
            job.file_name,
            job.target_path,
            job.status,
            job.received_bytes as i64,
            job.total_bytes as i64,
            job.speed_bytes as i64,
            job.error,
            job.created_at,
            job.updated_at,
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn delete_job(conn: &Connection, id: &str) -> Result<usize, String> {
    conn.execute("DELETE FROM cloud_download_jobs WHERE id = ?1", params![id])
        .map_err(|error| error.to_string())
}

fn clear_finished(conn: &Connection) -> Result<usize, String> {
    conn.execute(
        "DELETE FROM cloud_download_jobs WHERE status IN (?1, ?2, ?3)",
        params![STATUS_COMPLETED, STATUS_CANCELLED, STATUS_FAILED],
    )
    .map_err(|error| error.to_string())
}

/// Finished jobs older than a week are history, not the queue.
pub(crate) fn prune_history(conn: &Connection, now: i64) -> Result<usize, String> {
    conn.execute(
        "DELETE FROM cloud_download_jobs
          WHERE status IN (?1, ?2, ?3) AND updated_at < ?4",
        params![
            STATUS_COMPLETED,
            STATUS_CANCELLED,
            STATUS_FAILED,
            now - HISTORY_DAYS_MS
        ],
    )
    .map_err(|error| error.to_string())
}

/// Remove `.part`/`.download` leftovers from a previous run.
pub(crate) fn cleanup_orphans(directory: &Path) -> Result<usize, String> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Ok(0);
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
        if !(name.ends_with(PART_SUFFIX) || name.ends_with(DOWNLOAD_SUFFIX)) {
            continue;
        }
        // Startup cleanup runs off the setup path now: a download started in
        // the meantime owns fresh .part files, so only sweep hour-old ones.
        let fresh = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .map(|modified| modified.elapsed().map(|age| age.as_secs() < 3600).unwrap_or(false))
            .unwrap_or(false);
        if !fresh && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

/// Called once after the app state exists: prune history and orphaned parts.
pub(crate) fn startup_cleanup(app: &AppHandle, data_dir: &Path) {
    let downloads = data_dir.join("downloads");
    let _ = cleanup_orphans(&downloads);
    let state = app.state::<AppState>();
    let conn = state.db.conn();
    let _ = prune_history(&conn, db::now());
}

// ---------------------------------------------------------------------------
// Chunk math and the chunk fetch
// ---------------------------------------------------------------------------

/// Inclusive `(start, end)` ranges of at most `chunk` bytes.
pub(crate) fn chunk_ranges(total: u64, chunk: u64) -> Vec<(u64, u64)> {
    if total == 0 || chunk == 0 {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < total {
        let end = (start + chunk - 1).min(total - 1);
        ranges.push((start, end));
        start = end + 1;
    }
    ranges
}

/// Where a chunk's bytes come from.
pub(crate) trait ChunkSource: Clone + Send + Sync + 'static {
    fn fetch(
        &self,
        start: u64,
        end: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>;
}

/// Fetch one chunk, retrying a short or failed answer up to `retries` times.
pub(crate) async fn fetch_chunk<S: ChunkSource>(
    source: &S,
    start: u64,
    end: u64,
    retries: usize,
) -> Result<Vec<u8>, String> {
    let expected = end - start + 1;
    let mut last = String::new();
    for attempt in 0..=retries {
        match source.fetch(start, end).await {
            Ok(bytes) if bytes.len() as u64 == expected => return Ok(bytes),
            Ok(bytes) => {
                last = format!("the server sent {} of {expected} bytes", bytes.len());
            }
            Err(error) => last = error,
        }
        let _ = attempt;
    }
    Err(format!(
        "The download chunk {start}-{end} failed after {} attempts: {last}",
        retries + 1
    ))
}

fn spawn_chunk<S: ChunkSource>(
    set: &mut JoinSet<(usize, Result<Vec<u8>, String>)>,
    source: &S,
    index: usize,
    start: u64,
    end: u64,
    cancel: &Arc<AtomicBool>,
) {
    let source = source.clone();
    let cancel = Arc::clone(cancel);
    set.spawn(async move {
        if cancel.load(Ordering::Relaxed) {
            return (index, Err("The download was cancelled.".to_string()));
        }
        (index, fetch_chunk(&source, start, end, RETRIES).await)
    });
}

fn io_message(error: std::io::Error) -> String {
    match error.raw_os_error() {
        // ENOSPC on Unix, ERROR_DISK_FULL on Windows.
        Some(28) | Some(112) => format!("The disk is full: {error}"),
        _ => format!("The download could not be written: {error}"),
    }
}

/// Fetch every chunk of `total` bytes into `part`, four at a time. The callback
/// receives the running byte count and may abort the job.
pub(crate) async fn download_chunks<S: ChunkSource>(
    source: S,
    total: u64,
    part: &Path,
    cancel: Arc<AtomicBool>,
    progress: impl FnMut(u64, u64) -> Result<(), String>,
) -> Result<(), String> {
    download_chunks_sized(source, total, CHUNK_BYTES, part, cancel, progress).await
}

/// The same copy with an explicit chunk size, so tests can exercise several
/// chunks without moving megabytes.
pub(crate) async fn download_chunks_sized<S: ChunkSource>(
    source: S,
    total: u64,
    chunk: u64,
    part: &Path,
    cancel: Arc<AtomicBool>,
    mut progress: impl FnMut(u64, u64) -> Result<(), String>,
) -> Result<(), String> {
    let ranges = chunk_ranges(total, chunk);
    let mut file = std::fs::File::create(part).map_err(io_message)?;
    if ranges.is_empty() {
        file.flush().map_err(io_message)?;
        progress(0, total)?;
        return Ok(());
    }

    let mut set: JoinSet<(usize, Result<Vec<u8>, String>)> = JoinSet::new();
    let mut next = 0usize;
    let mut received = 0u64;
    while next < ranges.len() && set.len() < CONCURRENCY {
        let (start, end) = ranges[next];
        spawn_chunk(&mut set, &source, next, start, end, &cancel);
        next += 1;
    }

    while let Some(joined) = set.join_next().await {
        if cancel.load(Ordering::Relaxed) {
            return Err("The download was cancelled.".into());
        }
        let (index, result) =
            joined.map_err(|error| format!("A download task ended unexpectedly: {error}"))?;
        let bytes = result?;
        let (start, _) = ranges[index];
        file.seek(SeekFrom::Start(start)).map_err(io_message)?;
        file.write_all(&bytes).map_err(io_message)?;
        received += bytes.len() as u64;
        progress(received, total)?;
        if next < ranges.len() {
            let (start, end) = ranges[next];
            spawn_chunk(&mut set, &source, next, start, end, &cancel);
            next += 1;
        }
    }
    file.flush().map_err(io_message)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// The real upstream
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum RangeSource {
    Drive(String),
    Url(String),
}

#[derive(Clone)]
struct HttpRangeSource {
    app: AppHandle,
    source: RangeSource,
    /// The entry's absolute offset inside the upstream file.
    base: u64,
}

impl ChunkSource for HttpRangeSource {
    fn fetch(
        &self,
        start: u64,
        end: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>> {
        let app = self.app.clone();
        let source = self.source.clone();
        let base = self.base;
        Box::pin(async move {
            let state = app.state::<AppState>();
            let (start, end) = (
                base.checked_add(start)
                    .ok_or("The download range overflows the source file.")?,
                base.checked_add(end)
                    .ok_or("The download range overflows the source file.")?,
            );
            match source {
                RangeSource::Url(url) => ddl::url_range_bytes(&state, &url, start, end).await,
                // The access token may expire between chunks; range_bytes
                // re-ensures it and bounds the read.
                RangeSource::Drive(file_id) => {
                    drive::range_bytes(&state, &file_id, start, end).await
                }
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Planning one download
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum JobKind {
    /// Copy the ranged bytes as they are; a stored entry also verifies CRC.
    Copy { crc32: Option<u32> },
    /// Fetch the compressed range, then inflate it.
    Inflate {
        method: u16,
        crc32: u32,
        uncompressed: u64,
    },
    /// Materialize a solid/7z entry through its format module.
    ExtractOnly(Box<ExtractOnlyKind>),
}

#[derive(Clone, Debug)]
struct ExtractOnlyKind {
    archive_id: String,
    format: String,
    entry: archive::IndexedEntry,
}

#[derive(Clone, Debug)]
struct JobPlan {
    source: RangeSource,
    start: u64,
    /// Bytes fetched from the upstream.
    total: u64,
    /// Bytes the finished file holds.
    output_size: u64,
    kind: JobKind,
    title: String,
    extension: String,
}

fn positive(value: Option<i64>, what: &str) -> Result<u64, String> {
    let value = value.ok_or_else(|| format!("That Cloud item has no {what}."))?;
    u64::try_from(value).map_err(|_| format!("That Cloud item has an invalid {what}."))
}

fn extension_of(path: &str) -> String {
    path.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| !ext.is_empty() && ext.len() <= 8)
        .unwrap_or_else(|| "mkv".to_string())
}

fn title_of(media: &library::CloudMedia) -> String {
    media
        .episode_title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| media.title.clone())
}

fn safe_file_name(title: &str, extension: &str) -> String {
    let mut stem: String = title
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .take(120)
        .collect();
    stem = stem.trim().trim_end_matches(['.', ' ']).to_string();
    if stem.is_empty() {
        stem = "download".into();
    }
    format!("{stem}.{extension}")
}

type MediaArchiveRow = Option<(
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
)>;

fn plan_for_media(conn: &Connection, media_id: i64) -> Result<JobPlan, String> {
    let media = library::media_info(conn, media_id)?;
    let title = title_of(&media);
    let row: MediaArchiveRow = conn
        .query_row(
            "SELECT COALESCE(parent_zip_id, cloud_file_id), archive_format, zip_entry_path,
                    zip_data_start_offset, zip_compressed_size, zip_uncompressed_size,
                    zip_crc32, zip_compression_method
             FROM cloud_media WHERE id = ?1",
            params![media_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error.to_string())?;

    if let Some((archive_id, format, Some(entry_path), start, compressed, uncompressed, crc, method)) =
        row
    {
        let archive_id =
            archive_id.ok_or("That archive entry is no longer attached to an archive.")?;
        let format = format.unwrap_or_else(|| "zip".to_string());
        let start = positive(start, "data offset")?;
        let compressed = positive(compressed, "compressed size")?;
        let uncompressed = positive(uncompressed, "uncompressed size")?;
        let crc32 = u32::try_from(positive(crc, "CRC")?)
            .map_err(|_| "That archive entry has an invalid CRC.".to_string())?;
        let method = u16::try_from(positive(method, "compression method")?)
            .map_err(|_| "That archive entry has an invalid compression method.".to_string())?;
        let url = ddl::source_url(conn, &archive_id)?;
        let source = match url {
            Some(url) => RangeSource::Url(url),
            None => RangeSource::Drive(archive_id.clone()),
        };
        let extension = extension_of(&entry_path);
        let kind = match method {
            archive::entry::METHOD_STORE => JobKind::Copy { crc32: Some(crc32) },
            archive::entry::METHOD_DEFLATE => JobKind::Inflate {
                method,
                crc32,
                uncompressed,
            },
            archive::METHOD_EXTRACT_ONLY => {
                if matches!(source, RangeSource::Url(_)) {
                    return Err(
                        "Extracting this entry from a direct link is not supported yet.".into(),
                    );
                }
                let parsed = parse::parse_entry_path(&entry_path).unwrap_or_else(|| {
                    parse::ParsedMedia {
                        kind: parse::MediaKind::Movie,
                        title: entry_path.clone(),
                        year: None,
                        season: None,
                        episode: None,
                        episode_end: None,
                    }
                });
                let entry = archive::IndexedEntry {
                    name: entry_path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&entry_path)
                        .to_string(),
                    path: entry_path,
                    parsed,
                    compression_method: archive::METHOD_EXTRACT_ONLY,
                    local_header_offset: 0,
                    data_start_offset: 0,
                    compressed_size: compressed,
                    uncompressed_size: uncompressed,
                    crc32,
                };
                JobKind::ExtractOnly(Box::new(ExtractOnlyKind {
                    archive_id,
                    format,
                    entry,
                }))
            }
            other => {
                return Err(format!(
                    "That archive entry uses an unsupported compression method ({other})."
                ));
            }
        };
        let output_size = match kind {
            JobKind::ExtractOnly(..) | JobKind::Inflate { .. } => uncompressed,
            JobKind::Copy { .. } => compressed,
        };
        return Ok(JobPlan {
            source,
            start,
            total: if matches!(kind, JobKind::ExtractOnly(..)) {
                uncompressed
            } else {
                compressed
            },
            output_size,
            kind,
            title,
            extension,
        });
    }

    let file_id = media
        .cloud_file_id
        .clone()
        .ok_or("That Cloud item has no Drive file.")?;
    let total = media
        .file_size_bytes
        .and_then(|size| u64::try_from(size).ok())
        .unwrap_or(0);
    Ok(JobPlan {
        source: RangeSource::Drive(file_id),
        start: 0,
        total,
        output_size: total,
        kind: JobKind::Copy { crc32: None },
        title,
        extension: "mkv".into(),
    })
}

// ---------------------------------------------------------------------------
// Running a job
// ---------------------------------------------------------------------------

/// Job-unique temp path: two jobs for one target must never share a file.
pub(crate) fn part_path(target: &Path, job_id: &str) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(format!(".{job_id}{PART_SUFFIX}"));
    PathBuf::from(name)
}

/// Picks a target name that does not overwrite an existing file or a path
/// another active job has already claimed.
fn unique_target(directory: &Path, file_name: &str, reserved: &HashSet<PathBuf>) -> (PathBuf, String) {
    let taken = |path: &Path| path.exists() || reserved.contains(path);
    let candidate = directory.join(file_name);
    if !taken(&candidate) {
        return (candidate, file_name.to_string());
    }
    let (stem, extension) = match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (file_name.to_string(), String::new()),
    };
    for n in 1..1000 {
        let name = format!("{stem}-{n}{extension}");
        let path = directory.join(&name);
        if !taken(&path) {
            return (path, name);
        }
    }
    // Exhaustion fallback stays unique instead of overwriting the original.
    let stamp = db::now().max(0) as u64;
    for n in 0..1000 {
        let name = format!("{stem}-{stamp}-{n}{extension}");
        let path = directory.join(&name);
        if !taken(&path) {
            return (path, name);
        }
    }
    (candidate, file_name.to_string())
}

/// Move a complete `.part` into place, replacing any older file.
pub(crate) fn finalize_part(part: &Path, target: &Path) -> Result<(), String> {
    if !target.exists() {
        return std::fs::rename(part, target)
            .map_err(|error| format!("Could not move the download into place: {error}"));
    }
    // Never reuse (and delete) a name that already exists: that could be a
    // file the user owns. Pick the first free backup slot.
    let mut backup = {
        let mut name = target.as_os_str().to_os_string();
        name.push(".duvy-old");
        PathBuf::from(name)
    };
    let mut suffix = 1;
    while backup.exists() {
        let mut name = target.as_os_str().to_os_string();
        name.push(format!(".duvy-old-{suffix}"));
        backup = PathBuf::from(name);
        suffix += 1;
    }
    std::fs::rename(target, &backup)
        .map_err(|error| format!("Could not replace the existing file: {error}"))?;
    match std::fs::rename(part, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(&backup);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::rename(&backup, target);
            Err(format!("Could not move the download into place: {error}"))
        }
    }
}

fn verify_crc(path: &Path, expected: u32) -> Result<(), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|error| format!("Could not read the downloaded file: {error}"))?;
    let mut state = !0u32;
    let mut buffer = [0u8; 1 << 20];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("Could not read the downloaded file: {error}"))?;
        if read == 0 {
            break;
        }
        state = archive::crc32_update(state, &buffer[..read]);
    }
    if archive::crc32_finish(state) != expected {
        return Err("The downloaded file failed its CRC check and was discarded.".into());
    }
    Ok(())
}

fn emit(app: &AppHandle, job: &DownloadJob) {
    let _ = app.emit(
        PROGRESS_EVENT,
        DownloadProgress {
            id: job.id.clone(),
            status: job.status.clone(),
            received: job.received_bytes,
            total: job.total_bytes,
            speed: job.speed_bytes,
        },
    );
}

fn set_status(
    conn: &Connection,
    id: &str,
    status: &str,
    received: u64,
    total: u64,
    speed: u64,
    error: Option<&str>,
) -> Result<(), String> {
    conn.execute(
        "UPDATE cloud_download_jobs SET status = ?2, received_bytes = ?3, total_bytes = ?4,
           speed_bytes = ?5, error = ?6, updated_at = ?7 WHERE id = ?1",
        params![id, status, received as i64, total as i64, speed as i64, error, db::now()],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

async fn run_job(
    app: &AppHandle,
    job: &DownloadJob,
    plan: &JobPlan,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    let target = PathBuf::from(&job.target_path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(io_message)?;
    }
    let part = part_path(&target, &job.id);
    let started = Instant::now();
    let mut last_emit = started - EVENT_STEP;
    {
        let state = app.state::<AppState>();
        let conn = state.db.conn();
        set_status(&conn, &job.id, STATUS_DOWNLOADING, 0, plan.total, 0, None)?;
    }

    match &plan.kind {
        JobKind::Copy { .. } => {
            let source = HttpRangeSource {
                app: app.clone(),
                source: plan.source.clone(),
                base: plan.start,
            };
            download_chunks(source, plan.total, &part, Arc::clone(cancel), |received, total| {
                let speed = if started.elapsed().as_secs_f64() > 0.0 {
                    (received as f64 / started.elapsed().as_secs_f64()) as u64
                } else {
                    0
                };
                if last_emit.elapsed() >= EVENT_STEP || received == total {
                    last_emit = Instant::now();
                    let state = app.state::<AppState>();
                    let conn = state.db.conn();
                    set_status(
                        &conn,
                        &job.id,
                        STATUS_DOWNLOADING,
                        received,
                        total,
                        speed,
                        None,
                    )?;
                    drop(conn);
                    if let Some(updated) = job_by_id(&state.db.conn(), &job.id)? {
                        emit(app, &updated);
                    }
                }
                Ok(())
            })
            .await?;
        }
        JobKind::Inflate {
            method,
            crc32,
            uncompressed,
        } => {
            let compressed_part = part.with_extension("download");
            let source = HttpRangeSource {
                app: app.clone(),
                source: plan.source.clone(),
                base: plan.start,
            };
            download_chunks(
                source,
                plan.total,
                &compressed_part,
                Arc::clone(cancel),
                |received, total| {
                    if last_emit.elapsed() >= EVENT_STEP || received == total {
                        last_emit = Instant::now();
                        let state = app.state::<AppState>();
                        let conn = state.db.conn();
                        set_status(
                            &conn,
                            &job.id,
                            STATUS_DOWNLOADING,
                            received,
                            total,
                            0,
                            None,
                        )?;
                    }
                    Ok(())
                },
            )
            .await?;
            let input = std::fs::File::open(&compressed_part)
                .map_err(|error| format!("Could not read the downloaded range: {error}"))?;
            let output = std::fs::File::create(&part)
                .map_err(|error| format!("Could not open the download file: {error}"))?;
            let flag = Arc::clone(cancel);
            let mut writer =
                archive::CancelWriter::new(std::io::BufWriter::new(output), move || {
                    flag.load(std::sync::atomic::Ordering::Relaxed)
                });
            archive::extract_entry(
                std::io::BufReader::new(input),
                &mut writer,
                *method,
                *uncompressed,
                *crc32,
            )?;
            writer
                .flush()
                .map_err(|error| format!("Could not write the download file: {error}"))?;
            let _ = std::fs::remove_file(&compressed_part);
        }
        JobKind::ExtractOnly(extract) => {
            let state = app.state::<AppState>();
            let output = std::fs::File::create(&part)
                .map_err(|error| format!("Could not open the download file: {error}"))?;
            let mut writer = std::io::BufWriter::new(output);
            archive::extract_only_entry(
                &state,
                &extract.archive_id,
                &extract.format,
                &extract.entry,
                None,
                &mut writer,
                &|| cancel.load(std::sync::atomic::Ordering::Relaxed),
            )
            .await?;
            writer
                .flush()
                .map_err(|error| format!("Could not write the download file: {error}"))?;
        }
    }

    if let JobKind::Copy { crc32: Some(expected) } = &plan.kind {
        verify_crc(&part, *expected)?;
    }
    if cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&part);
        return Err("The download was cancelled.".into());
    }
    {
        let state = app.state::<AppState>();
        let conn = state.db.conn();
        if job_by_id(&conn, &job.id)?.is_none() {
            let _ = std::fs::remove_file(&part);
            return Ok(());
        }
    }
    finalize_part(&part, &target)?;

    let state = app.state::<AppState>();
    let conn = state.db.conn();
    set_status(
        &conn,
        &job.id,
        STATUS_COMPLETED,
        plan.output_size,
        plan.output_size,
        0,
        None,
    )?;
    drop(conn);
    if let Some(done) = job_by_id(&state.db.conn(), &job.id)? {
        emit(app, &done);
    }
    Ok(())
}

fn spawn_job(app: AppHandle, job: DownloadJob, plan: JobPlan, cancel: Arc<AtomicBool>) {
    tauri::async_runtime::spawn(async move {
        let result = run_job(&app, &job, &plan, &cancel).await;
        let state = app.state::<AppState>();
        let conn = state.db.conn();
        match result {
            Ok(()) => {}
            Err(error) => {
                // A failed or cancelled job leaves no temp files behind:
                // neither the part file nor the inflate download file.
                let target = PathBuf::from(&job.target_path);
                let part = part_path(&target, &job.id);
                let _ = std::fs::remove_file(&part);
                let _ = std::fs::remove_file(part.with_extension("download"));
                let status = if cancel.load(Ordering::Relaxed) {
                    STATUS_CANCELLED
                } else {
                    STATUS_FAILED
                };
                let _ = set_status(
                    &conn,
                    &job.id,
                    status,
                    job.received_bytes,
                    job.total_bytes,
                    0,
                    Some(&error),
                );
                drop(conn);
                if let Ok(Some(failed)) = job_by_id(&state.db.conn(), &job.id) {
                    emit(&app, &failed);
                }
            }
        }
        state.cloud.downloads.finish(&job.id);
    });
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_downloads_list(state: State<'_, AppState>) -> Result<Vec<DownloadJob>, String> {
    let conn = state.db.conn();
    list_jobs(&conn)
}

#[tauri::command]
pub async fn cloud_download_start(
    media_id: i64,
    target_dir: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DownloadJob, String> {
    let mut plan = {
        let conn = state.db.conn();
        plan_for_media(&conn, media_id)?
    };
    if let RangeSource::Drive(file_id) = &plan.source {
        if drive::load_token(&state)?.is_none() {
            return Err(drive::NOT_CONNECTED.into());
        }
        // Only a plain file needs the size repair: a zero-size archive
        // entry legitimately totals zero and must not grow to the archive's.
        let plain_file = matches!(plan.kind, JobKind::Copy { crc32: None });
        if plan.total == 0 && plain_file {
            let meta = drive::file_meta(&state, file_id).await?;
            if let Some(size) = meta.size {
                plan.total = size;
                plan.output_size = size;
            }
        }
        if plan.total == 0 && plain_file {
            return Err("Drive did not report a size for that file.".into());
        }
    }

    let directory = match target_dir.filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => app
            .path()
            .app_data_dir()
            .map_err(|error| format!("The app data directory is unavailable: {error}"))?
            .join("downloads"),
    };
    std::fs::create_dir_all(&directory).map_err(io_message)?;

    let file_name = safe_file_name(&plan.title, &plan.extension);
    let reserved: HashSet<PathBuf> = {
        let conn = state.db.conn();
        let mut claimed = HashSet::new();
        for other in list_jobs(&conn)? {
            if matches!(other.status.as_str(), STATUS_QUEUED | STATUS_DOWNLOADING) {
                if other.media_id == Some(media_id) {
                    return Err("That file is already downloading.".into());
                }
                claimed.insert(PathBuf::from(&other.target_path));
            }
        }
        claimed
    };
    // Never overwrite a file the user already has: suffix instead.
    let (target, file_name) = unique_target(&directory, &file_name, &reserved);
    let now = db::now();
    let job = DownloadJob {
        id: ddl::new_id(),
        media_id: Some(media_id),
        title: plan.title.clone(),
        file_name,
        target_path: target.to_string_lossy().to_string(),
        status: STATUS_QUEUED.to_string(),
        received_bytes: 0,
        total_bytes: plan.total,
        speed_bytes: 0,
        error: None,
        created_at: now,
        updated_at: now,
    };
    {
        let conn = state.db.conn();
        insert_job(&conn, &job)?;
    }
    let cancel = state.cloud.downloads.begin(&job.id);
    spawn_job(app, job.clone(), plan, cancel);
    Ok(job)
}

#[tauri::command]
pub async fn cloud_download_cancel(
    id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.cloud.downloads.cancel(&id);
    let conn = state.db.conn();
    conn.execute(
        "UPDATE cloud_download_jobs SET status = ?2, speed_bytes = 0, updated_at = ?3
          WHERE id = ?1 AND status IN (?4, ?5)",
        params![id, STATUS_CANCELLED, db::now(), STATUS_QUEUED, STATUS_DOWNLOADING],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cloud_download_delete(
    id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.cloud.downloads.cancel(&id);
    let conn = state.db.conn();
    delete_job(&conn, &id).map(|_| ())
}

#[tauri::command]
pub(crate) async fn cloud_download_clear(state: State<'_, AppState>) -> Result<(), String> {
    let conn = state.db.conn();
    clear_finished(&conn).map(|_| ())
}

#[tauri::command]
pub async fn cloud_download_open(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let target = {
        let conn = state.db.conn();
        let job = job_by_id(&conn, &id)?
            .ok_or_else(|| "That download no longer exists.".to_string())?;
        PathBuf::from(job.target_path)
    };
    let folder = if target.is_dir() {
        target
    } else {
        target
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| target.clone())
    };
    app.opener()
        .open_path(folder.to_string_lossy().to_string(), None::<&str>)
        .map_err(|error| format!("Could not open the download folder: {error}"))
}
