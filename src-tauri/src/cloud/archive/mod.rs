//! Archive indexing: format detection, the ZIP analysis pipeline and the
//! entry model. P2 handles ZIP; the rest of the dispatcher is P3.
//!
//! Analysis never downloads an archive: it reads the tail, the central
//! directory and one 4 KiB local header per surviving video entry through a
//! [`RangeReader`], so the same pipeline works for Drive, direct links and
//! in-memory test fixtures.

pub(crate) mod entry;
pub(crate) mod rar;
pub(crate) mod sevenz;
pub(crate) mod tar;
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
/// A format that cannot expose independent entries: it must be extracted.
pub(crate) const METHOD_EXTRACT_ONLY: u16 = 0xFFFF;

const ZIP_MIME: &[&str] = &["application/zip", "application/x-zip-compressed"];
const RAR_MIME: &[&str] = &[
    "application/x-rar-compressed",
    "application/vnd.rar",
    "application/x-rar",
];
const SEVENZ_MIME: &[&str] = &["application/x-7z-compressed"];
const GZIP_MIME: &[&str] = &["application/gzip", "application/x-gzip"];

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

/// The archive format a Drive file carries, from its name then its MIME type.
pub(crate) fn archive_format_of(file: &drive::DriveFile) -> Option<&'static str> {
    let name = file.name.to_ascii_lowercase();
    let mime = file.mime_type.as_str();
    if is_zip_file(file) {
        return Some("zip");
    }
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return Some("tar.gz");
    }
    if name.ends_with(".tar") {
        return Some("tar");
    }
    if name.ends_with(".rar") || RAR_MIME.contains(&mime) {
        return Some("rar");
    }
    if name.ends_with(".7z") || SEVENZ_MIME.contains(&mime) {
        return Some("7z");
    }
    if GZIP_MIME.contains(&mime) {
        return Some("tar.gz");
    }
    None
}

pub(crate) fn is_archive_file(file: &drive::DriveFile) -> bool {
    archive_format_of(file).is_some()
}

/// Analyzes a Drive archive with the module that owns its format.
pub(crate) async fn analyze_archive(
    state: &AppState,
    file: &drive::DriveFile,
) -> Result<ArchiveAnalysis, String> {
    let reader = DriveReader {
        state,
        file_id: &file.id,
    };
    match archive_format_of(file) {
        Some("zip") => analyze_zip(state, file).await,
        Some("rar") => rar::analyze(&reader, file, None).await,
        Some("tar") | Some("tar.gz") => tar::analyze(&reader, file).await,
        Some("7z") => sevenz::analyze(&reader, file, None).await,
        Some(other) => Err(format!("{other} archives are not supported yet.")),
        None => Err("That file is not an archive Duvy can read.".into()),
    }
}

/// Extracts one entry of an extract-only archive (`METHOD_EXTRACT_ONLY`).
/// Writer that fails once a cancellation condition flips, so extraction
/// stops promptly instead of running to completion and being discarded.
pub(crate) struct CancelWriter<W: std::io::Write, F: FnMut() -> bool> {
    inner: W,
    cancelled: F,
}

impl<W: std::io::Write, F: FnMut() -> bool> CancelWriter<W, F> {
    pub(crate) fn new(inner: W, cancelled: F) -> Self {
        Self { inner, cancelled }
    }
}

impl<W: std::io::Write, F: FnMut() -> bool> std::io::Write for CancelWriter<W, F> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if (self.cancelled)() {
            // BrokenPipe, not Interrupted: write_all retries the latter
            // forever, which would busy-loop instead of stopping.
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "cancelled",
            ));
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        // Bytes already written still flush cleanly after a cancel; callers
        // poll the cancel flag for the outcome.
        self.inner.flush()
    }
}

