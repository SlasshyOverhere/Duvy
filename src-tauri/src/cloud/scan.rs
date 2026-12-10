//! Drive folder scanning: recursive walk, classification, indexing, change
//! sync and the per-account scan lock.
//!
//! Everything that talks to the network yields; SQLite work happens in short
//! synchronous scopes between those awaits, never inside one.

use super::{archive, drive, enrich, library, parse, settings};
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use tauri::{AppHandle, Emitter, Manager, State};

/// The `changes.list` page token lives here between polls.
pub(crate) const CHANGES_TOKEN_KEY: &str = "drive_changes_token";
pub(crate) const ARCHIVE_REASON: &str = "Archive indexing arrives in P2";
const SCAN_LOCKED: &str =
    "A Cloud scan is already running. Wait for it to finish or cancel it.";
/// Adaptive window start: four in flight, growing on success (see
/// `bounded_map_adaptive`). Drive quota stays protected by the ceiling.
const INITIAL_WINDOW: usize = 4;
const MIN_WINDOW: usize = 2;
const SUCCESS_STREAK_TO_GROW: usize = 8;
const MAX_DEPTH: usize = 32;
const MAX_FILES: usize = 100_000;
const FAILURE_RETRY_LIMIT: i64 = 250;
const EVENT: &str = "cloud:scan";
/// Fired the moment freshly parsed rows land in the library (before
/// enrichment), so the UI updates at detection time, like SlasshyVault's
/// `library-updated` after its phase 1.
const LIBRARY_EVENT: &str = "cloud:library";

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudScanReport {
    /// The tracked folder's local row id; absent for a whole-Drive sync.
    pub folder_id: Option<i64>,
    pub scanned: i64,
    pub indexed: i64,
    pub skipped: i64,
    pub failed: i64,
    pub message: String,
    /// Titles indexed this run, for the completion notification. Never sent
    /// to the frontend.
    #[serde(skip)]
    pub names: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudScanStatus {
    pub running: bool,
    /// A silent background poll: the UI shows no scanning banner or toast.
    #[serde(default)]
    pub background: bool,
    pub message: String,
    pub scanned: i64,
    pub indexed: i64,
    pub skipped: i64,
    pub failed: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudDeleteReport {
    pub drive_file_id: String,
    pub drive_file_name: String,
    pub was_archive: bool,
    pub removed_rows: i64,
    pub already_gone: bool,
}

/// Scan lock, cancellation flag and the status `cloud_scan_status` reads.
pub struct ScanState {
    running: AtomicBool,
    background: AtomicBool,
    cancel: AtomicBool,
    status: Mutex<CloudScanStatus>,
}

impl ScanState {
    pub fn new() -> Self {
        Self {
            running: AtomicBool::new(false),
            background: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            status: Mutex::new(CloudScanStatus {
                running: false,
                message: "Idle".into(),
                ..CloudScanStatus::default()
            }),
        }
    }

    pub fn status(&self) -> CloudScanStatus {
        super::lock(&self.status).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub(crate) fn token(&self) -> &AtomicBool {
        &self.cancel
    }

    pub fn is_background(&self) -> bool {
        self.background.load(Ordering::SeqCst)
    }

    fn set(&self, status: CloudScanStatus) {
        *super::lock(&self.status) = status;
    }

    fn begin(&self, message: &str, background: bool) -> Result<ScanGuard<'_>, String> {
        if self
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(SCAN_LOCKED.into());
        }
        self.background.store(background, Ordering::SeqCst);
        self.cancel.store(false, Ordering::SeqCst);
        self.set(CloudScanStatus {
            running: true,
            background,
            message: message.to_string(),
            ..CloudScanStatus::default()
        });
        Ok(ScanGuard { state: self })
    }
}

impl Default for ScanState {
    fn default() -> Self {
        Self::new()
    }
}

struct ScanGuard<'a> {
    state: &'a ScanState,
}

impl Drop for ScanGuard<'_> {
    fn drop(&mut self) {
        self.state.running.store(false, Ordering::Release);
        self.state.background.store(false, Ordering::SeqCst);
        self.state.cancel.store(false, Ordering::SeqCst);
        let mut status = super::lock(&self.state.status);
        status.running = false;
        status.background = false;
    }
}

// ---------------------------------------------------------------------------
// Classification
// ---------------------------------------------------------------------------

/// Duvy's own playable set plus the common containers libmpv also opens.
pub(crate) const VIDEO_EXT: &[&str] = &[
    "mkv", "mp4", "webm", "avi", "mov", "m4v", "ts", "m2ts", "mts", "mpg", "mpeg", "wmv", "flv",
    "ogv", "3gp", "vob",
];
const ARCHIVE_EXT: &[&str] = &["zip", "rar", "tar", "gz", "tgz", "7z", "bz2", "xz", "iso"];
const ARCHIVE_MIME: &[&str] = &[
    "application/zip",
    "application/x-zip-compressed",
    "application/x-rar-compressed",
    "application/vnd.rar",
    "application/x-7z-compressed",
    "application/x-tar",
    "application/gzip",
    "application/x-gzip",
    "application/x-bzip2",
    "application/x-xz",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Video,
    Archive,
    Other,
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

pub(crate) fn classify(file: &drive::DriveFile) -> FileKind {
    let ext = extension(&file.name);
    if ARCHIVE_EXT.contains(&ext.as_str()) || ARCHIVE_MIME.contains(&file.mime_type.as_str()) {
        return FileKind::Archive;
    }
    if file.mime_type.starts_with("video/") || VIDEO_EXT.contains(&ext.as_str()) {
        return FileKind::Video;
    }
    FileKind::Other
}

// ---------------------------------------------------------------------------
// Walking
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct DriveEntry {
    file: drive::DriveFile,
    /// Folder names from the tracked root down to this file's parent.
    folders: Vec<String>,
}

/// Breadth-first walk: each level's folders are listed in parallel via the
/// adaptive map, results kept in batch order. Cancellation or the file cap
/// stops with whatever was collected, exactly like the old sequential walk.
async fn walk(
    state: &AppState,
    folder_id: &str,
    out: &mut Vec<DriveEntry>,
    seen: &mut HashSet<String>,
) -> Result<bool, String> {
    let mut complete = true;
    if out.len() >= MAX_FILES {
        return Ok(false);
    }
    seen.insert(folder_id.to_string());
    // (folder id, names from the tracked root to this folder, depth)
    let mut queue: VecDeque<(String, Vec<String>, usize)> = VecDeque::new();
    queue.push_back((folder_id.to_string(), Vec::new(), 0));
    while !queue.is_empty() {
        if state.cloud.scan.cancelled() {
            return Ok(false);
        }
        let batch: Vec<(String, Vec<String>, usize)> = queue.drain(..).collect();
        let (listings, _stats) =
            bounded_map_adaptive(batch, state.cloud.scan.token(), move |index, (id, path, depth)| async move {
                let result = drive::list_folder(state, &id).await;
                let success = result.is_ok();
                (index, (result, path, depth), success)
            })
            .await;
        for (result, path, depth) in listings {
            // One unreadable folder must not abort the whole walk or mark
            // the folder fully scanned.
            let children = match result {
                Ok(children) => children,
                Err(error) => {
                    eprintln!("[cloud scan] folder listing failed: {error}");
                    complete = false;
                    continue;
                }
            };
            for child in children {
                if out.len() >= MAX_FILES || state.cloud.scan.cancelled() {
                    return Ok(false);
                }
                if !seen.insert(child.id.clone()) {
                    continue;
                }
                if child.is_folder() {
                    if depth < MAX_DEPTH {
                        let mut sub_path = path.clone();
                        sub_path.push(child.name.clone());
                        queue.push_back((child.id.clone(), sub_path, depth + 1));
                    }
                } else {
                    out.push(DriveEntry {
                        file: child,
                        folders: path.clone(),
                    });
                }
            }
        }
    }
    Ok(complete)
}

#[derive(Debug, Clone)]
struct Candidate {
    file: drive::DriveFile,
    folders: Vec<String>,
    /// The tracked Drive folder this file belongs to.
    root: String,
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

fn summary(report: &CloudScanReport) -> String {
    format!(
        "Scanned {} files: {} indexed, {} skipped, {} failed.",
        report.scanned, report.indexed, report.skipped, report.failed
    )
}

fn publish(app: &AppHandle, scan: &ScanState, report: &CloudScanReport, message: &str) {
    let status = CloudScanStatus {
        running: true,
        background: scan.is_background(),
        message: message.to_string(),
        scanned: report.scanned,
        indexed: report.indexed,
        skipped: report.skipped,
        failed: report.failed,
    };
    scan.set(status.clone());
    let _ = app.emit(EVENT, status);
}

fn emit_library(app: &AppHandle) {
    let _ = app.emit(LIBRARY_EVENT, ());
}

/// Unique names in first-seen order, joined and capped for a notification body.
fn join_names(names: &[String], cap: usize) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for name in names {
        let name = name.trim();
        if !name.is_empty() && !seen.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            seen.push(name);
        }
    }
    let extra = seen.len().saturating_sub(3);
    let mut text = seen.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    if extra > 0 {
        text.push_str(&format!(", and {extra} more"));
    }
    if text.chars().count() > cap {
        text = format!("{}...", text.chars().take(cap).collect::<String>());
    }
    text
}

