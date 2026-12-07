//! Cloud playback: the `duvy-cloud://<media-id>` handle, the stream resolver
//! and the Cloud-owned progress sink.
//!
//! Cloud sessions write only `cloud_media`'s resume/watch fields. Duvy's
//! `progress` and `watched` tables are never touched from here.

use super::{drive, library, proxy};
use crate::AppState;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

pub(crate) const HANDLE: &str = "duvy-cloud://";

/// What the Cloud UI needs to start playback: the resolved source, where to
/// resume, and the title to show.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudStream {
    pub url: String,
    pub start_at: f64,
    pub title: String,
}

// ---------------------------------------------------------------------------
// Handles
// ---------------------------------------------------------------------------

pub(crate) fn is_cloud_handle(value: &str) -> bool {
    value
        .trim()
        .get(..HANDLE.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(HANDLE))
}

/// `duvy-cloud://12` -> `12`. Anything else, including zero and negatives, is
/// refused.
pub(crate) fn parse_handle(value: &str) -> Result<i64, String> {
    let value = value.trim();
    let rest = value
        .get(HANDLE.len()..)
        .filter(|_| is_cloud_handle(value))
        .ok_or_else(|| "That is not a Cloud media handle.".to_string())?;
    let id: i64 = rest
        .parse()
        .map_err(|_| "That is not a Cloud media handle.".to_string())?;
    if id <= 0 {
        return Err("That is not a Cloud media handle.".into());
    }
    Ok(id)
}

pub(crate) fn handle_id(value: &str) -> Option<i64> {
    is_cloud_handle(value)
        .then(|| parse_handle(value).ok())
        .flatten()
}

// ---------------------------------------------------------------------------
// Resolving a source
// ---------------------------------------------------------------------------

/// Drive rows store `gdrive:<id>` in `file_path`; only an imported file has a
/// real local path.
fn local_file_path(conn: &Connection, id: i64) -> Result<Option<String>, String> {
    let path: Option<String> = conn
        .query_row(
            "SELECT file_path FROM cloud_media WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .flatten();
    Ok(path.filter(|path| {
        let path = path.trim();
        !path.is_empty() && !path.starts_with("gdrive:")
    }))
}

fn stream_title(media: &library::CloudMedia) -> String {
    media
        .episode_title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| media.title.clone())
}

pub(crate) async fn stream(
    app: &AppHandle,
    state: &AppState,
    id: i64,
) -> Result<CloudStream, String> {
    let (media, local) = {
        let conn = state.db.conn();
        let media = library::media_info(&conn, id)?;
        let local = local_file_path(&conn, id)?;
        (media, local)
    };
    let url = if let Some(path) = local {
        path
    } else {
        let file_id = media
            .cloud_file_id
            .clone()
            .ok_or("That Cloud item has no Drive file.")?;
        // The proxy refreshes per request, but a disconnected account cannot
        // refresh at all: say so before the player starts.
        if drive::load_token(state)?.is_none() {
            return Err(drive::NOT_CONNECTED.into());
        }
        let size = media
            .file_size_bytes
            .and_then(|size| u64::try_from(size).ok());
        proxy::start(app, state, &file_id, size).await?
    };
    Ok(CloudStream {
        url,
        start_at: media.resume_position_seconds.max(0.0),
        title: stream_title(&media),
    })
}

pub(crate) async fn resolve_handle(
    app: &AppHandle,
    state: &AppState,
    handle: &str,
) -> Result<String, String> {
    let id = parse_handle(handle)?;
    stream(app, state, id).await.map(|stream| stream.url)
}

// ---------------------------------------------------------------------------
// Progress sink
// ---------------------------------------------------------------------------

