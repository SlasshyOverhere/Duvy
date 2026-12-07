//! The core handle shared by the whole backend.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

use crate::db;
use crate::events::{CoreEvent, EventBus};
use crate::http;
use crate::job::Job;
use crate::platform;
use crate::playback_log;
use crate::player_session::{self, PlayerSlot};
use crate::settings::{Settings, SettingsCache};

/// Everything needed to open one core.
pub struct CoreOptions {
    /// Per-user directory holding `duvy.db` and the playback journal.
    pub data_dir: PathBuf,
    /// The app version the UI reports, instead of the crate version.
    pub app_version: String,
    /// Install the bundled addons on first launch.
    pub seed_default_addons: bool,
    /// Events buffered per subscriber before it starts lagging.
    pub event_capacity: usize,
}

impl CoreOptions {
    pub fn new(data_dir: impl Into<PathBuf>, app_version: impl Into<String>) -> Self {
        Self {
            data_dir: data_dir.into(),
            app_version: app_version.into(),
            seed_default_addons: true,
            event_capacity: 1024,
        }
    }
}

/// Why the core could not start.
#[derive(Debug)]
pub enum CoreError {
    DataDir(std::io::Error),
    Database(rusqlite::Error),
    Runtime(std::io::Error),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DataDir(error) => write!(f, "the app data directory is unavailable: {error}"),
            Self::Database(error) => write!(f, "the local database could not be opened: {error}"),
            Self::Runtime(error) => write!(f, "the core runtime could not start: {error}"),
        }
    }
}

impl std::error::Error for CoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::DataDir(error) | Self::Runtime(error) => Some(error),
            Self::Database(error) => Some(error),
        }
    }
}

struct Core {
    runtime: tokio::runtime::Runtime,
    db: db::Db,
    http: reqwest::Client,
    addon_http: reqwest::Client,
    settings: SettingsCache,
    events: EventBus,
    player: PlayerSlot,
    data_dir: PathBuf,
    app_version: String,
}

/// The backend handle. Cloneable: every clone shares one core.
#[derive(Clone)]
pub struct DuvyCore {
    inner: Arc<Core>,
}

impl DuvyCore {
    /// Open the store and start the runtime.
    pub fn open(options: CoreOptions) -> Result<Self, CoreError> {
        platform::ensure_data_dir(&options.data_dir).map_err(CoreError::DataDir)?;
        playback_log::init(&options.data_dir);
        let db_path = options.data_dir.join("duvy.db");
        let connection = db::open(&db_path).map_err(CoreError::Database)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(CoreError::Runtime)?;
        let core = Self {
            inner: Arc::new(Core {
                runtime,
                db: db::Db(Mutex::new(connection)),
                http: http::http_client(),
                addon_http: http::addon_client(),
                settings: SettingsCache::new(),
                events: EventBus::new(options.event_capacity),
                player: PlayerSlot::new(),
                data_dir: options.data_dir,
                app_version: options.app_version,
            }),
        };
        if options.seed_default_addons {
            core.seed_default_addons();
        }
        Ok(core)
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    pub fn app_version(&self) -> &str {
        &self.inner.app_version
    }

    /// A cloneable handle to the event bus.
    pub fn events(&self) -> EventBus {
        self.inner.events.clone()
    }

    /// A fresh receiver for every event emitted from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.inner.events.subscribe()
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }

    pub fn addon_http(&self) -> &reqwest::Client {
        &self.inner.addon_http
    }

    /// Settings from the cache, or one DB read.
    pub fn settings_cached(&self) -> Settings {
        self.inner.settings.get(&self.inner.db)
    }

    pub(crate) fn settings_cache(&self) -> &SettingsCache {
        &self.inner.settings
    }

    // The facade modules start calling this in Chunk 2.
    #[allow(dead_code)]
    pub(crate) fn db(&self) -> &db::Db {
        &self.inner.db
    }

    pub(crate) fn player_slot(&self) -> &PlayerSlot {
        &self.inner.player
    }

    /// Final player save, then teardown; the runtime stops with the last handle.
    pub fn shutdown(&self) {
        if let Some(session) = self.inner.player.close() {
            player_session::persist(
                &self.inner.db,
                &self.settings_cached(),
                &session.save_point(),
            );
        }
    }

    #[allow(dead_code)]
    pub(crate) fn spawn<F, T>(&self, work: F) -> Job<T>
    where
        F: std::future::Future<Output = Result<T, String>> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let handle = self.inner.runtime.spawn(async move {
            let _ = tx.send(work.await);
        });
        Job::new(rx, handle)
    }

    #[allow(dead_code)]
    pub(crate) fn spawn_blocking<F, T>(&self, work: F) -> Job<T>
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let handle = self.inner.runtime.spawn_blocking(move || {
            let _ = tx.send(work());
        });
        Job::new(rx, handle)
    }
}