/// The completion-notification body: names what was indexed whenever known.
fn indexed_body(count: i64, names: &[String]) -> String {
    let joined = join_names(names, 140);
    if joined.is_empty() {
        format!(
            "Indexed {count} new item{} from Google Drive",
            if count == 1 { "" } else { "s" }
        )
    } else {
        format!("Indexed {joined} from Google Drive")
    }
}

/// SlasshyVault parity: a background poll that found new Drive files says so
/// (system notification only, no bell row) the moment the change batch
/// arrives - naming the file, zip first - before any indexing work.
fn notify_detected(app: &AppHandle, detected: &[(String, bool)]) {
    use tauri_plugin_notification::NotificationExt;
    let archive = detected.iter().find(|(_, is_archive)| *is_archive);
    let (title, body) = match archive {
        Some((name, _)) => {
            let title = if name.to_ascii_lowercase().ends_with(".zip") {
                "Zip detected in Google Drive"
            } else {
                "Archive detected in Google Drive"
            };
            let more = detected.len().saturating_sub(1);
            let suffix = if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            };
            (title, format!("{name}{suffix} - indexing it now."))
        }
        None => {
            let names: Vec<String> = detected.iter().map(|(name, _)| name.clone()).collect();
            (
                "New files detected in Google Drive",
                format!("{} - indexing now.", join_names(&names, 140)),
            )
        }
    };
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(&body)
        .show();
}

fn publish_done(app: &AppHandle, scan: &ScanState, report: &CloudScanReport) {
    let status = CloudScanStatus {
        running: false,
        background: scan.is_background(),
        message: report.message.clone(),
        scanned: report.scanned,
        indexed: report.indexed,
        skipped: report.skipped,
        failed: report.failed,
    };
    scan.set(status.clone());
    let _ = app.emit(EVENT, status);
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

enum ScanScope {
    Folder(i64),
    All,
    Changes,
}

async fn run_scan(
    app: &AppHandle,
    state: &AppState,
    scope: ScanScope,
    background: bool,
) -> Result<Vec<CloudScanReport>, String> {
    library::require_drive(state).await?;
    let folders = {
        let conn = state.db.conn();
        library::list_folders(&conn).map_err(|error| error.to_string())?
    };
    let start = match &scope {
        ScanScope::Folder(id) => folders
            .iter()
            .find(|folder| folder.id == *id)
            .map(|folder| format!("Scanning {}", folder.folder_name))
            .unwrap_or_else(|| "Scanning".into()),
        ScanScope::All => "Scanning every Cloud folder".into(),
        ScanScope::Changes => "Checking Drive changes".into(),
    };
    let _guard = state.cloud.scan.begin(&start, background)?;
    publish(app, &state.cloud.scan, &CloudScanReport::default(), &start);
    // A scan the user asked for retries metadata for rows that never matched,
    // even if background polls already burned their repair budget. The
    // silent 5s poll keeps the budget so quota is not spent on hopeless rows.
    let force_repair = match &scope {
        ScanScope::Changes => !background,
        _ => true,
    };

    match scope {
        ScanScope::Folder(id) => {
            let folder = {
                let conn = state.db.conn();
                library::folder_by_id(&conn, id).map_err(|error| error.to_string())?
            }
            .ok_or_else(|| "That Cloud folder is not tracked.".to_string())?;
            Ok(vec![scan_folder(app, state, &folder, force_repair).await?])
        }
        ScanScope::All => {
            if folders.is_empty() {
                let report = CloudScanReport {
                    message: "No Drive folders are tracked yet.".into(),
                    ..CloudScanReport::default()
                };
                publish_done(app, &state.cloud.scan, &report);
                return Ok(vec![report]);
            }
            let mut reports = Vec::new();
            for folder in &folders {
                if state.cloud.scan.cancelled() {
                    break;
                }
                reports.push(scan_folder(app, state, folder, force_repair).await?);
            }
            Ok(reports)
        }
        ScanScope::Changes => Ok(vec![sync_changes(app, state, &folders, force_repair).await?]),
    }
}

async fn scan_folder(
    app: &AppHandle,
    state: &AppState,
    folder: &library::CloudFolder,
    force_repair: bool,
) -> Result<CloudScanReport, String> {
    let mut report = CloudScanReport {
        folder_id: Some(folder.id),
        ..CloudScanReport::default()
    };
    publish(
        app,
        &state.cloud.scan,
        &report,
        &format!("Listing {}", folder.folder_name),
    );

    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let complete = walk(state, &folder.folder_id, &mut entries, &mut seen).await?;
    report.scanned = entries.len() as i64;

    let mut fresh_candidates = Vec::new();
    let mut archive_ids = HashSet::new();
    for entry in entries {
        if state.cloud.scan.cancelled() {
            break;
        }
        match classify(&entry.file) {
            FileKind::Archive => {
                archive_ids.insert(entry.file.id.clone());
                let already_current = {
                    let conn = state.db.conn();
                    library::archive_indexed_current(&conn, &entry.file.id, entry.file.size)
                        .unwrap_or(false)
                };
                if already_current {
                    report.skipped += 1;
                } else if archive::is_archive_file(&entry.file) {
                    if let Err(error) =
                        index_archive(app, state, &entry.file, Some(folder.folder_id.clone()), &mut report)
                            .await
                    {
                        report.failed += 1;
                        let conn = state.db.conn();
                        let _ = library::record_failure(
                            &conn,
                            &entry.file.id,
                            &entry.file.name,
                            &error,
                        );
                    }
                } else {
                    let conn = state.db.conn();
                    library::record_failure(
                        &conn,
                        &entry.file.id,
                        &entry.file.name,
                        ARCHIVE_REASON,
                    )?;
                    report.skipped += 1;
                }
            }
            FileKind::Video => {
                // Already-indexed files still go through the candidate
                // pipeline: index_candidates skips them only when name, size
                // and enrichment are unchanged, so a rename or edit in Drive
                // is picked up by a scan instead of being skipped forever.
                let existing = {
                    let conn = state.db.conn();
                    library::media_by_cloud_file(&conn, &entry.file.id)?
                };
                if existing.is_some() {
                    let conn = state.db.conn();
                    let _ = library::clear_failure(&conn, &entry.file.id);
                }
                fresh_candidates.push(Candidate {
                    file: entry.file,
                    folders: entry.folders,
                    root: folder.folder_id.clone(),
                });
            }
            FileKind::Other => {}
        }
    }

    // The failure log gets one more chance, ahead of the fresh files.
    let failures = {
        let conn = state.db.conn();
        library::pending_failures(&conn, FAILURE_RETRY_LIMIT)?
    };
    let mut retry_candidates = Vec::new();
    let mut names_cache: std::collections::HashMap<String, (String, Vec<String>)> =
        std::collections::HashMap::new();
    for failure in failures {
        if state.cloud.scan.cancelled() {
            break;
        }
        if seen.contains(&failure.cloud_file_id) || archive_ids.contains(&failure.cloud_file_id) {
            continue;
        }
        if let Ok(file) = drive::file_meta(state, &failure.cloud_file_id).await
            && classify(&file) == FileKind::Video
        {
            let root = {
                let conn = state.db.conn();
                library::folder_of_cloud_file(&conn, &file.id)?
            }
            .unwrap_or_else(|| folder.folder_id.clone());
            report.scanned += 1;
            let tracked_root: HashSet<String> = [root.clone()].into_iter().collect();
            let folders = ancestor_names(state, &file, &tracked_root, &mut names_cache).await;
            retry_candidates.push(Candidate { file, folders, root });
        }
    }
    retry_candidates.append(&mut fresh_candidates);
    let candidates = retry_candidates;

    index_candidates(app, state, candidates, &mut report, force_repair).await?;
    repair_pass(app, state, &mut report, force_repair).await?;

    if complete && !state.cloud.scan.cancelled() {
        let conn = state.db.conn();
        library::mark_folder_scanned(&conn, folder.id, crate::db::now())
            .map_err(|error| error.to_string())?;
    }
    report.message = summary(&report);
    if !complete && !state.cloud.scan.cancelled() {
        report.message.push_str(" Some folders could not be read in full; scan again to finish.");
    }
    if state.cloud.scan.cancelled() {
        report.message = format!("Scan cancelled. {}", report.message);
    }
    publish_done(app, &state.cloud.scan, &report);
    Ok(report)
}

// ---------------------------------------------------------------------------
// Indexing
// ---------------------------------------------------------------------------

/// Ceiling for the AIMD window: twice the CPU count, clamped to 8..=16.
pub(crate) fn adaptive_ceiling() -> usize {
    let doubled = std::thread::available_parallelism()
        .map(|count| count.get().saturating_mul(2))
        .unwrap_or(8);
    doubled.clamp(8, 16)
}

/// AIMD window state, owned by the map's single loop (never by workers).
#[derive(Debug)]
pub(crate) struct AdaptiveWindow {
    pub(crate) window: usize,
    pub(crate) ceiling: usize,
    streak: usize,
    pub(crate) successes: usize,
    pub(crate) failures: usize,
    pub(crate) max_window: usize,
}

impl AdaptiveWindow {
    pub(crate) fn new() -> Self {
        let ceiling = adaptive_ceiling();
        let window = INITIAL_WINDOW.clamp(MIN_WINDOW, ceiling);
        Self {
            window,
            ceiling,
            streak: 0,
            successes: 0,
            failures: 0,
            max_window: window,
        }
    }

    pub(crate) fn on_success(&mut self) {
        self.successes += 1;
        self.streak += 1;
        if self.streak >= SUCCESS_STREAK_TO_GROW {
            self.window = (self.window + 1).min(self.ceiling);
            self.max_window = self.max_window.max(self.window);
            self.streak = 0;
        }
    }

    pub(crate) fn on_failure(&mut self) {
        self.failures += 1;
        self.window = (self.window / 2).max(MIN_WINDOW).min(self.ceiling);
        self.streak = 0;
    }

    pub(crate) fn stats(&self) -> AdaptiveStats {
        AdaptiveStats {
            initial_window: INITIAL_WINDOW.clamp(MIN_WINDOW, self.ceiling),
            final_window: self.window,
            max_window: self.max_window,
            ceiling: self.ceiling,
            successes: self.successes,
            failures: self.failures,
        }
    }
}

impl Default for AdaptiveWindow {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AdaptiveStats {
    pub(crate) initial_window: usize,
    pub(crate) final_window: usize,
    pub(crate) max_window: usize,
    pub(crate) ceiling: usize,
    pub(crate) successes: usize,
    pub(crate) failures: usize,
}

/// Bounded fan-out that keeps the input order and adapts its own limit:
/// each future reports `(index, output, success)`; the window starts at
/// `INITIAL_WINDOW`, grows by one per 8 consecutive successes up to the
/// ceiling, and halves (floor `MIN_WINDOW`) on any failure. Futures are
/// polled locally in this one loop, so callers may borrow non-'static state.
pub(crate) async fn bounded_map_adaptive<I, O, F, Fut>(
    items: Vec<I>,
    cancel: &AtomicBool,
    make: F,
) -> (Vec<O>, AdaptiveStats)
where
    F: Fn(usize, I) -> Fut,
    Fut: Future<Output = (usize, O, bool)> + Send,
{
    let mut slots: Vec<Option<O>> = (0..items.len()).map(|_| None).collect();
    let mut pending = items.into_iter().enumerate();
    let mut inflight: Vec<Pin<Box<Fut>>> = Vec::new();
    let mut window = AdaptiveWindow::new();
    std::future::poll_fn(|cx: &mut Context<'_>| loop {
        // Stop launching new work on cancel; in-flight futures drain so
        // finished slots stay aligned for the caller.
        let cancelled = cancel.load(Ordering::SeqCst);
        while !cancelled && inflight.len() < window.window {
            let Some((index, item)) = pending.next() else {
                break;
            };
            inflight.push(Box::pin(make(index, item)));
        }
        if inflight.is_empty() {
            return Poll::Ready(());
        }
        let mut progressed = false;
        let mut i = 0;
        while i < inflight.len() {
            match inflight[i].as_mut().poll(cx) {
                Poll::Ready((index, output, success)) => {
                    if let Some(slot) = slots.get_mut(index) {
                        *slot = Some(output);
                    }
                    if success {
                        window.on_success();
                    } else {
                        window.on_failure();
                    }
                    inflight.swap_remove(i);
                    progressed = true;
                }
                Poll::Pending => i += 1,
            }
        }
        if !progressed {
            return Poll::Pending;
        }
    })
    .await;
    let results = slots.into_iter().flatten().collect();
    (results, window.stats())
}

/// Fetches each wanted show's full video list once, instead of once per
/// episode inside the enrichment window.
async fn show_video_map(
    state: &AppState,
    imdbs: Vec<String>,
) -> Arc<HashMap<String, Vec<crate::addons::Video>>> {
    if imdbs.is_empty() {
        return Arc::new(HashMap::new());
    }
    let client = state.http.clone();
    let (resolved, _stats) = bounded_map_adaptive(imdbs, state.cloud.scan.token(), {
        let client = client.clone();
        move |index, imdb| {
            let client = client.clone();
            async move {
                let videos = enrich::show_videos(&client, &imdb).await;
                let success = videos.is_some();
                (index, (imdb, videos), success)
            }
        }
    })
    .await;
    Arc::new(
        resolved
            .into_iter()
            .filter_map(|(imdb, videos)| videos.map(|videos| (imdb, videos)))
            .collect(),
    )
}

fn prefetched_episode(
    map: &HashMap<String, Vec<crate::addons::Video>>,
    show: &enrich::MediaMetadata,
    season: i64,
    episode: i64,
) -> Option<enrich::MediaMetadata> {
    let imdb = show.imdb_id.as_deref()?;
    enrich::episode_from_videos(map.get(imdb)?, season, episode)
}

/// find_or_create_show within one scan: the same show resolves once, not
/// once per episode (each call used to re-SELECT and re-UPDATE the row).
fn show_cache_key(
    parsed: &parse::ParsedMedia,
    metadata: Option<&enrich::MediaMetadata>,
    folder: &str,
) -> String {
    let title = metadata
        .map(|meta| meta.title.trim().to_string())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| parsed.title.clone());
    let year = metadata.and_then(|meta| meta.year).or(parsed.year);
    match metadata.and_then(|meta| meta.tmdb_id) {
        Some(id) => format!("{folder}:tmdb:{id}"),
        None => format!(
            "{folder}:{}:{}",
            parse::normalize_title(&title),
            year.map_or_else(|| "any".to_string(), |year| year.to_string())
        ),
    }
}

