//! ZIP / ZIP64 structure parsing over an arbitrary byte range.
//!
//! Ported from SlasshyVault's `zip_parser.rs` (MIT, same author). The parser
//! only reads bytes it is given: the caller decides which ranges to fetch, so
//! the same code serves Drive archives, direct links and local fixtures.

use std::fmt;
use std::path::{Component, Path};

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_EOCD_SIGNATURE: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const CENTRAL_DIRECTORY_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_FILE_HEADER_SIGNATURE: u32 = 0x0403_4b50;
const ZIP64_EXTRA_FIELD_ID: u16 = 0x0001;
const EOCD_MIN_SIZE: usize = 22;
const CENTRAL_DIRECTORY_FIXED_SIZE: usize = 46;
const LOCAL_FILE_HEADER_FIXED_SIZE: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EocdRecord {
    /// Absolute offset of the EOCD signature.
    pub(crate) offset: u64,
    pub(crate) cd_offset: u64,
    pub(crate) cd_size: u64,
    pub(crate) cd_entries_total: u64,
    pub(crate) is_zip64: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ZipEntry {
    pub(crate) filename: String,
    pub(crate) compression_method: u16,
    pub(crate) compressed_size: u64,
    pub(crate) uncompressed_size: u64,
    pub(crate) local_header_offset: u64,
    pub(crate) crc32: u32,
    pub(crate) is_encrypted: bool,
    pub(crate) is_directory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalFileHeaderInfo {
    pub(crate) data_start_offset: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Zip64Extra {
    pub(crate) uncompressed_size: Option<u64>,
    pub(crate) compressed_size: Option<u64>,
    pub(crate) local_header_offset: Option<u64>,
}

/// Every parser failure has a message the UI can show as-is.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ZipError {
    NotAValidZip,
    EocdNotFound,
    CorruptedArchive,
    Zip64ParsingError,
    InvalidPath,
    PathTraversalAttempt,
    InvalidUtf8Filename,
    EncryptedEntry,
    UnsupportedCompressionMethod(u16),
    CentralDirectoryTooLarge { size: u64, max: u64 },
    TooManyEntries { count: usize, max: usize },
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::NotAValidZip => write!(f, "This file is not a valid ZIP archive"),
            ZipError::EocdNotFound => write!(f, "Could not find the ZIP directory structure"),
            ZipError::CorruptedArchive => write!(f, "ZIP archive is truncated or corrupted"),
            ZipError::Zip64ParsingError => write!(f, "ZIP64 metadata is missing or incomplete"),
            ZipError::InvalidPath => write!(f, "ZIP contains an invalid path"),
            ZipError::PathTraversalAttempt => write!(f, "ZIP contains a path traversal attempt"),
            ZipError::InvalidUtf8Filename => write!(f, "ZIP contains an invalid UTF-8 filename"),
            ZipError::EncryptedEntry => write!(f, "ZIP entry uses unsupported encryption"),
            ZipError::UnsupportedCompressionMethod(method) => {
                write!(f, "ZIP entry uses unsupported compression method {method}")
            }
            ZipError::CentralDirectoryTooLarge { size, max } => write!(
                f,
                "Central directory too large: {size} bytes exceeds limit of {max} bytes"
            ),
            ZipError::TooManyEntries { count, max } => {
                write!(f, "Too many ZIP entries: {count} exceeds limit of {max}")
            }
        }
    }
}

impl std::error::Error for ZipError {}

