//! Archive indexing: format detection, the ZIP analysis pipeline and the
//! entry model. P2 handles ZIP; the rest of the dispatcher is P3.
//!
//! Analysis never downloads an archive: it reads the tail, the central
//! directory and one 4 KiB local header per surviving video entry through a
//! [`RangeReader`], so the same pipeline works for Drive, direct links and
//! in-memory test fixtures.

pub(crate) mod entry;
pub(crate) mod zip;

use crate::AppState;
use crate::cloud::{drive, parse};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;

/// SlasshyVault parity: the EOCD lives in the last 128 KiB.
pub(crate) const MAX_TAIL_BYTES: u64 = 128 * 1024;
/// One local file header is 30 bytes plus its name and extra field.
pub(crate) const LOCAL_HEADER_BYTES: u64 = 4096;

const ZIP_MIME: &[&str] = &["application/zip", "application/x-zip-compressed"];

/// The command result for `cloud_archive_index`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudArchiveReport {
    pub archive_file_id: String,
    pub filename: String,
    pub entries: i64,
    pub video_entries: i64,
    pub indexed: i64,
    pub skipped: i64,
    pub message: String,
}

/// The facts kept in `cloud_zip_archives` for one archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ZipArchiveRecord {
    pub(crate) zip_file_id: String,
    pub(crate) filename: String,
    pub(crate) archive_format: String,
    pub(crate) file_size_bytes: Option<i64>,
    pub(crate) compression_type: Option<String>,
    pub(crate) central_dir_offset: Option<i64>,
    pub(crate) central_dir_size: Option<i64>,
    pub(crate) total_entries: i64,
    pub(crate) video_entries: i64,
    pub(crate) skipped_entries: i64,
    pub(crate) last_error: Option<String>,
    pub(crate) last_analyzed: i64,
}

/// One video entry, fully located inside the remote archive.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IndexedEntry {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) parsed: parse::ParsedMedia,
    pub(crate) compression_method: u16,
    pub(crate) local_header_offset: u64,
    pub(crate) data_start_offset: u64,
    pub(crate) compressed_size: u64,
    pub(crate) uncompressed_size: u64,
    pub(crate) crc32: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ArchiveAnalysis {
    pub(crate) record: ZipArchiveRecord,
    pub(crate) entries: Vec<IndexedEntry>,
    pub(crate) skipped: Vec<entry::RejectedEntry>,
}

/// Byte ranges from wherever the archive lives.
pub(crate) trait RangeReader {
    fn read_range<'a>(
        &'a self,
        start: u64,
        end: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + 'a>>;
}

/// A Drive file read through the authenticated range endpoint.
pub(crate) struct DriveReader<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) file_id: &'a str,
}

impl RangeReader for DriveReader<'_> {
    fn read_range<'a>(
        &'a self,
        start: u64,
        end: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
        Box::pin(async move { drive::range_bytes(self.state, self.file_id, start, end).await })
    }
}

/// Whether a Drive file is a ZIP this phase can index.
pub(crate) fn is_zip_file(file: &drive::DriveFile) -> bool {
    let ext = file
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    ext == "zip" || ZIP_MIME.contains(&file.mime_type.as_str())
}

/// Opens a Drive archive by ranges and analyzes it.
pub(crate) async fn analyze_zip(
    state: &AppState,
    file: &drive::DriveFile,
) -> Result<ArchiveAnalysis, String> {
    let file_size = file
        .size
        .ok_or_else(|| "Google Drive did not report the archive size.".to_string())?;
    let reader = DriveReader {
        state,
        file_id: &file.id,
    };
    analyze_with(&file.id, &file.name, file_size, &reader).await
}

