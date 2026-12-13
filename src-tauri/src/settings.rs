//! Configuration model and persistence helpers.

use crate::AppState;
use crate::db;
use crate::secret::SecretError;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a settings read returns in place of a stored secret; writing it
/// back keeps the stored value (see apply_patch).
pub(crate) const MASKED_SECRET: &str = "••••••••";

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
    /// Second subtitle language, tried after the first. Empty = none.
    pub subtitle_language_2: String,
    pub audio_language: String,
    pub hardware_decoding: bool,
    pub seek_step: i64,
    pub reduce_motion: bool,
    /// How many addon catalogs to place on the home screen.
    pub home_rows_limit: i64,
    /// Interface zoom percentage (75-175).
    pub interface_zoom: i64,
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
            subtitle_language_2: String::new(),
            audio_language: "eng".into(),
            hardware_decoding: true,
            seek_step: 10,
            reduce_motion: false,
            home_rows_limit: 8,
            interface_zoom: 100,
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
        if !matches!(self.preferred_quality.as_str(), "auto" | "4k" | "1080p" | "720p") {
            self.preferred_quality = "auto".into();
        }
        // An unknown unit would silently fall into the megabyte branch.
        for unit in [&mut self.buffer_forward_unit, &mut self.buffer_backward_unit] {
            if !matches!(unit.as_str(), "sec" | "min" | "mb" | "gb") {
                *unit = "mb".into();
            }
        }
        self.seek_step = self.seek_step.clamp(1, 600);
        self.home_rows_limit = self.home_rows_limit.clamp(1, 24);
        self.interface_zoom = self.interface_zoom.clamp(75, 175);
        // Megabyte maths in the player multiplies these by up to 1024.
        self.buffer_forward_value = self.buffer_forward_value.clamp(1, 65_536);
        self.buffer_backward_value = self.buffer_backward_value.clamp(1, 65_536);
        // Bound every free-form string so a stored blob stays small.
        cap(&mut self.tmdb_api_key, 1024);
        cap(&mut self.nuvio_api_key, 512);
        cap(&mut self.nuvio_base_url, 2048);
        cap(&mut self.ignored_update_version, 128);
        cap(&mut self.subtitle_language, 64);
        cap(&mut self.subtitle_language_2, 64);
        cap(&mut self.audio_language, 64);
        cap(&mut self.accent, 64);
        cap(&mut self.player_window, 64);
    }

    pub fn save(&self, conn: &Connection) -> Result<(), String> {
        let mut clean = self.clone();
        clean.sanitize();
        // Never replace a row we could not read with the defaults we fell back
        // to - unless the credential itself is gone, in which case the value
        // is provably lost and refusing would brick the install in onboarding.
        match db::read_settings(conn) {
            Ok(_) => {}
            Err(SecretError::Absent) => {}
            Err(error) => {
                return Err(format!(
                    "settings were not saved: the stored settings could not be read ({error})"
                ));
            }
        }
        let value = serde_json::to_value(&clean).map_err(|e| e.to_string())?;
        db::write_settings(conn, &value).map_err(|e| e.to_string())
    }

    pub fn apply_patch(&mut self, patch: Value) -> Result<(), String> {
        // The mask is not a secret: writing it back keeps the stored value.
        let previous_tmdb = self.tmdb_api_key.clone();
        let previous_nuvio = self.nuvio_api_key.clone();
        // A mistyped key must fail loudly instead of silently not applying.
        let Some(patch_obj) = patch.as_object() else {
            return Err("settings patch must be an object".into());
        };
        let known: Vec<String> = serde_json::to_value(Settings::default())
            .ok()
            .and_then(|value| value.as_object().map(|obj| obj.keys().cloned().collect()))
            .unwrap_or_default();
        if let Some(unknown) = patch_obj
            .keys()
            .find(|key| !known.iter().any(|known_key| known_key == *key))
        {
            return Err(format!("unknown setting: {unknown}"));
        }
        let merged = merge(
            serde_json::to_value(&self).map_err(|e| e.to_string())?,
            patch,
        );
        *self = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        // Anything still wearing the mask (even edited) keeps the stored
        // secret instead of becoming a literal key.
        if self.tmdb_api_key.trim().starts_with(MASKED_SECRET) {
            self.tmdb_api_key = previous_tmdb;
        }
        if self.nuvio_api_key.trim().starts_with(MASKED_SECRET) {
            self.nuvio_api_key = previous_nuvio;
        }
        self.sanitize();
        Ok(())
    }
}

/// Hot callers: one DB read plus a DPAPI decrypt is too much per tick.
pub fn load_cached(state: &AppState) -> Settings {
    loop {
        let generation = {
            let cache = state
                .settings
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(settings) = cache.1.as_ref() {
                return settings.clone();
            }
            cache.0
        };
        let loaded = {
            let conn = state.db.conn();
            Settings::load(&conn)
        };
        // Store only if no write invalidated the cache while we were reading.
        // On a mismatch return the newer cached snapshot when there is one;
        // with an empty cache (invalidated mid-read) loop and read fresh
        // instead of handing the racing caller a stale snapshot.
        let mut cache = state
            .settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache.0 == generation {
            cache.1 = Some(loaded.clone());
            return loaded;
        }
        if let Some(current) = cache.1.clone() {
            return current;
        }
    }
}

/// Call after any write to the settings row.
pub fn invalidate(state: &AppState) {
    let mut cache = state
        .settings
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.0 = cache.0.wrapping_add(1);
    cache.1 = None;
}

fn cap(value: &mut String, max_chars: usize) {
    if value.chars().count() > max_chars {
        *value = value.chars().take(max_chars).collect();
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
