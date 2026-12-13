//! Tauri command surface: everything the UI can ask the Rust core to do.

use crate::addons::{
    self, CatalogResponse, Manifest, Meta, MetaPreview, MetaResponse, StreamResponse,
    SubtitleResponse,
};
use crate::db::{self, LibraryItem, ProgressItem, StoredAddon};
use crate::models::{
    AddonInfo, AppInfo, CastMember, HomeFeed, HomeRow, MetaDetails, ParentalWarning, PersonDetails,
    SubtitleTrack,
};
use crate::player::{self, PlayRequest, Player, Snapshot};
use crate::settings::Settings;
use crate::streams::{self as stream_utils, StreamOption};
use crate::{AppState, tmdb};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::task::JoinSet;

const MAX_ITEMS_PER_ROW: usize = 20;

/// Cinemeta is the free IMDb-keyed catalog Stremio and Nuvio both ship. Home
/// rows are curated directly, so its addon catalogs are skipped there.
const CINEMETA_ID: &str = "com.linvo.cinemeta";

/// How many metadata addons a details page will wait on, and for how long.
const META_ADDONS_TRIED: usize = 3;
const META_ADDON_BUDGET: std::time::Duration = std::time::Duration::from_secs(4);
/// Cinemeta can take six seconds to say "never heard of it" (or 504).
const META_REQUEST_CAP: std::time::Duration = std::time::Duration::from_secs(3);

/// Installed once on first launch, the way both upstream apps do it.
/// OpenSubtitles is already queried directly by `subtitles`, so it is not here.
const DEFAULT_ADDONS: &[&str] = &["https://v3-cinemeta.strem.io"];

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn parse_manifest(addon: &StoredAddon) -> Manifest {
    // Deserialized straight from the stored value, cached by content hash:
    // hot commands re-read every manifest per keystroke otherwise.
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<std::collections::HashMap<String, Manifest>>> = OnceLock::new();
    let text = addon.manifest.to_string();
    let mut hasher = DefaultHasher::new();
    addon.url.hash(&mut hasher);
    text.hash(&mut hasher);
    let key = format!("{}:{:x}", addon.url, hasher.finish());
    let cache = CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(manifest) = map.get(&key)
    {
        return manifest.clone();
    }
    let manifest = match Manifest::deserialize(&addon.manifest) {
        Ok(manifest) => manifest,
        Err(error) => {
            // A structurally invalid manifest is not cached as a default:
            // the failure stays visible until the addon actually changes.
            eprintln!(
                "[addons] manifest for {} does not parse: {error}",
                crate::redact::url(&addon.url)
            );
            return Manifest::default();
        }
    };
    if let Ok(mut map) = cache.lock() {
        if map.len() > 64 {
            map.clear();
        }
        map.insert(key, manifest.clone());
    }
    manifest
}

pub(crate) fn load_settings(state: &AppState) -> Settings {
    // Cached: one DB read plus a DPAPI decrypt is too much per tick.
    crate::settings::load_cached(state)
}

async fn fetch_json(url: &str) -> Result<Value, String> {
    fetch_json_within(url, None).await
}

/// Far past any real addon reply, and enough to stop a hostile one from
/// buffering the machine out of memory.
const MAX_BODY: usize = 16 * 1024 * 1024;

fn is_http_url(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"))
}

/// Artwork is fetched by the webview with no click; internal literal hosts
/// are dropped before they reach it.
fn artwork(value: Option<String>) -> Option<String> {
    value.filter(|url| !crate::addons::outbound_url_blocked(url))
}

/// Reject targets the addon layer has no business reaching: non-HTTP schemes
/// and the cloud metadata endpoints. Names are checked again by the guarded
/// resolver when the connection is made, and every redirect hop is re-checked.
pub(crate) fn validate_target(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|e| format!("invalid URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        scheme => return Err(format!("refusing to fetch a {scheme} URL")),
    }
    let host = parsed.host_str().ok_or("that URL has no host")?;
    if crate::addons::is_blocked_host(host) {
        return Err(format!("refusing to fetch the internal address {host}"));
    }
    Ok(())
}

