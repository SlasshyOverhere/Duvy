//! 7z through sevenz-rust: remote analysis and extract-only playback.
//!
//! 7z is usually solid, so an entry has no independent byte range. The archive
//! is downloaded once (bounded) to a temp file and decoded sequentially.

use super::{ArchiveAnalysis, DriveReader, IndexedEntry, RangeReader, ZipArchiveRecord};
use crate::cloud::archive::entry::{self, RejectedEntry, SkipReason};
use crate::cloud::{drive, parse};
use sevenz_rust::{Password, SevenZArchiveEntry, SevenZReader};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// One 7z archive download, bounded. Solid media archives are big; this keeps
/// a single playback from filling the disk.
pub(crate) const MAX_ARCHIVE_DOWNLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const DOWNLOAD_CHUNK: u64 = 8 * 1024 * 1024;
const COPY_BUFFER: usize = 64 * 1024;

/// 7z entries are extract-only: there is no streamable stored range.
pub(crate) const EXTRACT_ONLY_METHOD: u16 = 0xFFFF;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Opens a Drive 7z file by ranges and analyzes its entries.
pub(crate) async fn analyze(
    reader: &DriveReader<'_>,
    file: &drive::DriveFile,
    password: Option<&str>,
) -> Result<ArchiveAnalysis, String> {
    let file_size = file
        .size
        .ok_or_else(|| "Google Drive did not report the archive size.".to_string())?;
    analyze_with(reader, &file.id, &file.name, file_size, password).await
}

/// The same analysis over any range source (a local file for local folders).
pub(crate) async fn analyze_from<R: RangeReader>(
    reader: &R,
    file_id: &str,
    filename: &str,
    file_size: u64,
    password: Option<&str>,
) -> Result<ArchiveAnalysis, String> {
    analyze_with(reader, file_id, filename, file_size, password).await
}