fn find_or_create_cached(
    conn: &rusqlite::Connection,
    folder: &str,
    parsed: &parse::ParsedMedia,
    metadata: Option<&enrich::MediaMetadata>,
    cache: &mut HashMap<String, i64>,
) -> Result<i64, String> {
    let key = show_cache_key(parsed, metadata, folder);
    if let Some(id) = cache.get(&key) {
        return Ok(*id);
    }
    let id = library::find_or_create_show(conn, Some(folder), parsed, metadata)?;
    cache.insert(key, id);
    Ok(id)
}

async fn index_candidates(
    app: &AppHandle,
    state: &AppState,
    candidates: Vec<Candidate>,
    report: &mut CloudScanReport,
    force_repair: bool,
) -> Result<(), String> {
    if candidates.is_empty() {
        return Ok(());
    }

    // Parse first: a name with no usable title is a stored failure, not a row.
    let mut parsed: Vec<(Candidate, parse::ParsedMedia)> = Vec::new();
    for candidate in candidates {
        if state.cloud.scan.cancelled() {
            break;
        }
        let stored = {
            let conn = state.db.conn();
            library::media_identity_by_cloud_file(&conn, &candidate.file.id)?
        };
        let already_indexed = stored.is_some();
        let Some(media) = parse::parse_with_folders(&candidate.file.name, &candidate.folders)
        else {
            if already_indexed {
                // A changed file whose name no longer parses keeps its row.
                report.skipped += 1;
            } else {
                let conn = state.db.conn();
                library::record_failure(
                    &conn,
                    &candidate.file.id,
                    &candidate.file.name,
                    "Could not read a title from the file name",
                )?;
                report.failed += 1;
            }
            continue;
        };
        if media.kind == parse::MediaKind::Episode && !media.is_indexable_episode() {
            if already_indexed {
                report.skipped += 1;
            } else {
                let conn = state.db.conn();
                library::record_failure(
                    &conn,
                    &candidate.file.id,
                    &candidate.file.name,
                    "Could not read a season and episode from the file name",
                )?;
                report.failed += 1;
            }
            continue;
        }
        // Already indexed under this name and size: re-enriching and
        // re-upserting on every poll is pure waste (and quota burn).
        if let Some(stored) = &stored {
            let size_same = match (stored.file_size_bytes, candidate.file.size) {
                (Some(stored_size), Some(now)) => {
                    stored_size == now.min(i64::MAX as u64) as i64
                }
                _ => true,
            };
            // Unchanged only when the identity matches AND enrichment
            // previously produced something (a poster or a TMDB id on the
            // movie, or on its show for episodes). Rows indexed by an older
            // parser/enricher fail this and get repaired on this scan.
            let complete = match media.kind {
                parse::MediaKind::Movie => {
                    stored.poster_path.is_some() || stored.tmdb_id.is_some()
                }
                parse::MediaKind::Episode => {
                    stored.parent_poster_path.is_some() || stored.parent_tmdb_id.is_some()
                }
            };
            let identity_match = match media.kind {
                parse::MediaKind::Movie => {
                    parse::normalize_title(&stored.title)
                        == parse::normalize_title(&media.title)
                }
                parse::MediaKind::Episode => {
                    stored.season == media.season
                        && stored.episode == media.episode
                        && stored.parent_title.as_deref().is_some_and(|parent| {
                            parse::normalize_title(parent)
                                == parse::normalize_title(&media.title)
                        })
                }
            };
            // An item enrichment can never complete (no TMDB match exists)
            // must not retry on every 5s poll forever: three repair attempts
            // per unchanged identity, then it is left alone until its name
            // or size changes.
            const MAX_REPAIR_ATTEMPTS: i64 = 3;
            let repair_key = format!("repair:{}", candidate.file.id);
            let retries: i64 = {
                let conn = state.db.conn();
                library::kv_get(&conn, &repair_key)
                    .ok()
                    .flatten()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0)
            };
            // A user-pressed scan forces one more enrichment attempt even
            // after the background repair budget (3) is spent. A movie row
            // still carrying season/episode numbers from a misparse is not
            // unchanged either: let the rewrite clear them.
            let kind_fields_match = media.kind != parse::MediaKind::Movie
                || (stored.season.is_none() && stored.episode.is_none());
            let unchanged = size_same
                && identity_match
                && kind_fields_match
                && (complete || (!force_repair && retries >= MAX_REPAIR_ATTEMPTS));
            if unchanged {
                report.skipped += 1;
                continue;
            }
            {
                let conn = state.db.conn();
                if identity_match && !complete && size_same {
                    let _ = library::kv_set(&conn, &repair_key, &(retries + 1).to_string());
                } else {
                    let _ = library::kv_delete(&conn, &repair_key);
                }
            }
        }
        parsed.push((candidate, media));
    }
    if parsed.is_empty() {
        return Ok(());
    }

    let mut show_ids: HashMap<String, i64> = HashMap::new();
    // Phase 1 (SlasshyVault): land the parsed rows now so the library shows
    // the new files at detection time; enrichment below overwrites them.
    let mut landed = 0;
    for (candidate, media) in &parsed {
        if state.cloud.scan.cancelled() {
            break;
        }
        if write_candidate(
            state,
            candidate,
            media,
            None,
            &enrich::MediaMetadata::default(),
            &mut show_ids,
        )
        .is_ok()
        {
            landed += 1;
        }
    }
    if landed > 0 {
        emit_library(app);
    }

    let client = state.http.clone();
    let tmdb_key = settings::tmdb_key_for(state);

    // One show lookup per distinct show, not one per episode.
    let mut show_requests: Vec<(String, String, Option<i64>)> = Vec::new();
    let mut seen_shows = HashSet::new();
    for (_, media) in &parsed {
        if media.kind != parse::MediaKind::Episode {
            continue;
        }
        let key = parse::normalize_title(&media.title);
        if seen_shows.insert(key.clone()) {
            show_requests.push((key, media.title.clone(), media.year));
        }
    }
    let (resolved, _stats) = bounded_map_adaptive(show_requests, state.cloud.scan.token(), {
        let client = client.clone();
        let tmdb_key = tmdb_key.clone();
        move |index, (show_key, title, year)| {
            let client = client.clone();
            let tmdb_key = tmdb_key.clone();
            async move {
                let metadata = enrich::match_title(&client, &tmdb_key, &title, year, true).await;
                let success = metadata.is_some();
                (index, (show_key, metadata), success)
            }
        }
    })
    .await;
    let shows: HashMap<String, enrich::MediaMetadata> = resolved
        .into_iter()
        .filter_map(|(key, metadata)| metadata.map(|metadata| (key, metadata)))
        .collect();

    // Episode metadata already cached for a known show needs no request.
    let cached: HashMap<(String, i64, i64), enrich::MediaMetadata> = {
        let conn = state.db.conn();
        let mut cached = HashMap::new();
        for (_, media) in &parsed {
            if media.kind != parse::MediaKind::Episode {
                continue;
            }
            let (Some(season), Some(episode)) = (media.season, media.episode) else {
                continue;
            };
            let show_key = parse::normalize_title(&media.title);
            let Some(tmdb_id) = shows.get(&show_key).and_then(|show| show.tmdb_id) else {
                continue;
            };
            if let Ok(Some(metadata)) =
                library::cached_episode_metadata(&conn, tmdb_id, season, episode)
            {
                cached.insert((show_key, season, episode), metadata);
            }
        }
        cached
    };

    // Fetch each wanted show's episode list once, and share the lookup maps
    // by Arc so per-item clones stop copying both HashMaps.
    let video_map = {
        let mut wanted: Vec<String> = Vec::new();
        for (_, media) in &parsed {
            if media.kind != parse::MediaKind::Episode {
                continue;
            }
            let (Some(season), Some(episode)) = (media.season, media.episode) else {
                continue;
            };
            let show_key = parse::normalize_title(&media.title);
            if cached.contains_key(&(show_key.clone(), season, episode)) {
                continue;
            }
            if let Some(imdb) = shows.get(&show_key).and_then(|show| show.imdb_id.clone())
                && !wanted.contains(&imdb)
            {
                wanted.push(imdb);
            }
        }
        show_video_map(state, wanted).await
    };
    let shows = Arc::new(shows);
    let cached = Arc::new(cached);

    let (enriched, _stats) = bounded_map_adaptive(parsed, state.cloud.scan.token(), {
        let client = client.clone();
        let tmdb_key = tmdb_key.clone();
        let shows = shows.clone();
        let cached = cached.clone();
        let video_map = video_map.clone();
        move |index, (candidate, media)| {
            let client = client.clone();
            let tmdb_key = tmdb_key.clone();
            let shows = shows.clone();
            let cached = cached.clone();
            let video_map = video_map.clone();
            async move {
                match media.kind {
                    parse::MediaKind::Movie => {
                        let matched = enrich::match_title(
                            &client,
                            &tmdb_key,
                            &media.title,
                            media.year,
                            false,
                        )
                        .await;
                        let success = matched.is_some();
                        let playable = matched.unwrap_or_default();
                        (index, (candidate, media, None, playable), success)
                    }
                    parse::MediaKind::Episode => {
                        let show_key = parse::normalize_title(&media.title);
                        let show = shows.get(&show_key).cloned();
                        let season = media.season.unwrap_or(1);
                        let episode = media.episode.unwrap_or(0);
                        let playable = match cached.get(&(show_key, season, episode)) {
                            Some(metadata) => metadata.clone(),
                            None => match &show {
                                Some(show) => match prefetched_episode(
                                    &video_map,
                                    show,
                                    season,
                                    episode,
                                ) {
                                    Some(metadata) => metadata,
                                    None => {
                                        enrich::episode_metadata(
                                            &client,
                                            show,
                                            season,
                                            episode,
                                        )
                                        .await
                                        .unwrap_or_default()
                                    }
                                },
                                None => enrich::MediaMetadata::default(),
                            },
                        };
                        let success = playable != enrich::MediaMetadata::default();
                        (index, (candidate, media, show, playable), success)
                    }
                }
            }
        }
    })
    .await;

    // Short DB scopes between network waits; the lock is never held over one.
    let mut since_event = 0;
    for (candidate, media, show, playable) in enriched {
        if state.cloud.scan.cancelled() {
            break;
        }
        match write_candidate(state, &candidate, &media, show.as_ref(), &playable, &mut show_ids) {
            Ok(()) => {
                report.indexed += 1;
                report.names.push(if playable.title.trim().is_empty() {
                    media.title.clone()
                } else {
                    playable.title.clone()
                });
                let conn = state.db.conn();
                let _ = library::clear_failure(&conn, &candidate.file.id);
            }
            Err(error) => {
                report.failed += 1;
                let conn = state.db.conn();
                let _ = library::record_failure(&conn, &candidate.file.id, &candidate.file.name, &error);
            }
        }
        since_event += 1;
        if since_event >= 25 {
            since_event = 0;
            publish(app, &state.cloud.scan, report, &summary(report));
        }
    }
    Ok(())
}

