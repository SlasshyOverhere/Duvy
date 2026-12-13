//! Loopback HTTP proxy for Cloud playback.
//!
//! One session serves one byte range of one Drive file: a listener on
//! `127.0.0.1:0`, an unguessable path token, and a fresh Drive token per
//! upstream request (the player only ever sees the loopback URL). A plain
//! Drive stream is the whole file; a stored ZIP entry is just its byte range,
//! so both share this one server. Ranged reads go through
//! [`super::drive::get_range_response`]; the body is piped with
//! [`reqwest::Response::chunk`] because Duvy's reqwest has no stream feature.
//! Nothing is cached on disk here.

use super::drive;
use crate::AppState;
use rand::RngExt as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

/// A request head is small; anything bigger is not an HTTP client we serve.
const MAX_HEAD: usize = 16 * 1024;
const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// A client that stops reading must not pin the task (and the upstream body).
const WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Range end for an open-ended request when the file size is unknown.
const OPEN_END: u64 = u64::MAX;

/// What the proxy reads from: a byte range of one Drive file. The player's
/// ranges are relative to this entry, and only this range ever leaves for
/// Drive. `len` is `None` when the Drive size is unknown (plain streaming).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpstreamSpec {
    /// The Drive file id, or the URL when `url` is set, or the file path
    /// when `local` is set.
    pub(crate) source: String,
    /// A direct-link upstream: ranges are fetched from this URL instead of Drive.
    pub(crate) url: Option<String>,
    /// A local-folder upstream: ranges are read from this file on disk.
    pub(crate) local: Option<String>,
    /// Absolute first byte of the entry inside that file.
    pub(crate) start: u64,
    /// Entry length; `None` when the Drive size is unknown.
    pub(crate) len: Option<u64>,
    /// The MIME type the player should see ("application/octet-stream" when
    /// the Drive response's own type is right).
    pub(crate) content_type: String,
}

impl UpstreamSpec {
    /// A plain Drive stream: the whole file, with its own content type.
    pub(crate) fn whole(source: &str, size: Option<u64>) -> Self {
        Self {
            source: source.to_string(),
            url: None,
            local: None,
            start: 0,
            len: size,
            content_type: String::new(),
        }
    }

    /// A byte range of a file on this disk (a stored entry in a local zip).
    pub(crate) fn local(path: &str, start: u64, len: Option<u64>, content_type: String) -> Self {
        Self {
            source: path.to_string(),
            url: None,
            local: Some(path.to_string()),
            start,
            len,
            content_type,
        }
    }

    /// A byte range of a direct link. The Drive path is untouched: only the
    /// upstream fetcher reads `url`.
    pub(crate) fn direct(
        url: &str,
        start: u64,
        len: Option<u64>,
        content_type: String,
    ) -> Self {
        Self {
            source: url.to_string(),
            url: Some(url.to_string()),
            local: None,
            start,
            len,
            content_type,
        }
    }

    fn end(&self) -> Option<u64> {
        self.len
            .map(|len| self.start.saturating_add(len.saturating_sub(1)))
    }

    /// Maps an entry-relative span onto absolute bytes of the Drive file.
    /// `None` when the span starts past the entry.
    fn map_span(&self, span: ByteRange) -> Option<ByteRange> {
        let limit = self.end().unwrap_or(u64::MAX);
        let start = self.start.checked_add(span.start)?;
        if start > limit && self.len != Some(0) {
            return None;
        }
        let end = self.start.saturating_add(span.end).min(limit);
        Some(ByteRange { start, end })
    }
}

// ---------------------------------------------------------------------------
// Registry: at most one Cloud stream at a time
// ---------------------------------------------------------------------------

struct ActiveStream {
    url: String,
    cancel: oneshot::Sender<()>,
}

/// The one loopback stream Cloud playback may run. Held by `CloudState`.
#[derive(Default)]
pub(crate) struct StreamRegistry {
    active: Mutex<Option<ActiveStream>>,
}

impl StreamRegistry {
    /// Whether `url` names the stream already running (asserted by tests).
    #[cfg(test)]
    pub(crate) fn serves(&self, url: &str) -> bool {
        super::lock(&self.active)
            .as_ref()
            .is_some_and(|stream| stream.url == url)
    }

    /// Adopts a new stream, stopping the one before it.
    fn replace(&self, url: String, cancel: oneshot::Sender<()>) {
        let old = super::lock(&self.active).replace(ActiveStream { url, cancel });
        if let Some(old) = old {
            let _ = old.cancel.send(());
        }
    }