/// The whole remote analysis, independent of where the bytes come from.
pub(crate) async fn analyze_with<R: RangeReader>(
    file_id: &str,
    filename: &str,
    file_size: u64,
    reader: &R,
) -> Result<ArchiveAnalysis, String> {
    if file_size == 0 {
        return Err("The archive is empty.".into());
    }

    let tail_len = file_size.min(MAX_TAIL_BYTES);
    let tail_start = file_size - tail_len;
    let tail = reader
        .read_range(tail_start, file_size - 1)
        .await
        .map_err(|error| format!("Could not read the archive tail: {error}"))?;
    let eocd = zip::find_eocd(&tail, tail_start).map_err(|error| error.to_string())?;

    if eocd.cd_size > entry::MAX_CENTRAL_DIRECTORY_BYTES {
        return Err(zip::ZipError::CentralDirectoryTooLarge {
            size: eocd.cd_size,
            max: entry::MAX_CENTRAL_DIRECTORY_BYTES,
        }
        .to_string());
    }

    let central_directory = if eocd.cd_size == 0 {
        Vec::new()
    } else {
        let cd_end = eocd
            .cd_offset
            .checked_add(eocd.cd_size)
            .and_then(|value| value.checked_sub(1))
            .ok_or_else(|| zip::ZipError::CorruptedArchive.to_string())?;
        if cd_end >= file_size {
            return Err(zip::ZipError::CorruptedArchive.to_string());
        }
        reader
            .read_range(eocd.cd_offset, cd_end)
            .await
            .map_err(|error| format!("Could not read the central directory: {error}"))?
    };

    let parsed = zip::parse_central_directory(&central_directory, eocd.cd_offset)
        .map_err(|error| error.to_string())?;
    if parsed.len() > entry::MAX_ENTRIES {
        return Err(zip::ZipError::TooManyEntries {
            count: parsed.len(),
            max: entry::MAX_ENTRIES,
        }
        .to_string());
    }

    let (plans, mut skipped) = entry::plan_entries(&parsed);
    let compression = entry::compression_type(plans.iter().map(|plan| plan.compression_method));

    let mut indexed = Vec::new();
    let last_byte = file_size - 1;
    for plan in plans {
        if plan.local_header_offset >= file_size {
            skipped.push(entry::RejectedEntry {
                path: plan.path,
                reason: entry::SkipReason::LocalHeader(
                    "the header starts past the end of the file".into(),
                ),
            });
            continue;
        }
        let header_end = plan
            .local_header_offset
            .saturating_add(LOCAL_HEADER_BYTES - 1)
            .min(last_byte);
        let header = match reader.read_range(plan.local_header_offset, header_end).await {
            Ok(header) => header,
            Err(error) => {
                skipped.push(entry::RejectedEntry {
                    path: plan.path,
                    reason: entry::SkipReason::LocalHeader(error),
                });
                continue;
            }
        };
        let local = match zip::parse_local_file_header(&header, plan.local_header_offset) {
            Ok(local) => local,
            Err(error) => {
                skipped.push(entry::RejectedEntry {
                    path: plan.path,
                    reason: entry::SkipReason::LocalHeader(error.to_string()),
                });
                continue;
            }
        };

        let Some(parsed_media) = parse::parse_file_name(&plan.name) else {
            skipped.push(entry::RejectedEntry {
                path: plan.path,
                reason: entry::SkipReason::UnreadableName,
            });
            continue;
        };
        if parsed_media.kind == parse::MediaKind::Episode && !parsed_media.is_indexable_episode() {
            skipped.push(entry::RejectedEntry {
                path: plan.path,
                reason: entry::SkipReason::NotAnEpisode,
            });
            continue;
        }

        indexed.push(IndexedEntry {
            path: plan.path,
            name: plan.name,
            parsed: parsed_media,
            compression_method: plan.compression_method,
            local_header_offset: plan.local_header_offset,
            data_start_offset: local.data_start_offset,
            compressed_size: plan.compressed_size,
            uncompressed_size: plan.uncompressed_size,
            crc32: plan.crc32,
        });
    }

    let record = ZipArchiveRecord {
        zip_file_id: file_id.to_string(),
        filename: filename.to_string(),
        archive_format: "zip".into(),
        file_size_bytes: Some(file_size.min(i64::MAX as u64) as i64),
        compression_type: Some(compression.as_str().to_string()),
        central_dir_offset: Some(eocd.cd_offset.min(i64::MAX as u64) as i64),
        central_dir_size: Some(eocd.cd_size.min(i64::MAX as u64) as i64),
        total_entries: parsed.len().min(i64::MAX as usize) as i64,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal ZIP: local headers and data, then the central directory, then
    /// the EOCD. Only the metadata is real, which is all the parser reads.
    pub(crate) struct ZipBuilder {
        entries: Vec<(String, u16, u16, u64, Vec<u8>)>,
    }

    impl ZipBuilder {
        fn new() -> Self {
            Self { entries: Vec::new() }
        }

        fn add(mut self, name: &str, method: u16, flags: u16, data: &[u8]) -> Self {
            self.entries.push((
                name.to_string(),
                method,
                flags,
                data.len() as u64,
                data.to_vec(),
            ));
            self
        }

        fn build(self) -> Vec<u8> {
            let mut out = Vec::new();
            let mut offsets = Vec::new();
            for (name, method, flags, size, data) in &self.entries {
                offsets.push(out.len() as u32);
                out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
                out.extend_from_slice(&20u16.to_le_bytes());
                out.extend_from_slice(&flags.to_le_bytes());
                out.extend_from_slice(&method.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0x1234_5678u32.to_le_bytes());
                out.extend_from_slice(&(*size as u32).to_le_bytes());
                out.extend_from_slice(&(*size as u32).to_le_bytes());
                out.extend_from_slice(&(name.len() as u16).to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(name.as_bytes());
                out.extend_from_slice(data);
            }
            let cd_offset = out.len() as u32;
            for (index, (name, method, flags, size, _)) in self.entries.iter().enumerate() {
                out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
                out.extend_from_slice(&20u16.to_le_bytes());
                out.extend_from_slice(&20u16.to_le_bytes());
                out.extend_from_slice(&flags.to_le_bytes());
                out.extend_from_slice(&method.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0x1234_5678u32.to_le_bytes());
                out.extend_from_slice(&(*size as u32).to_le_bytes());
                out.extend_from_slice(&(*size as u32).to_le_bytes());
                out.extend_from_slice(&(name.len() as u16).to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&offsets[index].to_le_bytes());
                out.extend_from_slice(name.as_bytes());
            }
            let cd_size = out.len() as u32 - cd_offset;
            out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
            out.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
            out.extend_from_slice(&cd_size.to_le_bytes());
            out.extend_from_slice(&cd_offset.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out
        }
    }

    /// Serves a fixture and remembers which ranges were asked for.
    struct MemoryReader {
        bytes: Vec<u8>,
        requests: std::sync::Mutex<Vec<(u64, u64)>>,
    }

    impl MemoryReader {
        fn new(bytes: Vec<u8>) -> Self {
            Self {
                bytes,
                requests: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn requests(&self) -> Vec<(u64, u64)> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl RangeReader for MemoryReader {
        fn read_range<'a>(
            &'a self,
            start: u64,
            end: u64,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
            self.requests.lock().unwrap().push((start, end));
            let slice = self
                .bytes
                .get(start as usize..=(end as usize).min(self.bytes.len().saturating_sub(1)))
                .map(<[u8]>::to_vec);
            Box::pin(async move { slice.ok_or_else(|| "range outside the fixture".to_string()) })
        }
    }

    #[tokio::test]
    async fn a_small_zip_analyzes_into_video_entries_with_data_offsets() {
        let bytes = ZipBuilder::new()
            .add("Show/Show.S01E01.mkv", entry::METHOD_STORE, 0, b"first episode")
            .add("Show/poster.jpg", entry::METHOD_DEFLATE, 0, b"image")
            .add("Show/Show.S01E02.mkv", entry::METHOD_DEFLATE, 0, b"second")
            .build();
        let size = bytes.len() as u64;
        let reader = MemoryReader::new(bytes);

        let analysis = analyze_with("archive-1", "Show.zip", size, &reader)
            .await
            .unwrap();

        assert_eq!(analysis.record.zip_file_id, "archive-1");
        assert_eq!(analysis.record.filename, "Show.zip");
        assert_eq!(analysis.record.archive_format, "zip");
        assert_eq!(analysis.record.total_entries, 3);
        assert_eq!(analysis.record.video_entries, 2);
        assert_eq!(analysis.record.skipped_entries, 0);
        assert_eq!(analysis.record.compression_type.as_deref(), Some("mixed"));
        assert!(analysis.record.central_dir_offset.unwrap() > 0);
        assert!(analysis.record.central_dir_size.unwrap() > 0);
        assert_eq!(analysis.record.last_error, None);

        assert_eq!(analysis.entries.len(), 2);
        let first = &analysis.entries[0];
        assert_eq!(first.path, "Show/Show.S01E01.mkv");
        assert_eq!(first.name, "Show.S01E01.mkv");
        assert_eq!(first.parsed.season, Some(1));
        assert_eq!(first.parsed.episode, Some(1));
        // 30-byte local header + its stored name (the full path), then payload.
        assert_eq!(first.data_start_offset, 30 + first.path.len() as u64);
        assert_eq!(first.uncompressed_size, 13);
        assert_eq!(first.crc32, 0x1234_5678);

        // Tail, central directory, then one local header per video entry.
        let requests = reader.requests();
        assert_eq!(requests.len(), 4, "{requests:?}");
        assert_eq!(requests[0], (0, size - 1), "the tail of a tiny file is all of it");
    }

    #[tokio::test]
    async fn encrypted_and_unsupported_entries_are_skipped_with_reasons() {
        let bytes = ZipBuilder::new()
            .add("Show/Show.S01E01.mkv", entry::METHOD_STORE, 1, b"locked")
            .add("Show/Show.S01E02.mkv", 99, 0, b"weird")
            .add("Show/Show.S01E03.mkv", entry::METHOD_DEFLATE, 0, b"good")
            .build();
        let size = bytes.len() as u64;
        let analysis = analyze_with("id", "a.zip", size, &MemoryReader::new(bytes))
            .await
            .unwrap();

        assert_eq!(analysis.entries.len(), 1);
        assert_eq!(analysis.entries[0].path, "Show/Show.S01E03.mkv");
        assert_eq!(analysis.record.skipped_entries, 2);
        let error = analysis.record.last_error.unwrap();
        assert!(error.contains("encrypted entry"), "{error}");
        assert!(error.contains("method 99"), "{error}");
    }

    #[tokio::test]
    async fn an_empty_zip_has_no_entries() {
        let bytes = ZipBuilder::new().build();
        let size = bytes.len() as u64;
        let analysis = analyze_with("id", "empty.zip", size, &MemoryReader::new(bytes))
            .await
            .unwrap();
        assert_eq!(analysis.record.total_entries, 0);
        assert_eq!(analysis.record.video_entries, 0);
        assert!(analysis.entries.is_empty());
    }

    #[tokio::test]
    async fn a_missing_eocd_is_reported() {
        let bytes = vec![0u8; 64];
        let size = bytes.len() as u64;
        let error = analyze_with("id", "bad.zip", size, &MemoryReader::new(bytes))
            .await
            .unwrap_err();
        assert!(error.contains("ZIP"), "{error}");
    }

    #[test]
    fn zip_files_are_recognized_by_extension_or_mime() {
        let file = |name: &str, mime: &str| drive::DriveFile {
            id: "f".into(),
            name: name.into(),
            mime_type: mime.into(),
            ..drive::DriveFile::default()
        };
        assert!(is_zip_file(&file("Show.ZIP", "")));
        assert!(is_zip_file(&file("download", "application/zip")));
        assert!(!is_zip_file(&file("Show.rar", "application/vnd.rar")));
        assert!(!is_zip_file(&file("Movie.mkv", "video/x-matroska")));
    }
}
