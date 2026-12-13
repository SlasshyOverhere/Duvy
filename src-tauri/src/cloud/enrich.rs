//! Metadata matching for Cloud entries.
//!
//! Reuses Duvy's `tmdb` client (which already falls back to its shared proxy)
//! and `meta` (Cinemeta) instead of talking to either service directly. A miss
//! is never fatal: the caller keeps the parsed title.

use crate::addons::{MetaPreview, Video};
use crate::cloud::parse;
use crate::models::MetaDetails;
use std::collections::HashSet;

/// Everything one entry can contribute to a `cloud_media` row and the episode
/// metadata cache. Empty fields mean "the source did not know".
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MediaMetadata {
    pub title: String,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub poster: Option<String>,
    pub cast_names: Option<String>,
    pub director: Option<String>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub runtime_seconds: Option<f64>,
    pub episode_title: Option<String>,
    pub still: Option<String>,
    pub air_date: Option<String>,
    pub rating: Option<f64>,
}

/// One episode of a show, as Cinemeta lists it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EpisodeEntry {
    pub season: i64,
    pub episode: i64,
    pub metadata: MediaMetadata,
}

// ---------------------------------------------------------------------------
// JSON-shaped helpers (pure, so they are testable)
// ---------------------------------------------------------------------------

/// The first four-digit year inside free text like "2008" or "2008-01-20".
pub(crate) fn first_year(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        if bytes[index..index + 4].iter().all(u8::is_ascii_digit) {
            let value: i64 = text[index..index + 4].parse().ok()?;
            if (1900..=2099).contains(&value) {
                return Some(value);
            }
        }
        index += 1;
    }
    None
}

/// "101 min" from Duvy's detail payload becomes seconds.
pub(crate) fn runtime_seconds(text: &str) -> Option<f64> {
    let minutes: f64 = text
        .split_whitespace()
        .next()
        .and_then(|value| value.parse().ok())?;
    (minutes > 0.0).then_some(minutes * 60.0)
}

