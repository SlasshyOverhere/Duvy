//! Local scrapers: Nuvio-format plugin repositories.
//!
//! A repository is a `manifest.json` holding `scrapers[]` entries, each with a
//! JavaScript file that exports `getStreams(tmdbId, mediaType, season,
//! episode)`. The scripts run on this device (in the web worker sandbox, see
//! `src/lib/scrapers/`), never on a server Duvy chooses: the user installs the
//! repository URL, exactly as in Nuvio, and the same files work in both apps.

use crate::commands::validate_target;
use crate::db::{self, StoredScraper};
use crate::streams::StreamOption;
use crate::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use tauri::State;
use url::Url;

/// Cloudstream (.cs3) support is parked: the engine stays in tree for a
/// later revisit, but no Cloudstream URL is accepted or executed right now.
pub(crate) const CLOUDSTREAM_ENABLED: bool = false;

const MAX_MANIFEST_BODY: usize = 256 * 1024;
const MAX_SCRIPT_BODY: usize = 2 * 1024 * 1024;
const MAX_FETCH_BODY: usize = 16 * 1024 * 1024;
const MAX_REQUEST_BODY: usize = 1024 * 1024;
/// A cached script is reused for a day; a LAN dev script is always re-read,
/// since editing it locally is the whole point of that setup.
const SCRIPT_CACHE_TTL_MS: i64 = 24 * 60 * 60 * 1000;

