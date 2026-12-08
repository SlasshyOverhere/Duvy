//! Library maintenance: duplicate detection and merging, sync validation and
//! repair, metadata re-enrichment and file-path repair. All of it works on the
//! `cloud_media` tree only and never touches Duvy's own tables.

use super::{drive, enrich, parse, settings};
use crate::AppState;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use tauri::State;

/// Rows processed per enrichment run: bounded so a big broken library cannot
/// turn one command into hundreds of network calls.
const ENRICH_BATCH: i64 = 25;
/// Drive ids checked for existence per validation: one metadata call each.
const DRIVE_SAMPLE: i64 = 50;

// ---------------------------------------------------------------------------
// IPC types
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudDuplicateItem {
    pub id: i64,
    pub media_type: String,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub episode_title: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub cloud_file_id: Option<String>,
    pub parent_zip_id: Option<String>,
    pub indexed_at: i64,
    pub child_count: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudDuplicateGroup {
    pub key: String,
    pub title: String,
    pub year: Option<i64>,
    pub media_type: String,
    pub items: Vec<CloudDuplicateItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudMergeReport {
    pub merged_shows: i64,
    pub moved_episodes: i64,
    pub removed_rows: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncReport {
    pub total_rows: i64,
    pub orphaned_children: i64,
    pub missing_parents: i64,
    pub empty_shows: i64,
    pub missing_metadata: i64,
    /// `-1` when Drive is disconnected or the sample could not be verified, so
    /// an unchecked run is never mistaken for "everything is missing".
    pub missing_drive_files: i64,
}

// ---------------------------------------------------------------------------
// Duplicates
// ---------------------------------------------------------------------------

struct MediaSummary {
    id: i64,
    media_type: String,
    title: String,
    year: Option<i64>,
    season_number: Option<i64>,
    episode_number: Option<i64>,
    episode_title: Option<String>,
    file_size_bytes: Option<i64>,
    cloud_file_id: Option<String>,
    parent_zip_id: Option<String>,
    indexed_at: i64,
}

fn summary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MediaSummary> {
    Ok(MediaSummary {
        id: row.get(0)?,
        media_type: row.get(1)?,
        title: row.get(2)?,
        year: row.get(3)?,
        season_number: row.get(4)?,
        episode_number: row.get(5)?,
        episode_title: row.get(6)?,
        file_size_bytes: row.get(7)?,
        cloud_file_id: row.get(8)?,
        parent_zip_id: row.get(9)?,
        indexed_at: row.get(10)?,
    })
}

fn child_counts(conn: &Connection) -> Result<HashMap<i64, i64>, String> {
    let mut stmt = conn
        .prepare("SELECT parent_id, COUNT(*) FROM cloud_media WHERE parent_id IS NOT NULL GROUP BY parent_id")
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
        .map_err(|error| error.to_string())?;
    let mut counts = HashMap::new();
    for row in rows {
        let (parent, count) = row.map_err(|error| error.to_string())?;
        counts.insert(parent, count);
    }
    Ok(counts)
}

fn duplicate_item(row: &MediaSummary, children: &HashMap<i64, i64>) -> CloudDuplicateItem {
    CloudDuplicateItem {
        id: row.id,
        media_type: row.media_type.clone(),
        season_number: row.season_number,
        episode_number: row.episode_number,
        episode_title: row.episode_title.clone(),
        file_size_bytes: row.file_size_bytes,
        cloud_file_id: row.cloud_file_id.clone(),
        parent_zip_id: row.parent_zip_id.clone(),
        indexed_at: row.indexed_at,
        child_count: children.get(&row.id).copied().unwrap_or(0),
    }
}

/// One group per duplicated show title, and per duplicated movie title+year.
pub(crate) fn duplicates_in(conn: &Connection) -> Result<Vec<CloudDuplicateGroup>, String> {
    let rows: Vec<MediaSummary> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, media_type, title, year, season_number, episode_number,
                        episode_title, file_size_bytes, cloud_file_id, parent_zip_id, indexed_at
                 FROM cloud_media
                 WHERE media_type IN ('tvshow', 'movie')
                 ORDER BY id",
            )
            .map_err(|error| error.to_string())?;
        stmt.query_map([], summary_from_row)
            .map_err(|error| error.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| error.to_string())?
    };
    let children = child_counts(conn)?;

    let mut groups: HashMap<String, CloudDuplicateGroup> = HashMap::new();
    for row in &rows {
        let normalized = parse::normalize_title(&row.title);
        if normalized.is_empty() {
            continue;
        }
        let (key, year) = if row.media_type == "tvshow" {
            (format!("show:{normalized}"), row.year)
        } else {
            let year = row.year;
            (
                format!(
                    "movie:{normalized}:{}",
                    year.map(|value| value.to_string()).unwrap_or_default()
                ),
                year,
            )
        };
        let group = groups.entry(key.clone()).or_insert_with(|| CloudDuplicateGroup {
            key,
            title: row.title.clone(),
            year,
            media_type: row.media_type.clone(),
            items: Vec::new(),
        });
        group.items.push(duplicate_item(row, &children));
    }

    let mut groups: Vec<CloudDuplicateGroup> = groups
        .into_values()
        .filter(|group| group.items.len() > 1)
        .collect();
    for group in &mut groups {
        group.items.sort_by_key(|item| item.id);
    }
    groups.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(groups)
}

/// Moves every removed show's children under `keep_id`, deduping by
/// season/episode and keeping the newest indexed row. Runs in one transaction.
pub(crate) fn merge_duplicates_in(
    conn: &Connection,
    keep_id: i64,
    remove_ids: &[i64],
) -> Result<CloudMergeReport, String> {
    let tx = conn.unchecked_transaction().map_err(|error| error.to_string())?;
    let keep_exists: Option<i64> = tx
        .query_row("SELECT id FROM cloud_media WHERE id = ?1", [keep_id], |row| row.get(0))
        .optional()
        .map_err(|error| error.to_string())?;
    if keep_exists.is_none() {
        return Err(format!("Cloud item {keep_id} does not exist."));
    }

    let mut report = CloudMergeReport::default();
    let mut seen = HashSet::new();
    for &remove_id in remove_ids {
        if remove_id == keep_id || !seen.insert(remove_id) {
            continue;
        }
        let remove_exists: Option<i64> = tx
            .query_row("SELECT id FROM cloud_media WHERE id = ?1", [remove_id], |row| row.get(0))
            .optional()
            .map_err(|error| error.to_string())?;
        if remove_exists.is_none() {
            continue; // already merged: the run stays idempotent
        }

        let children: Vec<(i64, Option<i64>, Option<i64>, i64)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT id, season_number, episode_number, indexed_at
                     FROM cloud_media WHERE parent_id = ?1 ORDER BY id",
                )
                .map_err(|error| error.to_string())?;
            stmt.query_map([remove_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .map_err(|error| error.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| error.to_string())?
        };

        for (child_id, season, episode, indexed_at) in children {
            if let (Some(season), Some(episode)) = (season, episode) {
                let existing: Option<(i64, i64)> = tx
                    .query_row(
                        "SELECT id, indexed_at FROM cloud_media
                         WHERE parent_id = ?1 AND season_number = ?2 AND episode_number = ?3
                         ORDER BY indexed_at DESC, id DESC LIMIT 1",
                        params![keep_id, season, episode],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(|error| error.to_string())?;
                if let Some((existing_id, existing_at)) = existing {
                    let child_is_newer =
                        indexed_at > existing_at || (indexed_at == existing_at && child_id > existing_id);
                    if child_is_newer {
                        tx.execute("DELETE FROM cloud_media WHERE id = ?1", [existing_id])
                            .map_err(|error| error.to_string())?;
                        tx.execute(
                            "UPDATE cloud_media SET parent_id = ?1 WHERE id = ?2",
                            params![keep_id, child_id],
                        )
                        .map_err(|error| error.to_string())?;
                        report.moved_episodes += 1;
                        report.removed_rows += 1;
                    } else {
                        tx.execute("DELETE FROM cloud_media WHERE id = ?1", [child_id])
                            .map_err(|error| error.to_string())?;
                        report.removed_rows += 1;
                    }
                    continue;
                }
            }
            tx.execute(
                "UPDATE cloud_media SET parent_id = ?1 WHERE id = ?2",
                params![keep_id, child_id],
            )
            .map_err(|error| error.to_string())?;
            report.moved_episodes += 1;
        }

        let remaining: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM cloud_media WHERE parent_id = ?1",
                [remove_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if remaining == 0 {
            tx.execute("DELETE FROM cloud_media WHERE id = ?1", [remove_id])
                .map_err(|error| error.to_string())?;
            report.merged_shows += 1;
            report.removed_rows += 1;
        }
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(report)
}

// ---------------------------------------------------------------------------
// Sync validation and repair
// ---------------------------------------------------------------------------

fn count(conn: &Connection, sql: &str) -> Result<i64, String> {
    conn.query_row(sql, [], |row| row.get(0))
        .map_err(|error| error.to_string())
}

/// The database-only half of validation; `missingDriveFiles` is `-1` because
/// checking Drive needs the async command.
pub(crate) fn validate_in(conn: &Connection) -> Result<CloudSyncReport, String> {
    Ok(CloudSyncReport {
        total_rows: count(conn, "SELECT COUNT(*) FROM cloud_media")?,
        orphaned_children: count(
            conn,
            "SELECT COUNT(*) FROM cloud_media c
             WHERE c.parent_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM cloud_media p WHERE p.id = c.parent_id)",
        )?,
        missing_parents: count(
            conn,
            "SELECT COUNT(*) FROM cloud_media WHERE media_type = 'tvepisode' AND parent_id IS NULL",
        )?,
        empty_shows: count(
            conn,
            "SELECT COUNT(*) FROM cloud_media s
             WHERE s.media_type = 'tvshow'
               AND NOT EXISTS (SELECT 1 FROM cloud_media c WHERE c.parent_id = s.id)",
        )?,
        missing_metadata: count(
            conn,
            "SELECT COUNT(*) FROM cloud_media
             WHERE title IS NULL OR trim(title) = ''
                OR (poster_path IS NULL AND tmdb_id IS NULL)",
        )?,
        missing_drive_files: -1,
    })
}

/// Repairs the tree, then re-validates. File-backed rows are never deleted:
/// dangling children are reparented or cleared, only parentless ghost rows and
/// empty show shells go.
pub(crate) fn fix_in(conn: &Connection) -> Result<CloudSyncReport, String> {
    let tx = conn.unchecked_transaction().map_err(|error| error.to_string())?;

    // Ghost children: the parent is gone and the row references no file at all.
    tx.execute(
        "DELETE FROM cloud_media
         WHERE parent_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM cloud_media p WHERE p.id = cloud_media.parent_id)
           AND cloud_file_id IS NULL AND file_path IS NULL AND parent_zip_id IS NULL",
        [],
    )
    .map_err(|error| error.to_string())?;

    // Orphans and parentless episodes are repointed when a show shares their
    // TMDB id.
    tx.execute(
        "UPDATE cloud_media AS c SET parent_id = (
            SELECT s.id FROM cloud_media s
            WHERE s.media_type = 'tvshow' AND s.id != c.id
              AND s.tmdb_id IS NOT NULL AND s.tmdb_id = c.tmdb_id
            ORDER BY s.id LIMIT 1)
         WHERE (c.parent_id IS NULL
                OR NOT EXISTS (SELECT 1 FROM cloud_media p WHERE p.id = c.parent_id))
           AND c.media_type = 'tvepisode'
           AND c.tmdb_id IS NOT NULL",
        [],
    )
    .map_err(|error| error.to_string())?;

    // Whatever is still dangling loses its pointer but keeps its row and file.
    tx.execute(
        "UPDATE cloud_media SET parent_id = NULL
         WHERE parent_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM cloud_media p WHERE p.id = cloud_media.parent_id)",
        [],
    )
    .map_err(|error| error.to_string())?;

    // Show shells with no children left are not files.
    tx.execute(
        "DELETE FROM cloud_media
         WHERE media_type = 'tvshow'
           AND NOT EXISTS (SELECT 1 FROM cloud_media c WHERE c.parent_id = cloud_media.id)",
        [],
    )
    .map_err(|error| error.to_string())?;

    tx.commit().map_err(|error| error.to_string())?;
    validate_in(conn)
}

