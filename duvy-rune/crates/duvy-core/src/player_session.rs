//! The playback session behind the player facade.
//!
//! Rune's video player decodes and renders; this module keeps the session
//! identity, the snapshot the UI polls, and the progress rules the old mpv
//! ticker applied (`player.rs::persist`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::db::{self, ProgressItem};
use crate::events::PlaybackSnapshot;
use crate::models::PlaybackSession;
use crate::playback_log;
use crate::settings::Settings;

/// The old ticker saved every 5 s.
const SAVE_EVERY: Duration = Duration::from_secs(5);
/// A paused player must not rewrite the same row.
const MOVED: f64 = 0.5;

/// The extensions the two file pickers offer. Local playback goes no wider.
const PLAYABLE_EXT: &[&str] = &[
    "mkv", "mp4", "webm", "avi", "mov", "m4v", "ts", "srt", "ass", "ssa", "vtt", "sub",
];

/// Only remote HTTP(S) and local media files may reach the player.
pub fn validate_media_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("No media URL supplied".into());
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(());
    }
    // The pickers return a bare path; a file URL is decoded to the same thing.
    let path = if lower.starts_with("file:") {
        url::Url::parse(url)
            .ok()
            .and_then(|parsed| parsed.to_file_path().ok())
            .ok_or("Only http, https and local media files can be played")?
    } else {
        std::path::PathBuf::from(url)
    };
    validate_local_path(&path)
}

/// Rejects network shares, device namespaces and anything that is not media.
fn validate_local_path(path: &std::path::Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    if text.starts_with(r"\\") || text.starts_with("//") {
        return Err("Network and device paths cannot be played".into());
    }
    if !path.is_absolute() {
        return Err("Only http, https and local media files can be played".into());
    }
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !PLAYABLE_EXT.contains(&ext.as_str()) {
        return Err("Only media files can be played".into());
    }
    if !path.is_file() {
        return Err("That file cannot be read".into());
    }
    Ok(())
}

/// One open session plus its tick and save bookkeeping.
pub struct PlayerSession {
    generation: u64,
    session: PlaybackSession,
    title: String,
    position: f64,
    duration: f64,
    paused: bool,
    ended: bool,
    started: bool,
    last_save_at: Option<Instant>,
    last_saved: Option<(f64, bool, bool)>,
    last_tick: Option<Tick>,
}

/// The old `Tick::of`: quarter-second fields, so a 60 fps clock does not
/// emit a tick every frame.
#[derive(PartialEq)]
struct Tick {
    position: i64,
    duration: i64,
    paused: bool,
    ended: bool,
    started: bool,
}

impl Tick {
    fn of(session: &PlayerSession) -> Self {
        let quarter = |value: f64| (value * 4.0).round() as i64;
        Self {
            position: quarter(session.position),
            duration: quarter(session.duration),
            paused: session.paused,
            ended: session.ended,
            started: session.started,
        }
    }
}

/// The fields a progress save needs, cloned out of the slot lock.
#[derive(Clone)]
pub struct SavePoint {
    session: PlaybackSession,
    position: f64,
    duration: f64,
}

/// What one `player_progress` call produced.
#[derive(Default)]
pub struct Progress {
    /// The snapshot to emit when a visible field changed.
    pub tick: Option<PlaybackSnapshot>,
    /// Playback just reached its end.
    pub ended_now: bool,
    /// The session to persist, when the 5 s save is due.
    pub save: Option<SavePoint>,
}

