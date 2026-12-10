//! Cloud: the Google Drive-backed media section.
//!
//! P0 owns the Drive connection and the Cloud settings. Everything lives under
//! its own keyring entries (`cloud.drive`, `cloud.app`) and its own module tree,
//! so Duvy's library, settings and secrets are untouched.

pub mod archive;
pub mod builtin_key;
pub mod cache;
pub mod ddl;
pub mod downloads;
pub mod drive;
pub mod enrich;
pub mod library;
pub mod oauth;
pub mod parse;
pub mod playback;
pub mod proxy;
pub mod scan;
pub mod settings;
pub mod tools;

use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};

/// Keyring entry holding the Drive token JSON.
pub(crate) const TOKEN_KEY: &str = "cloud.drive";
/// Keyring entry holding the Cloud settings JSON.
pub(crate) const SETTINGS_KEY: &str = "cloud.app";

pub(crate) const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub(crate) const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub(crate) const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
pub(crate) const USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v2/userinfo";
pub(crate) const DRIVE_API: &str = "https://www.googleapis.com/drive/v3";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudDriveStatus {
    pub connected: bool,
    pub email: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudDriveAccount {
    pub email: String,
    pub storage_used: u64,
    pub storage_total: u64,
}

/// Which sign-in is waiting: a loopback callback or a hosted broker nonce.
pub(crate) enum FlowKind {
    Loopback {
        listener: tokio::net::TcpListener,
        verifier: String,
        state: String,
        client_id: String,
        client_secret: String,
        redirect_uri: String,
    },
    Broker {
        nonce: String,
        server_url: String,
        client_id: String,
    },
}

/// A Drive sign-in waiting for its loopback callback or broker session.
pub(crate) struct PendingFlow {
    pub(crate) generation: u64,
    /// Session epoch captured at start; a disconnect or newer sign-in bumps
    /// it and the finisher must not store its tokens.
    pub(crate) epoch: u64,
    pub(crate) kind: FlowKind,
    pub(crate) cancel: tokio::sync::oneshot::Receiver<()>,
}

pub(crate) struct CancelSlot {
    pub(crate) generation: u64,
    pub(crate) sender: tokio::sync::oneshot::Sender<()>,
}

/// One sign-in at a time: the waiting flow and the handle that cancels it.
#[derive(Default)]
pub(crate) struct ConnectSlot {
    pub(crate) pending: Option<PendingFlow>,
    pub(crate) cancel: Option<CancelSlot>,
}

/// Cloud runtime state: one pending sign-in, one token refresh, one scan.
pub struct CloudState {
    pub(crate) connect: Mutex<ConnectSlot>,
    /// Bumped per sign-in so a late finisher never clears a newer flow.
    pub(crate) generation: std::sync::atomic::AtomicU64,
    /// Single-flight guard for the Drive token refresh.
    pub(crate) refreshing: AtomicBool,
    /// Bumped on disconnect and on each new sign-in: work started under an
    /// older epoch must not resurrect the session afterwards.
    pub(crate) session_epoch: std::sync::atomic::AtomicU64,
    /// Last refresh failure and when: waiters share it for a short cooldown
    /// instead of each retrying the token endpoint in turn.
    pub(crate) refresh_error: Mutex<Option<(std::time::Instant, String)>>, 
    /// Scan lock, cancellation flag and the status the UI polls.
    pub scan: scan::ScanState,
    /// The one loopback stream serving Cloud playback, if any.
    pub(crate) stream: proxy::StreamRegistry,
    /// Extracted archive entries and their cache policy.
    pub(crate) cache: cache::ArchiveCache,
    /// Running download jobs and their cancellation tokens.
    pub(crate) downloads: downloads::DownloadManager,
}

impl CloudState {
    pub fn new() -> Self {
        Self {
            connect: Mutex::new(ConnectSlot::default()),
            generation: std::sync::atomic::AtomicU64::new(0),
            refreshing: AtomicBool::new(false),
            session_epoch: std::sync::atomic::AtomicU64::new(0),
            refresh_error: Mutex::new(None),
            scan: scan::ScanState::new(),
            stream: proxy::StreamRegistry::default(),
            cache: cache::ArchiveCache::default(),
            downloads: downloads::DownloadManager::default(),
        }
    }
}

impl Default for CloudState {
    fn default() -> Self {
        Self::new()
    }
}

/// A poisoned lock still guards a usable value here, so recover instead of panicking.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn cloud_state_is_send_and_sync() {
        assert_send_sync::<CloudState>();
    }

    #[test]
    fn status_payloads_serialize_as_camel_case() {
        let status = CloudDriveStatus {
            connected: true,
            email: Some("me@example.com".into()),
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["connected"], true);
        assert_eq!(json["email"], "me@example.com");

        let account = CloudDriveAccount {
            email: "me@example.com".into(),
            storage_used: 1,
            storage_total: 2,
        };
        let json = serde_json::to_value(&account).unwrap();
        assert_eq!(json["storageUsed"], 1);
        assert_eq!(json["storageTotal"], 2);
    }
}
