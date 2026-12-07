//! Discovery facade: home rows, catalogs, search, details, streams and
//! subtitles.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;
use tokio::task::JoinSet;

use crate::addons::{
    self, CatalogResponse, Manifest, Meta, MetaPreview, MetaResponse, StreamResponse,
    SubtitleResponse,
};
use crate::core::DuvyCore;
use crate::db::{self, StoredAddon};
use crate::events::CoreEvent;
use crate::job::Job;
use crate::models::{
    CastMember, HomeFeed, HomeRow, MetaDetails, ParentalWarning, PersonDetails, SubtitleTrack,
};
use crate::streams::{self as stream_utils, StreamOption};
use crate::{meta, tmdb};

const MAX_ITEMS_PER_ROW: usize = 20;

/// Cinemeta is the free IMDb-keyed catalog Stremio and Nuvio both ship. Home
/// rows are curated directly, so its addon catalogs are skipped there.
const CINEMETA_ID: &str = "com.linvo.cinemeta";

/// How many metadata addons a details page will wait on, and for how long.
const META_ADDONS_TRIED: usize = 3;
const META_ADDON_BUDGET: std::time::Duration = std::time::Duration::from_secs(4);
/// Cinemeta can take six seconds to say "never heard of it" (or 504).
const META_REQUEST_CAP: std::time::Duration = std::time::Duration::from_secs(3);

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn parse_manifest(addon: &StoredAddon) -> Manifest {
    // Deserialized straight from the stored value: cloning the whole manifest
    // per catalog row would copy the entire JSON tree on every home load.
    Manifest::deserialize(&addon.manifest).unwrap_or_default()
}

fn meta_details_from_meta(meta: Meta, source: &str) -> MetaDetails {
    let Meta {
        preview,
        year: year_value,
        cast,
        director,
        writer,
        country,
        videos,
        trailers,
        ..
    } = meta;
    let year = preview
        .release_info
        .as_ref()
        .filter(|s| s.chars().count() >= 4)
        .map(|s| s.chars().take(4).collect::<String>())
        .or_else(|| {
            year_value
                .as_ref()
                .and_then(|v| v.as_str().map(|s| s.to_string()))
                .or_else(|| {
                    year_value
                        .as_ref()
                        .and_then(|v| v.as_i64())
                        .map(|v| v.to_string())
                })
        });
    let trailer = trailers
        .iter()
        .find(|t| t.kind == "Trailer" || t.kind == "trailer")
        .or_else(|| trailers.first())
        .map(|t| format!("https://www.youtube.com/watch?v={}", t.source));
    let cast = cast
        .unwrap_or_default()
        .into_iter()
        .take(14)
        .map(|name| CastMember {
            name: meta::clean(&name),
            character: String::new(),
            photo: None,
            person_id: None,
        })
        .collect();
    let imdb_id = if preview.id.starts_with("tt") {
        Some(preview.id.clone())
    } else {
        None
    };

    let mut genres = preview.genres.unwrap_or_default();
    genres.retain(|g| !g.is_empty());

    MetaDetails {
        id: preview.id,
        media_type: preview.media_type,
        name: preview.name,
        poster: preview.poster,
        background: preview.background,
        logo: preview.logo,
        description: preview.description,
        release_info: preview.release_info,
        year,
        rating: preview.imdb_rating,
        genres,
        runtime: preview.runtime,
        status: None,
        videos,
        cast,
        director: director
            .unwrap_or_default()
            .iter()
            .map(|name| meta::clean(name))
            .collect(),
        writer: writer
            .unwrap_or_default()
            .iter()
            .map(|name| meta::clean(name))
            .collect(),
        composer: vec![],
        country: country.map(|name| meta::clean(&name)).into_iter().collect(),
        trailer,
        trailers: vec![],
        seasons: vec![],
        networks: vec![],
        companies: vec![],
        collection_name: None,
        collection_items: vec![],
        certification: None,
        origin_country: vec![],
        original_language: None,
        imdb_id,
        tmdb_id: None,
        source: source.to_string(),
    }
}

fn merge_details(base: &mut MetaDetails, rich: MetaDetails) {
    if base.poster.is_none() {
        base.poster = rich.poster;
    }
    if base.background.is_none() {
        base.background = rich.background;
    }
    if base.description.as_deref().unwrap_or("").is_empty() {
        base.description = rich.description;
    }
    if base.rating.is_none() {
        base.rating = rich.rating;
    }
    if base.runtime.is_none() {
        base.runtime = rich.runtime;
    }
    if base.genres.is_empty() {
        base.genres = rich.genres;
    }
    // TMDB's cast carries the person ids the addon rows lack, so it wins.
    if !rich.cast.is_empty() {
        base.cast = rich.cast;
    }
    if base.director.is_empty() {
        base.director = rich.director;
    }
    if base.writer.is_empty() {
        base.writer = rich.writer;
    }
    if base.composer.is_empty() {
        base.composer = rich.composer;
    }
    if base.country.is_empty() {
        base.country = rich.country;
    }
    if base.trailer.is_none() {
        base.trailer = rich.trailer;
    }
    if base.trailers.is_empty() {
        base.trailers = rich.trailers;
    }
    if base.seasons.is_empty() {
        base.seasons = rich.seasons;
    }
    if base.networks.is_empty() {
        base.networks = rich.networks;
    }
    if base.companies.is_empty() {
        base.companies = rich.companies;
    }
    if base.collection_items.is_empty() {
        base.collection_name = rich.collection_name;
        base.collection_items = rich.collection_items;
    }
    if base.certification.is_none() {
        base.certification = rich.certification;
    }
    if base.origin_country.is_empty() {
        base.origin_country = rich.origin_country;
    }
    if base.original_language.is_none() {
        base.original_language = rich.original_language;
    }
    if base.tmdb_id.is_none() {
        base.tmdb_id = rich.tmdb_id;
    }
    if base.imdb_id.is_none() {
        base.imdb_id = rich.imdb_id;
    }
    if base.year.is_none() {
        base.year = rich.year;
    }
}