// ---------------------------------------------------------------------------
// Metadata re-enrichment
// ---------------------------------------------------------------------------

/// One row that is short on metadata, with what a match needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MissingRow {
    pub id: i64,
    pub media_type: String,
    pub title: String,
    pub year: Option<i64>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub parent_id: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
}

fn missing_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MissingRow> {
    Ok(MissingRow {
        id: row.get(0)?,
        media_type: row.get(1)?,
        title: row.get(2)?,
        year: row.get(3)?,
        season_number: row.get(4)?,
        episode_number: row.get(5)?,
        parent_id: row.get(6)?,
        tmdb_id: row.get(7)?,
        imdb_id: row.get(8)?,
    })
}

pub(crate) fn missing_metadata_rows(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<MissingRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, media_type, title, year, season_number, episode_number,
                    parent_id, tmdb_id, imdb_id
             FROM cloud_media
             WHERE title IS NULL OR trim(title) = ''
                OR (poster_path IS NULL AND tmdb_id IS NULL)
             ORDER BY id LIMIT ?1",
        )
        .map_err(|error| error.to_string())?;
    stmt.query_map([limit], missing_from_row)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())
}

/// Fills only missing fields; it never deletes and never overwrites a value.
/// Returns true when the row changed.
pub(crate) fn apply_enrichment(
    conn: &Connection,
    id: i64,
    metadata: &enrich::MediaMetadata,
) -> Result<bool, String> {
    let has_value = !metadata.title.trim().is_empty()
        || metadata.year.is_some()
        || metadata.overview.is_some()
        || metadata.poster.is_some()
        || metadata.tmdb_id.is_some()
        || metadata.imdb_id.is_some()
        || metadata.episode_title.is_some()
        || metadata.still.is_some();
    if !has_value {
        return Ok(false);
    }
    let changed = conn
        .execute(
            "UPDATE cloud_media SET
               title = CASE WHEN trim(COALESCE(title, '')) = '' THEN ?2 ELSE title END,
               year = COALESCE(year, ?3),
               overview = COALESCE(overview, ?4),
               poster_path = COALESCE(poster_path, ?5),
               tmdb_id = COALESCE(tmdb_id, ?6),
               imdb_id = COALESCE(imdb_id, ?7),
               episode_title = COALESCE(episode_title, ?8),
               still_path = COALESCE(still_path, ?9)
             WHERE id = ?1",
            params![
                id,
                metadata.title,
                metadata.year,
                metadata.overview,
                metadata.poster,
                metadata.tmdb_id,
                metadata.imdb_id,
                metadata.episode_title,
                metadata.still,
            ],
        )
        .map_err(|error| error.to_string())?;
    Ok(changed > 0)
}