/// The same extraction over any range source; the caller knows the size.
pub(crate) async fn extract_from<R: RangeReader>(
    reader: &R,
    archive_size: u64,
    entry: &IndexedEntry,
    password: Option<&str>,
    out: &mut (dyn Write + Send),
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<(), String> {
    extract_entry_with(reader, archive_size, entry, password, out, cancel).await
}

async fn analyze_with<R: RangeReader>(
    reader: &R,
    file_id: &str,
    filename: &str,
    file_size: u64,
    password: Option<&str>,
) -> Result<ArchiveAnalysis, String> {
    let temp = download_archive(reader, file_size, &|| false).await?;
    let archive_reader = SevenZReader::open(&temp.path, password_of(password))
        .map_err(|error| archive_error(error, password))?;
    let archive = archive_reader.archive();

    let (indexed, skipped) = plan_entries(&archive.files)?;
    let record = ZipArchiveRecord {
        zip_file_id: file_id.to_string(),
        local_path: None,
        filename: filename.to_string(),
        archive_format: "7z".into(),
        file_size_bytes: Some(file_size.min(i64::MAX as u64) as i64),
        compression_type: Some("7z".into()),
        central_dir_offset: None,
        central_dir_size: None,
        total_entries: archive.files.len().min(i64::MAX as usize) as i64,
        video_entries: indexed.len() as i64,
        skipped_entries: skipped.len() as i64,
        last_error: entry::skip_summary(&skipped),
        last_analyzed: crate::db::now(),
    };

    Ok(ArchiveAnalysis {
        record,
        entries: indexed,
        skipped,
    })
}

async fn extract_entry_with<R: RangeReader>(
    reader: &R,
    archive_size: u64,
    entry: &IndexedEntry,
    password: Option<&str>,
    out: &mut (dyn Write + Send),
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<(), String> {
    let limit = entry.uncompressed_size.min(super::MAX_EXTRACTED_BYTES);
    let temp = download_archive(reader, archive_size, cancel).await?;
    let mut archive_reader = SevenZReader::open(&temp.path, password_of(password))
        .map_err(|error| archive_error(error, password))?;

    let mut found = false;
    let mut failure: Option<String> = None;
    // One cumulative budget for every skipped solid entry in this pass.
    let mut drain_budget = entry::MAX_ENTRY_SIZE_BYTES;
    archive_reader
        .for_each_entries(|file, data| {
            if found || failure.is_some() {
                return Ok(false);
            }
            // The path is compared after sanitizing, so the stored name can
            // never point outside the archive even if it uses `\` or `..`.
            if sanitize_entry_path(&file.name).as_deref() != Some(entry.path.as_str()) {
                // Solid blocks decode in order: skip by draining, not by seeking.
                drain(data, cancel, &mut drain_budget)?;
                return Ok(true);
            }
            found = true;
            let expected = file.size;
            match copy_capped(data, out, limit) {
                Ok(written) if expected == 0 || written == expected => Ok(false),
                Ok(written) => {
                    failure = Some(format!(
                        "The 7z entry was truncated: expected {expected} bytes, wrote {written}."
                    ));
                    Ok(false)
                }
                Err(error) => {
                    failure = Some(error);
                    Ok(false)
                }
            }
        })
        .map_err(|error| archive_error(error, password))?;

    if let Some(error) = failure {
        return Err(error);
    }
    if !found {
        return Err(format!(
            "The 7z archive no longer contains {}.",
            entry.path
        ));
    }
    Ok(())
}

/// Keeps video entries, sanitizes their paths and applies the shared caps.
fn plan_entries(
    files: &[SevenZArchiveEntry],
) -> Result<(Vec<IndexedEntry>, Vec<RejectedEntry>), String> {
    let mut indexed = Vec::new();
    let mut rejected = Vec::new();

    let mut processed = 0usize;
    for file in files {
        processed += 1;
        if processed > entry::MAX_ENTRIES {
            return Err(format!(
                "The 7z archive has over {} entries, over the {} entry cap.",
                processed,
                entry::MAX_ENTRIES
            ));
        }
        if file.is_directory || file.is_anti_item || !entry::is_video_path(&file.name) {
            continue;
        }
        let Some(path) = sanitize_entry_path(&file.name) else {
            rejected.push(RejectedEntry {
                path: file.name.clone(),
                reason: SkipReason::UnreadableName,
            });
            continue;
        };
        if file.size > entry::MAX_ENTRY_SIZE_BYTES {
            rejected.push(RejectedEntry {
                path,
                reason: SkipReason::TooLarge(file.size),
            });
            continue;
        }
        let name = entry::entry_name(&path).to_string();
        let Some(parsed) = parse::parse_entry_path(&path) else {
            rejected.push(RejectedEntry {
                path,
                reason: SkipReason::UnreadableName,
            });
            continue;
        };
        if parsed.kind == parse::MediaKind::Episode && !parsed.is_indexable_episode() {
            rejected.push(RejectedEntry {
                path,
                reason: SkipReason::NotAnEpisode,
            });
            continue;
        }
        indexed.push(IndexedEntry {
            path,
            name,
            parsed,
            compression_method: EXTRACT_ONLY_METHOD,
            local_header_offset: 0,
            data_start_offset: 0,
            compressed_size: file.compressed_size,
            uncompressed_size: file.size,
            crc32: if file.has_crc {
                u32::try_from(file.crc).unwrap_or(0)
            } else {
                0
            },
        });
    }

    Ok((indexed, rejected))
}

/// Rejects absolute paths, drive letters, UNC prefixes and `..` components,
/// normalizing separators to `/`.
fn sanitize_entry_path(name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let normalized = name.replace('\\', "/");
    if normalized.starts_with('/') {
        return None;
    }
    if normalized.len() > 1 && normalized.as_bytes()[1] == b':' {
        return None;
    }

    let mut parts = Vec::new();
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => {
                let part = part.to_string_lossy();
                if !part.is_empty() {
                    parts.push(part.into_owned());
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }

    let mut sanitized = parts.join("/");
    if normalized.ends_with('/') {
        sanitized.push('/');
    }
    Some(sanitized)
}

fn password_of(password: Option<&str>) -> Password {
    match password {
        Some(value) => Password::from(value),
        None => Password::empty(),
    }
}

fn archive_error(error: sevenz_rust::Error, password: Option<&str>) -> String {
    use sevenz_rust::Error;
    match error {
        Error::MaybeBadPassword(_) if password.is_none() => {
            "This 7z archive is encrypted; a password is required.".into()
        }
        Error::PasswordRequired => "This 7z archive is encrypted; a password is required.".into(),
        Error::MaybeBadPassword(_) => "The 7z password is incorrect.".into(),
        Error::BadSignature(_) => "This file is not a valid 7z archive.".into(),
        Error::UnsupportedCompressionMethod(method) => {
            format!("This 7z archive uses an unsupported compression method: {method}")
        }
        Error::UnsupportedVersion { major, minor } => {
            format!("This 7z archive uses an unsupported version {major}.{minor}.")
        }
        other => format!("Could not read the 7z archive: {other}"),
    }
}

/// Downloads the whole archive by ranges into a temp file, never allocating
/// from the reported size.
async fn download_archive<R: RangeReader>(
    reader: &R,
    size: u64,
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<TempArchive, String> {
    if size == 0 {
        return Err("The 7z archive is empty.".into());
    }
    if size > MAX_ARCHIVE_DOWNLOAD_BYTES {
        return Err(format!(
            "The 7z archive is {size} bytes, over the {} GiB download cap.",
            MAX_ARCHIVE_DOWNLOAD_BYTES / (1024 * 1024 * 1024)
        ));
    }

    let (temp, mut file) = TempArchive::create()?;
    let mut offset = 0u64;
    while offset < size {
        if cancel() {
            return Err("The download was cancelled.".into());
        }
        let end = offset.saturating_add(DOWNLOAD_CHUNK).min(size) - 1;
        let bytes = reader
            .read_range(offset, end)
            .await
            .map_err(|error| format!("Could not read the 7z archive: {error}"))?;
        let expected = end - offset + 1;
        if bytes.len() as u64 != expected {
            return Err(format!(
                "The 7z archive read returned {} bytes for a {expected}-byte range.",
                bytes.len()
            ));
        }
        file.write_all(&bytes)
            .map_err(|error| format!("Could not write the 7z archive to disk: {error}"))?;
        offset = end + 1;
    }
    file.flush()
        .map_err(|error| format!("Could not finish writing the 7z archive: {error}"))?;
    Ok(temp)
}

fn drain(
    reader: &mut dyn Read,
    cancel: &(dyn Fn() -> bool + Send + Sync),
    budget: &mut u64,
) -> Result<(), sevenz_rust::Error> {
    // Skipped solid-block entries are decompressed too: poll cancellation and
    // charge every skipped entry against one cumulative budget, so a crafted
    // run of preceding entries cannot burn unbounded CPU/disk.
    let mut buffer = [0u8; COPY_BUFFER];
    loop {
        if cancel() {
            return Err(sevenz_rust::Error::Other("cancelled".into()));
        }
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        let read = read as u64;
        if read > *budget {
            return Err(sevenz_rust::Error::Other(
                "skipped 7z entries decompress past the size cap".into(),
            ));
        }
        *budget -= read;
    }
}

fn copy_capped(
    reader: &mut dyn Read,
    out: &mut (dyn Write + Send),
    limit: u64,
) -> Result<u64, String> {
    let mut buffer = [0u8; COPY_BUFFER];
    let mut written = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("Could not read the 7z entry: {error}"))?;
        if read == 0 {
            break;
        }
        let allowed = (limit - written).min(read as u64) as usize;
        out.write_all(&buffer[..allowed])
            .map_err(|error| format!("Could not write the extracted entry: {error}"))?;
        written += allowed as u64;
        if allowed < read {
            return Err(format!(
                "The 7z entry is larger than its declared {limit} bytes and was stopped."
            ));
        }
    }
    Ok(written)
}

#[derive(Debug)]
struct TempArchive {
    path: PathBuf,
}

impl TempArchive {
    fn create() -> Result<(Self, std::fs::File), String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let _ = nanos;
        let mut file = None;
        let mut path = PathBuf::new();
        for _ in 0..16 {
            let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let entropy: u64 = rand::random();
            path = std::env::temp_dir().join(format!(
                "duvy-7z-{}-{entropy:016x}-{counter}.tmp",
                std::process::id()
            ));
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(created) => {
                    file = Some(created);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "Could not create a temporary file for the 7z archive: {error}"
                    ));
                }
            }
        }
        let file = file.ok_or("Could not create a temporary file for the 7z archive.")?;
        Ok((Self { path }, file))
    }
}