/// A TMDB-only id and its IMDb twin are the same title, so one id owns the rows.
fn adopt_imdb_id(core: &DuvyCore, details: &MetaDetails) {
    let real = match details.imdb_id.as_deref().filter(|id| id.starts_with("tt")) {
        Some(imdb) => imdb,
        None if details.id.starts_with("tt") => details.id.as_str(),
        None => return,
    };
    let mut stale = vec![details.id.clone()];
    if details.id.starts_with("tt")
        && let Some(tmdb_id) = details.tmdb_id
    {
        // Older builds keyed a title by its TMDB id, in both spellings.
        for kind in ["series", "tv", "movie"] {
            stale.push(format!("tmdb:{kind}:{tmdb_id}"));
        }
    }
    let conn = core.db().conn();
    for old in &stale {
        if let Err(error) = db::adopt_meta(&conn, old, real) {
            crate::playback_log::mark(format!("could not fold {old} onto {real}: {error}"));
        }
    }
}

/// Metadata addons in list order, but bounded: nine of them in a row, each on
/// the shared client timeout, is how a details page ends up waiting seconds.
async fn addon_meta(
    http: &reqwest::Client,
    addons: &[StoredAddon],
    id: &str,
    media_type: &str,
) -> Option<Meta> {
    // Every eligible addon is asked at once; the lowest index wins, so the
    // addon order still decides the answer. The budget caps the whole walk.
    let mut set: JoinSet<(usize, Option<Meta>)> = JoinSet::new();
    for (index, addon) in addons
        .iter()
        .filter(|a| a.enabled)
        .filter(|a| parse_manifest(a).resource_for("meta", media_type, id))
        .take(META_ADDONS_TRIED)
        .enumerate()
    {
        let url = addons::meta_url(&addon.url, media_type, id);
        let http = http.clone();
        set.spawn(async move {
            let Ok(value) = addons::fetch_json_within(&http, &url, Some(META_REQUEST_CAP)).await
            else {
                return (index, None);
            };
            let Ok(response) = serde_json::from_value::<MetaResponse>(value) else {
                return (index, None);
            };
            match response.meta {
                // Cinemeta answers an unknown id with a nameless stub; taking it
                // would hide the fallbacks and render an empty title.
                Some(meta) if !meta.preview.name.trim().is_empty() => (index, Some(meta)),
                _ => (index, None),
            }
        });
    }

    let mut best: Option<(usize, Meta)> = None;
    let mut done: Vec<usize> = Vec::new();
    let drain = async {
        while let Some(joined) = set.join_next().await {
            if let Ok((index, meta)) = joined {
                done.push(index);
                if let Some(meta) = meta
                    && best.as_ref().is_none_or(|(first, _)| index < *first)
                {
                    best = Some((index, meta));
                }
            }
            // Every addon ranked ahead of the winner has answered, so a slow
            // one behind it cannot change the page.
            if let Some((first, _)) = &best
                && (0..*first).all(|index| done.contains(&index))
            {
                break;
            }
        }
    };
    // Whatever landed inside the budget still counts.
    let _ = tokio::time::timeout(META_ADDON_BUDGET, drain).await;
    best.map(|(_, meta)| meta)
}

