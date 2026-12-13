//! TAR and TAR.GZ indexing and extraction (P3).
//!
//! TAR is a sequential format: 512-byte headers followed by payloads padded to
//! the same block size. Analysis walks the headers by range, never downloading
//! an entry's payload, and records each video entry's absolute payload offset so
//! stored entries stay range-streamable through the existing proxy.
//!
//! TAR.GZ is a gzip stream wrapping the same TAR bytes. The gzip magic is
//! detected first; because the stream has to be decompressed front to back, its
//! entries are extract-only (`0xFFFF`) and carry no usable file offset.

use super::{
    ArchiveAnalysis, DriveReader, IndexedEntry, RangeReader, ZipArchiveRecord, entry, parse,
};
use crate::cloud::drive::DriveFile;
use std::io::{Cursor, Write};

/// Every TAR header and payload is padded to one block.
const BLOCK: usize = 512;
/// Range read size while walking a remote TAR.
const CHUNK: u64 = 1024 * 1024;
/// The most a TAR or TAR.GZ scan may read or inflate, whichever is smaller.
const MAX_TAR_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// TAR.GZ entries cannot be range-streamed: they are extracted, never proxied.
const EXTRACT_ONLY: u16 = 0xFFFF;
/// A GNU/pax extended header is metadata, not media; keep it small.
const MAX_EXTENDED_HEADER_BYTES: u64 = 1024 * 1024;
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

// ---------------------------------------------------------------------------
// Public surface
// ---------------------------------------------------------------------------

/// Opens a Drive TAR/TAR.GZ by ranges and analyzes it.
pub(crate) async fn analyze(
    reader: &DriveReader<'_>,
    file: &DriveFile,
) -> Result<ArchiveAnalysis, String> {
    let size = file
        .size
        .ok_or_else(|| "Google Drive did not report the archive size.".to_string())?;
    analyze_with(reader, &file.id, &file.name, size).await
}

/// The same analysis over any range source (a local file for local folders).
pub(crate) async fn analyze_from<R: RangeReader>(
    reader: &R,
    file_id: &str,
    filename: &str,
    file_size: u64,
) -> Result<ArchiveAnalysis, String> {
    analyze_with(reader, file_id, filename, file_size).await
}

/// The same extraction over any range source.
pub(crate) async fn extract_from<R: RangeReader>(
    reader: &R,
    entry: &IndexedEntry,
    out: &mut (dyn std::io::Write + Send),
) -> Result<(), String> {
    extract_with(reader, entry, out).await
}

// ---------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------