// ---------------------------------------------------------------------------
// Manifest models
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScraperEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default, alias = "supported_types", alias = "types")]
    pub supported_types: Vec<String>,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub formats: Vec<String>,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default, alias = "content_language")]
    pub content_language: Vec<String>,
    /// "cloudstream" for JVM-engine plugins; absent for JS scrapers.
    #[serde(default)]
    pub kind: Option<String>,
    /// For imported combined files: which provider inside the shared script
    /// this entry runs. Absent for one-provider files and manifest repos.
    #[serde(default)]
    pub provider_id: Option<String>,
    /// Picker section assignment chosen by the user: absent/"all" stays in
    /// the repository group, "own" gets a section of its own, anything else
    /// is a custom section name shared with scrapers assigned the same.
    #[serde(default)]
    pub picker_group: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct RepoManifest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub scrapers: Vec<ScraperEntry>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScraperInfo {
    pub repo_url: String,
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub supported_types: Vec<String>,
    pub filename: String,
    pub script_url: String,
    pub logo: Option<String>,
    pub content_language: Vec<String>,
    pub formats: Vec<String>,
    pub enabled: bool,
    pub has_script: bool,
    /// "js" for Nuvio scrapers, "cloudstream" for JVM-engine plugins.
    pub kind: String,
    pub provider_id: Option<String>,
    pub picker_group: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScraperRepoInfo {
    pub url: String,
    pub name: String,
    pub version: Option<String>,
    pub scrapers: Vec<ScraperInfo>,
}

pub(crate) fn scraper_info(stored: &StoredScraper) -> ScraperInfo {
    let entry: ScraperEntry = ScraperEntry::deserialize(&stored.entry).unwrap_or_default();
    let mut supported = entry.supported_types;
    if supported.is_empty() {
        supported = vec!["movie".into(), "tv".into()];
    }
    ScraperInfo {
        repo_url: stored.repo_url.clone(),
        id: stored.id.clone(),
        name: if entry.name.trim().is_empty() {
            stored.id.clone()
        } else {
            entry.name
        },
        description: entry.description,
        version: entry.version,
        author: entry.author,
        supported_types: supported,
        filename: entry.filename,
        script_url: stored.script_url.clone(),
        logo: entry
            .logo
            .filter(|url| !crate::addons::outbound_url_blocked(url)),
        content_language: entry.content_language,
        formats: entry.formats,
        enabled: stored.enabled,
        has_script: stored.script.is_some(),
        kind: entry.kind.unwrap_or_else(|| "js".into()),
        provider_id: entry.provider_id,
        picker_group: entry.picker_group,
    }
}

fn repo_info(state: &AppState, url: &str) -> Result<ScraperRepoInfo, String> {
    let conn = state.db.conn();
    let repos = db::list_scraper_repos(&conn).map_err(|e| e.to_string())?;
    let (repo, scrapers) = repos
        .into_iter()
        .find(|(repo, _)| repo.url == url)
        .ok_or("That scraper repository is not installed")?;
    let manifest = RepoManifest::deserialize(&repo.manifest).unwrap_or_default();
    Ok(ScraperRepoInfo {
        url: repo.url,
        name: repo.name,
        version: manifest.version,
        scrapers: scrapers.iter().map(scraper_info).collect(),
    })
}

// ---------------------------------------------------------------------------
// URL handling: every spelling Nuvio users paste
// ---------------------------------------------------------------------------

fn looks_local(input: &str) -> bool {
    let host = input.split('/').next().unwrap_or("");
    crate::addons::is_local_host(host) || !host.contains('.')
}

fn clean_url(raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

/// Manifest candidates for anything a user might paste: a raw GitHub file URL,
/// a repository page, a blob page, a jsDelivr file, a plain directory, or a
/// LAN dev-server address. Order matters only for GitHub pages (main, master).
pub fn candidate_manifest_urls(input: &str) -> Vec<String> {
    let raw = input.trim().trim_end_matches('/');
    if raw.is_empty() {
        return Vec::new();
    }
    // `owner/repo` shorthand, the way Nuvio and Kino accept it.
    let raw_owned;
    let raw: &str = if !raw.contains("://") {
        let first = raw.split('/').next().unwrap_or("");
        let segments = raw.split('/').count();
        if segments >= 2
            && !first.contains('.')
            && !first.contains(':')
            && !raw.ends_with(".json")
        {
            raw_owned = format!("https://github.com/{raw}");
            &raw_owned
        } else if looks_local(raw) {
            raw_owned = format!("http://{raw}");
            &raw_owned
        } else {
            raw_owned = format!("https://{raw}");
            &raw_owned
        }
    } else {
        raw
    };
    let Some(url) = clean_url(raw) else {
        return Vec::new();
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();

    if host == "github.com" && segments.len() >= 2 {
        let owner = segments[0];
        let repo = segments[1].strip_suffix(".git").unwrap_or(segments[1]);
        let raw_base = format!("https://raw.githubusercontent.com/{owner}/{repo}");
        // .../blob/<branch>/<path> and .../raw/<branch>/<path>
        if let Some(at) = segments.iter().position(|s| *s == "blob" || *s == "raw")
            && let Some(branch) = segments.get(at + 1)
        {
            let rest = &segments[at + 2..];
            let path = if rest.is_empty() {
                "manifest.json".to_string()
            } else if rest.last().is_some_and(|last| last.ends_with(".json")) {
                rest.join("/")
            } else {
                format!("{}/manifest.json", rest.join("/"))
            };
            return vec![format!("{raw_base}/{branch}/{path}")];
        }
        // .../tree/<branch>/<dir...>
        if segments.get(2) == Some(&"tree")
            && let Some(branch) = segments.get(3)
        {
            let dir = &segments[4..];
            let path = if dir.is_empty() {
                "manifest.json".to_string()
            } else {
                format!("{}/manifest.json", dir.join("/"))
            };
            return vec![format!("{raw_base}/{branch}/{path}")];
        }
        // A repository page: Nuvio manifests first, then Cloudstream indexes.
        return vec![
            format!("{raw_base}/main/manifest.json"),
            format!("{raw_base}/master/manifest.json"),
            format!("{raw_base}/main/repo.json"),
            format!("{raw_base}/main/builds/repo.json"),
            format!("{raw_base}/master/repo.json"),
            format!("{raw_base}/master/builds/repo.json"),
        ];
    }

    let text = url.to_string();
    if url.path().ends_with(".json") {
        vec![text.trim_end_matches('/').to_string()]
    } else {
        vec![format!("{}/manifest.json", text.trim_end_matches('/'))]
    }
}

/// Resolve one entry's `filename` against its manifest URL. Relative paths
/// stay inside the manifest's directory; absolute http(s) URLs are allowed
/// (repositories host scripts on CDNs) but never internal addresses.
pub fn resolve_script_url(manifest_url: &str, filename: &str) -> Result<String, String> {
    let file = filename.trim();
    if file.is_empty() {
        return Err("a scraper entry has no filename".into());
    }
    if file.contains('\\') {
        return Err("a scraper filename must use / paths".into());
    }
    if file.starts_with("//") || file.starts_with('/') {
        return Err("a scraper filename must be relative to its repository".into());
    }
    if let Ok(parsed) = Url::parse(file) {
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("a scraper filename must be http(s) or a repository path".into());
        }
        let host = parsed.host_str().ok_or("a scraper filename has no host")?;
        if crate::addons::is_blocked_host(host) {
            return Err("a scraper filename points at an internal address".into());
        }
        return clean_url(file)
            .map(|url| url.to_string())
            .ok_or_else(|| "a scraper filename is not a valid URL".to_string());
    }
    let escapes = file.split('/').any(|segment| {
        let lowered = segment.to_ascii_lowercase();
        segment == ".." || lowered.contains("%2e")
    });
    if escapes {
        return Err("a scraper filename may not leave its repository".into());
    }
    let base = Url::parse(manifest_url).map_err(|e| format!("invalid manifest URL: {e}"))?;
    let joined = base.join(file).map_err(|e| format!("invalid scraper filename: {e}"))?;
    let host = joined.host_str().ok_or("a scraper filename has no host")?;
    if crate::addons::is_blocked_host(host) {
        return Err("a scraper filename points at an internal address".into());
    }
    Ok(joined.to_string())
}

fn repo_display_name(manifest_url: &str) -> String {
    let Ok(url) = Url::parse(manifest_url) else {
        return "Local scrapers".into();
    };
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();
    if url.host_str() == Some("raw.githubusercontent.com") && segments.len() >= 2 {
        return format!("{}/{}", segments[0], segments[1]);
    }
    url.host_str().unwrap_or("Local scrapers").to_string()
}

// ---------------------------------------------------------------------------
// Fetching
// ---------------------------------------------------------------------------

async fn fetch_json_at(url: &str, cap: usize) -> Result<Value, String> {
    validate_target(url)?;
    let response = crate::addon_client()
        .get(url)
        .header("accept", "application/json")
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("request failed: {}", crate::redact::text(&e.to_string())))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let body = crate::read_capped(response, cap).await?;
    serde_json::from_slice(&body)
        .map_err(|_| "That URL did not return JSON".to_string())
}

struct FetchedRepo {
    value: Value,
    name: Option<String>,
    entries: Vec<(Value, String, bool)>,
}

fn cs_supported_types(tv_types: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |out: &mut Vec<String>, kind: &str| {
        if !out.iter().any(|v| v == kind) {
            out.push(kind.to_string());
        }
    };
    if let Some(list) = tv_types.as_array() {
        for item in list {
            match item.as_str().unwrap_or_default() {
                "Movie" | "AnimeMovie" => push(&mut out, "movie"),
                "TvSeries" | "Anime" | "Cartoon" | "OVA" | "Documentary" | "Torrent" | "Live" | "Music" => {
                    push(&mut out, "tv")
                }
                other if other.eq_ignore_ascii_case("movie") => push(&mut out, "movie"),
                other if other.eq_ignore_ascii_case("tv") || other.eq_ignore_ascii_case("series") => {
                    push(&mut out, "tv")
                }
                _ => {}
            }
        }
    }
    if out.is_empty() {
        out = vec!["movie".into(), "tv".into()];
    }
    out
}

/// Entries from a Cloudstream plugins.json array, reshaped onto the scraper
/// entry form with kind=cloudstream (the .cs3 URL rides in script_url).
fn cs_entries(list: &[Value]) -> Vec<(Value, String, bool)> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for item in list {
        let Some(url) = item.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("Cloudstream plugin");
        let id = item
            .get("internalName")
            .and_then(Value::as_str)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(name)
            .to_string();
        if !seen.insert(format!("{id}|{url}")) {
            continue;
        }
        let authors = item
            .get("authors")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|a| !a.is_empty());
        let entry = serde_json::json!({
            "id": id,
            "name": name,
            "description": item.get("description").and_then(Value::as_str),
            "version": item.get("version").map(|v| v.to_string().trim_matches('"').to_string()),
            "author": authors,
            "supportedTypes": cs_supported_types(item.get("tvTypes").unwrap_or(&Value::Null)),
            "filename": url.rsplit('/').next().unwrap_or(url),
            "enabled": true,
            "formats": [],
            "logo": item.get("iconUrl").and_then(Value::as_str),
            "contentLanguage": item.get("language").and_then(Value::as_str).map(|l| vec![l]).unwrap_or_default(),
            "kind": "cloudstream",
            "cs3Url": url,
            "fileHash": item.get("fileHash").and_then(Value::as_str),
            "fileSize": item.get("fileSize").cloned(),
        });
        out.push((entry, url.to_string(), true));
    }
    out
}