    /// Stops whatever is running.
    pub(crate) fn stop(&self) {
        let old = super::lock(&self.active).take();
        if let Some(old) = old {
            let _ = old.cancel.send(());
        }
    }

    /// Stops the stream unless `url` is the one already running.
    pub(crate) fn stop_unless_serves(&self, url: &str) {
        let mut active = super::lock(&self.active);
        if active.as_ref().is_some_and(|stream| stream.url == url) {
            return;
        }
        if let Some(old) = active.take() {
            let _ = old.cancel.send(());
        }
    }

    /// Stops the stream only when it belongs to `url`: a newer player may
    /// already own the registry.
    pub(crate) fn stop_for(&self, url: &str) {
        let mut active = super::lock(&self.active);
        if active.as_ref().is_some_and(|stream| stream.url == url)
            && let Some(old) = active.take()
        {
            let _ = old.cancel.send(());
        }
    }
}

// ---------------------------------------------------------------------------
// Starting a session
// ---------------------------------------------------------------------------

pub(crate) async fn start(
    app: &AppHandle,
    state: &AppState,
    upstream: UpstreamSpec,
) -> Result<String, String> {
    if let Some(path) = &upstream.local {
        if !std::path::Path::new(path).is_file() {
            return Err("That local archive file no longer exists.".into());
        }
    } else if let Some(url) = &upstream.url {
        super::ddl::parse_https_url(url)?;
    } else if !drive::valid_drive_id(&upstream.source) {
        return Err("That Cloud item has no usable Drive file id.".into());
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|error| format!("The Cloud stream could not start on loopback: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("The Cloud stream has no address: {error}"))?
        .port();
    let token = session_token();
    let url = stream_url(port, &token);
    let (cancel, cancelled) = oneshot::channel();
    let stopped = Arc::new(AtomicBool::new(false));
    tokio::spawn(server_loop(
        listener,
        cancelled,
        Arc::clone(&stopped),
        token,
        upstream,
        app.clone(),
    ));
    state.cloud.stream.replace(url.clone(), cancel);
    Ok(url)
}

fn stream_url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/{token}/stream")
}

/// 32 random bytes: unguessable, and safe inside a URL path.
fn session_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// ---------------------------------------------------------------------------
// The listener
// ---------------------------------------------------------------------------

async fn server_loop(
    listener: TcpListener,
    mut cancelled: oneshot::Receiver<()>,
    stopped: Arc<AtomicBool>,
    token: String,
    upstream: UpstreamSpec,
    app: AppHandle,
) {
    // Cap concurrent connections: local processes must not exhaust tasks.
    let permits = Arc::new(tokio::sync::Semaphore::new(32));
    loop {
        tokio::select! {
            _ = &mut cancelled => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let Ok(permit) = permits.clone().try_acquire_owned() else {
                        continue;
                    };
                    let token = token.clone();
                    let upstream = upstream.clone();
                    let stopped = Arc::clone(&stopped);
                    let app = app.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        handle_connection(stream, token, upstream, stopped, app).await;
                    });
                }
                Err(_) => break,
            }
        }
    }
    // The listener drops with this task, freeing the port.
    stopped.store(true, Ordering::Relaxed);
}

async fn handle_connection(
    mut stream: TcpStream,
    token: String,
    upstream: UpstreamSpec,
    stopped: Arc<AtomicBool>,
    app: AppHandle,
) {
    let head = match read_head(&mut stream).await {
        Ok(head) => head,
        Err(()) => {
            let _ = write_simple(&mut stream, 408, "Request Timeout").await;
            return;
        }
    };
    let Some(request) = parse_head(&head) else {
        let _ = write_simple(&mut stream, 400, "Bad Request").await;
        return;
    };
    if !authorized_path(&request.path, &token) {
        let _ = write_simple(&mut stream, 404, "Not Found").await;
        return;
    }
    if request.method != "GET" && request.method != "HEAD" {
        let _ = write_simple(&mut stream, 405, "Method Not Allowed").await;
        return;
    }
    let state = app.state::<AppState>();
    serve(
        &mut stream,
        &state,
        &upstream,
        request.range.as_deref(),
        request.method == "HEAD",
        &stopped,
    )
    .await;
}

// ---------------------------------------------------------------------------
// Request parsing (pure, so it can be tested without a socket)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
struct RequestHead {
    method: String,
    /// Path without the query string.
    path: String,
    range: Option<String>,
}