/// One row of picks for this viewer, built from the genres of what they
/// recently finished and stripped of anything already watched or started.
/// No history means no row, and the screen says why.
async fn recommendation_rows(
    http: &reqwest::Client,
    recent: Vec<db::WatchedItem>,
    seen: Vec<String>,
) -> Vec<HomeRow> {
    let seen: HashSet<String> = seen.into_iter().collect();

    // Learn the genre of the last dozen finished titles at once: most of them
    // are "Action", so the next step needs choice, not just the last three.
    const CANDIDATES: usize = 12;
    let mut probes = JoinSet::new();
    for (slot, seed) in recent
        .into_iter()
        .filter(|seed| seed.meta_id.starts_with("tt") && !seed.name.trim().is_empty())
        .take(CANDIDATES)
        .enumerate()
    {
        let http = http.clone();
        probes.spawn(async move {
            let details = meta::details(&http, &seed.meta_id, &seed.media_type).await?;
            let genre = details.genres.first()?.clone();
            Some((slot, seed, details.media_type.clone(), genre))
        });
    }

    let mut found: Vec<Option<(db::WatchedItem, String, String)>> = vec![None; CANDIDATES];
    while let Some(joined) = probes.join_next().await {
        if let Ok(Some((slot, seed, media_type, genre))) = joined {
            found[slot] = Some((seed, media_type, genre));
        }
    }

    // Three genres, not three copies: five seeds that all sit in Action would
    // otherwise repeat the same catalog five times.
    let mut genres: HashSet<String> = HashSet::new();
    let seeds: Vec<(db::WatchedItem, String, String)> = found
        .into_iter()
        .flatten()
        .filter(|(_, media_type, genre)| genres.insert(format!("{media_type}|{genre}")))
        .take(3)
        .collect();

    // Each genre contributes a share, so one broad taste cannot crowd out the
    // rest of the row. Anything watched or started never makes the cut.
    const PER_GENRE: usize = 8;
    const TOTAL: usize = 24;

    let mut similar_set: JoinSet<(usize, Vec<MetaPreview>)> = JoinSet::new();
    for (slot, (seed, media_type, genre)) in seeds.iter().enumerate() {
        let http = http.clone();
        let media_type = media_type.clone();
        let genre = genre.clone();
        let exclude = seed.meta_id.clone();
        similar_set.spawn(async move {
            let items = tmdb::similar(&http, &media_type, &genre, &exclude).await;
            (slot, items)
        });
    }
    let mut similar_rows: Vec<Option<Vec<MetaPreview>>> = vec![None; seeds.len()];
    while let Some(joined) = similar_set.join_next().await {
        if let Ok((slot, items)) = joined {
            similar_rows[slot] = Some(items);
        }
    }

    let mut items = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    for rows in similar_rows.into_iter().flatten() {
        let mut taken = 0;
        for item in rows {
            if seen.contains(&item.id) || !used.insert(item.id.clone()) {
                continue;
            }
            items.push(item);
            taken += 1;
            if taken == PER_GENRE || items.len() == TOTAL {
                break;
            }
        }
        if items.len() == TOTAL {
            break;
        }
    }

    if items.is_empty() {
        return Vec::new();
    }

    vec![HomeRow {
        id: "reco:for-you".into(),
        title: "Recommended for you".into(),
        addon: Some("Cinemeta".into()),
        media_type: "movie".into(),
        catalog_id: "for-you".into(),
        items,
    }]
}

// ---------------------------------------------------------------------------
// The facade
// ---------------------------------------------------------------------------

impl DuvyCore {
    pub fn home_feed(&self) -> Job<HomeFeed> {
        let core = self.clone();
        self.spawn(async move { home_feed(&core).await })
    }

    pub fn catalog(
        &self,
        addon_url: String,
        media_type: String,
        catalog_id: String,
        query: Option<String>,
        skip: Option<u32>,
    ) -> Job<CatalogResponse> {
        let core = self.clone();
        self.spawn(
            async move { catalog(&core, addon_url, media_type, catalog_id, query, skip).await },
        )
    }

    pub fn search(&self, query: String) -> Job<Vec<MetaPreview>> {
        let core = self.clone();
        self.spawn(async move { search(&core, query).await })
    }

    pub fn meta_details(&self, id: String, media_type: String) -> Job<MetaDetails> {
        let core = self.clone();
        self.spawn(async move { meta_details(&core, id, media_type).await })
    }

    pub fn person_details(&self, id: i64) -> Job<PersonDetails> {
        let core = self.clone();
        self.spawn(async move { person_details(&core, id).await })
    }

    pub fn cast_photos(&self, names: Vec<String>, title: String) -> Job<HashMap<String, String>> {
        let core = self.clone();
        self.spawn(async move { cast_photos(&core, names, title).await })
    }

    pub fn recommendations(&self) -> Job<Vec<HomeRow>> {
        let core = self.clone();
        self.spawn(async move { recommendations(&core).await })
    }

    pub fn similar(
        &self,
        media_type: String,
        genre: String,
        exclude: String,
    ) -> Job<Vec<MetaPreview>> {
        let core = self.clone();
        self.spawn(
            async move { Ok(tmdb::similar(core.http(), &media_type, &genre, &exclude).await) },
        )
    }

    pub fn streams(
        &self,
        id: String,
        media_type: String,
        season: Option<i64>,
        episode: Option<i64>,
        imdb_id: Option<String>,
        addon: Option<String>,
    ) -> Job<Vec<StreamOption>> {
        let core = self.clone();
        self.spawn(
            async move { streams(&core, id, media_type, season, episode, imdb_id, addon).await },
        )
    }

    pub fn subtitles(
        &self,
        id: String,
        media_type: String,
        season: Option<i64>,
        episode: Option<i64>,
    ) -> Job<Vec<SubtitleTrack>> {
        let core = self.clone();
        self.spawn(async move { subtitles(&core, id, media_type, season, episode).await })
    }