/// The remote analysis, independent of where the bytes come from.
async fn analyze_with<R: RangeReader>(
    reader: &R,
    file_id: &str,
    filename: &str,
    file_size: u64,
) -> Result<ArchiveAnalysis, String> {
    if file_size == 0 {
        return Err("The archive is empty.".into());
    }
    if file_size > MAX_TAR_BYTES {
        return Err(scan_cap_error(file_size));
    }

    let head_end = file_size.min(BLOCK as u64) - 1;
    let head = reader
        .read_range(0, head_end)
        .await
        .map_err(|error| format!("Could not read the archive header: {error}"))?;
    let is_gzip = head.len() >= 2 && head[..2] == GZIP_MAGIC;

    let mut parser = TarParser::analyze();
    let (archive_format, compression) = if is_gzip {
        let compressed = read_archive(reader, file_size).await?;
        let header_len = parse_gzip_header(&compressed)?;
        inflate_tar(&compressed[header_len..], &mut parser)?;
        ("tar.gz", "gzip")
    } else {
        walk_plain(reader, file_size, &mut parser).await?;
        ("tar", "store")
    };
    parser.finish()?;

    if parser.total_entries > entry::MAX_ENTRIES as u64 {
        return Err(format!(
            "the archive has {} entries, over the {} entry cap",
            parser.total_entries,
            entry::MAX_ENTRIES
        ));
    }

    let mut entries = Vec::new();
    let mut skipped = parser.skipped;
    for record in parser.records {
        if !entry::is_video_path(&record.path) {
            continue;
        }
        if record.size > entry::MAX_ENTRY_SIZE_BYTES {
            skipped.push(entry::RejectedEntry {
                path: record.path,
                reason: entry::SkipReason::TooLarge(record.size),
            });
            continue;
        }
        let name = entry::entry_name(&record.path).to_string();
        let Some(parsed) = parse::parse_entry_path(&record.path) else {
            skipped.push(entry::RejectedEntry {
                path: record.path,
                reason: entry::SkipReason::UnreadableName,
            });
            continue;
        };
        if parsed.kind == parse::MediaKind::Episode && !parsed.is_indexable_episode() {
            skipped.push(entry::RejectedEntry {
                path: record.path,
                reason: entry::SkipReason::NotAnEpisode,
            });
            continue;
        }

        let (compression_method, data_start_offset, compressed_size) = if is_gzip {
            // The gzip stream must be decompressed to reach the entry, so there
            // is no seekable payload offset. `compressed_size` carries the whole
            // compressed archive size, which extraction needs to fetch it.
            (EXTRACT_ONLY, 0, file_size)
        } else {
            (entry::METHOD_STORE, record.data_offset, record.size)
        };

        entries.push(IndexedEntry {
            path: record.path,
            name,
            parsed,
            compression_method,
            local_header_offset: record.header_offset,
            data_start_offset,
            compressed_size,
            uncompressed_size: record.size,
            // TAR has no per-entry CRC, so there is nothing to verify against.
            crc32: 0,
        });
    }

    let record = ZipArchiveRecord {
        zip_file_id: file_id.to_string(),
        local_path: None,
        filename: filename.to_string(),
        archive_format: archive_format.into(),
        file_size_bytes: Some(file_size.min(i64::MAX as u64) as i64),
        compression_type: Some(compression.to_string()),
        central_dir_offset: None,
        central_dir_size: None,
        total_entries: parser.total_entries.min(i64::MAX as u64) as i64,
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

fn scan_cap_error(size: u64) -> String {
    format!(
        "TAR archive is {size} bytes, over the {} GiB scan cap",
        MAX_TAR_BYTES / (1024 * 1024 * 1024)
    )
}

/// Walks a plain TAR by range, jumping over entry payloads instead of reading
/// them.
async fn walk_plain<R: RangeReader>(
    reader: &R,
    file_size: u64,
    parser: &mut TarParser<'_>,
) -> Result<(), String> {
    let mut chunks = ChunkedReader::new(reader, file_size);
    loop {
        if parser.ended {
            return Ok(());
        }
        if let Some(target) = parser.skip_target() {
            if target > file_size {
                return Err(truncated_error());
            }
            parser.skip_to(target);
            chunks.seek(target);
            continue;
        }
        match chunks.next().await? {
            Some(bytes) => parser.feed(&bytes)?,
            None => return Ok(()),
        }
    }
}

fn truncated_error() -> String {
    "TAR archive is truncated: an entry's data is missing".into()
}

// ---------------------------------------------------------------------------
// TAR stream parser
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct TarRecord {
    path: String,
    size: u64,
    header_offset: u64,
    data_offset: u64,
}

enum Mode<'a> {
    Analyze,
    Extract {
        target: &'a str,
        out: &'a mut (dyn Write + Send),
        limit: u64,
        written: u64,
    },
}

enum Pseudo {
    None,
    LongName(Vec<u8>),
    Pax(Vec<u8>),
    Skip,
}

enum State {
    Header,
    Data {
        remaining: u64,
        padding: u64,
        pseudo: Pseudo,
    },
}

/// Incremental TAR header/payload walker. Bytes arrive in arbitrary chunks from
/// a range reader or from the inflater.
struct TarParser<'a> {
    mode: Mode<'a>,
    offset: u64,
    header: Vec<u8>,
    state: State,
    pending_long_name: Option<String>,
    pending_pax_path: Option<String>,
    pending_pax_size: Option<u64>,
    capture: bool,
    found: bool,
    records: Vec<TarRecord>,
    skipped: Vec<entry::RejectedEntry>,
    total_entries: u64,
    blocks_seen: u64,
    ended: bool,
}

impl<'a> TarParser<'a> {
    fn analyze() -> Self {
        Self::new(Mode::Analyze)
    }

    fn extract(target: &'a str, out: &'a mut (dyn Write + Send), limit: u64) -> Self {
        Self::new(Mode::Extract {
            target,
            out,
            limit,
            written: 0,
        })
    }

    fn new(mode: Mode<'a>) -> Self {
        Self {
            mode,
            offset: 0,
            header: Vec::with_capacity(BLOCK),
            state: State::Header,
            pending_long_name: None,
            pending_pax_path: None,
            pending_pax_size: None,
            capture: false,
            found: false,
            records: Vec::new(),
            skipped: Vec::new(),
            total_entries: 0,
            blocks_seen: 0,
            ended: false,
        }
    }

    fn written(&self) -> u64 {
        match &self.mode {
            Mode::Extract { written, .. } => *written,
            Mode::Analyze => 0,
        }
    }

    /// The absolute offset the reader may jump to: the end of the current
    /// entry's payload and padding, when no bytes of it are needed.
    fn skip_target(&self) -> Option<u64> {
        match &self.state {
            State::Data {
                remaining,
                padding,
                pseudo: Pseudo::None,
            } if !self.capture => self
                .offset
                .checked_add(*remaining)
                .and_then(|at| at.checked_add(*padding)),
            _ => None,
        }
    }

    fn skip_to(&mut self, offset: u64) {
        self.offset = offset;
        self.header.clear();
        self.state = State::Header;
    }

