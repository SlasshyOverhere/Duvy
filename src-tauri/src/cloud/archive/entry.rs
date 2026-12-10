//! Archive entry model: the P2 caps, the video filter and the skip reasons.
//!
//! One place decides what an archive entry has to be before Cloud indexes it,
//! so every archive format shares the same policy.

use super::zip::ZipEntry;

/// Parity caps with SlasshyVault.
pub(crate) const MAX_ENTRIES: usize = 10_000;
pub(crate) const MAX_CENTRAL_DIRECTORY_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_ENTRY_SIZE_BYTES: u64 = 50 * 1024 * 1024 * 1024;

/// P2 only plays stored and deflated entries; everything else is named in the
/// skip reason and left for the format dispatcher in P3.
pub(crate) const SUPPORTED_METHODS: &[u16] = &[0, 8];

pub(crate) const METHOD_STORE: u16 = 0;
pub(crate) const METHOD_DEFLATE: u16 = 8;

/// Why one entry was not indexed. Every variant has a user-facing message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SkipReason {
    Encrypted,
    UnsupportedMethod(u16),
    TooLarge(u64),
    UnreadableName,
    NotAnEpisode,
    LocalHeader(String),
}

impl SkipReason {
    pub(crate) fn message(&self) -> String {
        match self {
            SkipReason::Encrypted => "encrypted entry".to_string(),
            SkipReason::UnsupportedMethod(method) => {
                format!("unsupported compression method {method}")
            }
            SkipReason::TooLarge(size) => format!(
                "entry is {size} bytes, over the {} GiB cap",
                MAX_ENTRY_SIZE_BYTES / (1024 * 1024 * 1024)
            ),
            SkipReason::UnreadableName => "could not read a title from the entry name".to_string(),
            SkipReason::NotAnEpisode => {
                "could not read a season and episode from the entry name".to_string()
            }
            SkipReason::LocalHeader(error) => format!("could not read the local header: {error}"),
        }
    }

    /// The grouping key for the per-archive error summary.
    fn summary_key(&self) -> String {
        match self {
            SkipReason::UnsupportedMethod(method) => {
                format!("unsupported compression method {method}")
            }
            other => other.message(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RejectedEntry {
    pub(crate) path: String,
    pub(crate) reason: SkipReason,
}

/// A central-directory entry that survived the caps and the method filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntryPlan {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) compression_method: u16,
    pub(crate) compressed_size: u64,
    pub(crate) uncompressed_size: u64,
    pub(crate) local_header_offset: u64,
    pub(crate) crc32: u32,
}

/// The archive's overall compression shape, for the `cloud_zip_archives` row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum CompressionType {
    #[default]
    Store,
    Deflate,
    Mixed,
    Other,
}

impl CompressionType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            CompressionType::Store => "store",
            CompressionType::Deflate => "deflate",
            CompressionType::Mixed => "mixed",
            CompressionType::Other => "other",
        }
    }
}

pub(crate) fn compression_type(methods: impl Iterator<Item = u16>) -> CompressionType {
    let mut store = false;
    let mut deflate = false;
    let mut other = false;
    for method in methods {
        match method {
            METHOD_STORE => store = true,
            METHOD_DEFLATE => deflate = true,
            _ => other = true,
        }
    }
    match (store, deflate, other) {
        (_, _, true) => CompressionType::Other,
        (true, true, false) => CompressionType::Mixed,
        (false, true, false) => CompressionType::Deflate,
        _ => CompressionType::Store,
    }
}

/// The last path segment, which is what title parsing reads.
pub(crate) fn entry_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether an entry path has a video extension. Directory-only paths and
/// non-video files are filtered out without counting as skips.
pub(crate) fn is_video_path(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    crate::cloud::scan::VIDEO_EXT.contains(&ext.as_str())
}

/// Applies the caps, the encryption check and the P2 method filter to the
/// central directory. Non-video and directory entries are dropped silently;
/// video entries that cannot be indexed are returned with their reason.
pub(crate) fn plan_entries(entries: &[ZipEntry]) -> (Vec<EntryPlan>, Vec<RejectedEntry>) {
    let mut plans = Vec::new();
    let mut rejected = Vec::new();

    for entry in entries {
        if entry.is_directory || !is_video_path(&entry.filename) {
            continue;
        }
        let mut reject = |reason: SkipReason| {
            rejected.push(RejectedEntry {
                path: entry.filename.clone(),
                reason,
            });
        };
        if entry.is_encrypted {
            reject(SkipReason::Encrypted);
            continue;
        }
        if entry.uncompressed_size > MAX_ENTRY_SIZE_BYTES {
            reject(SkipReason::TooLarge(entry.uncompressed_size));
            continue;
        }
        if !SUPPORTED_METHODS.contains(&entry.compression_method) {
            reject(SkipReason::UnsupportedMethod(entry.compression_method));
            continue;
        }
        plans.push(EntryPlan {
            path: entry.filename.clone(),
            name: entry_name(&entry.filename).to_string(),
            compression_method: entry.compression_method,
            compressed_size: entry.compressed_size,
            uncompressed_size: entry.uncompressed_size,
            local_header_offset: entry.local_header_offset,
            crc32: entry.crc32,
        });
    }

    (plans, rejected)
}

