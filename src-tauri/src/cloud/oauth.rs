//! Google installed-app OAuth: PKCE, loopback redirect and the callback wait.

use super::{
    AUTH_URL, CancelSlot, CloudDriveStatus, FlowKind, PendingFlow, TOKEN_URL, drive, lock,
    settings,
};
use crate::AppState;
use base64::Engine as _;
use rand::RngExt as _;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::State;

const SCOPES: &str =
    "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email";
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(180);
const BROKER_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const CALLBACK_PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><title>Duvy</title>\
<body style=\"font-family:system-ui;padding:3rem;max-width:32rem\">\
<h2>Google Drive</h2><p>You can close this tab and return to Duvy.</p>";

// ---------------------------------------------------------------------------
// PKCE and the auth URL
// ---------------------------------------------------------------------------

fn base64_url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn random_urlsafe() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill(&mut bytes);
    base64_url(&bytes)
}

/// RFC 7636 verifier: 43 unreserved characters.
pub(crate) fn code_verifier() -> String {
    random_urlsafe()
}

pub(crate) fn code_challenge(verifier: &str) -> String {
    base64_url(&Sha256::digest(verifier.as_bytes()))
}

pub(crate) fn random_state() -> String {
    random_urlsafe()
}

pub(crate) fn auth_url(
    client_id: &str,
    redirect_uri: &str,
    challenge: &str,
    state: &str,
) -> String {
    let mut url = url::Url::parse(AUTH_URL).expect("the Google auth URL is static");
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("state", state);
    url.to_string()
}

/// The token endpoint's answer, shared with the refresh path.
#[derive(Deserialize, Debug)]
pub(crate) struct TokenResponse {
    pub(crate) access_token: String,
    #[serde(default)]
    pub(crate) refresh_token: Option<String>,
    #[serde(default)]
    pub(crate) expires_in: i64,
}

/// The short human part of a Google error body; never echoes the request.
pub(crate) fn google_detail(body: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
    ["error_description", "error", "message"]
        .iter()
        .find_map(|key| value.get(*key).and_then(serde_json::Value::as_str))
        .map(|detail| {
            crate::redact::text(detail)
                .chars()
                .take(200)
                .collect::<String>()
        })
        .unwrap_or_else(|| "no detail".to_string())
}

// ---------------------------------------------------------------------------
// Hosted broker URLs and session polling
// ---------------------------------------------------------------------------

pub(crate) fn broker_auth_url(server_url: &str, nonce: &str) -> String {
    format!(
        "{}/auth/google?nonce={}",
        server_url.trim_end_matches('/'),
        nonce
    )
}

pub(crate) fn broker_session_url(server_url: &str, nonce: &str) -> String {
    format!(
        "{}/auth/session/{}",
        server_url.trim_end_matches('/'),
        nonce
    )
}

pub(crate) fn broker_refresh_url(server_url: &str) -> String {
    format!("{}/auth/refresh", server_url.trim_end_matches('/'))
}

#[derive(Debug)]
pub(crate) enum BrokerSessionResult {
    Pending,
    Ready {
        tokens: TokenResponse,
        email: Option<String>,
    },
    Error(String),
}

/// Maps one broker session response; anything but a token payload waits.
pub(crate) fn broker_session_from_response(status: u16, body: &str) -> BrokerSessionResult {
    match status {
        200 => {
            let email = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|value| {
                    value
                        .get("email")
                        .and_then(serde_json::Value::as_str)
                        .filter(|email| !email.is_empty())
                        .map(str::to_string)
                });
            match serde_json::from_str::<TokenResponse>(body) {
                Ok(tokens) if !tokens.access_token.is_empty() => {
                    BrokerSessionResult::Ready { tokens, email }
                }
                _ => BrokerSessionResult::Error(
                    "The sign-in server returned an unreadable token response.".into(),
                ),
            }
        }
        400 => BrokerSessionResult::Error(format!(
            "Google sign-in failed: {}",
            google_detail(body)
        )),
        // A misconfigured broker URL must fail now, not after three minutes.
        401 | 403 | 410 => BrokerSessionResult::Error(format!(
            "The sign-in server rejected this sign-in ({status}). Check the broker URL in Cloud settings."
        )),
        _ => BrokerSessionResult::Pending,
    }
}

