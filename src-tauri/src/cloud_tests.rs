//! Cloud store tests: schema, upserts, the failure log, progress and the
//! library queries, against a real temp database like `db_tests`.

use crate::cloud::{archive, enrich, library, parse};
use crate::db;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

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
        assert_eq!(version, 4);
        for table in [
            "cloud_folders",
            "cloud_kv",
            "cloud_index_failures",
            "cloud_media",
            "cloud_episode_metadata",
            "cloud_zip_archives",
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
    assert_eq!(version, 4);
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
    assert_eq!(recent.len(), 2, "files, not the show row");
    assert!(recent.iter().any(|row| row.id == episode));

    let searched = library::search(&conn, "S01E02").unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, episode);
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

    // Re-indexing with no entries must not delete the show row.
    library::index_archive_entries(&conn, "archive-1", &[]).unwrap();
    assert_eq!(count(&conn, "cloud_media"), 1);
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
