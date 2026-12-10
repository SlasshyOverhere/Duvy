//! Content-addressed cache for extracted archive entries.
//!
//! A deflated entry has to be materialized before libmpv can play it, so the
//! extraction lands here: a file keyed by the archive, entry path, CRC and size,
//! with a small JSON sidecar holding its last-access time. The cache is bounded
//! by the Cloud settings (directory, max GB, expiry days) and evicts least
//! recently used entries, never one that is being prepared or played.

use super::settings::CloudSettings;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const GIB: u64 = 1024 * 1024 * 1024;
const META_SUFFIX: &str = ".meta.json";
const PART_SUFFIX: &str = ".part";
const DOWNLOAD_SUFFIX: &str = ".download";

/// What `cloud_cache_info` returns and the settings commands echo back.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudCacheInfo {
    pub directory: String,
    pub bytes: u64,
    pub entries: u64,
    pub max_bytes: u64,
}

/// The cache policy, read from Cloud settings at call time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CacheConfig {
    pub(crate) directory: PathBuf,
    pub(crate) max_bytes: u64,
    pub(crate) expiry_seconds: u64,
}

impl CacheConfig {
    pub(crate) fn from_settings(settings: &CloudSettings) -> Self {
        let directory = match settings.archive_cache_dir.trim() {
            "" => default_directory(),
            configured => PathBuf::from(configured),
        };
        Self {
            directory,
            max_bytes: settings.archive_cache_max_gb.clamp(1, 1024) as u64 * GIB,
            expiry_seconds: settings.archive_cache_expiry_days.clamp(1, 3650) as u64 * 86_400,
        }
    }
}

/// A per-user cache directory without pulling in a platform crate.
fn default_directory() -> PathBuf {
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(base).join("Duvy").join("cloud-cache");
    }
    if let Some(base) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(base).join("duvy").join("cloud-cache");
    }
    if let Some(base) = std::env::var_os("HOME") {
        return PathBuf::from(base)
            .join(".cache")
            .join("duvy")
            .join("cloud-cache");
    }
    std::env::temp_dir().join("duvy-cloud-cache")
}

/// The content address of one extracted entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CacheKey {
    hash: String,
    extension: String,
}

impl CacheKey {
    pub(crate) fn new(
        archive_id: &str,
        entry_path: &str,
        crc32: u32,
        uncompressed_size: u64,
        extension: &str,
    ) -> Self {
        let mut hasher = Sha256::new();
        // NUL separators keep the fields unambiguous.
        hasher.update(archive_id.as_bytes());
        hasher.update([0]);
        hasher.update(entry_path.as_bytes());
        hasher.update([0]);
        hasher.update(crc32.to_le_bytes());
        hasher.update(uncompressed_size.to_le_bytes());
        let hash = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self {
            hash,
            extension: sanitize_extension(extension),
        }
    }

    fn file_name(&self) -> String {
        format!("{}.{}", self.hash, self.extension)
    }
}

