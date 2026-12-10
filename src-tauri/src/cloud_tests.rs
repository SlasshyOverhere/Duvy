//! Cloud store tests: schema, upserts, the failure log, progress and the
//! library queries, against a real temp database like `db_tests`.

use crate::cloud::{archive, ddl, downloads, enrich, library, parse, scan, tools};
use crate::db;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

struct TempDb {
    path: PathBuf,
}

impl TempDb {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self {
            path: std::env::temp_dir()
                .join(format!("duvy-cloud-test-{}-{id}.db", std::process::id())),
        }
    }

    fn open(&self) -> rusqlite::Connection {
        db::open(&self.path).expect("test database opens")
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

fn movie_row(file_id: &str, title: &str) -> library::MediaRow {
    library::MediaRow {
        media_type: "movie".into(),
        title: title.into(),
        year: Some(2010),
        cloud_file_id: Some(file_id.into()),
        cloud_folder_id: Some("folder-1".into()),
        file_size_bytes: Some(1234),
        ..library::MediaRow::default()
    }
}

fn count(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn cloud_schema_migrates_once_and_keeps_its_tables() {
    let temp = TempDb::new();
    {
        let conn = temp.open();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 6);
        for table in [
            "cloud_folders",
            "cloud_kv",
            "cloud_index_failures",
            "cloud_media",
            "cloud_episode_metadata",
            "cloud_zip_archives",
            "cloud_ddl_sources",
            "cloud_download_jobs",
            "cloud_notifications",
        ] {
            let found: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(found, 1, "missing {table}");
        }
    }
    // Reopening must not rebuild or duplicate anything.
    let conn = temp.open();
    assert_eq!(count(&conn, "cloud_media"), 0);
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 6);
}

#[test]
fn media_upsert_is_idempotent_and_keeps_progress() {
    let temp = TempDb::new();
    let conn = temp.open();
    let first = library::upsert_media(&conn, &movie_row("file-1", "Inception")).unwrap();
    library::update_progress(&conn, first, 600.0, 1000.0).unwrap();

    let second = library::upsert_media(&conn, &movie_row("file-1", "Inception")).unwrap();
    assert_eq!(first, second, "the same Drive file is the same row");
    assert_eq!(count(&conn, "cloud_media"), 1);
    let info = library::media_info(&conn, first).unwrap();
    assert_eq!(info.resume_position_seconds, 600.0);
    assert_eq!(info.duration_seconds, Some(1000.0));

    // A rescan with a better title updates in place.
    library::upsert_media(&conn, &movie_row("file-1", "Inception (2010)")).unwrap();
    assert_eq!(count(&conn, "cloud_media"), 1);
    assert_eq!(
        library::media_info(&conn, first).unwrap().title,
        "Inception (2010)"
    );
}

#[test]
fn a_show_row_is_shared_by_all_its_episodes() {
    let temp = TempDb::new();
    let conn = temp.open();
    let metadata = enrich::MediaMetadata {
        title: "Breaking Bad".into(),
        tmdb_id: Some(1396),
        ..enrich::MediaMetadata::default()
    };
    let episode = |name: &str| parse::parse_with_folders(name, &[]).unwrap();

    let first = library::find_or_create_show(
        &conn,
        Some("root"),
        &episode("Breaking.Bad.S01E02.mkv"),
        Some(&metadata),
    )
    .unwrap();
    let again = library::find_or_create_show(
        &conn,
        Some("root"),
        &episode("Breaking.Bad.S01E02.mkv"),
        Some(&metadata),
    )
    .unwrap();
    assert_eq!(first, again);
    // Another episode, matched by TMDB id.
    let other = library::find_or_create_show(
        &conn,
        Some("root"),
        &episode("Breaking.Bad.S02E01.mkv"),
        Some(&metadata),
    )
    .unwrap();
    assert_eq!(first, other);
    // No metadata at all: the parsed title still groups.
    let bare = library::find_or_create_show(
        &conn,
        Some("root"),
        &episode("Breaking.Bad.S03E01.mkv"),
        None,
    )
    .unwrap();
    assert_eq!(first, bare);
    assert_eq!(count(&conn, "cloud_media"), 1);
}

#[test]
fn episode_metadata_cache_upserts_by_series_season_episode() {
    let temp = TempDb::new();
    let conn = temp.open();
    let first = enrich::MediaMetadata {
        episode_title: Some("Cat's in the Bag".into()),
        still: Some("https://img/e1.jpg".into()),
        air_date: Some("2008-01-27".into()),
        rating: Some(8.2),
        ..enrich::MediaMetadata::default()
    };
    library::save_episode_metadata(&conn, 1396, 1, 1, &first).unwrap();
    // Re-running with a fresher record updates the same cache row.
    let second = enrich::MediaMetadata {
        episode_title: Some("Cat's in the Bag...".into()),
        rating: Some(8.3),
        ..enrich::MediaMetadata::default()
    };
    library::save_episode_metadata(&conn, 1396, 1, 1, &second).unwrap();
    assert_eq!(count(&conn, "cloud_episode_metadata"), 1);

    let cached = library::cached_episode_metadata(&conn, 1396, 1, 1)
        .unwrap()
        .unwrap();
    assert_eq!(cached.episode_title.as_deref(), Some("Cat's in the Bag..."));
    assert_eq!(cached.still.as_deref(), Some("https://img/e1.jpg"));
    assert_eq!(cached.air_date.as_deref(), Some("2008-01-27"));
    assert_eq!(cached.rating, Some(8.3));
    assert!(
        library::cached_episode_metadata(&conn, 1396, 9, 9)
            .unwrap()
            .is_none()
    );
}

