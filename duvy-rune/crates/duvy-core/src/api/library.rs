//! Library, progress, watched, settings and diagnostics facade.

use std::collections::HashMap;

use serde_json::Value;

use crate::core::DuvyCore;
use crate::db::{self, LibraryItem, ProgressItem};
use crate::job::Job;
use crate::models::AppInfo;
use crate::settings::Settings;

/// The body the toggle command wraps, reachable from a test without a core.
pub(crate) fn library_toggle_in(store: &db::Db, item: &LibraryItem) -> Result<bool, String> {
    let conn = store.conn();
    let exists: Option<String> = conn
        .query_row("SELECT id FROM library WHERE id = ?1", [&item.id], |row| {
            row.get(0)
        })
        .ok();
    if exists.is_some() {
        db::remove_from_library(&conn, &item.id).map_err(|e| e.to_string())?;
        Ok(false)
    } else {
        db::add_to_library(&conn, item).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

impl DuvyCore {
    pub fn settings_get(&self) -> Settings {
        self.settings_cached()
    }

    pub fn settings_set(&self, patch: Value) -> Job<Settings> {
        let core = self.clone();
        self.spawn_blocking(move || {
            let conn = core.db().conn();
            let mut settings = Settings::load(&conn);
            settings.apply_patch(patch)?;
            settings.save(&conn)?;
            drop(conn);
            core.settings_cache().invalidate();
            Ok(settings)
        })
    }

    pub fn app_info(&self) -> AppInfo {
        AppInfo {
            version: self.app_version().to_string(),
            platform: std::env::consts::OS.to_string(),
            data_dir: self.data_dir().to_string_lossy().to_string(),
        }
    }

    /// Requests made per host since the last read, then cleared.
    pub fn net_stats(&self) -> HashMap<String, u32> {
        match crate::http::NET_STATS.lock() {
            Ok(mut stats) => std::mem::take(&mut *stats),
            Err(_) => Default::default(),
        }
    }

    /// The most recent playback timing lines, oldest first.
    pub fn playback_log(&self, lines: Option<usize>) -> Vec<String> {
        crate::playback_log::recent(lines.unwrap_or(200).min(400))
    }

    pub fn library_list(&self) -> Result<Vec<LibraryItem>, String> {
        let conn = self.db().conn();
        db::list_library(&conn).map_err(|e| e.to_string())
    }

    pub fn library_toggle(&self, item: LibraryItem) -> Job<bool> {
        let core = self.clone();
        self.spawn_blocking(move || library_toggle_in(core.db(), &item))
    }

    pub fn progress_list(&self) -> Result<Vec<ProgressItem>, String> {
        let conn = self.db().conn();
        db::list_progress(&conn).map_err(|e| e.to_string())
    }

    pub fn progress_for(&self, key: String) -> Result<Option<ProgressItem>, String> {
        let conn = self.db().conn();
        db::get_progress(&conn, &key).map_err(|e| e.to_string())
    }

    pub fn progress_clear(&self, key: String) -> Job<()> {
        let core = self.clone();
        self.spawn_blocking(move || {
            let conn = core.db().conn();
            db::clear_progress(&conn, &key).map_err(|e| e.to_string())
        })
    }

    pub fn watched_list(&self) -> Result<Vec<db::WatchedItem>, String> {
        let conn = self.db().conn();
        db::list_watched_items(&conn).map_err(|e| e.to_string())
    }

    pub fn watched_marks(&self, meta_id: String) -> Result<Vec<(String, i64)>, String> {
        let conn = self.db().conn();
        db::list_watched_marks(&conn, &meta_id).map_err(|e| e.to_string())
    }

    pub fn watched_keys(&self) -> Result<Vec<String>, String> {
        let conn = self.db().conn();
        db::all_watched_keys(&conn).map_err(|e| e.to_string())
    }

    pub fn watched_set(&self, key: String, meta_id: String, watched: bool) -> Job<()> {
        let core = self.clone();
        self.spawn_blocking(move || {
            // A blank key would land as a nameless row nothing can ever clear.
            if key.trim().is_empty() || meta_id.trim().is_empty() {
                return Err("A mark needs a title and a key".into());
            }
            let conn = core.db().conn();
            db::set_watched(&conn, &key, &meta_id, watched).map_err(|e| e.to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{CoreOptions, DuvyCore};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A temp data directory that removes itself.
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Self {
                path: std::env::temp_dir()
                    .join(format!("duvy-library-facade-{}-{id}", std::process::id())),
            }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn core() -> (TempDir, DuvyCore) {
        let dir = TempDir::new();
        let core = DuvyCore::open(CoreOptions {
            seed_default_addons: false,
            ..CoreOptions::new(dir.path(), "test")
        })
        .expect("core opens");
        (dir, core)
    }

    #[test]
    fn settings_set_applies_the_patch() {
        let (_dir, core) = core();
        let saved = core
            .settings_set(json!({ "accent": "nord" }))
            .wait()
            .expect("settings save");
        assert_eq!(saved.accent, "nord");
    }

    #[test]
    fn the_cache_handle_serves_and_invalidates() {
        let (_dir, core) = core();
        core.settings_cache().set(Settings {
            accent: "nord".into(),
            ..Settings::default()
        });
        assert_eq!(core.settings_get().accent, "nord");
        core.settings_cache().invalidate();
        // Nothing is stored yet, so the next read is the default.
        assert_eq!(core.settings_get().accent, Settings::default().accent);
    }

    #[test]
    fn toggling_a_library_item_adds_then_removes_it() {
        let (_dir, core) = core();
        let item = LibraryItem {
            id: "tt1".into(),
            media_type: "movie".into(),
            name: "Film".into(),
            poster: None,
            background: None,
            added_at: 0,
            meta: None,
        };
        assert!(core.library_toggle(item.clone()).wait().expect("add"));
        assert_eq!(core.library_list().expect("list").len(), 1);
        assert!(!core.library_toggle(item).wait().expect("remove"));
        assert!(core.library_list().expect("list").is_empty());
    }

    #[test]
    fn a_watched_mark_needs_a_key_and_a_title() {
        let (_dir, core) = core();
        let error = core
            .watched_set(" ".into(), "tt1".into(), true)
            .wait()
            .expect_err("a blank key is rejected");
        assert_eq!(error, "A mark needs a title and a key");
    }
}
