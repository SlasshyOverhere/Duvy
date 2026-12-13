//! RAR / RAR5 indexing and extraction over Drive byte ranges.
//!
//! The `unrar` crate wraps the official unrar C++ library and only works on a
//! real path, not on a reader or a file descriptor. So analysis and extraction
//! download the archive by bounded ranges into a temporary file first, then let
//! unrar list or extract it. RAR entries are not independently range-addressable
//! (solid archives especially), so every indexed entry carries the
//! [`RAR_EXTRACT_METHOD`] sentinel and zero offsets: playback has to extract the
//! entry through this module instead of streaming a byte range.
//!
//! Limitations, all reported instead of guessed at:
//! - multi-volume archives are detected and refused (only single-volume works);
//! - encrypted archives list their entries but extraction needs the password;
//! - solid archives extract sequentially, which is exactly what unrar does.

use super::entry::{self, RejectedEntry, SkipReason};
use super::zip::{self, ZipError};
use super::{ArchiveAnalysis, DriveReader, IndexedEntry, RangeReader, ZipArchiveRecord};
use crate::cloud::{drive, parse};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use unrar::error::{Code, UnrarError};
use unrar::{Archive, VolumeInfo};

/// `compression_method` for a RAR entry: not range-streamable, extract only.
pub(crate) const RAR_EXTRACT_METHOD: u16 = 0xFFFF;

/// A RAR archive has to be materialized before unrar can read it. Keep that
/// bounded instead of trusting whatever Drive reports.
pub(crate) const MAX_RAR_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// One range request at a time keeps memory bounded while downloading.
const RANGE_CHUNK_BYTES: u64 = 8 * 1024 * 1024;

/// Hard ceiling for one extracted entry, matching the shared entry cap.
pub(crate) const MAX_EXTRACTED_BYTES: u64 = entry::MAX_ENTRY_SIZE_BYTES;

pub(crate) const MULTI_VOLUME_MESSAGE: &str = "Multi-volume RAR is not supported yet.";

/// Opens a Drive RAR archive by ranges and indexes its video entries.
pub(crate) async fn analyze(
    reader: &DriveReader<'_>,
    file: &drive::DriveFile,
    password: Option<&str>,
) -> Result<ArchiveAnalysis, String> {
    let file_size = file
        .size
        .ok_or_else(|| "Google Drive did not report the archive size.".to_string())?;
    if later_volume_hint(&file.name) {
        return Err(MULTI_VOLUME_MESSAGE.into());
    }
    let source = download_archive(reader, file_size, &|| false).await?;
    analyze_path(&source.path, &file.id, &file.name, password)
}

/// The same analysis over any range source (a local file for local folders).
pub(crate) async fn analyze_from<R: RangeReader>(
    reader: &R,
    file_id: &str,
    filename: &str,
    file_size: u64,
    password: Option<&str>,
) -> Result<ArchiveAnalysis, String> {
    if later_volume_hint(filename) {
        return Err(MULTI_VOLUME_MESSAGE.into());
    }
    let source = download_archive(reader, file_size, &|| false).await?;
    analyze_path(&source.path, file_id, filename, password)
}