#[test]
fn failure_rows_are_retried_and_cleared() {
    let temp = TempDb::new();
    let conn = temp.open();
    library::record_failure(&conn, "f1", "A.mkv", "first error").unwrap();
    library::record_failure(&conn, "f1", "A.mkv", "second error").unwrap();
    library::record_failure(&conn, "f2", "B.zip", "Archive indexing arrives in P2").unwrap();

    let pending = library::pending_failures(&conn, 10).unwrap();
    assert_eq!(pending.len(), 2);
    let first = pending.iter().find(|row| row.cloud_file_id == "f1").unwrap();
    assert_eq!(first.last_error.as_deref(), Some("second error"));
    assert_eq!(first.file_name.as_deref(), Some("A.mkv"));

    library::clear_failure(&conn, "f1").unwrap();
    let pending = library::pending_failures(&conn, 10).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].cloud_file_id, "f2");
}

#[test]
fn progress_follows_the_93_percent_rule() {
    let temp = TempDb::new();
    let conn = temp.open();
    let id = library::upsert_media(&conn, &movie_row("file-1", "A Film")).unwrap();

    library::update_progress(&conn, id, 920.0, 1000.0).unwrap();
    let resume = library::resume_info(&conn, id).unwrap();
    assert_eq!(resume.position, 920.0);
    assert_eq!(resume.percent, 92.0);
    assert_eq!(library::continue_watching(&conn, 10).unwrap().len(), 1);

    library::update_progress(&conn, id, 930.0, 1000.0).unwrap();
    let resume = library::resume_info(&conn, id).unwrap();
    assert_eq!(resume.position, 0.0, "93% clears the resume point");
    let info = library::media_info(&conn, id).unwrap();
    assert!(info.last_watched.is_some(), "and stamps the watch time");
    assert!(
        library::continue_watching(&conn, 10).unwrap().is_empty(),
        "a finished title does not resume"
    );

    // A shortfile that has not started is not "continue watching" either.
    library::clear_progress(&conn, id).unwrap();
    assert!(library::media_info(&conn, id).unwrap().last_watched.is_none());
    assert!(library::continue_watching(&conn, 10).unwrap().is_empty());

    let fresh = library::upsert_media(&conn, &movie_row("file-2", "Another Film")).unwrap();
    library::update_progress(&conn, fresh, 10.0, 0.0).unwrap();
    let resume = library::resume_info(&conn, fresh).unwrap();
    assert_eq!(resume.position, 10.0);
    assert_eq!(resume.percent, 0.0, "no duration means no percent");
    assert_eq!(library::continue_watching(&conn, 10).unwrap().len(), 1);

    library::mark_complete(&conn, fresh, true).unwrap();
    assert!(library::continue_watching(&conn, 10).unwrap().is_empty());
    library::mark_complete(&conn, fresh, false).unwrap();
    assert!(
        library::media_info(&conn, fresh)
            .unwrap()
            .last_watched
            .is_none()
    );
}

#[test]
fn the_library_filters_by_type_parent_and_query() {
    let temp = TempDb::new();
    let conn = temp.open();
    let movie = library::upsert_media(&conn, &movie_row("file-1", "Inception")).unwrap();

    let parsed = parse::parse_with_folders("Breaking.Bad.S01E02.mkv", &[]).unwrap();
    let show = library::find_or_create_show(&conn, Some("folder-1"), &parsed, None).unwrap();
    let episode = library::upsert_media(
        &conn,
        &library::MediaRow {
            parent_id: Some(show),
            media_type: "tvepisode".into(),
            title: "S01E02".into(),
            season_number: Some(1),
            episode_number: Some(2),
            cloud_file_id: Some("file-2".into()),
            ..library::MediaRow::default()
        },
    )
    .unwrap();

    let filter = |media_type: Option<&str>, parent: Option<i64>, query: Option<&str>| {
        library::CloudLibraryFilter {
            media_type: media_type.map(str::to_string),
            parent_id: parent,
            query: query.map(str::to_string),
            limit: None,
        }
    };

    let all = library::query_library(&conn, &filter(None, None, None)).unwrap();
    assert_eq!(all.len(), 2, "movies and shows, not children");
    let ids: Vec<i64> = all.iter().map(|row| row.id).collect();
    assert!(ids.contains(&movie) && ids.contains(&show));

    let tv = library::query_library(&conn, &filter(Some("tv"), None, None)).unwrap();
    assert_eq!(tv.len(), 1);
    assert_eq!(tv[0].id, show);

    let children = library::query_library(&conn, &filter(None, Some(show), None)).unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].id, episode);

    let found = library::query_library(&conn, &filter(None, None, Some("incep"))).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, movie);

    // LIKE wildcards in the query are literal text, not patterns.
    assert!(
        library::query_library(&conn, &filter(None, None, Some("%"))).unwrap().is_empty(),
        "a lone % must not match everything"
    );

    assert_eq!(library::episodes(&conn, show).unwrap(), vec![children[0].clone()]);

    let stats = library::stats(&conn).unwrap();
    assert_eq!(stats.movies, 1);
    assert_eq!(stats.shows, 1);
    assert_eq!(stats.episodes, 1);
    assert_eq!(stats.bytes, 1234);

    let recent = library::recently_added(&conn, 10).unwrap();
    assert_eq!(recent.len(), 2, "one card per piece of content");
    assert!(recent.iter().any(|row| row.id == show));
    assert!(recent.iter().all(|row| row.id != episode));

    let searched = library::search(&conn, "S01E02").unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, episode);
}

