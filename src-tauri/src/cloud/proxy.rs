//! Loopback HTTP proxy for Cloud playback.
//!
//! One session serves one Drive file: a listener on `127.0.0.1:0`, an
//! unguessable path token, and a fresh Drive token per upstream request (the
//! player only ever sees the loopback URL). Ranged reads go through
//! [`super::drive::get_range_response`]; the body is piped with
//! [`reqwest::Response::chunk`] because Duvy's reqwest has no stream feature.
//! Nothing is cached on disk.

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
    file_id: &str,
    size: Option<u64>,
) -> Result<String, String> {
    if !drive::valid_drive_id(file_id) {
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
        file_id.to_string(),
        size,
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
    file_id: String,
    size: Option<u64>,
    app: AppHandle,
) {
    loop {
        tokio::select! {
            _ = &mut cancelled => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    tokio::spawn(handle_connection(
                        stream,
                        token.clone(),
                        file_id.clone(),
                        size,
                        Arc::clone(&stopped),
                        app.clone(),
                    ));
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
    file_id: String,
    size: Option<u64>,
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
        &file_id,
        size,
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
    loop {
        let read = tokio::time::timeout(READ_TIMEOUT, stream.read(&mut chunk))
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if read == 0 {
            return Ok(buffer);
        }
        buffer.extend_from_slice(&chunk[..read]);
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
        self.end - self.start + 1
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
    file_id: &str,
    size: Option<u64>,
    range: Option<&str>,
    head: bool,
    stopped: &AtomicBool,
) {
    let resolved = resolve_range(range, size);
    let requested = matches!(resolved, Resolved::Span(_));
    let span = match resolved {
        Resolved::Invalid => {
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

    // HEAD only needs headers, so it probes a single byte at the start.
    let (fetch_start, fetch_end) = if head {
        (span.start, span.start)
    } else {
        (span.start, span.end)
    };
    let response = match fetch_range(state, file_id, fetch_start, fetch_end).await {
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
                error.as_bytes(),
            )
            .await;
            return;
        }
    };

    if head {
        let total = upstream_header(&response, "content-range")
            .as_deref()
            .and_then(total_from_content_range)
            .or(size);
        let content_type = upstream_header(&response, "content-type")
            .unwrap_or_else(|| "application/octet-stream".into());
        let length = if requested {
            span.len()
        } else {
            total.unwrap_or_else(|| span.len())
        };
        let mut headers = vec![
            ("Content-Type".into(), content_type),
            ("Accept-Ranges".into(), "bytes".into()),
            ("Content-Length".into(), length.to_string()),
        ];
        if requested {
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

    let status = response.status().as_u16();
    let reason = response
        .status()
        .canonical_reason()
        .unwrap_or("OK")
        .to_string();
    let mut headers: Vec<(String, String)> = Vec::new();
    for name in [
        "content-range",
        "content-length",
        "accept-ranges",
        "content-type",
    ] {
        if let Some(value) = upstream_header(&response, name) {
            headers.push((canonical_header(name), value));
        }
    }
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
    {
        headers.push(("Content-Length".into(), span.len().to_string()));
    }
    if write_head(stream, status, &reason, &headers).await.is_err() {
        return;
    }

    let mut response = response;
    loop {
        if stopped.load(Ordering::Relaxed) {
            break;
        }
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let written = tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(&chunk)).await;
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

/// One ranged Drive read, retried once when the access token expired mid-stream.
async fn fetch_range(
    state: &AppState,
    file_id: &str,
    start: u64,
    end: u64,
) -> Result<reqwest::Response, String> {
    match drive::get_range_response(state, file_id, start, end).await {
        Ok(response) => Ok(response),
        Err(error) if error.contains(" 401 ") => {
            // P0 exposes no forced refresh: re-reading the token refreshes it
            // only if it aged out, and a second 401 becomes a clear 502.
            if let Err(error) = drive::ensure_access_token(state).await {
                return Err(format!(
                    "Drive refused the stream and the token could not be refreshed: {error}"
                ));
            }
            drive::get_range_response(state, file_id, start, end)
                .await
                .map_err(|error| format!("Drive refused the stream after a token retry: {error}"))
        }
        Err(error) => Err(error),
    }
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

fn canonical_header(name: &str) -> String {
    name.split('-')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("-")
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
        assert_eq!(canonical_header("content-range"), "Content-Range");
    }
}