async fn fetch_repo(candidate: &str) -> Result<FetchedRepo, String> {
    let value = fetch_json_at(candidate, MAX_MANIFEST_BODY).await?;
    // Cloudstream plugin list pasted directly.
    if value.is_array() {
        if !CLOUDSTREAM_ENABLED {
            return Err(
                "Cloudstream repositories are currently disabled in Duvy. Nuvio JS scraper repositories (manifest.json) are still supported."
                    .into(),
            );
        }
        let entries = cs_entries(value.as_array().unwrap());
        if entries.is_empty() {
            return Err("That plugin list has no usable entries".into());
        }
        return Ok(FetchedRepo { value, name: None, entries });
    }
    // Nuvio JS repository.
    if value.get("scrapers").is_some_and(Value::is_array) {
        let manifest: RepoManifest = RepoManifest::deserialize(&value)
            .map_err(|e| format!("That URL did not return a scraper manifest: {e}"))?;
        if manifest.scrapers.is_empty() {
            return Err("That manifest lists no scrapers".into());
        }
        let raw_entries = value
            .get("scrapers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut seen: HashSet<String> = HashSet::new();
        let mut entries: Vec<(Value, String, bool)> = Vec::new();
        for (index, entry) in manifest.scrapers.iter().enumerate() {
            if entry.id.trim().is_empty() || !seen.insert(entry.id.clone()) {
                continue;
            }
            let Ok(script_url) = resolve_script_url(candidate, &entry.filename) else {
                continue;
            };
            let stored = raw_entries
                .get(index)
                .cloned()
                .unwrap_or_else(|| serde_json::to_value(entry).unwrap_or(Value::Null));
            entries.push((stored, script_url, entry.enabled.unwrap_or(true)));
        }
        if entries.is_empty() {
            return Err("That manifest lists no usable scrapers".into());
        }
        return Ok(FetchedRepo { value, name: manifest.name.clone(), entries });
    }
    // Cloudstream repository index: { pluginLists: [...] }.
    if let Some(lists) = value.get("pluginLists").and_then(Value::as_array) {
        if !CLOUDSTREAM_ENABLED {
            return Err(
                "Cloudstream repositories are currently disabled in Duvy. Nuvio JS scraper repositories (manifest.json) are still supported."
                    .into(),
            );
        }
        let mut entries: Vec<(Value, String, bool)> = Vec::new();
        let mut seen_urls: HashSet<String> = HashSet::new();
        for list_url in lists.iter().filter_map(Value::as_str) {
            let list_value = fetch_json_at(list_url, 4 * 1024 * 1024).await?;
            let Some(items) = list_value.as_array() else {
                continue;
            };
            for entry in cs_entries(items) {
                if seen_urls.insert(entry.1.clone()) {
                    entries.push(entry);
                }
            }
        }
        if entries.is_empty() {
            return Err("That Cloudstream repository lists no usable plugins".into());
        }
        let name = value.get("name").and_then(Value::as_str).map(str::to_string);
        return Ok(FetchedRepo { value, name, entries });
    }
    if value.get("resources").is_some() {
        return Err(
            "That URL is a Stremio addon manifest, not a scraper repository. Install it under Addons above."
                .into(),
        );
    }
    Err("That URL is not a Nuvio scraper manifest or a Cloudstream repository".into())
}

async fn fetch_script_at(url: &str) -> Result<String, String> {
    validate_target(url)?;
    let response = crate::addon_client()
        .get(url)
        .header("accept", "text/javascript, application/javascript, */*")
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("request failed: {}", crate::redact::text(&e.to_string())))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let body = crate::read_capped(response, MAX_SCRIPT_BODY).await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn scrapers_list(state: State<'_, AppState>) -> Result<Vec<ScraperRepoInfo>, String> {
    let conn = state.db.conn();
    let repos = db::list_scraper_repos(&conn).map_err(|e| e.to_string())?;
    Ok(repos
        .into_iter()
        .map(|(repo, scrapers)| {
            let manifest = RepoManifest::deserialize(&repo.manifest).unwrap_or_default();
            ScraperRepoInfo {
                url: repo.url,
                name: repo.name,
                version: manifest.version,
                scrapers: scrapers.iter().map(scraper_info).collect(),
            }
        })
        .collect())
}

async fn install_repo(state: &AppState, input: &str) -> Result<ScraperRepoInfo, String> {
    let candidates = candidate_manifest_urls(input);
    if candidates.is_empty() {
        return Err("Enter a scraper repository URL (a manifest.json link, a GitHub repository, or a LAN address)".into());
    }
    let mut last_error = String::new();
    for candidate in &candidates {
        match fetch_repo(candidate).await {
            Ok(fetched) => {
                let name = fetched
                    .name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| repo_display_name(candidate));
                {
                    let conn = state.db.conn();
                    db::upsert_scraper_repo(&conn, candidate, &name, &fetched.value, &fetched.entries)
                        .map_err(|e| e.to_string())?;
                }
                return repo_info(state, candidate);
            }
            Err(error) => last_error = error,
        }
    }
    Err(format!("Could not read a repository manifest from that URL: {last_error}"))
}