/// Finds the end-of-central-directory record in a tail buffer that starts at
/// `buffer_base_offset` in the file.
pub(crate) fn find_eocd(data: &[u8], buffer_base_offset: u64) -> Result<EocdRecord, ZipError> {
    if data.len() < EOCD_MIN_SIZE {
        return Err(ZipError::EocdNotFound);
    }

    let mut idx = data.len() - EOCD_MIN_SIZE;
    loop {
        if read_u32(data, idx)? == EOCD_SIGNATURE {
            let entries_total = read_u16(data, idx + 10)? as u64;
            let cd_size_32 = read_u32(data, idx + 12)? as u64;
            let cd_offset_32 = read_u32(data, idx + 16)? as u64;
            let comment_length = read_u16(data, idx + 20)? as usize;

            if idx + EOCD_MIN_SIZE + comment_length > data.len() {
                return Err(ZipError::CorruptedArchive);
            }

            let eocd_offset = buffer_base_offset + idx as u64;
            let needs_zip64 = entries_total == u16::MAX as u64
                || cd_size_32 == u32::MAX as u64
                || cd_offset_32 == u32::MAX as u64;

            if !needs_zip64 {
                return Ok(EocdRecord {
                    offset: eocd_offset,
                    cd_offset: cd_offset_32,
                    cd_size: cd_size_32,
                    cd_entries_total: entries_total,
                    is_zip64: false,
                });
            }

            if idx < 20 || read_u32(data, idx - 20)? != ZIP64_LOCATOR_SIGNATURE {
                return Err(ZipError::Zip64ParsingError);
            }

            let zip64_eocd_offset = read_u64(data, idx - 12)?;
            if zip64_eocd_offset < buffer_base_offset {
                return Err(ZipError::Zip64ParsingError);
            }

            let relative_offset = (zip64_eocd_offset - buffer_base_offset) as usize;
            if read_u32(data, relative_offset)? != ZIP64_EOCD_SIGNATURE {
                return Err(ZipError::Zip64ParsingError);
            }

            let record_size = read_u64(data, relative_offset + 4)? as usize;
            let Some(required) = relative_offset
                .checked_add(12)
                .and_then(|at| at.checked_add(record_size))
            else {
                return Err(ZipError::Zip64ParsingError);
            };
            if required > data.len() {
                return Err(ZipError::Zip64ParsingError);
            }

            return Ok(EocdRecord {
                offset: eocd_offset,
                cd_offset: read_u64(data, relative_offset + 48)?,
                cd_size: read_u64(data, relative_offset + 40)?,
                cd_entries_total: read_u64(data, relative_offset + 32)?,
                is_zip64: true,
            });
        }

        if idx == 0 {
            break;
        }
        idx -= 1;
    }

    Err(ZipError::EocdNotFound)
}

/// Parses the central directory into entries, sanitizing every path.
pub(crate) fn parse_central_directory(
    cd_data: &[u8],
    _base_offset: u64,
) -> Result<Vec<ZipEntry>, ZipError> {
    let mut entries = Vec::new();
    let mut cursor = 0usize;

    while cursor < cd_data.len() {
        if cursor + CENTRAL_DIRECTORY_FIXED_SIZE > cd_data.len() {
            return Err(ZipError::CorruptedArchive);
        }

        if read_u32(cd_data, cursor)? != CENTRAL_DIRECTORY_SIGNATURE {
            return Err(ZipError::CorruptedArchive);
        }

        let flags = read_u16(cd_data, cursor + 8)?;
        let compression_method = read_u16(cd_data, cursor + 10)?;
        let crc32 = read_u32(cd_data, cursor + 16)?;
        let compressed_size_32 = read_u32(cd_data, cursor + 20)? as u64;
        let uncompressed_size_32 = read_u32(cd_data, cursor + 24)? as u64;
        let file_name_length = read_u16(cd_data, cursor + 28)? as usize;
        let extra_field_length = read_u16(cd_data, cursor + 30)? as usize;
        let file_comment_length = read_u16(cd_data, cursor + 32)? as usize;
        let local_header_offset_32 = read_u32(cd_data, cursor + 42)? as u64;

        let total_length = CENTRAL_DIRECTORY_FIXED_SIZE
            + file_name_length
            + extra_field_length
            + file_comment_length;
        if cursor + total_length > cd_data.len() {
            return Err(ZipError::CorruptedArchive);
        }

        let filename_start = cursor + CENTRAL_DIRECTORY_FIXED_SIZE;
        let filename_end = filename_start + file_name_length;
        let filename_bytes = &cd_data[filename_start..filename_end];
        let raw_filename =
            std::str::from_utf8(filename_bytes).map_err(|_| ZipError::InvalidUtf8Filename)?;
        let filename = sanitize_zip_entry_path(raw_filename)?;

        let extra_start = filename_end;
        let extra_end = extra_start + extra_field_length;
        let extra = &cd_data[extra_start..extra_end];

        let needs_uncompressed = uncompressed_size_32 == u32::MAX as u64;
        let needs_compressed = compressed_size_32 == u32::MAX as u64;
        let needs_offset = local_header_offset_32 == u32::MAX as u64;
        let zip64 = if needs_uncompressed || needs_compressed || needs_offset {
            parse_zip64_extra(extra, needs_uncompressed, needs_compressed, needs_offset)?
        } else {
            Zip64Extra::default()
        };

        let compressed_size = zip64.compressed_size.unwrap_or(compressed_size_32);
        let uncompressed_size = zip64.uncompressed_size.unwrap_or(uncompressed_size_32);
        let local_header_offset = zip64.local_header_offset.unwrap_or(local_header_offset_32);
        let is_directory = filename.ends_with('/');

        entries.push(ZipEntry {
            filename,
            compression_method,
            compressed_size,
            uncompressed_size,
            local_header_offset,
            crc32,
            is_encrypted: (flags & 0x0001) != 0,
            is_directory,
        });
        // Abort inside the loop: the central directory is already bounded,
        // but millions of tiny entries must not materialize first.
        if entries.len() > crate::cloud::archive::entry::MAX_ENTRIES {
            return Err(ZipError::TooManyEntries {
                count: entries.len(),
                max: crate::cloud::archive::entry::MAX_ENTRIES,
            });
        }

        cursor += total_length;
    }

    Ok(entries)
}

