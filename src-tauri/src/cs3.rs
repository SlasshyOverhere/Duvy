//! CloudStream (.cs3) engine: a bundled-JRE sidecar process running the
//! clean-room host in cs3-host/. Plugins arrive as Android dex bundles; the
//! host converts them to JVM bytecode (dex2jar, Apache-2.0) and drives the
//! provider's search/load/loadLinks against our own CloudStream API stand-ins.
//! Nothing here executes plugin code in this process: the JVM is a child with
//! its own network path through the same guarded HTTP rules only for the
//! manifest and plugin downloads; plugin fetches run inside the JVM client.

use crate::commands::validate_target;
use crate::db::{self, StoredScraper};
use crate::scrapers::ScraperInfo;
use crate::streams::{self as stream_utils, StreamOption};
use crate::AppState;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

const MAX_CS3_BODY: usize = 20 * 1024 * 1024;
const SESSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

// ---------------------------------------------------------------------------
// Runtime layout
// ---------------------------------------------------------------------------

fn runtime_candidates(app: &AppHandle) -> Vec<PathBuf> {
    let mut out = Vec::new();
    // Dev builds: the fetched runtime in the source tree comes first, so a
    // stale flattened copy under target/ can never shadow a working one.
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        out.push(dir.join("../../src-tauri/cs3-runtime"));
    }
    if let Ok(dir) = app.path().resource_dir() {
        out.push(dir.join("cs3-runtime"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        out.push(dir.join("cs3-runtime"));
    }
    out.push(PathBuf::from("src-tauri/cs3-runtime"));
    out
}

struct RuntimeLayout {
    java: PathBuf,
    classpath: String,
}

/// A candidate only counts when it is complete: host jar plus a java launcher
/// in either the source-tree layout (jre/bin + jars/) or a flat bundled one
/// (bin/ + jars beside the host). Partial copies are skipped, not half-used.
fn probe_layout(dir: &Path) -> Option<RuntimeLayout> {
    let host = dir.join("host.jar");
    if !host.is_file() {
        return None;
    }
    let java = [
        dir.join("jre/bin/java.exe"),
        dir.join("jre/bin/java"),
        dir.join("bin/java.exe"),
        dir.join("bin/java"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file())?;
    let separator = if cfg!(windows) { ";" } else { ":" };
    let jars_dir = dir.join("jars");
    let classpath = if jars_dir.is_dir() {
        format!("{}{}{}/*", host.display(), separator, jars_dir.display())
    } else {
        format!("{}{}{}/*", host.display(), separator, dir.display())
    };
    Some(RuntimeLayout { java, classpath })
}

fn resolve_runtime(app: &AppHandle) -> Result<RuntimeLayout, String> {
    let candidates = runtime_candidates(app);
    for candidate in &candidates {
        if let Some(layout) = probe_layout(candidate) {
            return Ok(layout);
        }
    }
    let checked = candidates
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "The CloudStream engine runtime was not found complete in any expected place (checked: {checked}). Run scripts/fetch-cs3-runtime.ps1, then restart Duvy."
    ))
}

fn cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("cs3-cache");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// ---------------------------------------------------------------------------
// Sidecar session
// ---------------------------------------------------------------------------