#[tauri::command]
pub async fn scrapers_install(
    url: String,
    state: State<'_, AppState>,
) -> Result<ScraperRepoInfo, String> {
    install_repo(&state, &url).await
}

/// Import one scraper file the user picked on disk. Private by design: the
/// body is stored in the local database under a `local://` repository and
/// never fetched from anywhere. Re-importing the same name updates it.
#[tauri::command]
pub async fn scraper_import_file(
    name: String,
    source: String,
    providers: Option<Vec<ImportProvider>>,
    state: State<'_, AppState>,
) -> Result<ScraperRepoInfo, String> {
    let source = source.trim();
    if source.is_empty() {
        return Err("That file is empty".into());
    }
    if source.len() > MAX_SCRIPT_BODY {
        return Err("That scraper file is too large (2 MiB max)".into());
    }
    if !source.contains("getStreams") {
        return Err("That file does not look like a scraper: no getStreams export found".into());
    }
    let display = import_display_name(&name);
    let repo_slug = import_slug(&display);
    let repo_url = format!("local://scrapers/{repo_slug}");
    let script_url = format!("local://scrapers/{repo_slug}/{repo_slug}.js");

    // One entry per declared provider; a plain file is a single entry whose
    // own id doubles as the repository slug (no providerId needed).
    let mut wanted: Vec<(String, String, Option<String>)> = Vec::new();
    if let Some(list) = providers.filter(|list| !list.is_empty()) {
        let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
        for provider in &list {
            let label = provider.name.trim().to_string();
            let base = import_slug(if provider.id.trim().is_empty() {
                &label
            } else {
                provider.id.trim()
            });
            let mut id = base.clone();
            let mut suffix = 2;
            while !used.insert(id.clone()) {
                id = format!("{base}-{suffix}");
                suffix += 1;
            }
            wanted.push((
                id.clone(),
                if label.is_empty() { id } else { label },
                Some(provider.id.trim().to_string()),
            ));
        }
    }
    if wanted.is_empty() {
        wanted.push((repo_slug.clone(), display.clone(), None));
    }

    let entries: Vec<Value> = wanted
        .iter()
        .map(|(id, label, provider_id)| {
            let mut entry = serde_json::json!({
                "id": id,
                "name": label,
                "filename": format!("{repo_slug}.js"),
                "supportedTypes": ["movie", "tv"],
                "enabled": true,
            });
            if let Some(provider_id) = provider_id {
                entry["providerId"] = Value::String(provider_id.clone());
            }
            entry
        })
        .collect();
    let manifest = serde_json::json!({ "name": display, "scrapers": entries.clone() });
    let rows: Vec<(Value, String, bool)> = entries
        .into_iter()
        .map(|entry| (entry, script_url.clone(), true))
        .collect();
    {
        let conn = state.db.conn();
        db::upsert_scraper_repo(&conn, &repo_url, &display, &manifest, &rows)
            .map_err(|e| e.to_string())?;
        for (id, _, _) in &wanted {
            db::set_scraper_script(&conn, &repo_url, id, source, db::now())
                .map_err(|e| e.to_string())?;
        }
    }
    repo_info(&state, &repo_url)
}