#[test]
fn recently_added_is_one_card_per_top_level_row_ordered_by_newest_episode() {
    let temp = TempDb::new();
    let conn = temp.open();
    let movie = library::upsert_media(&conn, &movie_row("movie-file", "A Film")).unwrap();
    let parsed = parse::parse_with_folders("Some.Show.S01E01.mkv", &[]).unwrap();
    let show = library::find_or_create_show(&conn, Some("folder-1"), &parsed, None).unwrap();

    let mut episodes = Vec::new();
    for number in 1..=3 {
        episodes.push(
            library::upsert_media(
                &conn,
                &library::MediaRow {
                    parent_id: Some(show),
                    media_type: "tvepisode".into(),
                    title: format!("S01E0{number}"),
                    season_number: Some(1),
                    episode_number: Some(number),
                    cloud_file_id: Some(format!("episode-{number}")),
                    ..library::MediaRow::default()
                },
            )
            .unwrap(),
        );
    }
    let set_indexed_at = |id: i64, at: i64| {
        conn.execute(
            "UPDATE cloud_media SET indexed_at = ?1 WHERE id = ?2",
            rusqlite::params![at, id],
        )
        .unwrap();
    };
    // The show row itself is old; its newest episode (3000) puts it first.
    set_indexed_at(show, 500);
    set_indexed_at(episodes[0], 1000);
    set_indexed_at(episodes[1], 3000);
    set_indexed_at(episodes[2], 1500);
    set_indexed_at(movie, 2000);

    let recent = library::recently_added(&conn, 10).unwrap();
    let ids: Vec<i64> = recent.iter().map(|row| row.id).collect();
    assert_eq!(ids, vec![show, movie], "show once, then the movie");
    assert_eq!(recent[0].media_type, "tvshow");
    assert_eq!(recent[1].media_type, "movie");

    // Once no episode is newer than the movie, the movie leads instead.
    set_indexed_at(episodes[1], 900);
    let recent = library::recently_added(&conn, 10).unwrap();
    let ids: Vec<i64> = recent.iter().map(|row| row.id).collect();
    assert_eq!(ids, vec![movie, show]);
}

#[test]
fn adaptive_window_grows_on_success_streaks_and_halves_on_failure() {
    let mut window = scan::AdaptiveWindow::new();
    assert_eq!(window.window, 4);
    assert!((8..=16).contains(&window.ceiling));
    for _ in 0..8 {
        window.on_success();
    }
    assert_eq!(window.window, 5);
    for _ in 0..8 {
        window.on_success();
    }
    assert_eq!(window.window, 6);
    window.on_failure();
    assert_eq!(window.window, 3);
    window.on_failure();
    assert_eq!(window.window, 2, "floor is 2");
    window.on_failure();
    assert_eq!(window.window, 2);

    let mut capped = scan::AdaptiveWindow::new();
    for _ in 0..1000 {
        capped.on_success();
    }
    assert_eq!(capped.window, capped.ceiling);
    assert_eq!(capped.stats().max_window, capped.ceiling);
}

#[tokio::test]
async fn adaptive_map_preserves_order_and_bounds_concurrency() {
    let live = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let cancel = AtomicBool::new(false);
    let (results, stats) = scan::bounded_map_adaptive((0..64usize).collect(), &cancel, {
        let live = live.clone();
        let peak = peak.clone();
        move |index, item| {
            let live = live.clone();
            let peak = peak.clone();
            async move {
                let now = live.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::task::yield_now().await;
                live.fetch_sub(1, Ordering::SeqCst);
                (index, item * 10, item % 3 != 0)
            }
        }
    })
    .await;
    assert_eq!(
        results,
        (0..64usize).map(|item| item * 10).collect::<Vec<_>>()
    );
    // Ok-flag propagation: multiples of 3 fail (22 of 0..64), the rest pass.
    assert_eq!(stats.failures, 22);
    assert_eq!(stats.successes, 42);
    assert_eq!(stats.initial_window, 4);
    assert!((8..=16).contains(&stats.ceiling));
    assert!(stats.max_window <= stats.ceiling);
    assert!(stats.final_window >= 2 && stats.final_window <= stats.ceiling);
    let observed = peak.load(Ordering::SeqCst);
    assert!(observed > 1, "futures actually overlapped");
    assert!(observed <= stats.max_window && observed <= stats.ceiling);
}

#[tokio::test]
async fn adaptive_map_grows_its_window_after_every_eight_successes() {
    let cancel = AtomicBool::new(false);
    let (results, stats) =
        scan::bounded_map_adaptive((0..64usize).collect(), &cancel, |index, item| async move {
            tokio::task::yield_now().await;
            (index, item, true)
        })
        .await;
    assert_eq!(results, (0..64usize).collect::<Vec<_>>());
    assert_eq!(stats.successes, 64);
    assert_eq!(stats.failures, 0);
    // 64 successes grow the window 8 times from 4, capped at the ceiling.
    assert_eq!(stats.final_window, (4 + 8).min(stats.ceiling));
    assert_eq!(stats.max_window, stats.final_window);
}

#[test]
fn folders_roundtrip_and_remove() {
    let temp = TempDb::new();
    let conn = temp.open();
    assert!(library::list_folders(&conn).unwrap().is_empty());

    let added = library::add_folder(&conn, "drive-1", "Movies").unwrap();
    assert_eq!(added.folder_id, "drive-1");
    assert_eq!(added.folder_name, "Movies");
    assert!(added.auto_scan);
    assert_eq!(added.last_scanned, None);

    // Adding the same Drive folder again renames it instead of duplicating.
    let again = library::add_folder(&conn, "drive-1", "My Movies").unwrap();
    assert_eq!(again.id, added.id);
    assert_eq!(again.folder_name, "My Movies");
    assert_eq!(library::list_folders(&conn).unwrap().len(), 1);

    library::mark_folder_scanned(&conn, added.id, 123).unwrap();
    assert_eq!(
        library::folder_by_id(&conn, added.id)
            .unwrap()
            .unwrap()
            .last_scanned,
        Some(123)
    );

    assert!(library::remove_folder(&conn, added.id).unwrap().is_empty());
}

#[test]
fn deleting_a_drive_file_removes_its_rows_and_children_cascade() {
    let temp = TempDb::new();
    let conn = temp.open();
    let parsed = parse::parse_with_folders("Show.S01E01.mkv", &[]).unwrap();
    let show = library::find_or_create_show(&conn, Some("root"), &parsed, None).unwrap();
    library::upsert_media(
        &conn,
        &library::MediaRow {
            parent_id: Some(show),
            media_type: "tvepisode".into(),
            title: "S01E01".into(),
            season_number: Some(1),
            episode_number: Some(1),
            cloud_file_id: Some("episode-file".into()),
            ..library::MediaRow::default()
        },
    )
    .unwrap();
    assert_eq!(count(&conn, "cloud_media"), 2);

    assert_eq!(
        library::delete_by_cloud_file(&conn, "episode-file").unwrap(),
        1
    );
    assert_eq!(count(&conn, "cloud_media"), 1, "the show row stays");
    // Deleting the show takes its children with it.
    conn.execute("DELETE FROM cloud_media WHERE id = ?1", [show])
        .unwrap();
    assert_eq!(count(&conn, "cloud_media"), 0);
}