fn sanitize_extension(extension: &str) -> String {
    let cleaned: String = extension
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(10)
        .collect::<String>()
        .to_ascii_lowercase();
    if cleaned.is_empty() {
        "bin".into()
    } else {
        cleaned
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
struct CacheMeta {
    created_at: i64,
    last_accessed_at: i64,
    size_bytes: u64,
}

#[derive(Clone, Debug)]
struct CachePaths {
    media: PathBuf,
    meta: PathBuf,
    part: PathBuf,
    download: PathBuf,
}

impl CachePaths {
    fn for_key(config: &CacheConfig, key: &CacheKey) -> Self {
        let media = config.directory.join(key.file_name());
        Self {
            meta: with_suffix(&media, META_SUFFIX),
            part: with_suffix(&media, PART_SUFFIX),
            download: with_suffix(&media, DOWNLOAD_SUFFIX),
            media,
        }
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

#[derive(Clone, Debug)]
struct CacheEntry {
    media: PathBuf,
    meta: PathBuf,
    size: u64,
    last_accessed: i64,
}

/// The cache's shared state: what is in use, what to cancel, and who may run
/// the eviction policy.
#[derive(Clone, Default)]
pub(crate) struct ArchiveCache {
    /// Refcounted pins: two holders of one file must not unpin each other.
    active: Arc<Mutex<std::collections::HashMap<PathBuf, usize>>>,
    /// One in-flight prepare per cache key: a second begin removes the
    /// first's temp files and corrupts its extraction.
    key_locks: Arc<Mutex<std::collections::HashMap<String, Arc<tokio::sync::Semaphore>>>>,
    /// Bumped to cancel the prepare in flight.
    cancel: Arc<AtomicU64>,
    policy: Arc<Mutex<()>>,
}

fn bump_pin(active: &mut std::collections::HashMap<PathBuf, usize>, path: &Path, up: bool) {
    let count = active.entry(path.to_path_buf()).or_insert(0);
    if up {
        *count += 1;
    } else if *count <= 1 {
        active.remove(path);
    } else {
        *count -= 1;
    }
}

impl ArchiveCache {
    /// A cached entry, touched so the LRU sees the use.
    pub(crate) fn inspect(&self, config: &CacheConfig, key: &CacheKey) -> Option<PathBuf> {
        let paths = CachePaths::for_key(config, key);
        let metadata = std::fs::metadata(&paths.media).ok()?;
        if !metadata.is_file() {
            return None;
        }
        touch(&paths.meta, metadata.len());
        Some(paths.media)
    }

    /// Reserves the temp and final paths for one extraction. The returned guard
    /// removes a partial file on failure and pins the final file on success.
    pub(crate) async fn begin(
        &self,
        config: &CacheConfig,
        key: &CacheKey,
    ) -> Result<Prepare, String> {
        std::fs::create_dir_all(&config.directory).map_err(|error| {
            format!(
                "The Cloud cache directory could not be created ({}): {error}",
                config.directory.display()
            )
        })?;
        // Serialize prepares for the same entry: the second begin must not
        // delete the first one's temp files mid-download.
        // Capture the generation before queueing for the lock: a prepare
        // queued behind another must still notice a cancel that lands
        // while it waits, instead of downloading under a fresh generation.
        let generation = self.cancel.load(Ordering::SeqCst);
        let lock = {
            let mut locks = super::lock(&self.key_locks);
            locks
                .entry(key.file_name())
                .or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(1)))
                .clone()
        };
        let commit = lock
            .acquire_owned()
            .await
            .map_err(|_| "The cache prepare lock is closed.".to_string())?;
        if self.cancel.load(Ordering::SeqCst) != generation {
            return Err("The cache prepare was cancelled.".into());
        }
        let paths = CachePaths::for_key(config, key);
        // A leftover temp file from a crash is not in use.
        let _ = std::fs::remove_file(&paths.part);
        let _ = std::fs::remove_file(&paths.download);
        {
            let mut active = super::lock(&self.active);
            bump_pin(&mut active, &paths.part, true);
            bump_pin(&mut active, &paths.media, true);
        }
        Ok(Prepare {
            paths,
            active: Arc::clone(&self.active),
            cancel: Arc::clone(&self.cancel),
            generation,
            finished: false,
            _commit: Some(commit),
        })
    }

    /// Keeps an already-cached path from being evicted while it plays.
    pub(crate) fn pin(&self, path: &Path) {
        bump_pin(&mut super::lock(&self.active), path, true);
    }

    /// Releases one pin taken with pin() (validation-failure paths).
    pub(crate) fn unpin(&self, path: &Path) {
        bump_pin(&mut super::lock(&self.active), path, false);
    }

    /// Releases every pin: called when playback stops.
    pub(crate) fn release_all(&self) {
        super::lock(&self.active).clear();
    }

    pub(crate) fn cancel(&self) {
        self.cancel.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn info(&self, config: &CacheConfig) -> Result<CloudCacheInfo, String> {
        let entries = collect(config)?;
        Ok(CloudCacheInfo {
            directory: config.directory.to_string_lossy().to_string(),
            bytes: entries.iter().map(|entry| entry.size).sum(),
            entries: entries.len() as u64,
            max_bytes: config.max_bytes,
        })
    }

    /// Applies expiry and the size cap, evicting least recently used entries.
    pub(crate) fn enforce(&self, config: &CacheConfig) -> Result<(), String> {
        let _guard = super::lock(&self.policy);
        let now = now_unix();
        for entry in collect(config)? {
            if self.is_active(&entry.media) {
                continue;
            }
            if config.expiry_seconds > 0
                && now.saturating_sub(entry.last_accessed) >= config.expiry_seconds as i64
            {
                remove_entry(&entry);
            }
        }

        let mut entries = collect(config)?;
        let mut total: u64 = entries.iter().map(|entry| entry.size).sum();
        if total <= config.max_bytes {
            return Ok(());
        }
        entries.sort_by_key(|entry| entry.last_accessed);
        for entry in entries {
            if total <= config.max_bytes {
                break;
            }
            if self.is_active(&entry.media) {
                continue;
            }
            if remove_entry(&entry) {
                total = total.saturating_sub(entry.size);
            }
        }
        Ok(())
    }

    /// Deletes every entry that is not in use, then returns the new total.
    pub(crate) fn clear(&self, config: &CacheConfig) -> Result<CloudCacheInfo, String> {
        let _guard = super::lock(&self.policy);
        for entry in collect(config)? {
            if !self.is_active(&entry.media) {
                remove_entry(&entry);
            }
        }
        self.clean_orphans(config);
        self.info(config)
    }

    /// Removes stale temp files and metadata with no media file, then enforces
    /// the policy.
    pub(crate) fn cleanup(&self, config: &CacheConfig) -> Result<CloudCacheInfo, String> {
        {
            let _guard = super::lock(&self.policy);
            self.clean_orphans(config);
        }
        self.enforce(config)?;
        self.info(config)
    }

    fn is_active(&self, path: &Path) -> bool {
        super::lock(&self.active).contains_key(path)
    }

    fn clean_orphans(&self, config: &CacheConfig) {
        let directory = &config.directory;
        if !directory.exists() {
            return;
        }
        let Ok(items) = std::fs::read_dir(directory) else {
            return;
        };
        let active = super::lock(&self.active).clone();
        for item in items.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            let is_temp = name
                .strip_suffix(PART_SUFFIX)
                .or_else(|| name.strip_suffix(DOWNLOAD_SUFFIX))
                .is_some_and(is_cache_media_name);
            if is_temp {
                if !active.contains_key(&path) {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
            if name
                .strip_suffix(META_SUFFIX)
                .is_some_and(is_cache_media_name)
            {
                let media = name
                    .strip_suffix(META_SUFFIX)
                    .map(|stem| directory.join(stem))
                    .unwrap_or_default();
                if !media.exists() {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

/// The guard around one extraction: `.part` in, atomic rename out.
pub(crate) struct Prepare {
    paths: CachePaths,
    active: Arc<Mutex<std::collections::HashMap<PathBuf, usize>>>,
    cancel: Arc<AtomicU64>,
    generation: u64,
    finished: bool,
    /// Held for the whole prepare: one extraction per cache key at a time.
    _commit: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl Prepare {
    pub(crate) fn part_path(&self) -> &Path {
        &self.paths.part
    }

    pub(crate) fn download_path(&self) -> &Path {
        &self.paths.download
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst) != self.generation
    }

    /// Writes the sidecar and renames the verified temp file into place.
    pub(crate) fn finalize(mut self, size: u64) -> Result<PathBuf, String> {
        let now = now_unix();
        let meta = CacheMeta {
            created_at: now,
            last_accessed_at: now,
            size_bytes: size,
        };
        write_meta(&self.paths.meta, &meta)?;
        // Windows rename will not replace an existing destination.
        let _ = std::fs::remove_file(&self.paths.media);
        std::fs::rename(&self.paths.part, &self.paths.media).map_err(|error| {
            format!(
                "The extracted entry could not be moved into the cache: {error}"
            )
        })?;
        self.finished = true;
        Ok(self.paths.media.clone())
    }
}

impl Drop for Prepare {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.paths.download);
        {
            let mut active = super::lock(&self.active);
            bump_pin(&mut active, &self.paths.part, false);
            if !self.finished {
                bump_pin(&mut active, &self.paths.media, false);
            }
        }
        if !self.finished {
            let _ = std::fs::remove_file(&self.paths.part);
        }
    }
}

/// Cache media files are named by their SHA-256 key. Anything else in a
/// user-chosen cache directory is the user's own file and is never touched.
fn is_cache_media_name(name: &str) -> bool {
    // Full shape only: a 64-char lower-hex hash, optionally followed by one
    // short alphanumeric extension. Sidecars, temp files and lookalike user
    // files (extra dots, long suffixes) never count as cache entries.
    let hash_ok = |stem: &str| {
        stem.len() == 64
            && stem
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    };
    match name.split_once('.') {
        None => hash_ok(name),
        Some((stem, extension)) => {
            hash_ok(stem)
                && !extension.is_empty()
                && extension.len() <= 10
                && extension.bytes().all(|b| b.is_ascii_alphanumeric())
        }
    }
}

fn collect(config: &CacheConfig) -> Result<Vec<CacheEntry>, String> {
    let directory = &config.directory;
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let items = std::fs::read_dir(directory).map_err(|error| {
        format!(
            "The Cloud cache directory could not be read ({}): {error}",
            directory.display()
        )
    })?;
    for item in items.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        if name.ends_with(META_SUFFIX)
            || name.ends_with(PART_SUFFIX)
            || name.ends_with(DOWNLOAD_SUFFIX)
            || !is_cache_media_name(&name)
        {
            continue;
        }
        let Ok(metadata) = item.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let meta_path = with_suffix(&path, META_SUFFIX);
        let meta = read_meta(&meta_path);
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|age| age.as_secs() as i64)
            .unwrap_or(0);
        entries.push(CacheEntry {
            media: path,
            meta: meta_path,
            size: metadata.len(),
            last_accessed: meta.map(|meta| meta.last_accessed_at).unwrap_or(modified),
        });
    }
    Ok(entries)
}

fn read_meta(path: &Path) -> Option<CacheMeta> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_meta(path: &Path, meta: &CacheMeta) -> Result<(), String> {
    let json = serde_json::to_vec(meta).map_err(|error| error.to_string())?;
    // Temp-then-rename: a concurrent reader never sees a partial sidecar.
    let tmp = with_suffix(path, ".tmp");
    std::fs::write(&tmp, json)
        .map_err(|error| format!("The Cloud cache metadata could not be written: {error}"))?;
    let _ = std::fs::remove_file(path);
    std::fs::rename(&tmp, path)
        .map_err(|error| format!("The Cloud cache metadata could not be written: {error}"))
}

fn touch(meta_path: &Path, size: u64) {
    let now = now_unix();
    let mut meta = read_meta(meta_path).unwrap_or(CacheMeta {
        created_at: now,
        last_accessed_at: now,
        size_bytes: size,
    });
    meta.last_accessed_at = now;
    meta.size_bytes = size;
    let _ = write_meta(meta_path, &meta);
}

/// Deletes one entry. A locked file is logged and skipped, never fatal: on
/// Windows a playing file simply stays until it is released.
fn remove_entry(entry: &CacheEntry) -> bool {
    let mut removed = true;
    if entry.media.exists()
        && let Err(error) = std::fs::remove_file(&entry.media)
    {
        eprintln!(
            "[cloud cache] could not delete {}: {error}",
            entry.media.display()
        );
        removed = false;
    }
    if entry.meta.exists() {
        let _ = std::fs::remove_file(&entry.meta);
    }
    removed
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|age| age.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "duvy-cloud-cache-test-{}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn config(&self, max_bytes: u64, expiry_seconds: u64) -> CacheConfig {
            CacheConfig {
                directory: self.path.clone(),
                max_bytes,
                expiry_seconds,
            }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn begin(cache: &ArchiveCache, config: &CacheConfig, key: &CacheKey) -> Prepare {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(cache.begin(config, key))
            .unwrap()
    }

    fn key(path: &str) -> CacheKey {
        CacheKey::new("archive-1", path, 0x1234_5678, 100, "mkv")
    }

    /// Writes a complete cache entry, as a finished prepare would.
    fn seed(config: &CacheConfig, key: &CacheKey, size: usize, accessed: i64) -> PathBuf {
        std::fs::create_dir_all(&config.directory).unwrap();
        let paths = CachePaths::for_key(config, key);
        std::fs::write(&paths.media, vec![7u8; size]).unwrap();
        write_meta(
            &paths.meta,
            &CacheMeta {
                created_at: accessed,
                last_accessed_at: accessed,
                size_bytes: size as u64,
            },
        )
        .unwrap();
        paths.media
    }

    #[test]
    fn the_key_is_stable_and_content_addressed() {
        let first = key("Show/S01E01.mkv");
        let second = key("Show/S01E01.mkv");
        assert_eq!(first, second);
        assert_eq!(first.file_name(), second.file_name());
        assert!(first.file_name().ends_with(".mkv"));

        // Any field changing gives a different address.
        let other_crc = CacheKey::new("archive-1", "Show/S01E01.mkv", 1, 100, "mkv");
        let other_path = CacheKey::new("archive-1", "Show/S01E02.mkv", 0x1234_5678, 100, "mkv");
        let other_archive = CacheKey::new("archive-2", "Show/S01E01.mkv", 0x1234_5678, 100, "mkv");
        assert_ne!(first, other_crc);
        assert_ne!(first, other_path);
        assert_ne!(first, other_archive);
    }

    #[test]
    fn the_extension_is_sanitized() {
        assert_eq!(
            CacheKey::new("a", "b", 0, 0, "MkV").file_name().rsplit('.').next(),
            Some("mkv")
        );
        assert!(CacheKey::new("a", "b", 0, 0, "../evil").file_name().ends_with(".evil"));
        assert!(CacheKey::new("a", "b", 0, 0, "").file_name().ends_with(".bin"));
    }

    #[test]
    fn a_finished_prepare_renames_the_part_file_and_pins_it() {
        let temp = TempDir::new();
        let config = temp.config(GIB, 86_400);
        let cache = ArchiveCache::default();
        let key = key("Show/S01E01.mkv");

        let prepare = begin(&cache, &config, &key);
        std::fs::write(prepare.part_path(), b"extracted").unwrap();
        let path = prepare.finalize(9).unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"extracted");
        assert!(!with_suffix(&path, PART_SUFFIX).exists());
        assert!(read_meta(&with_suffix(&path, META_SUFFIX)).is_some());
        assert_eq!(cache.inspect(&config, &key), Some(path.clone()));
        // Finalized entries stay pinned for playback.
        assert!(cache.is_active(&path));
        cache.release_all();
        assert!(!cache.is_active(&path));
    }

    #[test]
    fn a_failed_prepare_leaves_no_part_file() {
        let temp = TempDir::new();
        let config = temp.config(GIB, 86_400);
        let cache = ArchiveCache::default();
        let key = key("Show/S01E01.mkv");

        let prepare = begin(&cache, &config, &key);
        std::fs::write(prepare.part_path(), b"half").unwrap();
        std::fs::write(prepare.download_path(), b"compressed").unwrap();
        let part = prepare.part_path().to_path_buf();
        let download = prepare.download_path().to_path_buf();
        drop(prepare);

        assert!(!part.exists());
        assert!(!download.exists());
        assert!(!cache.is_active(&part));
    }

    #[test]
    fn cancellation_is_per_prepare() {
        let temp = TempDir::new();
        let config = temp.config(GIB, 86_400);
        let cache = ArchiveCache::default();

        let prepare = begin(&cache, &config, &key("a.mkv"));
        assert!(!prepare.is_cancelled());
        cache.cancel();
        assert!(prepare.is_cancelled());
        drop(prepare);
        // A new prepare starts uncancelled.
        let next = begin(&cache, &config, &key("b.mkv"));
        assert!(!next.is_cancelled());
    }

    #[test]
    fn the_size_cap_evicts_least_recently_used_entries() {
        let temp = TempDir::new();
        let config = temp.config(1000, 86_400);
        let cache = ArchiveCache::default();

        let now = now_unix();
        let oldest = seed(&config, &key("oldest.mkv"), 400, now - 30);
        let middle = seed(&config, &key("middle.mkv"), 400, now - 20);
        let newest = seed(&config, &key("newest.mkv"), 400, now - 10);

        cache.enforce(&config).unwrap();

        // 1200 > 1000: the oldest goes, the rest fit.
        assert!(!oldest.exists());
        assert!(middle.exists());
        assert!(newest.exists());
        assert_eq!(cache.info(&config).unwrap().bytes, 800);
    }

    #[test]
    fn active_entries_are_never_evicted() {
        let temp = TempDir::new();
        let config = temp.config(1000, 86_400);
        let cache = ArchiveCache::default();

        let now = now_unix();
        let playing = seed(&config, &key("playing.mkv"), 900, now - 20);
        let idle = seed(&config, &key("idle.mkv"), 900, now - 10);
        cache.pin(&playing);

        cache.enforce(&config).unwrap();

        // The playing entry survives even though it is the oldest.
        assert!(playing.exists());
        // The idle one is evicted until the total fits.
        assert!(!idle.exists());
    }

    #[test]
    fn expiry_removes_old_entries() {
        let temp = TempDir::new();
        let config = temp.config(GIB, 60);
        let cache = ArchiveCache::default();
        let now = now_unix();

        let old = seed(&config, &key("old.mkv"), 10, now - 120);
        let fresh = seed(&config, &key("fresh.mkv"), 10, now);

        cache.enforce(&config).unwrap();

        assert!(!old.exists());
        assert!(fresh.exists());
    }

    #[test]
    fn clear_keeps_active_entries_and_cleanup_drops_orphans() {
        let temp = TempDir::new();
        let config = temp.config(GIB, 86_400);
        let cache = ArchiveCache::default();

        let now = now_unix();
        let playing = seed(&config, &key("playing.mkv"), 10, now);
        let idle = seed(&config, &key("idle.mkv"), 10, now);
        let orphan_meta =
            with_suffix(&config.directory.join(key("gone.mkv").file_name()), META_SUFFIX);
        std::fs::write(&orphan_meta, b"{}").unwrap();
        let stale_part =
            with_suffix(&config.directory.join(key("stale.mkv").file_name()), PART_SUFFIX);
        let foreign_part = config.directory.join("keep-me.txt.part");
        std::fs::write(&foreign_part, b"user file").unwrap();
        std::fs::write(&stale_part, b"x").unwrap();
        cache.pin(&playing);

        cache.cleanup(&config).unwrap();
        assert!(!stale_part.exists());
        assert!(foreign_part.exists(), "user files in the folder are never swept");
        assert!(!orphan_meta.exists());
        assert!(playing.exists());
        assert!(idle.exists());

        cache.clear(&config).unwrap();
        assert!(playing.exists(), "an active entry survives a clear");
        assert!(!idle.exists());
    }

    #[test]
    fn info_reports_the_directory_totals_and_cap() {
        let temp = TempDir::new();
        let config = temp.config(2048, 86_400);
        let cache = ArchiveCache::default();
        seed(&config, &key("a.mkv"), 100, 1);
        seed(&config, &key("b.mkv"), 200, 2);

        let info = cache.info(&config).unwrap();
        assert_eq!(info.bytes, 300);
        assert_eq!(info.entries, 2);
        assert_eq!(info.max_bytes, 2048);
        assert_eq!(info.directory, temp.path.to_string_lossy());
    }
}