/// Writes a Cloud session's progress to its `cloud_media` row, with
/// [`library::update_progress`]'s semantics: at 93% the resume point clears and
/// `last_watched` is stamped. Duvy's own progress rows are not involved.
pub(crate) fn save_progress(
    conn: &Connection,
    id: i64,
    position: f64,
    duration: f64,
) -> Result<(), String> {
    library::update_progress(conn, id, position, duration)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_stream_url(
    id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CloudStream, String> {
    stream(&app, &state, id).await
}

#[tauri::command]
pub async fn cloud_stop_stream(state: State<'_, AppState>) -> Result<(), String> {
    state.cloud.stream.stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
                path: std::env::temp_dir().join(format!(
                    "duvy-cloud-playback-test-{}-{id}.db",
                    std::process::id()
                )),
            }
        }

        fn open(&self) -> Connection {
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

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    }

    fn insert(conn: &Connection, file_id: &str, file_path: Option<&str>) -> i64 {
        library::upsert_media(
            conn,
            &library::MediaRow {
                media_type: "movie".into(),
                title: "A Film".into(),
                file_path: file_path.map(str::to_string),
                cloud_file_id: Some(file_id.into()),
                ..library::MediaRow::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn handles_parse_only_a_positive_media_id() {
        assert_eq!(parse_handle("duvy-cloud://12").unwrap(), 12);
        assert_eq!(parse_handle(" DUVY-CLOUD://7 ").unwrap(), 7);
        assert!(is_cloud_handle("duvy-cloud://12"));
        assert!(is_cloud_handle("Duvy-Cloud://12"));
        for junk in [
            "",
            "duvy-cloud://",
            "duvy-cloud://abc",
            "duvy-cloud://0",
            "duvy-cloud://-3",
            "duvy-cloud://12/extra",
            "duvy-cloud:// 12",
            "https://example.com/12",
            "duvy-srv://12",
        ] {
            assert!(handle_id(junk).is_none(), "{junk}");
            if is_cloud_handle(junk) {
                assert!(parse_handle(junk).is_err(), "{junk}");
            }
        }
    }

    #[test]
    fn cloud_progress_uses_the_93_percent_rule_and_leaves_duvy_rows_alone() {
        let temp = TempDb::new();
        let conn = temp.open();
        let id = insert(&conn, "file-1", None);

        save_progress(&conn, id, 500.0, 1000.0).unwrap();
        let info = library::media_info(&conn, id).unwrap();
        assert_eq!(
            info.resume_position_seconds, 500.0,
            "50% keeps the playhead"
        );
        assert_eq!(info.duration_seconds, Some(1000.0));
        assert!(info.last_watched.is_some());

        save_progress(&conn, id, 930.0, 1000.0).unwrap();
        let info = library::media_info(&conn, id).unwrap();
        assert_eq!(
            info.resume_position_seconds, 0.0,
            "93% clears the resume point"
        );
        assert!(info.last_watched.is_some(), "and stamps the watch time");

        assert_eq!(
            count(&conn, "progress"),
            0,
            "Duvy's progress table stays empty"
        );
        assert_eq!(count(&conn, "watched"), 0, "and watched stays empty too");
    }

    #[test]
    fn progress_for_a_vanished_row_is_an_error() {
        let temp = TempDb::new();
        let conn = temp.open();
        assert!(save_progress(&conn, 999, 10.0, 100.0).is_err());
    }

    #[test]
    fn only_a_real_local_path_counts_as_imported() {
        let temp = TempDb::new();
        let conn = temp.open();
        let drive = insert(&conn, "file-1", Some("gdrive:file-1"));
        let local = insert(&conn, "file-2", Some(r"C:\Movies\a.mkv"));
        let empty = insert(&conn, "file-3", Some("   "));
        let none = insert(&conn, "file-4", None);

        assert_eq!(local_file_path(&conn, drive).unwrap(), None);
        assert_eq!(
            local_file_path(&conn, local).unwrap(),
            Some(r"C:\Movies\a.mkv".into())
        );
        assert_eq!(local_file_path(&conn, empty).unwrap(), None);
        assert_eq!(local_file_path(&conn, none).unwrap(), None);
        assert!(local_file_path(&conn, 999).unwrap().is_none());
    }

    #[test]
    fn the_stream_payload_is_camel_case() {
        let stream = CloudStream {
            url: "http://127.0.0.1:1234/t/stream".into(),
            start_at: 42.5,
            title: "Pilot".into(),
        };
        let json = serde_json::to_value(&stream).unwrap();
        assert_eq!(json["url"], "http://127.0.0.1:1234/t/stream");
        assert_eq!(json["startAt"], 42.5);
        assert_eq!(json["title"], "Pilot");
    }
}