    fn feed(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        while !bytes.is_empty() && !self.ended {
            let state = std::mem::replace(&mut self.state, State::Header);
            match state {
                State::Header => {
                    let need = BLOCK - self.header.len();
                    let take = need.min(bytes.len());
                    self.header.extend_from_slice(&bytes[..take]);
                    self.offset += take as u64;
                    bytes = &bytes[take..];
                    if self.header.len() == BLOCK {
                        let block = std::mem::take(&mut self.header);
                        self.on_header(&block)?;
                    }
                }
                State::Data {
                    mut remaining,
                    mut padding,
                    mut pseudo,
                } => {
                    if remaining > 0 {
                        let take = remaining.min(bytes.len() as u64) as usize;
                        match &mut pseudo {
                            Pseudo::LongName(buffer) | Pseudo::Pax(buffer) => {
                                buffer.extend_from_slice(&bytes[..take]);
                            }
                            Pseudo::None => self.on_data(&bytes[..take])?,
                            Pseudo::Skip => {}
                        }
                        remaining -= take as u64;
                        self.offset += take as u64;
                        bytes = &bytes[take..];
                    }
                    if remaining == 0 {
                        let take = padding.min(bytes.len() as u64) as usize;
                        padding -= take as u64;
                        self.offset += take as u64;
                        bytes = &bytes[take..];
                        if padding == 0 {
                            let is_entry = matches!(pseudo, Pseudo::None);
                            self.finish_pseudo(pseudo)?;
                            if is_entry {
                                self.capture = false;
                            }
                            // State is already Header from the replace above.
                        } else {
                            self.state = State::Data {
                                remaining: 0,
                                padding,
                                pseudo,
                            };
                        }
                    } else {
                        self.state = State::Data {
                            remaining,
                            padding,
                            pseudo,
                        };
                    }
                }
            }
        }
        Ok(())
    }

    fn on_header(&mut self, block: &[u8]) -> Result<(), String> {
        self.blocks_seen += 1;
        if block.iter().all(|byte| *byte == 0) {
            self.ended = true;
            return Ok(());
        }
        let header_offset = self.offset - BLOCK as u64;
        let stored = parse_tar_number(&block[148..156])
            .ok_or_else(|| "TAR header has an invalid checksum field".to_string())?;
        if stored != header_checksum(block) {
            return Err(format!("TAR header at offset {header_offset} is corrupted"));
        }

        let header_size = parse_tar_number(&block[124..136])
            .ok_or_else(|| "TAR header has an invalid size field".to_string())?;
        let typeflag = block[156];
        // A preceding pax size overrides the header size for real entries,
        // and that effective size drives BOTH the record and the stream
        // position (record size, remaining and padding must agree).
        let size = if matches!(typeflag, b'L' | b'x' | b'X' | b'g' | b'K') {
            header_size
        } else {
            self.pending_pax_size.take().unwrap_or(header_size)
        };
        let padding = padding_for(size);
        let pseudo = match typeflag {
            b'L' => {
                if size > MAX_EXTENDED_HEADER_BYTES {
                    return Err("TAR long name is too large".into());
                }
                Pseudo::LongName(Vec::new())
            }
            b'x' | b'X' => {
                if size > MAX_EXTENDED_HEADER_BYTES {
                    return Err("TAR pax header is too large".into());
                }
                Pseudo::Pax(Vec::new())
            }
            b'g' | b'K' => Pseudo::Skip,
            _ => {
                self.total_entries += 1;
                if self.total_entries > entry::MAX_ENTRIES as u64 {
                    return Err(format!(
                        "the archive has over {} entries, over the {} entry cap",
                        self.total_entries, entry::MAX_ENTRIES
                    ));
                }
                let name = if let Some(path) = self.pending_pax_path.take() {
                    // A pax path wins over a GNU long name for this entry;
                    // drop the loser instead of leaking it to the next one.
                    self.pending_long_name = None;
                    path
                } else if let Some(name) = self.pending_long_name.take() {
                    name
                } else {
                    header_name(block)
                };
                let is_file = matches!(typeflag, 0 | b'0' | b'7');
                if is_file {
                    self.handle_file(name, size, header_offset, header_offset + BLOCK as u64)?;
                }
                Pseudo::None
            }
        };

        if size == 0 {
            self.finish_pseudo(pseudo)?;
        } else {
            self.state = State::Data {
                remaining: size,
                padding,
                pseudo,
            };
        }
        Ok(())
    }