struct Session {
    child: Child,
    stdin: tokio::process::ChildStdin,
    stdout: BufReader<tokio::process::ChildStdout>,
    next_id: i64,
    stderr_lines: Arc<Mutex<VecDeque<String>>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

impl Session {
    fn spawn(app: &AppHandle) -> Result<Session, String> {
        let layout = resolve_runtime(app)?;
        let mut child = Command::new(&layout.java)
            .args(["-cp", &layout.classpath, "dev.duvy.cs3.Host"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("could not start the CloudStream engine: {e}"))?;
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let stderr_lines: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(stderr) = child.stderr.take() {
            let sink = stderr_lines.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let mut buf = sink.lock().unwrap_or_else(|p| p.into_inner());
                    if buf.len() >= 100 {
                        buf.pop_front();
                    }
                    buf.push_back(line);
                }
            });
        }
        Ok(Session { child, stdin, stdout, next_id: 0, stderr_lines })
    }

    async fn request(&mut self, mut payload: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        payload
            .as_object_mut()
            .expect("request object")
            .insert("id".into(), json!(id));
        let line = format!("{payload}\n");
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("engine pipe closed: {e}"))?;
        self.stdin.flush().await.map_err(|e| e.to_string())?;
        let read = async {
            loop {
                let mut buf = String::new();
                let n = self.stdout.read_line(&mut buf).await.map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("the CloudStream engine stopped responding".to_string());
                }
                let value: Value = serde_json::from_str(buf.trim())
                    .map_err(|e| format!("bad engine reply: {e}"))?;
                if value.get("id").and_then(Value::as_i64) == Some(id) {
                    return Ok(value);
                }
            }
        };
        let value = tokio::time::timeout(SESSION_TIMEOUT, read)
            .await
            .map_err(|_| "the CloudStream engine timed out".to_string())??;
        if value.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(value)
        } else {
            let message = value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown engine error");
            let tail = self
                .stderr_lines
                .lock()
                .map(|buf| buf.iter().rev().take(3).cloned().collect::<Vec<_>>().join(" | "))
                .unwrap_or_default();
            Err(if tail.is_empty() {
                message.to_string()
            } else {
                format!("{message} ({tail})")
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Plugin acquisition
// ---------------------------------------------------------------------------

fn cs3_url(stored: &StoredScraper) -> Result<(String, Option<String>), String> {
    let url = stored
        .entry
        .get("cs3Url")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| Some(stored.script_url.clone()))
        .filter(|u| !u.trim().is_empty())
        .ok_or("That Cloudstream plugin has no download URL")?;
    let hash = stored.entry.get("fileHash").and_then(Value::as_str).map(str::to_string);
    Ok((url, hash))
}

async fn ensure_plugin(
    app: &AppHandle,
    state: &AppState,
    repo_url: &str,
    id: &str,
) -> Result<(PathBuf, String, StoredScraper), String> {
    let stored = {
        let conn = state.db.conn();
        db::get_scraper(&conn, repo_url, id).map_err(|e| e.to_string())?
    }
    .ok_or("That Cloudstream plugin is not installed")?;
    let (url, expected_hash) = cs3_url(&stored)?;
    let key = sha256_hex(url.as_bytes());
    let dir = cache_dir(app)?;
    let cs3_path = dir.join(format!("{key}.cs3"));
    let jar_path = dir.join(format!("{key}.jar"));
    let meta_path = dir.join(format!("{key}.json"));

    let cached_class = if jar_path.is_file() && meta_path.is_file() {
        std::fs::read_to_string(&meta_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v.get("pluginClass").and_then(Value::as_str).map(str::to_string))
            .filter(|c| !c.is_empty())
    } else {
        None
    };
    if let Some(class) = cached_class {
        return Ok((jar_path, class, stored));
    }

    if !cs3_path.is_file() {
        validate_target(&url)?;
        let response = crate::addon_client()
            .get(&url)
            .header("accept", "application/octet-stream, application/zip, */*")
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| format!("plugin download failed: {}", crate::redact::text(&e.to_string())))?;
        if !response.status().is_success() {
            return Err(format!("plugin download failed: HTTP {}", response.status()));
        }
        let body = crate::read_capped(response, MAX_CS3_BODY).await?;
        if let Some(expected) = &expected_hash {
            let hex = expected.strip_prefix("sha256-").unwrap_or(expected);
            if !hex.is_empty() && sha256_hex(&body) != hex.to_ascii_lowercase() {
                return Err("plugin download failed its hash check".into());
            }
        }
        std::fs::write(&cs3_path, &body).map_err(|e| e.to_string())?;
    }

    let mut session = Session::spawn(app)?;
    let probe = session
        .request(json!({
            "op": "probe",
            "cs3": cs3_path.to_string_lossy(),
            "out": jar_path.to_string_lossy(),
        }))
        .await?;
    let plugin_class = probe
        .get("pluginClass")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
        .ok_or("That plugin bundle has no pluginClassName in its manifest")?
        .to_string();
    let meta = json!({ "pluginClass": plugin_class, "url": url });
    let _ = std::fs::write(&meta_path, meta.to_string());
    Ok((jar_path, plugin_class, stored))
}

async fn load_providers(
    session: &mut Session,
    jar: &Path,
    plugin_class: &str,
) -> Result<Vec<Value>, String> {
    let reply = session
        .request(json!({
            "op": "loadPlugin",
            "jar": jar.to_string_lossy(),
            "pluginClass": plugin_class,
        }))
        .await?;
    Ok(reply
        .get("providers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn pick_provider(providers: &[Value], wanted_name: &str) -> Result<Value, String> {
    if providers.is_empty() {
        return Err("That plugin registered no providers".into());
    }
    for provider in providers {
        if provider.get("name").and_then(Value::as_str) == Some(wanted_name) {
            return Ok(provider.clone());
        }
    }
    Ok(providers[0].clone())
}

// ---------------------------------------------------------------------------
// Title matching (CloudStream providers search by name, not TMDB id)
// ---------------------------------------------------------------------------

fn normalize_title(title: &str) -> String {
    let lowered = title.to_lowercase();
    let cleaned: String = lowered
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' { c } else { ' ' })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() > 1 && matches!(words[0], "the" | "a" | "an") {
        words.remove(0);
    }
    words.join(" ")
}

fn match_score(wanted_title: &str, wanted_year: Option<i64>, candidate: &Value) -> i64 {
    let name = candidate.get("name").and_then(Value::as_str).unwrap_or_default();
    let wanted = normalize_title(wanted_title);
    let got = normalize_title(name);
    let mut score: i64 = if got == wanted {
        100
    } else if !got.is_empty() && (got.contains(&wanted) || wanted.contains(&got)) {
        80
    } else {
        let wanted_tokens: std::collections::HashSet<&str> = wanted.split_whitespace().collect();
        let got_tokens: std::collections::HashSet<&str> = got.split_whitespace().collect();
        if wanted_tokens.is_empty() || got_tokens.is_empty() {
            0
        } else {
            let shared = wanted_tokens.intersection(&got_tokens).count() as i64;
            let union = wanted_tokens.union(&got_tokens).count() as i64;
            shared * 50 / union.max(1)
        }
    };
    if let (Some(want), Some(got_year)) = (wanted_year, candidate.get("year").and_then(Value::as_i64)) {
        if want == got_year {
            score += 10;
        } else if (want - got_year).abs() == 1 {
            score += 4;
        } else {
            score -= 40;
        }
    }
    score
}

fn pick_episode_data(load: &Value, season: Option<i64>, episode: Option<i64>) -> String {
    let episodes = load.get("episodes").and_then(Value::as_array).cloned().unwrap_or_default();
    if episodes.is_empty() {
        return load.get("data").and_then(Value::as_str).unwrap_or_default().to_string();
    }
    let by_number = |want_season: Option<i64>, want_episode: Option<i64>| {
        episodes.iter().find(|ep| {
            let s = ep.get("season").and_then(Value::as_i64);
            let e = ep.get("episode").and_then(Value::as_i64);
            (want_season.is_none() || s == want_season) && (want_episode.is_none() || e == want_episode)
        })
    };
    let chosen = by_number(season, episode)
        .or_else(|| by_number(season, None))
        .or_else(|| {
            episode.and_then(|e| {
                if e >= 1 {
                    episodes.get((e - 1) as usize)
                } else {
                    None
                }
            })
        })
        .or_else(|| episodes.first());
    chosen
        .and_then(|ep| ep.get("data").and_then(Value::as_str))
        .unwrap_or_default()
        .to_string()
}

fn link_to_raw(link: &Value, label: &str, title: &str, plugin_id: &str) -> Value {
    let url = link.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    let name = link.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    let source = link.get("source").and_then(Value::as_str).unwrap_or_default().to_string();
    let display = if source.is_empty() {
        if name.is_empty() { label.to_string() } else { name }
    } else if name.is_empty() || name == source {
        source
    } else {
        format!("{source} {name}")
    };
    let quality = link.get("quality").and_then(Value::as_i64).unwrap_or(0);
    let mut headers = link.get("headers").cloned().unwrap_or_else(|| json!({}));
    if let Some(referer) = link.get("referer").and_then(Value::as_str).filter(|r| !r.is_empty())
        && let Some(map) = headers.as_object_mut()
    {
        map.entry("Referer").or_insert_with(|| json!(referer));
    }
    json!({
        "name": display,
        "title": title,
        "url": url,
        "quality": if quality > 0 { format!("{quality}p") } else { "Auto".to_string() },
        "headers": headers,
        "provider": plugin_id,
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_plugin_streams(
    app: &AppHandle,
    state: &AppState,
    repo_url: &str,
    id: &str,
    search_text: &str,
    wanted_year: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
) -> Result<Vec<StreamOption>, String> {
    let (jar, plugin_class, stored) = ensure_plugin(app, state, repo_url, id).await?;
    let info: ScraperInfo = crate::scrapers::scraper_info(&stored);
    let mut session = Session::spawn(app)?;
    let providers = load_providers(&mut session, &jar, &plugin_class).await?;
    let provider = pick_provider(&providers, &info.name)?;
    let provider_name = provider.get("name").and_then(Value::as_str).unwrap_or_default().to_string();

    let search = session
        .request(json!({
            "op": "search",
            "pluginClass": plugin_class,
            "provider": provider_name,
            "query": search_text,
        }))
        .await?;
    let results = search.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
    let best = results
        .iter()
        .map(|candidate| (match_score(search_text, wanted_year, candidate), candidate))
        .max_by_key(|(score, _)| *score);
    let Some((best_score, best)) = best else {
        return Err(format!("{} found no match for \"{}\"", info.name, search_text));
    };
    if best_score < 40 {
        return Err(format!("{} found no close match for \"{}\"", info.name, search_text));
    }
    let best_url = best.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    if best_url.is_empty() {
        return Err(format!("{} returned a match without a URL", info.name));
    }

    let loaded = session
        .request(json!({
            "op": "load",
            "pluginClass": plugin_class,
            "provider": provider_name,
            "url": best_url,
        }))
        .await?;
    let load = loaded.get("load").cloned().unwrap_or(Value::Null);
    if load.is_null() {
        return Err(format!("{} could not load that title", info.name));
    }
    let title = load.get("name").and_then(Value::as_str).unwrap_or(search_text).to_string();
    let data = pick_episode_data(&load, season, episode);
    if data.is_empty() {
        return Ok(Vec::new());
    }
    let links_reply = session
        .request(json!({
            "op": "links",
            "pluginClass": plugin_class,
            "provider": provider_name,
            "data": data,
        }))
        .await?;
    let links = links_reply.get("links").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for link in &links {
        let raw = link_to_raw(link, &info.name, &title, id);
        if let Some(option) = stream_utils::normalize_scraper(&info.name, &raw) {
            out.push(option);
        }
    }
    Ok(out)
}

fn disabled() -> Result<(), String> {
    if crate::scrapers::CLOUDSTREAM_ENABLED {
        Ok(())
    } else {
        Err("Cloudstream support is currently disabled in this build".into())
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cloudstream_streams(
    repo_url: String,
    id: String,
    title: String,
    year: Option<i64>,
    media_type: String,
    season: Option<i64>,
    episode: Option<i64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<StreamOption>, String> {
    disabled()?;
    let _ = media_type;
    if title.trim().is_empty() {
        return Err("That title has no name to search Cloudstream with".into());
    }
    run_plugin_streams(&app, &state, &repo_url, &id, title.trim(), year, season, episode).await
}

#[tauri::command]
pub async fn cloudstream_test(
    repo_url: String,
    id: String,
    query: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<StreamOption>, String> {
    disabled()?;
    if query.trim().is_empty() {
        return Err("Enter a title to search for".into());
    }
    run_plugin_streams(&app, &state, &repo_url, &id, query.trim(), None, None, None).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_probe_accepts_complete_runtimes_and_skips_partial_ones() {
        let base = std::env::temp_dir().join(format!("duvy-cs3-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let touch = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        };

        // Source-tree layout: host.jar + jre/bin/java + jars/.
        let source_layout = base.join("source");
        touch(&source_layout.join("host.jar"));
        touch(&source_layout.join("jre/bin/java.exe"));
        std::fs::create_dir_all(source_layout.join("jars")).unwrap();
        let layout = probe_layout(&source_layout).expect("source layout");
        assert!(layout.java.ends_with("java.exe"));
        assert!(layout.classpath.contains("jars"));

        // Bundled flat layout: host.jar + bin/java + jars beside it.
        let flat_layout = base.join("flat");
        touch(&flat_layout.join("host.jar"));
        touch(&flat_layout.join("bin/java.exe"));
        let layout = probe_layout(&flat_layout).expect("flat layout");
        assert!(layout.java.ends_with("java.exe"));

        // Partial copies (host jar only, or java flattened at the top level
        // where no launcher can use it) are rejected.
        let partial = base.join("partial");
        touch(&partial.join("host.jar"));
        touch(&partial.join("java.exe"));
        assert!(probe_layout(&partial).is_none());
        let empty = base.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(probe_layout(&empty).is_none());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn title_matching_prefers_exact_names_and_years() {
        let wanted_year = Some(1999);
        let exact = json!({ "name": "Fight Club", "year": 1999 });
        let wrong_year = json!({ "name": "Fight Club", "year": 2020 });
        let other = json!({ "name": "The Fight Club Murders", "year": 1999 });
        assert!(match_score("Fight Club", wanted_year, &exact) > match_score("Fight Club", wanted_year, &wrong_year));
        assert!(match_score("Fight Club", wanted_year, &exact) > match_score("Fight Club", wanted_year, &other));
        assert_eq!(normalize_title("The Fight Club!"), "fight club");
    }

    #[test]
    fn episode_picking_matches_season_and_number() {
        let load = json!({
            "data": "show",
            "episodes": [
                { "data": "s1e1", "season": 1, "episode": 1 },
                { "data": "s1e2", "season": 1, "episode": 2 },
                { "data": "s2e1", "season": 2, "episode": 1 },
            ]
        });
        assert_eq!(pick_episode_data(&load, Some(1), Some(2)), "s1e2");
        assert_eq!(pick_episode_data(&load, Some(2), Some(1)), "s2e1");
        assert_eq!(pick_episode_data(&load, None, None), "s1e1");
        assert_eq!(pick_episode_data(&json!({ "data": "movie-data", "episodes": [] }), None, None), "movie-data");
    }
}