    pub fn parental_guide(&self, imdb_id: String) -> Job<Vec<ParentalWarning>> {
        let core = self.clone();
        self.spawn(async move { Ok(crate::parental::guide(core.http(), &imdb_id).await) })
    }
}

// ---------------------------------------------------------------------------
// Bodies
// ---------------------------------------------------------------------------

async fn home_feed(core: &DuvyCore) -> Result<HomeFeed, String> {
    let settings = core.settings_cached();
    let (addons, progress) = {
        let conn = core.db().conn();
        (
            db::list_addons(&conn).map_err(|e| e.to_string())?,
            db::list_continue_watching(&conn).map_err(|e| e.to_string())?,
        )
    };

    let mut errors: Vec<String> = Vec::new();

    let key = settings.tmdb_api_key.trim().to_string();
    // Six catalogs walk three sources each; cap them so a dead network cannot
    // hold the home screen hostage. Addon catalogs are fetched alongside.
    let discover = tokio::spawn({
        let http = core.http().clone();
        async move {
            match tokio::time::timeout(
                std::time::Duration::from_secs(14),
                tmdb::home_rows(&http, &key),
            )
            .await
            {
                Ok(Ok(rows)) => (rows, None),
                Ok(Err(e)) => (Vec::new(), Some(format!("Discover: {e}"))),
                Err(_) => (Vec::new(), Some("Discover timed out".into())),
            }
        }
    });

    struct Task {
        order: usize,
        addon_name: String,
        media_type: String,
        catalog_id: String,
        url: String,
        title: String,
        row_id: String,
    }

    let mut tasks: Vec<Task> = Vec::new();
    let mut order = 0usize;
    let limit = settings.home_rows_limit.clamp(1, 24) as usize;
    for addon in addons.iter().filter(|a| a.enabled) {
        if tasks.len() >= limit {
            break;
        }
        // The curated rows above already cover Cinemeta's catalogs.
        if addon.addon_id == CINEMETA_ID {
            continue;
        }
        let manifest = parse_manifest(addon);
        let mut taken = 0;
        for catalog in &manifest.catalogs {
            if taken >= 4 || tasks.len() >= limit {
                break;
            }
            if catalog.media_type != "movie" && catalog.media_type != "series" {
                continue;
            }
            if catalog.extra.iter().any(|extra| extra.is_required) {
                continue;
            }
            order += 1;
            tasks.push(Task {
                order,
                addon_name: addon.name.clone(),
                media_type: catalog.media_type.clone(),
                catalog_id: catalog.id.clone(),
                url: addons::catalog_url(
                    &addon.url,
                    &catalog.media_type,
                    &catalog.id,
                    &BTreeMap::new(),
                ),
                title: if catalog.name.is_empty() {
                    addon.name.clone()
                } else {
                    catalog.name.clone()
                },
                row_id: format!("{}:{}:{}", addon.url, catalog.media_type, catalog.id),
            });
            taken += 1;
        }
    }

    let mut set: JoinSet<(usize, Task, Result<CatalogResponse, String>)> = JoinSet::new();
    for task in tasks {
        let http = core.addon_http().clone();
        set.spawn(async move {
            let result = addons::fetch_json(&http, &task.url)
                .await
                .and_then(|value| {
                    serde_json::from_value::<CatalogResponse>(value).map_err(|e| e.to_string())
                });
            (task.order, task, result)
        });
    }

    let mut addon_rows: Vec<(usize, HomeRow)> = Vec::new();
    // Whatever landed inside the budget still shows: one addon whose upstream
    // never answers must not hold the whole home screen.
    const ADDON_ROW_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);
    let drain = async {
        while let Some(joined) = set.join_next().await {
            let Ok((order, task, result)) = joined else {
                continue;
            };
            match result {
                Ok(response) => {
                    if response.metas.is_empty() {
                        continue;
                    }
                    addon_rows.push((
                        order,
                        HomeRow {
                            id: task.row_id,
                            title: task.title,
                            addon: Some(task.addon_name),
                            media_type: task.media_type,
                            catalog_id: task.catalog_id,
                            items: response.metas.into_iter().take(MAX_ITEMS_PER_ROW).collect(),
                        },
                    ));
                }
                Err(e) => errors.push(format!("{}: {e}", task.addon_name)),
            }
        }
    };
    let _ = tokio::time::timeout(ADDON_ROW_BUDGET, drain).await;
    addon_rows.sort_by_key(|(order, _)| *order);
    // Disambiguate repeated catalog names (for example two "Popular" rows).
    let mut title_counts: HashMap<String, usize> = HashMap::new();
    for (_, row) in &addon_rows {
        *title_counts.entry(row.title.clone()).or_default() += 1;
    }
    for (_, row) in addon_rows.iter_mut() {
        if title_counts.get(&row.title).copied().unwrap_or(0) > 1 {
            let suffix = if row.media_type == "series" {
                "Shows"
            } else {
                "Movies"
            };
            row.title = format!("{} · {suffix}", row.title);
        }
    }
    let (mut rows, discover_error) = discover.await.unwrap_or_default();
    rows.extend(addon_rows.into_iter().map(|(_, row)| row));

    rows.truncate(limit);
    errors.truncate(6);
    // A dead discovery source only matters when it left the page empty; with
    // addon catalogs on screen the banner is noise.
    if rows.is_empty()
        && let Some(message) = discover_error
    {
        errors.insert(0, message);
    }

    Ok(HomeFeed {
        continue_watching: progress,
        rows,
        addon_errors: errors,
    })
}