    fn finish_pseudo(&mut self, pseudo: Pseudo) -> Result<(), String> {
        match pseudo {
            Pseudo::None | Pseudo::Skip => {}
            Pseudo::LongName(bytes) => {
                self.pending_long_name = Some(trim_nul_string(&bytes));
            }
            Pseudo::Pax(bytes) => {
                for (key, value) in parse_pax_records(&bytes) {
                    match key.as_str() {
                        "path" => self.pending_pax_path = Some(value),
                        "size" => {
                            if let Ok(size) = value.parse() {
                                self.pending_pax_size = Some(size);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    fn handle_file(
        &mut self,
        raw_path: String,
        size: u64,
        header_offset: u64,
        data_offset: u64,
    ) -> Result<(), String> {
        let path = match super::zip::sanitize_zip_entry_path(&raw_path) {
            Ok(path) => path,
            Err(error) => {
                // P2's reason set has no traversal variant; the detail string
                // carries the real cause.
                self.skipped.push(entry::RejectedEntry {
                    path: raw_path,
                    reason: entry::SkipReason::LocalHeader(format!("unsafe entry path: {error}")),
                });
                return Ok(());
            }
        };

        match &mut self.mode {
            Mode::Extract { target, .. } => {
                if path == *target && !self.found {
                    self.found = true;
                    if size == 0 {
                        // Nothing to copy, but the size check still applies.
                        self.capture = false;
                    } else {
                        self.capture = true;
                    }
                }
            }
            Mode::Analyze => {
                self.records.push(TarRecord {
                    path,
                    size,
                    header_offset,
                    data_offset,
                });
            }
        }
        Ok(())
    }

    fn on_data(&mut self, chunk: &[u8]) -> Result<(), String> {
        if !self.capture {
            return Ok(());
        }
        if let Mode::Extract {
            out,
            limit,
            written,
            ..
        } = &mut self.mode
        {
            let next = *written + chunk.len() as u64;
            if next > *limit {
                return Err(format!(
                    "the entry is larger than its stated size of {limit} bytes"
                ));
            }
            out.write_all(chunk)
                .map_err(|error| format!("could not write the extracted entry: {error}"))?;
            *written = next;
        }
        Ok(())
    }

    /// Validates that the stream ended on a header boundary.
    fn finish(&self) -> Result<(), String> {
        if self.blocks_seen == 0 {
            return Err("The TAR archive has no headers.".into());
        }
        if self.ended {
            return Ok(());
        }
        if !self.header.is_empty() {
            return Err(truncated_error());
        }
        match &self.state {
            State::Header => Ok(()),
            State::Data {
                remaining: 0,
                padding: 0,
                ..
            } => Ok(()),
            State::Data { .. } => Err(truncated_error()),
        }
    }

    /// Confirms the requested entry was seen and its payload matched its size.
    fn finish_extract(&self, expected: u64) -> Result<(), String> {
        if !self.found {
            return Err("the entry was not found in the TAR archive".into());
        }
        let written = self.written();
        if written != expected {
            return Err(format!("the entry is {written} bytes, expected {expected}"));
        }
        Ok(())
    }
}

fn padding_for(size: u64) -> u64 {
    (BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64
}

fn header_checksum(block: &[u8]) -> u64 {
    block
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            if (148..156).contains(&index) {
                b' ' as u64
            } else {
                *byte as u64
            }
        })
        .sum()
}

fn header_name(block: &[u8]) -> String {
    let name = field_string(&block[..100]);
    if &block[257..263] == b"ustar\0" {
        let prefix = field_string(&block[345..500]);
        if !prefix.is_empty() {
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn field_string(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn trim_nul_string(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Parses an octal or GNU base-256 numeric header field.
fn parse_tar_number(field: &[u8]) -> Option<u64> {
    if field.is_empty() {
        return None;
    }
    if field[0] & 0x80 != 0 {
        if field[0] == 0xff {
            return None; // negative
        }
        let mut value = u64::from(field[0] & 0x7f);
        for byte in &field[1..] {
            value = value.checked_mul(256)?.checked_add(u64::from(*byte))?;
        }
        return Some(value);
    }
    let Some(start) = field.iter().position(|byte| *byte != 0 && *byte != b' ') else {
        // An empty numeric field is zero in TAR.
        return Some(0);
    };
    let digits: Vec<u8> = field[start..]
        .iter()
        .take_while(|byte| (b'0'..=b'7').contains(byte))
        .copied()
        .collect();
    if digits.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(std::str::from_utf8(&digits).ok()?, 8).ok()
}

/// Parses `"<len> key=value\n"` pax extended-header records.
fn parse_pax_records(data: &[u8]) -> Vec<(String, String)> {
    let mut records = Vec::new();
    let mut index = 0;
    while index < data.len() {
        let start = index;
        while index < data.len() && data[index].is_ascii_digit() {
            index += 1;
        }
        if index == start || index >= data.len() || data[index] != b' ' {
            break;
        }
        let Ok(length) = std::str::from_utf8(&data[start..index])
            .unwrap_or("")
            .parse::<usize>()
        else {
            break;
        };
        let Some(end) = start.checked_add(length) else {
            break;
        };
        if length == 0 || end > data.len() || end < index + 1 {
            break;
        }
        let mut record = &data[index + 1..end];
        if record.last() == Some(&b'\n') {
            record = &record[..record.len() - 1];
        }
        if let Some(equals) = record.iter().position(|byte| *byte == b'=') {
            records.push((
                String::from_utf8_lossy(&record[..equals]).into_owned(),
                String::from_utf8_lossy(&record[equals + 1..]).into_owned(),
            ));
        }
        index = end;
    }
    records
}

// ---------------------------------------------------------------------------
// Gzip wrapper
// ---------------------------------------------------------------------------

/// Returns the offset of the raw DEFLATE stream inside a gzip member.
fn parse_gzip_header(bytes: &[u8]) -> Result<usize, String> {
    if bytes.len() < 10 {
        return Err("TAR.GZ is truncated: the gzip header is incomplete".into());
    }
    if bytes[..2] != GZIP_MAGIC {
        return Err("not a gzip stream".into());
    }
    if bytes[2] != 8 {
        return Err(format!("unsupported gzip compression method {}", bytes[2]));
    }
    let flags = bytes[3];
    if flags & 0xE0 != 0 {
        return Err("gzip header has reserved flags set".into());
    }
    let mut index = 10usize;
    if flags & 0x04 != 0 {
        if index + 2 > bytes.len() {
            return Err("TAR.GZ is truncated: the gzip extra field is incomplete".into());
        }
        let extra = u16::from_le_bytes([bytes[index], bytes[index + 1]]) as usize;
        index += 2 + extra;
    }
    if flags & 0x08 != 0 {
        index = skip_c_string(bytes, index)?;
    }
    if flags & 0x10 != 0 {
        index = skip_c_string(bytes, index)?;
    }
    if flags & 0x02 != 0 {
        index += 2;
    }
    if index > bytes.len() {
        return Err("TAR.GZ is truncated: the gzip header is incomplete".into());
    }
    Ok(index)
}

fn skip_c_string(bytes: &[u8], mut index: usize) -> Result<usize, String> {
    while index < bytes.len() {
        if bytes[index] == 0 {
            return Ok(index + 1);
        }
        index += 1;
    }
    Err("TAR.GZ is truncated: the gzip header is incomplete".into())
}

/// Inflates the DEFLATE stream after a gzip header into the TAR parser.
fn inflate_tar(deflate: &[u8], parser: &mut TarParser<'_>) -> Result<(), String> {
    let mut sink = ParserSink {
        parser,
        buffer: Vec::with_capacity(64 * 1024),
    };
    super::inflate(Cursor::new(deflate), &mut sink, MAX_TAR_BYTES)?;
    sink.flush()
        .map_err(|error| format!("could not decompress TAR.GZ: {error}"))?;
    Ok(())
}

/// Buffers the inflater's byte-at-a-time output before feeding the parser.
struct ParserSink<'p, 'a> {
    parser: &'p mut TarParser<'a>,
    buffer: Vec<u8>,
}

impl ParserSink<'_, '_> {
    fn drain(&mut self) -> std::io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let buffer = std::mem::take(&mut self.buffer);
        self.parser
            .feed(&buffer)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }
}

impl Write for ParserSink<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() >= 64 * 1024 {
            self.drain()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.drain()
    }
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

async fn extract_with<R: RangeReader>(
    reader: &R,
    entry: &IndexedEntry,
    out: &mut (dyn Write + Send),
) -> Result<(), String> {
    if entry.uncompressed_size > super::MAX_EXTRACTED_BYTES {
        return Err(format!(
            "the entry is larger than the {} byte extraction cap",
            super::MAX_EXTRACTED_BYTES
        ));
    }
    if entry.compression_method == EXTRACT_ONLY {
        extract_gzip(reader, entry, out).await
    } else {
        extract_stored(reader, entry, out).await
    }
}

/// Plain TAR entries are stored: copy the exact byte range.
async fn extract_stored<R: RangeReader>(
    reader: &R,
    entry: &IndexedEntry,
    out: &mut (dyn Write + Send),
) -> Result<(), String> {
    let end = entry
        .data_start_offset
        .checked_add(entry.compressed_size)
        .ok_or_else(|| "the entry range overflows".to_string())?;
    let mut position = entry.data_start_offset;
    let mut written = 0u64;
    while position < end {
        let chunk_end = (position + CHUNK - 1).min(end - 1);
        let chunk = reader
            .read_range(position, chunk_end)
            .await
            .map_err(|error| format!("Could not read the entry: {error}"))?;
        if chunk.is_empty() {
            return Err("the archive ended before the entry did".into());
        }
        let take = (chunk.len() as u64).min(end - position) as usize;
        out.write_all(&chunk[..take])
            .map_err(|error| format!("could not write the extracted entry: {error}"))?;
        written += take as u64;
        position += take as u64;
    }
    if written != entry.uncompressed_size {
        return Err(format!(
            "the entry is {written} bytes, expected {}",
            entry.uncompressed_size
        ));
    }
    Ok(())
}

/// TAR.GZ entries are extract-only: decompress the stream and keep one entry.
async fn extract_gzip<R: RangeReader>(
    reader: &R,
    entry: &IndexedEntry,
    out: &mut (dyn Write + Send),
) -> Result<(), String> {
    let compressed = if entry.compressed_size > 0 {
        read_archive(reader, entry.compressed_size).await?
    } else {
        read_to_eof(reader, MAX_TAR_BYTES).await?
    };
    let header_len = parse_gzip_header(&compressed)?;
    let limit = entry.uncompressed_size.min(super::MAX_EXTRACTED_BYTES);
    let mut parser = TarParser::extract(&entry.path, out, limit);
    inflate_tar(&compressed[header_len..], &mut parser)?;
    parser.finish_extract(entry.uncompressed_size)
}

// ---------------------------------------------------------------------------
// Remote chunk reads
// ---------------------------------------------------------------------------

/// Sequential range reads over one remote file with a known size.
struct ChunkedReader<'a, R: RangeReader> {
    reader: &'a R,
    file_size: u64,
    position: u64,
}

impl<'a, R: RangeReader> ChunkedReader<'a, R> {
    fn new(reader: &'a R, file_size: u64) -> Self {
        Self {
            reader,
            file_size,
            position: 0,
        }
    }

    fn seek(&mut self, position: u64) {
        self.position = position;
    }

    async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.position >= self.file_size {
            return Ok(None);
        }
        let end = (self.position + CHUNK).min(self.file_size) - 1;
        let bytes = self
            .reader
            .read_range(self.position, end)
            .await
            .map_err(|error| format!("Could not read the archive: {error}"))?;
        if bytes.is_empty() {
            return Err("the archive ended early".into());
        }
        if bytes.len() as u64 > end - self.position + 1 {
            return Err("the archive read returned more bytes than requested".into());
        }
        self.position += bytes.len() as u64;
        Ok(Some(bytes))
    }
}

async fn read_archive<R: RangeReader>(reader: &R, size: u64) -> Result<Vec<u8>, String> {
    if size > MAX_TAR_BYTES {
        return Err(scan_cap_error(size));
    }
    let mut bytes = Vec::with_capacity(size.min(8 * 1024 * 1024) as usize);
    let mut position = 0u64;
    while position < size {
        let end = (position + CHUNK).min(size) - 1;
        let chunk = reader
            .read_range(position, end)
            .await
            .map_err(|error| format!("Could not read the archive: {error}"))?;
        if chunk.is_empty() {
            return Err("the archive ended early".into());
        }
        if chunk.len() as u64 != end - position + 1 {
            return Err(format!(
                "the archive read returned {} of {} bytes",
                chunk.len(),
                end - position + 1
            ));
        }
        bytes.extend_from_slice(&chunk);
        position += chunk.len() as u64;
    }
    Ok(bytes)
}

/// Reads until a short/empty range, for the rare entry with no stored size.
async fn read_to_eof<R: RangeReader>(reader: &R, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut position = 0u64;
    loop {
        if position >= limit {
            return Err(scan_cap_error(position));
        }
        let end = position + CHUNK - 1;
        let chunk = reader
            .read_range(position, end)
            .await
            .map_err(|error| format!("Could not read the archive: {error}"))?;
        if chunk.is_empty() {
            return Ok(bytes);
        }
        if chunk.len() as u64 > CHUNK {
            return Err("the archive read returned more bytes than requested".into());
        }
        let short = (chunk.len() as u64) < CHUNK;
        bytes.extend_from_slice(&chunk);
        position += chunk.len() as u64;
        if short {
            return Ok(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;

    // -- fixtures ---------------------------------------------------------

    fn write_octal(field: &mut [u8], value: u64) {
        let digits = field.len() - 1;
        let text = format!("{value:0digits$o}");
        field[..digits].copy_from_slice(text.as_bytes());
        field[digits] = 0;
    }

    fn tar_header(name: &str, size: u64, typeflag: u8) -> [u8; BLOCK] {
        let mut header = [0u8; BLOCK];
        let name = name.as_bytes();
        let len = name.len().min(100);
        header[..len].copy_from_slice(&name[..len]);
        write_octal(&mut header[100..108], 0o644);
        write_octal(&mut header[108..116], 0);
        write_octal(&mut header[116..124], 0);
        write_octal(&mut header[124..136], size);
        write_octal(&mut header[136..148], 0);
        header[156] = typeflag;
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        for byte in &mut header[148..156] {
            *byte = b' ';
        }
        let checksum: u64 = header.iter().map(|byte| *byte as u64).sum();
        let text = format!("{checksum:06o}\0 ");
        header[148..156].copy_from_slice(text.as_bytes());
        header
    }

    #[derive(Default)]
    struct TarBuilder {
        bytes: Vec<u8>,
    }

    impl TarBuilder {
        fn new() -> Self {
            Self::default()
        }

        fn push_entry(&mut self, header: &[u8], data: &[u8]) {
            self.bytes.extend_from_slice(header);
            self.bytes.extend_from_slice(data);
            let padding = padding_for(data.len() as u64) as usize;
            self.bytes.extend(std::iter::repeat_n(0u8, padding));
        }

        fn add_file(&mut self, name: &str, data: &[u8]) -> &mut Self {
            let header = tar_header(name, data.len() as u64, b'0');
            self.push_entry(&header, data);
            self
        }

        /// A GNU long-name header followed by a truncated real header.
        fn add_long_named_file(&mut self, name: &str, data: &[u8]) -> &mut Self {
            let mut payload = name.as_bytes().to_vec();
            payload.push(0);
            let header = tar_header("././@LongLink", payload.len() as u64, b'L');
            self.push_entry(&header, &payload);
            self.add_file("truncated-name", data)
        }

        /// A pax extended header carrying `path`, then the real entry.
        fn add_pax_named_file(&mut self, name: &str, data: &[u8]) -> &mut Self {
            let record = pax_record("path", name);
            let header = tar_header("PaxHeaders/entry", record.len() as u64, b'x');
            self.push_entry(&header, record.as_bytes());
            self.add_file("truncated-name", data)
        }

        fn add_traversal(&mut self, name: &str, data: &[u8]) -> &mut Self {
            let header = tar_header(name, data.len() as u64, b'0');
            self.push_entry(&header, data);
            self
        }

        fn finish(mut self) -> Vec<u8> {
            self.bytes.extend(std::iter::repeat_n(0u8, 2 * BLOCK));
            self.bytes
        }
    }

    fn pax_record(key: &str, value: &str) -> String {
        let body = format!(" {key}={value}\n");
        let mut length = body.len() + 1;
        loop {
            let record = format!("{length}{body}");
            if record.len() == length {
                return record;
            }
            length = record.len();
        }
    }

    /// Gzip with stored-mode DEFLATE blocks, so tests need no compressor.
    fn gzip_stored(data: &[u8]) -> Vec<u8> {
        let mut out = vec![GZIP_MAGIC[0], GZIP_MAGIC[1], 8, 0, 0, 0, 0, 0, 0, 0xff];
        let mut chunks = data.chunks(65535).peekable();
        if data.is_empty() {
            out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
        }
        while let Some(chunk) = chunks.next() {
            let last = chunks.peek().is_none();
            out.push(u8::from(last));
            let len = chunk.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        out.extend_from_slice(&super::super::crc32(data).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out
    }

    /// Serves a fixture in memory; ranges past the end come back empty.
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
            let bytes = if start as usize >= self.bytes.len() {
                Vec::new()
            } else {
                let end = (end as usize).min(self.bytes.len() - 1);
                self.bytes[start as usize..=end].to_vec()
            };
            Box::pin(async move { Ok(bytes) })
        }
    }

    async fn analyze_bytes(bytes: Vec<u8>, name: &str) -> Result<ArchiveAnalysis, String> {
        let size = bytes.len() as u64;
        let reader = MemoryReader::new(bytes);
        analyze_with(&reader, "archive-1", name, size).await
    }

    async fn extract_bytes(
        analysis: &ArchiveAnalysis,
        bytes: Vec<u8>,
        index: usize,
    ) -> Result<Vec<u8>, String> {
        let reader = MemoryReader::new(bytes);
        let mut out = Vec::new();
        extract_with(&reader, &analysis.entries[index], &mut out).await?;
        Ok(out)
    }

    // -- plain TAR --------------------------------------------------------

    #[tokio::test]
    async fn plain_tar_indexes_video_entries_as_stored_ranges() {
        let mut builder = TarBuilder::new();
        builder.add_file("Show/Show.S01E01.mkv", b"first episode");
        builder.add_file("Show/poster.jpg", b"not a video");
        builder.add_file("Show/Show.S01E02.mkv", b"second episode");
        let bytes = builder.finish();
        let size = bytes.len() as u64;

        let analysis = analyze_bytes(bytes.clone(), "Show.tar").await.unwrap();

        assert_eq!(analysis.record.archive_format, "tar");
        assert_eq!(analysis.record.compression_type.as_deref(), Some("store"));
        assert_eq!(analysis.record.total_entries, 3);
        assert_eq!(analysis.record.video_entries, 2);
        assert_eq!(analysis.record.skipped_entries, 0);
        assert_eq!(analysis.record.last_error, None);

        assert_eq!(analysis.entries[0].path, "Show/Show.S01E01.mkv");
        assert_eq!(analysis.entries[0].name, "Show.S01E01.mkv");
        assert_eq!(analysis.entries[0].compression_method, entry::METHOD_STORE);
        assert_eq!(analysis.entries[0].local_header_offset, 0);
        assert_eq!(analysis.entries[0].data_start_offset, BLOCK as u64);
        assert_eq!(analysis.entries[0].uncompressed_size, 13);
        assert_eq!(analysis.entries[0].compressed_size, 13);
        assert_eq!(analysis.entries[0].crc32, 0);

        // The text entry sits between them: header + payload padded to a block.
        let second = &analysis.entries[1];
        assert_eq!(second.path, "Show/Show.S01E02.mkv");
        assert_eq!(second.data_start_offset, 5 * BLOCK as u64);
        assert!(second.data_start_offset < size);

        let extracted = extract_bytes(&analysis, bytes.clone(), 0).await.unwrap();
        assert_eq!(extracted, b"first episode");
        let second_bytes = extract_bytes(&analysis, bytes, 1).await.unwrap();
        assert_eq!(second_bytes, b"second episode");
    }

    #[tokio::test]
    async fn gnu_long_names_and_pax_paths_are_indexed() {
        let mut builder = TarBuilder::new();
        let long = "Show/Season 01/Show.S01E03.This.Name.Is.Far.Too.Long.For.A.Header.mkv";
        builder.add_long_named_file(long, b"gnu");
        let pax = "Show/Season 01/Show.S01E04.Pax.Named.Episode.mkv";
        builder.add_pax_named_file(pax, b"pax");
        let bytes = builder.finish();

        let analysis = analyze_bytes(bytes, "long.tar").await.unwrap();
        let paths: Vec<_> = analysis
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(paths, vec![long, pax]);
    }

    #[tokio::test]
    async fn traversal_and_absolute_paths_are_rejected() {
        let mut builder = TarBuilder::new();
        builder.add_traversal("../evil.mkv", b"bad");
        builder.add_traversal("/absolute.mkv", b"bad");
        builder.add_traversal("C:/drive.mkv", b"bad");
        builder.add_traversal("good/../evil2.mkv", b"bad");
        builder.add_file("good/Show.S01E01.mkv", b"good");
        let bytes = builder.finish();

        let analysis = analyze_bytes(bytes, "evil.tar").await.unwrap();
        assert_eq!(analysis.entries.len(), 1);
        assert_eq!(analysis.entries[0].path, "good/Show.S01E01.mkv");
        assert_eq!(analysis.record.skipped_entries, 4);
        for skipped in &analysis.skipped {
            assert!(
                matches!(&skipped.reason, entry::SkipReason::LocalHeader(message) if message.contains("unsafe entry path")),
                "{skipped:?}"
            );
        }
    }

    #[test]
    fn the_parser_reports_where_it_can_skip() {
        let mut builder = TarBuilder::new();
        builder.add_file("Show/Show.S01E01.mkv", &[7u8; 4096]);
        let bytes = builder.finish();
        let mut parser = TarParser::analyze();
        let header = &bytes[..BLOCK];
        parser.feed(header).unwrap();
        // Header parsed, payload untouched: jump to the next header.
        assert_eq!(parser.skip_target(), Some(4096 + BLOCK as u64));
        parser.skip_to(4096 + BLOCK as u64);
        assert_eq!(parser.skip_target(), None);
    }

    #[tokio::test]
    async fn a_truncated_archive_is_reported() {
        let mut builder = TarBuilder::new();
        builder.add_file("Show/Show.S01E01.mkv", &[0u8; 2048]);
        let mut bytes = builder.finish();
        bytes.truncate(BLOCK + 100);

        let error = analyze_bytes(bytes, "broken.tar").await.unwrap_err();
        assert!(error.contains("truncated"), "{error}");
    }

    #[tokio::test]
    async fn the_scan_cap_is_reported() {
        let reader = MemoryReader::new(vec![0u8; BLOCK]);
        let error = analyze_with(&reader, "id", "huge.tar", MAX_TAR_BYTES + 1)
            .await
            .unwrap_err();
        assert!(error.contains("scan cap"), "{error}");
        assert!(scan_cap_error(MAX_TAR_BYTES + 1).contains("2 GiB"));
    }

    // -- TAR.GZ -----------------------------------------------------------

    #[tokio::test]
    async fn gzip_tar_analyzes_and_extracts_one_entry() {
        let mut builder = TarBuilder::new();
        builder.add_file("Show/Show.S01E01.mkv", b"first gzip episode");
        builder.add_file("Show/note.txt", b"ignore me");
        builder.add_file("Show/Show.S01E02.mkv", b"second gzip episode");
        let tar = builder.finish();
        let gz = gzip_stored(&tar);
        let gz_size = gz.len() as u64;

        let analysis = analyze_bytes(gz.clone(), "Show.tgz").await.unwrap();
        assert_eq!(analysis.record.archive_format, "tar.gz");
        assert_eq!(analysis.record.compression_type.as_deref(), Some("gzip"));
        assert_eq!(analysis.entries.len(), 2);
        for entry in &analysis.entries {
            assert_eq!(entry.compression_method, EXTRACT_ONLY);
            assert_eq!(entry.data_start_offset, 0);
            assert_eq!(entry.compressed_size, gz_size);
        }

        let first = extract_bytes(&analysis, gz.clone(), 0).await.unwrap();
        assert_eq!(first, b"first gzip episode");
        let second = extract_bytes(&analysis, gz, 1).await.unwrap();
        assert_eq!(second, b"second gzip episode");
    }

    #[tokio::test]
    async fn gzip_with_extra_header_fields_is_read() {
        let mut builder = TarBuilder::new();
        builder.add_file("Show/Show.S01E01.mkv", b"payload");
        let tar = builder.finish();

        let mut gz = vec![GZIP_MAGIC[0], GZIP_MAGIC[1], 8, 0x1e, 0, 0, 0, 0, 0, 0xff];
        gz.extend_from_slice(&2u16.to_le_bytes()); // FEXTRA
        gz.extend_from_slice(b"ab");
        gz.extend_from_slice(b"name.txt\0"); // FNAME
        gz.extend_from_slice(b"a comment\0"); // FCOMMENT
        gz.extend_from_slice(&[0, 0]); // FHCRC
        // Stored DEFLATE block.
        gz.push(1);
        let len = tar.len() as u16;
        gz.extend_from_slice(&len.to_le_bytes());
        gz.extend_from_slice(&(!len).to_le_bytes());
        gz.extend_from_slice(&tar);
        gz.extend_from_slice(&super::super::crc32(&tar).to_le_bytes());
        gz.extend_from_slice(&(tar.len() as u32).to_le_bytes());

        let analysis = analyze_bytes(gz, "header.gz").await.unwrap();
        assert_eq!(analysis.entries.len(), 1);
        assert_eq!(analysis.entries[0].path, "Show/Show.S01E01.mkv");
    }

    #[tokio::test]
    async fn a_truncated_gzip_stream_is_reported() {
        let mut builder = TarBuilder::new();
        builder.add_file("Show/Show.S01E01.mkv", b"payload");
        let mut gz = gzip_stored(&builder.finish());
        gz.truncate(14);

        let error = analyze_bytes(gz, "broken.tgz").await.unwrap_err();
        assert!(!error.is_empty());
    }

    #[tokio::test]
    async fn a_missing_gzip_entry_is_reported() {
        let mut builder = TarBuilder::new();
        builder.add_file("Show/Show.S01E01.mkv", b"payload");
        let gz = gzip_stored(&builder.finish());
        let analysis = analyze_bytes(gz.clone(), "Show.tgz").await.unwrap();
        let mut entry = analysis.entries[0].clone();
        entry.path = "Show/Not.There.mkv".into();

        let reader = MemoryReader::new(gz);
        let mut out = Vec::new();
        let error = extract_with(&reader, &entry, &mut out).await.unwrap_err();
        assert!(error.contains("not found"), "{error}");
    }
}