fn show_metadata(conn: &Connection, parent_id: Option<i64>) -> Result<Option<enrich::MediaMetadata>, String> {
    let Some(parent_id) = parent_id else {
        return Ok(None);
    };
    conn.query_row(
        "SELECT title, year, tmdb_id, imdb_id FROM cloud_media WHERE id = ?1",
        [parent_id],
        |row| {
            Ok(enrich::MediaMetadata {
                title: row.get(0)?,
                year: row.get(1)?,
                tmdb_id: row.get(2)?,
                imdb_id: row.get(3)?,
                ..enrich::MediaMetadata::default()
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

/// Best-effort, bounded enrichment. A miss (no key, offline, no match) leaves
/// the row exactly as it was.
async fn enrich_missing(state: &AppState, limit: i64) -> Result<u32, String> {
    let rows = {
        let conn = state.db.conn();
        missing_metadata_rows(&conn, limit)?
    };
    if rows.is_empty() {
        return Ok(0);
    }
    let client = state.http.clone();
    let tmdb_key = settings::load(state)
        .map(|settings| settings.tmdb_api_key)
        .unwrap_or_default();

    let mut updates = Vec::new();
    for row in &rows {
        let metadata = match row.media_type.as_str() {
            "tvshow" => enrich::match_title(&client, &tmdb_key, &row.title, row.year, true).await,
            "movie" => enrich::match_title(&client, &tmdb_key, &row.title, row.year, false).await,
            "tvepisode" => {
                let show = {
                    let conn = state.db.conn();
                    show_metadata(&conn, row.parent_id)?
                };
                match (show, row.season_number, row.episode_number) {
                    (Some(show), Some(season), Some(episode)) => {
                        enrich::episode_metadata(&client, &show, season, episode).await
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(metadata) = metadata {
            updates.push((row.id, metadata));
        }
    }

    let conn = state.db.conn();
    let mut enriched = 0u32;
    for (id, metadata) in updates {
        if apply_enrichment(&conn, id, &metadata)? {
            enriched += 1;
        }
    }
    Ok(enriched)
}

// ---------------------------------------------------------------------------
// File-path repair
// ---------------------------------------------------------------------------

/// Direct Drive rows store `file_path = "gdrive:<drive file id>"` (archive rows
/// use `zip://<archive id>/<entry>` and DDL rows `ddl://<source>/<path>`), so a
/// mismatched prefix id is repairable from `cloud_file_id`.
pub(crate) fn repair_paths_in(conn: &Connection) -> Result<u32, String> {
    let changed = conn
        .execute(
            "UPDATE cloud_media SET file_path = 'gdrive:' || cloud_file_id
             WHERE cloud_file_id IS NOT NULL
               AND file_path LIKE 'gdrive:%'
               AND file_path != ('gdrive:' || cloud_file_id)",
            [],
        )
        .map_err(|error| error.to_string())?;
    Ok(changed as u32)
}

// ---------------------------------------------------------------------------
// Drive sample
// ---------------------------------------------------------------------------

/// Checks at most `DRIVE_SAMPLE` Drive ids. Returns `-1` when Drive is not
/// connected or a call fails for a reason other than "not found", so an outage
/// is never reported as missing files.
async fn missing_drive_sample(state: &AppState) -> Result<i64, String> {
    let connected = drive::load_token(state).ok().flatten().is_some();
    if !connected {
        return Ok(-1);
    }
    let ids: Vec<String> = {
        let conn = state.db.conn();
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT cloud_file_id FROM cloud_media
                 WHERE cloud_file_id IS NOT NULL
                   AND (file_path LIKE 'gdrive:%' OR file_path LIKE 'zip://%')
                 ORDER BY cloud_file_id LIMIT ?1",
            )
            .map_err(|error| error.to_string())?;
        stmt.query_map([DRIVE_SAMPLE], |row| row.get(0))
            .map_err(|error| error.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| error.to_string())?
    };

    let mut missing = 0i64;
    for id in ids {
        match drive::file_meta(state, &id).await {
            Ok(file) => {
                if file.trashed {
                    missing += 1;
                }
            }
            Err(error) if error.contains("404") => missing += 1,
            Err(_) => return Ok(-1),
        }
    }
    Ok(missing)
}

async fn validate_cloud(state: &AppState) -> Result<CloudSyncReport, String> {
    let mut report = {
        let conn = state.db.conn();
        validate_in(&conn)?
    };
    report.missing_drive_files = missing_drive_sample(state).await?;
    Ok(report)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cloud_duplicates(
    state: State<'_, AppState>,
) -> Result<Vec<CloudDuplicateGroup>, String> {
    let conn = state.db.conn();
    duplicates_in(&conn)
}

#[tauri::command]
pub async fn cloud_merge_duplicates(
    keep_id: i64,
    remove_ids: Vec<i64>,
    state: State<'_, AppState>,
) -> Result<CloudMergeReport, String> {
    let conn = state.db.conn();
    merge_duplicates_in(&conn, keep_id, &remove_ids)
}

#[tauri::command]
pub async fn cloud_sync_validate(state: State<'_, AppState>) -> Result<CloudSyncReport, String> {
    validate_cloud(&state).await
}

#[tauri::command]
pub async fn cloud_sync_fix(state: State<'_, AppState>) -> Result<CloudSyncReport, String> {
    {
        let conn = state.db.conn();
        fix_in(&conn)?;
    }
    let _ = enrich_missing(&state, ENRICH_BATCH).await?;
    validate_cloud(&state).await
}

#[tauri::command]
pub async fn cloud_cleanup_missing_metadata(state: State<'_, AppState>) -> Result<u32, String> {
    enrich_missing(&state, ENRICH_BATCH).await
}

#[tauri::command]
pub async fn cloud_repair_paths(state: State<'_, AppState>) -> Result<u32, String> {
    let conn = state.db.conn();
    repair_paths_in(&conn)
}