async fn catalog(
    core: &DuvyCore,
    addon_url: String,
    media_type: String,
    catalog_id: String,
    query: Option<String>,
    skip: Option<u32>,
) -> Result<CatalogResponse, String> {
    let mut extra = BTreeMap::new();
    if let Some(query) = query.filter(|q| !q.trim().is_empty()) {
        extra.insert("search".to_string(), query);
    }
    if let Some(skip) = skip.filter(|s| *s > 0) {
        extra.insert("skip".to_string(), skip.to_string());
    }
    let base = addons::normalize_addon_url(&addon_url);
    let url = addons::catalog_url(&base, &media_type, &catalog_id, &extra);
    let value = addons::fetch_json(core.addon_http(), &url).await?;
    serde_json::from_value(value).map_err(|e| format!("Unexpected catalog payload: {e}"))
}

async fn cast_photos(
    core: &DuvyCore,
    names: Vec<String>,
    title: String,
) -> Result<HashMap<String, String>, String> {
    let mut photos: HashMap<String, String> = HashMap::new();
    let mut pending: Vec<(String, String)> = Vec::new();
    {
        let conn = core.db().conn();
        for name in names.into_iter().take(16) {
            let key = format!("{title}|{name}");
            match db::people_photo(&conn, &key) {
                Ok(Some(photo)) => {
                    if !photo.is_empty() {
                        photos.insert(name, photo);
                    }
                }
                _ => pending.push((name, key)),
            }
        }
    }
    if pending.is_empty() {
        return Ok(photos);
    }

    // One tap each, in parallel, then remembered - including the misses, so a
    // title never pays for the same lookup twice.
    let mut set = JoinSet::new();
    for (name, key) in pending {
        let client = core.http().clone();
        let title = title.clone();
        set.spawn(async move {
            let photo = meta::headshot(&client, &name, &title).await;
            (name, key, photo)
        });
    }
    let mut writes: Vec<(String, String)> = Vec::new();
    while let Some(joined) = set.join_next().await {
        let Ok((name, key, photo)) = joined else {
            continue;
        };
        if let Some(photo) = photo.as_ref() {
            photos.insert(name, photo.clone());
        }
        writes.push((key, photo.unwrap_or_default()));
    }
    // One transaction for the batch instead of a lock and commit per headshot.
    let conn = core.db().conn();
    if let Ok(tx) = conn.unchecked_transaction() {
        for (key, photo) in &writes {
            let _ = db::set_people_photo(&tx, key, photo);
        }
        let _ = tx.commit();
    }
    Ok(photos)
}

async fn recommendations(core: &DuvyCore) -> Result<Vec<HomeRow>, String> {
    let (recent, seen) = {
        let conn = core.db().conn();
        let recent = db::list_watched_items(&conn).map_err(|e| e.to_string())?;
        let seen = db::touched_ids(&conn).map_err(|e| e.to_string())?;
        (recent, seen)
    };
    Ok(recommendation_rows(core.http(), recent, seen).await)
}

async fn search(core: &DuvyCore, query: String) -> Result<Vec<MetaPreview>, String> {
    let query = query.trim().to_string();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let settings = core.settings_cached();
    let addons = {
        let conn = core.db().conn();
        db::list_addons(&conn).map_err(|e| e.to_string())?
    };

    let mut set: JoinSet<(String, Result<CatalogResponse, String>)> = JoinSet::new();
    let key = settings.tmdb_api_key.trim().to_string();
    let tmdb_task = if !tmdb::available(&key) {
        None
    } else {
        let client = core.http().clone();
        let query = query.clone();
        Some(tokio::spawn(async move {
            tmdb::search(&client, &key, &query).await
        }))
    };

    for addon in addons.iter().filter(|a| a.enabled) {
        let manifest = parse_manifest(addon);
        for catalog in &manifest.catalogs {
            if catalog.media_type != "movie" && catalog.media_type != "series" {
                continue;
            }
            if !catalog.extra.iter().any(|e| e.name == "search") {
                continue;
            }
            let mut extra = BTreeMap::new();
            extra.insert("search".to_string(), query.clone());
            let url = addons::catalog_url(&addon.url, &catalog.media_type, &catalog.id, &extra);
            let name = addon.name.clone();
            let http = core.addon_http().clone();
            set.spawn(async move {
                let result = addons::fetch_json(&http, &url).await.and_then(|value| {
                    serde_json::from_value::<CatalogResponse>(value).map_err(|e| e.to_string())
                });
                (name, result)
            });
        }
    }

    // Cinemeta answers in ~150ms; a scraped addon catalog can take seconds.
    // Each addon paints as it lands, the way Stremio does.
    let bus = core.events();
    let streamed_query = query.clone();
    tokio::spawn(async move {
        let mut painted = false;
        while let Some(joined) = set.join_next().await {
            let items = match joined {
                Ok((_addon, Ok(response))) => response.metas,
                _ => Vec::new(),
            };
            painted = true;
            bus.emit(CoreEvent::SearchAddons {
                query: streamed_query.clone(),
                items,
                done: set.is_empty(),
            });
        }
        // No addon had a search catalog: still close the wait in the UI.
        if !painted {
            bus.emit(CoreEvent::SearchAddons {
                query: streamed_query,
                items: Vec::new(),
                done: true,
            });
        }
    });

    // TMDB ran alongside the addon fan-out, so it is usually ready by now.
    let mut results = match tmdb_task {
        Some(task) => task.await.ok().and_then(Result::ok).unwrap_or_default(),
        None => Vec::new(),
    };

    let mut seen = HashSet::new();
    results.retain(|item| {
        !item.name.trim().is_empty() && seen.insert((item.id.clone(), item.media_type.clone()))
    });
    results.truncate(80);
    Ok(results)
}