/// Repair pass at the end of every scan: rows whose stored title still
/// carries release tags, or that never matched metadata (no poster, no TMDB
/// id), are re-parsed and re-enriched from their Drive file. This is what
/// makes Scan / Check-for-changes heal libraries indexed by older parsers.
/// Suspicious rows backed by an archive re-run archive indexing (bounded
/// by a per-archive repair budget on background polls, forced on scans the
/// user pressed).
async fn repair_pass(
    app: &AppHandle,
    state: &AppState,
    report: &mut CloudScanReport,
    force_repair: bool,
) -> Result<(), String> {
    if state.cloud.scan.cancelled() {
        return Ok(());
    }
    let rows = {
        let conn = state.db.conn();
        library::suspicious_top_level(&conn, !force_repair)?
    };
    if rows.is_empty() {
        return Ok(());
    }
    publish(
        app,
        &state.cloud.scan,
        report,
        &format!("Repairing {} titles", rows.len()),
    );
    let mut candidates = Vec::new();
    let mut names_cache: std::collections::HashMap<String, (String, Vec<String>)> =
        std::collections::HashMap::new();
    let mut archives: Vec<(drive::DriveFile, String)> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    for row in rows {
        if state.cloud.scan.cancelled() {
            break;
        }
        let Some(file_id) = row.file_id else {
            continue;
        };
        if !seen_files.insert(file_id.clone()) {
            continue;
        }
        // Budget before any network call: rows whose repair attempts are
        // spent must not cost a Drive fetch on every 5s poll.
        if !force_repair {
            let spent = [format!("repair:{file_id}"), format!("repair-archive:{file_id}")]
                .iter()
                .any(|key| {
                    let conn = state.db.conn();
                    library::kv_get(&conn, key)
                        .ok()
                        .flatten()
                        .and_then(|v| v.parse::<i64>().ok())
                        .is_some_and(|attempts| attempts >= 3)
                });
            if spent {
                continue;
            }
        }
        if let Ok(file) = drive::file_meta(state, &file_id).await {
            let root = row.folder_id.unwrap_or_else(|| "root".to_string());
            match classify(&file) {
                FileKind::Video => {
                    let tracked_root: HashSet<String> = [root.clone()].into_iter().collect();
                    let folders =
                        ancestor_names(state, &file, &tracked_root, &mut names_cache).await;
                    candidates.push(Candidate { file, folders, root });
                }
                FileKind::Archive => archives.push((file, root)),
                FileKind::Other => {}
            }
        }
    }
    for (file, root) in archives {
        if state.cloud.scan.cancelled() {
            break;
        }
        if !force_repair {
            // Same budget as plain-file repair: three background attempts
            // per unchanged archive, then leave it to the next manual scan.
            const MAX_ARCHIVE_REPAIRS: i64 = 3;
            let key = format!("repair-archive:{}", file.id);
            let attempts: i64 = {
                let conn = state.db.conn();
                library::kv_get(&conn, &key)
                    .ok()
                    .flatten()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0)
            };
            if attempts >= MAX_ARCHIVE_REPAIRS {
                continue;
            }
            let conn = state.db.conn();
            let _ = library::kv_set(&conn, &key, &(attempts + 1).to_string());
        }
        if let Err(error) = index_archive(app, state, &file, Some(root), report).await {
            report.failed += 1;
            let conn = state.db.conn();
            let _ = library::record_failure(&conn, &file.id, &file.name, &error);
        }
    }
    index_candidates(app, state, candidates, report, force_repair).await?;
    let conn = state.db.conn();
    let _ = library::delete_empty_shows(&conn);
    Ok(())
}