/// [`fetch_json`] with an optional per-request deadline.
///
/// Some addons scrape their sources the first time they are asked and answer
/// from cache afterwards, which takes well over the shared client timeout.
/// A cap is still needed: one addon whose upstream never answers must not
/// hold every other addon's results hostage.
async fn fetch_json_within(
    url: &str,
    cap: Option<std::time::Duration>,
) -> Result<Value, String> {
    validate_target(url)?;
    let mut request = crate::addon_client()
        .get(url)
        .header("accept", "application/json");
    if let Some(cap) = cap {
        request = request.timeout(cap);
    }
    let mut response = request
        .send()
        .await
        .map_err(|e| format!("request failed: {}", crate::redact::text(&e.to_string())))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let too_large = || format!("reply too large (over {} MiB)", MAX_BODY / 1024 / 1024);
    if response
        .content_length()
        .is_some_and(|len| len > MAX_BODY as u64)
    {
        return Err(too_large());
    }
    // The length header can lie or be absent after decompression, so the read
    // itself is bounded too.
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("request failed: {}", crate::redact::text(&e.to_string())))?
    {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|e| format!("invalid JSON: {e}"))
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
        .and_then(|t| crate::meta::trailer_url(&t.source));
    let cast = cast
        .unwrap_or_default()
        .into_iter()
        .take(14)
        .map(|name| CastMember {
            name: crate::meta::clean(&name),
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
        poster: artwork(preview.poster),
        background: artwork(preview.background),
        logo: artwork(preview.logo),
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
            .map(|name| crate::meta::clean(name))
            .collect(),
        writer: writer
            .unwrap_or_default()
            .iter()
            .map(|name| crate::meta::clean(name))
            .collect(),
        composer: vec![],
        country: country
            .map(|name| crate::meta::clean(&name))
            .into_iter()
            .collect(),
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
fn adopt_imdb_id(state: &AppState, details: &MetaDetails) {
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
    let conn = state.db.conn();
    for old in &stale {
        if let Err(error) = db::adopt_meta(&conn, old, real) {
            crate::playback_log::mark(format!("could not fold {old} onto {real}: {error}"));
        }
    }
}

/// Metadata addons in list order, but bounded: nine of them in a row, each on
/// the shared client timeout, is how a details page ends up waiting seconds.
async fn addon_meta(addons: &[StoredAddon], id: &str, media_type: &str) -> Option<Meta> {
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
        set.spawn(async move {
            let Ok(value) = fetch_json_within(&url, Some(META_REQUEST_CAP)).await else {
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
            // A panicked task (Err) loses its index; the budget timeout below
            // settles for the best answer in hand.
            if let Ok((index, meta)) = joined {
                done.push(index);
                if let Some(meta) = meta
                    && best.as_ref().is_none_or(|(first, _)| index < *first)
                {
                    best = Some((index, meta));
                }
            }
            // Every addon ranked ahead of the winner has answered, so a slow
            // one behind it cannot change the page. A lost task's index is
            // unknowable, so it never triggers this early exit: the budget
            // timeout below settles that case instead.
            if let Some((first, _)) = &best && (0..*first).all(|index| done.contains(&index)) {
                break;
            }
        }
    };
    // Whatever landed inside the budget still counts.
    let _ = tokio::time::timeout(META_ADDON_BUDGET, drain).await;
    best.map(|(_, meta)| meta)
}

// ---------------------------------------------------------------------------
// App + settings
// ---------------------------------------------------------------------------

/// The most recent playback timing lines, oldest first.
#[tauri::command]
pub fn playback_log(lines: Option<usize>) -> Vec<String> {
    crate::playback_log::recent(lines.unwrap_or(200).min(400))
}

#[tauri::command]
pub async fn app_info(app: AppHandle) -> Result<AppInfo, String> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
        data_dir,
    })
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Result<Settings, String> {
    let mut settings = load_settings(&state);
    if !settings.tmdb_api_key.is_empty() {
        settings.tmdb_api_key = crate::settings::MASKED_SECRET.to_string();
    }
    if !settings.nuvio_api_key.is_empty() {
        settings.nuvio_api_key = crate::settings::MASKED_SECRET.to_string();
    }
    Ok(settings)
}

#[tauri::command]
pub async fn settings_set(patch: Value, state: State<'_, AppState>) -> Result<Settings, String> {
    let conn = state.db.conn();
    let mut settings = Settings::load(&conn);
    settings.apply_patch(patch)?;
    settings.save(&conn)?;
    drop(conn);
    // The response mirrors settings_get: secrets travel masked.
    if !settings.tmdb_api_key.is_empty() {
        settings.tmdb_api_key = crate::settings::MASKED_SECRET.to_string();
    }
    if !settings.nuvio_api_key.is_empty() {
        settings.nuvio_api_key = crate::settings::MASKED_SECRET.to_string();
    }
    crate::settings::invalidate(&state);
    Ok(settings)
}

// ---------------------------------------------------------------------------
// Addons
// ---------------------------------------------------------------------------

fn addon_info(addon: &StoredAddon) -> AddonInfo {
    let manifest = parse_manifest(addon);
    let configuration_required = behavior_hint(&manifest, "configurationRequired");
    let configurable = behavior_hint(&manifest, "configurable").unwrap_or(false);
    AddonInfo {
        url: addon.url.clone(),
        addon_id: addon.addon_id.clone(),
        name: if manifest.name.is_empty() {
            addon.name.clone()
        } else {
            manifest.name.clone()
        },
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        logo: artwork(manifest.logo.clone()),
        enabled: addon.enabled,
        types: manifest.types.clone(),
        // Sorted, so the tag row keeps its order between refreshes.
        resources: manifest
            .resources
            .iter()
            .map(|r| r.name().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        catalogs: manifest.catalogs.clone(),
        configure_url: (configurable || configuration_required.unwrap_or(false))
            .then(|| format!("{}/configure", addon_base(&addon.url))),
        configuration_required,
    }
}

fn behavior_hint(manifest: &Manifest, key: &str) -> Option<bool> {
    manifest
        .behavior_hints
        .as_ref()
        .and_then(|hints| hints.get(key))
        .and_then(Value::as_bool)
}

fn addon_base(url: &str) -> &str {
    url.strip_suffix("/manifest.json").unwrap_or(url)
}

/// Write a freshly fetched manifest and hand back the row as the UI sees it.
fn store_addon(
    state: &AppState,
    base: &str,
    manifest: &Manifest,
    value: &Value,
) -> Result<AddonInfo, String> {
    let conn = state.db.conn();
    db::upsert_addon(&conn, base, &manifest.id, &manifest.name, value)
        .map_err(|e| e.to_string())?;
    let addons = db::list_addons(&conn).map_err(|e| e.to_string())?;
    // A variant spelling (scheme/www/config path) merges onto the row already
    // stored, so the exact new URL may not be the stored one.
    let stored = addons
        .iter()
        .find(|a| a.url == base)
        .cloned()
        .or_else(|| db::find_addon_matching(&conn, base, &manifest.id, value))
        .ok_or("Addon was not stored")?;
    Ok(addon_info(&stored))
}

/// Shared with the Nuvio sync, which installs addons the account carries: the
/// manifest fetch gets the same target check and body cap either way.
pub(crate) async fn fetch_manifest(base: &str) -> Result<(Value, Manifest), String> {
    let value = fetch_json(&format!("{base}/manifest.json")).await?;
    // A Nuvio scraper repository pasted into the addon field is a common
    // mix-up; say where it belongs instead of calling the manifest invalid.
    if value.get("scrapers").is_some_and(Value::is_array) {
        return Err(
            "That URL is a Nuvio local-scraper repository, not a Stremio addon. Install it under Local scrapers below."
                .into(),
        );
    }
    // Borrowed deserialize: the payload is returned to the caller, so cloning it
    // here would duplicate the whole manifest on every install.
    let manifest: Manifest = Manifest::deserialize(&value)
        .map_err(|e| format!("That URL did not return a valid addon manifest: {e}"))?;
    if manifest.name.trim().is_empty() || manifest.id.trim().is_empty() {
        return Err("That manifest is missing an id or name".into());
    }
    Ok((value, manifest))
}

/// Install the bundled metadata addon once, so a fresh profile has catalogs and
/// keyless search without the user installing anything.
pub async fn seed_default_addons(handle: AppHandle) {
    let state = handle.state::<AppState>();
    {
        let conn = state.db.conn();
        if Settings::load(&conn).defaults_seeded {
            return;
        }
    }

    let mut installed = 0usize;
    for base in DEFAULT_ADDONS {
        match fetch_manifest(base).await {
            Ok((value, manifest)) => match store_addon(&state, base, &manifest, &value) {
                Ok(_) => installed += 1,
                Err(e) => eprintln!(
                    "[startup] cannot store {}: {}",
                    crate::redact::url(base),
                    crate::redact::text(&e)
                ),
            },
            Err(e) => eprintln!(
                "[startup] cannot install {}: {}",
                crate::redact::url(base),
                crate::redact::text(&e)
            ),
        }
    }
    if installed == 0 {
        // Offline on first launch: try again next time instead of staying empty.
        return;
    }
    {
        let conn = state.db.conn();
        let mut settings = Settings::load(&conn);
        settings.defaults_seeded = true;
        if let Err(e) = settings.save(&conn) {
            eprintln!(
                "[startup] cannot record default addons: {}",
                crate::redact::text(&e)
            );
        }
    }
    crate::settings::invalidate(&state);
    // The UI loaded its addon list before this finished.
    let _ = handle.emit("addons:changed", ());
}

#[tauri::command]
pub async fn addons_list(state: State<'_, AppState>) -> Result<Vec<AddonInfo>, String> {
    let conn = state.db.conn();
    let addons = db::list_addons(&conn).map_err(|e| e.to_string())?;
    Ok(addons.iter().map(addon_info).collect())
}

#[tauri::command]
pub async fn addons_install(url: String, state: State<'_, AppState>) -> Result<AddonInfo, String> {
    let base = addons::normalize_addon_url(&url);
    if base.is_empty() {
        return Err("Enter an addon URL".into());
    }
    let (value, manifest) = fetch_manifest(&base).await?;
    store_addon(&state, &base, &manifest, &value)
}

/// Re-read the manifest of an installed addon. The row is only touched once the
/// new manifest has been fetched and parsed.
#[tauri::command]
pub async fn addons_refresh(url: String, state: State<'_, AppState>) -> Result<AddonInfo, String> {
    let base = addons::normalize_addon_url(&url);
    if base.is_empty() {
        return Err("Enter an addon URL".into());
    }
    let (value, manifest) = fetch_manifest(&base)
        .await
        .map_err(|e| format!("Refresh failed: {e}"))?;
    store_addon(&state, &base, &manifest, &value)
}

#[tauri::command]
pub async fn addons_move(
    url: String,
    delta: i32,
    app: AppHandle,
) -> Result<Vec<AddonInfo>, String> {
    crate::db_blocking(app, move |state| {
        let conn = state.db.conn();
        db::move_addon(&conn, &url, delta).map_err(|e| e.to_string())?;
        let addons = db::list_addons(&conn).map_err(|e| e.to_string())?;
        Ok(addons.iter().map(addon_info).collect())
    })
    .await
}

#[tauri::command]
pub async fn addons_remove(url: String, app: AppHandle) -> Result<(), String> {
    crate::db_blocking(app, move |state| addons_remove_in(&state.db, &url)).await
}

/// The body the command wraps, reachable from a test without an app or a player.
pub(crate) fn addons_remove_in(db: &db::Db, url: &str) -> Result<(), String> {
    let conn = db.conn();
    db::remove_addon(&conn, url).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn addons_set_enabled(url: String, enabled: bool, app: AppHandle) -> Result<(), String> {
    crate::db_blocking(app, move |state| {
        let conn = state.db.conn();
        db::set_addon_enabled(&conn, &url, enabled).map_err(|e| e.to_string())
    })
    .await
}

// ---------------------------------------------------------------------------
// Catalogs + discovery
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn home_feed(state: State<'_, AppState>) -> Result<HomeFeed, String> {
    let (settings, addons, progress) = {
        let settings = load_settings(&state);
        let conn = state.db.conn();
        (
            settings,
            db::list_addons(&conn).map_err(|e| e.to_string())?,
            db::list_continue_watching(&conn).map_err(|e| e.to_string())?,
        )
    };

    let mut errors: Vec<String> = Vec::new();

    let key = settings.tmdb_api_key.trim().to_string();
    // Six catalogs walk three sources each; cap them so a dead network cannot
    // hold the home screen hostage. Addon catalogs are fetched alongside.
    let discover = tokio::spawn({
        let http = state.http.clone();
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
        set.spawn(async move {
            let result = fetch_json(&task.url).await.and_then(|value| {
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

#[tauri::command]
pub async fn catalog(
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
    let value = fetch_json(&url).await?;
    serde_json::from_value(value).map_err(|e| format!("Unexpected catalog payload: {e}"))
}

#[tauri::command]
pub async fn cast_photos(
    names: Vec<String>,
    title: String,
    state: State<'_, AppState>,
) -> Result<std::collections::HashMap<String, String>, String> {
    let mut photos: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut pending: Vec<(String, String)> = Vec::new();
    {
        let conn = state.db.conn();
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
    photos.retain(|_, photo| !crate::addons::outbound_url_blocked(photo));
    if pending.is_empty() {
        return Ok(photos);
    }

    // One tap each, in parallel, then remembered - including the misses, so a
    // title never pays for the same lookup twice.
    let mut set = tokio::task::JoinSet::new();
    for (name, key) in pending {
        let client = state.http.clone();
        let title = title.clone();
        set.spawn(async move {
            let photo = crate::meta::headshot(&client, &name, &title).await;
            (name, key, photo)
        });
    }
    let mut writes: Vec<(String, String)> = Vec::new();
    while let Some(joined) = set.join_next().await {
        let Ok((name, key, photo)) = joined else {
            continue;
        };
        let photo = photo.filter(|url| !crate::addons::outbound_url_blocked(url));
        if let Some(photo) = photo.as_ref() {
            photos.insert(name, photo.clone());
        }
        writes.push((key, photo.unwrap_or_default()));
    }
    // One transaction for the batch instead of a lock and commit per headshot.
    let conn = state.db.conn();
    if let Ok(tx) = conn.unchecked_transaction()
    {
        for (key, photo) in &writes {
            let _ = db::set_people_photo(&tx, key, photo);
        }
        let _ = tx.commit();
    }
    photos.retain(|_, photo| !crate::addons::outbound_url_blocked(photo));
    Ok(photos)
}

/// One row of picks for this viewer, built from the genres of what they
/// recently finished and stripped of anything already watched or started.
/// No history means no row, and the screen says why.
#[tauri::command]
pub async fn recommendations(state: State<'_, AppState>) -> Result<Vec<HomeRow>, String> {
    let (recent, seen) = {
        let conn = state.db.conn();
        let recent = db::list_watched_items(&conn).map_err(|e| e.to_string())?;
        let seen = db::touched_ids(&conn).map_err(|e| e.to_string())?;
        (recent, seen)
    };
    Ok(recommendation_rows(&state.http, recent, seen).await)
}

/// The pick itself, taking the history as plain data so it can be run outside
/// Tauri (and against the live network in a test). `seen` is every id the
/// viewer has touched, so nothing already watched or started can come back.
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
            let details = crate::meta::details(&http, &seed.meta_id, &seed.media_type).await?;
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

#[tauri::command]
pub async fn similar(
    media_type: String,
    genre: String,
    exclude: String,
    tmdb_id: Option<i64>,
    state: State<'_, AppState>,
) -> Result<Vec<MetaPreview>, String> {
    // Title-based when TMDB knows the title; the genre catalog is the fallback.
    if let Some(id) = tmdb_id {
        let settings = load_settings(&state);
        let key = settings.tmdb_api_key.trim().to_string();
        let items =
            tmdb::recommendations_for(&state.http, &key, &media_type, id, &exclude).await;
        if !items.is_empty() {
            return Ok(items);
        }
    }
    Ok(tmdb::similar(&state.http, &media_type, &genre, &exclude).await)
}

#[tauri::command]
pub async fn search(
    query: String,
    run_id: Option<i64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<MetaPreview>, String> {
    // A new search supersedes the previous one's background stream, even
    // an empty one (which must still abort the run it replaces).
    let generation = state
        .search_gen
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;
    let query = query.trim().to_string();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let (settings, addons) = {
        let settings = load_settings(&state);
        let conn = state.db.conn();
        (
            settings,
            db::list_addons(&conn).map_err(|e| e.to_string())?,
        )
    };
    let mut set: JoinSet<(String, Result<CatalogResponse, String>)> = JoinSet::new();
    let key = settings.tmdb_api_key.trim().to_string();
    let tmdb_task = if !tmdb::available(&key) {
        None
    } else {
        let client = state.http.clone();
        let query = query.clone();
        Some(tokio::spawn(async move {
            tmdb::search(&client, &key, &query).await
        }))
    };

    let mut spawned = 0usize;
    'addons: for addon in addons.iter().filter(|a| a.enabled) {
        let manifest = parse_manifest(addon);
        for catalog in &manifest.catalogs {
            // A manifest can declare thousands of catalogs; the fan-out is capped.
            if spawned >= 32 {
                break 'addons;
            }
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
            spawned += 1;
            set.spawn(async move {
                let result = fetch_json(&url).await.and_then(|value| {
                    serde_json::from_value::<CatalogResponse>(value).map_err(|e| e.to_string())
                });
                (name, result)
            });
        }
    }

    // Cinemeta answers in ~150ms; a scraped addon catalog can take seconds.
    // Each addon paints as it lands, the way Stremio does.
    let streamed_query = query.clone();
    tauri::async_runtime::spawn(async move {
        let mut painted = false;
        let mut stale = false;
        while let Some(joined) = set.join_next().await {
            if app
                .state::<AppState>()
                .search_gen
                .load(std::sync::atomic::Ordering::SeqCst)
                != generation
            {
                stale = true;
                set.abort_all();
                break;
            }
            let items = match joined {
                Ok((_addon, Ok(response))) => response.metas,
                _ => Vec::new(),
            };
            painted = true;
            let _ = app.emit(
                "search:addons",
                json!({ "query": streamed_query, "id": run_id, "items": items, "done": set.is_empty() }),
            );
        }
        // No addon had a search catalog: still close the wait in the UI.
        if !painted && !stale {
            let _ = app.emit(
                "search:addons",
                json!({
                    "query": streamed_query,
                    "id": run_id,
                    "items": Vec::<MetaPreview>::new(),
                    "done": true,
                }),
            );
        }
    });

    // TMDB ran alongside the addon fan-out, so it is usually ready by now.
    let mut results = match tmdb_task {
        Some(task) => task.await.ok().and_then(Result::ok).unwrap_or_default(),
        None => Vec::new(),
    };
    if state.search_gen.load(std::sync::atomic::Ordering::SeqCst) != generation {
        return Ok(Vec::new());
    }

    let mut seen = HashSet::new();
    results.retain(|item| {
        !item.name.trim().is_empty() && seen.insert((item.id.clone(), item.media_type.clone()))
    });
    results.truncate(80);
    Ok(results)
}

// ---------------------------------------------------------------------------
// Metadata
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn meta_details(
    id: String,
    media_type: String,
    state: State<'_, AppState>,
) -> Result<MetaDetails, String> {
    let (settings, addons) = {
        let settings = load_settings(&state);
        let conn = state.db.conn();
        (
            settings,
            db::list_addons(&conn).map_err(|e| e.to_string())?,
        )
    };
    let key = settings.tmdb_api_key.trim().to_string();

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
        let mut details = tmdb::details(&state.http, &key, kind, tmdb_id).await?;

        // Only a series can gain anything here: TMDB already sent the movie's
        // text, and a full addon walk costs more than the page is worth.
        if details.media_type == "series"
            && let Some(imdb) = details.imdb_id.clone()
            && let Some(meta) = addon_meta(&addons, &imdb, &details.media_type).await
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
            details.videos = crate::meta::videos(&state.http, &imdb, &details.media_type).await;
        }
        adopt_imdb_id(&state, &details);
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
        tmdb::find_by_imdb(&state.http, &key, &id).await.ok().flatten()
    };
    let (addon, found) = tokio::join!(addon_meta(&addons, &id, &media_type), find);

    let mut details = if let Some(meta) = addon {
        meta_details_from_meta(meta, "addon")
    } else if id.starts_with("tt") {
        let direct = if cinemeta_installed {
            None
        } else {
            tokio::time::timeout(
                META_ADDON_BUDGET,
                crate::meta::details(&state.http, &id, &media_type),
            )
            .await
            .ok()
            .flatten()
        };
        match direct {
            Some(meta) => meta,
            None => match found.as_ref() {
                Some((kind, tmdb_id)) => {
                    tmdb::details(&state.http, &key, kind, tmdb_id).await?
                }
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
        crate::meta::details(&state.http, imdb, &details.media_type).await
    };
    let rich = async {
        if !tmdb::available(&key) || !needs_tmdb {
            return None;
        }
        let (kind, tmdb_id) = found.as_ref()?;
        tmdb::details(&state.http, &key, kind, tmdb_id).await.ok()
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

    adopt_imdb_id(&state, &details);
    Ok(details)
}

/// A cast face opens the person behind it.
#[tauri::command]
pub async fn person_details(
    id: i64,
    state: State<'_, AppState>,
) -> Result<PersonDetails, String> {
    let settings = load_settings(&state);
    let key = settings.tmdb_api_key.trim().to_string();
    if !tmdb::available(&key) {
        return Err("Person pages need TMDB. Add a TMDB API key in Settings → Integrations.".into());
    }
    if id <= 0 {
        return Err("Malformed person id".into());
    }
    tmdb::person(&state.http, &key, id).await.map_err(|error| {
        // The proxy answers 404 for a route it does not forward, which reads
        // the same as a person TMDB does not know.
        if error.contains("HTTP 404") {
            "TMDB has no such person, or the TMDB proxy does not forward person pages (redeploy workers/tmdb-proxy.js).".into()
        } else {
            error
        }
    })
}

// ---------------------------------------------------------------------------
// Streams + subtitles
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn streams(
    id: String,
    media_type: String,
    season: Option<i64>,
    episode: Option<i64>,
    imdb_id: Option<String>,
    addon: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<StreamOption>, String> {
    let addons = {
        let conn = state.db.conn();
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
        set.spawn(async move {
            let result = fetch_json_within(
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
            Err(_) => errors.push("a stream source failed unexpectedly".into()),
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
        // Two files of one torrent are different streams; a bare info hash
        // would collapse them into one unreachable row.
        let key = match (&option.info_hash, &option.url) {
            (Some(hash), _) => format!("hash:{}:{}", hash.to_ascii_lowercase(), option.file_idx.unwrap_or(-1)),
            (None, Some(url)) => url.clone(),
            (None, None) => format!("{:?}", option.title),
        };
        seen.insert(key)
    });
    Ok(options)
}

#[tauri::command]
pub async fn subtitles(
    id: String,
    media_type: String,
    season: Option<i64>,
    episode: Option<i64>,
    state: State<'_, AppState>,
) -> Result<Vec<SubtitleTrack>, String> {
    let addons = {
        let conn = state.db.conn();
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
        set.spawn(async move {
            let result = fetch_json(&url).await.and_then(|value| {
                serde_json::from_value::<SubtitleResponse>(value).map_err(|e| e.to_string())
            });
            (name, result)
        });
    }

    // Built in so a fresh install finds subtitles before any addon is added.
    {
        const OPENSUBTITLES: &str = "https://opensubtitles-v3.strem.io";
        let url = addons::subtitle_url(OPENSUBTITLES, &media_type, &request_id, &BTreeMap::new());
        set.spawn(async move {
            let result = fetch_json(&url).await.and_then(|value| {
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
                    // mpv plays these directly, so only hand it http(s) targets
                    // that are not internal addresses.
                    if !is_http_url(&subtitle.url)
                        || crate::addons::outbound_url_blocked(&subtitle.url)
                    {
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

/// IMDb's parents guide, as the player's content-warning card shows it.
/// Any failure is an empty list: no card, nothing to explain.
#[tauri::command]
pub async fn parental_guide(
    imdb_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<ParentalWarning>, String> {
    Ok(crate::parental::guide(&state.http, &imdb_id).await)
}

// ---------------------------------------------------------------------------
// Library + progress
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn library_list(state: State<'_, AppState>) -> Result<Vec<LibraryItem>, String> {
    let conn = state.db.conn();
    db::list_library(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn library_toggle(item: LibraryItem, app: AppHandle) -> Result<bool, String> {
    crate::db_blocking(app, move |state| library_toggle_in(&state.db, &item)).await
}

/// The body the command wraps, reachable from a test without an app or a player.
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

#[tauri::command]
pub async fn progress_list(state: State<'_, AppState>) -> Result<Vec<ProgressItem>, String> {
    let conn = state.db.conn();
    db::list_progress(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watched_list(state: State<'_, AppState>) -> Result<Vec<db::WatchedItem>, String> {
    let conn = state.db.conn();
    db::list_watched_items(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watched_marks(
    meta_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<(String, i64)>, String> {
    let conn = state.db.conn();
    db::list_watched_marks(&conn, &meta_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watched_keys(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let conn = state.db.conn();
    db::all_watched_keys(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn progress_clear(key: String, app: AppHandle) -> Result<(), String> {
    crate::db_blocking(app, move |state| {
        let conn = state.db.conn();
        db::clear_progress(&conn, &key).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn watched_set(
    key: String,
    meta_id: String,
    watched: bool,
    app: AppHandle,
) -> Result<(), String> {
    // A blank key would land as a nameless row nothing can ever clear.
    if key.trim().is_empty() || meta_id.trim().is_empty() {
        return Err("A mark needs a title and a key".into());
    }
    crate::db_blocking(app, move |state| {
        let conn = state.db.conn();
        db::set_watched(&conn, &key, &meta_id, watched).map_err(|e| e.to_string())
    })
    .await
}

// ---------------------------------------------------------------------------
// Playback
// ---------------------------------------------------------------------------

// Async on purpose: starting the player sets up libmpv, and sync commands run
// on the UI thread. Blocking there freezes the whole window.
#[tauri::command]
pub async fn player_open(
    mut request: PlayRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Snapshot, String> {
    if request.url.trim().is_empty() {
        return Err("Nothing to play".into());
    }
    // The UI serializes opens; IPC does not, and two cores would fight for
    // the window.
    let Some(_opening) = state.player.begin_open() else {
        return Err("The player is already opening".into());
    };
    // A media-server handle is resolved here, so its token never crosses IPC.
    if crate::servers::is_stream_handle(&request.url) {
        request.url = crate::servers::resolve_stream(&state, request.url.trim()).await?;
    }
    // A Cloud handle resolves to its loopback proxy before mpv sees it. Any
    // other new source stops the old Cloud stream; the proxy URL itself keeps
    // the stream it names alive.
    if crate::cloud::playback::is_cloud_handle(&request.url) {
        let id = crate::cloud::playback::handle_id(&request.url);
        if let (Some(id), Some(session)) = (id, request.session.as_mut()) {
            session.cloud_id = session.cloud_id.or(Some(id));
        }
        request.url = crate::cloud::playback::resolve_handle(&app, &state, &request.url).await?;
    } else {
        state.cloud.stream.stop_unless_serves(request.url.trim());
    }
    if let Ok(dir) = app.path().app_data_dir() {
        crate::playback_log::init(&dir);
    }
    // Only the host is logged: stream URLs carry tokens and userinfo.
    let source = crate::redact::origin(&request.url).unwrap_or_else(|| "local file".into());
    // Control characters would let a title forge its own log line.
    let title: String = request
        .title
        .chars()
        .take(64)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::playback_log::begin(format!("play requested: {title} [{source}]"));
    let settings = load_settings(&state);
    let host = crate::video_host(&app);
    // The slot is not held across the spawn: every other player command would
    // block behind it.
    let previous = crate::player_slot(&state).take();
    // Capture the warm core BEFORE the previous handle is killed and dropped:
    // the slot is empty from here on, so looking it up afterwards always
    // misses and spawns a second mpv onto the same surface, leaving the
    // first core's last frame painted over the new picture. A stopped
    // play's core stays parked in the slot for exactly this.
    let warm = match &previous {
        Some(player) => Some(player.core_handle()),
        None => state.player.take_warm(),
    };
    // Stop the old play (not the core): its final save lands and mpv clears
    // the file, ready for the warm core's next loadfile below.
    if let Some(mut previous) = previous {
        previous.kill();
    }
    crate::playback_log::mark("starting mpv");
    // The picture owns the whole window. tao leaves the undecorated shadow on,
    // and that makes the host inset the client rect by the resize frame, so the
    // shadow goes before mpv measures the client it draws into.
    set_window_shadow(&app, false);
    if let Some(host) = host {
        crate::refit_webview(host);
    }
    // Warm core: reuse the captured core when one is live, so a
    // source/episode switch is a loadfile, not a cold respawn. A failed
    // warm open retires that core (quitting mpv frees the surface) before
    // a fresh one is created, so two instances never share the window.
    let player = match warm {
        Some(core) => match core.open(&request) {
            Ok(player) => Ok(player),
            Err(error) => {
                core.retire();
                match crate::player::Core::create(app.clone(), &settings, host) {
                    Ok(fresh) => match fresh.open(&request) {
                        Ok(player) => Ok(player),
                        Err(_) => {
                            fresh.retire();
                            Err(error)
                        }
                    },
                    Err(_) => Err(error),
                }
            }
        },
        None => match crate::player::Core::create(app.clone(), &settings, host) {
            Ok(core) => match core.open(&request) {
                Ok(player) => Ok(player),
                Err(error) => {
                    core.retire();
                    Err(error)
                }
            },
            Err(error) => Err(error),
        },
    };
    let player = match player {
        Ok(player) => player,
        Err(error) => {
            // A stream started for this open has no player to feed.
            state.cloud.stream.stop();
            // The previous player is already gone, so a screen left behind
            // would be a frozen picture that refuses every control.
            if !crate::player_is_live(&app) {
                release_window(&app);
                let _ = app.emit("player:closed", 0u64);
            }
            return Err(error);
        }
    };
    // Frames cached for the previous source are meaningless now.
    crate::frame::clear();
    let snapshot = player.snapshot();
    // Park the core before the handle lands in the slot, so it survives a
    // later stop (which drops the Player) for the next warm open.
    state.player.park_warm(player.core_handle());
    *crate::player_slot(&state) = Some(player);
    Ok(snapshot)
}

/// Hand the window back when no mpv is left to paint into it.
fn release_window(app: &AppHandle) {
    set_window_shadow(app, true);
    if let Some(host) = crate::video_host(app) {
        crate::refit_webview(host);
    }
}

/// Toggle the window's own drop shadow, which also decides whether the host
/// insets the client rect for it.
fn set_window_shadow(app: &AppHandle, on: bool) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_shadow(on);
    }
}

#[tauri::command]
pub async fn player_state(state: State<'_, AppState>) -> Result<Option<Snapshot>, String> {
    let guard = crate::player_slot(&state);
    Ok(guard.as_ref().map(|player| player.snapshot()))
}

/// One frame from the running source as a `data:image/jpeg;base64,...` URL.
/// Grabbed out of band, so the picture keeps playing untouched.
#[tauri::command]
pub async fn player_frame(seconds: f64, state: State<'_, AppState>) -> Result<String, String> {
    // A NaN never compares equal in the frame cache, so every call would spawn
    // another decoder; a negative one has no frame to give.
    if !seconds.is_finite() || seconds < 0.0 {
        return Err("That seek time is not valid".into());
    }
    let source = {
        let guard = crate::player_slot(&state);
        let player = guard.as_ref().ok_or("Nothing is playing")?;
        player.source().to_string()
    };
    crate::frame::preview(&source, seconds).await
}

#[tauri::command]
pub async fn player_control(
    action: String,
    value: Option<Value>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if action == "stop" {
        return player_stop(app, state).await;
    }
    // Never hold the player slot across a command: libmpv can wedge on a dying
    // source, and that blocked the next play for good.
    let (handle, failed, generation, chosen) = {
        let guard = crate::player_slot(&state);
        let player = guard.as_ref().ok_or("Nothing is playing")?;
        (
            player.handle(),
            player.failed(),
            player.generation(),
            player.chosen(),
        )
    };
    if failed {
        return Err("Playback has stopped. Choose another source.".into());
    }
    Player::send_action(&handle, generation, &chosen, &action, value)
}

#[tauri::command]
pub async fn player_stop(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // The loopback stream has no player left to feed.
    state.cloud.stream.stop();
    // libmpv's teardown is asynchronous, so this does not wait for it.
    let player = {
        let mut guard = crate::player_slot(&state);
        guard.take()
    };
    let stopped = player.is_some();
    let generation = player.as_ref().map(Player::generation).unwrap_or(0);
    if let Some(mut player) = player {
        let core = player.core_handle();
        player.kill();
        // Keep the core warm for the next play: dropping the last handle
        // here used to orphan the mpv instance in its threads, and the next
        // open spawned a second core onto the same surface, leaving this
        // play's last frame frozen over the new picture.
        state.player.park_warm(core);
    }
    // Hand the window and the screen back now, so a playback started meanwhile
    // is not wiped by a late close.
    if stopped && !crate::player_is_live(&app) {
        release_window(&app);
        // A player we killed on purpose does not close on its own, so this is
        // the only chance the UI gets to drop the snapshot and re-read progress.
        let _ = app.emit("player:closed", generation);
    }
    Ok(())
}

#[tauri::command]
pub async fn player_subtitle(
    url: String,
    label: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    // The picker hands over a local path, so both paths are accepted.
    player::validate_media_url(&url)?;
    let (handle, generation, chosen) = {
        let guard = crate::player_slot(&state);
        let player = guard.as_ref().ok_or("Nothing is playing")?;
        if player.failed() {
            return Err("Playback has stopped. Choose another source.".into());
        }
        (player.handle(), player.generation(), player.chosen())
    };
    Player::send_action(
        &handle,
        generation,
        &chosen,
        "sub-add",
        Some(json!({ "url": url, "label": label.unwrap_or_else(|| "Subtitle".into()) })),
    )
}

/// Fullscreen is driven straight against the window handle so playback keeps
/// running while the window changes shape.
#[tauri::command]
pub fn window_fullscreen(app: AppHandle, on: bool) -> Result<(), String> {
    let host = crate::video_host(&app).ok_or("The main window is not available")?;
    // Fullscreen has no frame, but tao still insets the client rect for the
    // window shadow, which shows as black bars around the page. The player
    // needs it off too, so it only comes back with neither.
    set_window_shadow(&app, !on && !crate::player_is_live(&app));
    if !crate::set_fullscreen(host, on) {
        return Err("The window could not go fullscreen".into());
    }
    // The style swap moves the outer window but not the child web layer, so the
    // page keeps its old height and the strip the taskbar gave up stays black.
    // Resize through tao: it reports the change to the webview (and to mpv,
    // which draws into the same client area) instead of moving pixels alone.
    if on
        && let Some(window) = app.get_webview_window("main")
        && let Ok(Some(monitor)) = window.current_monitor()
    {
        let origin = monitor.position();
        let size = monitor.size();
        let _ = window.set_position(tauri::PhysicalPosition::new(origin.x, origin.y));
        let _ = window.set_size(tauri::PhysicalSize::new(
            size.width,
            size.height.saturating_sub(1),
        ));
        let _ = window.set_size(tauri::PhysicalSize::new(size.width, size.height));
    }
    crate::refit_webview(host);
    Ok(())
}

// ---------------------------------------------------------------------------
// Nuvio Cloud sync
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn nuvio_status(app: AppHandle) -> Result<crate::nuvio_sync::Status, String> {
    crate::db_blocking(app, |state| {
        let conn = state.db.conn();
        let settings = Settings::load(&conn);
        Ok(crate::nuvio_sync::status(&conn, &settings))
    })
    .await
}

#[tauri::command]
pub async fn nuvio_sign_in(
    email: String,
    password: String,
    sign_up: Option<bool>,
    state: State<'_, AppState>,
) -> Result<crate::nuvio_sync::Status, String> {
    crate::nuvio_sync::sign_in(&state, &email, &password, sign_up.unwrap_or(false)).await?;
    // First sync right after sign-in so the other devices land immediately.
    let _ = crate::nuvio_sync::sync_now(&state).await;
    let conn = state.db.conn();
    let settings = Settings::load(&conn);
    Ok(crate::nuvio_sync::status(&conn, &settings))
}

#[tauri::command]
pub async fn nuvio_sign_out(app: AppHandle) -> Result<(), String> {
    if !crate::confirm(
        &app,
        "Sign out of Nuvio",
        "Duvy forgets the Nuvio session and stops syncing.",
    ) {
        return Err("Sign out cancelled".into());
    }
    crate::db_blocking(app, crate::nuvio_sync::sign_out).await
}

#[tauri::command]
pub async fn nuvio_set_profile(index: i64, state: State<'_, AppState>) -> Result<(), String> {
    crate::nuvio_sync::set_profile(&state, index).await
}

#[tauri::command]
pub async fn nuvio_profiles(
    state: State<'_, AppState>,
) -> Result<Vec<crate::nuvio_sync::NuvioProfile>, String> {
    crate::nuvio_sync::profiles(&state).await
}

#[tauri::command]
pub async fn nuvio_sync_now(
    state: State<'_, AppState>,
) -> Result<crate::nuvio_sync::SyncReport, String> {
    let report = crate::nuvio_sync::sync_now(&state).await?;
    Ok(report)
}

// ---------------------------------------------------------------------------
// Stremio account sync
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn stremio_status(app: AppHandle) -> Result<crate::stremio_sync::Status, String> {
    crate::db_blocking(app, |state| {
        let conn = state.db.conn();
        Ok(crate::stremio_sync::status(&conn))
    })
    .await
}

#[tauri::command]
pub async fn stremio_sign_in(
    email: String,
    password: String,
    state: State<'_, AppState>,
) -> Result<crate::stremio_sync::Status, String> {
    crate::stremio_sync::sign_in(&state, &email, &password).await?;
    // First sync right after sign-in so the account lands immediately.
    let _ = crate::stremio_sync::sync_now(&state).await;
    let conn = state.db.conn();
    Ok(crate::stremio_sync::status(&conn))
}

#[tauri::command]
pub async fn stremio_sign_out(app: AppHandle) -> Result<(), String> {
    if !crate::confirm(
        &app,
        "Sign out of Stremio",
        "Duvy forgets the Stremio session and stops syncing.",
    ) {
        return Err("Sign out cancelled".into());
    }
    let state = app.state::<AppState>();
    crate::stremio_sync::sign_out(&state).await
}

#[tauri::command]
pub async fn stremio_sync_now(
    state: State<'_, AppState>,
) -> Result<crate::stremio_sync::SyncReport, String> {
    crate::stremio_sync::sync_now(&state).await
}

/// One pass that converges all three stores: Stremio's rows land locally, the
/// Nuvio pass pushes that union, then Stremio receives Nuvio's rows.
#[tauri::command]
pub async fn sync_all(state: State<'_, AppState>) -> Result<(), String> {
    let (stremio, nuvio) = {
        let conn = state.db.conn();
        let settings = Settings::load(&conn);
        (
            crate::stremio_sync::status(&conn).signed_in,
            crate::nuvio_sync::status(&conn, &settings).signed_in,
        )
    };
    if stremio {
        let _ = crate::stremio_sync::pull_and_merge(&state).await;
    }
    if nuvio {
        let _ = crate::nuvio_sync::sync_now(&state).await;
    }
    if stremio {
        let _ = crate::stremio_sync::push(&state).await;
    }
    Ok(())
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
    /// `cargo test --lib -- --ignored`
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
        let rows = recommendation_rows(&crate::http_client(), history, seen.clone()).await;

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

    /// The keyless search path: Cinemeta's own catalog, exactly as `search` asks it.
    /// `cargo test --lib -- --ignored cinemeta_search`
    #[tokio::test]
    #[ignore = "talks to Cinemeta"]
    async fn cinemeta_search_answers_a_query() {
        let mut extra = BTreeMap::new();
        extra.insert("search".to_string(), "dune".to_string());
        let url = addons::catalog_url("https://v3-cinemeta.strem.io", "movie", "top", &extra);
        let value = fetch_json(&url)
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