fn from_details(details: &MetaDetails) -> MediaMetadata {
    MediaMetadata {
        title: details.name.clone(),
        year: details.year.as_deref().and_then(first_year),
        overview: details.description.clone(),
        poster: details.poster.clone(),
        cast_names: (!details.cast.is_empty()).then(|| {
            details
                .cast
                .iter()
                .take(12)
                .map(|member| member.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        }),
        director: (!details.director.is_empty()).then(|| details.director.join(", ")),
        tmdb_id: details.tmdb_id,
        imdb_id: details
            .imdb_id
            .clone()
            .or_else(|| details.id.starts_with("tt").then(|| details.id.clone())),
        runtime_seconds: details.runtime.as_deref().and_then(runtime_seconds),
        ..MediaMetadata::default()
    }
}

fn from_preview(item: &MetaPreview) -> MediaMetadata {
    MediaMetadata {
        title: item.name.clone(),
        year: item.release_info.as_deref().and_then(first_year),
        overview: item.description.clone(),
        poster: item.poster.clone(),
        imdb_id: item.id.starts_with("tt").then(|| item.id.clone()),
        ..MediaMetadata::default()
    }
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

fn similarity(a: &str, b: &str) -> f64 {
    let a = parse::normalize_title(a);
    let b = parse::normalize_title(b);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let left: HashSet<&str> = a.split_whitespace().collect();
    let right: HashSet<&str> = b.split_whitespace().collect();
    let common = left.intersection(&right).count() as f64;
    let union = left.union(&right).count() as f64;
    let jaccard = if union > 0.0 { common / union } else { 0.0 };
    // A title that extends another at a token boundary ("Dune" vs
    // "Dune: Part Two") is still a better candidate than an unrelated one.
    // A bare character prefix ("Go" vs "Godzilla") is not.
    if b.starts_with(&format!("{a} ")) || a.starts_with(&format!("{b} ")) {
        jaccard.max(0.8)
    } else {
        jaccard
    }
}

/// Every candidate above the reasonable-match gate, best first, with a
/// year bonus. A candidate whose year is nowhere near the wanted one must
/// match the title exactly to be considered at all.
///
/// One exception: when the search returns exactly one year-compatible
/// candidate of the wanted type, it is accepted even if its wording scores
/// nothing against the query. A romanized anime title ("Takopii no
/// Genzai") shares no token with its English release title ("Takopi's
/// Original Sin"), yet TMDB and Cinemeta each return that one series for
/// the romanized query. Rejecting it left the Cloud row with no TMDB/IMDb
/// id, so the main source picker (which matches by id) never offered the
/// Drive copy.
fn ranked<'a>(
    items: &[&'a MetaPreview],
    title: &str,
    year: Option<i64>,
) -> Vec<&'a MetaPreview> {
    let mut scored: Vec<(f64, &MetaPreview)> = Vec::new();
    let mut eligible: Vec<&MetaPreview> = Vec::new();
    for item in items {
        if item.name.trim().is_empty() {
            continue;
        }
        let sim = similarity(title, &item.name);
        let item_year = item.release_info.as_deref().and_then(first_year);
        if let (Some(want), Some(got)) = (year, item_year)
            && (want - got).abs() > 1
            && sim < 1.0
        {
            continue;
        }
        eligible.push(item);
        let mut score = sim * 10.0;
        match (year, item_year) {
            (Some(want), Some(got)) if want == got => score += 3.0,
            (Some(want), Some(got)) if (want - got).abs() == 1 => score += 1.0,
            (Some(_), Some(_)) => score -= 2.0,
            _ => {}
        }
        if score >= 5.5 {
            scored.push((score, item));
        }
    }
    if scored.is_empty() && eligible.len() == 1 {
        return eligible;
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().map(|(_, item)| item).collect()
}


/// Best match for a parsed title. `series` picks the TV half. TMDB answers
/// first (Jellyfin's order): a Cinemeta hit for the other media type (the
/// 1990 movie "The Grifters" vs a series of the same name) must not shadow
/// an exact TMDB series match. Cinemeta is the fallback when TMDB has no
/// passable candidate.
pub(crate) async fn match_title(
    client: &reqwest::Client,
    key: &str,
    title: &str,
    year: Option<i64>,
    series: bool,
) -> Option<MediaMetadata> {
    let query = title.trim();
    if query.chars().count() < 2 {
        return None;
    }
    let tmdb_items = crate::tmdb::search_tmdb(client, key, query)
        .await
        .unwrap_or_default();
    // A TMDB preview alone must not block the Cinemeta fallback: only a
    // resolved detail record counts as a TMDB match.
    if let Some(metadata) =
        resolve_best(&tmdb_items, client, key, query, year, series, false).await
    {
        return Some(metadata);
    }
    let items = crate::tmdb::search(client, key, query).await.ok()?;
    resolve_best(&items, client, key, query, year, series, true).await
}

async fn resolve_best(
    items: &[MetaPreview],
    client: &reqwest::Client,
    key: &str,
    query: &str,
    year: Option<i64>,
    series: bool,
    allow_preview: bool,
) -> Option<MediaMetadata> {
    let candidates: Vec<&MetaPreview> = items
        .iter()
        .filter(|item| {
            if series {
                matches!(item.media_type.as_str(), "series" | "tv")
            } else {
                item.media_type == "movie"
            }
        })
        .collect();
    // Try candidates in rank order: a failed detail fetch moves to the next
    // candidate instead of settling for a preview (or nothing).
    let mut preview_fallback: Option<MediaMetadata> = None;
    for best in ranked(&candidates, query, year) {
        if preview_fallback.is_none() {
            preview_fallback = Some(from_preview(best));
        }
        if let Some(rest) = best.id.strip_prefix("tmdb:")
            && let Some((kind, id)) = rest.split_once(':')
            && let Ok(details) = crate::tmdb::details(client, key, kind, id).await
        {
            return Some(from_details(&details));
        }
        if best.id.starts_with("tt") {
            let kind = if series { "series" } else { "movie" };
            if let Some(details) = crate::meta::details(client, &best.id, kind).await {
                let mut metadata = from_details(&details);
                // Cinemeta has no TMDB id; the find endpoint is one keyed hop away.
                if metadata.tmdb_id.is_none()
                    && crate::tmdb::available(key)
                    && let Ok(Some((_, id))) =
                        crate::tmdb::find_by_imdb(client, key, &best.id).await
                {
                    metadata.tmdb_id = id.parse().ok();
                }
                return Some(metadata);
            }
        }
    }
    if allow_preview {
        preview_fallback
    } else {
        None
    }
}

pub(crate) fn episode_from_videos(
    videos: &[Video],
    season: i64,
    episode: i64,
) -> Option<MediaMetadata> {
    let video = videos.iter().find(|video| {
        video.season == Some(season) && video.episode.or(video.number) == Some(episode)
    })?;
    Some(MediaMetadata {
        episode_title: video.title.clone().filter(|title| !title.trim().is_empty()),
        still: video.thumbnail.clone(),
        overview: video.overview.clone(),
        air_date: video.released.clone(),
        rating: video.rating.as_deref().and_then(|rating| rating.parse().ok()),
        ..MediaMetadata::default()
    })
}

/// Every video row Cinemeta knows for a show, fetched once for a whole
/// season of episode lookups.
pub(crate) async fn show_videos(client: &reqwest::Client, imdb: &str) -> Option<Vec<Video>> {
    crate::meta::details(client, imdb, "series")
        .await
        .map(|details| details.videos)
}

/// Episode title, still, overview, air date and rating for one episode.
pub(crate) async fn episode_metadata(
    client: &reqwest::Client,
    show: &MediaMetadata,
    season: i64,
    episode: i64,
) -> Option<MediaMetadata> {
    let imdb = show.imdb_id.as_deref()?;
    let details = crate::meta::details(client, imdb, "series").await?;
    episode_from_videos(&details.videos, season, episode)
}

/// Every episode Cinemeta knows for a show, for `cloud_refresh_series`.
pub(crate) async fn show_episodes(
    client: &reqwest::Client,
    show: &MediaMetadata,
) -> Vec<EpisodeEntry> {
    let Some(imdb) = show.imdb_id.as_deref() else {
        return Vec::new();
    };
    let Some(details) = crate::meta::details(client, imdb, "series").await else {
        return Vec::new();
    };
    details
        .videos
        .iter()
        .filter_map(|video| {
            let season = video.season?;
            let episode = video.episode.or(video.number)?;
            Some(EpisodeEntry {
                season,
                episode,
                metadata: MediaMetadata {
                    episode_title: video.title.clone().filter(|title| !title.trim().is_empty()),
                    still: video.thumbnail.clone(),
                    overview: video.overview.clone(),
                    air_date: video.released.clone(),
                    rating: video.rating.as_deref().and_then(|rating| rating.parse().ok()),
                    ..MediaMetadata::default()
                },
            })
        })
        .collect()
}

/// A full TMDB record for an id, for Fix Match and series refresh.
pub(crate) async fn title_by_tmdb(
    client: &reqwest::Client,
    key: &str,
    tmdb_id: i64,
    series: bool,
) -> Option<MediaMetadata> {
    let kind = if series { "series" } else { "movie" };
    let details = crate::tmdb::details(client, key, kind, &tmdb_id.to_string())
        .await
        .ok()?;
    Some(from_details(&details))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(name: &str, year: Option<&str>, media_type: &str) -> MetaPreview {
        MetaPreview {
            id: format!("tt-{name}"),
            media_type: media_type.into(),
            name: name.into(),
            release_info: year.map(str::to_string),
            ..MetaPreview::default()
        }
    }

    #[test]
    fn titles_compare_through_normalization() {
        assert_eq!(similarity("The Matrix", "The Matrix"), 1.0);
        assert_eq!(similarity("Spider Man", "Spider-Man"), 1.0);
        assert!(similarity("Dune", "Dune: Part Two") >= 0.8);
        assert!(similarity("Breaking Bad", "Better Call Saul") < 0.5);
        assert_eq!(similarity("", "Anything"), 0.0);
    }

    #[test]
    fn the_best_candidate_wins_and_a_bad_one_is_refused() {
        let items = [
            preview("The Matrix Reloaded", Some("2003"), "movie"),
            preview("The Matrix", Some("1999"), "movie"),
        ];
        let refs: Vec<&MetaPreview> = items.iter().collect();
        let best = ranked(&refs, "The Matrix", Some(1999)).into_iter().next().unwrap();
        assert_eq!(best.name, "The Matrix");

        let unrelated = [preview("Cooking Show", Some("2020"), "movie")];
        let refs: Vec<&MetaPreview> = unrelated.iter().collect();
        assert!(ranked(&refs, "The Matrix", Some(1999)).is_empty());
    }

    #[test]
    fn a_lone_candidate_matches_despite_a_translated_title() {
        // TMDB/Cinemeta return only this series for the romanized query;
        // the titles share no token, so similarity alone scores it zero.
        let items = [preview("Takopi's Original Sin", Some("2025"), "series")];
        let refs: Vec<&MetaPreview> = items.iter().collect();
        let best = ranked(&refs, "Takopii no Genzai", Some(2025))
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(best.name, "Takopi's Original Sin");

        // The same wording against a far-off year is still refused.
        assert!(ranked(&refs, "Takopii no Genzai", Some(1999)).is_empty());

        // Two dissimilar candidates stay ambiguous: neither is trusted.
        let pair = [
            preview("Takopi's Original Sin", Some("2025"), "series"),
            preview("Cooking Show", Some("2025"), "series"),
        ];
        let refs: Vec<&MetaPreview> = pair.iter().collect();
        assert!(ranked(&refs, "Takopii no Genzai", Some(2025)).is_empty());
    }

    #[test]
    fn a_year_in_any_text_shape_is_read() {
        assert_eq!(first_year("2008"), Some(2008));
        assert_eq!(first_year("2008-01-20"), Some(2008));
        assert_eq!(first_year("Season 1080p"), None);
        assert_eq!(first_year(""), None);
        assert_eq!(first_year("release 1930"), Some(1930));
    }

    #[test]
    fn runtimes_convert_to_seconds() {
        assert_eq!(runtime_seconds("101 min"), Some(6060.0));
        assert_eq!(runtime_seconds("47 min"), Some(2820.0));
        assert_eq!(runtime_seconds(""), None);
        assert_eq!(runtime_seconds("0 min"), None);
    }

    #[test]
    fn episode_videos_are_matched_by_season_and_number() {
        let videos = vec![
            Video {
                season: Some(1),
                episode: Some(2),
                title: Some("The Detail".into()),
                thumbnail: Some("https://img/e2.jpg".into()),
                released: Some("2002-07-02".into()),
                rating: Some("8.0".into()),
                ..Video::default()
            },
            Video {
                season: Some(1),
                episode: Some(1),
                title: Some("Pilot".into()),
                ..Video::default()
            },
        ];
        let found = episode_from_videos(&videos, 1, 2).unwrap();
        assert_eq!(found.episode_title.as_deref(), Some("The Detail"));
        assert_eq!(found.still.as_deref(), Some("https://img/e2.jpg"));
        assert_eq!(found.air_date.as_deref(), Some("2002-07-02"));
        assert_eq!(found.rating, Some(8.0));
        assert!(episode_from_videos(&videos, 3, 1).is_none());
    }
}