async fn meta_details(
    core: &DuvyCore,
    id: String,
    media_type: String,
) -> Result<MetaDetails, String> {
    let settings = core.settings_cached();
    let addons = {
        let conn = core.db().conn();
        db::list_addons(&conn).map_err(|e| e.to_string())?
    };
    let key = settings.tmdb_api_key.trim().to_string();
    let http = core.http();
    let addon_http = core.addon_http();

    if let Some(rest) = id.strip_prefix("tmdb:") {
        if !tmdb::available(&key) {
            return Err(
                "This title comes from TMDB. Add a TMDB API key in Settings → Integrations.".into(),
            );
        }
        let mut parts = rest.splitn(2, ':');
        let kind = parts.next().unwrap_or("movie");
        let tmdb_id = parts.next().ok_or("Malformed TMDB id")?;
        // Ids are numeric. Anything else would let the web layer steer the TMDB
        // path (and the account key on it) somewhere else.
        if tmdb_id.is_empty()
            || tmdb_id.len() > 12
            || !tmdb_id.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err("Malformed TMDB id".into());
        }
        let mut details = tmdb::details(http, &key, kind, tmdb_id).await?;

        // Only a series can gain anything here: TMDB already sent the movie's
        // text, and a full addon walk costs more than the page is worth.
        if details.media_type == "series"
            && let Some(imdb) = details.imdb_id.clone()
            && let Some(meta) = addon_meta(addon_http, &addons, &imdb, &details.media_type).await
        {
            let from_addon = meta_details_from_meta(meta, "addon");
            details.videos = from_addon.videos;
            if details.description.as_deref().unwrap_or("").is_empty() {
                details.description = from_addon.description;
            }
            if details.director.is_empty() {
                details.director = from_addon.director;
            }
        }
        if details.videos.is_empty()
            && details.media_type == "series"
            && let Some(imdb) = details.imdb_id.clone()
        {
            details.videos = meta::videos(http, &imdb, &details.media_type).await;
        }
        adopt_imdb_id(core, &details);
        return Ok(details);
    }

    // Cinemeta is normally installed as an addon, so the direct call below
    // would just repeat the lookup it already answered.
    let cinemeta_installed = addons
        .iter()
        .any(|addon| addon.enabled && addon.addon_id == CINEMETA_ID);

    // The TMDB record for an IMDb id is known up front, so it is looked up
    // while the addons are still answering instead of after them.
    let find = async {
        if !tmdb::available(&key) || !id.starts_with("tt") {
            return None;
        }
        tmdb::find_by_imdb(http, &key, &id).await.ok().flatten()
    };
    let (addon, found) = tokio::join!(addon_meta(addon_http, &addons, &id, &media_type), find);

    let mut details = if let Some(meta) = addon {
        meta_details_from_meta(meta, "addon")
    } else if id.starts_with("tt") {
        let direct = if cinemeta_installed {
            None
        } else {
            tokio::time::timeout(META_ADDON_BUDGET, meta::details(http, &id, &media_type))
                .await
                .ok()
                .flatten()
        };
        match direct {
            Some(meta) => meta,
            None => match found.as_ref() {
                Some((kind, tmdb_id)) => tmdb::details(http, &key, kind, tmdb_id).await?,
                None => return Err("No metadata source could resolve this title".into()),
            },
        }
    } else {
        return Err(
            "No metadata addon is installed for this title. Add a metadata addon in Settings → Addons."
                .into(),
        );
    };

    // One Cinemeta document carries both the episode list and the cast, so a
    // single fetch fills whichever is missing. TMDB runs beside it.
    let imdb = details
        .imdb_id
        .clone()
        .or_else(|| id.starts_with("tt").then(|| id.clone()));
    let needs_videos = details.videos.is_empty() && details.media_type == "series";
    let needs_cast = details.cast.is_empty();
    // A cast without person ids cannot open a person page, so TMDB must run.
    let needs_tmdb = details.background.is_none()
        || details.cast.iter().all(|member| member.person_id.is_none())
        || details.trailer.is_none()
        || details.trailers.is_empty()
        || (details.media_type == "series" && details.seasons.is_empty());

    let cinemeta = async {
        if !needs_videos && !needs_cast {
            return None;
        }
        let imdb = imdb.as_deref()?;
        meta::details(http, imdb, &details.media_type).await
    };
    let rich = async {
        if !tmdb::available(&key) || !needs_tmdb {
            return None;
        }
        let (kind, tmdb_id) = found.as_ref()?;
        tmdb::details(http, &key, kind, tmdb_id).await.ok()
    };
    let (cinemeta, rich) = tokio::join!(cinemeta, rich);

    if let Some(mut cinemeta) = cinemeta {
        if needs_videos {
            details.videos = std::mem::take(&mut cinemeta.videos);
        }
        merge_details(&mut details, cinemeta);
    }
    if let Some(rich) = rich {
        merge_details(&mut details, rich);
    }

    adopt_imdb_id(core, &details);
    Ok(details)
}