pub(crate) async fn extract_only_entry(
    state: &AppState,
    archive_id: &str,
    format: &str,
    entry: &IndexedEntry,
    password: Option<&str>,
    out: &mut (dyn std::io::Write + Send),
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<(), String> {
    let reader = DriveReader {
        state,
        file_id: archive_id,
    };
    let mut guarded = CancelWriter::new(out, cancel);
    match format {
        "rar" => rar::extract_entry(&reader, entry, password, &mut guarded, cancel).await,
        "tar" | "tar.gz" => tar::extract_entry(&reader, entry, &mut guarded).await,
        "7z" => sevenz::extract_entry(&reader, entry, password, &mut guarded, cancel).await,
        other => Err(format!(
            "Extracting from {other} archives is not supported here."
        )),
    }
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

        let Some(parsed_media) = parse::parse_entry_path(&plan.path) else {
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

// ---------------------------------------------------------------------------
// Entry extraction: stored ranges, raw DEFLATE, CRC32 and content types
// ---------------------------------------------------------------------------
//
// The archive stays remote. A stored entry is served straight from its byte
// range; a deflated one is downloaded by range, inflated here and verified
// against the central directory's CRC and size before it is cached.

/// The most one extraction may produce, whatever the central directory says.
/// It matches the indexing cap, so an indexed entry is always extractable.
pub(crate) const MAX_EXTRACTED_BYTES: u64 = entry::MAX_ENTRY_SIZE_BYTES;

/// The inclusive byte range a stored entry occupies inside its archive.
/// A zero-length entry has no range.
pub(crate) fn entry_range(data_start: u64, compressed_size: u64) -> Option<(u64, u64)> {
    if compressed_size == 0 {
        return None;
    }
    let end = data_start.checked_add(compressed_size - 1)?;
    Some((data_start, end))
}

/// The MIME type mpv should see for one entry, from its name.
pub(crate) fn content_type_for(path: &str) -> &'static str {
    let ext = path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mkv" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "ts" | "m2ts" | "mts" => "video/mp2t",
        "flv" => "video/x-flv",
        "wmv" => "video/x-ms-wmv",
        "mpg" | "mpeg" => "video/mpeg",
        "ogv" => "video/ogg",
        _ => "application/octet-stream",
    }
}

/// A safe cache-file extension: the entry's own, when it is short and plain.
pub(crate) fn entry_extension(path: &str) -> String {
    path.rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| {
            !ext.is_empty() && ext.len() <= 10 && ext.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_else(|| "bin".into())
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = crc_table();

pub(crate) fn crc32_update(state: u32, data: &[u8]) -> u32 {
    let mut crc = state;
    for &byte in data {
        crc = CRC_TABLE[((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc
}

/// The IEEE CRC32 the ZIP central directory stores.
pub(crate) fn crc32_finish(state: u32) -> u32 {
    state ^ !0
}

#[cfg(test)]
pub(crate) fn crc32(data: &[u8]) -> u32 {
    crc32_finish(crc32_update(!0, data))
}

/// Bit reader over a raw DEFLATE stream: LSB-first within each byte.
struct BitReader<R: std::io::Read> {
    reader: R,
    buffer: u64,
    bits: u32,
}

impl<R: std::io::Read> BitReader<R> {
    fn new(reader: R) -> Self {
        Self {
            reader,
            buffer: 0,
            bits: 0,
        }
    }

    fn need(&mut self, count: u32) -> Result<u32, String> {
        while self.bits < count {
            let mut byte = [0u8; 1];
            let read = self
                .reader
                .read(&mut byte)
                .map_err(|error| format!("could not read the compressed entry: {error}"))?;
            if read == 0 {
                return Err("the compressed entry ended early".into());
            }
            self.buffer |= u64::from(byte[0]) << self.bits;
            self.bits += 8;
        }
        let value = (self.buffer & ((1u64 << count) - 1)) as u32;
        self.buffer >>= count;
        self.bits -= count;
        Ok(value)
    }

    fn bit(&mut self) -> Result<u32, String> {
        self.need(1)
    }

    /// A stored block starts on a byte boundary.
    fn align(&mut self) {
        let drop = self.bits % 8;
        self.buffer >>= drop;
        self.bits -= drop;
    }
}

/// Canonical Huffman decoding, built from code lengths (the DEFLATE form).
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        for &length in lengths {
            if length as usize >= 16 {
                return Err("the compressed entry has an invalid code length".into());
            }
            counts[length as usize] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for length in 1..16 {
            offsets[length] = offsets[length - 1] + counts[length - 1];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&length| length != 0).count()];
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                symbols[offsets[length as usize] as usize] = symbol as u16;
                offsets[length as usize] += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode<R: std::io::Read>(&self, bits: &mut BitReader<R>) -> Result<u16, String> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for length in 1..=15usize {
            code |= bits.bit()? as i32;
            let count = i32::from(self.counts[length]);
            if code - first < count {
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("the compressed entry has an invalid Huffman code".into())
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The 32 KiB sliding window, the CRC and the output sink of one inflate.
struct Window<'a, W: std::io::Write> {
    buffer: [u8; 32768],
    position: usize,
    written: u64,
    crc: u32,
    limit: u64,
    out: &'a mut W,
}

impl<W: std::io::Write> Window<'_, W> {
    fn new(out: &mut W, limit: u64) -> Window<'_, W> {
        Window {
            buffer: [0u8; 32768],
            position: 0,
            written: 0,
            crc: !0,
            limit,
            out,
        }
    }

    fn push(&mut self, byte: u8) -> Result<(), String> {
        if self.written >= self.limit {
            return Err(format!(
                "the entry inflates past its stated size of {} bytes",
                self.limit
            ));
        }
        self.buffer[self.position] = byte;
        self.position = (self.position + 1) & 0x7fff;
        self.written += 1;
        self.crc = CRC_TABLE[((self.crc ^ u32::from(byte)) & 0xff) as usize] ^ (self.crc >> 8);
        self.out
            .write_all(&[byte])
            .map_err(|error| format!("could not write the extracted entry: {error}"))
    }

    fn get(&self, distance: usize) -> Result<u8, String> {
        if distance == 0 || distance as u64 > self.written {
            return Err("the compressed entry refers before its start".into());
        }
        Ok(self.buffer[(self.position + 32768 - (distance & 0x7fff)) & 0x7fff])
    }
}

fn read_extra<R: std::io::Read>(
    bits: &mut BitReader<R>,
    count: u8,
) -> Result<u32, String> {
    if count == 0 {
        Ok(0)
    } else {
        bits.need(u32::from(count))
    }
}

fn fixed_literal_lengths() -> [u8; 288] {
    let mut lengths = [0u8; 288];
    for (symbol, length) in lengths.iter_mut().enumerate() {
        *length = match symbol {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    lengths
}

fn stored_block<R: std::io::Read, W: std::io::Write>(
    bits: &mut BitReader<R>,
    window: &mut Window<'_, W>,
) -> Result<(), String> {
    bits.align();
    let length = bits.need(16)?;
    let complement = bits.need(16)?;
    if length != (!complement & 0xffff) {
        return Err("the stored block length is corrupt".into());
    }
    for _ in 0..length {
        let byte = bits.need(8)? as u8;
        window.push(byte)?;
    }
    Ok(())
}

fn huffman_block<R: std::io::Read, W: std::io::Write>(
    bits: &mut BitReader<R>,
    window: &mut Window<'_, W>,
    literals: &Huffman,
    distances: &Huffman,
) -> Result<(), String> {
    loop {
        let symbol = literals.decode(bits)?;
        match symbol {
            0..=255 => window.push(symbol as u8)?,
            256 => return Ok(()),
            257..=285 => {
                let index = (symbol - 257) as usize;
                let length = u64::from(LENGTH_BASE[index])
                    + u64::from(read_extra(bits, LENGTH_EXTRA[index])?);
                let distance_symbol = distances.decode(bits)? as usize;
                if distance_symbol >= 30 {
                    return Err("the compressed entry has an invalid distance".into());
                }
                let distance = usize::from(DISTANCE_BASE[distance_symbol])
                    + read_extra(bits, DISTANCE_EXTRA[distance_symbol])? as usize;
                for _ in 0..length {
                    let byte = window.get(distance)?;
                    window.push(byte)?;
                }
            }
            _ => return Err("the compressed entry has an invalid length symbol".into()),
        }
    }
}

fn dynamic_tables<R: std::io::Read>(
    bits: &mut BitReader<R>,
) -> Result<(Huffman, Huffman), String> {
    let literal_count = bits.need(5)? as usize + 257;
    let distance_count = bits.need(5)? as usize + 1;
    let code_count = bits.need(4)? as usize + 4;

    let mut code_lengths = [0u8; 19];
    for &index in CODE_LENGTH_ORDER.iter().take(code_count) {
        code_lengths[index] = bits.need(3)? as u8;
    }
    let code_huffman = Huffman::new(&code_lengths)?;

    let total = literal_count + distance_count;
    let mut lengths = vec![0u8; total];
    let mut index = 0;
    while index < total {
        let symbol = code_huffman.decode(bits)?;
        match symbol {
            0..=15 => {
                lengths[index] = symbol as u8;
                index += 1;
            }
            16 => {
                let Some(&previous) = lengths.get(index.wrapping_sub(1)) else {
                    return Err("the compressed entry repeats a missing code length".into());
                };
                if index == 0 {
                    return Err("the compressed entry repeats a missing code length".into());
                }
                let repeat = 3 + bits.need(2)? as usize;
                for _ in 0..repeat {
                    if index >= total {
                        return Err("the compressed entry overflows its code lengths".into());
                    }
                    lengths[index] = previous;
                    index += 1;
                }
            }
            17 | 18 => {
                let repeat = if symbol == 17 {
                    3 + bits.need(3)? as usize
                } else {
                    11 + bits.need(7)? as usize
                };
                if index + repeat > total {
                    return Err("the compressed entry overflows its code lengths".into());
                }
                index += repeat;
            }
            _ => return Err("the compressed entry has an invalid code length".into()),
        }
    }
    let literals = Huffman::new(&lengths[..literal_count])?;
    let distances = Huffman::new(&lengths[literal_count..])?;
    Ok((literals, distances))
}

/// Inflates one raw DEFLATE stream, writing at most `limit` bytes.
/// Returns the bytes written and their CRC32.
pub(crate) fn inflate<R: std::io::Read, W: std::io::Write>(
    reader: R,
    writer: &mut W,
    limit: u64,
) -> Result<(u64, u32), String> {
    let mut bits = BitReader::new(reader);
    let mut window = Window::new(writer, limit);
    loop {
        let last = bits.need(1)? == 1;
        match bits.need(2)? {
            0 => stored_block(&mut bits, &mut window)?,
            1 => {
                let literals = Huffman::new(&fixed_literal_lengths())?;
                let distances = Huffman::new(&[5u8; 32])?;
                huffman_block(&mut bits, &mut window, &literals, &distances)?;
            }
            2 => {
                let (literals, distances) = dynamic_tables(&mut bits)?;
                huffman_block(&mut bits, &mut window, &literals, &distances)?;
            }
            _ => return Err("the compressed entry has an invalid block type".into()),
        }
        if last {
            break;
        }
    }
    Ok((window.written, window.crc ^ !0))
}

fn copy_entry<R: std::io::Read, W: std::io::Write>(
    mut reader: R,
    writer: &mut W,
    limit: u64,
) -> Result<(u64, u32), String> {
    let mut buffer = [0u8; 64 * 1024];
    let mut written = 0u64;
    let mut crc = !0u32;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("could not read the entry: {error}"))?;
        if read == 0 {
            break;
        }
        written += read as u64;
        if written > limit {
            return Err(format!(
                "the entry is larger than its stated size of {limit} bytes"
            ));
        }
        crc = crc32_update(crc, &buffer[..read]);
        writer
            .write_all(&buffer[..read])
            .map_err(|error| format!("could not write the extracted entry: {error}"))?;
    }
    Ok((written, crc ^ !0))
}

/// Reads one entry's payload into `writer`, inflating deflate and verifying the
/// central directory's size and CRC. Stored payloads are copied as-is.
pub(crate) fn extract_entry<R: std::io::Read, W: std::io::Write>(
    reader: R,
    writer: &mut W,
    method: u16,
    uncompressed_size: u64,
    expected_crc: u32,
) -> Result<u64, String> {
    if uncompressed_size > MAX_EXTRACTED_BYTES {
        return Err(format!(
            "the entry is larger than the {} byte extraction cap",
            MAX_EXTRACTED_BYTES
        ));
    }
    let (written, crc) = match method {
        entry::METHOD_STORE => copy_entry(reader, writer, uncompressed_size)?,
        entry::METHOD_DEFLATE => inflate(reader, writer, uncompressed_size)?,
        other => return Err(format!("unsupported compression method {other}")),
    };
    if written != uncompressed_size {
        return Err(format!(
            "the entry is {written} bytes, expected {uncompressed_size}"
        ));
    }
    if crc != expected_crc {
        return Err(format!(
            "the entry's CRC is {crc:08x}, expected {expected_crc:08x}"
        ));
    }
    Ok(written)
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

    // -- Extraction ----------------------------------------------------------

    /// Genuine raw DEFLATE streams, made with zlib's `compressobj(level, -15)`.
    const HELLO_DEFLATE: &[u8] = &[203, 72, 205, 201, 201, 87, 200, 64, 39, 1];
    const ABC_DEFLATE: &[u8] = &[115, 116, 114, 54, 52, 50, 118, 28, 49, 36, 0];
    const SENTENCE_DEFLATE: &[u8] = &[
        11, 201, 72, 85, 40, 44, 205, 76, 206, 86, 72, 42, 202, 47, 207, 83, 72, 203, 175, 80, 200,
        42, 205, 45, 40, 86, 200, 47, 75, 45, 82, 40, 201, 72, 85, 200, 73, 172, 170, 84, 72, 201,
        79, 215, 83, 8, 25, 85, 60, 170, 120, 84, 113, 18, 149, 21, 3, 0,
    ];
    const CYCLE_DEFLATE: &[u8] = &[
        99, 96, 100, 98, 102, 97, 101, 99, 231, 224, 228, 226, 230, 225, 229, 227, 23, 16, 20, 18,
        22, 17, 21, 19, 151, 144, 148, 146, 150, 145, 149, 147, 87, 80, 84, 82, 86, 81, 85, 83,
        215, 208, 212, 210, 214, 209, 213, 211, 55, 48, 52, 50, 54, 49, 53, 51, 183, 176, 180, 178,
        182, 177, 181, 179, 119, 112, 116, 114, 118, 113, 117, 115, 247, 240, 244, 242, 246, 241,
        245, 243, 15, 8, 12, 10, 14, 9, 13, 11, 143, 136, 140, 138, 142, 137, 141, 139, 79, 72,
        76, 74, 78, 73, 77, 75, 207, 200, 204, 202, 206, 201, 205, 203, 47, 40, 44, 42, 46, 41,
        45, 43, 175, 168, 172, 170, 174, 169, 173, 171, 111, 104, 108, 106, 110, 105, 109, 107,
        239, 232, 236, 234, 238, 233, 237, 235, 159, 48, 113, 210, 228, 41, 83, 167, 77, 159, 49,
        115, 214, 236, 57, 115, 231, 205, 95, 176, 112, 209, 226, 37, 75, 151, 45, 95, 177, 114,
        213, 234, 53, 107, 215, 173, 223, 176, 113, 211, 230, 45, 91, 183, 109, 223, 177, 115,
        215, 238, 61, 123, 247, 237, 63, 112, 240, 208, 225, 35, 71, 143, 29, 63, 113, 242, 212,
        233, 51, 103, 207, 157, 191, 112, 241, 210, 229, 43, 87, 175, 93, 191, 113, 243, 214, 237,
        59, 119, 239, 221, 127, 240, 240, 209, 227, 39, 79, 159, 61, 127, 241, 242, 213, 235, 55,
        111, 223, 189, 255, 240, 241, 211, 231, 47, 95, 191, 125, 255, 241, 243, 215, 239, 63, 127,
        255, 253, 103, 24, 245, 63, 243, 72, 246, 63, 0,
    ];

    fn inflated(compressed: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let (written, _) = inflate(compressed, &mut out, MAX_EXTRACTED_BYTES).unwrap();
        assert_eq!(written, out.len() as u64);
        out
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn real_deflate_streams_inflate_exactly() {
        assert_eq!(inflated(HELLO_DEFLATE), b"hello hello hello hello");
        assert_eq!(inflated(ABC_DEFLATE), b"ABC123".repeat(40));
        assert_eq!(
            inflated(SENTENCE_DEFLATE),
            b"The quick brown fox jumps over the lazy dog. ".repeat(20)
        );
        let cycle: Vec<u8> = (0..768u32).map(|index| (index % 256) as u8).collect();
        assert_eq!(inflated(CYCLE_DEFLATE), cycle);
    }

    #[test]
    fn a_truncated_or_oversized_stream_is_rejected() {
        let truncated = &HELLO_DEFLATE[..HELLO_DEFLATE.len() - 2];
        let mut out = Vec::new();
        assert!(inflate(truncated, &mut out, MAX_EXTRACTED_BYTES).is_err());

        // The output cap is enforced while inflating, not after.
        let mut out = Vec::new();
        let error = inflate(HELLO_DEFLATE, &mut out, 5).unwrap_err();
        assert!(error.contains("stated size"), "{error}");
        assert!(out.len() <= 5);
    }

    #[test]
    fn extract_entry_verifies_size_and_crc() {
        let payload = b"hello hello hello hello";
        let good_crc = crc32(payload);

        let mut out = Vec::new();
        extract_entry(HELLO_DEFLATE, &mut out, entry::METHOD_DEFLATE, 23, good_crc).unwrap();
        assert_eq!(out, payload);

        // Stored entries are copied and checked the same way.
        let mut out = Vec::new();
        extract_entry(&payload[..], &mut out, entry::METHOD_STORE, 23, good_crc).unwrap();
        assert_eq!(out, payload);

        // A CRC mismatch is rejected.
        let mut out = Vec::new();
        let error = extract_entry(
            HELLO_DEFLATE,
            &mut out,
            entry::METHOD_DEFLATE,
            23,
            good_crc ^ 1,
        )
        .unwrap_err();
        assert!(error.contains("CRC"), "{error}");

        // A size mismatch is rejected too.
        let mut out = Vec::new();
        let error =
            extract_entry(HELLO_DEFLATE, &mut out, entry::METHOD_DEFLATE, 24, good_crc)
                .unwrap_err();
        assert!(!error.is_empty());

        // Unsupported methods never download anything.
        let error = extract_entry(&payload[..], &mut Vec::new(), 99, 23, good_crc).unwrap_err();
        assert!(error.contains("99"), "{error}");
    }

    #[test]
    fn stored_entries_have_an_exact_byte_range() {
        assert_eq!(entry_range(1000, 500), Some((1000, 1499)));
        assert_eq!(entry_range(0, 1), Some((0, 0)));
        assert_eq!(entry_range(7, 0), None);
        assert_eq!(entry_range(u64::MAX, 2), None, "an overflowing range is refused");
    }

    #[test]
    fn content_types_and_cache_extensions_come_from_the_name() {
        assert_eq!(content_type_for("a/B.S01E01.MKV"), "video/x-matroska");
        assert_eq!(content_type_for("a.mp4"), "video/mp4");
        assert_eq!(content_type_for("a.unknown"), "application/octet-stream");
        assert_eq!(entry_extension("a/B.S01E01.mkv"), "mkv");
        assert_eq!(entry_extension("no-extension"), "bin");
        assert_eq!(entry_extension("weird.ta r"), "bin");
    }

    /// A one-entry ZIP whose stored metadata and payload are real: the CRC,
    /// compressed and uncompressed sizes all match the deflate stream.
    fn real_deflate_zip(name: &str, payload: &[u8], compressed: &[u8]) -> Vec<u8> {
        let crc = crc32(payload);
        let (compressed_size, uncompressed_size) =
            (compressed.len() as u32, payload.len() as u32);
        let mut out = Vec::new();
        let local_offset = out.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&entry::METHOD_DEFLATE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed_size.to_le_bytes());
        out.extend_from_slice(&uncompressed_size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(compressed);
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&entry::METHOD_DEFLATE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed_size.to_le_bytes());
        out.extend_from_slice(&uncompressed_size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&local_offset.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        let cd_size = out.len() as u32 - cd_offset;
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[tokio::test]
    async fn a_deflated_entry_extracts_from_an_in_memory_zip() {
        let payload = b"hello hello hello hello";
        let bytes = real_deflate_zip("Show/Show.S01E01.mkv", payload, HELLO_DEFLATE);
        let size = bytes.len() as u64;
        let reader = MemoryReader::new(bytes);
        let analysis = analyze_with("archive-1", "Show.zip", size, &reader)
            .await
            .unwrap();
        assert_eq!(analysis.entries.len(), 1);
        let entry = &analysis.entries[0];
        assert_eq!(entry.compression_method, entry::METHOD_DEFLATE);
        assert_eq!(entry.uncompressed_size, payload.len() as u64);
        assert_eq!(entry.compressed_size, HELLO_DEFLATE.len() as u64);
        assert_eq!(entry.crc32, crc32(payload));

        // Read exactly the entry's range, then extract it as playback does.
        let compressed = reader
            .read_range(
                entry.data_start_offset,
                entry.data_start_offset + entry.compressed_size - 1,
            )
            .await
            .unwrap();
        let mut out = Vec::new();
        extract_entry(
            &compressed[..],
            &mut out,
            entry.compression_method,
            entry.uncompressed_size,
            entry.crc32,
        )
        .unwrap();
        assert_eq!(out, payload);
    }
}