#[test]
fn cloud_kv_roundtrips() {
    let temp = TempDb::new();
    let conn = temp.open();
    assert_eq!(library::kv_get(&conn, "token").unwrap(), None);
    library::kv_set(&conn, "token", "abc").unwrap();
    library::kv_set(&conn, "token", "def").unwrap();
    assert_eq!(library::kv_get(&conn, "token").unwrap().as_deref(), Some("def"));
    library::kv_delete(&conn, "token").unwrap();
    assert_eq!(library::kv_get(&conn, "token").unwrap(), None);
}

// ---------------------------------------------------------------------------
// ZIP archives
// ---------------------------------------------------------------------------

fn zip_row(archive_id: &str, path: &str, parent: Option<i64>) -> library::MediaRow {
    library::MediaRow {
        parent_id: parent,
        media_type: "tvepisode".into(),
        title: "S01E01".into(),
        season_number: Some(1),
        episode_number: Some(1),
        cloud_file_id: Some(archive_id.into()),
        parent_zip_id: Some(archive_id.into()),
        zip_entry_path: Some(path.into()),
        archive_format: Some("zip".into()),
        zip_local_header_offset: Some(100),
        zip_data_start_offset: Some(130),
        zip_compressed_size: Some(50),
        zip_uncompressed_size: Some(80),
        zip_crc32: Some(1234),
        zip_compression_method: Some(8),
        file_size_bytes: Some(80),
        ..library::MediaRow::default()
    }
}

#[test]
fn archive_analysis_rows_upsert_in_place() {
    let temp = TempDb::new();
    let conn = temp.open();
    let mut record = archive::ZipArchiveRecord {
        zip_file_id: "archive-1".into(),
        filename: "Show.zip".into(),
        archive_format: "zip".into(),
        file_size_bytes: Some(1000),
        compression_type: Some("mixed".into()),
        central_dir_offset: Some(900),
        central_dir_size: Some(100),
        total_entries: 3,
        video_entries: 2,
        skipped_entries: 1,
        last_error: Some("1 entries skipped: encrypted entry".into()),
        last_analyzed: 1,
    };
    library::upsert_zip_archive(&conn, &record).unwrap();
    assert_eq!(count(&conn, "cloud_zip_archives"), 1);

    record.video_entries = 1;
    record.skipped_entries = 2;
    record.last_error = None;
    record.last_analyzed = 2;
    library::upsert_zip_archive(&conn, &record).unwrap();

    assert_eq!(count(&conn, "cloud_zip_archives"), 1);
    let stored = library::zip_archive(&conn, "archive-1").unwrap().unwrap();
    assert_eq!(stored.video_entries, 1);
    assert_eq!(stored.skipped_entries, 2);
    assert_eq!(stored.last_error, None);
    assert_eq!(stored.last_analyzed, 2);
    assert_eq!(stored.central_dir_offset, Some(900));
    assert!(library::zip_archive(&conn, "missing").unwrap().is_none());
}

#[test]
fn archive_indexed_current_skips_unchanged_archives_only() {
    let temp = TempDb::new();
    let conn = temp.open();
    let record = archive::ZipArchiveRecord {
        zip_file_id: "archive-9".into(),
        filename: "Show.zip".into(),
        archive_format: "zip".into(),
        file_size_bytes: Some(4096),
        last_analyzed: 1,
        ..archive::ZipArchiveRecord::default()
    };
    assert!(!library::archive_indexed_current(&conn, "archive-9", Some(4096)).unwrap());
    library::stamp_parse_version(&conn, "archive-9").unwrap();
    library::upsert_zip_archive(&conn, &record).unwrap();
    assert!(library::archive_indexed_current(&conn, "archive-9", Some(4096)).unwrap());
    assert!(library::archive_indexed_current(&conn, "archive-9", None).unwrap());
    assert!(!library::archive_indexed_current(&conn, "archive-9", Some(8192)).unwrap());

    // A record claiming video entries but with no rows left is not current:
    // the next scan must index it again instead of skipping forever.
    let wiped = archive::ZipArchiveRecord {
        video_entries: 3,
        ..record.clone()
    };
    library::upsert_zip_archive(&conn, &wiped).unwrap();
    assert!(!library::archive_indexed_current(&conn, "archive-9", Some(4096)).unwrap());

    let failed = archive::ZipArchiveRecord {
        last_error: Some("nope".into()),
        ..record
    };
    library::upsert_zip_archive(&conn, &failed).unwrap();
    assert!(!library::archive_indexed_current(&conn, "archive-9", Some(4096)).unwrap());
}

#[test]
fn suspicious_top_level_finds_untagged_and_unmatched_rows() {
    let temp = TempDb::new();
    let conn = temp.open();
    let mut bad = zip_row("file-bad", "", None);
    bad.media_type = "movie".into();
    bad.title = "Ghost Mansion WEB-DL 0-Korean H 264".into();
    bad.cloud_file_id = Some("file-bad".into());
    library::upsert_media(&conn, &bad).unwrap();

    let mut good = zip_row("file-good", "", None);
    good.media_type = "movie".into();
    good.title = "Dhindora".into();
    good.poster_path = Some("https://img.example/p.jpg".into());
    good.tmdb_id = Some(42);
    good.cloud_file_id = Some("file-good".into());
    library::upsert_media(&conn, &good).unwrap();

    let mut unmatched = zip_row("file-unmatched", "", None);
    unmatched.media_type = "movie".into();
    unmatched.title = "Some Obscure Film".into();
    unmatched.cloud_file_id = Some("file-unmatched".into());
    library::upsert_media(&conn, &unmatched).unwrap();

    let found = library::suspicious_top_level(&conn).unwrap();
    let titles: Vec<&str> = found.iter().map(|row| row.file_id.as_deref().unwrap_or("")).collect();
    assert!(titles.contains(&"file-bad"), "tagged title must be suspicious");
    assert!(titles.contains(&"file-unmatched"), "unmatched must be suspicious");
    assert!(!titles.contains(&"file-good"), "complete row must be left alone");
}