fn write_candidate(
    state: &AppState,
    candidate: &Candidate,
    media: &parse::ParsedMedia,
    show: Option<&enrich::MediaMetadata>,
    playable: &enrich::MediaMetadata,
    show_ids: &mut HashMap<String, i64>,
) -> Result<(), String> {
    let conn = state.db.conn();
    let file_size = candidate
        .file
        .size
        .map(|size| size.min(i64::MAX as u64) as i64);
    match media.kind {
        parse::MediaKind::Movie => {
            let title = if playable.title.trim().is_empty() {
                media.title.clone()
            } else {
                playable.title.clone()
            };
            let row = library::MediaRow {
                file_path: Some(format!("gdrive:{}", candidate.file.id)),
                media_type: "movie".into(),
                title,
                year: playable.year.or(media.year),
                overview: playable.overview.clone(),
                cast_names: playable.cast_names.clone(),
                director: playable.director.clone(),
                poster_path: playable.poster.clone(),
                duration_seconds: playable.runtime_seconds,
                tmdb_id: playable.tmdb_id,
                imdb_id: playable.imdb_id.clone(),
                cloud_file_id: Some(candidate.file.id.clone()),
                cloud_folder_id: Some(candidate.root.clone()),
                file_size_bytes: file_size,
                ..library::MediaRow::default()
            };
            library::upsert_media(&conn, &row)?;
        }
        parse::MediaKind::Episode => {
            let show_id =
                find_or_create_cached(&conn, &candidate.root, media, show, show_ids)?;
            let season = media.season.unwrap_or(1);
            let episode = media.episode.unwrap_or(0);
            let row = library::MediaRow {
                parent_id: Some(show_id),
                file_path: Some(format!("gdrive:{}", candidate.file.id)),
                media_type: "tvepisode".into(),
                title: media.episode_label(),
                year: show.and_then(|show| show.year).or(media.year),
                overview: playable.overview.clone(),
                season_number: Some(season),
                episode_number: Some(episode),
                episode_title: playable.episode_title.clone(),
                still_path: playable.still.clone(),
                tmdb_id: show.and_then(|show| show.tmdb_id),
                imdb_id: show.and_then(|show| show.imdb_id.clone()),
                cloud_file_id: Some(candidate.file.id.clone()),
                cloud_folder_id: Some(candidate.root.clone()),
                file_size_bytes: file_size,
                ..library::MediaRow::default()
            };
            library::upsert_media(&conn, &row)?;
            if let Some(tmdb_id) = show.and_then(|show| show.tmdb_id) {
                library::save_episode_metadata(&conn, tmdb_id, season, episode, playable)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Archive indexing
// ---------------------------------------------------------------------------

/// One archive entry as a library row; shared by the phase-1 (parsed only)
/// and phase-2 (enriched) writes.
fn archive_row(
    conn: &rusqlite::Connection,
    file: &drive::DriveFile,
    root: Option<&str>,
    entry: &archive::IndexedEntry,
    show: Option<&enrich::MediaMetadata>,
    playable: &enrich::MediaMetadata,
    show_ids: &mut HashMap<String, i64>,
) -> Result<library::MediaRow, String> {
    let season = entry.parsed.season.unwrap_or(1);
    let episode = entry.parsed.episode.unwrap_or(0);
    let parent_id = if entry.parsed.kind == parse::MediaKind::Episode {
        Some(find_or_create_cached(
            conn,
            root.unwrap_or("root"),
            &entry.parsed,
            show,
            show_ids,
        )?)
    } else {
        None
    };
    let (media_type, title) = match entry.parsed.kind {
        parse::MediaKind::Episode => ("tvepisode".to_string(), entry.parsed.episode_label()),
        parse::MediaKind::Movie => (
            "movie".to_string(),
            if playable.title.trim().is_empty() {
                entry.parsed.title.clone()
            } else {
                playable.title.clone()
            },
        ),
    };
    Ok(library::MediaRow {
        parent_id,
        file_path: Some(format!("zip://{}/{}", file.id, entry.path)),
        media_type,
        title,
        year: show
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
        tmdb_id: show.and_then(|show| show.tmdb_id).or(playable.tmdb_id),
        imdb_id: show
            .and_then(|show| show.imdb_id.clone())
            .or_else(|| playable.imdb_id.clone()),
        cloud_file_id: Some(file.id.clone()),
        cloud_folder_id: root.map(str::to_string),
        file_size_bytes: Some(entry.uncompressed_size.min(i64::MAX as u64) as i64),
        archive_format: Some("zip".into()),
        parent_zip_id: Some(file.id.clone()),
        zip_entry_path: Some(entry.path.clone()),
        zip_local_header_offset: Some(entry.local_header_offset.min(i64::MAX as u64) as i64),
        zip_data_start_offset: Some(entry.data_start_offset.min(i64::MAX as u64) as i64),
        zip_compressed_size: Some(entry.compressed_size.min(i64::MAX as u64) as i64),
        zip_uncompressed_size: Some(entry.uncompressed_size.min(i64::MAX as u64) as i64),
        zip_crc32: Some(entry.crc32 as i64),
        zip_compression_method: Some(entry.compression_method as i64),
    })
}

/// Indexes one ZIP archive without downloading it: analyze by ranges, parse
/// the entries, enrich each show once, then upsert the child rows.
async fn index_archive(
    app: &AppHandle,
    state: &AppState,
    file: &drive::DriveFile,
    root: Option<String>,
    report: &mut CloudScanReport,
) -> Result<archive::CloudArchiveReport, String> {
    publish(
        app,
        &state.cloud.scan,
        report,
        &format!("Indexing {}", file.name),
    );
    let file = if file.size.is_none() {
        drive::file_meta(state, &file.id).await?
    } else {
        file.clone()
    };
    let analysis = archive::analyze_archive(state, &file).await?;
    let archive::ArchiveAnalysis {
        record,
        entries,
        skipped: _,
    } = analysis;

    let mut show_ids: HashMap<String, i64> = HashMap::new();
    // Phase 1 (SlasshyVault): land the parsed entries now so a whole series
    // zip is browsable the moment it is detected; enrichment overwrites them.
    {
        let conn = state.db.conn();
        library::upsert_zip_archive(&conn, &record)?;
        let mut rows = Vec::new();
        for entry in &entries {
            if state.cloud.scan.cancelled() {
                break;
            }
            rows.push(archive_row(
                &conn,
                &file,
                root.as_deref(),
                entry,
                None,
                &enrich::MediaMetadata::default(),
                &mut show_ids,
            )?);
        }
        // A cancelled phase 1 must not write its partial row set (the write
        // deletes every row outside it) and must not stamp the archive as
        // current: the next scan re-indexes it in full.
        if !state.cloud.scan.cancelled() && !rows.is_empty() {
            library::index_archive_entries(&conn, &file.id, &rows)?;
        }
    }
    if !state.cloud.scan.cancelled() {
        emit_library(app);
    }

    // One show lookup per distinct show, exactly like the plain-video path.
    let mut show_requests: Vec<(String, String, Option<i64>)> = Vec::new();
    let mut seen_shows = HashSet::new();
    for entry in &entries {
        if entry.parsed.kind != parse::MediaKind::Episode {
            continue;
        }
        let key = parse::normalize_title(&entry.parsed.title);
        if seen_shows.insert(key.clone()) {
            show_requests.push((key, entry.parsed.title.clone(), entry.parsed.year));
        }
    }
    let client = state.http.clone();
    let tmdb_key = settings::tmdb_key_for(state);

    let (resolved, _stats) = bounded_map_adaptive(show_requests, state.cloud.scan.token(), {
        let client = client.clone();
        let tmdb_key = tmdb_key.clone();
        move |index, (show_key, title, year)| {
            let client = client.clone();
            let tmdb_key = tmdb_key.clone();
            async move {
                let metadata = enrich::match_title(&client, &tmdb_key, &title, year, true).await;
                let success = metadata.is_some();
                (index, (show_key, metadata), success)
            }
        }
    })
    .await;
    let shows: HashMap<String, enrich::MediaMetadata> = resolved
        .into_iter()
        .filter_map(|(key, metadata)| metadata.map(|metadata| (key, metadata)))
        .collect();

    // Episode metadata already cached for a known show needs no request.
    let cached: HashMap<(String, i64, i64), enrich::MediaMetadata> = {
        let conn = state.db.conn();
        let mut cached = HashMap::new();
        for entry in &entries {
            if entry.parsed.kind != parse::MediaKind::Episode {
                continue;
            }
            let (Some(season), Some(episode)) = (entry.parsed.season, entry.parsed.episode) else {
                continue;
            };
            let show_key = parse::normalize_title(&entry.parsed.title);
            let Some(tmdb_id) = shows.get(&show_key).and_then(|show| show.tmdb_id) else {
                continue;
            };
            if let Ok(Some(metadata)) =
                library::cached_episode_metadata(&conn, tmdb_id, season, episode)
            {
                cached.insert((show_key, season, episode), metadata);
            }
        }
        cached
    };

    let video_map = {
        let mut wanted: Vec<String> = Vec::new();
        for entry in &entries {
            if entry.parsed.kind != parse::MediaKind::Episode {
                continue;
            }
            let (Some(season), Some(episode)) = (entry.parsed.season, entry.parsed.episode)
            else {
                continue;
            };
            let show_key = parse::normalize_title(&entry.parsed.title);
            if cached.contains_key(&(show_key.clone(), season, episode)) {
                continue;
            }
            if let Some(imdb) = shows.get(&show_key).and_then(|show| show.imdb_id.clone())
                && !wanted.contains(&imdb)
            {
                wanted.push(imdb);
            }
        }
        show_video_map(state, wanted).await
    };
    let shows = Arc::new(shows);
    let cached = Arc::new(cached);

    let entry_count = entries.len();
    let (enriched, _stats) = bounded_map_adaptive(entries, state.cloud.scan.token(), {
        let client = client.clone();
        let tmdb_key = tmdb_key.clone();
        let shows = shows.clone();
        let cached = cached.clone();
        let video_map = video_map.clone();
        move |index, entry| {
            let client = client.clone();
            let tmdb_key = tmdb_key.clone();
            let shows = shows.clone();
            let cached = cached.clone();
            let video_map = video_map.clone();
            async move {
                match entry.parsed.kind {
                    parse::MediaKind::Movie => {
                        let matched = enrich::match_title(
                            &client,
                            &tmdb_key,
                            &entry.parsed.title,
                            entry.parsed.year,
                            false,
                        )
                        .await;
                        let success = matched.is_some();
                        let metadata = matched.unwrap_or_default();
                        (index, (entry, None, metadata), success)
                    }
                    parse::MediaKind::Episode => {
                        let show_key = parse::normalize_title(&entry.parsed.title);
                        let show = shows.get(&show_key).cloned();
                        let season = entry.parsed.season.unwrap_or(1);
                        let episode = entry.parsed.episode.unwrap_or(0);
                        let playable = match cached.get(&(show_key, season, episode)) {
                            Some(metadata) => metadata.clone(),
                            None => match &show {
                                Some(show) => {
                                    match prefetched_episode(
                                        &video_map,
                                        show,
                                        season,
                                        episode,
                                    ) {
                                        Some(metadata) => metadata,
                                        None => enrich::episode_metadata(
                                            &client,
                                            show,
                                            season,
                                            episode,
                                        )
                                        .await
                                        .unwrap_or_default(),
                                    }
                                }
                                None => enrich::MediaMetadata::default(),
                            },
                        };
                        let success = playable != enrich::MediaMetadata::default();
                        (index, (entry, show, playable), success)
                    }
                }
            }
        }
    })
    .await;

    // Short DB scope: no await while the connection is held.
    let conn = state.db.conn();
    library::upsert_zip_archive(&conn, &record)?;
    let mut rows = Vec::new();
    let mut episode_metadata = Vec::new();
    for (entry, show, playable) in enriched {
        if state.cloud.scan.cancelled() {
            break;
        }
        let season = entry.parsed.season.unwrap_or(1);
        let episode = entry.parsed.episode.unwrap_or(0);
        report.names.push(match entry.parsed.kind {
            parse::MediaKind::Episode => entry.parsed.title.clone(),
            parse::MediaKind::Movie => {
                if playable.title.trim().is_empty() {
                    entry.parsed.title.clone()
                } else {
                    playable.title.clone()
                }
            }
        });
        rows.push(archive_row(
            &conn,
            &file,
            root.as_deref(),
            &entry,
            show.as_ref(),
            &playable,
            &mut show_ids,
        )?);
        if entry.parsed.kind == parse::MediaKind::Episode
            && let Some(tmdb_id) = show.as_ref().and_then(|show| show.tmdb_id)
        {
            episode_metadata.push((tmdb_id, season, episode, playable));
        }
    }
    // Only a complete pass writes and stamps: a cancelled one would leave a
    // partial row set behind under a current stamp, losing entries forever.
    let complete = !state.cloud.scan.cancelled() && rows.len() == entry_count;
    let written = if complete {
        let written = library::index_archive_entries(&conn, &file.id, &rows)?;
        library::stamp_parse_version(&conn, &file.id)?;
        for (tmdb_id, season, episode, playable) in episode_metadata {
            let _ = library::save_episode_metadata(&conn, tmdb_id, season, episode, &playable);
        }
        let _ = library::clear_failure(&conn, &file.id);
        written
    } else {
        0
    };
    drop(conn);

    report.indexed += written as i64;
    let summary_text = format!(
        "Indexed {written} of {} video entries in {}.",
        record.video_entries, file.name
    );
    publish(app, &state.cloud.scan, report, &summary_text);

    Ok(archive::CloudArchiveReport {
        archive_file_id: file.id.clone(),
        filename: file.name.clone(),
        entries: record.total_entries,
        video_entries: record.video_entries,
        indexed: written as i64,
        skipped: record.skipped_entries,
        message: summary_text,
    })
}

// ---------------------------------------------------------------------------
// Change sync
// ---------------------------------------------------------------------------

/// Folder names from just below the tracked root down to the file's parent,
/// for parsers that read season/show context out of folder names. Walking
/// parents upward (Drive folders form a near-chain) with a per-scan cache.
async fn ancestor_names(
    state: &AppState,
    file: &drive::DriveFile,
    tracked: &HashSet<String>,
    cache: &mut std::collections::HashMap<String, (String, Vec<String>)>,
) -> Vec<String> {
    // First-parent chain as the fallback when no tracked ancestor is
    // reachable (the repair path passes row folders that may not be Drive
    // ancestors of the file at all).
    let mut fallback: Vec<String> = Vec::new();
    {
        let mut seen: HashSet<String> = HashSet::new();
        let mut current: Option<String> = file.parents.first().cloned();
        while let Some(id) = current {
            if tracked.contains(&id) || !seen.insert(id.clone()) {
                break;
            }
            let (name, parents) = match cache.get(&id) {
                Some(hit) => hit.clone(),
                None => match drive::file_meta(state, &id).await {
                    Ok(meta) => {
                        let hit = (meta.name.clone(), meta.parents.clone());
                        cache.insert(id.clone(), hit.clone());
                        hit
                    }
                    Err(_) => break,
                },
            };
            fallback.push(name);
            current = parents.first().cloned();
            if fallback.len() > MAX_DEPTH {
                break;
            }
        }
        fallback.reverse();
    }

    // Multi-parent files: search every parent chain for the tracked root
    // instead of trusting parents.first() to lead there.
    use std::collections::VecDeque;
    let mut queue: VecDeque<(String, Vec<String>)> = file
        .parents
        .iter()
        .cloned()
        .map(|id| (id, Vec::new()))
        .collect();
    let mut seen: HashSet<String> = HashSet::new();
    while let Some((id, mut upward)) = queue.pop_front() {
        if tracked.contains(&id) {
            upward.reverse();
            return upward;
        }
        if !seen.insert(id.clone()) || upward.len() > MAX_DEPTH {
            continue;
        }
        let (name, parents) = match cache.get(&id) {
            Some(hit) => hit.clone(),
            None => match drive::file_meta(state, &id).await {
                Ok(meta) => {
                    let hit = (meta.name.clone(), meta.parents.clone());
                    cache.insert(id.clone(), hit.clone());
                    hit
                }
                Err(_) => continue,
            },
        };
        upward.push(name);
        for parent in parents {
            queue.push_back((parent, upward.clone()));
        }
    }
    fallback
}

async fn under_tracked(
    state: &AppState,
    file: &drive::DriveFile,
    tracked: &HashSet<String>,
    cache: &mut HashMap<String, Option<String>>,
) -> Result<Option<String>, String> {
    let mut queue: Vec<(String, usize)> = file
        .parents
        .iter()
        .cloned()
        .map(|id| (id, 0))
        .collect();
    // Nodes this call crossed. They are cached only once the walk resolves,
    // with the final answer for every one of them; caching "no root" midway
    // (before ancestors are checked) silently dropped every later file that
    // shared a folder in the same poll.
    let mut visited: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let mut found: Option<String> = None;
    while let Some((id, depth)) = queue.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        if tracked.contains(&id) {
            found = Some(id);
            break;
        }
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(cached) = cache.get(&id) {
            if let Some(root) = cached {
                found = Some(root.clone());
                break;
            }
            continue;
        }
        visited.push(id.clone());
        if let Ok(parent) = drive::file_meta(state, &id).await {
            // The whole-drive folder is tracked as "root"; a folder chain
            // that ends with no parents lives directly under My Drive.
            if parent.parents.is_empty() && tracked.contains("root") {
                found = Some("root".to_string());
                break;
            }
            for next in &parent.parents {
                queue.push((next.clone(), depth + 1));
            }
        }
    }
    for id in visited {
        cache.insert(id, found.clone());
    }
    Ok(found)
}

async fn sync_changes(
    app: &AppHandle,
    state: &AppState,
    folders: &[library::CloudFolder],
    force_repair: bool,
) -> Result<CloudScanReport, String> {
    let mut report = CloudScanReport::default();
    if folders.is_empty() {
        report.message = "No Drive folders are tracked yet.".into();
        publish_done(app, &state.cloud.scan, &report);
        return Ok(report);
    }

    let token = {
        let conn = state.db.conn();
        library::kv_get(&conn, CHANGES_TOKEN_KEY)?
    };
    let Some(token) = token else {
        let token = drive::start_page_token(state).await?;
        {
            let conn = state.db.conn();
            library::kv_set(&conn, CHANGES_TOKEN_KEY, &token)?;
        }
        report.message = "Watching Drive changes from now on.".into();
        publish_done(app, &state.cloud.scan, &report);
        return Ok(report);
    };

    let tracked: HashSet<String> = folders
        .iter()
        .map(|folder| folder.folder_id.clone())
        .collect();
    match drive::changes(state, &token).await {
        Ok((changes, new_token)) => {
            // Say so immediately, with names, before the per-file folder
            // resolution below spends seconds on Drive metadata calls.
            if state.cloud.scan.is_background() {
                let detected: Vec<(String, bool)> = changes
                    .iter()
                    .filter_map(|change| {
                        let file = change.file.as_ref()?;
                        if change.removed || file.trashed || file.is_folder() {
                            return None;
                        }
                        match classify(file) {
                            FileKind::Archive => Some((file.name.clone(), true)),
                            FileKind::Video => Some((file.name.clone(), false)),
                            FileKind::Other => None,
                        }
                    })
                    .collect();
                if !detected.is_empty() && !state.cloud.scan.cancelled() {
                    notify_detected(app, &detected);
                }
            }
            let mut cache = HashMap::new();
            let mut names_cache: std::collections::HashMap<String, (String, Vec<String>)> =
                std::collections::HashMap::new();
            let mut candidates = Vec::new();
            let mut pending_archives: Vec<(drive::DriveFile, String)> = Vec::new();
            let mut deleted_any = false;
            for change in changes {
                if state.cloud.scan.cancelled() {
                    break;
                }
                if change.removed || change.file.as_ref().is_some_and(|file| file.trashed) {
                    let conn = state.db.conn();
                    let removed = library::delete_by_cloud_file(&conn, &change.file_id)?;
                    let _ = library::clear_failure(&conn, &change.file_id);
                    if removed > 0 {
                        report.skipped += 1;
                        deleted_any = true;
                    }
                    continue;
                }
                let Some(file) = change.file else {
                    continue;
                };
                if file.is_folder() {
                    continue;
                }
                let kind = classify(&file);
                if kind == FileKind::Other {
                    continue;
                }
                let known = {
                    let conn = state.db.conn();
                    library::folder_of_cloud_file(&conn, &file.id)?
                };
                // A stored root that is no longer tracked must not keep the
                // file indexing on every poll; re-derive it or skip.
                let root = match known {
                    Some(root) if tracked.contains(&root) => Some(root),
                    _ => under_tracked(state, &file, &tracked, &mut cache).await?,
                };
                let Some(root) = root else {
                    continue;
                };
                report.scanned += 1;
                if kind == FileKind::Archive {
                    let already_current = {
                        let conn = state.db.conn();
                        library::archive_indexed_current(&conn, &file.id, file.size)
                            .unwrap_or(false)
                    };
                    if already_current {
                        report.skipped += 1;
                    } else if archive::is_archive_file(&file) {
                        pending_archives.push((file, root));
                    } else {
                        let conn = state.db.conn();
                        library::record_failure(&conn, &file.id, &file.name, ARCHIVE_REASON)?;
                        report.skipped += 1;
                    }
                    continue;
                }
                let folders = ancestor_names(state, &file, &tracked, &mut names_cache).await;
                candidates.push(Candidate { file, folders, root });
            }
            if deleted_any {
                emit_library(app);
            }
            for (file, root) in pending_archives {
                if state.cloud.scan.cancelled() {
                    break;
                }
                if let Err(error) =
                    index_archive(app, state, &file, Some(root), &mut report).await
                {
                    report.failed += 1;
                    let conn = state.db.conn();
                    let _ = library::record_failure(&conn, &file.id, &file.name, &error);
                }
            }
            index_candidates(app, state, candidates, &mut report, force_repair).await?;
            repair_pass(app, state, &mut report, force_repair).await?;
            // A cancelled batch must not consume its changes token: the same
            // batch is re-fetched next poll and every write is idempotent.
            if let Some(token) = new_token
                && !state.cloud.scan.cancelled()
            {
                let conn = state.db.conn();
                library::kv_set(&conn, CHANGES_TOKEN_KEY, &token)?;
            }
            report.message = summary(&report);
            publish_done(app, &state.cloud.scan, &report);
            Ok(report)
        }
        Err(error) if error == drive::CHANGES_TOKEN_EXPIRED => {
            {
                let conn = state.db.conn();
                library::kv_delete(&conn, CHANGES_TOKEN_KEY)?;
            }
            report.message = "Drive changes expired; rescanning every folder.".into();
            publish(app, &state.cloud.scan, &report, &report.message);
            for folder in folders {
                if state.cloud.scan.cancelled() {
                    break;
                }
                let one = scan_folder(app, state, folder, force_repair).await?;
                report.scanned += one.scanned;
                report.indexed += one.indexed;
                report.skipped += one.skipped;
                report.failed += one.failed;
            }
            report.message = summary(&report);
            publish_done(app, &state.cloud.scan, &report);
            Ok(report)
        }
        Err(error) => Err(error),
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_scan_folder(
    id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CloudScanReport, String> {
    let reports = run_scan(&app, &state, ScanScope::Folder(id), false).await?;
    reports
        .into_iter()
        .next()
        .ok_or_else(|| "That Cloud folder is not tracked.".to_string())
}

#[tauri::command]
pub async fn cloud_scan_all(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<CloudScanReport>, String> {
    run_scan(&app, &state, ScanScope::All, false).await
}

#[tauri::command]
pub async fn cloud_check_changes(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CloudScanReport, String> {
    let reports = run_scan(&app, &state, ScanScope::Changes, false).await?;
    Ok(reports.into_iter().next().unwrap_or_default())
}

/// SlasshyVault parity: poll Drive for changes every 5 seconds (fixed, not
/// configurable) for the app's whole lifetime, so new files appear without
/// anyone pressing Scan. The first poll stamps the changes token; later
/// polls index deltas and the repair pass.
pub(crate) async fn background_poll(app: AppHandle) {
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let mut last_error: Option<String> = None;
    let mut failures: u64 = 0;
    loop {
        let state = app.state::<AppState>();
        let interval: u64 = 5;
        let tracked = {
            let conn = state.db.conn();
            library::list_folders(&conn).map(|folders| !folders.is_empty()).unwrap_or(false)
        };
        let connected = drive::load_token(&state).map(|token| token.is_some()).unwrap_or(false);
        if tracked && connected {
            match run_scan(&app, &state, ScanScope::Changes, true).await {
                Ok(reports) => {
                    last_error = None;
                    failures = 0;
                    let indexed: i64 = reports.iter().map(|report| report.indexed).sum();
                    let failed: i64 = reports.iter().map(|report| report.failed).sum();
                    if indexed > 0 {
                        eprintln!("[cloud bg] indexed {indexed} new items");
                    }
                    if indexed > 0 || failed > 0 {
                        let names: Vec<String> =
                            reports.iter().flat_map(|report| report.names.iter().cloned()).collect();
                        let (kind, title, body) = if indexed > 0 {
                            (
                                "scan",
                                "New media indexed",
                                indexed_body(indexed, &names),
                            )
                        } else {
                            (
                                "scan_failed",
                                "Some files couldn't be indexed",
                                format!("{failed} Drive items failed to index"),
                            )
                        };
                        {
                            let conn = state.db.conn();
                            let _ = library::add_notification(&conn, kind, title, &body);
                        }
                        use tauri_plugin_notification::NotificationExt;
                        let _ = app.notification().builder().title(title).body(&body).show();
                    }
                }
                Err(error) => {
                    if error != SCAN_LOCKED {
                        failures = failures.saturating_add(1).min(6);
                        if last_error.as_deref() != Some(error.as_str()) {
                            eprintln!("[cloud bg] poll error: {error}");
                        }
                    }
                    last_error = Some(error);
                }
            }
        }
        // Back off while Drive keeps failing instead of hammering quota.
        let backoff = if failures == 0 {
            interval
        } else {
            (interval << failures).min(300)
        };
        tokio::time::sleep(std::time::Duration::from_secs(backoff)).await;
    }
}

#[tauri::command]
pub async fn cloud_scan_status(
    state: State<'_, AppState>,
) -> Result<CloudScanStatus, String> {
    Ok(state.cloud.scan.status())
}

#[tauri::command]
pub async fn cloud_cancel_scan(state: State<'_, AppState>) -> Result<(), String> {
    state.cloud.scan.cancel();
    Ok(())
}

fn validate_delete_target(
    expected_id: &str,
    meta: &drive::DriveFile,
    was_archive: bool,
    archive_filename: Option<&str>,
) -> Result<(), String> {
    if meta.id != expected_id {
        return Err("That Drive file changed; reload before deleting.".into());
    }
    if meta.is_folder() {
        return Err("That Drive item is a folder; refusing to delete it from Drive.".into());
    }
    if meta.trashed {
        return Err(
            "That Drive file is already in trash; refusing to delete it permanently.".into(),
        );
    }
    if let Some(filename) = archive_filename
        && meta.name != filename
    {
        return Err("The file changed in Drive; reload before deleting.".into());
    }
    let expected = if was_archive {
        FileKind::Archive
    } else {
        FileKind::Video
    };
    if classify(meta) != expected {
        return Err(if was_archive {
            "That Drive file is no longer an archive; refusing to delete it.".into()
        } else {
            "That Drive file is no longer a video; refusing to delete it.".into()
        });
    }
    Ok(())
}

/// Permanently deletes the one Drive file behind a Cloud media row, then
/// removes its local rows. For an archive entry the whole archive file (and
/// every entry row) goes, which the frontend warns about beforehand.
#[tauri::command]
pub async fn cloud_delete_from_drive(
    media_id: i64,
    confirmed: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CloudDeleteReport, String> {
    if !confirmed {
        return Err("Operation cancelled by user".into());
    }
    let (cloud_file_id, was_archive, archive_filename) = {
        let conn = state.db.conn();
        let target = library::drive_delete_target(&conn, media_id)?
            .ok_or_else(|| "That Cloud item no longer exists.".to_string())?;
        let was_archive = target.was_archive();
        let cloud_file_id = target
            .cloud_file_id
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| "That Cloud item has no Drive file to delete.".to_string())?;
        if !drive::valid_drive_id(&cloud_file_id) {
            return Err("That is not a Google Drive file id.".into());
        }
        let archive_id = target
            .parent_zip_id
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| cloud_file_id.clone());
        let archive_filename =
            library::zip_archive(&conn, &archive_id)?.map(|record| record.filename);
        (cloud_file_id, was_archive, archive_filename)
    };

    let meta = drive::file_meta(&state, &cloud_file_id).await?;
    validate_delete_target(
        &cloud_file_id,
        &meta,
        was_archive,
        archive_filename.as_deref(),
    )?;
    let drive_file_name = meta.name.clone();

    let mut already_gone = false;
    match drive::delete_file(&state, &cloud_file_id).await {
        Ok(()) => {}
        Err(error) if drive::is_not_found_error(&error) => already_gone = true,
        Err(error) => {
            eprintln!("[cloud delete] Drive delete failed for {cloud_file_id}: {error}");
            return Err(error);
        }
    }

    let removed_rows = {
        let conn = state.db.conn();
        let removed = library::delete_by_cloud_file(&conn, &cloud_file_id)?;
        let _ = library::clear_failure(&conn, &cloud_file_id);
        let _ = library::delete_empty_shows(&conn);
        removed as i64
    };
    emit_library(&app);

    Ok(CloudDeleteReport {
        drive_file_id: cloud_file_id,
        drive_file_name,
        was_archive,
        removed_rows,
        already_gone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, mime: &str) -> drive::DriveFile {
        drive::DriveFile {
            id: "f1".into(),
            name: name.into(),
            mime_type: mime.into(),
            ..drive::DriveFile::default()
        }
    }

    #[test]
    fn files_classify_by_extension_and_mime() {
        assert_eq!(classify(&file("Movie.mkv", "")), FileKind::Video);
        assert_eq!(classify(&file("Movie.MP4", "")), FileKind::Video);
        assert_eq!(classify(&file("clip", "video/mp4")), FileKind::Video);
        assert_eq!(classify(&file("Show.zip", "")), FileKind::Archive);
        assert_eq!(classify(&file("backup", "application/zip")), FileKind::Archive);
        assert_eq!(classify(&file("poster.jpg", "image/jpeg")), FileKind::Other);
        assert_eq!(classify(&file("notes.txt", "text/plain")), FileKind::Other);
        // A video extension wins over nothing, but an archive extension wins
        // even when Drive calls it something generic.
        assert_eq!(classify(&file("archive.7z", "application/octet-stream")), FileKind::Archive);
    }

    #[test]
    fn the_scan_lock_is_one_at_a_time() {
        let scan = ScanState::new();
        assert_eq!(scan.status().message, "Idle");
        let first = scan.begin("first", true).unwrap();
        assert!(scan.is_background());
        assert!(scan.begin("second", false).is_err());
        scan.cancel();
        assert!(scan.cancelled());
        drop(first);
        assert!(!scan.cancelled(), "a finished scan clears its cancel flag");
        assert!(!scan.status().running);
        assert!(!scan.is_background());
        let again = scan.begin("again", false).unwrap();
        drop(again);
    }

    #[test]
    fn indexed_body_names_what_landed() {
        assert_eq!(
            indexed_body(1, &["Devils Hour.zip".into()]),
            "Indexed Devils Hour.zip from Google Drive"
        );
        // Repeated episode rows collapse to the show name.
        assert_eq!(
            indexed_body(8, &["The Devil's Hour".into(), "the devil's hour".into()]),
            "Indexed The Devil's Hour from Google Drive"
        );
        assert_eq!(
            indexed_body(5, &[]),
            "Indexed 5 new items from Google Drive"
        );
        let many: Vec<String> = (1..=6).map(|i| format!("Title {i}")).collect();
        assert_eq!(
            indexed_body(6, &many),
            "Indexed Title 1, Title 2, Title 3, and 3 more from Google Drive"
        );
    }

    #[test]
    fn reports_summarize_their_counters() {
        let report = CloudScanReport {
            scanned: 10,
            indexed: 6,
            skipped: 3,
            failed: 1,
            ..CloudScanReport::default()
        };
        assert_eq!(
            summary(&report),
            "Scanned 10 files: 6 indexed, 3 skipped, 1 failed."
        );
    }

    fn delete_meta(name: &str, mime: &str, trashed: bool) -> drive::DriveFile {
        drive::DriveFile {
            id: "f1".into(),
            name: name.into(),
            mime_type: mime.into(),
            trashed,
            ..drive::DriveFile::default()
        }
    }

    #[test]
    fn delete_validation_accepts_matching_video_and_archive() {
        let video = delete_meta("Movie.mkv", "video/x-matroska", false);
        assert!(validate_delete_target("f1", &video, false, None).is_ok());

        let archive = delete_meta("Show.zip", "application/zip", false);
        assert!(validate_delete_target("f1", &archive, true, Some("Show.zip")).is_ok());
        // No stored archive record means no name to compare against.
        assert!(validate_delete_target("f1", &archive, true, None).is_ok());
    }

    #[test]
    fn delete_validation_refuses_trashed_folders_and_changed_files() {
        let trashed = delete_meta("Movie.mkv", "video/x-matroska", true);
        let error = validate_delete_target("f1", &trashed, false, None).unwrap_err();
        assert!(error.contains("already in trash"), "{error}");

        let folder = delete_meta("Season 1", drive::FOLDER_MIME, false);
        assert!(validate_delete_target("f1", &folder, false, None).is_err());

        let renamed = delete_meta("Other.zip", "application/zip", false);
        let error =
            validate_delete_target("f1", &renamed, true, Some("Show.zip")).unwrap_err();
        assert!(
            error.contains("file changed in Drive; reload before deleting"),
            "{error}"
        );

        let other = delete_meta("Movie.mkv", "video/x-matroska", false);
        assert!(validate_delete_target("different-id", &other, false, None).is_err());
    }

    #[test]
    fn delete_validation_refuses_kind_mismatches() {
        let archive = delete_meta("Show.zip", "application/zip", false);
        assert!(validate_delete_target("f1", &archive, false, None).is_err());

        let video = delete_meta("Movie.mkv", "video/x-matroska", false);
        assert!(validate_delete_target("f1", &video, true, None).is_err());

        let other = delete_meta("notes.txt", "text/plain", false);
        assert!(validate_delete_target("f1", &other, false, None).is_err());
    }

    #[test]
    fn archive_children_are_detected_from_any_archive_field() {
        let plain = library::DriveDeleteTarget {
            cloud_file_id: Some("f1".into()),
            parent_zip_id: None,
            zip_entry_path: None,
            archive_format: None,
        };
        assert!(!plain.was_archive());

        let by_parent = library::DriveDeleteTarget {
            parent_zip_id: Some("f1".into()),
            ..library::DriveDeleteTarget {
                cloud_file_id: Some("f1".into()),
                parent_zip_id: None,
                zip_entry_path: None,
                archive_format: None,
            }
        };
        assert!(by_parent.was_archive());

        let by_entry = library::DriveDeleteTarget {
            cloud_file_id: Some("f1".into()),
            parent_zip_id: None,
            zip_entry_path: Some("Show/E01.mkv".into()),
            archive_format: None,
        };
        assert!(by_entry.was_archive());

        let by_format = library::DriveDeleteTarget {
            cloud_file_id: Some("f1".into()),
            parent_zip_id: None,
            zip_entry_path: None,
            archive_format: Some("zip".into()),
        };
        assert!(by_format.was_archive());
    }

    #[test]
    fn delete_report_serializes_as_camel_case() {
        let report = CloudDeleteReport {
            drive_file_id: "f1".into(),
            drive_file_name: "Movie.mkv".into(),
            was_archive: false,
            removed_rows: 1,
            already_gone: true,
        };
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["driveFileId"], "f1");
        assert_eq!(value["driveFileName"], "Movie.mkv");
        assert_eq!(value["wasArchive"], false);
        assert_eq!(value["removedRows"], 1);
        assert_eq!(value["alreadyGone"], true);
    }
}