pub(crate) fn parse_zip64_extra(
    extra_data: &[u8],
    need_uncompressed: bool,
    need_compressed: bool,
    need_offset: bool,
) -> Result<Zip64Extra, ZipError> {
    let mut cursor = 0usize;

    while cursor + 4 <= extra_data.len() {
        let header_id = read_u16(extra_data, cursor)?;
        let data_size = read_u16(extra_data, cursor + 2)? as usize;
        cursor += 4;

        if cursor + data_size > extra_data.len() {
            return Err(ZipError::Zip64ParsingError);
        }

        if header_id == ZIP64_EXTRA_FIELD_ID {
            let mut field_cursor = cursor;
            let mut zip64 = Zip64Extra::default();

            if need_uncompressed {
                zip64.uncompressed_size = Some(read_u64(extra_data, field_cursor)?);
                field_cursor += 8;
            }
            if need_compressed {
                zip64.compressed_size = Some(read_u64(extra_data, field_cursor)?);
                field_cursor += 8;
            }
            if need_offset {
                zip64.local_header_offset = Some(read_u64(extra_data, field_cursor)?);
            }

            if need_uncompressed && zip64.uncompressed_size.is_none() {
                return Err(ZipError::Zip64ParsingError);
            }
            if need_compressed && zip64.compressed_size.is_none() {
                return Err(ZipError::Zip64ParsingError);
            }
            if need_offset && zip64.local_header_offset.is_none() {
                return Err(ZipError::Zip64ParsingError);
            }

            return Ok(zip64);
        }

        cursor += data_size;
    }

    Err(ZipError::Zip64ParsingError)
}

/// Sanitizes a ZIP entry path: rejects absolute paths, Windows drive letters,
/// UNC prefixes and `..` components, and normalizes separators to `/`.
pub(crate) fn sanitize_zip_entry_path(filename: &str) -> Result<String, ZipError> {
    if filename.is_empty() {
        return Err(ZipError::InvalidPath);
    }

    let normalized = filename.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(ZipError::InvalidPath);
    }

    if normalized.len() > 1 && normalized.as_bytes()[1] == b':' {
        return Err(ZipError::InvalidPath);
    }

    let mut clean_parts = Vec::new();
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => {
                let part = part.to_string_lossy();
                if part.is_empty() {
                    continue;
                }
                clean_parts.push(part.to_string());
            }
            Component::CurDir => {}
            Component::ParentDir => return Err(ZipError::PathTraversalAttempt),
            Component::RootDir | Component::Prefix(_) => return Err(ZipError::InvalidPath),
        }
    }

    if clean_parts.is_empty() {
        return Err(ZipError::InvalidPath);
    }

    let trailing_slash = normalized.ends_with('/');
    let mut sanitized = clean_parts.join("/");
    if trailing_slash {
        sanitized.push('/');
    }
    Ok(sanitized)
}