fn parse_head(bytes: &[u8]) -> Option<RequestHead> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.split("\r\n");
    let mut request = lines.next()?.split_whitespace();
    let method = request.next()?.to_ascii_uppercase();
    let target = request.next()?;
    // The HTTP version is required but irrelevant here.
    request.next()?;
    let path = target.split('?').next().unwrap_or(target).to_string();
    let mut range = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("range") {
            range = Some(value.trim().to_string());
        }
    }
    Some(RequestHead {
        method,
        path,
        range,
    })
}

/// The only path a session serves: `/<token>/stream` (a trailing slash is fine).
fn authorized_path(path: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    path == format!("/{token}/stream")
}

async fn read_head(stream: &mut TcpStream) -> Result<Vec<u8>, ()> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    // One overall deadline: a per-read timeout lets a 1-byte-per-9s trickle
    // hold the connection forever.
    let deadline = tokio::time::Instant::now() + READ_TIMEOUT;
    loop {
        let read = tokio::time::timeout_at(deadline, stream.read(&mut chunk))
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if read == 0 {
            return Ok(buffer);
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > MAX_HEAD {
            return Err(());
        }
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            return Ok(buffer);
        }
        if buffer.len() >= MAX_HEAD {
            return Err(());
        }
    }
}

// ---------------------------------------------------------------------------
// Range handling (pure)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ByteRange {
    start: u64,
    end: u64,
}