/// One provider a combined file declares (`scrapers: [{ id, name, … }]`).
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportProvider {
    pub id: String,
    pub name: String,
}

/// Display name for an imported file: extension off, original case kept.
pub(crate) fn import_display_name(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    for ext in ["js", "mjs", "cjs"] {
        if let Some(stem) = lower.strip_suffix(&format!(".{ext}")) {
            let trimmed = raw[..stem.len()].trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "Imported scraper".to_string()
    } else {
        trimmed.to_string()
    }
}

/// URL-safe id from a display name; distinct files that slug alike share a
/// repository and the later import replaces the earlier script.
pub(crate) fn import_slug(display: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = true;
    for ch in display.chars() {
        if ch.is_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "imported".to_string()
    } else {
        slug
    }
}

#[tauri::command]
pub async fn scrapers_refresh(
    url: String,
    state: State<'_, AppState>,
) -> Result<ScraperRepoInfo, String> {
    install_repo(&state, &url).await
}

#[tauri::command]
pub async fn scrapers_remove(url: String, state: State<'_, AppState>) -> Result<(), String> {
    let conn = state.db.conn();
    db::remove_scraper_repo(&conn, &url).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn scrapers_set_enabled(
    repo_url: String,
    id: String,
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = state.db.conn();
    db::set_scraper_enabled(&conn, &repo_url, &id, enabled).map_err(|e| e.to_string())
}

/// Assign one scraper to a picker section: `None`/"all" keeps it in the
/// repository group, "own" gives it a section of its own, any other
/// non-empty value is a custom section shared by like-assigned scrapers.
#[tauri::command]
pub async fn scrapers_set_group(
    repo_url: String,
    id: String,
    group: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let group = group
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && value != "all");
    if group.as_deref().is_some_and(|value| value.chars().count() > 40) {
        return Err("That group name is too long".into());
    }
    let conn = state.db.conn();
    db::set_scraper_group(&conn, &repo_url, &id, group.as_deref()).map_err(|e| e.to_string())
}

/// One scraper's script body, from cache when fresh. Local (LAN) scripts are
/// always re-read so a developer editing on a local server sees the change.
#[tauri::command]
pub async fn scraper_script(
    repo_url: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let stored = {
        let conn = state.db.conn();
        db::get_scraper(&conn, &repo_url, &id).map_err(|e| e.to_string())?
    }
    .ok_or("That scraper is not installed")?;
    if stored
        .entry
        .get("kind")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "cloudstream")
    {
        return Err("Cloudstream plugins run on the JVM engine, not the JS worker".into());
    }
    // Imported files live only in the local database; there is no URL to fetch.
    if stored.script_url.starts_with("local://") {
        return stored
            .script
            .ok_or_else(|| "Imported scraper has no stored script".to_string());
    }
    let local = Url::parse(&stored.script_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .is_some_and(|host| crate::addons::is_local_host(&host));
    let fresh = stored
        .fetched_at
        .is_some_and(|at| db::now() - at < SCRIPT_CACHE_TTL_MS);
    if !local && fresh && stored.script.is_some() {
        return Ok(stored.script.unwrap_or_default());
    }
    let script = fetch_script_at(&stored.script_url).await?;
    {
        let conn = state.db.conn();
        let _ = db::set_scraper_script(&conn, &repo_url, &id, &script, db::now());
    }
    Ok(script)
}

// ---------------------------------------------------------------------------
// The fetch bridge scrapers run against
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScraperHttpRequest {
    pub url: String,
    pub method: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    /// Base64 of the exact request bytes, for binary bodies (sealed RPCs).
    /// Wins over `body` when both arrive: a text round trip mangles bytes.
    #[serde(default)]
    pub body_base64: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScraperHttpResponse {
    pub status: u16,
    pub status_text: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    /// Base64 of the exact response bytes. `body` is the lossy UTF-8 view;
    /// binary replies (sealed/encrypted payloads) only survive via this.
    pub body_base64: String,
}

/// Headers for one bridged request: the scraper's own, sanitized, plus a
/// default `Accept-Language` when it set none. Browsers and React Native's
/// fetch always send one; reqwest never does, and at least one scraper API
/// (Movy's seed endpoint) answers its absence with a flat 403 "forbidden"
/// that reads exactly like a dead source.
fn outbound_headers(
    headers: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = crate::streams::sanitize_header_map(Some(headers)).unwrap_or_default();
    if !out
        .keys()
        .any(|key| key.eq_ignore_ascii_case("accept-language"))
    {
        out.insert("Accept-Language".into(), "en-US,en;q=0.9".into());
    }
    out
}

#[tauri::command]
pub async fn scraper_http_fetch(
    request: ScraperHttpRequest,
) -> Result<ScraperHttpResponse, String> {
    validate_target(&request.url)?;
    let method = request.method.trim().to_ascii_uppercase();
    let method = match method.as_str() {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "PATCH" => reqwest::Method::PATCH,
        "DELETE" => reqwest::Method::DELETE,
        "HEAD" => reqwest::Method::HEAD,
        "OPTIONS" => reqwest::Method::OPTIONS,
        _ => return Err("That request method is not supported for scrapers".into()),
    };
    if request
        .body
        .as_ref()
        .is_some_and(|body| body.len() > MAX_REQUEST_BODY)
    {
        return Err("That scraper request body is too large".into());
    }
    use base64::Engine as _;
    let body_bytes: Option<Vec<u8>> = match &request.body_base64 {
        Some(encoded) => {
            if encoded.len() > MAX_REQUEST_BODY * 2 {
                return Err("That scraper request body is too large".into());
            }
            Some(
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| "That scraper request body is not valid base64".to_string())?,
            )
        }
        None => None,
    };
    if body_bytes
        .as_ref()
        .is_some_and(|body| body.len() > MAX_REQUEST_BODY)
    {
        return Err("That scraper request body is too large".into());
    }
    let is_head = method == reqwest::Method::HEAD;
    let mut builder = crate::addon_client()
        .request(method, &request.url)
        .timeout(std::time::Duration::from_secs(20));
    for (key, value) in outbound_headers(&request.headers) {
        if let (Ok(name), Ok(text)) = (
            reqwest::header::HeaderName::from_bytes(key.as_bytes()),
            reqwest::header::HeaderValue::from_str(&value),
        ) {
            builder = builder.header(name, text);
        }
    }
    if let Some(bytes) = body_bytes {
        builder = builder.body(bytes);
    } else if let Some(body) = &request.body {
        builder = builder.body(body.clone());
    }
    let response = builder
        .send()
        .await
        .map_err(|e| format!("request failed: {}", crate::redact::text(&e.to_string())))?;
    let status = response.status();
    let final_url = response.url().to_string();
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for (name, value) in response.headers().iter() {
        let text = value.to_str().unwrap_or_default().to_string();
        headers
            .entry(name.as_str().to_ascii_lowercase())
            .and_modify(|existing| {
                existing.push_str(", ");
                existing.push_str(&text);
            })
            .or_insert(text);
    }
    let (body, body_base64) = if is_head {
        (String::new(), String::new())
    } else {
        let bytes = crate::read_capped(response, MAX_FETCH_BODY).await?;
        let body = String::from_utf8_lossy(&bytes).into_owned();
        let body_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        (body, body_base64)
    };
    Ok(ScraperHttpResponse {
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or_default().to_string(),
        url: final_url,
        headers,
        body,
        body_base64,
    })
}

/// Turn raw provider records into picker rows with the shared ranking.
#[tauri::command]
pub fn scraper_normalize(label: String, streams: Vec<Value>) -> Vec<StreamOption> {
    streams
        .iter()
        .take(100)
        .filter_map(|raw| crate::streams::normalize_scraper(&label, raw))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_candidates_cover_the_pasted_forms() {
        assert_eq!(
            candidate_manifest_urls("https://raw.githubusercontent.com/o/r/refs/heads/main/manifest.json"),
            vec!["https://raw.githubusercontent.com/o/r/refs/heads/main/manifest.json"]
        );
        assert_eq!(
            candidate_manifest_urls("https://raw.githubusercontent.com/phisher98/phisher-nuvio-providers/refs/heads/main/"),
            vec!["https://raw.githubusercontent.com/phisher98/phisher-nuvio-providers/refs/heads/main/manifest.json"]
        );
        assert_eq!(
            candidate_manifest_urls("https://github.com/yoruix/nuvio-providers"),
            vec![
                "https://raw.githubusercontent.com/yoruix/nuvio-providers/main/manifest.json",
                "https://raw.githubusercontent.com/yoruix/nuvio-providers/master/manifest.json",
                "https://raw.githubusercontent.com/yoruix/nuvio-providers/main/repo.json",
                "https://raw.githubusercontent.com/yoruix/nuvio-providers/main/builds/repo.json",
                "https://raw.githubusercontent.com/yoruix/nuvio-providers/master/repo.json",
                "https://raw.githubusercontent.com/yoruix/nuvio-providers/master/builds/repo.json",
            ]
        );
        assert_eq!(
            candidate_manifest_urls("https://github.com/o/r/blob/main/manifest.json"),
            vec!["https://raw.githubusercontent.com/o/r/main/manifest.json"]
        );
        assert_eq!(
            candidate_manifest_urls("https://cdn.jsdelivr.net/gh/o/r@main/manifest.json"),
            vec!["https://cdn.jsdelivr.net/gh/o/r@main/manifest.json"]
        );
        assert_eq!(
            candidate_manifest_urls("http://192.168.1.5:3000/manifest.json"),
            vec!["http://192.168.1.5:3000/manifest.json"]
        );
        assert_eq!(
            candidate_manifest_urls("http://192.168.1.5:3000"),
            vec!["http://192.168.1.5:3000/manifest.json"]
        );
        assert_eq!(
            candidate_manifest_urls("yoruix/nuvio-providers").len(),
            6
        );
        assert!(candidate_manifest_urls("javascript:alert(1)").is_empty());
        assert!(candidate_manifest_urls("").is_empty());
    }

    #[test]
    fn script_urls_stay_inside_the_repository() {
        let manifest = "https://raw.githubusercontent.com/o/r/main/manifest.json";
        assert_eq!(
            resolve_script_url(manifest, "providers/vixsrc.js").unwrap(),
            "https://raw.githubusercontent.com/o/r/main/providers/vixsrc.js"
        );
        assert_eq!(
            resolve_script_url(manifest, "https://cdn.example/x.js").unwrap(),
            "https://cdn.example/x.js"
        );
        assert!(resolve_script_url(manifest, "../secret.js").is_err());
        assert!(resolve_script_url(manifest, "a/../../secret.js").is_err());
        assert!(resolve_script_url(manifest, "%2e%2e/secret.js").is_err());
        assert!(resolve_script_url(manifest, "/rooted.js").is_err());
        assert!(resolve_script_url(manifest, "//evil.example/x.js").is_err());
        assert!(resolve_script_url(manifest, "file:///etc/passwd").is_err());
        assert!(resolve_script_url(manifest, "http://169.254.169.254/x.js").is_err());
        assert!(resolve_script_url(manifest, "").is_err());
    }

    #[test]
    fn cloudstream_entries_map_to_scraper_rows() {
        let list = vec![serde_json::json!({
            "url": "https://example.com/builds/SomeProvider.cs3",
            "name": "Some Provider",
            "internalName": "SomeProvider",
            "version": 7,
            "authors": ["Someone"],
            "description": "A provider",
            "language": "en",
            "tvTypes": ["Movie", "TvSeries"],
            "iconUrl": "https://example.com/icon.png",
            "fileHash": "sha256-abc"
        })];
        let entries = cs_entries(&list);
        assert_eq!(entries.len(), 1);
        let (entry, script_url, enabled) = &entries[0];
        assert_eq!(entry["kind"], "cloudstream");
        assert_eq!(entry["id"], "SomeProvider");
        assert_eq!(entry["cs3Url"], "https://example.com/builds/SomeProvider.cs3");
        assert_eq!(script_url, "https://example.com/builds/SomeProvider.cs3");
        assert!(enabled);
        assert_eq!(
            entry["supportedTypes"],
            serde_json::json!(["movie", "tv"])
        );
    }

    #[test]
    fn manifest_reads_nuvio_entries() {
        let value: Value = serde_json::json!({
            "name": "Yoru's Repo",
            "version": "1.0.0",
            "scrapers": [{
                "id": "vixsrc",
                "name": "Vixsrc",
                "description": "Vixsrc M3U8 streaming",
                "version": "1.0.0",
                "author": "Nuvio Team",
                "supportedTypes": ["movie", "tv"],
                "filename": "providers/vixsrc.js",
                "enabled": true,
                "formats": ["m3u8"],
                "logo": "https://vixsrc.to/favicon.ico",
                "contentLanguage": ["en"]
            }]
        });
        let manifest: RepoManifest = serde_json::from_value(value).expect("manifest");
        assert_eq!(manifest.scrapers.len(), 1);
        let entry = &manifest.scrapers[0];
        assert_eq!(entry.id, "vixsrc");
        assert_eq!(entry.supported_types, vec!["movie", "tv"]);
        assert_eq!(entry.content_language, vec!["en"]);
        assert_eq!(entry.enabled, Some(true));
    }

    #[test]
    fn outbound_headers_add_language_only_when_missing() {
        let bare = outbound_headers(&BTreeMap::new());
        assert_eq!(bare.get("Accept-Language").map(String::as_str), Some("en-US,en;q=0.9"));

        let mut own = BTreeMap::new();
        own.insert("accept-language".into(), "hi-IN".into());
        let kept = outbound_headers(&own);
        assert_eq!(kept.get("accept-language").map(String::as_str), Some("hi-IN"));
        assert!(!kept.contains_key("Accept-Language"));
    }
}