#[test]
fn notifications_round_trip_and_mark_read() {
    let temp = TempDb::new();
    let conn = temp.open();
    let id = library::add_notification(&conn, "scan", "New media indexed", "Indexed 3 items").unwrap();
    assert!(id > 0);
    let list = library::list_notifications(&conn, 50).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "New media indexed");
    assert!(!list[0].is_read);
    assert_eq!(library::mark_notifications_read(&conn).unwrap(), 1);
    assert_eq!(library::mark_notifications_read(&conn).unwrap(), 0);
    let list = library::list_notifications(&conn, 50).unwrap();
    assert!(list[0].is_read);
}

#[test]
fn archive_entries_are_idempotent_and_stale_rows_are_deleted() {
    let temp = TempDb::new();
    let conn = temp.open();
    let archive_id = "archive-1";
    let rows = vec![
        zip_row(archive_id, "Show/S01E01.mkv", None),
        zip_row(archive_id, "Show/S01E02.mkv", None),
    ];

    assert_eq!(
        library::index_archive_entries(&conn, archive_id, &rows).unwrap(),
        2
    );
    let ids = |conn: &rusqlite::Connection| -> Vec<i64> {
        let mut stmt = conn
            .prepare(
                "SELECT id FROM cloud_media WHERE cloud_file_id = ?1 ORDER BY zip_entry_path",
            )
            .unwrap();
        stmt.query_map([archive_id], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    let first = ids(&conn);

    // Indexing the same archive again lands on the same rows.
    assert_eq!(
        library::index_archive_entries(&conn, archive_id, &rows).unwrap(),
        2
    );
    assert_eq!(ids(&conn), first);
    assert_eq!(count(&conn, "cloud_media"), 2);

    let stored: (i64, i64, i64, i64, i64) = conn
        .query_row(
            "SELECT zip_local_header_offset, zip_data_start_offset, zip_compressed_size,
                    zip_uncompressed_size, zip_crc32
             FROM cloud_media WHERE zip_entry_path = 'Show/S01E01.mkv'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .unwrap();
    assert_eq!(stored, (100, 130, 50, 80, 1234));

    // The entry disappeared from the archive: its row goes with it.
    assert_eq!(
        library::index_archive_entries(&conn, archive_id, &rows[..1]).unwrap(),
        1
    );
    assert_eq!(ids(&conn), first[..1].to_vec());
    assert_eq!(count(&conn, "cloud_media"), 1);
}

#[test]
fn a_show_row_survives_archive_reindexing_and_archive_deletion_cleans_up() {
    let temp = TempDb::new();
    let conn = temp.open();
    let parsed = parse::parse_with_folders("Show.S01E01.mkv", &[]).unwrap();
    let show = library::find_or_create_show(&conn, Some("root"), &parsed, None).unwrap();
    let episode = library::upsert_media(&conn, &zip_row("archive-1", "Show/S01E01.mkv", Some(show)))
        .unwrap();

    assert_eq!(
        library::archive_id_for_media(&conn, episode).unwrap().as_deref(),
        Some("archive-1")
    );
    assert_eq!(library::archive_id_for_media(&conn, show).unwrap(), None);
    assert_eq!(library::archive_id_for_media(&conn, 999).unwrap(), None);

    // Re-indexing with no entries must not delete the show or its episodes.
    library::index_archive_entries(&conn, "archive-1", &[]).unwrap();
    assert_eq!(count(&conn, "cloud_media"), 2);
    assert!(library::media_info(&conn, show).is_ok());

    library::upsert_zip_archive(
        &conn,
        &archive::ZipArchiveRecord {
            zip_file_id: "archive-1".into(),
            filename: "Show.zip".into(),
            archive_format: "zip".into(),
            last_analyzed: 1,
            ..archive::ZipArchiveRecord::default()
        },
    )
    .unwrap();
    library::delete_by_cloud_file(&conn, "archive-1").unwrap();
    assert_eq!(count(&conn, "cloud_media"), 1, "the show row stays");
    assert_eq!(count(&conn, "cloud_zip_archives"), 0);
}

// ---------------------------------------------------------------------------
// Direct links
// ---------------------------------------------------------------------------

#[test]
fn direct_link_urls_must_be_https_and_public() {
    assert!(ddl::parse_https_url("https://example.com/a.zip").is_ok());
    assert!(ddl::parse_https_url("http://example.com/a.zip").is_err());
    for host in [
        "https://localhost/a.zip",
        "https://127.0.0.1/a.zip",
        "https://192.168.1.5/a.zip",
        "https://169.254.169.254/a.zip",
        "https://metadata.google.internal/a.zip",
        "https://[::1]/a.zip",
    ] {
        assert!(
            ddl::parse_https_url(host).is_err(),
            "{host} must be refused"
        );
    }
}

#[test]
fn a_link_without_range_support_is_refused() {
    assert!(ddl::require_range_support(true).is_ok());
    assert!(ddl::require_range_support(false).is_err());
}

#[test]
fn ddl_sources_persist_with_their_entries_and_delete_cascades() {
    let temp = TempDb::new();
    let conn = temp.open();
    conn.execute(
        "INSERT INTO cloud_ddl_sources (
           id, url, filename, file_size, archive_format, entry_count, video_count,
           cd_offset, cd_size, created_at, last_verified_at, is_expired)
         VALUES ('src-1', 'https://example.com/Show.zip', 'Show.zip', 1000, 'zip', 3, 2,
                 900, 100, 1, 2, 0)",
        [],
    )
    .unwrap();
    let episode = library::upsert_media(
        &conn,
        &library::MediaRow {
            media_type: "tvepisode".into(),
            title: "S01E01".into(),
            cloud_file_id: Some("src-1".into()),
            parent_zip_id: Some("src-1".into()),
            zip_entry_path: Some("Show/S01E01.mkv".into()),
            ..library::MediaRow::default()
        },
    )
    .unwrap();
    conn.execute(
        "UPDATE cloud_media SET ddl_source_id = 'src-1' WHERE id = ?1",
        [episode],
    )
    .unwrap();

    let sources = ddl::list_sources(&conn).unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].url, "https://example.com/Show.zip");
    assert_eq!(sources[0].entry_count, 3);
    assert_eq!(sources[0].file_size, Some(1000));
    assert!(!sources[0].is_expired);
    assert_eq!(
        ddl::source_url(&conn, "src-1").unwrap().as_deref(),
        Some("https://example.com/Show.zip")
    );
    assert_eq!(library::media_for_ddl_source(&conn, "src-1").unwrap().len(), 1);

    ddl::delete_source(&conn, "src-1").unwrap();
    assert!(ddl::list_sources(&conn).unwrap().is_empty());
    assert!(library::media_for_ddl_source(&conn, "src-1").unwrap().is_empty());
    assert!(ddl::source_url(&conn, "src-1").unwrap().is_none());
}