impl PlayerSession {
    fn new(generation: u64, session: PlaybackSession, title: String) -> Self {
        Self {
            generation,
            session,
            title,
            position: 0.0,
            duration: 0.0,
            paused: false,
            ended: false,
            started: false,
            last_save_at: None,
            last_saved: None,
            last_tick: None,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        PlaybackSnapshot {
            generation: self.generation,
            session: Some(self.session.clone()),
            title: self.title.clone(),
            position: self.position,
            duration: self.duration,
            paused: self.paused,
            ended: self.ended,
            started: self.started,
        }
    }

    pub fn save_point(&self) -> SavePoint {
        SavePoint {
            session: self.session.clone(),
            position: self.position,
            duration: self.duration,
        }
    }

    /// Fold one poll of the Rune player's clock into the session.
    fn progress(
        &mut self,
        position: f64,
        duration: f64,
        paused: bool,
        ended: bool,
        now: Instant,
    ) -> Progress {
        let was_ended = self.ended;
        self.position = position.max(0.0);
        // A player that has not measured the stream yet reports 0.
        if duration > 0.0 {
            self.duration = duration;
        }
        self.paused = paused;
        self.ended = ended;
        // The first tick with a real position is the moment the picture exists.
        if !self.started && self.position > 0.0 {
            self.started = true;
        }

        let tick = Tick::of(self);
        let tick_changed = self.last_tick.as_ref() != Some(&tick);
        if tick_changed {
            self.last_tick = Some(tick);
        }

        let state = (self.position, self.paused, self.ended);
        let due = self
            .last_save_at
            .is_none_or(|at| now.saturating_duration_since(at) >= SAVE_EVERY)
            && self.last_saved.is_none_or(|last| {
                (state.0 - last.0).abs() > MOVED || state.1 != last.1 || state.2 != last.2
            });
        let save = if due {
            self.last_save_at = Some(now);
            self.last_saved = Some(state);
            Some(self.save_point())
        } else {
            None
        };

        Progress {
            tick: tick_changed.then(|| self.snapshot()),
            ended_now: ended && !was_ended,
            save,
        }
    }
}

/// The one open session, behind a lock a panic cannot brick.
pub struct PlayerSlot {
    current: Mutex<Option<PlayerSession>>,
    generation: AtomicU64,
}

impl PlayerSlot {
    pub fn new() -> Self {
        Self {
            current: Mutex::new(None),
            generation: AtomicU64::new(0),
        }
    }

    /// A poisoned payload is still a session, so it is used rather than lost.
    fn lock(&self) -> MutexGuard<'_, Option<PlayerSession>> {
        match self.current.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                playback_log::mark("player slot was poisoned; continuing");
                poisoned.into_inner()
            }
        }
    }

    /// Replace whatever was open. Returns the old session for a final save.
    pub fn open(
        &self,
        session: PlaybackSession,
        title: String,
    ) -> (u64, Option<PlayerSession>, PlaybackSnapshot) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let opened = PlayerSession::new(generation, session, title);
        let snapshot = opened.snapshot();
        let previous = self.lock().replace(opened);
        (generation, previous, snapshot)
    }

    pub fn snapshot(&self) -> Option<PlaybackSnapshot> {
        self.lock().as_ref().map(PlayerSession::snapshot)
    }

    pub fn progress(
        &self,
        position: f64,
        duration: f64,
        paused: bool,
        ended: bool,
        now: Instant,
    ) -> Progress {
        match self.lock().as_mut() {
            Some(session) => session.progress(position, duration, paused, ended, now),
            None => Progress::default(),
        }
    }

    /// Close and hand back the session so the caller can save it.
    pub fn close(&self) -> Option<PlayerSession> {
        self.lock().take()
    }
}

impl Default for PlayerSlot {
    fn default() -> Self {
        Self::new()
    }
}

/// The old `persist`: no session, unknown duration, the opening seconds and
/// the off switch are all skipped; a finished title is marked watched.
pub fn persist(db: &db::Db, settings: &Settings, point: &SavePoint) {
    if point.session.key.is_empty() || point.duration <= 0.0 || point.position <= 5.0 {
        return;
    }
    if !settings.track_progress {
        return;
    }
    let item = ProgressItem {
        key: point.session.key.clone(),
        meta_id: point.session.meta_id.clone(),
        media_type: point.session.media_type.clone(),
        name: point.session.name.clone(),
        poster: point.session.poster.clone(),
        background: point.session.background.clone(),
        season: point.session.season,
        episode: point.session.episode,
        episode_title: point.session.episode_title.clone(),
        position: point.position,
        duration: point.duration,
        updated_at: db::now(),
    };
    // Keep the row at completion: it carries the name and art the Watched list shows.
    let watched = point.position / point.duration >= db::FINISHED_AT;
    let conn = db.conn();
    let _ = db::save_playback(&conn, &item, watched);
}

