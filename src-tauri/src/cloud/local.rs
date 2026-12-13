//! Local folders: plain videos and archives on this disk, indexed into the
//! same `cloud_media` rows Drive files use, so local copies surface in the
//! main app's source picker exactly like Drive copies do.
//!
//! A local archive's `zip_file_id` (and every entry's `cloud_file_id`) is the
//! archive's absolute path, and `cloud_zip_archives.local_path` says where it
//! lives; playback serves stored ranges and inflate-once preparation from
//! that file (see `playback.rs`).

use super::archive::{self, RangeReader};
use super::enrich;
use super::library::{self, LocalFolder};
use super::parse;
use super::scan::{self, CloudScanReport};
use super::settings;
use crate::AppState;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::AtomicBool;
use tauri::{AppHandle, State};

const MAX_DEPTH: usize = 32;
const MAX_FILES: usize = 100_000;

// ---------------------------------------------------------------------------
// Local range reader
// ---------------------------------------------------------------------------

/// A [`RangeReader`] over one local file: seek + read per request.
pub(crate) struct LocalReader {
    file: std::sync::Mutex<std::fs::File>,
}

impl LocalReader {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path)
            .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
        Ok(Self {
            file: std::sync::Mutex::new(file),
        })
    }
}

impl RangeReader for LocalReader {
    fn read_range<'a>(
        &'a self,
        start: u64,
        end: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
        Box::pin(async move {
            if end < start {
                return Err(format!("invalid range {start}-{end}"));
            }
            let len = usize::try_from(end - start + 1)
                .map_err(|_| "range is too large to read".to_string())?;
            let mut file = self
                .file
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            file.seek(SeekFrom::Start(start))
                .map_err(|error| error.to_string())?;
            let mut buffer = vec![0u8; len];
            file.read_exact(&mut buffer)
                .map_err(|error| format!("could not read the archive: {error}"))?;
            Ok(buffer)
        })
    }
}

// ---------------------------------------------------------------------------
// Archive analysis
// ---------------------------------------------------------------------------

fn archive_kind(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some("tar.gz")
    } else if lower.ends_with(".tar") {
        Some("tar")
    } else if lower.ends_with(".zip") {
        Some("zip")
    } else if lower.ends_with(".rar") {
        Some("rar")
    } else if lower.ends_with(".7z") {
        Some("7z")
    } else {
        None
    }
}

/// Analyzes one local archive by ranges, exactly like a Drive archive.
pub(crate) async fn analyze_local_archive(
    path: &Path,
) -> Result<archive::ArchiveAnalysis, String> {
    let file_id = path_string(path);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_id.clone());
    let size = std::fs::metadata(path)
        .map_err(|error| format!("Could not stat {}: {error}", path.display()))?
        .len();
    let reader = LocalReader::open(path)?;
    let mut analysis = match archive_kind(&name) {
        Some("zip") => archive::analyze_with(&file_id, &name, size, &reader).await?,
        Some("tar") | Some("tar.gz") => {
            archive::tar::analyze_from(&reader, &file_id, &name, size).await?
        }
        Some("rar") => archive::rar::analyze_from(&reader, &file_id, &name, size, None).await?,
        Some("7z") => archive::sevenz::analyze_from(&reader, &file_id, &name, size, None).await?,
        _ => return Err(format!("{name} is not a supported archive.")),
    };
    analysis.record.local_path = Some(file_id);
    Ok(analysis)
}