#[test]
fn refresh_accepts_only_the_same_archive() {
    let record = archive::ZipArchiveRecord {
        file_size_bytes: Some(1000),
        central_dir_offset: Some(900),
        central_dir_size: Some(100),
        ..archive::ZipArchiveRecord::default()
    };
    assert!(ddl::same_archive(Some(1000), Some(900), Some(100), &record));
    assert!(!ddl::same_archive(Some(1001), Some(900), Some(100), &record));
    assert!(!ddl::same_archive(Some(1000), Some(899), Some(100), &record));
    assert!(!ddl::same_archive(Some(1000), Some(900), Some(99), &record));
}

// ---------------------------------------------------------------------------
// Downloads
// ---------------------------------------------------------------------------

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "duvy-{tag}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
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

/// Serves bytes from memory; its first answer is one byte short so a retry is
/// observable.
#[derive(Clone)]
struct FakeSource {
    data: Vec<u8>,
    calls: Arc<AtomicU64>,
    short_once: bool,
}

impl downloads::ChunkSource for FakeSource {
    fn fetch(
        &self,
        start: u64,
        end: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>> {
        let data = self.data.clone();
        let calls = Arc::clone(&self.calls);
        let short_once = self.short_once;
        Box::pin(async move {
            let attempt = calls.fetch_add(1, Ordering::SeqCst);
            let slice = &data[start as usize..=end as usize];
            if short_once && attempt == 0 {
                return Ok(slice[..slice.len().saturating_sub(1)].to_vec());
            }
            Ok(slice.to_vec())
        })
    }
}

fn fake(data: &[u8], short_once: bool) -> FakeSource {
    FakeSource {
        data: data.to_vec(),
        calls: Arc::new(AtomicU64::new(0)),
        short_once,
    }
}

#[test]
fn chunk_math_covers_every_byte() {
    assert!(downloads::chunk_ranges(0, 8).is_empty());
    assert!(downloads::chunk_ranges(10, 0).is_empty());
    assert_eq!(
        downloads::chunk_ranges(10, 4),
        vec![(0, 3), (4, 7), (8, 9)]
    );
    let ranges = downloads::chunk_ranges(8 * 3 + 1, 8);
    assert_eq!(ranges.len(), 4);
    assert_eq!(ranges.last(), Some(&(24, 24)));
}

#[tokio::test]
async fn a_short_chunk_is_retried() {
    let source = fake(b"0123456789", true);
    let bytes = downloads::fetch_chunk(&source, 0, 5, downloads::RETRIES)
        .await
        .unwrap();
    assert_eq!(bytes, b"012345");
    assert_eq!(source.calls.load(Ordering::SeqCst), 2);

    let source = fake(b"0123456789", true);
    assert!(downloads::fetch_chunk(&source, 0, 5, 0).await.is_err());
}

#[tokio::test]
async fn chunks_land_at_their_offsets_then_rename() {
    let dir = TempDir::new("download");
    let target = dir.path().join("movie.mkv");
    let part = downloads::part_path(&target, "job-1");
    let data: Vec<u8> = (0..40).collect();
    let source = fake(&data, false);
    let mut seen = Vec::new();
    downloads::download_chunks_sized(
        source,
        40,
        8,
        &part,
        Arc::new(AtomicBool::new(false)),
        |received, _total| {
            seen.push(received);
            Ok(())
        },
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), data);
    assert_eq!(seen.last().copied(), Some(40));

    downloads::finalize_part(&part, &target).unwrap();
    assert!(!part.exists());
    assert_eq!(std::fs::read(&target).unwrap(), data);
}

#[tokio::test]
async fn cancelling_stops_the_copy() {
    let dir = TempDir::new("cancel");
    let part = dir.path().join("movie.part");
    let source = fake(b"abcdef", false);
    let result = downloads::download_chunks_sized(
        source,
        6,
        2,
        &part,
        Arc::new(AtomicBool::new(true)),
        |_, _| Ok(()),
    )
    .await;
    assert!(result.is_err());
}

#[test]
fn jobs_survive_a_reopen_and_history_is_pruned() {
    let temp = TempDb::new();
    let now = 1_700_000_000_000i64;
    let job = |id: &str, status: &str, updated: i64| downloads::DownloadJob {
        id: id.into(),
        media_id: None,
        title: "A Film".into(),
        file_name: "A Film.mkv".into(),
        target_path: format!("C:/downloads/{id}.mkv"),
        status: status.into(),
        received_bytes: 0,
        total_bytes: 10,
        speed_bytes: 0,
        error: None,
        created_at: updated,
        updated_at: updated,
    };

    {
        let conn = temp.open();
        downloads::insert_job(&conn, &job("kept", "completed", now)).unwrap();
        downloads::insert_job(&conn, &job("old", "completed", now - 8 * 24 * 3600 * 1000))
            .unwrap();
        downloads::insert_job(&conn, &job("running", "downloading", now - 8 * 24 * 3600 * 1000))
            .unwrap();
    }

    let conn = temp.open();
    assert_eq!(downloads::list_jobs(&conn).unwrap().len(), 3);
    assert_eq!(downloads::prune_history(&conn, now).unwrap(), 1);
    let left: Vec<String> = downloads::list_jobs(&conn)
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert_eq!(left, vec!["kept".to_string(), "running".to_string()]);
}