impl ByteRange {
    fn len(self) -> u64 {
        // Saturating: an open-ended span (end = u64::MAX) is unknown-length.
        self.end.saturating_sub(self.start).saturating_add(1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RangeSpec {
    /// `bytes=start-end`
    Closed(u64, u64),
    /// `bytes=start-`
    Open(u64),
    /// `bytes=-suffix`
    Suffix(u64),
}

/// Parses one `Range` value. Multi-range and malformed values are refused.
fn parse_range(header: &str) -> Option<RangeSpec> {
    let (unit, list) = header.trim().split_once('=')?;
    if !unit.trim().eq_ignore_ascii_case("bytes") || list.contains(',') {
        return None;
    }
    let (start, end) = list.split_once('-')?;
    let (start, end) = (start.trim(), end.trim());
    match (start.is_empty(), end.is_empty()) {
        (true, true) => None,
        (true, false) => end.parse().ok().map(RangeSpec::Suffix),
        (false, true) => start.parse().ok().map(RangeSpec::Open),
        (false, false) => {
            let start: u64 = start.parse().ok()?;
            let end: u64 = end.parse().ok()?;
            (start <= end).then_some(RangeSpec::Closed(start, end))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resolved {
    /// No Range header: the whole file.
    Full,
    Span(ByteRange),
    /// Malformed or unsatisfiable: answer 416.
    Invalid,
}

fn resolve_range(header: Option<&str>, size: Option<u64>) -> Resolved {
    let Some(header) = header else {
        return Resolved::Full;
    };
    let Some(spec) = parse_range(header) else {
        return Resolved::Invalid;
    };
    match spec {
        RangeSpec::Closed(start, end) => match size {
            Some(size) if start >= size => Resolved::Invalid,
            Some(size) => Resolved::Span(ByteRange {
                start,
                end: end.min(size - 1),
            }),
            None => Resolved::Span(ByteRange { start, end }),
        },
        RangeSpec::Open(start) => match size {
            Some(size) if start >= size => Resolved::Invalid,
            Some(size) => Resolved::Span(ByteRange {
                start,
                end: size - 1,
            }),
            None => Resolved::Span(ByteRange {
                start,
                end: OPEN_END,
            }),
        },
        // A suffix needs the size; one longer than the file is the whole file.
        RangeSpec::Suffix(suffix) => match size {
            Some(size) if suffix == 0 || size == 0 => Resolved::Invalid,
            Some(size) => Resolved::Span(ByteRange {
                start: size.saturating_sub(suffix),
                end: size - 1,
            }),
            None => Resolved::Invalid,
        },
    }
}

// ---------------------------------------------------------------------------
// Serving
// ---------------------------------------------------------------------------

async fn serve(
    stream: &mut TcpStream,
    state: &AppState,
    upstream: &UpstreamSpec,
    range: Option<&str>,
    head: bool,
    stopped: &AtomicBool,
) {
    if stopped.load(Ordering::Relaxed) {
        return;
    }
    if upstream.local.is_some() {
        serve_local(stream, upstream, range, head, stopped).await;
        return;
    }
    let size = upstream.len;
    let resolved = resolve_range(range, size);
    let requested = matches!(resolved, Resolved::Span(_));
    let span = match resolved {
        Resolved::Invalid => {
            let _ = write_unsatisfiable(stream, size).await;
            return;
        }
        Resolved::Full => {
            if size == Some(0) {
                let _ = write_response(
                    stream,
                    200,
                    "OK",
                    &[
                        ("Accept-Ranges".into(), "bytes".into()),
                        ("Content-Length".into(), "0".into()),
                        ("Content-Type".into(), content_type(upstream, None)),
                    ],
                    b"",
                )
                .await;
                return;
            }
            ByteRange {
                start: 0,
                end: size.map(|size| size - 1).unwrap_or(OPEN_END),
            }
        }
        Resolved::Span(span) => span,
    };

    // The player's span is entry-relative; Drive only ever sees the absolute
    // bytes of the upstream range.
    let Some(upstream_span) = upstream.map_span(span) else {
        let _ = write_unsatisfiable(stream, size).await;
        return;
    };

    // HEAD only needs headers, so it probes a single byte at the start.
    let (fetch_start, fetch_end) = if head {
        (upstream_span.start, upstream_span.start)
    } else {
        (upstream_span.start, upstream_span.end)
    };
    let response = match fetch_range(state, upstream, fetch_start, fetch_end).await {
        Ok(response) => response,
        Err(error) => {
            let (status, reason) = if error.contains(" 416 ") {
                (416, "Range Not Satisfiable")
            } else {
                (502, "Bad Gateway")
            };
            let _ = write_response(
                stream,
                status,
                reason,
                &[("Content-Type".into(), "text/plain".into())],
                if head { b"" } else { error.as_bytes() },
            )
            .await;
            return;
        }
    };

    // Prefer the entry's known size: an upstream Content-Range describes the
    // whole Drive file, not the entry inside it.
    let total = size.or_else(|| {
        upstream_header(&response, "content-range")
            .as_deref()
            .and_then(total_from_content_range)
    });
    let mime = content_type(upstream, upstream_header(&response, "content-type"));

    if head {
        let mut headers = vec![
            ("Content-Type".into(), mime),
            ("Accept-Ranges".into(), "bytes".into()),
        ];
        // Length is only stated when the span is bounded or the size known;
        // an open-ended unknown span would report a saturating u64::MAX.
        if size.is_some() || span.end != OPEN_END {
            let length = if requested {
                span.len()
            } else {
                total.unwrap_or_else(|| span.len())
            };
            headers.push(("Content-Length".into(), length.to_string()));
        }
        // An open-ended unknown span has no end to report; u64::MAX here
        // would be a lie the player parses as a real offset.
        if requested && span.end != OPEN_END {
            let total = total
                .map(|total| total.to_string())
                .unwrap_or_else(|| "*".into());
            headers.push((
                "Content-Range".into(),
                format!("bytes {}-{}/{total}", span.start, span.end),
            ));
        }
        let (status, reason) = if requested {
            (206, "Partial Content")
        } else {
            (200, "OK")
        };
        let _ = write_response(stream, status, reason, &headers, b"").await;
        return;
    }

    // Status and framing describe the player's span, never the upstream
    // reply (which was fetched with its own absolute range).
    let (status, reason) = if requested {
        (206, "Partial Content".to_string())
    } else {
        (200, "OK".to_string())
    };
    let mut headers = vec![
        ("Content-Type".into(), mime),
        ("Accept-Ranges".into(), "bytes".into()),
    ];
    if size.is_some() || span.end != OPEN_END {
        headers.push(("Content-Length".into(), span.len().to_string()));
        if requested {
            let total = size
                .map(|size| size.to_string())
                .unwrap_or_else(|| "*".into());
            headers.push((
                "Content-Range".into(),
                format!("bytes {}-{}/{total}", span.start, span.end),
            ));
        }
    }
    // Unknown-size open-ended spans stream close-delimited: no length and no
    // upstream Content-Range (that describes the whole upstream file).
    if write_head(stream, status, &reason, &headers).await.is_err() {
        return;
    }

    let mut response = response;
    // A misbehaving upstream must not stream past the entry.
    let mut remaining = if span.end == OPEN_END {
        None
    } else {
        Some(span.len())
    };
    loop {
        if stopped.load(Ordering::Relaxed) {
            break;
        }
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let bytes: &[u8] = match remaining.as_mut() {
                    Some(left) => {
                        if *left == 0 {
                            break;
                        }
                        let take = (*left).min(chunk.len() as u64) as usize;
                        *left -= take as u64;
                        &chunk[..take]
                    }
                    None => &chunk,
                };
                let written = tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(bytes)).await;
                if !matches!(written, Ok(Ok(()))) {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
}

/// Serves one entry-relative span straight from a local file. The size is
/// always known (the indexed entry length), so framing matches `serve`.
async fn serve_local(
    stream: &mut TcpStream,
    upstream: &UpstreamSpec,
    range: Option<&str>,
    head: bool,
    stopped: &AtomicBool,
) {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let size = upstream.len;
    let requested = range.is_some();
    let span = match resolve_range(range, size) {
        Resolved::Invalid => {
            let _ = write_unsatisfiable(stream, size).await;
            return;
        }
        Resolved::Full => ByteRange {
            start: 0,
            end: size.map(|size| size.saturating_sub(1)).unwrap_or(0),
        },
        Resolved::Span(span) => span,
    };
    let Some(upstream_span) = upstream.map_span(span) else {
        let _ = write_unsatisfiable(stream, size).await;
        return;
    };
    let mime = content_type(upstream, None);
    let mut headers = vec![
        ("Content-Type".into(), mime),
        ("Accept-Ranges".into(), "bytes".into()),
        ("Content-Length".into(), span.len().to_string()),
    ];
    if requested {
        let total = size.map(|size| size.to_string()).unwrap_or_else(|| "*".into());
        headers.push((
            "Content-Range".into(),
            format!("bytes {}-{}/{total}", span.start, span.end),
        ));
    }
    let status = if requested { 206 } else { 200 };
    let reason = if requested { "Partial Content" } else { "OK" };
    if head {
        let _ = write_response(stream, status, reason, &headers, b"").await;
        return;
    }
    if write_head(stream, status, reason, &headers).await.is_err() {
        return;
    }
    let path = upstream.local.as_deref().unwrap_or_default();
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(_) => return,
    };
    if file.seek(std::io::SeekFrom::Start(upstream_span.start)).await.is_err() {
        return;
    }
    let mut remaining = span.len();
    let mut buffer = vec![0u8; 256 * 1024];
    while remaining > 0 && !stopped.load(Ordering::Relaxed) {
        let want = remaining.min(buffer.len() as u64) as usize;
        match file.read(&mut buffer[..want]).await {
            Ok(0) => break,
            Ok(read) => {
                remaining -= read as u64;
                let written =
                    tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(&buffer[..read])).await;
                if !matches!(written, Ok(Ok(()))) {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
}

async fn write_unsatisfiable(stream: &mut TcpStream, size: Option<u64>) {
    let total = size
        .map(|size| size.to_string())
        .unwrap_or_else(|| "*".into());
    let _ = write_response(
        stream,
        416,
        "Range Not Satisfiable",
        &[("Content-Range".into(), format!("bytes */{total}"))],
        b"",
    )
    .await;
}

/// The entry's own type when set, else Drive's, else a generic binary.
fn content_type(upstream: &UpstreamSpec, fallback: Option<String>) -> String {
    if !upstream.content_type.is_empty() {
        upstream.content_type.clone()
    } else {
        fallback.unwrap_or_else(|| "application/octet-stream".into())
    }
}

/// One ranged read, retried once when a Drive access token expired mid-stream.
/// A direct link has no token; it goes straight to its URL.
async fn fetch_range(
    state: &AppState,
    upstream: &UpstreamSpec,
    start: u64,
    end: u64,
) -> Result<reqwest::Response, String> {
    if let Some(url) = &upstream.url {
        let response = super::ddl::url_range_response(state, url, start, end).await?;
        return check_upstream_range(response, start);
    }
    let file_id = &upstream.source;
    match drive::get_range_response(state, file_id, start, end).await {
        Ok(response) => check_upstream_range(response, start),
        Err(error) if error.contains(" 401 ") => {
            // P0 exposes no forced refresh: re-reading the token refreshes it
            // only if it aged out, and a second 401 becomes a clear 502.
            if let Err(error) = drive::ensure_access_token(state).await {
                return Err(format!(
                    "Drive refused the stream and the token could not be refreshed: {error}"
                ));
            }
            let response = drive::get_range_response(state, file_id, start, end)
                .await
                .map_err(|error| format!("Drive refused the stream after a token retry: {error}"))?;
            check_upstream_range(response, start)
        }
        Err(error) => Err(error),
    }
}

/// The synthesized response assumes the body starts at start. A 200 for a
/// nonzero start (or a 206 starting elsewhere) would stream the wrong
/// bytes under the right label, so refuse it instead.
fn check_upstream_range(
    response: reqwest::Response,
    start: u64,
) -> Result<reqwest::Response, String> {
    let status = response.status().as_u16();
    if status == 200 {
        if start != 0 {
            return Err("The upstream ignored the requested range.".into());
        }
        return Ok(response);
    }
    if status == 206 {
        if let Some(range) = upstream_header(&response, "content-range") {
            let range_start = range
                .strip_prefix("bytes ")
                .and_then(|rest| rest.split('-').next())
                .and_then(|first| first.trim().parse::<u64>().ok());
            if range_start != Some(start) {
                return Err("The upstream answered a different range.".into());
            }
        }
        return Ok(response);
    }
    Err(format!("The upstream answered {status} for that byte range."))
}

fn upstream_header(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// `bytes 0-0/1234` -> `1234`; a wildcard total is unknown.
fn total_from_content_range(value: &str) -> Option<u64> {
    value.rsplit_once('/')?.1.trim().parse().ok()
}

// ---------------------------------------------------------------------------
// Responses
// ---------------------------------------------------------------------------

async fn write_head(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    headers: &[(String, String)],
) -> std::io::Result<()> {
    let mut out = format!("HTTP/1.1 {status} {reason}\r\n");
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("Connection: close\r\n\r\n");
    stream.write_all(out.as_bytes()).await?;
    stream.flush().await
}

async fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut all = headers.to_vec();
    if !all
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
    {
        all.push(("Content-Length".into(), body.len().to_string()));
    }
    write_head(stream, status, reason, &all).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

async fn write_simple(stream: &mut TcpStream, status: u16, reason: &str) -> std::io::Result<()> {
    write_response(
        stream,
        status,
        reason,
        &[("Content-Type".into(), "text/plain".into())],
        reason.as_bytes(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot::error::TryRecvError;

    #[test]
    fn ranges_parse_in_their_three_forms() {
        assert_eq!(
            parse_range("bytes=0-1023"),
            Some(RangeSpec::Closed(0, 1023))
        );
        assert_eq!(parse_range(" Bytes = 100 - "), Some(RangeSpec::Open(100)));
        assert_eq!(parse_range("bytes=-500"), Some(RangeSpec::Suffix(500)));
        // A single byte is a closed range.
        assert_eq!(parse_range("bytes=7-7"), Some(RangeSpec::Closed(7, 7)));
        for bad in [
            "",
            "bytes=",
            "bytes=-",
            "bytes=10-5",
            "bytes=a-b",
            "items=0-1",
            "bytes=0-1,5-6",
            "bytes=0",
        ] {
            assert_eq!(parse_range(bad), None, "{bad}");
        }
    }

    #[test]
    fn ranges_resolve_against_the_file_size() {
        let span = |start, end| Resolved::Span(ByteRange { start, end });
        // Closed ranges clamp to the last byte.
        assert_eq!(
            resolve_range(Some("bytes=0-1023"), Some(1000)),
            span(0, 999)
        );
        assert_eq!(
            resolve_range(Some("bytes=100-"), Some(1000)),
            span(100, 999)
        );
        assert_eq!(
            resolve_range(Some("bytes=-200"), Some(1000)),
            span(800, 999)
        );
        // A suffix longer than the file is the whole file.
        assert_eq!(resolve_range(Some("bytes=-5000"), Some(1000)), span(0, 999));
        // Without a size, open and closed still resolve; a suffix cannot.
        assert_eq!(resolve_range(Some("bytes=50-60"), None), span(50, 60));
        assert_eq!(resolve_range(Some("bytes=50-"), None), span(50, OPEN_END));
        assert_eq!(resolve_range(Some("bytes=-5"), None), Resolved::Invalid);
        // Past the end, empty asks and junk are refused.
        assert_eq!(
            resolve_range(Some("bytes=1000-"), Some(1000)),
            Resolved::Invalid
        );
        assert_eq!(resolve_range(Some("bytes=5-5"), Some(0)), Resolved::Invalid);
        assert_eq!(
            resolve_range(Some("bytes=-0"), Some(1000)),
            Resolved::Invalid
        );
        assert_eq!(resolve_range(Some("junk"), Some(1000)), Resolved::Invalid);
        // No header is the whole file.
        assert_eq!(resolve_range(None, Some(1000)), Resolved::Full);
        assert_eq!(resolve_range(None, None), Resolved::Full);
    }

    #[test]
    fn only_the_session_path_is_served() {
        let token = "abc123";
        assert!(authorized_path("/abc123/stream", token));
        assert!(authorized_path("/abc123/stream/", token));
        for path in [
            "/",
            "/stream",
            "/abc123",
            "/abc123/other",
            "/abc1234/stream",
            "/abc123/stream/extra",
            "/abc124/stream",
            "/abc123//stream",
        ] {
            assert!(!authorized_path(path, token), "{path}");
        }
        // An empty token never matches.
        assert!(!authorized_path("/stream", ""));
    }

    #[test]
    fn request_heads_read_method_path_and_range() {
        let head =
            parse_head(b"GET /tok/stream?x=1 HTTP/1.1\r\nHost: x\r\nRange: bytes=0-\r\n\r\n")
                .unwrap();
        assert_eq!(head.method, "GET");
        assert_eq!(head.path, "/tok/stream");
        assert_eq!(head.range.as_deref(), Some("bytes=0-"));

        let head = parse_head(b"HEAD /tok/stream HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(head.method, "HEAD");
        assert_eq!(head.range, None);

        assert!(parse_head(b"").is_none());
        assert!(parse_head(b"GET\r\n\r\n").is_none());
        assert!(parse_head(&[0xff, 0xfe]).is_none());
    }

    #[test]
    fn the_stream_url_carries_no_drive_token() {
        let url = stream_url(43210, "s3ss10nt0ken");
        assert_eq!(url, "http://127.0.0.1:43210/s3ss10nt0ken/stream");
        for secret in [
            "ya29.",
            "Bearer",
            "access_token",
            "refresh_token",
            "googleapis",
        ] {
            assert!(!url.contains(secret), "{secret}");
        }
        // The player takes it as an ordinary remote URL, unchanged.
        assert!(crate::player::validate_media_url(&url).is_ok());
    }

    #[test]
    fn a_registry_keeps_one_stream_and_stops_it_once() {
        let registry = StreamRegistry::default();
        let (first, mut first_rx) = oneshot::channel();
        registry.replace("http://127.0.0.1:1/a/stream".into(), first);
        assert!(registry.serves("http://127.0.0.1:1/a/stream"));

        // The serving URL is left alone.
        registry.stop_unless_serves("http://127.0.0.1:1/a/stream");
        assert!(matches!(first_rx.try_recv(), Err(TryRecvError::Empty)));

        // A new stream stops the old one.
        let (second, mut second_rx) = oneshot::channel();
        registry.replace("http://127.0.0.1:1/b/stream".into(), second);
        assert!(first_rx.try_recv().is_ok());
        assert!(!registry.serves("http://127.0.0.1:1/a/stream"));
        assert!(registry.serves("http://127.0.0.1:1/b/stream"));

        // Another player's URL does not stop it.
        registry.stop_for("http://127.0.0.1:1/a/stream");
        assert!(matches!(second_rx.try_recv(), Err(TryRecvError::Empty)));
        registry.stop_for("http://127.0.0.1:1/b/stream");
        assert!(second_rx.try_recv().is_ok());

        let (third, mut third_rx) = oneshot::channel();
        registry.replace("http://127.0.0.1:1/c/stream".into(), third);
        registry.stop();
        assert!(third_rx.try_recv().is_ok());
        assert!(!registry.serves("http://127.0.0.1:1/c/stream"));
    }

    #[test]
    fn content_range_totals_are_read() {
        assert_eq!(total_from_content_range("bytes 0-0/1234"), Some(1234));
        assert_eq!(total_from_content_range("bytes 10-19/*"), None);
        assert_eq!(total_from_content_range("garbage"), None);
    }

    // -- Entry-relative to upstream-absolute mapping -------------------------

    fn entry(start: u64, len: u64) -> UpstreamSpec {
        UpstreamSpec {
            source: "file-1".into(),
            url: None,
            local: None,
            start,
            len: Some(len),
            content_type: "video/x-matroska".into(),
        }
    }

    #[test]
    fn a_whole_file_stream_maps_identically() {
        let upstream = UpstreamSpec::whole("file-1", Some(1000));
        let span = |start, end| ByteRange { start, end };
        // Every entry-relative span is already absolute.
        assert_eq!(upstream.map_span(span(0, 999)), Some(span(0, 999)));
        assert_eq!(upstream.map_span(span(100, 200)), Some(span(100, 200)));
        // An unknown size keeps the open end open.
        let unknown = UpstreamSpec::whole("file-1", None);
        assert_eq!(unknown.map_span(span(50, OPEN_END)), Some(span(50, OPEN_END)));
    }

    #[test]
    fn an_entry_span_is_offset_and_clamped_to_the_entry() {
        // The entry is 500 bytes starting at 1000 in the archive.
        let upstream = entry(1000, 500);
        let span = |start, end| ByteRange { start, end };
        assert_eq!(upstream.map_span(span(0, 499)), Some(span(1000, 1499)));
        assert_eq!(upstream.map_span(span(0, 0)), Some(span(1000, 1000)));
        assert_eq!(upstream.map_span(span(10, 19)), Some(span(1010, 1019)));
        // An open end is clamped to the last byte of the entry.
        assert_eq!(upstream.map_span(span(100, OPEN_END)), Some(span(1100, 1499)));
        // Even a span that runs past the entry is clamped, never past it.
        assert_eq!(upstream.map_span(span(400, 9999)), Some(span(1400, 1499)));
    }

    #[test]
    fn a_span_past_the_entry_is_refused() {
        let upstream = entry(1000, 500);
        let span = |start, end| ByteRange { start, end };
        assert_eq!(upstream.map_span(span(500, 600)), None);
        assert_eq!(upstream.map_span(span(9999, 9999)), None);
    }

    #[test]
    fn suffix_ranges_resolve_against_the_entry_not_the_archive() {
        // mpv asks for the last 100 bytes of a 500-byte entry.
        let resolved = resolve_range(Some("bytes=-100"), Some(500));
        assert_eq!(resolved, Resolved::Span(ByteRange { start: 400, end: 499 }));
        let upstream = entry(1000, 500);
        assert_eq!(
            upstream.map_span(ByteRange { start: 400, end: 499 }),
            Some(ByteRange { start: 1400, end: 1499 })
        );
        // A suffix longer than the entry is the whole entry.
        assert_eq!(
            resolve_range(Some("bytes=-9999"), Some(500)),
            Resolved::Span(ByteRange { start: 0, end: 499 })
        );
        // Past the entry's end is unsatisfiable.
        assert_eq!(
            resolve_range(Some("bytes=500-"), Some(500)),
            Resolved::Invalid
        );
    }

    #[test]
    fn the_content_type_prefers_the_entry_override() {
        let upstream = entry(0, 10);
        assert_eq!(content_type(&upstream, Some("application/zip".into())), "video/x-matroska");
        let plain = UpstreamSpec::whole("file-1", Some(10));
        assert_eq!(content_type(&plain, Some("video/mp4".into())), "video/mp4");
        assert_eq!(content_type(&plain, None), "application/octet-stream");
    }

    /// Serves one ranged request over a real loopback socket pair and reads
    /// the whole response back.
    async fn local_round_trip(
        upstream: &UpstreamSpec,
        range: Option<&str>,
    ) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let spec = upstream.clone();
        let range_owned = range.map(str::to_string);
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let stopped = AtomicBool::new(false);
            serve_local(&mut stream, &spec, range_owned.as_deref(), false, &stopped).await;
        });
        let mut client = TcpStream::connect(addr).await.expect("connect");
        let mut received = Vec::new();
        let mut buffer = [0u8; 4096];
        // The server closes when served; read to EOF.
        loop {
            match client.read(&mut buffer).await {
                Ok(0) => break,
                Ok(read) => received.extend_from_slice(&buffer[..read]),
                Err(_) => break,
            }
        }
        let _ = client.shutdown().await;
        server.await.expect("server task");
        String::from_utf8_lossy(&received).into_owned()
    }

    #[tokio::test]
    async fn a_local_entry_range_streams_from_the_file() {
        // Bytes 4..9 of the file are the "entry" (offset 4, length 5).
        let path = std::env::temp_dir().join(format!(
            "duvy-proxy-local-test-{}.bin",
            std::process::id()
        ));
        std::fs::write(&path, b"0123456789").expect("fixture");
        let upstream = UpstreamSpec::local(
            &path.to_string_lossy(),
            4,
            Some(5),
            "video/x-matroska".into(),
        );

        let full = local_round_trip(&upstream, None).await;
        assert!(full.starts_with("HTTP/1.1 200 OK"), "{full}");
        assert!(full.ends_with("45678"), "{full}");

        let ranged = local_round_trip(&upstream, Some("bytes=1-2")).await;
        assert!(ranged.starts_with("HTTP/1.1 206"), "{ranged}");
        assert!(ranged.contains("Content-Range: bytes 1-2/5"), "{ranged}");
        assert!(ranged.ends_with("56"), "{ranged}");

        let past_end = local_round_trip(&upstream, Some("bytes=9-")).await;
        assert!(past_end.starts_with("HTTP/1.1 416"), "{past_end}");

        let _ = std::fs::remove_file(&path);
    }
}