impl Drop for TempArchive {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::io::Cursor;
    use std::pin::Pin;

    struct MemoryReader {
        bytes: Vec<u8>,
    }

    impl MemoryReader {
        fn new(bytes: Vec<u8>) -> Self {
            Self { bytes }
        }
    }

    impl RangeReader for MemoryReader {
        fn read_range<'a>(
            &'a self,
            start: u64,
            end: u64,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
            Box::pin(async move {
                let start = start as usize;
                if start >= self.bytes.len() {
                    return Ok(Vec::new());
                }
                let end = (end as usize).min(self.bytes.len() - 1);
                Ok(self.bytes[start..=end].to_vec())
            })
        }
    }

    /// Builds a real 7z archive with sevenz-rust's writer (the `compress`
    /// feature is on by default).
    fn build_7z(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = sevenz_rust::SevenZWriter::new(Cursor::new(Vec::new())).unwrap();
        for (name, data) in entries {
            let mut archive_entry = SevenZArchiveEntry::new();
            archive_entry.name = (*name).to_string();
            archive_entry.has_stream = true;
            writer
                .push_archive_entry(archive_entry, Some(Cursor::new(data.to_vec())))
                .unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn a_7z_archive_indexes_video_entries_as_extract_only() {
        let bytes = build_7z(&[
            ("Show/Show.S01E01.mkv", b"first episode"),
            ("Show/poster.jpg", b"image"),
            ("Show/Show.S01E02.mkv", b"second"),
        ]);
        let size = bytes.len() as u64;
        let reader = MemoryReader::new(bytes);

        let analysis = analyze_with(&reader, "archive-1", "Show.7z", size, None)
            .await
            .unwrap();

        assert_eq!(analysis.record.zip_file_id, "archive-1");
        assert_eq!(analysis.record.filename, "Show.7z");
        assert_eq!(analysis.record.archive_format, "7z");
        assert_eq!(analysis.record.total_entries, 3);
        assert_eq!(analysis.record.video_entries, 2);
        assert_eq!(analysis.record.skipped_entries, 0);
        assert_eq!(analysis.record.central_dir_offset, None);
        assert_eq!(analysis.record.last_error, None);

        assert_eq!(analysis.entries.len(), 2);
        let first = &analysis.entries[0];
        assert_eq!(first.path, "Show/Show.S01E01.mkv");
        assert_eq!(first.name, "Show.S01E01.mkv");
        assert_eq!(first.parsed.season, Some(1));
        assert_eq!(first.parsed.episode, Some(1));
        assert_eq!(first.compression_method, EXTRACT_ONLY_METHOD);
        assert_eq!(first.data_start_offset, 0);
        assert_eq!(first.local_header_offset, 0);
        assert_eq!(first.uncompressed_size, 13);
        assert_eq!(first.crc32, super::super::crc32(b"first episode"));
    }

    #[tokio::test]
    async fn a_named_7z_entry_extracts_in_sequence() {
        let bytes = build_7z(&[
            ("Show/Show.S01E01.mkv", b"first episode"),
            ("Show/Show.S01E02.mkv", b"second episode!"),
        ]);
        let size = bytes.len() as u64;
        let reader = MemoryReader::new(bytes);
        let analysis = analyze_with(&reader, "id", "Show.7z", size, None)
            .await
            .unwrap();
        let target = analysis
            .entries
            .iter()
            .find(|entry| entry.name == "Show.S01E02.mkv")
            .unwrap();

        let mut out = Vec::new();
        extract_entry_with(&reader, size, target, None, &mut out, &|| false)
            .await
            .unwrap();
        assert_eq!(out, b"second episode!");
    }

    #[tokio::test]
    async fn extraction_stops_at_the_declared_size() {
        let bytes = build_7z(&[("Show/Show.S01E01.mkv", b"first episode")]);
        let size = bytes.len() as u64;
        let reader = MemoryReader::new(bytes);
        let analysis = analyze_with(&reader, "id", "Show.7z", size, None)
            .await
            .unwrap();
        let mut limited = analysis.entries[0].clone();
        limited.uncompressed_size = 3;

        let mut out = Vec::new();
        let error = extract_entry_with(&reader, size, &limited, None, &mut out, &|| false)
            .await
            .unwrap_err();
        assert!(error.contains("declared"), "{error}");
        assert_eq!(out, b"fir");
    }

    #[tokio::test]
    async fn the_download_cap_and_empty_archives_are_refused() {
        let reader = MemoryReader::new(Vec::new());
        let too_big = download_archive(&reader, MAX_ARCHIVE_DOWNLOAD_BYTES + 1, &|| false)
            .await
            .unwrap_err();
        assert!(too_big.contains("download cap"), "{too_big}");
        let empty = download_archive(&reader, 0, &|| false).await.unwrap_err();
        assert!(empty.contains("empty"), "{empty}");
    }

    #[tokio::test]
    async fn a_non_7z_file_is_reported() {
        let bytes = vec![0u8; 64];
        let reader = MemoryReader::new(bytes.clone());
        let error = analyze_with(&reader, "id", "bad.7z", bytes.len() as u64, None)
            .await
            .unwrap_err();
        assert!(error.contains("7z"), "{error}");
    }

    #[test]
    fn path_sanitization_rejects_escapes_and_normalizes_separators() {
        assert_eq!(
            sanitize_entry_path("Season 01\\Show.S01E01.mkv").as_deref(),
            Some("Season 01/Show.S01E01.mkv")
        );
        assert_eq!(
            sanitize_entry_path("foo/./bar.mkv").as_deref(),
            Some("foo/bar.mkv")
        );
        for bad in [
            "../episode.mkv",
            "C:/episode.mkv",
            "Z:\\episode.mkv",
            "//unc/path.mkv",
            "/absolute.mkv",
            "foo/../../x.mkv",
            "",
            ".",
            "..",
        ] {
            assert_eq!(sanitize_entry_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn oversized_and_unsafe_entries_are_rejected() {
        let mut big = SevenZArchiveEntry::new();
        big.name = "Show/Show.S01E01.mkv".into();
        big.size = entry::MAX_ENTRY_SIZE_BYTES + 1;

        let mut unsafe_path = SevenZArchiveEntry::new();
        unsafe_path.name = "../Show.S01E02.mkv".into();
        unsafe_path.size = 10;

        let mut fine = SevenZArchiveEntry::new();
        fine.name = "Show/Show.S01E03.mkv".into();
        fine.size = 10;

        let (plans, rejected) = plan_entries(&[big, unsafe_path, fine]).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].path, "Show/Show.S01E03.mkv");
        assert_eq!(rejected.len(), 2);
        assert!(
            rejected
                .iter()
                .any(|entry| matches!(entry.reason, SkipReason::TooLarge(_)))
        );
        assert!(
            rejected
                .iter()
                .any(|entry| matches!(entry.reason, SkipReason::UnreadableName))
        );
    }

    #[test]
    fn password_errors_are_clear() {
        assert!(
            archive_error(sevenz_rust::Error::PasswordRequired, None).contains("password")
        );
        assert!(
            archive_error(
                sevenz_rust::Error::MaybeBadPassword(std::io::Error::other("bad")),
                Some("p")
            )
            .contains("incorrect")
        );
        assert!(
            archive_error(
                sevenz_rust::Error::MaybeBadPassword(std::io::Error::other("bad")),
                None
            )
            .contains("encrypted")
        );
    }
}