#[test]
fn orphan_parts_are_cleaned_at_startup() {
    let dir = TempDir::new("orphans");
    std::fs::write(dir.path().join("a.part"), b"x").unwrap();
    std::fs::write(dir.path().join("b.download"), b"x").unwrap();
    std::fs::write(dir.path().join("c.mkv"), b"x").unwrap();
    assert_eq!(downloads::cleanup_orphans(dir.path()).unwrap(), 2);
    assert!(dir.path().join("c.mkv").exists());
}


// ---------------------------------------------------------------------------
// Library maintenance (tools)
// ---------------------------------------------------------------------------

fn insert_show(
    conn: &rusqlite::Connection,
    title: &str,
    year: Option<i64>,
    tmdb: Option<i64>,
) -> i64 {
    conn.query_row(
        "INSERT INTO cloud_media (media_type, title, year, tmdb_id, is_cloud, indexed_at)
         VALUES ('tvshow', ?1, ?2, ?3, 1, 1) RETURNING id",
        rusqlite::params![title, year, tmdb],
        |row| row.get(0),
    )
    .unwrap()
}

fn insert_episode(
    conn: &rusqlite::Connection,
    parent: Option<i64>,
    season: i64,
    episode: i64,
    indexed_at: i64,
    file_id: &str,
    tmdb: Option<i64>,
) -> i64 {
    conn.query_row(
        "INSERT INTO cloud_media (
           parent_id, media_type, title, season_number, episode_number,
           cloud_file_id, file_path, tmdb_id, is_cloud, indexed_at)
         VALUES (?1, 'tvepisode', ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8) RETURNING id",
        rusqlite::params![
            parent,
            format!("S{season:02}E{episode:02}"),
            season,
            episode,
            file_id,
            format!("gdrive:{file_id}"),
            tmdb,
            indexed_at
        ],
        |row| row.get(0),
    )
    .unwrap()
}

fn insert_movie(
    conn: &rusqlite::Connection,
    title: &str,
    year: Option<i64>,
    poster: Option<&str>,
    tmdb: Option<i64>,
) -> i64 {
    conn.query_row(
        "INSERT INTO cloud_media (media_type, title, year, poster_path, tmdb_id, is_cloud, indexed_at)
         VALUES ('movie', ?1, ?2, ?3, ?4, 1, 1) RETURNING id",
        rusqlite::params![title, year, poster, tmdb],
        |row| row.get(0),
    )
    .unwrap()
}

fn exists(conn: &rusqlite::Connection, id: i64) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM cloud_media WHERE id = ?1",
        [id],
        |row| row.get::<_, i64>(0),
    )
    .unwrap()
        == 1
}