/// A cast face opens the person behind it.
async fn person_details(core: &DuvyCore, id: i64) -> Result<PersonDetails, String> {
    let settings = core.settings_cached();
    let key = settings.tmdb_api_key.trim().to_string();
    if !tmdb::available(&key) {
        return Err(
            "Person pages need TMDB. Add a TMDB API key in Settings → Integrations.".into(),
        );
    }
    if id <= 0 {
        return Err("Malformed person id".into());
    }
    tmdb::person(core.http(), &key, id).await.map_err(|error| {
        // The proxy answers 404 for a route it does not forward, which reads
        // the same as a person TMDB does not know.
        if error.contains("HTTP 404") {
            "TMDB has no such person, or the TMDB proxy does not forward person pages (redeploy workers/tmdb-proxy.js).".into()
        } else {
            error
        }
    })
}

async fn streams(
    core: &DuvyCore,
    id: String,
    media_type: String,
    season: Option<i64>,
    episode: Option<i64>,
    imdb_id: Option<String>,
    addon: Option<String>,
) -> Result<Vec<StreamOption>, String> {
    let addons = {
        let conn = core.db().conn();
        db::list_addons(&conn).map_err(|e| e.to_string())?
    };

    let base_id = imdb_id
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| id.clone());
    let request_id = addons::episode_id(&base_id, season, episode);

    struct Task {
        addon: String,
        url: String,
    }

    let only = addon.clone();
    let mut tasks = Vec::new();
    for addon in addons.iter().filter(|a| a.enabled) {
        // The UI asks each addon on its own so the first answer can be shown
        // while the others are still working. Matched by url: names repeat.
        if only.as_deref().is_some_and(|wanted| wanted != addon.url) {
            continue;
        }
        let manifest = parse_manifest(addon);
        if !manifest.resource_for("stream", &media_type, &request_id) {
            continue;
        }
        tasks.push(Task {
            addon: addon.name.clone(),
            url: addons::stream_url(&addon.url, &media_type, &request_id),
        });
    }

    let mut set: JoinSet<(String, Result<StreamResponse, String>)> = JoinSet::new();
    // 45s when one addon was asked for on its own (nothing else waits on it,
    // and scraping addons can take half a minute cold), 8s in the all-addons
    // fan-out so one dead source cannot stall the list.
    let cap = if only.is_some() { 45 } else { 8 };
    for task in tasks {
        let http = core.addon_http().clone();
        set.spawn(async move {
            let result = addons::fetch_json_within(
                &http,
                &task.url,
                Some(std::time::Duration::from_secs(cap)),
            )
            .await
            .and_then(|value| {
                serde_json::from_value::<StreamResponse>(value).map_err(|e| e.to_string())
            });
            (task.addon, result)
        });
    }

    fn collect(
        options: &mut Vec<StreamOption>,
        errors: &mut Vec<String>,
        joined: Result<(String, Result<StreamResponse, String>), tokio::task::JoinError>,
    ) {
        match joined {
            Ok((addon, Ok(response))) => {
                for stream in response.streams {
                    // Notice and donate rows carry no playable target; they
                    // would only show up as dead entries in the source list.
                    if stream.url.is_none() && stream.info_hash.is_none() {
                        continue;
                    }
                    options.push(stream_utils::normalize(&addon, stream));
                }
            }
            Ok((addon, Err(e))) => errors.push(format!("{addon}: {e}")),
            Err(_) => {}
        }
    }

    let mut options: Vec<StreamOption> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    while let Some(joined) = set.join_next().await {
        collect(&mut options, &mut errors, joined);
        if only.is_some() || options.is_empty() {
            continue;
        }
        // First answer is up: give the stragglers a short grace period.
        while let Ok(Some(joined)) =
            tokio::time::timeout(std::time::Duration::from_millis(400), set.join_next()).await
        {
            collect(&mut options, &mut errors, joined);
        }
        break;
    }

    if options.is_empty() && !errors.is_empty() {
        return Err(format!("No streams returned. {}", errors.join(" · ")));
    }

    options.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.addon.cmp(&b.addon))
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut seen = HashSet::new();
    options.retain(|option| {
        let key = option
            .url
            .clone()
            .or_else(|| option.info_hash.clone())
            .unwrap_or_else(|| format!("{:?}", option.title));
        seen.insert(key)
    });
    Ok(options)
}

