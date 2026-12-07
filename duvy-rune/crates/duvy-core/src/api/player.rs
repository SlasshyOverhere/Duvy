//! Player session facade: open, progress, snapshot, close.

use std::time::Instant;

use crate::core::DuvyCore;
use crate::events::{CoreEvent, PlaybackSnapshot};
use crate::models::PlaybackSession;
use crate::player_session;

impl DuvyCore {
    /// Starts a session and returns its generation. Emits an immediate PlayerTick.
    pub fn player_open(&self, session: PlaybackSession, title: String) -> u64 {
        let (generation, previous, snapshot) = self.player_slot().open(session, title);
        // A new source taking over is not news, but the old playhead must land.
        if let Some(previous) = previous {
            player_session::persist(self.db(), &self.settings_cached(), &previous.save_point());
        }
        self.events()
            .emit(CoreEvent::PlayerTick(Box::new(snapshot)));
        generation
    }

    /// Called from the Rune app's poll loop with the Rune player's clock.
    pub fn player_progress(&self, position: f64, duration: f64, paused: bool, ended: bool) {
        let progress =
            self.player_slot()
                .progress(position, duration, paused, ended, Instant::now());
        if let Some(save) = progress.save {
            player_session::persist(self.db(), &self.settings_cached(), &save);
        }
        if let Some(snapshot) = progress.tick {
            self.events()
                .emit(CoreEvent::PlayerTick(Box::new(snapshot)));
        }
        if progress.ended_now {
            self.events().emit(CoreEvent::PlayerEnded {
                reason: "eof".into(),
            });
        }
    }

    pub fn player_snapshot(&self) -> Option<PlaybackSnapshot> {
        self.player_slot().snapshot()
    }

    /// Final save, emits PlayerClosed. Idempotent for a generation.
    pub fn player_close(&self) -> Option<u64> {
        let session = self.player_slot().close()?;
        player_session::persist(self.db(), &self.settings_cached(), &session.save_point());
        let generation = session.generation();
        self.events().emit(CoreEvent::PlayerClosed { generation });
        Some(generation)
    }
}

#[cfg(test)]
mod tests {
    use crate::core::{CoreOptions, DuvyCore};
    use crate::db;
    use crate::events::CoreEvent;
    use crate::models::PlaybackSession;
    use crate::settings::Settings;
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
                    .join(format!("duvy-player-facade-{}-{id}", std::process::id())),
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

    fn open_core(dir: &TempDir) -> DuvyCore {
        DuvyCore::open(CoreOptions {
            seed_default_addons: false,
            ..CoreOptions::new(dir.path(), "test")
        })
        .expect("core opens")
    }

    fn core() -> (TempDir, DuvyCore) {
        let dir = TempDir::new();
        let core = open_core(&dir);
        (dir, core)
    }

    fn session(key: &str) -> PlaybackSession {
        PlaybackSession {
            key: key.into(),
            meta_id: "tt1".into(),
            media_type: "movie".into(),
            name: "Film".into(),
            ..PlaybackSession::default()
        }
    }

    #[test]
    fn open_emits_a_tick_and_close_saves_the_playhead() {
        let (_dir, core) = core();
        let mut events = core.subscribe();

        let generation = core.player_open(session("movie:1"), "Film".into());
        assert_eq!(generation, 1);
        match events.try_recv().expect("immediate tick") {
            CoreEvent::PlayerTick(snapshot) => {
                assert_eq!(snapshot.generation, 1);
                assert_eq!(snapshot.title, "Film");
                assert_eq!(
                    snapshot.session.as_ref().map(|s| s.key.as_str()),
                    Some("movie:1")
                );
            }
            other => panic!("expected a player tick, got {other:?}"),
        }

        core.player_progress(50.0, 100.0, false, false);
        assert_eq!(core.player_snapshot().expect("snapshot").position, 50.0);

        assert_eq!(core.player_close(), Some(1));
        assert_eq!(core.player_close(), None, "close is idempotent");
        assert!(core.player_snapshot().is_none());

        let item = db::get_progress(&core.db().conn(), "movie:1")
            .expect("query")
            .expect("saved row");
        assert_eq!(item.position, 50.0);
        assert_eq!(item.duration, 100.0);
    }

    #[test]
    fn a_finished_title_is_marked_watched_and_announced() {
        let (_dir, core) = core();
        let mut events = core.subscribe();
        core.player_open(session("movie:1"), "Film".into());
        core.player_progress(95.0, 100.0, false, true);

        let mut ended = false;
        while let Ok(event) = events.try_recv() {
            if matches!(event, CoreEvent::PlayerEnded { .. }) {
                ended = true;
            }
        }
        assert!(ended, "the end of playback is announced");
        assert_eq!(
            db::list_watched_marks(&core.db().conn(), "tt1")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn the_opening_seconds_are_not_saved() {
        let (_dir, core) = core();
        core.player_open(session("movie:1"), "Film".into());
        core.player_progress(3.0, 100.0, false, false);
        core.player_close();
        assert!(
            db::get_progress(&core.db().conn(), "movie:1")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn progress_tracking_off_writes_nothing() {
        let dir = TempDir::new();
        std::fs::create_dir_all(dir.path()).expect("data dir");
        let conn = db::open(&dir.path().join("duvy.db")).expect("database opens");
        Settings {
            track_progress: false,
            ..Settings::default()
        }
        .save(&conn)
        .expect("settings save");
        drop(conn);

        let core = open_core(&dir);
        core.player_open(session("movie:1"), "Film".into());
        core.player_progress(50.0, 100.0, false, false);
        core.player_close();
        assert!(
            db::get_progress(&core.db().conn(), "movie:1")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_replaced_session_gets_a_final_save() {
        let (_dir, core) = core();
        core.player_open(session("a"), "A".into());
        core.player_progress(50.0, 100.0, false, false);
        // Inside the 5 s window, so only the replacement can write this.
        core.player_progress(60.0, 100.0, false, false);
        core.player_open(session("b"), "B".into());

        let saved = db::get_progress(&core.db().conn(), "a")
            .unwrap()
            .expect("replaced session saved");
        assert_eq!(saved.position, 60.0);
        assert_eq!(core.player_snapshot().expect("snapshot").generation, 2);
    }
}
