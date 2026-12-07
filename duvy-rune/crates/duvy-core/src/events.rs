//! Events the core pushes to the UI.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::sync::broadcast;

use crate::addons::MetaPreview;
use crate::models::PlaybackSession;

/// Wakes the UI once a background event is waiting.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Everything the UI can be told about, one variant per old event name.
#[derive(Clone, Debug)]
pub enum CoreEvent {
    AddonsChanged,
    SearchAddons {
        query: String,
        items: Vec<MetaPreview>,
        done: bool,
    },
    PlayerTick(Box<PlaybackSnapshot>),
    PlayerEnded {
        reason: String,
    },
    PlayerClosed {
        generation: u64,
    },
    /// Was `app:error`.
    Error(String),
    // UpdateProgress/UpdateAvailable return with the check-only updater.
}

/// What the player session reports on every tick.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub generation: u64,
    pub session: Option<PlaybackSession>,
    pub title: String,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub started: bool,
}

/// Fan-out for [`CoreEvent`]s plus the wake-up callback.
#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<CoreEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self {
            tx,
            waker: Arc::new(Mutex::new(None)),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.tx.subscribe()
    }

    pub fn set_waker(&self, waker: Waker) {
        *self
            .waker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(waker);
    }

    /// Send to every subscriber, then let the UI know it has work.
    pub fn emit(&self, event: CoreEvent) {
        let _ = self.tx.send(event);
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(waker) = waker {
            waker();
        }
    }
}
