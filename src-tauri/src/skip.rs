//! Per-episode intro and outro markers.
//!
//! One JSON object under the `skip` key maps a session key (`id:season:episode`)
//! to its markers. Markers the viewer sets by hand win; when there are none,
//! `skip_lookup` asks IntroDB for the community timestamps, the same source
//! Nuvio uses.

use crate::AppState;
use crate::db;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;
use tauri::State;

const KEY: &str = "skip";
const INTRODB: &str = "https://api.introdb.app/segments";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SkipEntry {
    pub recap_start: Option<f64>,
    pub recap_end: Option<f64>,
    pub intro_start: Option<f64>,
    pub intro_end: Option<f64>,
    pub outro_start: Option<f64>,
    pub outro_end: Option<f64>,
    pub post_credits_start: Option<f64>,
    pub post_credits_end: Option<f64>,
}

impl SkipEntry {
    fn is_empty(&self) -> bool {
        self.recap_start.is_none()
            && self.recap_end.is_none()
            && self.intro_start.is_none()
            && self.intro_end.is_none()
            && self.outro_start.is_none()
            && self.outro_end.is_none()
            && self.post_credits_start.is_none()
            && self.post_credits_end.is_none()
    }
}

type Store = BTreeMap<String, SkipEntry>;

fn load(conn: &rusqlite::Connection) -> Result<Store, String> {
    let Some(value) = db::read_kv(conn, KEY).map_err(|error| error.to_string())? else {
        return Ok(Store::new());
    };
    serde_json::from_value(value)
        .map_err(|error| format!("the stored skip markers could not be read: {error}"))
}