/// The same extraction over any range source; the caller knows size and name.
pub(crate) async fn extract_from<R: RangeReader>(
    reader: &R,
    archive_size: u64,
    archive_name: &str,
    entry: &IndexedEntry,
    password: Option<&str>,
    out: &mut (dyn Write + Send),
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<(), String> {
    if later_volume_hint(archive_name) {
        return Err(MULTI_VOLUME_MESSAGE.into());
    }
    let source = download_archive(reader, archive_size, cancel).await?;
    extract_path(&source.path, entry, password, out)
}

// ---------------------------------------------------------------------------
// Range download into a temporary file
// ---------------------------------------------------------------------------

/// A temporary file removed on drop. The creating handle is kept so writers
/// never reopen the path (which would truncate or follow a planted link).
struct TempFile {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl TempFile {
    fn new(_tag: &str, extension: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        // create_new with a random suffix: a predictable name in shared temp
        // could be pre-planted as a symlink.
        for _ in 0..64 {
            let count = COUNTER.fetch_add(1, Ordering::Relaxed);
            let entropy: u64 = rand::random();
            let path = std::env::temp_dir().join(format!(
                "duvy-rar-{}-{entropy:016x}-{count}.{extension}",
                std::process::id()
            ));
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Self { path, file: Some(file) },
                Err(_) => continue,
            }
        }
        // Practically unreachable; still random, never a bare pid name.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self {
            path: std::env::temp_dir().join(format!(
                "duvy-rar-{}-{nanos:x}.{extension}",
                std::process::id()
            )),
            file: None,
        }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Rejects empty and oversized archives before a single byte is fetched.
fn ensure_archive_size(size: u64) -> Result<(), String> {
    if size == 0 {
        return Err("The RAR archive is empty.".into());
    }
    if size > MAX_RAR_ARCHIVE_BYTES {
        return Err(format!(
            "The RAR archive is {size} bytes, over the {} GiB range-download limit.",
            MAX_RAR_ARCHIVE_BYTES / (1024 * 1024 * 1024)
        ));
    }
    Ok(())
}

/// Downloads the whole archive by bounded, sequential ranges.
async fn download_archive<R: RangeReader>(
    reader: &R,
    file_size: u64,
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<TempFile, String> {
    ensure_archive_size(file_size)?;
    let mut temp = TempFile::new("source", "rar");
    let file = match temp.file.take() {
        Some(file) => file,
        None => std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp.path)
            .map_err(|error| format!("Could not create a temporary RAR file: {error}"))?,
    };
    let mut writer = std::io::BufWriter::new(file);

    let mut start = 0u64;
    while start < file_size {
        if cancel() {
            return Err("The download was cancelled.".into());
        }
        let end = start
            .saturating_add(RANGE_CHUNK_BYTES)
            .min(file_size)
            .saturating_sub(1);
        let bytes = reader
            .read_range(start, end)
            .await
            .map_err(|error| format!("Could not read the RAR archive: {error}"))?;
        let expected = end - start + 1;
        if bytes.len() as u64 != expected {
            return Err(format!(
                "The RAR archive read stopped early: expected {expected} bytes at {start}, got {}.",
                bytes.len()
            ));
        }
        writer
            .write_all(&bytes)
            .map_err(|error| format!("Could not write the temporary RAR file: {error}"))?;
        start = end + 1;
    }
    writer
        .flush()
        .map_err(|error| format!("Could not write the temporary RAR file: {error}"))?;
    Ok(temp)
}

// ---------------------------------------------------------------------------
// Listing through unrar
// ---------------------------------------------------------------------------

/// One file entry as unrar lists it, already path-sanitized.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RarHeader {
    path: String,
    is_encrypted: bool,
    unpacked_size: u64,
    crc32: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RarListing {
    total_entries: usize,
    entries: Vec<RarHeader>,
    is_solid: bool,
}

fn open_archive<'a>(path: &'a Path, password: Option<&'a str>) -> Archive<'a> {
    match password {
        Some(password) => Archive::with_password(path, password.as_bytes()),
        None => Archive::new(path),
    }
}

fn rar_error(error: UnrarError) -> String {
    match error.code {
        Code::MissingPassword => {
            "The RAR archive is encrypted; a password is required.".to_string()
        }
        Code::BadPassword => "The RAR password is wrong.".to_string(),
        _ if error.to_string().contains("next volume") => MULTI_VOLUME_MESSAGE.to_string(),
        _ => format!("Could not read the RAR archive: {error}"),
    }
}

/// Multi-volume detection: a first/subsequent volume, or a name that can only
/// be a later part (`.part2.rar`, `.r00`).
fn later_volume_hint(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if let Some((_, extension)) = lower.rsplit_once('.')
        && extension.len() == 3
        && extension.starts_with('r')
        && extension[1..].chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    if let Some(position) = lower.rfind("part") {
        let digits: String = lower[position + 4..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(number) = digits.parse::<u32>() {
            return number >= 2;
        }
    }
    false
}

fn volume_error(volume: VolumeInfo) -> Option<String> {
    match volume {
        VolumeInfo::None => None,
        VolumeInfo::First | VolumeInfo::Subsequent => Some(MULTI_VOLUME_MESSAGE.into()),
    }
}

fn compression_label(is_solid: bool) -> &'static str {
    if is_solid { "solid" } else { "rar" }
}

/// Sanitizes one entry path. RAR and ZIP share the same rules: no absolute
/// paths, drive letters, UNC prefixes or `..` components.
fn sanitize_entry_path(raw: &str) -> Result<String, String> {
    zip::sanitize_zip_entry_path(raw).map_err(|error| match error {
        ZipError::PathTraversalAttempt => {
            format!("RAR entry path {raw:?} contains a '..' component.")
        }
        _ => format!("RAR entry path {raw:?} is absolute or malformed."),
    })
}

fn list_archive(path: &Path, password: Option<&str>) -> Result<RarListing, String> {
    let archive = open_archive(path, password);
    let listing = archive.open_for_listing().map_err(rar_error)?;
    if let Some(message) = volume_error(listing.volume_info()) {
        return Err(message);
    }
    let is_solid = listing.is_solid();

    let mut total_entries = 0usize;
    let mut entries = Vec::new();
    for header in listing {
        let header = header.map_err(rar_error)?;
        total_entries += 1;
        if total_entries > entry::MAX_ENTRIES {
            return Err(format!(
                "the archive has over {} entries, over the {} entry cap",
                total_entries, entry::MAX_ENTRIES
            ));
        }
        if !header.is_file() || header.is_directory() {
            continue;
        }
        if header.is_split() {
            return Err(MULTI_VOLUME_MESSAGE.into());
        }
        let raw = header.filename.to_string_lossy();
        entries.push(RarHeader {
            path: sanitize_entry_path(&raw)?,
            is_encrypted: header.is_encrypted(),
            unpacked_size: header.unpacked_size,
            crc32: header.file_crc,
        });
    }

    Ok(RarListing {
        total_entries,
        entries,
        is_solid,
    })
}

// ---------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------

/// Applies the shared video/entry policy to a sanitized listing.
fn plan_listing(
    headers: &[RarHeader],
    password_given: bool,
) -> (Vec<IndexedEntry>, Vec<RejectedEntry>) {
    let mut indexed = Vec::new();
    let mut rejected = Vec::new();

    for header in headers {
        if !entry::is_video_path(&header.path) {
            continue;
        }
        if header.is_encrypted && !password_given {
            rejected.push(RejectedEntry {
                path: header.path.clone(),
                reason: SkipReason::Encrypted,
            });
            continue;
        }
        if header.unpacked_size > entry::MAX_ENTRY_SIZE_BYTES {
            rejected.push(RejectedEntry {
                path: header.path.clone(),
                reason: SkipReason::TooLarge(header.unpacked_size),
            });
            continue;
        }
        let name = entry::entry_name(&header.path).to_string();
        let Some(parsed) = parse::parse_entry_path(&header.path) else {
            rejected.push(RejectedEntry {
                path: header.path.clone(),
                reason: SkipReason::UnreadableName,
            });
            continue;
        };
        if parsed.kind == parse::MediaKind::Episode && !parsed.is_indexable_episode() {
            rejected.push(RejectedEntry {
                path: header.path.clone(),
                reason: SkipReason::NotAnEpisode,
            });
            continue;
        }
        indexed.push(IndexedEntry {
            path: header.path.clone(),
            name,
            parsed,
            compression_method: RAR_EXTRACT_METHOD,
            local_header_offset: 0,
            data_start_offset: 0,
            // unrar's safe wrapper exposes no packed size, and RAR entries are
            // extract-only anyway; uncompressed_size is the one that matters.
            compressed_size: 0,
            uncompressed_size: header.unpacked_size,
            crc32: header.crc32,
        });
    }

    (indexed, rejected)
}

fn analyze_path(
    path: &Path,
    file_id: &str,
    filename: &str,
    password: Option<&str>,
) -> Result<ArchiveAnalysis, String> {
    let listing = list_archive(path, password)?;
    let (entries, skipped) = plan_listing(&listing.entries, password.is_some());
    let file_size = std::fs::metadata(path)
        .map_err(|error| format!("Could not stat the temporary RAR file: {error}"))?
        .len();

    let record = ZipArchiveRecord {
        zip_file_id: file_id.to_string(),
        local_path: None,
        filename: filename.to_string(),
        archive_format: "rar".into(),
        file_size_bytes: Some(file_size.min(i64::MAX as u64) as i64),
        compression_type: Some(compression_label(listing.is_solid).to_string()),
        central_dir_offset: None,
        central_dir_size: None,
        total_entries: listing.total_entries.min(i64::MAX as usize) as i64,
        video_entries: entries.len() as i64,
        skipped_entries: skipped.len() as i64,
        last_error: entry::skip_summary(&skipped),
        last_analyzed: crate::db::now(),
    };

    Ok(ArchiveAnalysis {
        record,
        entries,
        skipped,
    })
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

/// The most one entry may produce: the indexed size, the header's size and the
/// hard cap, ignoring zeros (unknown or empty) so neither can disable the cap.
fn extraction_cap(indexed_size: u64, header_size: u64) -> u64 {
    let mut cap = MAX_EXTRACTED_BYTES;
    if indexed_size > 0 {
        cap = cap.min(indexed_size);
    }
    if header_size > 0 {
        cap = cap.min(header_size);
    }
    cap
}

fn extract_path(
    path: &Path,
    entry: &IndexedEntry,
    password: Option<&str>,
    out: &mut (dyn Write + Send),
) -> Result<(), String> {
    if entry.path.is_empty() {
        return Err("RAR entry path is empty.".into());
    }

    let archive = open_archive(path, password);
    let mut archive = archive.open_for_processing().map_err(rar_error)?;
    if let Some(message) = volume_error(archive.volume_info()) {
        return Err(message);
    }

    let mut extracted = TempFile::new("entry", "bin");
    // Close our handle so unrar can open the reserved path itself.
    extracted.file.take();
    let mut found = false;

    loop {
        let Some(next) = archive.read_header().map_err(rar_error)? else {
            break;
        };
        let raw = next.entry().filename.to_string_lossy();
        let current = sanitize_entry_path(&raw).unwrap_or_default();
        if current != entry.path {
            archive = next.skip().map_err(rar_error)?;
            continue;
        }

        let header_size = next.entry().unpacked_size;
        if next.entry().is_encrypted() && password.is_none() {
            return Err(format!(
                "RAR entry '{}' is encrypted; a password is required.",
                entry.path
            ));
        }
        let cap = extraction_cap(entry.uncompressed_size, header_size);
        // The cap is checked BEFORE decompressing: a crafted header must not
        // be able to fill the disk before the limit is consulted.
        if header_size > cap {
            return Err(format!(
                "RAR entry '{}' declares {header_size} bytes, over the {cap} byte cap.",
                entry.path
            ));
        }
        if header_size > 0
            && entry.uncompressed_size > 0
            && header_size != entry.uncompressed_size
        {
            return Err(format!(
                "RAR entry '{}' declares {header_size} bytes but was indexed at {} bytes.",
                entry.path, entry.uncompressed_size
            ));
        }
        next.extract_to(&extracted.path).map_err(rar_error)?;

        let size = std::fs::metadata(&extracted.path)
            .map_err(|error| format!("Could not inspect the extracted RAR entry: {error}"))?
            .len();
        if size > cap {
            return Err(format!(
                "RAR entry '{}' is {size} bytes, over the {cap} byte cap.",
                entry.path
            ));
        }
        let expected_size = if entry.uncompressed_size > 0 {
            entry.uncompressed_size
        } else {
            header_size
        };
        if expected_size > 0 && size != expected_size {
            return Err(format!(
                "The extracted RAR entry was truncated: expected {expected_size} bytes, got {size}."
            ));
        }

        // Single pass: copy out while accumulating the CRC the index stored.
        let mut file = std::fs::File::open(&extracted.path)
            .map_err(|error| format!("Could not open the extracted RAR entry: {error}"))?;
        let mut copied = 0u64;
        let mut crc_state = !0u32;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|error| format!("Could not read the extracted RAR entry: {error}"))?;
            if read == 0 {
                break;
            }
            let chunk = &buffer[..read];
            crc_state = super::crc32_update(crc_state, chunk);
            let allowed = chunk.len().min(cap.saturating_sub(copied) as usize);
            out.write_all(&chunk[..allowed])
                .map_err(|error| format!("Could not write the extracted RAR entry: {error}"))?;
            copied += allowed as u64;
            if allowed < read {
                break;
            }
        }
        if entry.crc32 != 0 && super::crc32_finish(crc_state) != entry.crc32 {
            return Err(format!("RAR entry '{}' failed its CRC check.", entry.path));
        }
        if copied != size {
            return Err(format!(
                "The extracted RAR entry was truncated: expected {size} bytes, wrote {copied}."
            ));
        }
        found = true;
        break;
    }

    if !found {
        return Err(format!(
            "RAR entry '{}' was not found in the archive.",
            entry.path
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tiny RAR fixtures from the unrar crate's own test data, embedded as hex
    /// so the tests never touch the network or the crate cache.
    const VERSION_RAR: &str = "52 61 72 21 1a 07 00 cf 90 73 00 00 0d 00 00 00 00 00 00 00 0f 0c 74 20 80 27 00 15 00 00 00 0b 00 00 00 03 45 f3 7d c6 a4 8a 07 47 1d 33 07 00 a4 81 00 00 56 45 52 53 49 4f 4e 0c 00 8f ec 8a 45 cc 23 c8 48 08 83 62 fe 5f dd 5c 53 88 f0 72 c4 3d 7b 00 40 07 00";
    const CRYPTED_RAR: &str = "52 61 72 21 1a 07 00 cf 90 73 00 00 0d 00 00 00 00 00 00 00 d3 d9 74 24 84 32 00 20 00 00 00 12 00 00 00 03 f3 8a 03 6e 2d 81 03 47 1d 33 0a 00 a4 81 00 00 2e 67 69 74 69 67 6e 6f 72 65 89 04 ba 8c 93 06 43 22 1f 39 85 f9 6f 25 5f 39 cf e9 21 24 06 56 3c 12 4f 90 06 ca fc d9 62 d8 5f f0 c7 23 32 a5 2e 6d c4 3d 7b 00 40 07 00";
    const ENCRYPTED_HEADERS_RAR: &str = "52 61 72 21 1a 07 01 00 9b f5 3c 33 21 04 00 00 01 0f 60 69 36 3a 0a 3b e9 1b 95 56 e8 f0 c9 6f 70 de 59 54 f8 8a 85 ed ea 85 bb 95 1d f1 3f 54 41 b4 47 d3 3b 7d b9 55 08 ab 61 05 fd 38 57 be 32 af 29 17 c5 95 60 fa f2 37 cb bf 9a 70 01 20 29 83 07 ce 47 4b a6 c7 f6 83 99 49 65 3f 41 87 5c 50 05 2a be 2c e6 d0 26 aa 3a 5f 77 ad 01 3a 52 64 72 27 49 92 72 80 f0 a8 86 4d a3 51 9b d9 56 01 7e c2 a7 5d 5f a7 57 4b f7 c2 47 11 1a 7d ad f3 3d 7d d5 4d 0b bc ad 48 42 ee bf 4b 5e 46 ef c5 01 f3 26 ab cf 15 77 f5 d6 ef 03 31 43 36 a7 bc c3 a3 6d 64 ef c5 15 7e e9 c4 a3 3b a9 89 a7 ed 57 7e 7d 51 52 97 f3 e6 e7 78 59 b6 f2 05 81 5b 16 93 05 49 c2 6e 04 74 62 de 39 ee 9f 81 60 60 3b 78 30 d2 9d 1a 6a cc 9e c8 a0 ab a9 f1 86 07 1d d1 51 a2 ba b7 c9 03 5f 21 41 ca be 45 c7 3e 8d f8 1a 00 90 3d 72 66 95 f1 26 66 fd dc 5d f0 79 72 8c 1d bb 59 73 09 f9 c5 63 5c 9a 27 0c 37 c7 f0 b1 f8 d7 8f b0 35 4a f6 02 50 f0 9b e6 1b a9 93 89 59 75 21 e0 95 fb ca 8c 8b 59 ab 43 3a ef 8d 83 bf aa 5c 13 34 7a 69 35 62 c1 1d 15 1b a8 00 c3 8a 73 49 b3 ce d5 ba 23 0f 87 f5 40 da 6b 3c bb 58 66 18 0a 15 86 6e 4d 57";

    fn decode_hex(hex: &str) -> Vec<u8> {
        hex.split_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).unwrap())
            .collect()
    }

    fn fixture(hex: &str) -> TempFile {
        let temp = TempFile::new("fixture", "rar");
        std::fs::write(&temp.path, decode_hex(hex)).unwrap();
        temp
    }

    fn header(path: &str) -> RarHeader {
        RarHeader {
            path: path.into(),
            is_encrypted: false,
            unpacked_size: 1024,
            crc32: 0xDEAD_BEEF,
        }
    }

    // ---- path sanitization ----

    #[test]
    fn rar_paths_reject_traversal_and_absolute_forms() {
        for raw in [
            "../episode.mkv",
            "foo/../../episode.mkv",
            "foo/..\\bar/episode.mkv",
            "/absolute/path.mkv",
            "//unc/path.mkv",
            "C:/episode.mkv",
            "C:\\episode.mkv",
            "d:/file.txt",
            "..",
            ".",
            "",
        ] {
            assert!(sanitize_entry_path(raw).is_err(), "accepted {raw:?}");
        }
    }

    #[test]
    fn rar_paths_are_normalized() {
        assert_eq!(
            sanitize_entry_path("Season 01\\Show.S01E01.mkv").unwrap(),
            "Season 01/Show.S01E01.mkv"
        );
        assert_eq!(sanitize_entry_path("foo/./bar.mkv").unwrap(), "foo/bar.mkv");
        assert_eq!(sanitize_entry_path("episode.mkv").unwrap(), "episode.mkv");
    }

    // ---- multi-volume and size guards ----

    #[test]
    fn later_volumes_are_detected_by_name() {
        assert!(later_volume_hint("show.part2.rar"));
        assert!(later_volume_hint("SHOW.PART12.RAR"));
        assert!(later_volume_hint("show.r00"));
        assert!(later_volume_hint("show.r01"));
        assert!(!later_volume_hint("show.part1.rar"));
        assert!(!later_volume_hint("show.rar"));
        assert!(!later_volume_hint("part.rar"));
    }

    #[test]
    fn volume_flags_mean_multi_volume() {
        assert_eq!(volume_error(VolumeInfo::None), None);
        assert_eq!(
            volume_error(VolumeInfo::First),
            Some(MULTI_VOLUME_MESSAGE.to_string())
        );
        assert_eq!(
            volume_error(VolumeInfo::Subsequent),
            Some(MULTI_VOLUME_MESSAGE.to_string())
        );
    }

    #[test]
    fn oversized_and_empty_archives_are_refused() {
        assert!(ensure_archive_size(0).is_err());
        assert!(ensure_archive_size(MAX_RAR_ARCHIVE_BYTES).is_ok());
        let error = ensure_archive_size(MAX_RAR_ARCHIVE_BYTES + 1).unwrap_err();
        assert!(error.contains("GiB"), "{error}");
    }

    // ---- listing and extraction through unrar ----

    #[test]
    fn a_real_rar_lists_its_entries() {
        let archive = fixture(VERSION_RAR);
        let listing = list_archive(&archive.path, None).unwrap();
        assert_eq!(listing.total_entries, 1);
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].path, "VERSION");
        assert_eq!(listing.entries[0].unpacked_size, 11);
        assert!(!listing.entries[0].is_encrypted);
    }

    #[test]
    fn analyze_keeps_the_record_and_skips_non_video_entries() {
        let archive = fixture(VERSION_RAR);
        let analysis = analyze_path(&archive.path, "file-1", "version.rar", None).unwrap();
        assert_eq!(analysis.record.archive_format, "rar");
        assert_eq!(analysis.record.total_entries, 1);
        assert_eq!(analysis.record.video_entries, 0);
        assert_eq!(analysis.record.skipped_entries, 0);
        assert!(analysis.entries.is_empty());
        assert!(analysis.skipped.is_empty());
        assert_eq!(analysis.record.compression_type.as_deref(), Some("rar"));
        assert!(analysis.record.central_dir_offset.is_none());
    }

    #[test]
    fn a_real_rar_entry_extracts() {
        let archive = fixture(VERSION_RAR);
        let entry = IndexedEntry {
            path: "VERSION".into(),
            name: "VERSION".into(),
            parsed: parse::parse_file_name("Show.S01E01.mkv").unwrap(),
            compression_method: RAR_EXTRACT_METHOD,
            local_header_offset: 0,
            data_start_offset: 0,
            compressed_size: 0,
            uncompressed_size: 11,
            crc32: 0,
        };
        let mut out = Vec::new();
        extract_path(&archive.path, &entry, None, &mut out).unwrap();
        assert_eq!(out, b"unrar-0.4.0");
    }

    #[test]
    fn a_missing_entry_is_reported() {
        let archive = fixture(VERSION_RAR);
        let entry = IndexedEntry {
            path: "NOPE.mkv".into(),
            name: "NOPE.mkv".into(),
            parsed: parse::parse_file_name("Show.S01E01.mkv").unwrap(),
            compression_method: RAR_EXTRACT_METHOD,
            local_header_offset: 0,
            data_start_offset: 0,
            compressed_size: 0,
            uncompressed_size: 1,
            crc32: 0,
        };
        let mut out = Vec::new();
        let error = extract_path(&archive.path, &entry, None, &mut out).unwrap_err();
        assert!(error.contains("was not found"), "{error}");
    }

    #[test]
    fn an_encrypted_entry_needs_a_password() {
        let archive = fixture(CRYPTED_RAR);
        let entry = IndexedEntry {
            path: ".gitignore".into(),
            name: ".gitignore".into(),
            parsed: parse::parse_file_name("Show.S01E01.mkv").unwrap(),
            compression_method: RAR_EXTRACT_METHOD,
            local_header_offset: 0,
            data_start_offset: 0,
            compressed_size: 0,
            uncompressed_size: 18,
            crc32: 0,
        };
        let mut out = Vec::new();
        let error = extract_path(&archive.path, &entry, None, &mut out).unwrap_err();
        assert!(error.contains("password"), "{error}");

        let mut out = Vec::new();
        extract_path(&archive.path, &entry, Some("unrar"), &mut out).unwrap();
        assert_eq!(out, b"target\nCargo.lock\n");
    }

    #[test]
    fn encrypted_headers_without_a_password_are_reported() {
        let archive = fixture(ENCRYPTED_HEADERS_RAR);
        let error = list_archive(&archive.path, None).unwrap_err();
        assert!(error.contains("password"), "{error}");

        let listing = list_archive(&archive.path, Some("password")).unwrap();
        assert!(listing.total_entries >= 1);
        assert_eq!(listing.entries[0].path, ".gitignore");
    }

    // ---- pure planning ----

    #[test]
    fn video_entries_are_planned_with_the_extract_sentinel() {
        let headers = vec![
            header("Show/Breaking.Bad.S01E02.mkv"),
            RarHeader {
                path: "Show/poster.jpg".into(),
                ..header("Show/poster.jpg")
            },
        ];
        let (entries, rejected) = plan_listing(&headers, false);
        assert_eq!(entries.len(), 1);
        assert!(rejected.is_empty());
        let entry = &entries[0];
        assert_eq!(entry.path, "Show/Breaking.Bad.S01E02.mkv");
        assert_eq!(entry.name, "Breaking.Bad.S01E02.mkv");
        assert_eq!(entry.compression_method, RAR_EXTRACT_METHOD);
        assert_eq!(entry.local_header_offset, 0);
        assert_eq!(entry.data_start_offset, 0);
        assert_eq!(entry.compressed_size, 0);
        assert_eq!(entry.uncompressed_size, 1024);
        assert_eq!(entry.crc32, 0xDEAD_BEEF);
    }

    #[test]
    fn encrypted_and_oversized_entries_are_rejected_with_reasons() {
        let headers = vec![
            RarHeader {
                is_encrypted: true,
                ..header("Show/locked.mkv")
            },
            RarHeader {
                unpacked_size: entry::MAX_ENTRY_SIZE_BYTES + 1,
                ..header("Show/big.mkv")
            },
            header("Show/ok.mkv"),
        ];

        let (entries, rejected) = plan_listing(&headers, false);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "Show/ok.mkv");
        assert_eq!(rejected.len(), 2);
        assert_eq!(rejected[0].reason, SkipReason::Encrypted);
        assert!(matches!(rejected[1].reason, SkipReason::TooLarge(_)));

        // With a password the encrypted entry is kept.
        let (entries, rejected) = plan_listing(&headers, true);
        assert_eq!(entries.len(), 2);
        assert_eq!(rejected.len(), 1);
    }

    #[test]
    fn the_extraction_cap_ignores_unknown_zeros() {
        assert_eq!(extraction_cap(0, 0), MAX_EXTRACTED_BYTES);
        assert_eq!(extraction_cap(0, 100), 100);
        assert_eq!(extraction_cap(100, 0), 100);
        assert_eq!(extraction_cap(100, 50), 50);
        assert_eq!(
            extraction_cap(MAX_EXTRACTED_BYTES + 1, 0),
            MAX_EXTRACTED_BYTES
        );
        assert_eq!(compression_label(true), "solid");
        assert_eq!(compression_label(false), "rar");
    }
}
