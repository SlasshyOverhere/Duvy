//! Configuration model and persistence helpers.

use crate::db;
use crate::secret::SecretError;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::RwLock;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Optional TMDB v3 API key. Overrides the bundled proxy when set.
    pub tmdb_api_key: String,
    /// Accent theme id, see the frontend theme table.
    pub accent: String,
    /// "auto" | "4k" | "1080p" | "720p"
    pub preferred_quality: String,
    /// Source list order: "size" (biggest file first) or "addon".
    pub source_sort: String,
    pub auto_resume: bool,
    pub subtitle_language: String,
    pub audio_language: String,
    pub hardware_decoding: bool,
    pub seek_step: i64,
    pub reduce_motion: bool,
    /// How many addon catalogs to place on the home screen.
    pub home_rows_limit: i64,
    /// Remember playback position and surface a Continue Watching row.
    pub track_progress: bool,
    /// Open playback in a dedicated mpv window (the only renderer in v0.1).
    pub player_window: String,
    /// Sync library, progress and watched items with the Nuvio account.
    pub nuvio_auto_sync: bool,
    /// Sync addons, library and progress with the Stremio account.
    pub stremio_auto_sync: bool,
    /// Override for the Nuvio backend. Empty means the official endpoint.
    pub nuvio_base_url: String,
    /// Override for the Nuvio publishable key. Empty means the bundled one.
    pub nuvio_api_key: String,
    /// How much to cache ahead of the playhead. Unit is "sec", "min", "mb" or "gb".
    pub buffer_forward_value: i64,
    pub buffer_forward_unit: String,
    /// How much past data to keep for seeking back. Same units as the forward buffer.
    pub buffer_backward_value: i64,
    pub buffer_backward_unit: String,
    /// Send watched events to Trakt while playing.
    pub trakt_scrobble: bool,
    /// Look for a new release on launch and every few hours.
    pub auto_update_check: bool,
    /// A version the user skipped; background checks stay quiet about it.
    pub ignored_update_version: String,
    /// The bundled metadata addons have been installed once already.
    pub defaults_seeded: bool,
    /// First-run setup has been completed or skipped.
    pub onboarded: bool,
    /// Crash reporting: on unless the telemetry switch is turned off.
    pub telemetry: Option<bool>,
    /// Anonymous usage counts: on from the first run, and only off if turned off.
    pub analytics: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tmdb_api_key: String::new(),
            accent: "ember".into(),
            preferred_quality: "auto".into(),
            source_sort: "size".into(),
            auto_resume: true,
            subtitle_language: "eng".into(),
            audio_language: "eng".into(),
            hardware_decoding: true,
            seek_step: 10,
            reduce_motion: false,
            home_rows_limit: 8,
            track_progress: true,
            player_window: "mpv".into(),
            nuvio_auto_sync: true,
            stremio_auto_sync: true,
            nuvio_base_url: String::new(),
            nuvio_api_key: String::new(),
            buffer_forward_value: 256,
            buffer_forward_unit: "mb".into(),
            buffer_backward_value: 75,
            buffer_backward_unit: "mb".into(),
            trakt_scrobble: true,
            auto_update_check: true,
            ignored_update_version: String::new(),
            defaults_seeded: false,
            onboarded: false,
            telemetry: Some(true),
            analytics: true,
        }
    }
}

impl Settings {
    /// Settings, or an error when the row exists but cannot be read.
    pub fn try_load(conn: &Connection) -> Result<Self, SecretError> {
        let stored = db::read_settings(conn)?;
        if let Some(value) = stored.as_ref()
            && !value.is_object()
        {
            return Err(SecretError::Decode(
                "the stored settings are not an object".into(),
            ));
        }
        // An install that ran before onboarding existed is already past it.
        let known = stored
            .as_ref()
            .is_some_and(|value| value.get("onboarded").is_some());
        let mut settings = match stored {
            Some(value) => from_stored(value),
            None => Settings::default(),
        };
        if !known && settings.defaults_seeded {
            settings.onboarded = true;
        }
        settings.sanitize();
        Ok(settings)
    }

    /// Defaults on an unreadable row: the app still starts, and `save` refuses
    /// to write them back over the row that could not be read.
    pub fn load(conn: &Connection) -> Self {
        Self::try_load(conn).unwrap_or_else(|error| {
            eprintln!("settings: cannot read the stored settings: {error}");
            Self::default()
        })
    }

    /// Stored values can come from an older build or a hand-edited row, and a
    /// patch can carry anything. Clamp here so nothing downstream has to.
    fn sanitize(&mut self) {
        if self.source_sort != "size" && self.source_sort != "addon" {
            self.source_sort = "size".into();
        }
        self.seek_step = self.seek_step.clamp(1, 600);
        self.home_rows_limit = self.home_rows_limit.clamp(1, 24);
        // Megabyte maths in the player multiplies these by up to 1024.
        self.buffer_forward_value = self.buffer_forward_value.clamp(1, 65_536);
        self.buffer_backward_value = self.buffer_backward_value.clamp(1, 65_536);
    }