#[cfg(test)]
mod tests {
    use super::{PlayerSlot, persist, validate_media_url};
    use crate::db;
    use crate::models::PlaybackSession;
    use crate::settings::Settings;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    /// A temp database file that removes itself, including the WAL sidecars.
    struct TempDb {
        path: std::path::PathBuf,
    }

    impl TempDb {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Self {
                path: std::env::temp_dir()
                    .join(format!("duvy-player-{}-{id}.db", std::process::id())),
            }
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm"] {
                let mut file = self.path.clone().into_os_string();
                file.push(suffix);
                let _ = std::fs::remove_file(std::path::PathBuf::from(file));
            }
        }
    }

    fn test_db() -> (TempDb, db::Db) {
        let temp = TempDb::new();
        let conn = db::open(&temp.path).expect("test database opens");
        (temp, db::Db(Mutex::new(conn)))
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

    fn save(db: &db::Db, position: f64, duration: f64, settings: &Settings) {
        let slot = PlayerSlot::new();
        slot.open(session("movie:1"), "Film".into());
        slot.progress(position, duration, false, false, Instant::now());
        let opened = slot.close().expect("open session");
        persist(db, settings, &opened.save_point());
    }

    #[test]
    fn the_opening_seconds_are_not_saved() {
        let (_temp, db) = test_db();
        save(&db, 5.0, 100.0, &Settings::default());
        assert!(db::get_progress(&db.conn(), "movie:1").unwrap().is_none());
    }

    #[test]
    fn an_unknown_duration_is_not_saved() {
        let (_temp, db) = test_db();
        save(&db, 50.0, 0.0, &Settings::default());
        assert!(db::get_progress(&db.conn(), "movie:1").unwrap().is_none());
    }

    #[test]
    fn progress_tracking_off_writes_nothing() {
        let (_temp, db) = test_db();
        let settings = Settings {
            track_progress: false,
            ..Settings::default()
        };
        save(&db, 50.0, 100.0, &settings);
        assert!(db::get_progress(&db.conn(), "movie:1").unwrap().is_none());
    }

    #[test]
    fn a_playhead_is_saved_and_a_finished_title_is_watched() {
        let (_temp, db) = test_db();
        save(&db, 50.0, 100.0, &Settings::default());
        let item = db::get_progress(&db.conn(), "movie:1")
            .unwrap()
            .expect("saved row");
        assert_eq!(item.position, 50.0);
        assert!(
            db::list_watched_marks(&db.conn(), "tt1")
                .unwrap()
                .is_empty()
        );

        save(&db, 95.0, 100.0, &Settings::default());
        assert_eq!(
            db::list_watched_marks(&db.conn(), "tt1").unwrap().len(),
            1,
            "past FINISHED_AT the title is marked watched"
        );
    }

    #[test]
    fn saves_are_throttled_to_one_every_five_seconds() {
        let slot = PlayerSlot::new();
        slot.open(session("movie:1"), "Film".into());
        let now = Instant::now();
        assert!(
            slot.progress(40.0, 100.0, false, false, now).save.is_some(),
            "the first save is due"
        );
        assert!(
            slot.progress(60.0, 100.0, false, false, now + Duration::from_secs(1))
                .save
                .is_none(),
            "inside the window nothing is written"
        );
        assert!(
            slot.progress(60.0, 100.0, false, false, now + Duration::from_secs(6))
                .save
                .is_some(),
            "after the window the moved playhead saves"
        );
        assert!(
            slot.progress(60.0, 100.0, false, false, now + Duration::from_secs(12))
                .save
                .is_none(),
            "a paused player does not rewrite the same row"
        );
    }

    #[test]
    fn ticks_only_fire_on_a_visible_change() {
        let slot = PlayerSlot::new();
        slot.open(session("movie:1"), "Film".into());
        let now = Instant::now();
        let first = slot.progress(10.0, 100.0, false, false, now);
        assert!(first.tick.is_some());
        assert!(first.tick.unwrap().started);
        // Inside the same quarter second nothing changed.
        assert!(slot.progress(10.1, 100.0, false, false, now).tick.is_none());
        assert!(slot.progress(10.5, 100.0, true, false, now).tick.is_some());
    }

    #[test]
    fn ending_fires_once() {
        let slot = PlayerSlot::new();
        slot.open(session("movie:1"), "Film".into());
        let now = Instant::now();
        assert!(!slot.progress(99.0, 100.0, false, false, now).ended_now);
        assert!(slot.progress(100.0, 100.0, false, true, now).ended_now);
        assert!(!slot.progress(100.0, 100.0, false, true, now).ended_now);
    }

    #[test]
    fn one_session_at_a_time_and_generations_never_repeat() {
        let slot = PlayerSlot::new();
        let (first, previous, _) = slot.open(session("a"), "A".into());
        assert!(previous.is_none());
        let (second, previous, snapshot) = slot.open(session("b"), "B".into());
        assert_eq!(first, 1);
        assert_eq!(second, 2);
        assert_eq!(previous.expect("replaced session").generation(), 1);
        assert_eq!(snapshot.generation, 2);
        assert_eq!(slot.snapshot().expect("open session").generation, 2);
        assert_eq!(slot.close().expect("open session").generation(), 2);
        assert!(slot.close().is_none(), "close is idempotent");
    }

    #[test]
    fn media_urls_must_be_http_https_or_file() {
        assert!(validate_media_url("https://cdn.example/movie.mkv").is_ok());
        assert!(validate_media_url("http://cdn.example/movie.mkv").is_ok());
        assert!(validate_media_url("magnet:?xt=urn:btih:abc").is_err());
        assert!(validate_media_url("   ").is_err());
        assert!(validate_media_url("movie.mkv").is_err());
    }

    /// A real file with the extension a picker would return.
    fn temp_file(ext: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("duvy-media-{nanos}.{ext}"));
        std::fs::write(&path, b"x").unwrap();
        path
    }

    #[test]
    fn a_path_a_picker_returns_is_playable() {
        for ext in ["mkv", "mp4", "srt"] {
            let path = temp_file(ext);
            assert!(validate_media_url(&path.to_string_lossy()).is_ok(), "{ext}");
            let url = url::Url::from_file_path(&path).unwrap().to_string();
            assert!(validate_media_url(&url).is_ok(), "{ext} as file URL");
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn paths_outside_the_picker_filters_are_rejected() {
        let path = temp_file("txt");
        assert!(validate_media_url(&path.to_string_lossy()).is_err());
        let _ = std::fs::remove_file(path);
        assert!(validate_media_url(r"C:\Windows\System32\drivers\etc\hosts").is_err());
        assert!(validate_media_url(r"C:\Movies\missing.mkv").is_err());
    }

    #[test]
    fn network_and_device_paths_are_rejected() {
        assert!(validate_media_url(r"\\server\share\movie.mkv").is_err());
        assert!(validate_media_url("//server/share/movie.mkv").is_err());
        assert!(validate_media_url(r"\\?\C:\movie.mkv").is_err());
        assert!(validate_media_url("file://server/share/movie.mkv").is_err());
    }

    #[test]
    fn a_poisoned_slot_still_opens() {
        let slot = PlayerSlot::new();
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = slot.lock();
            panic!("holder panicked");
        }));
        assert!(poisoned.is_err());
        let (generation, previous, snapshot) = slot.open(session("a"), "A".into());
        assert_eq!(generation, 1);
        assert!(previous.is_none());
        assert_eq!(snapshot.generation, 1);
    }
}