pub(crate) fn parse_local_file_header(
    header_data: &[u8],
    local_header_offset: u64,
) -> Result<LocalFileHeaderInfo, ZipError> {
    if header_data.len() < LOCAL_FILE_HEADER_FIXED_SIZE {
        return Err(ZipError::CorruptedArchive);
    }

    if read_u32(header_data, 0)? != LOCAL_FILE_HEADER_SIGNATURE {
        return Err(ZipError::NotAValidZip);
    }

    let file_name_length = read_u16(header_data, 26)? as u64;
    let extra_field_length = read_u16(header_data, 28)? as u64;

    Ok(LocalFileHeaderInfo {
        data_start_offset: local_header_offset
            + LOCAL_FILE_HEADER_FIXED_SIZE as u64
            + file_name_length
            + extra_field_length,
    })
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, ZipError> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or(ZipError::CorruptedArchive)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, ZipError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or(ZipError::CorruptedArchive)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64, ZipError> {
    let bytes = data
        .get(offset..offset + 8)
        .ok_or(ZipError::CorruptedArchive)?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_rejects_path_traversal() {
        assert!(sanitize_zip_entry_path("../episode.mkv").is_err());
        assert!(sanitize_zip_entry_path("C:/episode.mkv").is_err());
        assert!(sanitize_zip_entry_path("foo/../../episode.mkv").is_err());
        assert!(sanitize_zip_entry_path("foo/..\\bar/episode.mkv").is_err());
        assert!(sanitize_zip_entry_path("/absolute/path.mkv").is_err());
        assert!(sanitize_zip_entry_path("//unc/path.mkv").is_err());
        assert!(sanitize_zip_entry_path("").is_err());
        assert!(sanitize_zip_entry_path("foo/./../bar.mkv").is_err());
        assert!(sanitize_zip_entry_path("foo/..").is_err());
        assert!(sanitize_zip_entry_path("..").is_err());
        assert!(sanitize_zip_entry_path("/").is_err());
        assert!(sanitize_zip_entry_path(".").is_err());
        assert!(sanitize_zip_entry_path("d:/file.txt").is_err());
        assert!(sanitize_zip_entry_path("Z:/file.txt").is_err());
        assert!(sanitize_zip_entry_path("C:\\file.txt").is_err());
    }

    #[test]
    fn sanitize_accepts_and_normalizes_valid_paths() {
        assert_eq!(
            sanitize_zip_entry_path("Season 01\\Show.S01E01.mkv").unwrap(),
            "Season 01/Show.S01E01.mkv"
        );
        assert_eq!(sanitize_zip_entry_path("foo/./bar.mkv").unwrap(), "foo/bar.mkv");
        assert_eq!(sanitize_zip_entry_path("dir/subdir/").unwrap(), "dir/subdir/");
        assert_eq!(sanitize_zip_entry_path("a\\b/c\\d").unwrap(), "a/b/c/d");
        assert_eq!(sanitize_zip_entry_path("episode.mkv").unwrap(), "episode.mkv");
    }

    #[test]
    fn parse_local_header_calculates_data_offset() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&20u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.extend_from_slice(&8u16.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(b"file.mkv");
        bytes.extend_from_slice(&[1, 2, 3, 4]);

        let header = parse_local_file_header(&bytes, 200).unwrap();
        assert_eq!(header.data_start_offset, 200 + 30 + 8 + 4);
    }

    #[test]
    fn finds_simple_eocd() {
        let mut bytes = vec![0u8; 30];
        bytes.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&123u32.to_le_bytes());
        bytes.extend_from_slice(&456u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());

        let eocd = find_eocd(&bytes, 0).unwrap();
        assert_eq!(eocd.cd_offset, 456);
        assert_eq!(eocd.cd_size, 123);
        assert_eq!(eocd.cd_entries_total, 1);
        assert!(!eocd.is_zip64);
    }

    #[test]
    fn finds_eocd_with_a_comment_and_a_base_offset() {
        let mut bytes = vec![0u8; 10];
        bytes.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&50u32.to_le_bytes());
        bytes.extend_from_slice(&100u32.to_le_bytes());
        bytes.extend_from_slice(&5u16.to_le_bytes());
        bytes.extend_from_slice(b"hello");

        let eocd = find_eocd(&bytes, 500).unwrap();
        assert_eq!(eocd.offset, 500 + 10);
        assert_eq!(eocd.cd_entries_total, 2);
        assert_eq!(eocd.cd_size, 50);
        assert_eq!(eocd.cd_offset, 100);
    }

    #[test]
    fn finds_a_zip64_eocd_through_its_locator() {
        // ZIP64 EOCD record, then locator, then a 32-bit EOCD full of sentinels.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&44u64.to_le_bytes()); // size of the rest
        bytes.extend_from_slice(&45u16.to_le_bytes());
        bytes.extend_from_slice(&45u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&7u64.to_le_bytes()); // entries this disk
        bytes.extend_from_slice(&7u64.to_le_bytes()); // entries total
        bytes.extend_from_slice(&700u64.to_le_bytes()); // cd size
        bytes.extend_from_slice(&900u64.to_le_bytes()); // cd offset
        bytes.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes()); // zip64 eocd offset
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&u16::MAX.to_le_bytes());
        bytes.extend_from_slice(&u16::MAX.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());

        let eocd = find_eocd(&bytes, 0).unwrap();
        assert!(eocd.is_zip64);
        assert_eq!(eocd.cd_entries_total, 7);
        assert_eq!(eocd.cd_size, 700);
        assert_eq!(eocd.cd_offset, 900);
    }

    #[test]
    fn find_eocd_rejects_too_small_or_missing() {
        assert!(find_eocd(&[0u8; 21], 0).is_err());
        assert!(find_eocd(&[], 0).is_err());
        assert!(find_eocd(&[0xFFu8; 22], 0).is_err());
    }

    #[test]
    fn find_eocd_rejects_truncated_comment() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&10u16.to_le_bytes());
        assert!(find_eocd(&bytes, 0).is_err());
    }

    #[test]
    fn find_eocd_rejects_zip64_without_locator() {
        let mut bytes = vec![0u8; 22];
        bytes.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&u16::MAX.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        assert!(find_eocd(&bytes, 0).is_err());
    }

    #[test]
    fn parse_local_header_rejects_small_and_bad_signature() {
        assert!(parse_local_file_header(&[0u8; 29], 0).is_err());
        assert!(parse_local_file_header(&[], 0).is_err());
        let mut bytes = vec![0u8; 30];
        bytes[0..4].copy_from_slice(&0x9999_9999u32.to_le_bytes());
        assert_eq!(
            parse_local_file_header(&bytes, 0),
            Err(ZipError::NotAValidZip)
        );
    }

    fn central_entry(name: &[u8], flags: u16, method: u16) -> Vec<u8> {
        let mut entry = Vec::new();
        entry.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        entry.extend_from_slice(&20u16.to_le_bytes());
        entry.extend_from_slice(&20u16.to_le_bytes());
        entry.extend_from_slice(&flags.to_le_bytes());
        entry.extend_from_slice(&method.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0x1234_5678u32.to_le_bytes());
        entry.extend_from_slice(&100u32.to_le_bytes());
        entry.extend_from_slice(&200u32.to_le_bytes());
        entry.extend_from_slice(&(name.len() as u16).to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u32.to_le_bytes());
        entry.extend_from_slice(&2048u32.to_le_bytes());
        entry.extend_from_slice(name);
        entry
    }

    #[test]
    fn parses_a_central_directory_entry() {
        let entry = central_entry(b"Show.S01E01.mkv", 0, 8);
        let entries = parse_central_directory(&entry, 0).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].filename, "Show.S01E01.mkv");
        assert_eq!(entries[0].compressed_size, 100);
        assert_eq!(entries[0].uncompressed_size, 200);
        assert_eq!(entries[0].compression_method, 8);
        assert_eq!(entries[0].local_header_offset, 2048);
        assert_eq!(entries[0].crc32, 0x1234_5678);
        assert!(!entries[0].is_encrypted);
        assert!(!entries[0].is_directory);
    }

    #[test]
    fn central_directory_flags_encryption_and_directories() {
        let entries =
            parse_central_directory(&central_entry(b"mydir/file/", 0, 0), 0).unwrap();
        assert!(entries[0].is_directory);
        let entries = parse_central_directory(&central_entry(b"a.b c.", 1, 0), 0).unwrap();
        assert!(entries[0].is_encrypted);
    }

    #[test]
    fn central_directory_rejects_bad_input() {
        let mut entry = vec![0u8; 46];
        entry[0..4].copy_from_slice(&0x9999_9999u32.to_le_bytes());
        assert!(parse_central_directory(&entry, 0).is_err());
        assert!(parse_central_directory(&[0u8; 30], 0).is_err());

        let mut truncated = central_entry(b"abc", 0, 0);
        // Claim a 100-byte extra field that is not there.
        truncated[30..32].copy_from_slice(&100u16.to_le_bytes());
        assert!(parse_central_directory(&truncated, 0).is_err());

        let mut invalid = central_entry(&[0xFF, 0xFE, 0xFD], 0, 0);
        invalid[28..30].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(
            parse_central_directory(&invalid, 0),
            Err(ZipError::InvalidUtf8Filename)
        );
    }

    #[test]
    fn central_directory_parses_multiple_entries() {
        let mut data = Vec::new();
        for i in 0..3u8 {
            data.extend_from_slice(&central_entry(format!("file{i}.txt").as_bytes(), 0, 8));
        }
        let entries = parse_central_directory(&data, 0).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[1].filename, "file1.txt");
        assert!(parse_central_directory(&[], 0).unwrap().is_empty());
    }

    #[test]
    fn central_directory_reads_zip64_extra() {
        let mut entry = Vec::new();
        entry.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        entry.extend_from_slice(&45u16.to_le_bytes());
        entry.extend_from_slice(&45u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u32.to_le_bytes());
        entry.extend_from_slice(&u32::MAX.to_le_bytes());
        entry.extend_from_slice(&u32::MAX.to_le_bytes());
        entry.extend_from_slice(&4u16.to_le_bytes());
        entry.extend_from_slice(&28u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u32.to_le_bytes());
        entry.extend_from_slice(&u32::MAX.to_le_bytes());
        entry.extend_from_slice(b"a.mk");
        entry.extend_from_slice(&0x0001u16.to_le_bytes());
        entry.extend_from_slice(&24u16.to_le_bytes());
        entry.extend_from_slice(&9999u64.to_le_bytes());
        entry.extend_from_slice(&8888u64.to_le_bytes());
        entry.extend_from_slice(&7777u64.to_le_bytes());

        let entries = parse_central_directory(&entry, 0).unwrap();
        assert_eq!(entries[0].uncompressed_size, 9999);
        assert_eq!(entries[0].compressed_size, 8888);
        assert_eq!(entries[0].local_header_offset, 7777);
    }

    #[test]
    fn zip64_extra_fields_parse_in_order() {
        let mut extra = Vec::new();
        extra.extend_from_slice(&0x0002u16.to_le_bytes());
        extra.extend_from_slice(&4u16.to_le_bytes());
        extra.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);
        extra.extend_from_slice(&0x0001u16.to_le_bytes());
        extra.extend_from_slice(&24u16.to_le_bytes());
        extra.extend_from_slice(&100u64.to_le_bytes());
        extra.extend_from_slice(&200u64.to_le_bytes());
        extra.extend_from_slice(&300u64.to_le_bytes());

        let all = parse_zip64_extra(&extra, true, true, true).unwrap();
        assert_eq!(all.uncompressed_size, Some(100));
        assert_eq!(all.compressed_size, Some(200));
        assert_eq!(all.local_header_offset, Some(300));

        let only_offset = parse_zip64_extra(&extra, false, false, true).unwrap();
        assert_eq!(only_offset.uncompressed_size, None);
        assert_eq!(only_offset.local_header_offset, Some(100));
    }

    #[test]
    fn zip64_extra_rejects_malformed_fields() {
        assert!(parse_zip64_extra(&[], true, false, false).is_err());
        assert!(parse_zip64_extra(&[0x01, 0x00], true, false, false).is_err());

        let mut truncated = Vec::new();
        truncated.extend_from_slice(&0x0001u16.to_le_bytes());
        truncated.extend_from_slice(&8u16.to_le_bytes());
        truncated.extend_from_slice(&[0u8; 4]);
        assert!(parse_zip64_extra(&truncated, true, false, false).is_err());

        let mut empty_field = Vec::new();
        empty_field.extend_from_slice(&0x0001u16.to_le_bytes());
        empty_field.extend_from_slice(&0u16.to_le_bytes());
        assert!(parse_zip64_extra(&empty_field, true, false, false).is_err());
    }

    #[test]
    fn error_messages_are_user_facing() {
        assert_eq!(
            ZipError::NotAValidZip.to_string(),
            "This file is not a valid ZIP archive"
        );
        assert_eq!(
            ZipError::EocdNotFound.to_string(),
            "Could not find the ZIP directory structure"
        );
        assert_eq!(
            ZipError::PathTraversalAttempt.to_string(),
            "ZIP contains a path traversal attempt"
        );
        assert_eq!(
            ZipError::UnsupportedCompressionMethod(99).to_string(),
            "ZIP entry uses unsupported compression method 99"
        );
        assert_eq!(
            ZipError::TooManyEntries { count: 200, max: 100 }.to_string(),
            "Too many ZIP entries: 200 exceeds limit of 100"
        );
        assert_eq!(
            ZipError::CentralDirectoryTooLarge { size: 100, max: 50 }.to_string(),
            "Central directory too large: 100 bytes exceeds limit of 50 bytes"
        );
    }
}