async fn subtitles(
    core: &DuvyCore,
    id: String,
    media_type: String,
    season: Option<i64>,
    episode: Option<i64>,
) -> Result<Vec<SubtitleTrack>, String> {
    let addons = {
        let conn = core.db().conn();
        db::list_addons(&conn).map_err(|e| e.to_string())?
    };
    let request_id = addons::episode_id(&id, season, episode);

    let mut set: JoinSet<(String, Result<SubtitleResponse, String>)> = JoinSet::new();
    for addon in addons.iter().filter(|a| a.enabled) {
        let manifest = parse_manifest(addon);
        if !manifest.resource_for("subtitles", &media_type, &request_id) {
            continue;
        }
        let url = addons::subtitle_url(&addon.url, &media_type, &request_id, &BTreeMap::new());
        let name = addon.name.clone();
        let http = core.addon_http().clone();
        set.spawn(async move {
            let result = addons::fetch_json(&http, &url).await.and_then(|value| {
                serde_json::from_value::<SubtitleResponse>(value).map_err(|e| e.to_string())
            });
            (name, result)
        });
    }

    // Built in so a fresh install finds subtitles before any addon is added.
    {
        const OPENSUBTITLES: &str = "https://opensubtitles-v3.strem.io";
        let url = addons::subtitle_url(OPENSUBTITLES, &media_type, &request_id, &BTreeMap::new());
        let http = core.addon_http().clone();
        set.spawn(async move {
            let result = addons::fetch_json(&http, &url).await.and_then(|value| {
                serde_json::from_value::<SubtitleResponse>(value).map_err(|e| e.to_string())
            });
            ("OpenSubtitles".to_string(), result)
        });
    }

    let mut tracks = Vec::new();
    let drain = async {
        while let Some(joined) = set.join_next().await {
            if let Ok((addon, Ok(response))) = joined {
                for subtitle in response.subtitles {
                    // The player plays these directly, so only http(s) targets.
                    if !addons::is_http_url(&subtitle.url) {
                        continue;
                    }
                    tracks.push(SubtitleTrack {
                        id: subtitle.id,
                        url: subtitle.url,
                        lang: subtitle.lang,
                        label: subtitle.label.unwrap_or_default(),
                        addon: addon.clone(),
                    });
                }
            }
        }
    };
    // Same budget as the home rows: a dead addon cannot hold the picker open.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), drain).await;
    Ok(tracks)
}

#[cfg(test)]
mod reco_tests {
    use super::*;

    fn seed(id: &str, name: &str, media_type: &str) -> db::WatchedItem {
        db::WatchedItem {
            key: id.into(),
            meta_id: id.into(),
            media_type: media_type.into(),
            name: name.into(),
            poster: None,
            background: None,
            season: None,
            episode: None,
            watched_at: 0,
        }
    }

    /// The honest check: the real client, the real catalogs, real history.
    /// \`cargo test --lib -- --ignored\`
    #[tokio::test]
    #[ignore = "talks to Cinemeta"]
    async fn one_row_of_picks_never_repeats_history() {
        let history = vec![
            seed("tt38915678", "Dorothy", "movie"),
            seed("tt28607951", "Anora", "movie"),
            seed("tt7363076", "Raid", "movie"),
            seed("tt16997004", "Matka King", "series"),
        ];
        let seen: Vec<String> = history.iter().map(|item| item.meta_id.clone()).collect();
        let rows = recommendation_rows(&crate::http::http_client(), history, seen.clone()).await;

        assert_eq!(rows.len(), 1, "the picks should be one row, not a stack");
        let row = &rows[0];
        assert_eq!(row.title, "Recommended for you");
        assert!(!row.items.is_empty(), "the one row came out empty");

        let ids: HashSet<&str> = row.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids.len(), row.items.len(), "the same title appeared twice");
        for id in &seen {
            assert!(!ids.contains(id.as_str()), "{id} is already watched");
        }
        assert!(row.items.len() <= 24, "the row outgrew its cap");
    }

    /// The keyless search path: Cinemeta's own catalog, exactly as \`search\` asks it.
    /// \`cargo test --lib -- --ignored cinemeta_search\`
    #[tokio::test]
    #[ignore = "talks to Cinemeta"]
    async fn cinemeta_search_answers_a_query() {
        let mut extra = BTreeMap::new();
        extra.insert("search".to_string(), "dune".to_string());
        let url = addons::catalog_url("https://v3-cinemeta.strem.io", "movie", "top", &extra);
        let value = addons::fetch_json(&crate::http::http_client(), &url)
            .await
            .expect("Cinemeta answers its search catalog");
        let response: CatalogResponse =
            serde_json::from_value(value).expect("the catalog keeps its shape");
        assert!(
            response
                .metas
                .iter()
                .any(|meta| meta.name.to_lowercase().contains("dune")),
            "no Dune result in {} hits",
            response.metas.len()
        );
    }
}