async fn poll_broker_session(
    state: &AppState,
    server_url: &str,
    nonce: &str,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
) -> Result<(TokenResponse, Option<String>), String> {
    let url = broker_session_url(server_url, nonce);
    let deadline = tokio::time::Instant::now() + CALLBACK_TIMEOUT;
    loop {
        let response = tokio::select! {
            _ = &mut cancel => return Err("Drive connection cancelled.".into()),
            result = state.http.get(&url).send() => result,
        };
        if let Ok(response) = response {
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            match broker_session_from_response(status, &body) {
                BrokerSessionResult::Ready { tokens, email } => return Ok((tokens, email)),
                BrokerSessionResult::Error(message) => return Err(message),
                BrokerSessionResult::Pending => {}
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Drive connection timed out. Try again.".into());
        }
        tokio::select! {
            _ = &mut cancel => return Err("Drive connection cancelled.".into()),
            _ = tokio::time::sleep(BROKER_POLL_INTERVAL) => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Drive connection timed out. Try again.".into());
        }
    }
}

// ---------------------------------------------------------------------------
// Callback
// ---------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Callback {
    pub(crate) code: String,
    pub(crate) state: String,
    pub(crate) error: String,
    pub(crate) error_description: String,
}

/// Reads the query of the browser's `GET /?code=...&state=...` request line.
pub(crate) fn parse_callback(request_line: &str) -> Option<Callback> {
    let mut parts = request_line.split_whitespace();
    if !parts.next()?.eq_ignore_ascii_case("GET") {
        return None;
    }
    let target = parts.next()?;
    // The redirect is loopback-only, so the path is all we need from the line.
    let url = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    let mut callback = Callback::default();
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => callback.code = value.into_owned(),
            "state" => callback.state = value.into_owned(),
            "error" => callback.error = value.into_owned(),
            "error_description" => callback.error_description = value.into_owned(),
            _ => {}
        }
    }
    Some(callback)
}

fn oauth_failure(callback: &Callback) -> String {
    let detail = if callback.error_description.is_empty() {
        &callback.error
    } else {
        &callback.error_description
    };
    format!(
        "Google sign-in failed: {}",
        crate::redact::text(detail)
            .chars()
            .take(200)
            .collect::<String>()
    )
}

async fn read_request_line(socket: &mut tokio::net::TcpStream) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    while buffer.len() < 16 * 1024 {
        let read = socket
            .read(&mut chunk)
            .await
            .map_err(|error| format!("the browser callback could not be read: {error}"))?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }

    let line = String::from_utf8_lossy(&buffer)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    let page = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{CALLBACK_PAGE}",
        CALLBACK_PAGE.len()
    );
    let _ = socket.write_all(page.as_bytes()).await;
    let _ = socket.shutdown().await;
    Ok(line)
}

async fn wait_for_callback(
    listener: tokio::net::TcpListener,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    expected_state: &str,
) -> Result<String, String> {
    // Accept until a state-matching callback arrives: any local process or
    // browser preconnect that reaches the port first must not kill sign-in.
    let deadline = tokio::time::sleep(CALLBACK_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        let mut socket = tokio::select! {
            accepted = listener.accept() => {
                accepted
                    .map_err(|error| format!("the local Drive callback failed: {error}"))?
                    .0
            }
            _ = &mut cancel => return Err("Drive connection cancelled.".into()),
            _ = &mut deadline => return Err("Drive connection timed out. Try again.".into()),
        };
        let Ok(Ok(line)) = tokio::time::timeout(
            Duration::from_secs(10),
            read_request_line(&mut socket),
        )
        .await
        else {
            continue;
        };
        let Some(callback) = parse_callback(&line) else {
            continue;
        };
        if callback.state == expected_state {
            return Ok(line);
        }
    }
}