fn save(conn: &rusqlite::Connection, store: &Store) -> Result<(), String> {
    let value = serde_json::to_value(store).map_err(|e| e.to_string())?;
    db::write_kv(conn, KEY, &value).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn skip_get(meta_id: String, state: State<'_, AppState>) -> Result<Option<SkipEntry>, String> {
    let conn = state.db.conn();
    Ok(load(&conn)?.get(&meta_id).cloned())
}

#[tauri::command]
pub fn skip_set(
    meta_id: String,
    entry: SkipEntry,
    state: State<'_, AppState>,
) -> Result<Option<SkipEntry>, String> {
    if meta_id.trim().is_empty() {
        return Err("missing meta id".into());
    }
    validate(&entry)?;
    let conn = state.db.conn();
    let mut store = load(&conn)?;

    if entry.is_empty() {
        store.remove(&meta_id);
        save(&conn, &store)?;
        return Ok(None);
    }

    store.insert(meta_id, entry.clone());
    save(&conn, &store)?;
    Ok(Some(entry))
}

/// Community markers from IntroDB for one episode, or none when it has no entry.
#[tauri::command]
pub async fn skip_lookup(
    imdb_id: String,
    season: Option<u32>,
    episode: Option<u32>,
    state: State<'_, AppState>,
) -> Result<Option<SkipEntry>, String> {
    if !imdb_id.starts_with("tt")
        || imdb_id[2..].is_empty()
        || !imdb_id[2..].bytes().all(|b| b.is_ascii_digit())
    {
        return Ok(None);
    }
    let mut url = format!("{INTRODB}?imdb_id={imdb_id}");
    match (season, episode) {
        (Some(season), Some(episode)) => {
            url.push_str(&format!("&season={season}&episode={episode}"))
        }
        (None, None) => url.push_str("&is_movie=true"),
        // Half an episode address is not a movie either.
        _ => return Ok(None),
    }
    let response = state
        .http
        .get(url)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .map_err(|e| format!("intro lookup failed: {e}"))?;
    // A missing entry is the normal case, not an error.
    if !response.status().is_success() {
        return Ok(None);
    }
    let value = response
        .json::<serde_json::Value>()
        .await
        .map_err(|e| format!("intro lookup was not JSON: {e}"))?;
    let entry = from_segments(&value);
    Ok((!entry.is_empty()).then_some(entry))
}

fn from_segments(value: &serde_json::Value) -> SkipEntry {
    let seg = |key: &str| -> Option<(f64, f64)> {
        let seg = value.get(key)?;
        let start = seg.get("start_sec")?.as_f64()?;
        let end = seg.get("end_sec")?.as_f64()?;
        // Community data is untrusted: backwards or non-finite windows would
        // seek the viewer to nowhere.
        (start.is_finite() && end.is_finite() && start >= 0.0 && end > start)
            .then_some((start, end))
    };
    let mut entry = SkipEntry::default();
    if let Some((start, end)) = seg("recap") {
        entry.recap_start = Some(start);
        entry.recap_end = Some(end);
    }
    if let Some((start, end)) = seg("intro") {
        entry.intro_start = Some(start);
        entry.intro_end = Some(end);
    }
    if let Some((start, end)) = seg("outro") {
        entry.outro_start = Some(start);
        entry.outro_end = Some(end);
    }
    // Only the post-credit start and end are needed; the skip lands on the
    // scene and then offers the credits that follow it.
    if let Some((start, end)) = seg("post_credits") {
        entry.post_credits_start = Some(start);
        entry.post_credits_end = Some(end);
    }
    entry
}

fn validate(entry: &SkipEntry) -> Result<(), String> {
    for value in [
        entry.recap_start,
        entry.recap_end,
        entry.intro_start,
        entry.intro_end,
        entry.outro_start,
        entry.outro_end,
        entry.post_credits_start,
        entry.post_credits_end,
    ]
    .into_iter()
    .flatten()
    {
        if !value.is_finite() || value < 0.0 {
            return Err("skip markers must be finite and non-negative".into());
        }
    }
    for (start, end) in [
        (entry.recap_start, entry.recap_end),
        (entry.intro_start, entry.intro_end),
        (entry.outro_start, entry.outro_end),
        (entry.post_credits_start, entry.post_credits_end),
    ] {
        if let (Some(start), Some(end)) = (start, end)
            && end <= start
        {
            return Err("a segment must end after it starts".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(intro: (f64, f64), outro: Option<f64>) -> SkipEntry {
        SkipEntry {
            intro_start: Some(intro.0),
            intro_end: Some(intro.1),
            outro_start: outro,
            ..SkipEntry::default()
        }
    }

    #[test]
    fn invalid_markers_are_rejected() {
        assert!(validate(&entry((10.0, 70.0), None)).is_ok());
        assert!(
            validate(&SkipEntry {
                intro_start: Some(-1.0),
                ..SkipEntry::default()
            })
            .is_err()
        );
        assert!(validate(&entry((f64::NAN, 70.0), None)).is_err());
        assert!(validate(&entry((70.0, 70.0), None)).is_err());
        assert!(
            validate(&SkipEntry {
                recap_start: Some(80.0),
                recap_end: Some(20.0),
                ..SkipEntry::default()
            })
            .is_err()
        );
    }

    #[test]
    fn segments_map_to_markers() {
        let value = serde_json::json!({
            "intro": { "start_sec": 2.5, "end_sec": 58 },
            "recap": { "start_sec": 0, "end_sec": 90 },
            "outro": { "start_sec": 2600, "end_sec": 2650 },
            "post_credits": { "start_sec": 2650, "end_sec": 2700 },
        });
        assert_eq!(
            from_segments(&value),
            SkipEntry {
                recap_start: Some(0.0),
                recap_end: Some(90.0),
                outro_end: Some(2650.0),
                post_credits_start: Some(2650.0),
                post_credits_end: Some(2700.0),
                ..entry((2.5, 58.0), Some(2600.0))
            }
        );
        assert!(from_segments(&serde_json::json!({ "intro": null })).is_empty());
        assert_eq!(
            from_segments(&serde_json::json!({
                "recap": { "start_sec": 1, "end_sec": 122 }
            })),
            SkipEntry {
                recap_start: Some(1.0),
                recap_end: Some(122.0),
                ..SkipEntry::default()
            }
        );
    }
}