/// "3 entries skipped: encrypted entry (2), unsupported compression method 99"
pub(crate) fn skip_summary(rejected: &[RejectedEntry]) -> Option<String> {
    if rejected.is_empty() {
        return None;
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    for entry in rejected {
        let key = entry.reason.summary_key();
        match counts.iter_mut().find(|(message, _)| *message == key) {
            Some((_, count)) => *count += 1,
            None => counts.push((key, 1)),
        }
    }
    let detail = counts
        .into_iter()
        .map(|(message, count)| {
            if count > 1 {
                format!("{message} ({count})")
            } else {
                message
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("{} entries skipped: {detail}", rejected.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, method: u16) -> ZipEntry {
        ZipEntry {
            filename: name.into(),
            compression_method: method,
            compressed_size: 100,
            uncompressed_size: 200,
            local_header_offset: 10,
            crc32: 7,
            is_encrypted: false,
            is_directory: false,
        }
    }

    #[test]
    fn video_paths_are_recognized_by_extension() {
        assert!(is_video_path("Show/S01E01.mkv"));
        assert!(is_video_path("movie.MP4"));
        assert!(is_video_path("a.b.c.webm"));
        assert!(!is_video_path("Show/poster.jpg"));
        assert!(!is_video_path("Show/readme"));
        assert!(!is_video_path("Show/"));
    }

    #[test]
    fn only_video_entries_are_planned() {
        let entries = vec![
            entry("Show/S01E01.mkv", METHOD_STORE),
            entry("Show/poster.jpg", METHOD_DEFLATE),
            ZipEntry {
                is_directory: true,
                filename: "Show/Season 1/".into(),
                ..entry("Show/Season 1/", METHOD_STORE)
            },
            entry("Show/S01E02.mkv", METHOD_DEFLATE),
        ];
        let (plans, rejected) = plan_entries(&entries);
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].path, "Show/S01E01.mkv");
        assert_eq!(plans[0].name, "S01E01.mkv");
        assert_eq!(plans[1].compression_method, METHOD_DEFLATE);
        assert!(rejected.is_empty());
    }

    #[test]
    fn encrypted_unsupported_and_oversized_entries_are_rejected_with_reasons() {
        let big = ZipEntry {
            uncompressed_size: MAX_ENTRY_SIZE_BYTES + 1,
            ..entry("Show/big.mkv", METHOD_STORE)
        };
        let encrypted = ZipEntry {
            is_encrypted: true,
            ..entry("Show/locked.mkv", METHOD_STORE)
        };
        let entries = vec![
            encrypted,
            entry("Show/video.mkv", 99),
            big,
            entry("Show/ok.mkv", METHOD_DEFLATE),
        ];
        let (plans, rejected) = plan_entries(&entries);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].path, "Show/ok.mkv");
        assert_eq!(rejected.len(), 3);
        assert_eq!(rejected[0].reason, SkipReason::Encrypted);
        assert_eq!(rejected[1].reason, SkipReason::UnsupportedMethod(99));
        assert!(matches!(rejected[2].reason, SkipReason::TooLarge(_)));
        assert!(rejected[1].reason.message().contains("99"));
    }

    #[test]
    fn compression_type_describes_the_video_set() {
        assert_eq!(compression_type([].into_iter()), CompressionType::Store);
        assert_eq!(
            compression_type([METHOD_STORE, METHOD_STORE].into_iter()),
            CompressionType::Store
        );
        assert_eq!(
            compression_type([METHOD_DEFLATE].into_iter()),
            CompressionType::Deflate
        );
        assert_eq!(
            compression_type([METHOD_STORE, METHOD_DEFLATE].into_iter()),
            CompressionType::Mixed
        );
        assert_eq!(
            compression_type([METHOD_STORE, 99].into_iter()),
            CompressionType::Other
        );
        assert_eq!(CompressionType::Mixed.as_str(), "mixed");
    }

    #[test]
    fn the_skip_summary_groups_reasons() {
        let rejected = vec![
            RejectedEntry {
                path: "a.mkv".into(),
                reason: SkipReason::Encrypted,
            },
            RejectedEntry {
                path: "b.mkv".into(),
                reason: SkipReason::Encrypted,
            },
            RejectedEntry {
                path: "c.mkv".into(),
                reason: SkipReason::UnsupportedMethod(99),
            },
        ];
        let summary = skip_summary(&rejected).unwrap();
        assert!(summary.starts_with("3 entries skipped:"), "{summary}");
        assert!(summary.contains("encrypted entry (2)"), "{summary}");
        assert!(summary.contains("unsupported compression method 99"), "{summary}");
        assert_eq!(skip_summary(&[]), None);
    }
}