async fn exchange_code(
    http: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    redirect_uri: &str,
    code: &str,
    verifier: &str,
) -> Result<TokenResponse, String> {
    let mut form: Vec<(&str, &str)> = vec![
        ("client_id", client_id),
        ("code", code),
        ("code_verifier", verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", redirect_uri),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret));
    }
    let response = http
        .post(TOKEN_URL)
        .form(&form)
        .send()
        .await
        .map_err(|error| format!("Google sign-in request failed: {error}"))?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(format!(
            "Google refused the sign-in ({status}): {}",
            google_detail(&body)
        ));
    }
    let tokens: TokenResponse = serde_json::from_str(&body)
        .map_err(|_| "Google returned an unreadable token response.".to_string())?;
    if tokens.access_token.is_empty() {
        return Err("Google returned no access token. Try again.".into());
    }
    Ok(tokens)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_drive_connect_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    use tauri_plugin_opener::OpenerExt;

    let loaded = settings::load(&state)?;
    let server_url = loaded
        .auth_server_url
        .trim()
        .trim_end_matches('/')
        .to_string();

    let (kind_url, kind) = if !server_url.is_empty() {
        let nonce = random_urlsafe();
        let url = broker_auth_url(&server_url, &nonce);
        (
            url.clone(),
            FlowKind::Broker {
                nonce,
                server_url,
                client_id: loaded.drive_client_id.trim().to_string(),
            },
        )
    } else {
        let client_id = loaded.drive_client_id.trim().to_string();
        let client_secret = loaded.drive_client_secret.trim().to_string();
        if client_id.is_empty() {
            return Err("Paste your Google OAuth client id in Cloud settings first.".into());
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|error| format!("could not open a local callback port: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("could not read the local callback port: {error}"))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}/");
        let verifier = code_verifier();
        let state_param = random_state();
        let url = auth_url(
            &client_id,
            &redirect_uri,
            &code_challenge(&verifier),
            &state_param,
        );
        (
            url,
            FlowKind::Loopback {
                listener,
                verifier,
                state: state_param,
                client_id,
                client_secret,
                redirect_uri,
            },
        )
    };

    // Store first, then open: a cancel issued during the open must find
    // the flow, and the listener already queues a fast browser callback.
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    let generation = {
        // Allocate inside the slot lock: two racing starts must not store
        // the older generation last and clobber the newer pending flow.
        let generation = state.cloud.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let epoch = state.cloud.session_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        let mut slot = lock(&state.cloud.connect);
        slot.pending.take();
        // Waking an older finisher is safe: its generation no longer matches.
        if let Some(older) = slot.cancel.take() {
            let _ = older.sender.send(());
        }
        slot.pending = Some(PendingFlow {
            generation,
            epoch,
            kind,
            cancel: cancel_rx,
        });
        slot.cancel = Some(CancelSlot {
            generation,
            sender: cancel_tx,
        });
        generation
    };
    if let Err(error) = app.opener().open_url(&kind_url, None::<&str>) {
        // Clear only this flow: a newer start may already own the slot.
        let mut slot = lock(&state.cloud.connect);
        if slot
            .cancel
            .as_ref()
            .is_some_and(|entry| entry.generation == generation)
        {
            slot.pending.take();
            slot.cancel.take();
        }
        return Err(format!("could not open the browser: {error}"));
    }
    Ok(kind_url)
}

#[tauri::command]
pub async fn cloud_drive_connect_finish(
    state: State<'_, AppState>,
) -> Result<CloudDriveStatus, String> {
    let flow = {
        let mut slot = lock(&state.cloud.connect);
        let Some(flow) = slot.pending.take() else {
            return Err("No Drive connection is waiting. Start it first.".into());
        };
        flow
    };
    let generation = flow.generation;
    let result = finish_flow(&state, flow).await;
    // Only this flow's handle: a cancel took it, or a newer flow owns it.
    let mut slot = lock(&state.cloud.connect);
    if slot
        .cancel
        .as_ref()
        .is_some_and(|entry| entry.generation == generation)
    {
        slot.cancel.take();
    }
    result
}

async fn finish_flow(state: &AppState, flow: PendingFlow) -> Result<CloudDriveStatus, String> {
    let epoch = flow.epoch;
    let superseded = || state.cloud.session_epoch.load(Ordering::SeqCst) != epoch;
    match flow.kind {
        FlowKind::Broker {
            nonce,
            server_url,
            client_id,
        } => {
            let (tokens, session_email) =
                poll_broker_session(state, &server_url, &nonce, flow.cancel).await?;
            let email = match session_email.filter(|email| !email.is_empty()) {
                Some(email) => Some(email),
                None => drive::fetch_email(&state.http, &tokens.access_token)
                    .await
                    .ok(),
            };
            if superseded() {
                return Err("This sign-in was superseded. Start it again.".into());
            }
            drive::store_session(state, &tokens, email, true, &server_url, &client_id, None, Some(epoch))
        }
        FlowKind::Loopback {
            listener,
            verifier,
            state: expected_state,
            client_id,
            client_secret,
            redirect_uri,
        } => {
            let line = wait_for_callback(listener, flow.cancel, &expected_state).await?;
            let callback =
                parse_callback(&line).ok_or("Google returned an unreadable Drive callback.")?;
            if callback.state != expected_state {
                return Err("The Drive callback did not match this sign-in. Try again.".into());
            }
            if !callback.error.is_empty() {
                return Err(oauth_failure(&callback));
            }
            if callback.code.is_empty() {
                return Err("Google did not return an authorization code.".into());
            }
            let tokens = exchange_code(
                &crate::credential_client(),
                &client_id,
                &client_secret,
                &redirect_uri,
                &callback.code,
                &verifier,
            )
            .await?;
            // The connection stands even when the email lookup transiently fails.
            let email = drive::fetch_email(&state.http, &tokens.access_token)
                .await
                .ok();
            if superseded() {
                return Err("This sign-in was superseded. Start it again.".into());
            }
            drive::store_session(
                state,
                &tokens,
                email,
                false,
                "",
                &client_id,
                Some(&client_secret),
                Some(epoch),
            )
        }
    }
}

#[tauri::command]
pub fn cloud_drive_cancel(state: State<'_, AppState>) -> Result<(), String> {
    cancel_pending(&state);
    Ok(())
}

pub(crate) fn cancel_pending(state: &AppState) {
    let mut slot = lock(&state.cloud.connect);
    slot.pending.take();
    if let Some(entry) = slot.cancel.take() {
        let _ = entry.sender.send(());
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc_7636_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            code_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn generated_verifiers_are_valid_and_unique() {
        let first = code_verifier();
        let second = code_verifier();
        assert_eq!(first.len(), 43);
        assert!(first.len() >= 43 && first.len() <= 128);
        assert!(
            first
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric()
                    || matches!(byte, b'-' | b'.' | b'_' | b'~'))
        );
        assert_ne!(first, second);
        assert_ne!(random_state(), random_state());
    }

    #[test]
    fn the_auth_url_carries_every_oauth_parameter() {
        let url = auth_url(
            "client.apps.googleusercontent.com",
            "http://127.0.0.1:51234/",
            "challenge-value",
            "state-value",
        );
        let parsed = url::Url::parse(&url).unwrap();
        assert_eq!(
            parsed.origin().ascii_serialization(),
            "https://accounts.google.com"
        );
        assert_eq!(parsed.path(), "/o/oauth2/v2/auth");
        let params: std::collections::HashMap<String, String> = parsed
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(params["client_id"], "client.apps.googleusercontent.com");
        assert_eq!(params["redirect_uri"], "http://127.0.0.1:51234/");
        assert_eq!(params["response_type"], "code");
        assert_eq!(params["code_challenge"], "challenge-value");
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["access_type"], "offline");
        assert_eq!(params["prompt"], "consent");
        assert_eq!(params["state"], "state-value");
        assert!(params["scope"].contains("https://www.googleapis.com/auth/drive"));
        assert!(params["scope"].contains("userinfo.email"));
        assert!(!params.contains_key("client_secret"));
    }

    #[test]
    fn callback_parsing_reads_code_and_state() {
        let callback = parse_callback("GET /?code=4%2Fabc&state=xyz HTTP/1.1").unwrap();
        assert_eq!(callback.code, "4/abc");
        assert_eq!(callback.state, "xyz");
        assert!(callback.error.is_empty());
    }

    #[test]
    fn callback_parsing_reads_errors() {
        let callback = parse_callback(
            "GET /?error=access_denied&error_description=The+user+denied&state=s HTTP/1.1",
        )
        .unwrap();
        assert_eq!(callback.error, "access_denied");
        assert_eq!(callback.error_description, "The user denied");
        assert_eq!(callback.state, "s");
        assert!(callback.code.is_empty());
        assert!(oauth_failure(&callback).contains("The user denied"));
    }

    #[test]
    fn callback_parsing_rejects_what_is_not_a_get() {
        assert!(parse_callback("POST /?code=a HTTP/1.1").is_none());
        assert!(parse_callback("").is_none());
        let empty = parse_callback("GET / HTTP/1.1").unwrap();
        assert_eq!(empty, Callback::default());
    }

    #[test]
    fn broker_urls_trim_a_trailing_slash() {
        assert_eq!(
            broker_auth_url("https://broker.example.com/", "nonce-1"),
            "https://broker.example.com/auth/google?nonce=nonce-1"
        );
        assert_eq!(
            broker_auth_url("https://broker.example.com", "nonce-1"),
            "https://broker.example.com/auth/google?nonce=nonce-1"
        );
        assert_eq!(
            broker_session_url("https://broker.example.com/", "nonce-1"),
            "https://broker.example.com/auth/session/nonce-1"
        );
        assert_eq!(
            broker_refresh_url("https://broker.example.com///"),
            "https://broker.example.com/auth/refresh"
        );
    }

    #[test]
    fn generated_nonces_are_32_bytes_urlsafe() {
        let nonce = random_urlsafe();
        assert_eq!(nonce.len(), 43);
        assert!(nonce
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')));
        assert_ne!(nonce, random_urlsafe());
    }

    #[test]
    fn broker_session_success_reads_tokens_and_email() {
        let result = broker_session_from_response(
            200,
            r#"{"access_token":"a","refresh_token":"r","expires_in":3600,"token_type":"Bearer","email":"me@example.com"}"#,
        );
        match result {
            BrokerSessionResult::Ready { tokens, email } => {
                assert_eq!(tokens.access_token, "a");
                assert_eq!(tokens.refresh_token.as_deref(), Some("r"));
                assert_eq!(tokens.expires_in, 3600);
                assert_eq!(email.as_deref(), Some("me@example.com"));
            }
            other => panic!("expected ready, got {other:?}"),
        }
    }

    #[test]
    fn broker_session_success_without_email_is_ready() {
        let result = broker_session_from_response(
            200,
            r#"{"access_token":"a","expires_in":3600}"#,
        );
        match result {
            BrokerSessionResult::Ready { tokens, email } => {
                assert_eq!(tokens.access_token, "a");
                assert_eq!(email, None);
            }
            other => panic!("expected ready, got {other:?}"),
        }
    }

    #[test]
    fn broker_session_pending_and_error_responses() {
        assert!(matches!(
            broker_session_from_response(404, ""),
            BrokerSessionResult::Pending
        ));
        assert!(matches!(
            broker_session_from_response(503, "warming up"),
            BrokerSessionResult::Pending
        ));
        match broker_session_from_response(
            400,
            r#"{"error":"invalid_grant","error_description":"see https://secret.example/x"}"#,
        ) {
            BrokerSessionResult::Error(message) => {
                assert!(message.contains("see https://secret.example"), "{message}");
                assert!(!message.contains("/x"), "{message}");
            }
            other => panic!("expected error, got {other:?}"),
        }
        assert!(matches!(
            broker_session_from_response(200, "not json"),
            BrokerSessionResult::Error(_)
        ));
    }

    #[test]
    fn google_errors_are_short_and_do_not_echo_urls() {
        let detail = google_detail(
            r#"{"error":"invalid_grant","error_description":"see https://secret.example/token"}"#,
        );
        assert_eq!(detail, "see https://secret.example");
        assert_eq!(google_detail("not json"), "no detail");
    }
}