fn parent_of(conn: &rusqlite::Connection, id: i64) -> Option<i64> {
    conn.query_row("SELECT parent_id FROM cloud_media WHERE id = ?1", [id], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn duplicates_group_shows_by_title_and_movies_by_title_and_year() {
    let temp = TempDb::new();
    let conn = temp.open();
    let show_a = insert_show(&conn, "The Office", Some(2005), Some(1));
    let show_b = insert_show(&conn, "The.Office", Some(2005), None);
    insert_episode(&conn, Some(show_a), 1, 1, 10, "ep-a", None);
    insert_episode(&conn, Some(show_b), 1, 1, 20, "ep-b", None);

    let movie_a = insert_movie(&conn, "Inception", Some(2010), None, None);
    let movie_b = insert_movie(&conn, "inception", Some(2010), None, None);
    // Same name, different year: not a duplicate.
    insert_movie(&conn, "Inception", Some(2011), None, None);

    let groups = tools::duplicates_in(&conn).unwrap();
    assert_eq!(groups.len(), 2, "one show group and one movie group");

    let show_group = groups.iter().find(|group| group.media_type == "tvshow").unwrap();
    assert_eq!(show_group.items.len(), 2);
    assert_eq!(
        show_group.items.iter().find(|item| item.id == show_a).unwrap().child_count,
        1
    );

    let movie_group = groups.iter().find(|group| group.media_type == "movie").unwrap();
    assert_eq!(movie_group.year, Some(2010));
    let ids: Vec<i64> = movie_group.items.iter().map(|item| item.id).collect();
    assert!(ids.contains(&movie_a) && ids.contains(&movie_b));
}

#[test]
fn merging_shows_moves_children_dedupes_by_episode_and_drops_the_empty_show() {
    let temp = TempDb::new();
    let conn = temp.open();
    let keep = insert_show(&conn, "Breaking Bad", Some(2008), Some(1396));
    let remove = insert_show(&conn, "Breaking.Bad", Some(2008), Some(1396));
    let kept_old = insert_episode(&conn, Some(keep), 1, 1, 100, "keep-e1", None);
    let removed_new = insert_episode(&conn, Some(remove), 1, 1, 200, "remove-e1", None);
    let removed_extra = insert_episode(&conn, Some(remove), 1, 2, 200, "remove-e2", None);

    let report = tools::merge_duplicates_in(&conn, keep, &[remove]).unwrap();
    assert_eq!(report.merged_shows, 1);
    assert_eq!(report.moved_episodes, 2);
    assert_eq!(report.removed_rows, 2, "the older duplicate child and the show");

    assert!(!exists(&conn, kept_old), "the older indexed child is deleted");
    assert!(exists(&conn, removed_new), "the newest child survives");
    assert!(exists(&conn, removed_extra));
    assert!(!exists(&conn, remove), "the now-empty show is gone");
    assert_eq!(parent_of(&conn, removed_new), Some(keep));
    assert_eq!(parent_of(&conn, removed_extra), Some(keep));
    let children: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cloud_media WHERE parent_id = ?1",
            [keep],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(children, 2);

    // A second run finds nothing to merge and changes nothing.
    let again = tools::merge_duplicates_in(&conn, keep, &[remove]).unwrap();
    assert_eq!(again, tools::CloudMergeReport::default());
    assert_eq!(count(&conn, "cloud_media"), 3);
}

#[test]
fn sync_validation_counts_every_broken_shape() {
    let temp = TempDb::new();
    let conn = temp.open();
    // Craft the dangling parent a real database would never accept.
    conn.execute("PRAGMA foreign_keys = OFF", []).unwrap();
    let good_show = insert_show(&conn, "Good Show", Some(2001), Some(10));
    insert_episode(&conn, Some(good_show), 1, 1, 10, "good-ep", Some(10));
    insert_episode(&conn, Some(9999), 1, 1, 10, "orphan", None);
    insert_episode(&conn, None, 1, 1, 10, "lonely", None);
    insert_show(&conn, "Empty Show", None, None);
    conn.execute(
        "INSERT INTO cloud_media (media_type, title, is_cloud, indexed_at)
         VALUES ('movie', '', 1, 1)",
        [],
    )
    .unwrap();

    let report = tools::validate_in(&conn).unwrap();
    assert_eq!(report.total_rows, 6);
    assert_eq!(report.orphaned_children, 1);
    assert_eq!(report.missing_parents, 1);
    assert_eq!(report.empty_shows, 1);
    assert!(report.missing_metadata >= 1);
    assert_eq!(report.missing_drive_files, -1, "unchecked without Drive");
}

#[test]
fn sync_fix_repairs_the_tree_and_never_deletes_file_backed_rows() {
    let temp = TempDb::new();
    let conn = temp.open();
    // Craft the dangling parent a real database would never accept.
    conn.execute("PRAGMA foreign_keys = OFF", []).unwrap();
    let show = insert_show(&conn, "Matched Show", Some(2020), Some(77));
    // An orphan whose TMDB id points at the show: reparented, not deleted.
    let orphan = insert_episode(&conn, Some(9999), 2, 1, 10, "orphan-file", Some(77));
    // A parentless episode that also matches: reparented.
    let lonely = insert_episode(&conn, None, 3, 1, 10, "lonely-file", Some(77));
    // A ghost child with no file reference at all: deleted.
    conn.execute(
        "INSERT INTO cloud_media (parent_id, media_type, title, is_cloud, indexed_at)
         VALUES (9999, 'tvepisode', 'ghost', 1, 1)",
        [],
    )
    .unwrap();
    // An empty show shell: deleted.
    let empty = insert_show(&conn, "Empty", None, None);

    let report = tools::fix_in(&conn).unwrap();
    assert_eq!(report.orphaned_children, 0);
    assert_eq!(report.missing_parents, 0);
    assert_eq!(report.empty_shows, 0);
    assert_eq!(report.missing_metadata, 0);

    assert!(exists(&conn, orphan) && exists(&conn, lonely));
    assert_eq!(parent_of(&conn, orphan), Some(show));
    assert_eq!(parent_of(&conn, lonely), Some(show));
    assert!(!exists(&conn, empty));
    assert_eq!(count(&conn, "cloud_media"), 3, "show plus two episodes");
}

#[test]
fn metadata_enrichment_is_bounded_and_never_deletes() {
    let temp = TempDb::new();
    let conn = temp.open();
    for index in 0..5 {
        insert_movie(&conn, &format!("Film {index}"), None, None, None);
    }
    let before = count(&conn, "cloud_media");

    let rows = tools::missing_metadata_rows(&conn, 2).unwrap();
    assert_eq!(rows.len(), 2, "bounded by the limit");

    // A miss writes nothing and deletes nothing.
    let miss = enrich::MediaMetadata::default();
    assert!(!tools::apply_enrichment(&conn, rows[0].id, &miss).unwrap());
    assert_eq!(count(&conn, "cloud_media"), before);

    // A hit fills fields in place.
    let hit = enrich::MediaMetadata {
        title: "Film 0".into(),
        tmdb_id: Some(42),
        poster: Some("https://img/p.jpg".into()),
        ..enrich::MediaMetadata::default()
    };
    assert!(tools::apply_enrichment(&conn, rows[0].id, &hit).unwrap());
    assert_eq!(count(&conn, "cloud_media"), before, "enrichment never deletes");
    let info = library::media_info(&conn, rows[0].id).unwrap();
    assert_eq!(info.tmdb_id, Some(42));
    assert_eq!(info.poster_path.as_deref(), Some("https://img/p.jpg"));
}

#[test]
fn path_repair_fixes_only_mismatched_direct_drive_rows() {
    let temp = TempDb::new();
    let conn = temp.open();
    conn.execute(
        "INSERT INTO cloud_media (media_type, title, file_path, cloud_file_id, is_cloud, indexed_at)
         VALUES ('movie', 'Direct', 'gdrive:wrong', 'right', 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cloud_media (media_type, title, file_path, cloud_file_id, zip_entry_path, is_cloud, indexed_at)
         VALUES ('tvepisode', 'Archive', 'zip://archive/entry', 'archive', 'entry', 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cloud_media (media_type, title, file_path, cloud_file_id, is_cloud, indexed_at)
         VALUES ('movie', 'Ddl', 'ddl://src/x', 'src', 1, 1)",
        [],
    )
    .unwrap();

    assert_eq!(tools::repair_paths_in(&conn).unwrap(), 1);
    let direct: String = conn
        .query_row("SELECT file_path FROM cloud_media WHERE title = 'Direct'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(direct, "gdrive:right");
    let archive: String = conn
        .query_row("SELECT file_path FROM cloud_media WHERE title = 'Archive'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(archive, "zip://archive/entry");
    // Idempotent: nothing left to repair.
    assert_eq!(tools::repair_paths_in(&conn).unwrap(), 0);
}