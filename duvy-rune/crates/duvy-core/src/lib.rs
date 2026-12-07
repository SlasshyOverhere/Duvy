//! Duvy's portable backend: the local store, addon HTTP, metadata, accounts
//! and playback progress, driven by the Rune UI directly.
//!
//! The UI holds one [`DuvyCore`], drains [`CoreEvent`]s from an [`EventBus`],
//! and collects background results from [`Job`] handles.

mod api;

pub mod addons;
pub mod core;
pub mod db;
pub mod debrid;
pub mod events;
pub mod http;
pub mod job;
pub mod json;
pub mod meta;
pub mod models;
pub mod nuvio_sync;
pub mod parental;
pub mod platform;
pub mod playback_log;
pub mod player_session;
pub mod redact;
pub mod secret;
pub mod servers;
pub mod settings;
pub mod skip;
pub mod streams;
pub mod stremio_sync;
pub mod tmdb;
pub mod trakt;

pub use core::{CoreError, CoreOptions, DuvyCore};
pub use events::{CoreEvent, EventBus, PlaybackSnapshot, Waker};
pub use job::Job;
pub use nuvio_sync::{Status as NuvioStatus, SyncReport as NuvioSyncReport};
pub use stremio_sync::{Status as StremioStatus, SyncReport as StremioSyncReport};