// ---------------------------------------------------------------------------
// Walking
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct LocalFile {
    path: PathBuf,
    /// Folder names from the tracked root down to this file's parent.
    folders: Vec<String>,
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Canonicalizes and drops the `\\?\` prefix `fs::canonicalize` adds on
/// Windows, so stored paths stay readable and stable.
pub(crate) fn clean_canonical(path: &Path) -> Result<String, String> {
    let canonical = std::fs::canonicalize(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let text = canonical.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return Ok(format!(r"\\{rest}"));
    }
    Ok(text.strip_prefix(r"\\?\").unwrap_or(&text).to_string())
}

/// Recursive walk. Symlinks are skipped (cycles), unreadable folders mark the
/// walk incomplete instead of aborting it, mirroring the Drive walk.
fn collect_files(
    root: &Path,
    cancel: &AtomicBool,
) -> (Vec<LocalFile>, bool) {
    let mut out = Vec::new();
    let mut complete = true;
    let mut stack: Vec<(PathBuf, Vec<String>, usize)> = vec![(root.to_path_buf(), Vec::new(), 0)];
    while let Some((dir, folders, depth)) = stack.pop() {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) || out.len() >= MAX_FILES {
            complete = false;
            break;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("[cloud local] folder unreadable {}: {error}", dir.display());
                complete = false;
                continue;
            }
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        children.sort();
        // Push reversed so the pop order stays sorted.
        let mut subdirs = Vec::new();
        for path in children {
            if out.len() >= MAX_FILES {
                complete = false;
                break;
            }
            let Ok(file_type) = std::fs::symlink_metadata(&path).map(|meta| meta.file_type()) else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                if depth < MAX_DEPTH {
                    let mut sub_folders = folders.clone();
                    if let Some(name) = path.file_name() {
                        sub_folders.push(name.to_string_lossy().into_owned());
                    }
                    subdirs.push((path, sub_folders, depth + 1));
                }
            } else if file_type.is_file() {
                out.push(LocalFile {
                    path,
                    folders: folders.clone(),
                });
            }
        }
        for entry in subdirs.into_iter().rev() {
            stack.push(entry);
        }
    }
    (out, complete)
}

fn is_archive_name(name: &str) -> bool {
    archive_kind(name).is_some()
}

fn is_video_name(name: &str) -> bool {
    scan::VIDEO_EXT.contains(&scan::extension(name).as_str())
}

// ---------------------------------------------------------------------------
// Enrichment (one show/episode lookup per scan, like the Drive pipeline)
// ---------------------------------------------------------------------------

struct Enricher<'a> {
    client: &'a reqwest::Client,
    tmdb_key: &'a str,
    shows: HashMap<String, Option<enrich::MediaMetadata>>,
    episodes: HashMap<(i64, i64, i64), enrich::MediaMetadata>,
}

impl<'a> Enricher<'a> {
    async fn show(&mut self, parsed: &parse::ParsedMedia) -> Option<enrich::MediaMetadata> {
        let key = parse::normalize_title(&parsed.title);
        if let Some(cached) = self.shows.get(&key) {
            return cached.clone();
        }
        let matched =
            enrich::match_title(self.client, self.tmdb_key, &parsed.title, parsed.year, true)
                .await;
        self.shows.insert(key, matched.clone());
        matched
    }

    async fn movie(&mut self, parsed: &parse::ParsedMedia) -> enrich::MediaMetadata {
        enrich::match_title(self.client, self.tmdb_key, &parsed.title, parsed.year, false)
            .await
            .unwrap_or_default()
    }

    async fn episode(
        &mut self,
        db: &crate::db::Db,
        show: &enrich::MediaMetadata,
        season: i64,
        episode: i64,
    ) -> enrich::MediaMetadata {
        if let Some(tmdb_id) = show.tmdb_id {
            let key = (tmdb_id, season, episode);
            if let Some(cached) = self.episodes.get(&key) {
                return cached.clone();
            }
            let cached = {
                let conn = db.conn();
                library::cached_episode_metadata(&conn, tmdb_id, season, episode)
                    .ok()
                    .flatten()
            };
            if let Some(cached) = cached {
                self.episodes.insert(key, cached.clone());
                return cached;
            }
            let fetched = enrich::episode_metadata(self.client, show, season, episode)
                .await
                .unwrap_or_default();
            self.episodes.insert(key, fetched.clone());
            return fetched;
        }
        enrich::episode_metadata(self.client, show, season, episode)
            .await
            .unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------
// Scan core
// ---------------------------------------------------------------------------

struct Outcome {
    report: CloudScanReport,
    /// The walk read every folder in full, so stale cleanup is safe.
    complete: bool,
}

fn summary_line(report: &CloudScanReport) -> String {
    format!(
        "Scanned {} local files: {} indexed, {} skipped, {} failed.",
        report.scanned, report.indexed, report.skipped, report.failed
    )
}

/// Indexes one local folder into the Cloud tables. `progress` (when given) is
/// called with the running report so the AppState wrapper can publish status.
async fn scan_core(
    db: &crate::db::Db,
    client: &reqwest::Client,
    tmdb_key: &str,
    folder_path_str: &str,
    cancel: &AtomicBool,
    enrich: bool,
    progress: &mut (dyn FnMut(&CloudScanReport) + Send),
) -> Result<Outcome, String> {
    let root = PathBuf::from(folder_path_str);
    let root_key = format!("local:{folder_path_str}");
    let (files, complete) = collect_files(&root, cancel);
    let mut report = CloudScanReport {
        scanned: files.len() as i64,
        ..CloudScanReport::default()
    };
    let mut enricher = Enricher {
        client,
        tmdb_key,
        shows: HashMap::new(),
        episodes: HashMap::new(),
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut since_progress = 0usize;

    for file in &files {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        let name = file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let id = path_string(&file.path);
        seen.insert(id.clone());
        if is_archive_name(&name) {
            match index_local_archive(
                db,
                &mut enricher,
                file,
                &root_key,
                cancel,
                enrich,
            )
            .await
            {
                Ok(Some(written)) => {
                    report.indexed += written;
                    report.names.push(name.clone());
                }
                Ok(None) => report.skipped += 1,
                Err(error) => {
                    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    report.failed += 1;
                    let conn = db.conn();
                    let _ = library::record_failure(&conn, &id, &name, &error);
                }
            }
        } else if is_video_name(&name) {
            match index_local_video(db, &mut enricher, file, &name, &root_key, enrich).await {
                Ok(true) => {
                    report.indexed += 1;
                    if let Some(parsed) = parse::parse_with_folders(&name, &file.folders) {
                        report.names.push(parsed.title);
                    }
                }
                Ok(false) => report.skipped += 1,
                Err(error) => {
                    report.failed += 1;
                    let conn = db.conn();
                    let _ = library::record_failure(&conn, &id, &name, &error);
                }
            }
        }
        since_progress += 1;
        if since_progress >= 25 {
            since_progress = 0;
            progress(&report);
        }
    }

    let cancelled = cancel.load(std::sync::atomic::Ordering::SeqCst);
    if complete && !cancelled {
        cleanup_stale(db, &root_key, &seen);
    }
    report.message = summary_line(&report);
    if !complete && !cancelled {
        report.message.push_str(" Some folders could not be read in full; scan again to finish.");
    }
    if cancelled {
        report.message = format!("Scan cancelled. {}", report.message);
    }
    progress(&report);
    Ok(Outcome {
        report,
        complete: complete && !cancelled,
    })
}

/// Removes rows this folder owned whose file is gone. Scoped by the folder's
/// root key, so Drive rows and other local folders are untouched.
fn cleanup_stale(db: &crate::db::Db, root_key: &str, seen: &HashSet<String>) {
    let conn = db.conn();
    let ids: Vec<String> = {
        let Ok(mut stmt) = conn.prepare(
            "SELECT DISTINCT cloud_file_id FROM cloud_media
             WHERE cloud_folder_id = ?1 AND cloud_file_id IS NOT NULL",
        ) else {
            return;
        };
        let rows = stmt.query_map([root_key], |row| row.get::<_, String>(0));
        match rows {
            Ok(rows) => rows.flatten().collect(),
            Err(_) => return,
        }
    };
    for id in ids {
        if !seen.contains(&id) {
            let _ = library::delete_by_cloud_file(&conn, &id);
            let _ = library::clear_failure(&conn, &id);
        }
    }
    let _ = library::delete_empty_shows(&conn);
}

/// Indexes one plain local video. Returns whether a row was written.
async fn index_local_video(
    db: &crate::db::Db,
    enricher: &mut Enricher<'_>,
    file: &LocalFile,
    name: &str,
    root_key: &str,
    enrich: bool,
) -> Result<bool, String> {
    let id = path_string(&file.path);
    let Some(parsed) = parse::parse_with_folders(name, &file.folders) else {
        return Err("Could not read a title from the file name".into());
    };
    if parsed.kind == parse::MediaKind::Episode && !parsed.is_indexable_episode() {
        return Err("Could not read a season and episode from the file name".into());
    }
    let file_size = std::fs::metadata(&file.path)
        .map(|meta| meta.len().min(i64::MAX as u64) as i64)
        .ok();
    match parsed.kind {
        parse::MediaKind::Movie => {
            let meta = if enrich {
                enricher.movie(&parsed).await
            } else {
                enrich::MediaMetadata::default()
            };
            let title = if meta.title.trim().is_empty() {
                parsed.title.clone()
            } else {
                meta.title.clone()
            };
            let conn = db.conn();
            library::upsert_media(
                &conn,
                &library::MediaRow {
                    file_path: Some(id.clone()),
                    media_type: "movie".into(),
                    title,
                    year: meta.year.or(parsed.year),
                    overview: meta.overview.clone(),
                    cast_names: meta.cast_names.clone(),
                    director: meta.director.clone(),
                    poster_path: meta.poster.clone(),
                    duration_seconds: meta.runtime_seconds,
                    tmdb_id: meta.tmdb_id,
                    imdb_id: meta.imdb_id.clone(),
                    cloud_file_id: Some(id.clone()),
                    cloud_folder_id: Some(root_key.to_string()),
                    file_size_bytes: file_size,
                    ..library::MediaRow::default()
                },
            )?;
        }
        parse::MediaKind::Episode => {
            let show = if enrich { enricher.show(&parsed).await } else { None };
            let season = parsed.season.unwrap_or(1);
            let episode = parsed.episode.unwrap_or(0);
            let playable = match &show {
                Some(show) if enrich => enricher.episode(db, show, season, episode).await,
                _ => enrich::MediaMetadata::default(),
            };
            let conn = db.conn();
            let show_id =
                library::find_or_create_show(&conn, Some(root_key), &parsed, show.as_ref())?;
            library::upsert_media(
                &conn,
                &library::MediaRow {
                    parent_id: Some(show_id),
                    file_path: Some(id.clone()),
                    media_type: "tvepisode".into(),
                    title: parsed.episode_label(),
                    year: show.as_ref().and_then(|show| show.year).or(parsed.year),
                    overview: playable.overview.clone(),
                    season_number: Some(season),
                    episode_number: Some(episode),
                    episode_title: playable.episode_title.clone(),
                    still_path: playable.still.clone(),
                    tmdb_id: show.as_ref().and_then(|show| show.tmdb_id),
                    imdb_id: show.as_ref().and_then(|show| show.imdb_id.clone()),
                    cloud_file_id: Some(id.clone()),
                    cloud_folder_id: Some(root_key.to_string()),
                    file_size_bytes: file_size,
                    ..library::MediaRow::default()
                },
            )?;
            if let Some(tmdb_id) = show.as_ref().and_then(|show| show.tmdb_id) {
                let _ =
                    library::save_episode_metadata(&conn, tmdb_id, season, episode, &playable);
            }
        }
    }
    let conn = db.conn();
    let _ = library::clear_failure(&conn, &id);
    Ok(true)
}

/// Indexes one local archive. `Ok(None)` means it was already current.
async fn index_local_archive(
    db: &crate::db::Db,
    enricher: &mut Enricher<'_>,
    file: &LocalFile,
    root_key: &str,
    cancel: &AtomicBool,
    enrich: bool,
) -> Result<Option<i64>, String> {
    let archive_id = path_string(&file.path);
    let size = std::fs::metadata(&file.path)
        .map_err(|error| format!("Could not stat the archive: {error}"))?
        .len();
    {
        let conn = db.conn();
        if library::archive_indexed_current(&conn, &archive_id, Some(size))? {
            return Ok(None);
        }
    }
    let analysis = analyze_local_archive(&file.path).await?;
    let archive::ArchiveAnalysis {
        record,
        entries,
        skipped: _,
    } = analysis;
    let archive_format = record.archive_format.clone();
    let entry_count = entries.len();

    // Enrichment first (no connection held across awaits), rows after.
    let mut enriched: Vec<(
        archive::IndexedEntry,
        Option<enrich::MediaMetadata>,
        enrich::MediaMetadata,
    )> = Vec::new();
    for entry in entries {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("Scan cancelled".into());
        }
        let (show, playable) = match entry.parsed.kind {
            parse::MediaKind::Movie => (
                None,
                if enrich {
                    enricher.movie(&entry.parsed).await
                } else {
                    enrich::MediaMetadata::default()
                },
            ),
            parse::MediaKind::Episode => {
                let show = if enrich { enricher.show(&entry.parsed).await } else { None };
                let playable = match &show {
                    Some(show) if enrich => {
                        let season = entry.parsed.season.unwrap_or(1);
                        let episode = entry.parsed.episode.unwrap_or(0);
                        enricher.episode(db, show, season, episode).await
                    }
                    _ => enrich::MediaMetadata::default(),
                };
                (show, playable)
            }
        };
        enriched.push((entry, show, playable));
    }
    if cancel.load(std::sync::atomic::Ordering::SeqCst) || enriched.len() != entry_count {
        return Err("Scan cancelled".into());
    }

    let conn = db.conn();
    library::upsert_zip_archive(&conn, &record)?;
    let mut rows = Vec::new();
    let mut episode_metadata = Vec::new();
    for (entry, show, playable) in enriched {
        let season = entry.parsed.season.unwrap_or(1);
        let episode = entry.parsed.episode.unwrap_or(0);
        let parent_id = if entry.parsed.kind == parse::MediaKind::Episode {
            Some(library::find_or_create_show(
                &conn,
                Some(root_key),
                &entry.parsed,
                show.as_ref(),
            )?)
        } else {
            None
        };
        let (media_type, title) = match entry.parsed.kind {
            parse::MediaKind::Episode => {
                ("tvepisode".to_string(), entry.parsed.episode_label())
            }
            parse::MediaKind::Movie => {
                ("movie".to_string(), {
                    if playable.title.trim().is_empty() {
                        entry.parsed.title.clone()
                    } else {
                        playable.title.clone()
                    }
                })
            }
        };
        rows.push(library::MediaRow {
            parent_id,
            file_path: Some(format!("localzip://{archive_id}/{}", entry.path)),
            media_type,
            title,
            year: show
                .as_ref()
                .and_then(|show| show.year)
                .or(playable.year)
                .or(entry.parsed.year),
            overview: playable.overview.clone(),
            cast_names: playable.cast_names.clone(),
            director: playable.director.clone(),
            poster_path: playable.poster.clone(),
            season_number: (entry.parsed.kind == parse::MediaKind::Episode).then_some(season),
            episode_number: (entry.parsed.kind == parse::MediaKind::Episode).then_some(episode),
            episode_title: playable.episode_title.clone(),
            still_path: playable.still.clone(),
            duration_seconds: playable.runtime_seconds,
            tmdb_id: show.as_ref().and_then(|show| show.tmdb_id).or(playable.tmdb_id),
            imdb_id: show
                .as_ref()
                .and_then(|show| show.imdb_id.clone())
                .or_else(|| playable.imdb_id.clone()),
            cloud_file_id: Some(archive_id.clone()),
            cloud_folder_id: Some(root_key.to_string()),
            file_size_bytes: Some(entry.uncompressed_size.min(i64::MAX as u64) as i64),
            archive_format: Some(archive_format.clone()),
            parent_zip_id: Some(archive_id.clone()),
            zip_entry_path: Some(entry.path.clone()),
            zip_local_header_offset: Some(entry.local_header_offset.min(i64::MAX as u64) as i64),
            zip_data_start_offset: Some(entry.data_start_offset.min(i64::MAX as u64) as i64),
            zip_compressed_size: Some(entry.compressed_size.min(i64::MAX as u64) as i64),
            zip_uncompressed_size: Some(entry.uncompressed_size.min(i64::MAX as u64) as i64),
            zip_crc32: Some(entry.crc32 as i64),
            zip_compression_method: Some(entry.compression_method as i64),
        });
        if entry.parsed.kind == parse::MediaKind::Episode
            && let Some(tmdb_id) = show.as_ref().and_then(|show| show.tmdb_id)
        {
            episode_metadata.push((tmdb_id, season, episode, playable));
        }
    }
    let written = library::index_archive_entries(&conn, &archive_id, &rows)?;
    library::stamp_parse_version(&conn, &archive_id)?;
    for (tmdb_id, season, episode, playable) in episode_metadata {
        let _ = library::save_episode_metadata(&conn, tmdb_id, season, episode, &playable);
    }
    let _ = library::clear_failure(&conn, &archive_id);
    Ok(Some(written as i64))
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LocalFolderOut {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub last_scanned: Option<i64>,
}

impl From<&LocalFolder> for LocalFolderOut {
    fn from(folder: &LocalFolder) -> Self {
        Self {
            id: folder.id,
            path: folder.path.clone(),
            name: folder.name.clone(),
            last_scanned: folder.last_scanned,
        }
    }
}

fn folder_name_for(path: &Path, cleaned: &str) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| cleaned.to_string())
}

#[tauri::command]
pub async fn cloud_local_folders(
    state: State<'_, AppState>,
) -> Result<Vec<LocalFolderOut>, String> {
    let conn = state.db.conn();
    let folders = library::list_local_folders(&conn).map_err(|error| error.to_string())?;
    Ok(folders.iter().map(LocalFolderOut::from).collect())
}

#[tauri::command]
pub async fn cloud_add_local_folder(
    path: String,
    state: State<'_, AppState>,
) -> Result<LocalFolderOut, String> {
    let raw = PathBuf::from(path.trim());
    if !raw.is_dir() {
        return Err("That folder does not exist or is not a folder.".into());
    }
    let cleaned = clean_canonical(&raw)?;
    let name = folder_name_for(&raw, &cleaned);
    let conn = state.db.conn();
    let folder = library::add_local_folder(&conn, &cleaned, &name)
        .map_err(|error| error.to_string())?;
    Ok(LocalFolderOut::from(&folder))
}

#[tauri::command]
pub async fn cloud_remove_local_folder(
    id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<LocalFolderOut>, String> {
    let conn = state.db.conn();
    let folders = library::remove_local_folder(&conn, id).map_err(|error| error.to_string())?;
    Ok(folders.iter().map(LocalFolderOut::from).collect())
}

async fn scan_one_locked(
    app: &AppHandle,
    state: &AppState,
    folder: &LocalFolder,
) -> Result<CloudScanReport, String> {
    let mut report = CloudScanReport {
        folder_id: Some(folder.id),
        ..CloudScanReport::default()
    };
    scan::publish(
        app,
        &state.cloud.scan,
        &report,
        &format!("Scanning {}", folder.name),
    );
    let client = state.http.clone();
    let tmdb_key = settings::tmdb_key_for(state);
    let app_clone = app.clone();
    let scan_state = &state.cloud.scan;
    let outcome = {
        let mut progress = |current: &CloudScanReport| {
            scan::publish(&app_clone, scan_state, current, &summary_line(current));
        };
        scan_core(
            &state.db,
            &client,
            &tmdb_key,
            &folder.path,
            state.cloud.scan.token(),
            true,
            &mut progress,
        )
        .await?
    };
    report = outcome.report;
    report.folder_id = Some(folder.id);
    if outcome.complete {
        let conn = state.db.conn();
        let _ = library::mark_local_folder_scanned(&conn, folder.id, crate::db::now());
    }
    if report.indexed > 0 {
        scan::emit_library(app);
    }
    scan::publish_done(app, &state.cloud.scan, &report);
    Ok(report)
}

#[tauri::command]
pub async fn cloud_scan_local_folder(
    id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CloudScanReport, String> {
    let folder = {
        let conn = state.db.conn();
        library::local_folder_by_id(&conn, id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "That local folder is not tracked.".to_string())?
    };
    let _guard = state
        .cloud
        .scan
        .begin(&format!("Scanning {}", folder.name), false)?;
    scan_one_locked(&app, &state, &folder).await
}

#[tauri::command]
pub async fn cloud_scan_local_all(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<CloudScanReport>, String> {
    let folders = {
        let conn = state.db.conn();
        library::list_local_folders(&conn).map_err(|error| error.to_string())?
    };
    if folders.is_empty() {
        return Err("No local folders are tracked yet.".into());
    }
    let _guard = state.cloud.scan.begin("Scanning local folders", false)?;
    let mut reports = Vec::new();
    for folder in &folders {
        if state.cloud.scan.cancelled() {
            break;
        }
        reports.push(scan_one_locked(&app, &state, folder).await?);
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored-entry ZIP with real local headers, CD and EOCD.
    fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut offsets = Vec::new();
        for (name, data) in entries {
            offsets.push(out.len() as u32);
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&0u16.to_le_bytes()); // method: stored
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // crc (unused by parser)
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
        }
        let cd_offset = out.len() as u32;
        for (index, (name, data)) in entries.iter().enumerate() {
            out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&0u16.to_le_bytes()); // method
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra
            out.extend_from_slice(&0u16.to_le_bytes()); // comment
            out.extend_from_slice(&0u16.to_le_bytes()); // disk
            out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            out.extend_from_slice(&offsets[index].to_le_bytes());
            out.extend_from_slice(name.as_bytes());
        }
        let cd_size = out.len() as u32 - cd_offset;
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicBool = AtomicBool::new(false);
        let _ = NEXT;
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "duvy-local-test-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[tokio::test]
    async fn local_reader_analyzes_a_stored_zip() {
        let dir = temp_dir("zip");
        let zip_path = dir.join("Show.zip");
        let bytes = stored_zip(&[
            ("Show/Show.S01E01.mkv", b"first episode"),
            ("Show/poster.jpg", b"image"),
            ("Show/Show.S01E02.mkv", b"second episode"),
        ]);
        std::fs::write(&zip_path, &bytes).expect("write zip");

        let analysis = analyze_local_archive(&zip_path).await.expect("analyze");
        assert_eq!(analysis.entries.len(), 2, "only video entries index");
        assert_eq!(analysis.record.local_path.as_deref(), Some(path_string(&zip_path).as_str()));
        assert_eq!(analysis.entries[0].parsed.season, Some(1));
        assert_eq!(analysis.entries[0].parsed.episode, Some(1));
        assert_eq!(analysis.entries[0].compression_method, 0);
        // The data range must land exactly on the stored payload.
        let reader = LocalReader::open(&zip_path).expect("reader");
        let start = analysis.entries[0].data_start_offset;
        let payload = reader
            .read_range(start, start + analysis.entries[0].compressed_size - 1)
            .await
            .expect("payload");
        assert_eq!(payload, b"first episode");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn scan_core_indexes_plain_video_and_zip_then_prunes_deleted() {
        let dir = temp_dir("scan");
        std::fs::create_dir_all(dir.join("Season 1")).expect("season dir");
        let plain = dir.join("Season 1").join("Show.S01E03.mkv");
        std::fs::write(&plain, b"plain episode").expect("plain");
        let zip_path = dir.join("Show.zip");
        std::fs::write(
            &zip_path,
            stored_zip(&[("Show.S01E01.mkv", b"zip episode one"), ("Show.S01E02.mkv", b"zip episode two")]),
        )
        .expect("zip");

        let db_path = dir.join("test.db");
        let db = crate::db::Db(std::sync::Mutex::new(crate::db::open(&db_path).expect("db")));
        let client = reqwest::Client::new();
        let cancel = AtomicBool::new(false);
        let root = clean_canonical(&dir).expect("canonical");
        let key = format!("local:{root}");
        let plain_id = path_string(&plain);
        let zip_id = path_string(&zip_path);

        let mut first = scan_core(&db, &client, "", &root, &cancel, false, &mut |_| {})
            .await
            .expect("scan");
        assert!(first.complete);
        assert_eq!(first.report.indexed, 3, "{}", first.report.message);

        {
            let conn = db.conn();
            assert!(
                library::media_by_cloud_file(&conn, &plain_id)
                    .expect("query")
                    .is_some(),
                "plain row indexed"
            );
            let record = library::zip_archive(&conn, &zip_id)
                .expect("archive row")
                .expect("archive present");
            assert_eq!(record.local_path.as_deref(), Some(zip_id.as_str()));
            let mut stmt = conn
                .prepare("SELECT COUNT(*) FROM cloud_media WHERE cloud_folder_id = ?1 AND zip_entry_path IS NOT NULL")
                .expect("prep");
            let zip_rows: i64 = stmt.query_row([&key], |row| row.get(0)).expect("count");
            assert_eq!(zip_rows, 2);
        }

        // Deleting a file and rescanning removes its row but keeps the rest.
        std::fs::remove_file(&plain).expect("delete plain");
        first = scan_core(&db, &client, "", &root, &cancel, false, &mut |_| {})
            .await
            .expect("rescan");
        assert!(first.complete);
        {
            let conn = db.conn();
            assert!(
                library::media_by_cloud_file(&conn, &plain_id)
                    .expect("query")
                    .is_none(),
                "deleted plain row pruned"
            );
            assert!(
                library::media_by_cloud_file(&conn, &zip_id)
                    .expect("query")
                    .is_some(),
                "zip rows survive"
            );
        }
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
