# Playing a video episode directly from inside a local ZIP

Research for a Tauri 2 / Rust backend + libmpv player on Windows.
Question: a local `.zip` (10-100 GB) holds one TV season; each episode is a
300 MB-4 GB `.mkv`/`.mp4`, Stored or Deflated. Can the app play an episode
from inside the zip without the user extracting episodes one by one?
Sources are primary (specs, official docs, upstream source) and cited inline.
Local Duvy code is cited by repo path where the integration sketch depends on it.

## Verdict

Yes, possible, and with no user-visible extraction step. The mechanism depends
on the entry's compression method, and the two cases are completely different:

- **Stored (method 0): trivially yes, with instant seeking.** The entry bytes
  are the file bytes, laid contiguously in the zip at a known offset. Serving
  them is "read this byte range of the zip file" - an O(1) `pread`/`lseek+read`,
  optionally zero-copy via mmap. Through a loopback HTTP Range server (or any
  seekable stream), mpv gets full seeking, including MP4 `moov`-at-end.
- **Deflated (method 8): yes for sequential play, no for cheap random seek.**
  Deflate has no random access by design (RFC 1951 states it "does not attempt
  to allow random access to compressed data"
  [RFC 1951 §1.1](https://www.rfc-editor.org/rfc/rfc1951.html)). Reaching byte
  *N* of the decompressed entry always means inflating from byte 0 and
  discarding. On a local NVMe that costs roughly 0.5-2 s per GB discarded
  (see Performance). The two sane designs are:
  1. **Extract-once-to-cache, then play the plain file** (what Duvy already
     does for *cloud* deflated entries), or
  2. **Loopback HTTP range server that translates Range -> inflate-from-start
     -> discard -> stream**, which starts instantly but makes every far seek
     re-pay the discard cost.

Recommended: **Stored -> loopback Range proxy over the local file (instant,
zero decompression); Deflate -> extract-once into the existing cache with a
fast inflate (instant seeking thereafter), optionally with the range+inflate
server as an instant-start path while the extraction runs.** A pipe to mpv
(stdin/`fd://`) is the worst option: it throws away seeking entirely and
breaks MP4s whose `moov` atom is at the end.

One shortcut exists and must be evaluated first: mpv itself ships an
`archive://` stream (libarchive-backed) that plays a named entry inside a zip
with no code on our side, and its seek fallback (reopen + read-and-discard
forward) is exactly design (2) above
([mpv manual, Protocols](https://mpv.io/manual/stable/);
[mpv `stream/stream_libarchive.c`](https://github.com/mpv-player/mpv/blob/master/stream/stream_libarchive.c)).
Whether it is available depends on the bundled libmpv build having the
libarchive feature; mpv's own Windows CI build enables it
([mpv `ci/build-mingw64-full.sh`](https://github.com/mpv-player/mpv/blob/master/ci/build-mingw64-full.sh)),
but Duvy's libmpv is a pinned third-party build
(`scripts/fetch-libmpv.ps1`), so this must be verified on the actual DLL
(`--list-protocols`, enabled-features log line) before relying on it. Even if
present, mpv's archive seek quality is the weak point (see Precedents), and
Duvy's `validate_media_url` currently only allows http/https/file URLs
(`src-tauri/src/player.rs`), so `archive://` would need an allowlist change.

## 1. ZIP format: why random access to one entry is cheap (local file)

A zip is `[local file header + file data (+ data descriptor)]` repeated per
entry, followed by one **central directory** and an **end-of-central-directory
(EOCD)** record
([APPNOTE §4.3.6](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT)).

- The **central directory** (at the end of the file) lists every entry with
  its compression method, CRC-32, compressed/uncompressed sizes, and the
  **relative offset of its local header**
  ([APPNOTE §4.3.12](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT)).
  Finding it is one seek to the tail + a scan back for the EOCD signature -
  cost depends on the number of entries, not on archive size. This is exactly
  what Duvy's parser does: `find_eocd`, `parse_central_directory`,
  `parse_local_file_header` in `src-tauri/src/cloud/archive/zip.rs`.
- The **local file header** immediately precedes each entry's data; the data
  starts at `local_header_offset + 30 + filename_len + extra_len`
  ([APPNOTE §4.3.7-4.3.8](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT);
  Duvy's `LocalFileHeaderInfo.data_start_offset` computes the same value).
- A **data descriptor** follows the data only when general-purpose bit 3 is
  set - needed when the writer could not seek while writing (e.g. writing to
  a pipe); the spec says it "SHOULD be used only when it was not possible to
  seek in the output .ZIP file"
  ([APPNOTE §4.3.9.1](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT)).
  For a local file the central directory is authoritative, so descriptors
  are irrelevant to random access. They only matter to *streaming* readers:
  without the central directory there are no sizes/CRC for such entries, and
  a purely streaming reader cannot handle Stored+data-descriptor at all
  ([async_zip stream reader docs](https://docs.rs/async_zip/latest/async_zip/base/read/stream/)).
- **ZIP64**: classic fields are 32-bit (sizes/offsets, max 4 GiB - 1) and
  16-bit (entry count, max 65,535). When a value does not fit, the field
  holds the all-ones sentinel (`0xFFFFFFFF`/`0xFFFF`) and the real 64-bit
  value lives in a ZIP64 extended-information extra field (id `0x0001`) or in
  the ZIP64 EOCD record + locator before the classic EOCD
  ([APPNOTE §4.3.9.2, §4.4.1.4, §4.2](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT)).
  A 10-100 GB season zip *will* be ZIP64 (offsets pass 4 GiB immediately);
  Duvy's parser already handles the locator/record and per-entry ZIP64 extra
  fields (`find_eocd`, `parse_zip64_extra` in `cloud/archive/zip.rs`).

Compression methods ([APPNOTE §4.4.5](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT)):
`0` Stored, `8` Deflate, `9` Deflate64, `12` BZip2, `14` LZMA, `93` Zstandard,
`95` XZ, `98` PPMd, `99` AES encryption marker; 1-6 are legacy
(Shrink/Reduce/Implode). Each entry is compressed **independently**, which is
what makes per-entry random access possible at all - the same property
libarchive's FormatZip notes: zip "was one of the first formats to attempt to
support both efficient streaming and fast random access... Compressing each
file separately simplifies random access"
([libarchive FormatZip wiki](https://github.com/libarchive/libarchive/wiki/FormatZip)).

## 2. Stored vs Deflate: the seek mechanics

### Stored (0): zero decompression, true random access

Compressed size == uncompressed size (unless encrypted); the entry range
`[data_start, data_start + compressed_size)` *is* the episode file
([APPNOTE §4.4.5](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT)).
Any seek inside the episode maps to `data_start + offset` inside the zip -
one `seek_read`. It can be:

- served byte-for-byte through a range proxy (Duvy already does this for
  cloud Stored entries, `resolve_archive` + `UpstreamSpec` in
  `src-tauri/src/cloud/playback.rs` / `proxy.rs`), or
- memory-mapped: `memmap2::MmapOptions::new().offset(data_start).len(size).map(&file)`
  gives a `&[u8]` slice over exactly the episode bytes with page-fault-driven
  reads and no copies ([memmap2 docs](https://docs.rs/memmap2/latest/memmap2/)).
  Note `map` is `unsafe` because another process mutating the file under the
  mapping is UB; for a read-only local media file opened read-only this is
  the standard accepted risk, and `pread`-style reads avoid it entirely.

CRC-32 on a Stored entry can only be verified by reading the whole entry -
skip it during playback (verify on extract, if ever).

### Deflate (8) and everything else: sequential only

Deflate is LZ77 + Huffman over a 32 KiB sliding window; decoding byte *N*
requires all preceding symbols to rebuild bit position, Huffman block state,
and window contents. The format explicitly does not attempt random access
([RFC 1951 §1.1](https://www.rfc-editor.org/rfc/rfc1951.html)).
Consequences:

- **Forward seek** within an entry = inflate and discard up to the target.
  **Backward seek** = restart inflate from entry start. There is no shortcut;
  no index of deflate block boundaries is stored in zip (unlike, e.g.,
  gzip members or zstd frames, zip carries no per-block offsets).
- The same applies to Deflate64 (9), BZip2 (12), LZMA (14), Zstd (93),
  XZ (95), PPMd (98) - all are sequential streams per entry. BZip2/LZMA are
  also far slower per byte than Deflate (relevant to the Performance section).
- Only Stored (0) is O(1)-seekable. Any design claiming "seekable reader over
  a deflated entry" is either discarding internally or lying.

The Rust `zip` crate encodes exactly this limitation: `ZipArchive::by_index_seek`
/ `by_name_seek` return a seekable `ZipFileSeek` **only for Stored entries**;
every other method returns
`ZipError::UnsupportedArchive("Seekable compressed files are not yet supported")`
([zip-rs source, `by_index_seek`](https://docs.rs/zip/latest/src/zip/read/zip_archive.rs.html);
[ZipFileSeek docs](https://docs.rs/zip/latest/zip/read/struct.ZipFileSeek.html)).
Duvy's entry policy mirrors it: `SUPPORTED_METHODS = &[0, 8]` with everything
else rejected at index time (`src-tauri/src/cloud/archive/entry.rs`).

## 3. Rust crates (state as of Dec 2026)

### `zip` (zip-rs / zip2) - the standard choice

- API: `ZipArchive::new(reader: Read + Seek)` parses the central directory;
  `len()`, `by_index(i)`, `by_name(name)`, `by_index_raw(i)` (compressed
  bytes, no decompression), `by_index_seek(i)` / `by_name_seek(name)`
  (Stored-only, above), `by_index_decrypt(i, password)`
  ([ZipArchive docs](https://docs.rs/zip/latest/zip/read/struct.ZipArchive.html)).
  `by_index` returns a `Read` (not `Seek`) that inflates from the entry start -
  perfect for extract-once and for streaming-play; per-entry metadata exposes
  `name()`, `size()`, `compressed_size()`, `compression()`, `crc32()`.
- `CompressionMethod` is a non-exhaustive enum: `Stored`, `Deflated`,
  `Deflate64`, `Bzip2`, `Aes`, `Zstd`, `Lzma`, `Shrink`, `Reduce(u8)`,
  `Implode`, `Xz`, `Ppmd`, `Unsupported(u16)`
  ([docs](https://docs.rs/zip/latest/zip/enum.CompressionMethod.html)).
  Reading is supported for Stored, Deflate, Deflate64 (decode-only), BZip2,
  Zstandard, LZMA, XZ, PPMd, legacy Shrink/Reduce/Implode, AES and ZipCrypto;
  **multi-disk archives are currently unsupported**
  ([crate README / docs.rs](https://github.com/zip-rs/zip2)).
- Default features enable `aes-crypto`, `bzip2`, `deflate`, `deflate64`,
  `lzma`, `ppmd`, `time`, `xz`, `zstd`
  ([docs.rs features](https://docs.rs/zip/latest/zip/)). The `deflate`
  implementation is unspecified and may change (flate2-based `deflate-flate2`
  with a selectable backend, or zopfli for quality 10-264); decode speed is
  backend-dependent - see Performance.
- Streaming mode exists for non-seekable inputs
  (`read_zipfile_from_stream*`, `ZipStreamReader`) - not needed here, local
  files are seekable.
- Note: `zip` 9.1.3 already appears in Duvy's `Cargo.lock` transitively; it is
  not a direct dependency in `src-tauri/Cargo.toml` (the cloud code uses the
  hand-written parser + inflate instead).

### `async_zip`

- Seekable reader: `ZipArchiveReader::open(reader)` over
  `AsyncBufRead + AsyncSeek + Unpin`, then `file(index)` /
  `file_oneshot(index)`; metadata via `cdrs()` / `find(name)`; `ZipArchiveFactory`
  allows concurrent readers over independent handles
  ([docs](https://docs.rs/async_zip/latest/async_zip/base/read1/seek/struct.ZipArchiveReader.html)).
- Also has a non-seekable streaming reader with the data-descriptor
  limitations noted in §1 ([docs](https://docs.rs/async_zip/latest/async_zip/base/read/stream/)).
- Caveat: the 0.0.x line has API churn - the old `read::seek` module is
  deprecated in favour of `read1::seek` as of 0.0.19
  ([docs](https://docs.rs/async_zip/latest/async_zip/base/read/seek/struct.ZipFileReader.html)).
  It solves the *async I/O plumbing* problem, not the seek-discards problem:
  its entry readers are still sequential inflate streams.

### Others considered

- `memmap2` - for the Stored zero-copy path ([docs](https://docs.rs/memmap2/latest/memmap2/)).
- `flate2` - only if hand-rolling inflate; prefer `zip`'s reader or a
  zlib-rs/libdeflate-backed `flate2` decoder over a pure-Rust slow path
  (see the warning about Duvy's current hand-written inflate in Performance).
- `libarchive` via FFI - not recommended: pulls a C dependency and a second
  archive implementation when `zip` + the existing parser already cover
  Stored/Deflate. mpv/VLC/Kodi use it (Precedents) because they need many
  formats; Duvy already decided Stored+Deflate only.

## 4. mpv / libmpv: how media can reach the player, and what seeking survives

mpv's input options ([mpv manual - Protocols](https://mpv.io/manual/stable/)):

| Route | Seekable? | Notes |
|---|---|---|
| Plain local file path / `file://` | Yes | The gold standard; every demuxer feature works. |
| `http://127.0.0.1:port/token/stream` with Range support | Yes | mpv's HTTP client issues byte-range requests; seek = new Range request. mpv disables seeking when "it's an http stream with a server that doesn't support range requests" ([manual, `--force-seekable`](https://mpv.io/manual/stable/)). |
| `archive://<zip>\|<entry>` (libarchive builds only) | "Emulated" | mpv reopens the archive and reads/discards forward on seek; see Precedents. |
| `-` (stdin) / `fd://<n>` | No | "The name `-` itself is interpreted as stdin... suitable for playing data piped to stdin" ([manual, Paths](https://mpv.io/manual/stable/)); `fd://123` reads an arbitrary fd the same way. A pipe cannot seek: FFmpeg's pipe protocol likewise has no seek support, and formats like MOV fail outright on non-seekable *output* ([FFmpeg protocols docs](https://ffmpeg.org/ffmpeg-protocols.html)). |
| `slice://start-end@URL` | On seekable sources only | "Only works with seekable streams" ([manual](https://mpv.io/manual/stable/)) - irrelevant here, the HTTP server already slices. |

Behaviour of the non-seekable routes:

- mpv normally **disables seeking entirely** for streams it believes are not
  seekable (pipe, HTTP without ranges). `--force-seekable=yes` "can forcibly
  enable it. For seeks within the cache, there's a good chance of success" -
  i.e. only seeks into already-demuxer-cached bytes can work
  ([manual](https://mpv.io/manual/stable/)). `--demuxer-seekable-cache=yes`
  and `--cache=yes` extend that cached window; they do not make a pipe
  seekable beyond what has passed through it
  ([manual, `--demuxer-seekable-cache`](https://mpv.io/manual/stable/)).
- Embedding caveat for Tauri/libmpv: mpv runs *in-process*
  (`libmpv2` crate, `src-tauri/src/player.rs` `loadfile`), so stdin is the
  app's stdin and `fd://` is a Unix-process concept; on Windows the practical
  in-process routes are a plain file path, an `http://127.0.0.1` URL our own
  Rust server answers, or `archive://` if present. Feeding a pipe would mean
  a writer thread in Rust plus fighting mpv's console-control disabling -
  all downside, no upside.
- FFmpeg under the hood agrees: the `fd` protocol only gains seek support
  "if it corresponding to a regular file"
  ([FFmpeg protocols - fd](https://ffmpeg.org/ffmpeg-protocols.html)). A pipe
  is a pipe.

### Container matters: MKV vs MP4

Given a *seekable byte stream* (file or Range HTTP), both containers seek
normally - the demuxer asks for byte ranges and the server answers. Given a
*non-seekable stream* (pipe, or a Range server that cannot actually jump),
they diverge:

- **MP4/MOV**: sample tables live in the `moov` atom, very often at the *end*
  of the file (`mdat` first). A demuxer must seek to the tail before it can
  identify streams or seek at all; on a pipe, such files fail with
  "Invalid data found when processing input" / partial-file errors unless
  `moov` was moved to the front (`+faststart`). FFmpeg's MOV demuxer also
  only parses chapters "when input is seekable"
  ([FFmpeg demuxers docs](https://ffmpeg.org/ffmpeg-formats.html)). This is
  the single most common "plays in VLC, dies from stdin" case.
- **Matroska (MKV/WebM)**: designed to start playing before any index is
  read - `Info`/`Tracks`/`Cluster`s come first, `Cues` (the keyframe index)
  and `SeekHead` may be at the end and are loaded lazily ("The index can be
  loaded only when seeking is requested the first time")
  ([Matroska streaming](https://www.matroska.org/technical/streaming.html);
  [Cues](https://www.matroska.org/technical/cues.html);
  [RFC 9559](https://www.rfc-editor.org/rfc/rfc9559.html)). Sequential
  playback from a pipe works; seeking without `Cues` requires scanning
  ("hunt and peck"), and a stream with neither `SeekHead` nor `Cues` near
  the start "SHOULD be considered non-seekable"
  ([Matroska streaming](https://www.matroska.org/technical/streaming.html)).

Net: **anything that preserves byte-level random access (local file, true
Range server) makes container choice irrelevant. Anything pipe-like will
eventually break on an MP4**, and will degrade MKV seeking to scan/discard.

## 5. Precedents: how existing players do it

- **mpv `archive://`** (the closest precedent, and the cautionary tale).
  `stream/stream_libarchive.c` opens the archive through libarchive with
  read/skip/seek callbacks over the underlying stream. On entry seek it
  first tries `archive_seek_data`; on failure it logs "possibly unsupported
  seeking - switching to reopening", marks the seek broken, reopens the
  archive from the start, and for forward seeks **reads and discards in
  4 KiB chunks** until the target (`archive_entry_seek`, with the comment
  "libarchive can't seek in most formats"). Backward seeks always reopen.
  Real-world reports match this: seeking inside multi-volume RARs fails with
  "Seek failed" / truncated-data errors, and mpv maintainers steer users to
  decompress first when scrubbing matters
  ([mpv issues #8280](https://github.com/mpv-player/mpv/issues/8280),
  [#7730](https://github.com/mpv-player/mpv/issues/7730);
  [source](https://github.com/mpv-player/mpv/blob/master/stream/stream_libarchive.c)).
  It also explicitly prefers libarchive's *streaming* zip reader and enables
  the *seekable* (central-directory) reader only as a last resort, because
  the seekable reader seeks to the end of the file, which is annoying over
  HTTP or multi-volume setups (same source).
- **VLC**: same architecture - a libarchive-based stream extractor
  ([`stream_extractor/archive.c`](https://code.videolan.org/videolan/vlc/blob/master/modules/stream_extractor/archive.c))
  replaced the legacy minizip/rar access modules (VLC 3.0 NEWS: "Support
  decompression and extraction through libarchive (tar, zip, rar...)"). It
  only registers a seek callback when the underlying source is seekable,
  and skip falls back to read-and-discard when it is not. Legacy
  uncompressed-RAR direct playback was removed in favour of libarchive.
- **libarchive itself** offers both readers: `archive_read_support_format_zip_streamable`
  (local headers only, works on pipes, loses permissions/some extra fields,
  poor with self-extracting archives) and
  `archive_read_support_format_zip_seekable` (reads the central directory
  first, requires a seek callback that *actually* works - the wiki warns
  that `fseek` on pipes "will confuse libarchive's internal position
  tracking")
  ([libarchive manpage](https://github.com/libarchive/libarchive/blob/master/libarchive/archive_read_format.3);
  [FormatZip wiki](https://github.com/libarchive/libarchive/wiki/FormatZip)).
  So yes, libarchive can stream a zip entry - but "stream" still means
  forward-only inflate.
- **Kodi**: archive access is a VFS add-on, `vfs.libarchive`
  ([repo](https://github.com/xbmc/vfs.libarchive);
  [Kodi wiki](https://kodi.wiki/view/Add-on:Archive_support)), presenting
  archives as folders over libarchive. Same forward-inflate economics;
  playback cores that lack VFS support historically could not play from
  zips at all, which is why Kodi grew the VFS layer.
- **Jellyfin / Emby**: no native archive playback. Jellyfin's long-standing
  feature request for media-in-rar remains unsupported out of the box
  (maintainer answer: use something like `rar2fs`; the issue was closed
  without implementing direct playback)
  ([jellyfin#85](https://github.com/jellyfin/jellyfin/issues/85);
  [forum](https://forum.jellyfin.org/t-reading-from-archives)). Emby states
  the same: it cannot unzip or play from zip
  ([Emby forum](https://emby.media/community/topic/133516-zips-on-emby)).
  Server products extract or mount; they do not stream-inflate with seeking.
- **FUSE mounts** (`rar2fs`, Google's `fuse-archive`): expose entries as
  ordinary files to any player, which is elegant on Linux. rar2fs is
  explicit that "full media seek support (aka. indexing) is only available
  for non-compressed plaintext archives" and compressed/encrypted support
  is best-effort ([rar2fs](https://hasse69.github.io/rar2fs/)). On Windows
  there is no kernel FUSE; WinFsp/Dokan would be required, plus per-read
  inflate-discard anyway for compressed entries. Not viable as a Tauri app
  feature. `fuse-archive` has the same shape
  ([repo](https://github.com/google/fuse-archive)).

Pattern across all precedents: **Stored entries get real seeking; compressed
entries get sequential streaming with reopen-and-discard seeking, or
extraction.** Nobody has a magic mid-entry deflate seek, because there isn't one.

## 6. Performance reality

Inflate throughput (one core, current implementations): a 2026 benchmark of
Rust-ecosystem deflate decoders on 1 MiB mixed/photo inputs measures
~1.3-1.8 ms/MiB for libdeflate/zlib-rs/flate2/miniz_oxide class decoders,
i.e. roughly **550-750 MB/s** worst-case-ish synthetic data; plan on
**200-600 MB/s** for real video bytes through a buffered reader
([zenflate benchmark suite](https://github.com/imazen/zenflate/blob/main/benchmarks/deflate_rust_ecosystem_2026-07-13.md)).
Video files are already entropy-coded by their codec, so Deflate on them
typically saves ~0-5% size (RFC 1951's worst case is +0.015% expansion
([RFC 1951 §1.1](https://www.rfc-editor.org/rfc/rfc1951.html))) - the zip
layer is almost pure overhead for video, which is why Stored zips are common
for media and why the waste below matters.

Derived costs (estimates from the throughput above; verify on target hardware):

| Scenario | Cost |
|---|---|
| Sequential playback, any method | Trivial. A 25 Mbit/s 4K stream is ~3 MB/s; even a 100 MB/s inflate is 30x headroom. CPU is not the issue while playing forward. |
| Seek to 90% in a 4 GB deflated episode | Discard 3.6 GB of inflate: ~6 s at 600 MB/s, ~18 s at 200 MB/s. Every far seek, every time. |
| Seek to 90% in a 300 MB deflated episode | Discard 270 MB: ~0.5-1.4 s. Acceptable-ish, still a visible hitch. |
| Seek in a Stored episode (any size) | One `seek_read` to `data_start + offset`. ~0 ms. |
| Extract-once a 4 GB episode to cache | Inflate 4 GB (~7-20 s at 200-600 MB/s) overlapped with NVMe write (~1-3 s at 1.5-3 GB/s). Paid once; every later seek/play is a plain file. This is the "downloading/extracting" progress Duvy already shows for cloud deflate (`prepare_deflate` progress events). |
| Loopback HTTP overhead | Negligible next to inflate/NVMe; loopback TCP sustains GB/s. Keep-alive not required; mpv reconnects per seek (RFC 9110 range model, §7). |

Warning specific to this codebase: Duvy's current hand-written inflate
(`cloud/archive/mod.rs`, `inflate`/`Window::push`) writes **one byte per
`write_all(&[byte])`** behind a `BufWriter` and decodes Huffman symbols
bit-by-bit in safe Rust. That is fine for correctness tests and small cloud
entries, but it is orders of magnitude away from 200+ MB/s - do not reuse it
for 4 GB episode extraction or streaming. Use the `zip` crate's buffered
reader (flate2 backend selectable, zlib-rs/libdeflate class) or `flate2`
directly. (Estimate only - benchmark before/after; the shape of the code
guarantees it cannot be in the same class as a table-driven inflate.)

Mitigations that change the economics:

- **Extract-once + cache** (best for repeated scrubbing/resume): pay inflate
  once, seek free forever, reuse Duvy's existing cache pin/enforce machinery.
- **Range+inflate-discard server** (best for instant start, watch-once):
  zero wait to first frame, far seeks re-pay discard. A hybrid (stream now,
  extract in background, next play from cache) gets both; see §9.
- **mpv demuxer cache** (`--cache=yes --demuxer-seekable-cache=yes`): absorbs
  *short* seeks inside already-delivered bytes for any source; does nothing
  for far seeks on a pipe ([mpv manual](https://mpv.io/manual/stable/)).

## 7. Approach comparison

| Approach | Start latency | Forward seek | Backward seek | MP4 moov-at-end | CPU/disk cost | Complexity |
|---|---|---|---|---|---|---|
| (a) Pipe entry bytes to mpv stdin/`fd://` | Fast (seq.) | Discard-read through pipe; UI often disables seek | Impossible | **Fails** | Inflate once, sequential | Low code, bad UX; in-process libmpv stdin conflicts |
| (b) Extract single episode to cache temp file, play file | Wait for full extract (~seconds/GB) | Instant | Instant | Works | Inflate once + write episode to disk | Low - Duvy already has this for cloud |
| (c) Loopback HTTP Range server, inflate-discard per Range | Instant | Discard-inflate to offset | Restart inflate | Works | Inflate re-paid per seek; no disk write | Medium - reuse `proxy.rs` shape |
| (d) Stored-only fast path: Range proxy / mmap slice over `[data_start, +size)` | Instant | Instant | Instant | Works | None (NVMe reads only) | Low - reuse `proxy.rs` with local-file upstream |
| (e) mpv `archive://` (if libarchive in bundled DLL) | Instant | Reopen+discard (4 KiB reads) | Reopen+discard | Works if seek emulation holds | Same as (c), inside mpv/libarchive | Zero Rust code; depends on third-party build feature; allowlist change; seek bugs precedent |

RAM-only variants (whole episode in memory) are out: 300 MB-4 GB per episode
is not a sane in-memory budget next to libmpv itself.

## 8. Edge cases and risks

- **ZIP64**: mandatory beyond 4 GiB archive offset / entry size; sentinel
  fields must be resolved before any offset math, with checked arithmetic.
  Duvy's parser does this; `zip` crate does too. Entry-count limit 65,535
  (classic) lifted by ZIP64 EOCD; Duvy additionally caps at 10,000 indexed
  entries (`entry.rs::MAX_ENTRIES`).
- **Encrypted entries**: general-purpose bit 0 (ZipCrypto, deprecated) or
  method 99 (AES AE-1/AE-2). `zip` crate can decrypt AES with
  `by_index_decrypt` (`aes-crypto` feature, on by default) and ZipCrypto
  with a loud warning - its docs note the algorithm was not
  correctness-reviewed, passwords are only checked with 1/256 certainty,
  and wrong passwords sometimes "succeed"
  ([ZipArchive docs](https://docs.rs/zip/latest/zip/read/struct.ZipArchive.html)).
  Duvy currently rejects encrypted entries at index time
  (`SkipReason::Encrypted`). Recommendation: keep rejecting in v1; password
  prompt + decrypt-streaming is a separate feature (decryption also breaks
  the Stored zero-copy path - ciphertext is not the media bytes).
- **Unsupported methods** (BZip2/LZMA/Zstd entries from 7-Zip/WinZip-made
  zips): rejectable at index time with a named reason (Duvy already does:
  `SkipReason::UnsupportedMethod`). If ever supported, they join the
  Deflate column: sequential inflate, discard-seek, slower per byte.
- **Multi-disk / split zips** (`.z01`, `.zip.001`, spanned): `zip` crate
  lists multi-disk as unsupported ([README](https://github.com/zip-rs/zip2));
  Duvy's parser assumes one file. Reject `disk_start != 0` entries/archives
  explicitly rather than misreading offsets.
- **Self-extracting zips** (executable prefix): local-header offsets in the
  central directory are relative to the archive start, not file start;
  readers must apply an archive-offset correction (`zip` crate:
  `ArchiveOffset`; libarchive's seekable reader handles SFX, its streaming
  reader does not
  ([FormatZip wiki](https://github.com/libarchive/libarchive/wiki/FormatZip))).
  Duvy's parser computes absolute offsets from the CD as stored - verify
  against an SFX fixture if SFX support is ever claimed; otherwise out of scope.
- **Data descriptors / lying local headers**: trust the central directory for
  sizes/method/CRC, use the local header only for `data_start` (name/extra
  lengths). Duvy's `analyze_with` already follows this split.
- **Zip bombs / hostile metadata**: cap uncompressed size before allocating
  or writing (Duvy: `MAX_ENTRY_SIZE_BYTES` 50 GiB, CD size cap 256 MiB);
  verify CRC+size after a full extract (existing `extract_entry` does);
  a Range server must clamp every span to `[0, uncompressed_size)` and use
  checked `data_start + span` arithmetic (existing `entry_range` pattern).
- **Duplicate entry names**: zip permits them; index by entry index/offset,
  not by name alone.
- **Filename encoding**: non-UTF-8 names without the UTF-8 flag (bit 11) are
  common in the wild; Duvy's parser rejects invalid UTF-8. Fine for v1.
- **Concurrent Range requests**: mpv/FFmpeg may open overlapping reads
  (header probe + media). The server needs per-connection independent file
  handles/decoders and a connection cap (Duvy's proxy caps at 32 concurrent
  connections with a semaphore - reuse that shape).
- **Resume position**: mpv resume is a seek; with (b)/(d) it is free, with
  (c) a 90%-through resume costs a 90% discard before first frame - another
  argument for extract-once on deflate.

## 9. Recommended integration design (Tauri/Rust backend + libmpv)

This fits what Duvy already has; it is an extension of the cloud archive
pipeline from "remote RangeReader over Drive/DDL" to "local file", not a new
subsystem. Relevant existing pieces:

- Central-directory parser + local-header offset math:
  `src-tauri/src/cloud/archive/zip.rs` (`find_eocd`, `parse_central_directory`,
  `parse_local_file_header`) - already ZIP64-complete.
- Indexed entry model persisted with everything playback needs:
  `zip_data_start_offset`, `zip_compressed_size`, `zip_uncompressed_size`,
  `zip_crc32`, `zip_compression_method` (`src-tauri/src/db.rs`, `cloud/library.rs`);
  in-memory form `IndexedEntry` in `cloud/archive/mod.rs`.
- Range abstraction: `RangeReader` trait (`read_range(start, end)`) with a
  Drive impl - a local-file impl is the same trait over `tokio::fs::File`
  (`seek` + `read_exact`, or Windows `seek_read`).
- Loopback proxy: `src-tauri/src/cloud/proxy.rs` - `TcpListener` on
  `127.0.0.1:0`, unguessable 32-byte token path, single-range parsing
  (`parse_range`/`resolve_range`: closed/open/suffix, 416 on invalid),
  `206` + `Content-Range` + `Accept-Ranges: bytes` per RFC 9110 §14/§15.3.7
  ([RFC 9110](https://www.rfc-editor.org/rfc/rfc9110.html)), connection cap,
  cancellation registry. mpv already plays these URLs via `loadfile`
  (`player.rs::spawn`), and `validate_media_url` accepts `http://127.0.0.1...`.
- Cache: `cloud/cache.rs` (`CacheKey`, `Prepare::{download_path, part_path,
  finalize}`, pin/enforce) and the cloud playback split in
  `resolve_archive`: **Stored -> proxy range; Deflate -> `prepare_deflate`
  extract-once to cache, play local file**.

### Local-zip playback flow

1. **Index** the local zip with the existing pipeline (`analyze_with` over a
   `LocalFileRangeReader`): tail -> EOCD (ZIP64-aware) -> central directory
   -> per-video local header -> `data_start_offset`. Keep the
   Stored/Deflate-only policy (`entry.rs::SUPPORTED_METHODS`), encrypted and
   multi-disk rejection, size caps. Persist the same `zip_*` fields.
   One seek to the tail + CD read indexes a 100 GB archive in milliseconds;
   no episode bytes are touched.
2. **Stored entry -> loopback range proxy over the local file (approach d).**
   Generalize `UpstreamSpec` with a local-file upstream variant:
   entry-relative Range `[start, end]` maps to absolute
   `[data_start + start, data_start + end]` clamped to `compressed_size`,
   served with `seek_read` per connection (independent handle per
   connection). No decompression, no disk write, instant seeks, MP4-safe.
   This is byte-identical to the existing cloud Stored path except the
   upstream is `_impl Read+Seek` locally instead of a Drive range fetch.
   (Optionally hint mpv with `--cache=yes` so short back-seeks inside the
   demuxer cache do not even round-trip.)
3. **Deflated entry -> extract once to cache, play the file (approach b),
   reusing `prepare_deflate` mechanics with a local reader and a fast
   decoder.** Stream the compressed range from the local file through the
   `zip` crate's `by_index` reader (or `flate2` DeflateDecoder with a
   zlib-rs/libdeflate backend) into `Prepare::part_path`, verify
   size+CRC against the CD, `finalize`, pin. Show the existing
   `emit_prepare` progress phases. Then `loadfile` the cached plain file -
   every seek, resume, and remux path behaves exactly like a normal file.
   Do **not** route 4 GB through the hand-written byte-at-a-time inflate
   (Performance warning).
4. **Optional instant-start for large deflated episodes (approach c,
   hybrid)**: serve the same loopback URL backed by an inflate-discard
   range handler while a background extraction fills the cache:
   per Range request, open the entry at `data_start`, wrap
   `take(compressed_size)` in a DeflateDecoder, `io::copy` exactly
   `span.start` bytes to a sink (in large buffers, cancellable), then stream
   `span.len` bytes. If the cache `finalize` lands first, later plays use
   the file. Ship this only if the extract-wait in step 3 proves to be a
   real UX problem; it is strictly more code (per-connection decoder state,
   discard cancellation, no CRC verification possible on partial serves)
   for a better first-frame time. A cheaper variant of the hybrid: start
   extraction in the background at *index* time for the first episode only.
5. **mpv side**: no changes for steps 2-3 - `loadfile <url-or-path> replace`
   as today (`player.rs`). Set `--cache=yes` +
   `--demuxer-seekable-cache=yes` for proxy/archive-ish sources so short
   seeks stay in the demuxer cache. Do **not** use stdin/`fd://`, and do not
   set `--force-seekable` (that flag exists to paper over non-seekable
   sources by enabling cache-only seeks
   ([mpv manual](https://mpv.io/manual/stable/)) - our sources are genuinely
   seekable or genuinely files).
6. **Only if verified**: if the pinned libmpv DLL is confirmed to include
   libarchive (`archive://` in `--list-protocols`, `libarchive` in enabled
   features), `archive://<zip>|<entry>` is a zero-code fallback for ad-hoc
   playback - but per mpv's own seek implementation it reopens and discards
   on every seek, inherits libarchive's multi-volume/seek fragility, and
   bypasses Duvy's indexing/caps/CRC policy. Treat as an experiment, not
   the design.

### Handler sketch (deflate range translation, approach c)

```text
on Range: bytes=S-E        (entry-relative, already resolved/clamped)
  f = File::open(zip_path)                      // per connection
  f.seek(data_start)
  dec = DeflateDecoder::new(f.take(compressed_size))
  discard_exact(&mut dec, S)                    // copy to sink, cancellable
  reply 206, Content-Range: bytes S-E/uncompressed_size
  copy_n(&mut dec, E - S + 1) -> socket         // stop at entry end
```

Stored handler is the same minus the decoder/discard:
`seek_read` at `data_start + S`, copy `E - S + 1` bytes. HEAD answers from
CD metadata alone (no reads). Suffix ranges resolve against
`uncompressed_size` from the CD - free, because the CD is known up front
(this is why Duvy's proxy can answer suffix ranges against the entry rather
than the archive file).

### Verification checklist before building

- Confirm the bundled libmpv's feature set (`libarchive` present or not)
  to settle approach (e) as experiment vs dead end.
- Benchmark `zip` crate `by_index` inflate throughput on a real 4 GB
  deflated episode on the target class of machine; confirm the
  200-600 MB/s planning band and the extract-once wait time.
- Fixture-test MP4-with-trailing-`moov` and MKV-with-trailing-`Cues`
  through each path (Stored proxy, deflate extract, deflate range) -
  including resume-at-90% and chapter seeks.
- Reject-path fixtures: ZIP64 >4 GiB offset, encrypted entry, method 9/12/14
  entry, multi-disk CD, data-descriptor entry written by a streaming writer.

## Sources

ZIP format: [APPNOTE 6.3.x (PKWARE)](https://pkwaredownloads.blob.core.windows.net/pkware-general/Documentation/APPNOTE-6.3.8.TXT) -
[Deflate RFC 1951](https://www.rfc-editor.org/rfc/rfc1951.html) -
[HTTP RFC 9110 §14, §15.3](https://www.rfc-editor.org/rfc/rfc9110.html) -
[Matroska RFC 9559](https://www.rfc-editor.org/rfc/rfc9559.html),
[streaming](https://www.matroska.org/technical/streaming.html),
[Cues](https://www.matroska.org/technical/cues.html) -
[FFmpeg protocols](https://ffmpeg.org/ffmpeg-protocols.html),
[demuxers](https://ffmpeg.org/ffmpeg-formats.html) -
[mpv manual](https://mpv.io/manual/stable/),
[mpv stream_libarchive.c](https://github.com/mpv-player/mpv/blob/master/stream/stream_libarchive.c),
[mpv Windows CI (libarchive enabled)](https://github.com/mpv-player/mpv/blob/master/ci/build-mingw64-full.sh) -
[zip-rs docs](https://docs.rs/zip/latest/zip/read/struct.ZipArchive.html),
[source](https://github.com/zip-rs/zip2),
[CompressionMethod](https://docs.rs/zip/latest/zip/enum.CompressionMethod.html) -
[async_zip seek reader](https://docs.rs/async_zip/latest/async_zip/base/read1/seek/struct.ZipArchiveReader.html),
[stream reader](https://docs.rs/async_zip/latest/async_zip/base/read/stream/) -
[memmap2](https://docs.rs/memmap2/latest/memmap2/) -
[libarchive FormatZip](https://github.com/libarchive/libarchive/wiki/FormatZip),
[archive_read_format manpage](https://github.com/libarchive/libarchive/blob/master/libarchive/archive_read_format.3) -
[VLC stream_extractor/archive.c](https://code.videolan.org/videolan/vlc/blob/master/modules/stream_extractor/archive.c) -
[Kodi vfs.libarchive](https://github.com/xbmc/vfs.libarchive),
[Kodi wiki](https://kodi.wiki/view/Add-on:Archive_support) -
[Jellyfin media-in-rar request](https://github.com/jellyfin/jellyfin/issues/85) -
[rar2fs](https://hasse69.github.io/rar2fs/),
[fuse-archive](https://github.com/google/fuse-archive) -
[inflate benchmark](https://github.com/imazen/zenflate/blob/main/benchmarks/deflate_rust_ecosystem_2026-07-13.md)