    pub fn save(&self, conn: &Connection) -> Result<(), String> {
        // Never replace a row we could not read with the defaults we fell back to.
        if let Err(error) = db::read_settings(conn) {
            return Err(format!(
                "settings were not saved: the stored settings could not be read ({error})"
            ));
        }
        let value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        db::write_settings(conn, &value).map_err(|e| e.to_string())
    }

    pub fn apply_patch(&mut self, patch: Value) -> Result<(), String> {
        let merged = merge(
            serde_json::to_value(&self).map_err(|e| e.to_string())?,
            patch,
        );
        *self = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        self.sanitize();
        Ok(())
    }
}

/// Hot callers: one DB read plus a DPAPI decrypt is too much per tick.
#[derive(Default)]
pub struct SettingsCache {
    cached: RwLock<Option<Settings>>,
}

impl SettingsCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The cached settings, or one DB read that fills the cache.
    pub fn get(&self, db: &db::Db) -> Settings {
        {
            let cache = self
                .cached
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(settings) = cache.as_ref() {
                return settings.clone();
            }
        }
        let loaded = {
            let conn = db.conn();
            Settings::load(&conn)
        };
        *self
            .cached
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(loaded.clone());
        loaded
    }

    pub fn set(&self, settings: Settings) {
        *self
            .cached
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(settings);
    }

    /// Call after any write to the settings row.
    pub fn invalidate(&self) {
        *self
            .cached
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// One bad field keeps its default instead of resetting the whole object.
fn from_stored(stored: Value) -> Settings {
    let base = serde_json::to_value(Settings::default()).unwrap_or(Value::Null);
    let mut accepted = Value::Object(Default::default());
    for (key, value) in stored.as_object().into_iter().flatten() {
        let mut probe = base.clone();
        if let Some(object) = probe.as_object_mut() {
            object.insert(key.clone(), value.clone());
        }
        match serde_json::from_value::<Settings>(probe) {
            Ok(_) => {
                if let Some(object) = accepted.as_object_mut() {
                    object.insert(key.clone(), value.clone());
                }
            }
            Err(error) => eprintln!("settings: ignoring the stored {key}: {error}"),
        }
    }
    serde_json::from_value(merge(base, accepted)).unwrap_or_default()
}

/// Shallow merge where a `null` patch value means "reset to default".
fn merge(mut base: Value, patch: Value) -> Value {
    if let (Some(base_obj), Value::Object(patch_obj)) = (base.as_object_mut(), &patch) {
        for (key, value) in patch_obj {
            if value.is_null() {
                base_obj.remove(key);
            } else {
                base_obj.insert(key.clone(), value.clone());
            }
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::{Settings, SettingsCache};
    use crate::db;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A temp database file that removes itself, including the WAL sidecars.
    struct TempDb {
        path: PathBuf,
    }

    impl TempDb {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Self {
                path: std::env::temp_dir()
                    .join(format!("duvy-settings-{}-{id}.db", std::process::id())),
            }
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm"] {
                let mut file = self.path.clone().into_os_string();
                file.push(suffix);
                let _ = std::fs::remove_file(PathBuf::from(file));
            }
        }
    }

    fn db_with(settings: &Settings) -> (TempDb, db::Db) {
        let temp = TempDb::new();
        let conn = db::open(&temp.path).expect("test database opens");
        settings.save(&conn).expect("settings save");
        (temp, db::Db(Mutex::new(conn)))
    }

    #[test]
    fn the_cache_reads_once_and_serves_the_copy() {
        let (_temp, db) = db_with(&Settings {
            accent: "nord".into(),
            ..Settings::default()
        });
        let cache = SettingsCache::new();
        assert_eq!(cache.get(&db).accent, "nord");

        // A write behind the cache's back stays invisible until invalidation.
        Settings {
            accent: "ember".into(),
            ..Settings::default()
        }
        .save(&db.conn())
        .expect("settings save");
        assert_eq!(cache.get(&db).accent, "nord");

        cache.invalidate();
        assert_eq!(cache.get(&db).accent, "ember");
    }

    #[test]
    fn set_replaces_the_cached_copy() {
        let (_temp, db) = db_with(&Settings::default());
        let cache = SettingsCache::new();
        assert_eq!(cache.get(&db).accent, Settings::default().accent);

        cache.set(Settings {
            accent: "nord".into(),
            ..Settings::default()
        });
        assert_eq!(cache.get(&db).accent, "nord");

        // Invalidate drops the override and the row is read again.
        cache.invalidate();
        assert_eq!(cache.get(&db).accent, Settings::default().accent);
    }
}
